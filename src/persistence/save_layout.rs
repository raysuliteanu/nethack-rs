// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sfstruct.c, sfbase.c and files.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2025.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! The layout of C structs in save, bones and level files
//! ([ADR 0009](../../docs/adr/0009-save-codec.md)): each struct lists its fields
//! once, in C's order, and that list both writes and reads it.
//! C: sfstruct.c
//! C: sfbase.c

use crate::dungeon::LevelAddress;
use nethack_data::support::coord::Coord;

/// Why a save, bones or level file cannot be used.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum SaveError {
    /// C's `mread()` message, which it shows before it gives up.
    #[error("Read {found} instead of {wanted} bytes.")]
    Truncated { wanted: usize, found: usize },
    #[error("the file has an impossible {0}")]
    Invalid(&'static str),
}

/// A C struct in a file.
pub trait SavedLayout {
    /// C: sizeof
    const SIZE: usize;
    /// Lists the fields in C's order.
    fn fields(&mut self, fields: &mut LayoutFields<'_>);
}

enum Direction<'a> {
    /// The struct's bytes, and which of them carry meaning.
    Write(&'a mut [u8], &'a mut [Meaning]),
    Read(&'a [u8]),
}

/// Places the fields of one struct by C's alignment rules, and writes or reads
/// them.
pub struct LayoutFields<'a> {
    direction: Direction<'a>,
    /// The position after the last field, in bits.
    position: usize,
    alignment: usize,
    error: Option<SaveError>,
    /// The offset of each field, for the checks against the C headers.
    offsets: Vec<usize>,
}

/// The size of the `unsigned` that holds C's bit-fields, in bits.
const BIT_FIELD_UNIT: usize = 32;

macro_rules! number_fields {
    ($($name:ident: $type:ty),* $(,)?) => {
        $(
            pub fn $name(&mut self, value: &mut $type) {
                let mut bytes = value.to_le_bytes();
                self.place(size_of::<$type>(), &mut bytes);
                *value = <$type>::from_le_bytes(bytes);
            }
        )*
    };
}

