//! The style of the picture: effects put over the finished scene by `post.wgsl`. Only visual.

use glam::{Vec3, vec3};
use sim::Biome;

/// Where to draw with few shades and a pattern in between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dither {
    Off,
    /// Only what the player can't see.
    Unseen,
    Everything,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pattern {
    /// Ordered, like old computers.
    Grid,
    /// Like the hatching of ink drawings.
    Lines,
    /// Like worn film.
    Noise,
}

/// Which colours the picture is pulled towards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Palette {
    /// Whatever belongs to the biome.
    Biome,
    Plain,
    Ink,
    Phosphor,
    Rust,
    Spice,
}

/// From dark to bright, and for what is out of sight.
pub struct Colors {
    pub dark: Vec3,
    pub middle: Vec3,
    pub bright: Vec3,
    pub unseen: Vec3,
}

/// Starting points, which can then be changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    /// What the game normally looks like.
    Standard,
    /// No effects at all.
    Clean,
    /// The game's own colours, but pixelated, with a pattern over what is out of sight.
    Pixels,
    /// After Lethal Company: big pixels, few shades, dirty yellow.
    Salvage,
    /// After Blame!: ink on paper. Only strong colours are left.
    Ink,
    /// After Alien: green screens, film grain and dark corners.
    Nostromo,
    /// After Dune: everything is dust and glare.
    Spice,
}

pub trait Choice: Copy + PartialEq + std::fmt::Debug + 'static {
    const ALL: &'static [Self];

    /// Only for the command line.
    #[cfg(not(target_arch = "wasm32"))]
    fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|one| format!("{one:?}").eq_ignore_ascii_case(name))
    }
}

impl Choice for Dither {
    const ALL: &'static [Self] = &[Self::Off, Self::Unseen, Self::Everything];
}

impl Choice for Pattern {
    const ALL: &'static [Self] = &[Self::Grid, Self::Lines, Self::Noise];
}

impl Choice for Palette {
    const ALL: &'static [Self] =
        &[Self::Biome, Self::Plain, Self::Ink, Self::Phosphor, Self::Rust, Self::Spice];
}

impl Choice for Style {
    const ALL: &'static [Self] = &[
        Self::Standard,
        Self::Clean,
        Self::Pixels,
        Self::Salvage,
        Self::Ink,
        Self::Nostromo,
        Self::Spice,
    ];
}

/// Everything about the style. Effects go from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// How large pixels are, on a screen that is 800 high.
    pub pixels: f32,
    pub dither: Dither,
    pub pattern: Pattern,
    /// How many shades dithering leaves.
    pub shades: f32,
    pub palette: Palette,
    /// How much of the palette to use.
    pub tint: f32,
    /// Never where it is safe.
    pub contrast: f32,
    pub outline: f32,
    pub glow: f32,
    pub grain: f32,
    pub scanlines: f32,
    /// Colours come apart towards the edges, as in cheap lenses. Never where it is safe.
    pub fringe: f32,
    pub vignette: f32,
    /// How strong the effects are where it is safe, compared to elsewhere.
    pub aboard: f32,
    /// Effects that are switched off but keep their strength for later. Numbered like `numbers`,
    /// and then `DITHER`.
    pub off: [bool; DITHER + 1],
}

/// Where dithering is in `Look::off`.
const DITHER: usize = 11;

impl Default for Look {
    fn default() -> Self {
        Self::new(Style::Standard)
    }
}

