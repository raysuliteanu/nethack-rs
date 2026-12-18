//! The game's data files: scripts, texts and help. C's installation keeps most
//! of them in one archive, `nhdat`, and the rest as files next to it.
//!
//! The archive starts with a header of five numbers (format, number of entries,
//! space for names, start of the first file, size of the archive), then has a
//! line for each entry (a character for how it is stored, always a space or
//! 'n', its name and its offset), and then the files.
//!
//! C: dlb.c

use std::fs::File;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::path::Path;

/// C: DLBFILE
const ARCHIVE: &str = "nhdat";

/// Reads data file `name` from the archive in `directory`, or else from
/// `directory` itself.
/// C: dlb.c:dlb_fopen()
/// C: dlb.c:find_file()
/// C: dlb.c:lib_dlb_fopen()
pub fn read(directory: &Path, name: &str) -> Result<Vec<u8>> {
    if let Ok(archive) = File::open(directory.join(ARCHIVE))
        && let Some(contents) = read_entry(archive, name)?
    {
        return Ok(contents);
    }
    std::fs::read(directory.join(name))
}

/// The contents of entry `name` of `archive`, if it has one.
/// C: dlb.c:readlibdir()
/// C: dlb.c:open_library()
fn read_entry(archive: File, name: &str) -> Result<Option<Vec<u8>>> {
    let invalid = || {
        Error::new(
            ErrorKind::InvalidData,
            "the archive of data files is damaged",
        )
    };
    let mut reader = BufReader::new(archive);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let header: Vec<u64> = line
        .split_whitespace()
        .filter_map(|number| number.parse().ok())
        .collect();
    let [1, entries, _, _, total_size] = header[..] else {
        return Err(invalid());
    };
    let mut start = None;
    for _ in 0..entries {
        line.clear();
        reader.read_line(&mut line)?;
        // The first character tells how the file is stored.
        let (entry, offset) = line
            .get(1..)
            .and_then(|entry| entry.trim_end().rsplit_once(' '))
            .ok_or_else(invalid)?;
        let offset: u64 = offset.parse().map_err(|_| invalid())?;
        if let Some(start) = start {
            return read_range(reader, start, offset).map(Some);
        }
        if entry.trim_end() == name {
            start = Some(offset);
        }
    }
    start
        .map(|start| read_range(reader, start, total_size))
        .transpose()
}

fn read_range(mut reader: BufReader<File>, start: u64, end: u64) -> Result<Vec<u8>> {
    let mut contents = vec![0; end.saturating_sub(start) as usize];
    reader.seek(SeekFrom::Start(start))?;
    reader.read_exact(&mut contents)?;
    Ok(contents)
}

/// The source of the encyclopedia, from the `data` that C's `makedefs` made of
/// it: names of entries, each followed by the place and the number of lines of
/// the text, and then all texts.
pub(crate) fn encyclopedia_source(compiled: &[u8]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(compiled);
    // The first line warns not to edit the file.
    let (_, rest) = text.split_once('\n')?;
    let (start, index) = rest.split_once('\n')?;
    let start = usize::from_str_radix(start.trim(), 16).ok()?;
    let texts = compiled.get(start..)?;
    let mut source = Vec::new();
    for line in index.lines() {
        if line.starts_with('.') {
            return Some(source);
        }
        if line.starts_with(|c: char| c.is_ascii_digit()) {
            let (offset, count) = line.split_once(',')?;
            let lines = texts
                .get(offset.parse().ok()?..)?
                .split_inclusive(|&b| b == b'\n');
            for line in lines.take(count.trim().parse().ok()?) {
                source.extend_from_slice(line);
            }
        } else {
            source.extend_from_slice(line.as_bytes());
            source.push(b'\n');
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_are_read() {
        let directory = std::env::temp_dir().join(format!("nethack-data-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("a directory");
        let names = "nDirectory        0\nnone       97\nntwo      101\n";
        let header = format!("  1        3       20       97      106\n{names}");
        let archive = format!("{header:<97}1st\n2nd\n\n");
        std::fs::write(directory.join(ARCHIVE), &archive).expect("an archive");
        std::fs::write(directory.join("three"), "3rd\n").expect("a file");
        let text = |name| read(&directory, name).ok();
        assert_eq!(text("one").as_deref(), Some(&b"1st\n"[..]));
        assert_eq!(text("two").as_deref(), Some(&b"2nd\n\n"[..]));
        assert_eq!(text("three").as_deref(), Some(&b"3rd\n"[..]));
        assert_eq!(text("four"), None);
        std::fs::remove_dir_all(&directory).expect("it can be removed");
    }

    #[test]
    fn encyclopedia_is_restored() {
        let compiled =
            b"# don't edit\n00000029\nant\n~bee\n0,2\ncat\n8,1\n.\n12,0\n\tA.\n\tB.\n\tC.\n";
        let start = compiled
            .windows(4)
            .position(|text| text == b"\tA.\n")
            .expect("a text");
        let compiled =
            String::from_utf8_lossy(compiled).replace("00000029", &format!("{start:08x}"));
        let source = encyclopedia_source(compiled.as_bytes()).expect("a source");
        assert_eq!(source, b"ant\n~bee\n\tA.\n\tB.\ncat\n\tC.\n");
    }
}