impl LayoutFields<'_> {
    number_fields! {
        i8: i8, u8: u8, i16: i16, u16: u16, i32: i32, u32: u32, i64: i64, u64: u64,
    }

    /// Aligns to `alignment` bytes and returns the offset there.
    fn align(&mut self, alignment: usize) -> usize {
        self.alignment = self.alignment.max(alignment);
        let offset = self.position.div_ceil(8).next_multiple_of(alignment);
        self.position = offset * 8;
        offset
    }

    /// Writes or reads `bytes` at the next place with `alignment`.
    fn place(&mut self, alignment: usize, bytes: &mut [u8]) {
        let start = self.align(alignment);
        let range = start..start + bytes.len();
        self.position = range.end * 8;
        self.offsets.push(start);
        match &mut self.direction {
            Direction::Write(out, meaning) => {
                out[range.clone()].copy_from_slice(bytes);
                meaning[range].fill(Meaning::Value);
            }
            Direction::Read(input) => bytes.copy_from_slice(&input[range]),
        }
    }

    /// Whether the struct is being read.
    pub(super) fn reading(&self) -> bool {
        matches!(self.direction, Direction::Read(_))
    }

    /// Notes that the file has an impossible `what`.
    pub(super) fn fail(&mut self, what: &'static str) {
        self.error.get_or_insert(SaveError::Invalid(what));
    }

    /// A C `boolean`, or a flag kept in another type of one byte.
    pub(super) fn bool(&mut self, value: &mut bool) {
        let mut byte = u8::from(*value);
        self.u8(&mut byte);
        *value = byte != 0;
    }

    /// A C `int` that the port keeps in a smaller type.
    pub(super) fn int<T: Copy + Into<i32> + TryFrom<i32>>(&mut self, value: &mut T) {
        let mut wide: i32 = (*value).into();
        self.i32(&mut wide);
        match T::try_from(wide) {
            Ok(narrow) => *value = narrow,
            Err(_) => self.fail("number"),
        }
    }

    /// A pointer: only whether it is null is kept.
    pub(super) fn pointer(&mut self, set: &mut bool) {
        let mut value = u64::from(*set);
        let start = self.position.div_ceil(8).next_multiple_of(8);
        self.u64(&mut value);
        *set = value != 0;
        self.mark(start, 8, Meaning::Pointer);
    }

    /// A pointer that can hold a number that means something, which is
    /// negative.
    pub(super) fn pointer_value(&mut self, value: &mut i64) {
        let start = self.position.div_ceil(8).next_multiple_of(8);
        self.i64(value);
        self.forget(start, 8);
    }

    /// A pointer that readers ignore.
    pub(super) fn unused_pointer(&mut self) {
        self.unused(8, 8);
    }

    /// `size` bytes that the port does not keep.
    pub(super) fn unused(&mut self, size: usize, alignment: usize) {
        let mut bytes = vec![0; size];
        let start = self.position.div_ceil(8).next_multiple_of(alignment);
        self.place(alignment, &mut bytes);
        self.forget(start, size);
    }

    /// The bytes written last carry no meaning in C files.
    fn forget(&mut self, start: usize, size: usize) {
        self.mark(start, size, Meaning::None);
    }

    /// Says what the bytes written last mean.
    fn mark(&mut self, start: usize, size: usize, mark: Meaning) {
        if let Direction::Write(_, meaning) = &mut self.direction {
            meaning[start..start + size].fill(mark);
        }
    }

    /// An `unsigned` bit-field of `width` bits.
    pub(crate) fn bits(&mut self, width: usize, value: &mut u32) {
        // It may not cross into the next unit.
        if self.position / BIT_FIELD_UNIT != (self.position + width - 1) / BIT_FIELD_UNIT {
            self.position = self.position.next_multiple_of(BIT_FIELD_UNIT);
        }
        self.alignment = self.alignment.max(BIT_FIELD_UNIT / 8);
        self.offsets.push(self.position / 8);
        let mut result = 0;
        for bit in 0..width {
            let (byte, mask) = ((self.position + bit) / 8, 1 << ((self.position + bit) % 8));
            match &mut self.direction {
                Direction::Write(out, meaning) => {
                    if *value >> bit & 1 != 0 {
                        out[byte] |= mask;
                    }
                    meaning[byte] = Meaning::Value;
                }
                Direction::Read(input) => {
                    if input[byte] & mask != 0 {
                        result |= 1 << bit;
                    }
                }
            }
        }
        if self.reading() {
            *value = result;
        }
        self.position += width;
    }

    /// A bit-field of one bit.
    pub(crate) fn bit(&mut self, value: &mut bool) {
        let mut bits = u32::from(*value);
        self.bits(1, &mut bits);
        *value = bits != 0;
    }

    /// A bit-field that the port keeps in a byte.
    pub(crate) fn small_bits(&mut self, width: usize, value: &mut u8) {
        let mut bits = u32::from(*value);
        self.bits(width, &mut bits);
        *value = bits as u8;
    }

    /// Bits that the port does not keep.
    pub(crate) fn unused_bits(&mut self, width: usize) {
        self.bits(width, &mut 0);
    }

    /// A NUL-terminated `char` array of `size` bytes. C leaves whatever the
    /// array held before after the NUL.
    pub(super) fn text(&mut self, size: usize, value: &mut String) {
        let mut bytes = std::mem::take(value).into_bytes();
        self.text_bytes(size, &mut bytes);
        *value = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
        };
    }

    /// [`LayoutFields::text`], for text that may not be UTF-8.
    pub(super) fn text_bytes(&mut self, size: usize, value: &mut Vec<u8>) {
        let mut bytes = vec![0; size];
        let length = value.len().min(size - 1);
        bytes[..length].copy_from_slice(&value[..length]);
        let start = self.position.div_ceil(8);
        self.place(1, &mut bytes);
        self.forget(start + length + 1, size - length - 1);
        if self.reading() {
            match bytes.iter().position(|&b| b == 0) {
                Some(end) => bytes.truncate(end),
                None => self.fail("text without an end"),
            }
            *value = bytes;
        }
    }

    /// Text that may be missing, which C keeps as an empty array.
    pub(super) fn optional_text(&mut self, size: usize, value: &mut Option<String>) {
        let mut text = value.take().unwrap_or_default();
        self.text(size, &mut text);
        *value = (!text.is_empty()).then_some(text);
    }

    /// An array of `char`s or `schar`s that all carry meaning.
    pub(super) fn chars(&mut self, value: &mut [i8]) {
        for c in value {
            self.i8(c);
        }
    }

    /// An array of bytes that all carry meaning.
    pub(super) fn bytes(&mut self, value: &mut [u8]) {
        self.place(1, value);
    }

    /// A struct inside this one, whose own alignment is `alignment`.
    pub(super) fn nested<T: SavedLayout>(&mut self, alignment: usize, value: &mut T) {
        let start = self.align(alignment);
        let outer = std::mem::replace(&mut self.alignment, 1);
        value.fields(self);
        if self.error.is_some() {
            return;
        }
        assert_eq!(
            self.alignment, alignment,
            "a field list gives its struct C's alignment, as the layout tests check"
        );
        assert_eq!(
            self.align(alignment) - start,
            T::SIZE,
            "a field list fills its struct as C does, as the layout tests check"
        );
        self.alignment = self.alignment.max(outer);
    }

    pub(super) fn coord(&mut self, value: &mut Coord) {
        self.i16(&mut value.x);
        self.i16(&mut value.y);
    }

    /// C: d_level
    pub(super) fn level_address(&mut self, value: &mut LevelAddress) {
        self.i16(&mut value.dungeon);
        self.i16(&mut value.level);
    }
}

