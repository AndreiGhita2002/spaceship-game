/// Small random number generator (splitmix64). The same seed gives the same numbers everywhere.
pub struct Rng(pub u64);

impl Rng {
    /// For something that belongs to a seed, like one of several children. Different purposes get
    /// unrelated numbers, so using more of them for one doesn't change the others.
    pub fn of(seed: u64, purpose: u64) -> Self {
        Self(Self(seed ^ Self(purpose).bits()).bits())
    }

    /// Any number at all.
    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0..1
    pub fn unit(&mut self) -> f32 {
        (self.bits() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A whole number below `end`, which can't be 0.
    pub fn below(&mut self, end: u32) -> u32 {
        (self.bits() % u64::from(end)) as u32
    }

    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.unit()
    }
}
