// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from isaac64.c, unixmain.c and rnd.c. The
// Git history records each change and its date.
//
// Written by Timothy B. Terriberry (tterribe@xiph.org) 1999-2009 CC0 (Public
//     domain) - see http://creativecommons.org/publicdomain/zero/1.0/ for
//     details. Based on the public domain ISAAC implementation by Robert J.
//     Jenkins Jr.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) 2004 by Robert Patrick Rankin
// NetHack may be freely redistributed.  See license for details.

//! NetHack's ISAAC64 random number generator and core dice helpers.
//!
//! This is a direct port of `src/isaac64.c` and the applicable parts of
//! `src/rnd.c` from NetHack 5.0.0. All arithmetic intentionally wraps at 64
//! bits, as it does in the C implementation.

use std::panic::Location;

const SIZE_LOG: u32 = 8;
const SIZE: usize = 1 << SIZE_LOG;
const MAX_SEED_SIZE: usize = SIZE << 3;
const GOLDEN_RATIO: u64 = 0x9e37_79b9_7f4a_7c13;

/// ISAAC64 state; the original C type is `isaac64_ctx`.
pub struct Isaac64 {
    n: usize,
    r: [u64; SIZE],
    m: [u64; SIZE],
    a: u64,
    b: u64,
    c: u64,
}

impl Isaac64 {
    /// Creates a freshly initialized generator from the supplied seed bytes.
    /// C: isaac64.c:isaac64_init()
    pub fn new(seed: &[u8]) -> Self {
        let mut context = Self {
            n: 0,
            r: [0; SIZE],
            m: [0; SIZE],
            a: 0,
            b: 0,
            c: 0,
        };
        context.reseed(seed);
        context
    }

    /// Mixes additional entropy into this generator without resetting it.
    /// C: isaac64.c:isaac64_reseed()
    pub fn reseed(&mut self, seed: &[u8]) {
        let seed = &seed[..seed.len().min(MAX_SEED_SIZE)];
        let (chunks, remainder) = seed.as_chunks::<8>();
        let mut index = 0;

        for chunk in chunks {
            self.r[index] ^= u64::from_le_bytes(*chunk);
            index += 1;
        }
        if !remainder.is_empty() {
            let mut value = 0_u64;
            for (shift, byte) in remainder.iter().enumerate() {
                value |= u64::from(*byte) << (shift * 8);
            }
            self.r[index] ^= value;
        }

        let mut x = [GOLDEN_RATIO; 8];
        for _ in 0..4 {
            Self::mix(&mut x);
        }

        for block in 0..(SIZE / 8) {
            let offset = block * 8;
            for lane in 0..8 {
                x[lane] = x[lane].wrapping_add(self.r[offset + lane]);
            }
            Self::mix(&mut x);
            self.m[offset..offset + 8].copy_from_slice(&x);
        }

        for block in 0..(SIZE / 8) {
            let offset = block * 8;
            for lane in 0..8 {
                x[lane] = x[lane].wrapping_add(self.m[offset + lane]);
            }
            Self::mix(&mut x);
            self.m[offset..offset + 8].copy_from_slice(&x);
        }

        self.update();
    }

    /// Returns the next random 64-bit value.
    /// C: isaac64.c:isaac64_next_uint64()
    pub fn next_u64(&mut self) -> u64 {
        if self.n == 0 {
            self.update();
        }
        self.n -= 1;
        self.r[self.n]
    }

    /// C: isaac64.c:lower_bits()
    fn lower_bits(x: u64) -> usize {
        ((x & (((SIZE as u64) - 1) << 3)) >> 3) as usize
    }

    /// C: isaac64.c:upper_bits()
    fn upper_bits(y: u64) -> usize {
        ((y >> (SIZE_LOG + 3)) & ((SIZE as u64) - 1)) as usize
    }

    /// C: isaac64.c:isaac64_update()
    fn update(&mut self) {
        self.c = self.c.wrapping_add(1);
        self.b = self.b.wrapping_add(self.c);

        for index in 0..(SIZE / 2) {
            self.update_step(index, index + SIZE / 2);
        }
        for index in (SIZE / 2)..SIZE {
            self.update_step(index, index - SIZE / 2);
        }

        self.n = SIZE;
    }

    fn update_step(&mut self, index: usize, other: usize) {
        let x = self.m[index];
        self.a = match index % 4 {
            0 => !(self.a ^ (self.a << 21)),
            1 => self.a ^ (self.a >> 5),
            2 => self.a ^ (self.a << 12),
            3 => self.a ^ (self.a >> 33),
            _ => unreachable!("index modulo four is always in range"),
        };
        self.a = self.a.wrapping_add(self.m[other]);

        let y = self.m[Self::lower_bits(x)]
            .wrapping_add(self.a)
            .wrapping_add(self.b);
        self.m[index] = y;
        self.b = self.m[Self::upper_bits(y)].wrapping_add(x);
        self.r[index] = self.b;
    }