impl SavedLayout for Coord {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.coord(self);
    }
}

impl SavedLayout for LevelAddress {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.level_address(self);
    }
}

/// Runs the field list of `value` over `direction`, and checks that it fills
/// the struct.
fn run<T: SavedLayout>(value: &mut T, direction: Direction<'_>) -> Result<Vec<usize>, SaveError> {
    let mut fields = LayoutFields {
        direction,
        position: 0,
        alignment: 1,
        error: None,
        offsets: Vec::new(),
    };
    value.fields(&mut fields);
    // Fields that meet an impossible value in a file stop there.
    if let Some(error) = fields.error {
        return Err(error);
    }
    let alignment = fields.alignment;
    let size = fields.align(alignment);
    assert_eq!(
        size,
        T::SIZE,
        "{}: a field list fills its struct as C does, as the layout tests check",
        std::any::type_name::<T>()
    );
    Ok(fields.offsets)
}

/// The offset of each field of `value`, with those of the structs and arrays
/// in it, for checks against the C headers.
pub fn field_offsets<T: SavedLayout>(value: &mut T) -> Vec<usize> {
    let (mut bytes, mut meaning) = (vec![0; T::SIZE], vec![Meaning::None; T::SIZE]);
    run(value, Direction::Write(&mut bytes, &mut meaning))
        .expect("the checks of field lists fail only on values read from a file")
}

/// A file being written.
/// C: sfstruct.c:bwrite()
#[derive(Clone, Debug, Default)]
pub(crate) struct SaveWriter {
    bytes: Vec<u8>,
    /// Which bytes carry meaning: not padding, pointers or what follows a
    /// text's end.
    meaning: Vec<Meaning>,
    parts: Vec<(usize, &'static str)>,
}

/// What a byte of a save file means.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Meaning {
    /// It is padding, a pointer that readers ignore, or what follows a text.
    None,
    Value,
    /// It is part of a pointer; readers look whether that is null.
    Pointer,
}

