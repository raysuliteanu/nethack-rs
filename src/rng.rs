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
    pub bound: u32,
    pub result: u32,
    /// The Rust call site; the C trace records the calling function instead.
    pub caller: &'static Location<'static>,
}

/// The separate gameplay and display generators used by `src/rnd.c`.
pub struct GameRng {
    core: Isaac64,
    display: Isaac64,
    trace: Option<Vec<RngDraw>>,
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
        }
    }

    /// Records every later core draw, like the C oracle's `RND()` trace.
    /// The display stream is not recorded, as in C.
    pub fn start_trace(&mut self) {
        self.trace = Some(Vec::new());
    }

    /// Stops recording and returns the draws made since
    /// [`GameRng::start_trace`].
    pub fn take_trace(&mut self) -> Vec<RngDraw> {
        self.trace.take().unwrap_or_default()
    }

    /// Returns a value in `0..bound`, equivalent to C `rn2()`.
    ///
    /// Every core draw goes through here, so this is where tracing happens.
    /// C: rnd.c:rn2()
    /// C: rnd.c:RND()
    #[track_caller]
    pub fn rn2(&mut self, bound: u32) -> u32 {
        assert!(bound > 0, "rn2 requires a positive bound");
        let result = (self.core.next_u64() % u64::from(bound)) as u32;
        if let Some(trace) = &mut self.trace {
            trace.push(RngDraw {
                bound,
                result,
                caller: Location::caller(),
            });
        }
        result
    }

    /// Returns `base + rn2(range)`, equivalent to the C `rn1()` macro.
    #[track_caller]
    pub fn rn1(&mut self, range: u32, base: i32) -> i32 {
        base + self.rn2(range) as i32
    }

    /// Returns a value in `1..=bound`, equivalent to C `rnd()`.
    /// C: rnd.c:rnd()
    #[track_caller]
    pub fn rnd(&mut self, bound: u32) -> u32 {
        self.rn2(bound) + 1
    }

    /// Rolls `count` dice with `sides` sides, equivalent to C `d()`.
    /// C: rnd.c:d()
    #[track_caller]
    pub fn d(&mut self, count: u32, sides: u32) -> u32 {
        assert!(sides > 0, "dice require a positive side count");
        let mut result = count;
        for _ in 0..count {
            result += self.rn2(sides);
        }
        result
    }

    /// Uses the independent display-only stream, equivalent to
    /// `rn2_on_display_rng()`.
    /// C: rnd.c:rn2_on_display_rng()
    pub fn rn2_on_display_rng(&mut self, bound: u32) -> u32 {
        assert!(bound > 0, "display rn2 requires a positive bound");
        (self.display.next_u64() % u64::from(bound)) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Generated with the pinned NetHack 5.0.0 src/isaac64.c.
    const ZERO_SEED_VALUES: [u64; 8] = [
        0x9d39_247e_3377_6d41,
        0x2af7_3980_05aa_a5c7,
        0x44db_0150_2462_3547,
        0x9c15_f73e_62a7_6ae2,
        0x7583_4465_489c_0c89,
        0x3290_ac3a_2030_01bf,
        0x0fbb_ad1f_6104_2279,
        0xe83a_908f_f2fb_60ca,
    ];
    const BYTE_SEED_VALUES: [u64; 8] = [
        0x6ec0_5a2b_97ac_8fe1,
        0xa4c9_f7c4_f52a_b388,
        0xbcdc_bb2a_f871_9f92,
        0x808c_3838_4df7_803a,
        0x0183_9bc8_c983_007a,
        0x0ad7_e125_25b8_322c,
        0x33bf_2061_822d_351e,
        0xc574_7de2_fcf5_2f44,
    ];

    #[test]
    fn isaac64_matches_c_with_zero_seed() {
        let mut rng = Isaac64::new(&0_u64.to_le_bytes());
        for expected in ZERO_SEED_VALUES {
            assert_eq!(rng.next_u64(), expected);
        }
    }

    #[test]
    fn isaac64_matches_c_with_little_endian_seed() {
        let mut rng = Isaac64::new(&0x0102_0304_0506_0708_u64.to_le_bytes());
        for expected in BYTE_SEED_VALUES {
            assert_eq!(rng.next_u64(), expected);
        }
    }

    #[test]
    fn modulo_stream_matches_c_and_display_stream_is_independent() {
        let mut rng = GameRng::new(0, 0);
        for expected in ZERO_SEED_VALUES {
            assert_eq!(rng.core.next_u64(), expected);
        }

        let expected_modulo = [8, 89, 4, 69, 50, 17, 5, 76];
        for expected in expected_modulo {
            assert_eq!(rng.rn2(100), expected);
        }
        assert_eq!(rng.rnd(100), 18);

        for expected in ZERO_SEED_VALUES {
            assert_eq!(rng.display.next_u64(), expected);
        }
        assert_eq!(rng.rn2_on_display_rng(100), 8);
    }

    #[test]
    fn trace_records_core_draws_at_their_call_sites() {
        let mut rng = GameRng::new(0, 0);
        rng.rn2(100);
        rng.start_trace();
        let line = line!() + 1;
        let first = rng.rnd(100);
        rng.d(2, 6);
        rng.rn2_on_display_rng(100);
        let trace = rng.take_trace();

        let draws: Vec<(u32, u32)> = trace.iter().map(|draw| (draw.bound, draw.result)).collect();
        assert_eq!(draws[0], (100, first - 1), "rnd records the rn2 draw");
        assert_eq!(
            draws.iter().map(|draw| draw.0).collect::<Vec<_>>(),
            [100, 6, 6]
        );
        assert_eq!(trace[0].caller.file(), file!());
        assert_eq!(trace[0].caller.line(), line);
        assert_eq!(trace[1].caller.line(), line + 1);

        rng.rn2(10);
        assert!(rng.take_trace().is_empty(), "take_trace stops recording");
    }

    #[test]
    fn dice_use_the_core_stream() {
        let mut rng = GameRng::new(0, 1);
        let mut direct = GameRng::new(0, 2);
        let expected = 3 + direct.rn2(6) + direct.rn2(6) + direct.rn2(6);
        assert_eq!(rng.d(3, 6), expected);
        assert_eq!(rng.rn2_on_display_rng(100), 45);
    }
}