impl Look {
    pub fn new(style: Style) -> Self {
        let clean = Self {
            pixels: 1.0,
            dither: Dither::Off,
            pattern: Pattern::Grid,
            shades: 8.0,
            palette: Palette::Biome,
            tint: 0.0,
            contrast: 0.0,
            outline: 0.0,
            glow: 0.0,
            grain: 0.0,
            scanlines: 0.0,
            fringe: 0.0,
            vignette: 0.0,
            aboard: 0.4,
            off: [false; DITHER + 1],
        };
        match style {
            Style::Standard => {
                let mut look = Self {
                    pixels: 2.0,
                    dither: Dither::Unseen,
                    pattern: Pattern::Noise,
                    tint: 0.3,
                    contrast: 0.25,
                    outline: 0.3,
                    glow: 0.13,
                    grain: 0.13,
                    scanlines: 0.72,
                    fringe: 0.1,
                    vignette: 0.5,
                    ..clean
                };
                // Ready to be switched on. The tint waits for the biomes to be finished.
                let off = ["tint", "outline", "glow", "scanlines"];
                look.off = std::array::from_fn(|i| {
                    look.numbers().get(i).is_some_and(|(name, ..)| off.contains(name))
                });
                look
            }
            Style::Clean => clean,
            Style::Pixels => Self {
                pixels: 3.0,
                dither: Dither::Unseen,
                outline: 0.35,
                glow: 0.25,
                vignette: 0.3,
                ..clean
            },
            Style::Salvage => Self {
                pixels: 3.0,
                dither: Dither::Everything,
                shades: 7.0,
                palette: Palette::Rust,
                tint: 0.6,
                contrast: 0.25,
                outline: 0.6,
                glow: 0.2,
                grain: 0.25,
                vignette: 0.55,
                ..clean
            },
            Style::Ink => Self {
                pixels: 2.0,
                dither: Dither::Everything,
                pattern: Pattern::Lines,
                shades: 4.0,
                palette: Palette::Ink,
                tint: 1.0,
                contrast: 0.35,
                outline: 1.0,
                aboard: 0.7,
                ..clean
            },
            Style::Nostromo => Self {
                pixels: 2.0,
                dither: Dither::Unseen,
                pattern: Pattern::Noise,
                shades: 6.0,
                palette: Palette::Phosphor,
                tint: 0.65,
                contrast: 0.2,
                glow: 0.6,
                grain: 0.5,
                scanlines: 0.45,
                fringe: 0.5,
                vignette: 0.8,
                ..clean
            },
            Style::Spice => Self {
                pixels: 2.0,
                dither: Dither::Everything,
                pattern: Pattern::Noise,
                shades: 10.0,
                palette: Palette::Spice,
                tint: 0.8,
                glow: 0.8,
                grain: 0.35,
                vignette: 0.4,
                ..clean
            },
        }
    }