/// What comparisons with C's save files need to know about the port's.
#[derive(Clone, Debug, Default)]
pub struct SaveDescription {
    /// Which bytes carry meaning.
    pub meaning: Vec<Meaning>,
    /// Where each struct starts, and its type; and the names of other parts.
    pub parts: Vec<(usize, &'static str)>,
}

macro_rules! write_numbers {
    ($($name:ident: $type:ty),* $(,)?) => {
        $(
            pub fn $name(&mut self, value: $type) {
                self.bytes(&value.to_le_bytes());
            }
        )*
    };
}

impl SaveWriter {
    write_numbers! {
        i8: i8, i16: i16, i32: i32, u32: u32, i64: i64, u64: u64,
    }

    pub(super) fn bool(&mut self, value: bool) {
        self.bytes(&[u8::from(value)]);
    }

    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        self.meaning.resize(self.bytes.len(), Meaning::Value);
    }

    /// The last `size` bytes say nothing about the game.
    pub(super) fn ignore_last(&mut self, size: usize) {
        let end = self.meaning.len();
        self.meaning[end - size..].fill(Meaning::None);
    }

    /// A `char` array of `size` bytes, as [`LayoutFields::text`].
    pub(super) fn text(&mut self, size: usize, text: &str) {
        let start = self.bytes.len();
        let length = text.len().min(size - 1);
        self.bytes(&text.as_bytes()[..length]);
        self.bytes(&vec![0; size - length]);
        self.meaning[start + length + 1..].fill(Meaning::None);
    }

    pub(super) fn coord(&mut self, value: Coord) {
        self.i16(value.x);
        self.i16(value.y);
    }

    /// Names what follows, for the file's description.
    pub(super) fn start_part(&mut self, name: &'static str) {
        self.parts.push((self.bytes.len(), name));
    }

    pub(crate) fn structure<T: SavedLayout>(&mut self, value: &mut T) {
        let start = self.bytes.len();
        self.start_part(std::any::type_name::<T>());
        self.bytes.resize(start + T::SIZE, 0);
        self.meaning.resize(start + T::SIZE, Meaning::None);
        run(
            value,
            Direction::Write(&mut self.bytes[start..], &mut self.meaning[start..]),
        )
        .expect("the checks of field lists fail only on values read from a file");
    }

    /// The file's bytes, and what they are.
    pub(super) fn finish(self) -> (Vec<u8>, SaveDescription) {
        let description = SaveDescription {
            meaning: self.meaning,
            parts: self.parts,
        };
        (self.bytes, description)
    }
}

/// A file being read.
/// C: sfstruct.c:mread()
#[derive(Clone, Debug)]
pub(crate) struct SaveReader {
    bytes: std::rc::Rc<[u8]>,
    position: usize,
}

macro_rules! read_numbers {
    ($($name:ident: $type:ty),* $(,)?) => {
        $(
            pub fn $name(&mut self) -> Result<$type, SaveError> {
                let bytes = self.take(size_of::<$type>())?;
                Ok(<$type>::from_le_bytes(bytes.try_into().expect("take() returns as many bytes as asked for")))
            }
        )*
    };
}