    /// C: isaac64.c:isaac64_mix()
    fn mix(x: &mut [u64; 8]) {
        const SHIFTS: [u32; 8] = [9, 9, 23, 15, 14, 20, 17, 14];

        for index in 0..8 {
            x[index] = x[index].wrapping_sub(x[(index + 4) & 7]);
            let shifted = if index % 2 == 0 {
                x[(index + 7) & 7] >> SHIFTS[index]
            } else {
                x[(index + 7) & 7] << SHIFTS[index]
            };
            x[(index + 5) & 7] ^= shifted;
            x[(index + 7) & 7] = x[(index + 7) & 7].wrapping_add(x[index]);
        }
    }
}

/// One core RNG draw, recorded for comparison with the C oracle's trace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RngDraw {
    pub bound: i32,
    pub result: i32,
    /// The Rust call site; the C trace records the calling function instead.
    pub caller: &'static Location<'static>,
}

/// C `RND(x)` for a raw draw `r`: `r % x` with `x` converted to the
/// unsigned 64-bit type, then truncated to `int`.
///
/// 5.0.0 is a released build, so `rn2()` and friends do not reject `x <= 0`
/// (upstream bug UB-004). A negative `x` wraps to a huge divisor and returns
/// the draw itself, truncated. `x == 0` divides by zero: aarch64 `udiv`
/// gives 0, so the remainder is the draw itself, while x86-64 traps.
fn modulo(r: u64, x: i32) -> i32 {
    let divisor = i64::from(x) as u64;
    let remainder = if divisor != 0 {
        r % divisor
    } else if cfg!(target_arch = "aarch64") {
        r
    } else {
        panic!("RND(0): the C build divides by zero here (UB-004)");
    };
    remainder as i32
}

/// The separate gameplay and display generators used by `src/rnd.c`.
///
/// In the context of porting `rnd.c`, facing callers that can pass C a zero
/// or negative bound (UB-004), we decided for `i32` bounds and results with
/// C's `RND()` arithmetic (see [`modulo`]) and neglected a `u32` API that
/// rejects such bounds, to make the same draws with the same results as C
/// in every case, accepting `as` conversions where a result indexes a Rust
/// collection.
pub struct GameRng {
    core: Isaac64,
    display: Isaac64,
    trace: Option<Vec<RngDraw>>,
    /// Labels placed in the trace, with the number of draws before each.
    marks: Vec<(usize, &'static str)>,
    /// New seeds come from the system each time, not from the caller.
    pub uses_system_seeds: bool,
}

/// A seed that nobody can guess.
/// C: unixmain.c:sys_random_seed()
pub fn system_seed() -> u64 {
    let mut bytes = [0u8; 8];
    // C's hints files choose these.
    let source = if cfg!(target_os = "linux") {
        "/dev/urandom"
    } else {
        "/dev/random"
    };
    let read = std::fs::File::open(source)
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut bytes));
    match read {
        Ok(()) => u64::from_le_bytes(bytes),
        // C falls back on the time too.
        Err(_) => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos() as u64),
    }
}

impl GameRng {
    /// Creates independent core and display streams from numeric seeds.
    ///
    /// NetHack serializes `unsigned long` little-endian on the supported
    /// 64-bit Unix platforms.
    /// C: rnd.c:init_isaac64()
    pub fn new(core_seed: u64, display_seed: u64) -> Self {
        Self {
            core: Isaac64::new(&core_seed.to_le_bytes()),
            display: Isaac64::new(&display_seed.to_le_bytes()),
            trace: None,
            marks: Vec::new(),
            uses_system_seeds: false,
        }
    }

    /// The generator behind `stream`; C finds it by function pointer.
    /// C: rnd.c:whichrng()
    fn stream_mut(&mut self, stream: RngStream) -> &mut Isaac64 {
        match stream {
            RngStream::Core => &mut self.core,
            RngStream::Display => &mut self.display,
        }
    }

    /// Restarts `stream` from `seed`.
    /// C: rnd.c:set_random()
    /// C: rnd.c:init_isaac64()
    pub fn set_random(&mut self, seed: u64, stream: RngStream) {
        *self.stream_mut(stream) = Isaac64::new(&seed.to_le_bytes());
    }

