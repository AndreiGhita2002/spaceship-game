//! The style of the picture: effects put over the finished scene by `post.wgsl`. Only visual.

use glam::{Vec3, vec3};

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
    const ALL: &'static [Self] = &[Self::Plain, Self::Ink, Self::Phosphor, Self::Rust, Self::Spice];
}

impl Choice for Style {
    const ALL: &'static [Self] =
        &[Self::Clean, Self::Pixels, Self::Salvage, Self::Ink, Self::Nostromo, Self::Spice];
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
    pub contrast: f32,
    pub outline: f32,
    pub glow: f32,
    pub grain: f32,
    pub scanlines: f32,
    /// Colours come apart towards the edges, as in cheap lenses.
    pub fringe: f32,
    pub vignette: f32,
    /// How strong the effects are where it is safe, compared to elsewhere.
    pub aboard: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self::new(Style::Clean)
    }
}

impl Look {
    pub fn new(style: Style) -> Self {
        let clean = Self {
            pixels: 1.0,
            dither: Dither::Off,
            pattern: Pattern::Grid,
            shades: 8.0,
            palette: Palette::Plain,
            tint: 0.0,
            contrast: 0.0,
            outline: 0.0,
            glow: 0.0,
            grain: 0.0,
            scanlines: 0.0,
            fringe: 0.0,
            vignette: 0.0,
            aboard: 0.4,
        };
        match style {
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
    pub fn numbers(&mut self) -> [(&'static str, &mut f32, std::ops::RangeInclusive<f32>); 11] {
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

    /// Changes something by its name. Only for the command line.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        fn choose<T: Choice>(slot: &mut T, name: &str) -> Result<(), String> {
            *slot = T::named(name).ok_or(format!("'{name}' is not one of {:?}", T::ALL))?;
            Ok(())
        }
        match name {
            "dither" => return choose(&mut self.dither, value),
            "pattern" => return choose(&mut self.pattern, value),
            "palette" => return choose(&mut self.palette, value),
            _ => {}
        }
        let mut numbers = self.numbers();
        let (_, slot, range) = numbers
            .iter_mut()
            .find(|(other, ..)| *other == name)
            .ok_or(format!("there is no effect called '{name}'"))?;
        let value: f32 = value.parse().map_err(|_| format!("'{value}' is not a number"))?;
        if !range.contains(&value) {
            return Err(format!("{name} must be from {} to {}", range.start(), range.end()));
        }
        **slot = value;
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
}

impl Palette {
    /// As they look on screen.
    pub fn colors(self) -> Colors {
        let colors = |dark, middle, bright, unseen| Colors { dark, middle, bright, unseen };
        match self {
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
    fn effects_can_be_set_by_name() {
        let mut look = Look::default();
        look.set("grain", "0.5").unwrap();
        look.set("dither", "unseen").unwrap();
        assert_eq!((look.grain, look.dither), (0.5, Dither::Unseen));
        for (name, value) in [("grain", "2"), ("grain", "NaN"), ("dither", "x"), ("sparkle", "1")] {
            assert!(look.set(name, value).is_err(), "{name}={value} should not work");
        }
    }

    #[test]
    fn danger_makes_effects_stronger() {
        let look = Look { aboard: 0.25, ..Look::default() };
        assert_eq!((look.strength(0.0), look.strength(1.0)), (0.25, 1.0));
    }
}