impl SaveReader {
    pub(super) fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes: bytes.into(),
            position: 0,
        }
    }

    read_numbers! {
        i8: i8, u8: u8, i16: i16, i32: i32, u32: u32, i64: i64, u64: u64,
    }

    pub(super) fn bool(&mut self) -> Result<bool, SaveError> {
        Ok(self.u8()? != 0)
    }

    /// Whether everything has been read.
    pub(super) fn at_end(&self) -> bool {
        self.position == self.bytes.len()
    }

    /// Goes back to the start of the file.
    /// C: files.c:rewind_nhfile()
    pub(super) fn rewind(&mut self) {
        self.position = 0;
    }

    /// The next `size` bytes.
    pub(super) fn take(&mut self, size: usize) -> Result<&[u8], SaveError> {
        let rest = &self.bytes[self.position..];
        let Some(bytes) = rest.get(..size) else {
            return Err(SaveError::Truncated {
                wanted: size,
                found: rest.len(),
            });
        };
        self.position += size;
        Ok(bytes)
    }

    /// The next `size` bytes, up to a NUL if there is one.
    pub(crate) fn text(&mut self, size: usize) -> Result<String, SaveError> {
        let bytes = self.take(size)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(size);
        Ok(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    /// A count, which must not be negative.
    pub(crate) fn count(&mut self) -> Result<usize, SaveError> {
        usize::try_from(self.i32()?).map_err(|_| SaveError::Invalid("count"))
    }

    pub(super) fn coord(&mut self) -> Result<Coord, SaveError> {
        self.structure(Coord { x: 0, y: 0 })
    }

    /// Reads a struct into `blank`, which keeps what C does not save.
    pub(crate) fn structure<T: SavedLayout>(&mut self, mut blank: T) -> Result<T, SaveError> {
        let bytes = self.take(T::SIZE)?;
        run(&mut blank, Direction::Read(bytes))?;
        Ok(blank)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default, PartialEq)]
    struct Mixed {
        small: i8,
        flag: bool,
        wide: u32,
        next: bool,
        name: String,
        long: i64,
    }

    impl SavedLayout for Mixed {
        const SIZE: usize = 32;
        fn fields(&mut self, f: &mut LayoutFields<'_>) {
            f.i8(&mut self.small);
            f.bit(&mut self.flag);
            f.bits(24, &mut self.wide); // Does not fit in the first unit.
            f.pointer(&mut self.next);
            f.text(5, &mut self.name);
            f.i64(&mut self.long);
        }
    }

    #[test]
    fn fields_go_where_c_puts_them_and_come_back() {
        let mut value = Mixed {
            small: -2,
            flag: true,
            wide: 0x12_3456,
            next: true,
            name: "ab".to_owned(),
            long: -3,
        };
        let mut writer = SaveWriter::default();
        writer.structure(&mut value);
        let (bytes, SaveDescription { meaning, .. }) = writer.finish();
        let expected = [
            &[0xfe, 1, 0, 0, 0x56, 0x34, 0x12, 0][..],
            &[1, 0, 0, 0, 0, 0, 0, 0],
            &[b'a', b'b', 0, 0, 0, 0, 0, 0],
            &(-3i64).to_le_bytes(),
        ]
        .concat();
        assert_eq!(&bytes[..expected.len()], expected);
        // Padding and what follows the name mean nothing.
        let unused: Vec<usize> = (0..24).filter(|&i| meaning[i] == Meaning::None).collect();
        assert_eq!(unused, [2, 3, 7, 19, 20, 21, 22, 23]);
        assert!(meaning[8..16].iter().all(|&m| m == Meaning::Pointer));
        let read = SaveReader::new(bytes).structure(Mixed::default());
        assert_eq!(read, Ok(value));
    }

    #[test]
    fn short_files_and_bad_text_are_errors() {
        let mut reader = SaveReader::new(vec![1, 2]);
        assert_eq!(
            reader.i32(),
            Err(SaveError::Truncated {
                wanted: 4,
                found: 2
            })
        );
        let endless = SaveReader::new(vec![b'x'; Mixed::SIZE]).structure(Mixed::default());
        assert_eq!(endless, Err(SaveError::Invalid("text without an end")));
    }

    /// A struct whose fields stop at an impossible value, as `Hero`'s do at a
    /// bad ball and chain order.
    #[derive(Debug, Default, PartialEq)]
    struct StopsEarly(i32, i32);

    impl SavedLayout for StopsEarly {
        const SIZE: usize = 8;
        fn fields(&mut self, f: &mut LayoutFields<'_>) {
            f.i32(&mut self.0);
            if self.0 > 1 {
                return f.fail("first field");
            }
            f.i32(&mut self.1);
        }
    }

    #[test]
    fn a_record_that_stops_early_is_an_error() {
        let read = SaveReader::new(vec![2; 8]).structure(StopsEarly::default());
        assert_eq!(read, Err(SaveError::Invalid("first field")));
    }
}