    /// Seeds `stream` from the platform's seed source (C
    /// `sys_random_seed()`).
    /// C: rnd.c:init_random()
    pub fn init_random(&mut self, stream: RngStream, sys_random_seed: impl FnOnce() -> u64) {
        let seed = if self.uses_system_seeds {
            system_seed()
        } else {
            sys_random_seed()
        };
        self.set_random(seed, stream);
    }

    /// Reseeds `stream` only when the platform's seeds are unguessable
    /// (C `has_strong_rngseed`); otherwise the seed source is not called.
    /// C: rnd.c:reseed_random()
    pub fn reseed_random(
        &mut self,
        stream: RngStream,
        has_strong_rngseed: bool,
        sys_random_seed: impl FnOnce() -> u64,
    ) {
        if has_strong_rngseed {
            self.init_random(stream, sys_random_seed);
        }
    }

    /// Records every later core draw, like the C oracle's `RND()` trace.
    /// The display stream is not recorded, as in C.
    pub fn start_trace(&mut self) {
        self.trace = Some(Vec::new());
        self.marks.clear();
    }

    /// Stops recording and returns the draws made since
    /// [`GameRng::start_trace`].
    pub fn take_trace(&mut self) -> Vec<RngDraw> {
        self.marks.clear();
        self.trace.take().unwrap_or_default()
    }

    /// Places a label, such as "begin mklev", in the trace where the C
    /// oracle's trace has one (`nhrs_rng_trace_mark()`, oracle patches 0002
    /// and 0003), so traces can be compared a part at a time.
    pub fn trace_mark(&mut self, label: &'static str) {
        if let Some(trace) = &self.trace {
            self.marks.push((trace.len(), label));
        }
    }

    /// Stops recording and returns the trace in the C oracle's format: one
    /// "BOUND RESULT CALLER" line per draw, with "# LABEL" lines where
    /// [`GameRng::trace_mark`] placed them.
    pub fn take_trace_text(&mut self) -> String {
        use std::fmt::Write as _;
        let marks = std::mem::take(&mut self.marks);
        let draws = self.take_trace();
        let mut marks = marks.into_iter().peekable();
        let mut text = String::new();
        for (index, draw) in draws.iter().enumerate() {
            while let Some((_, label)) = marks.next_if(|&(at, _)| at == index) {
                writeln!(text, "# {label}").expect("writing to a String");
            }
            writeln!(
                text,
                "{} {} {}:{}",
                draw.bound,
                draw.result,
                draw.caller.file(),
                draw.caller.line()
            )
            .expect("writing to a String");
        }
        for (_, label) in marks {
            writeln!(text, "# {label}").expect("writing to a String");
        }
        text
    }

    /// One core draw reduced by `bound`. Every core draw goes through here,
    /// so this is where tracing happens.
    /// C: rnd.c:RND()
    #[track_caller]
    fn core_draw(&mut self, bound: i32) -> i32 {
        let result = modulo(self.core.next_u64(), bound);
        if let Some(trace) = &mut self.trace {
            trace.push(RngDraw {
                bound,
                result,
                caller: Location::caller(),
            });
        }
        result
    }

    /// `0 <= below(x) < x` for positive `x`.
    /// C: rnd.c:rn2()
    #[track_caller]
    pub fn below(&mut self, bound: i32) -> i32 {
        self.core_draw(bound)
    }

    /// `base + below(range)`, the C `rn1()` macro.
    #[track_caller]
    pub fn range(&mut self, range: i32, base: i32) -> i32 {
        self.below(range) + base
    }

    /// `1 <= roll(x) <= x` for positive `x`.
    /// C: rnd.c:rnd()
    #[track_caller]
    pub fn roll(&mut self, bound: i32) -> i32 {
        self.core_draw(bound) + 1
    }

    /// Rolls `count` dice with `sides` sides: `count <= dice() <= count * sides`.
    /// C: rnd.c:d()
    #[track_caller]
    pub fn dice(&mut self, count: i32, sides: i32) -> i32 {
        // C loops `while (n--)`, which for a negative count runs until
        // signed overflow, undefined behaviour (UB-004).
        assert!(
            count >= 0,
            "d({count}, {sides}): negative dice count (UB-004)"
        );
        let mut total = count;
        for _ in 0..count {
            total += self.core_draw(sides);
        }
        total
    }

    /// `0 <= luck_adjusted(x) < x`, adjusted by `luck` (C `Luck`, `u.uluck +
    /// u.moreluck`): good luck pulls the result towards 0, bad luck towards
    /// `x - 1`.
    /// C: rnd.c:rnl()
    #[track_caller]
    pub fn luck_adjusted(&mut self, bound: i32, luck: i32) -> i32 {
        let mut adjustment = luck;
        if bound <= 15 {
            // Luck / 3, rounded away from 0.
            adjustment = (adjustment.abs() + 1) / 3 * adjustment.signum();
        }
        let mut result = self.core_draw(bound);
        if adjustment != 0 && self.below(37 + adjustment.abs()) != 0 {
            result -= adjustment;
            if result < 0 {
                result = 0;
            } else if result >= bound {
                result = bound - 1;
            }
        }
        result
    }