    /// All numbers, with their names and what they can be.
    pub fn numbers(&mut self) -> [(&'static str, &mut f32, std::ops::RangeInclusive<f32>); DITHER] {
        [
            ("pixels", &mut self.pixels, 1.0..=8.0),
            ("shades", &mut self.shades, 2.0..=16.0),
            ("tint", &mut self.tint, 0.0..=1.0),
            ("contrast", &mut self.contrast, 0.0..=1.0),
            ("outline", &mut self.outline, 0.0..=1.0),
            ("glow", &mut self.glow, 0.0..=1.0),
            ("grain", &mut self.grain, 0.0..=1.0),
            ("scanlines", &mut self.scanlines, 0.0..=1.0),
            ("fringe", &mut self.fringe, 0.0..=1.0),
            ("vignette", &mut self.vignette, 0.0..=1.0),
            ("aboard", &mut self.aboard, 0.0..=1.0),
        ]
    }

    /// The value that does nothing, and a good one to start with. Not everything is an effect.
    fn switch(name: &str) -> Option<(f32, f32)> {
        match name {
            "shades" => None,
            "pixels" => Some((1.0, 3.0)),
            "aboard" => Some((1.0, 0.4)),
            _ => Some((0.0, 0.5)),
        }
    }

    /// Is this one of `numbers` switched on? `None` if it can't be switched.
    pub fn is_on(&self, i: usize) -> Option<bool> {
        let mut copy = *self;
        let (name, value, _) = &copy.numbers()[i];
        Self::switch(name).map(|(nothing, _)| **value != nothing && !self.off[i])
    }

    pub fn turn(&mut self, i: usize, on: bool) {
        self.off[i] = !on;
        let (name, value, _) = &mut self.numbers()[i];
        if let Some((nothing, usual)) = Self::switch(name)
            && on
            && **value == nothing
        {
            **value = usual;
        }
    }

    pub fn is_dithered(&self) -> bool {
        self.dither != Dither::Off && !self.off[DITHER]
    }

    pub fn turn_dither(&mut self, on: bool) {
        self.off[DITHER] = !on;
        if on && self.dither == Dither::Off {
            self.dither = Dither::Unseen;
        }
    }

    /// What to draw: without the effects that are switched off.
    pub fn shown(mut self) -> Self {
        let off = std::mem::take(&mut self.off);
        for ((name, value, _), off) in self.numbers().into_iter().zip(off) {
            if let Some((nothing, _)) = Self::switch(name)
                && off
            {
                *value = nothing;
            }
        }
        if off[DITHER] {
            self.dither = Dither::Off;
        }
        self
    }

    /// Changes something by its name. Only for the command line.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        fn choose<T: Choice>(slot: &mut T, name: &str) -> Result<(), String> {
            *slot = T::named(name).ok_or(format!("'{name}' is not one of {:?}", T::ALL))?;
            Ok(())
        }
        match name {
            "dither" => {
                self.off[DITHER] = false;
                return choose(&mut self.dither, value);
            }
            "pattern" => return choose(&mut self.pattern, value),
            "palette" => return choose(&mut self.palette, value),
            _ => {}
        }
        let mut numbers = self.numbers();
        let i = numbers
            .iter()
            .position(|(other, ..)| *other == name)
            .ok_or(format!("there is no effect called '{name}'"))?;
        let (_, slot, range) = &mut numbers[i];
        let value: f32 = value.parse().map_err(|_| format!("'{value}' is not a number"))?;
        if !range.contains(&value) {
            return Err(format!("{name} must be from {} to {}", range.start(), range.end()));
        }
        **slot = value;
        self.off[i] = false;
        Ok(())
    }

    /// How strong everything is, by how dangerous it is here: 0 is safe and 1 is not.
    pub fn strength(&self, danger: f32) -> f32 {
        self.aboard + (1.0 - self.aboard) * danger
    }

    /// Side of the pixels on a screen of this height. Always whole, so that all are the same size.
    pub fn block(&self, height: u32) -> u32 {
        // Without pixelation, use all that the screen has.
        if self.pixels <= 1.0 {
            return 1;
        }
        ((self.pixels * height as f32 / 800.0).round() as u32).max(1)
    }

    /// How to fill a screen with a scene that has at most `scale` (0..1) as many pixels each way.
    /// Pixelated scenes always have whole pixels, so there the scale can only make them larger.
    pub fn grid(&self, screen: [u32; 2], scale: f32) -> Grid {
        let scale = scale.clamp(0.1, 1.0);
        let block = self.block(screen[1]);
        if block == 1 {
            let scene = screen.map(|side| ((side as f32 * scale).round() as u32).max(1));
            return Grid { block, scene, cells: screen };
        }
        let block = block.max((1.0 / scale).round() as u32);
        let scene = screen.map(|side| side.div_ceil(block));
        Grid { block, scene, cells: scene }
    }
}

/// See `Look::grid`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// Side of the pixels that the player sees, in those of the screen.
    pub block: u32,
    /// Size of the scene.
    pub scene: [u32; 2],
    /// How many blocks cover the screen. More than the scene has if that is scaled up smoothly.
    pub cells: [u32; 2],
}

impl Grid {
    /// Is the scene as sharp as the screen?
    pub fn is_sharp(&self) -> bool {
        self.block == 1 && self.scene == self.cells
    }

    /// Size of everything that is as sharp as the screen. The last blocks can stick out of it.
    pub fn covered(&self) -> [u32; 2] {
        self.cells.map(|side| side * self.block)
    }
}

impl Palette {
    /// The tint of a biome. Placeholders, until the biomes are finished.
    fn of(biome: Biome) -> Self {
        match biome {
            Biome::Towers => Self::Ink,
            Biome::Concrete | Biome::MaintenanceAccess => Self::Rust,
            Biome::Space | Biome::Debug | Biome::Outside => Self::Phosphor,
        }
    }

    /// As they look on screen.
    pub fn colors(self, biome: Biome) -> Colors {
        let colors = |dark, middle, bright, unseen| Colors { dark, middle, bright, unseen };
        match self {
            Self::Biome => Self::of(biome).colors(biome),
            Self::Plain => colors(Vec3::ZERO, Vec3::splat(0.5), Vec3::ONE, Vec3::ONE),
            Self::Ink => colors(
                vec3(0.02, 0.02, 0.03),
                vec3(0.50, 0.51, 0.52),
                vec3(0.96, 0.95, 0.91),
                vec3(0.70, 0.76, 0.84),
            ),
            Self::Phosphor => colors(
                vec3(0.00, 0.03, 0.03),
                vec3(0.30, 0.44, 0.38),
                vec3(1.00, 0.93, 0.74),
                vec3(0.35, 1.00, 0.58),
            ),
            Self::Rust => colors(
                vec3(0.03, 0.02, 0.03),
                vec3(0.50, 0.41, 0.26),
                vec3(1.00, 0.90, 0.62),
                vec3(0.75, 0.80, 1.00),
            ),
            Self::Spice => colors(
                vec3(0.09, 0.03, 0.02),
                vec3(0.68, 0.38, 0.17),
                vec3(1.00, 0.88, 0.64),
                vec3(1.00, 0.62, 0.36),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_stay_within_their_ranges() {
        for style in Style::ALL {
            for (name, value, range) in Look::new(*style).numbers() {
                assert!(range.contains(value), "{name} of {style:?} is {value}");
            }
        }
    }

    #[test]
    fn scenes_fill_the_screen_at_any_scale() {
        let screen = [1283, 801];
        let clear = Look::new(Style::Clean);
        assert!(clear.grid(screen, 1.0).is_sharp());
        assert_eq!(clear.grid(screen, 1.0).scene, screen);
        let half = clear.grid(screen, 0.5);
        assert_eq!((half.block, half.scene, half.cells), (1, [642, 401], screen));
        let large = Look { pixels: 3.0, ..clear };
        assert_eq!(large.grid(screen, 1.0), large.grid(screen, 0.5), "already smaller");
        assert_eq!(large.grid(screen, 0.25).block, 4);
        for look in [clear, large] {
            for scale in [0.25, 0.6, 1.0] {
                let covered = look.grid(screen, scale).covered();
                assert!(covered[0] >= screen[0] && covered[1] >= screen[1]);
            }
        }
    }

    #[test]
    fn effects_can_be_set_by_name() {
        let mut look = Look::default();
        look.set("grain", "0.5").unwrap();
        look.set("dither", "unseen").unwrap();
        assert_eq!((look.grain, look.dither), (0.5, Dither::Unseen));
        assert_eq!(look.shown().scanlines, 0.0);
        look.set("scanlines", "0.2").unwrap();
        assert_eq!(look.shown().scanlines, 0.2, "setting it also switches it on");
        for (name, value) in [("grain", "2"), ("grain", "NaN"), ("dither", "x"), ("sparkle", "1")] {
            assert!(look.set(name, value).is_err(), "{name}={value} should not work");
        }
    }

    #[test]
    fn switches_remember_the_strength() {
        let ink = Look::new(Style::Ink);
        let mut look = ink;
        for i in 0..DITHER {
            look.turn(i, false);
            assert_ne!(look.is_on(i), Some(true));
        }
        look.turn_dither(false);
        // `shades` and the kinds of pattern and palette do nothing on their own.
        let nothing = Look { shades: ink.shades, aboard: 1.0, ..Look::new(Style::Clean) };
        let shown = Look { pattern: nothing.pattern, palette: nothing.palette, ..look.shown() };
        assert_eq!(shown, nothing);
        for i in (0..DITHER).filter(|i| ink.is_on(*i) == Some(true)) {
            look.turn(i, true);
        }
        look.turn_dither(true);
        assert_eq!(look.shown(), ink);
    }

    #[test]
    fn switching_on_does_something() {
        let mut look = Look::new(Style::Clean);
        for i in 0..DITHER {
            look.turn(i, true);
            assert_ne!(look.is_on(i), Some(false));
        }
        look.turn_dither(true);
        assert!(look.is_dithered());
    }

    #[test]
    fn the_standard_style_keeps_the_seen_clear() {
        let look = Look::default().shown();
        assert_eq!((look.dither, look.palette, look.tint), (Dither::Unseen, Palette::Biome, 0.0));
        assert_eq!((look.contrast, look.outline, look.glow, look.scanlines), (0.25, 0.0, 0.0, 0.0));
        assert_eq!((look.pixels, look.grain, look.vignette), (2.0, 0.13, 0.5));
    }

    #[test]
    fn danger_makes_effects_stronger() {
        let look = Look { aboard: 0.25, ..Look::default() };
        assert_eq!((look.strength(0.0), look.strength(1.0)), (0.25, 1.0));
    }
}