    /// `1 <= exponential(x) <= max(experience_level / 3, 5)`: counts
    /// consecutive `below(x)` zeros. `experience_level` is the hero's
    /// experience level (C `u.ulevel`).
    /// C: rnd.c:rne()
    #[track_caller]
    pub fn exponential(&mut self, bound: i32, experience_level: i32) -> i32 {
        let limit = if experience_level < 15 {
            5
        } else {
            experience_level / 3
        };
        let mut result = 1;
        while result < limit && self.below(bound) == 0 {
            result += 1;
        }
        result
    }

    /// Scales `i` up or down by a random factor that is usually near 1.
    /// `experience_level` is the hero's experience level, for `exponential()`.
    /// C: rnd.c:rnz()
    #[track_caller]
    pub fn rnz_distribution(&mut self, i: i32, experience_level: i32) -> i32 {
        // C computes in long, which is 64-bit on every lane.
        let mut x = i64::from(i);
        let mut tmp: i64 = 1000;
        tmp += i64::from(self.below(1000));
        tmp *= i64::from(self.exponential(4, experience_level));
        if self.below(2) != 0 {
            x *= tmp;
            x /= 1000;
        } else {
            x *= 1000;
            x /= tmp;
        }
        x as i32
    }

    /// Shuffles `indices` in place (a Fisher-Yates shuffle from the end).
    /// C: rnd.c:shuffle_int_array()
    #[track_caller]
    pub fn shuffle_int_array(&mut self, indices: &mut [i32]) {
        for i in (1..indices.len()).rev() {
            let swap = self.below(i as i32 + 1) as usize;
            if swap != i {
                indices.swap(i, swap);
            }
        }
    }

    /// The display-only stream, which gameplay never reads.
    /// C: rnd.c:rn2_on_display_rng()
    pub fn below_on_display_rng(&mut self, bound: i32) -> i32 {
        modulo(self.display.next_u64(), bound)
    }

    /// `1 <= rnd_on_display_rng(x) <= x` on the display-only stream.
    /// C: rnd.c:rnd_on_display_rng()
    pub fn roll_on_display_rng(&mut self, bound: i32) -> i32 {
        self.below_on_display_rng(bound) + 1
    }
}

/// The two generators of `rnd.c`; C names one by passing `rn2` or
/// `rn2_on_display_rng` to the seeding functions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RngStream {
    Core,
    Display,
}

/// Whether C, as built on this lane, evaluates a call's arguments right to
/// left. The order is unspecified in C; GCC on x86-64 goes right to left,
/// and the arm64 compilers of the other lanes left to right. Where a C call
/// draws from the RNG in more than one argument, the port draws in this
/// order.
///
/// Upstream bug UB-022 (docs/upstream-bugs.md).
pub(crate) const C_ARGS_RIGHT_TO_LEFT: bool = cfg!(target_arch = "x86_64");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_records_core_draws_at_their_call_sites() {
        let mut rng = GameRng::new(0, 0);
        rng.below(100);
        rng.start_trace();
        let line = line!() + 1;
        let first = rng.roll(100);
        rng.dice(2, 6);
        rng.below_on_display_rng(100);
        let trace = rng.take_trace();

        let draws: Vec<(i32, i32)> = trace.iter().map(|draw| (draw.bound, draw.result)).collect();
        assert_eq!(draws[0], (100, first - 1), "rnd records the rn2 draw");
        assert_eq!(
            draws.iter().map(|draw| draw.0).collect::<Vec<_>>(),
            [100, 6, 6]
        );
        assert_eq!(trace[0].caller.file(), file!());
        assert_eq!(trace[0].caller.line(), line);
        assert_eq!(trace[1].caller.line(), line + 1);

        rng.below(10);
        assert!(rng.take_trace().is_empty(), "take_trace stops recording");
    }

    #[test]
    fn dice_use_the_core_stream() {
        let mut rng = GameRng::new(0, 1);
        let mut direct = GameRng::new(0, 2);
        let expected = 3 + direct.below(6) + direct.below(6) + direct.below(6);
        assert_eq!(rng.dice(3, 6), expected);
        assert_eq!(
            rng.below_on_display_rng(100),
            GameRng::new(0, 1).below_on_display_rng(100),
            "dice leave the display stream alone"
        );
    }
}
