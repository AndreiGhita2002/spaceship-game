//! Sounds, all made from code when the game starts. They are placeholders.

use std::{
    f32::consts::TAU,
    sync::{Arc, OnceLock},
};

use sim::{Item, Rng};

/// Samples per second of the sounds themselves.
pub const RATE: u32 = 44_100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Pistol,
    Rifle,
    Shotgun,
    /// A bullet hitting something solid.
    Metal,
    /// A bullet hitting someone.
    Flesh,
    /// A bullet flying past.
    Whip,
    /// Pulling the trigger of an empty gun.
    Empty,
    /// The magazine comes out.
    Reload,
    Shell,
    /// The gun is ready again.
    Loaded,
    /// A wrench hits something.
    Wrench,
    /// A wall comes apart.
    Break,
    /// A boot on metal.
    Step,
    /// A door slides open or closed.
    Door,
    /// Of lamps, for a while. It fades in and out, so that it goes on when the next one starts in its middle.
    Hum,
    /// A lamp that comes on again.
    Buzz,
    /// A drop lands.
    Drip,
}

impl Sound {
    pub const ALL: [Self; 17] = [
        Self::Pistol,
        Self::Rifle,
        Self::Shotgun,
        Self::Metal,
        Self::Flesh,
        Self::Whip,
        Self::Empty,
        Self::Reload,
        Self::Shell,
        Self::Loaded,
        Self::Wrench,
        Self::Break,
        Self::Step,
        Self::Door,
        Self::Hum,
        Self::Buzz,
        Self::Drip,
    ];

    pub fn shot(gun: Item) -> Self {
        match gun {
            Item::Rifle => Self::Rifle,
            Item::Shotgun | Item::Turret => Self::Shotgun,
            _ => Self::Pistol,
        }
    }

    pub fn samples(self) -> Arc<[f32]> {
        static MADE: OnceLock<Vec<Arc<[f32]>>> = OnceLock::new();
        let made = MADE.get_or_init(|| Self::ALL.iter().map(|sound| make(*sound).into()).collect());
        made[self as usize].clone()
    }
}

/// Something to hear now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playing {
    pub sound: Sound,
    pub volume: f32,
    /// -1 is left and 1 is right.
    pub pan: f32,
    /// 1 is normal. Faster is also higher.
    pub speed: f32,
}

/// A sound being put together.
struct Tape {
    samples: Vec<f32>,
    rng: Rng,
}

impl Tape {
    fn new(seconds: f32, seed: u64) -> Self {
        Self { samples: vec![0.0; (seconds * RATE as f32) as usize], rng: Rng(seed) }
    }

    /// Adds a sound that starts at some second. `wave` gets the seconds since then.
    fn add(&mut self, start: f32, mut wave: impl FnMut(f32) -> f32) {
        let first = (start * RATE as f32) as usize;
        for (i, sample) in self.samples.iter_mut().skip(first).enumerate() {
            *sample += wave(i as f32 / RATE as f32);
        }
    }

    /// Noise that fades away, between two pitches in Hz. `falling` is how fast the upper one drops.
    fn noise(&mut self, start: f32, volume: f32, fade: f32, [low, high]: [f32; 2], falling: f32) {
        let mut rng = Rng((self.rng.unit() * 1e6) as u64);
        let (mut below, mut above) = ([0.0; 2], 0.0);
        self.add(start, |t| {
            let high = low + (high - low) * (-t * falling).exp();
            // Two filters in a row sound less thin than one.
            let mut now = rng.range(-1.0, 1.0);
            for last in &mut below {
                *last += (now - *last) * smoothing(high);
                now = *last;
            }
            above += (now - above) * smoothing(low);
            (now - above) * volume * (-t / fade).exp()
        });
    }

    /// A tone that slides from one pitch to another while it fades away.
    fn tone(&mut self, start: f32, volume: f32, fade: f32, [from, to]: [f32; 2], slide: f32) {
        let mut turns = 0.0;
        self.add(start, |t| {
            turns += (to + (from - to) * (-t / slide).exp()) / RATE as f32;
            (turns * TAU).sin() * volume * (-t / fade).exp()
        });
    }

    /// Walls of metal all around. `volume` is that of the echoes.
    fn echo(&mut self, volume: f32, fade: f32) {
        let dry = self.samples.clone();
        for (delay, gain) in [(0.0297, 1.0), (0.0371, -0.9), (0.0411, 0.85), (0.0533, -0.8)] {
            let delay = (delay * RATE as f32) as usize;
            let keep = (-(delay as f32) / RATE as f32 / fade).exp();
            let mut line = vec![0.0; dry.len()];
            let mut dull = 0.0;
            for i in delay..dry.len() {
                // Each echo is duller than the one before.
                dull += (line[i - delay] - dull) * 0.45;
                line[i] = dry[i - delay] + dull * keep;
                self.samples[i] += line[i] * gain * volume;
            }
        }
    }

    /// Louder than a speaker can go, which is what makes guns sound like guns. Then as loud as it
    /// can be, without a click at the end.
    fn finish(mut self, drive: f32) -> Vec<f32> {
        let peak = |samples: &[f32]| samples.iter().fold(1e-6_f32, |max, s| max.max(s.abs()));
        let loudest = peak(&self.samples);
        self.samples.iter_mut().for_each(|s| *s = (*s / loudest * drive).tanh());
        let loudest = peak(&self.samples);
        let fade = (0.02 * RATE as f32) as usize;
        let length = self.samples.len();
        for (i, sample) in self.samples.iter_mut().enumerate() {
            *sample *= 0.95 / loudest * ((length - 1 - i) as f32 / fade as f32).min(1.0);
        }
        self.samples
    }
}

/// How much of the way to its goal a simple filter goes in each sample.
fn smoothing(pitch: f32) -> f32 {
    1.0 - (-TAU * pitch / RATE as f32).exp()
}

fn make(sound: Sound) -> Vec<f32> {
    let seed = 1 + sound as u64;
    match sound {
        Sound::Pistol => {
            let mut tape = Tape::new(0.7, seed);
            tape.noise(0.0, 1.0, 0.012, [900.0, 14000.0], 20.0); // the crack
            tape.noise(0.001, 0.9, 0.06, [120.0, 5000.0], 25.0);
            tape.tone(0.0, 0.9, 0.07, [260.0, 62.0], 0.02);
            tape.echo(0.16, 0.16);
            tape.finish(3.5)
        }
        Sound::Rifle => {
            let mut tape = Tape::new(0.9, seed);
            tape.noise(0.0, 1.3, 0.008, [1500.0, 18000.0], 10.0);
            tape.noise(0.001, 1.0, 0.075, [150.0, 7500.0], 22.0);
            tape.tone(0.0, 0.8, 0.055, [340.0, 75.0], 0.014);
            tape.noise(0.055, 0.12, 0.012, [2500.0, 7000.0], 0.0); // the bolt
            tape.echo(0.2, 0.22);
            tape.finish(4.5)
        }
        Sound::Shotgun => {
            let mut tape = Tape::new(1.5, seed);
            tape.noise(0.0, 1.0, 0.02, [500.0, 12000.0], 15.0);
            tape.noise(0.002, 1.2, 0.14, [60.0, 3200.0], 12.0);
            tape.tone(0.0, 1.3, 0.16, [170.0, 38.0], 0.035);
            tape.echo(0.22, 0.3);
            let mut boom = tape.finish(5.0);
            // The pump, after the noise has died down.
            let mut pump = Tape::new(1.5, seed + 100);
            for (start, volume) in [(0.36, 0.8), (0.5, 1.0)] {
                pump.noise(start, volume, 0.018, [700.0, 5000.0], 8.0);
                pump.tone(start, volume * 0.4, 0.03, [420.0, 300.0], 0.02);
            }
            let pump = pump.finish(1.5);
            boom.iter_mut().zip(pump).for_each(|(a, b)| *a += b * 0.28);
            boom
        }
        Sound::Metal => {
            let mut tape = Tape::new(0.55, seed);
            tape.noise(0.0, 1.0, 0.006, [1200.0, 15000.0], 5.0);
            // Plates ring at pitches that don't fit together.
            for (pitch, volume, fade) in [
                (517.0, 0.5, 0.05),
                (1243.0, 0.45, 0.09),
                (2089.0, 0.35, 0.12),
                (3371.0, 0.3, 0.08),
                (5147.0, 0.18, 0.05),
            ] {
                tape.tone(0.0, volume, fade, [pitch * 1.02, pitch], 0.01);
            }
            tape.tone(0.0, 0.7, 0.03, [220.0, 90.0], 0.01);
            tape.echo(0.07, 0.12);
            tape.finish(2.0)
        }
        Sound::Flesh => {
            let mut tape = Tape::new(0.45, seed);
            tape.tone(0.0, 1.2, 0.05, [190.0, 48.0], 0.018); // the thump
            tape.noise(0.0, 1.0, 0.03, [80.0, 1400.0], 18.0);
            // Something wet, in a few bursts.
            for (start, volume) in [(0.018, 0.8), (0.045, 0.55), (0.082, 0.4), (0.13, 0.22)] {
                tape.noise(start, volume, 0.018, [350.0, 2300.0], 30.0);
                tape.tone(start, volume * 0.35, 0.02, [300.0, 620.0], 0.02);
            }
            tape.finish(2.5)
        }
        Sound::Whip => {
            let mut tape = Tape::new(0.3, seed);
            tape.noise(0.0, 1.2, 0.004, [2500.0, 16000.0], 0.0);
            tape.noise(0.002, 0.6, 0.06, [700.0, 6500.0], 16.0);
            tape.tone(0.002, 0.12, 0.07, [2600.0, 700.0], 0.05);
            tape.finish(1.8)
        }
        Sound::Empty => {
            let mut tape = Tape::new(0.12, seed);
            click(&mut tape, 0.0, 0.7, 2900.0);
            click(&mut tape, 0.028, 0.35, 2100.0);
            tape.finish(1.2)
        }
        Sound::Reload => {
            let mut tape = Tape::new(0.45, seed);
            click(&mut tape, 0.0, 0.6, 1700.0);
            tape.noise(0.04, 0.3, 0.06, [900.0, 3800.0], 6.0); // sliding out
            click(&mut tape, 0.13, 0.5, 900.0);
            tape.finish(1.2)
        }
        Sound::Shell => {
            let mut tape = Tape::new(0.25, seed);
            tape.noise(0.0, 0.35, 0.03, [700.0, 3000.0], 5.0);
            click(&mut tape, 0.07, 0.9, 1250.0);
            tape.finish(1.2)
        }
        Sound::Loaded => {
            let mut tape = Tape::new(0.5, seed);
            click(&mut tape, 0.0, 0.8, 1100.0);
            tape.noise(0.13, 0.35, 0.03, [1100.0, 4500.0], 5.0);
            click(&mut tape, 0.17, 0.7, 2000.0);
            click(&mut tape, 0.25, 1.0, 1450.0);
            tape.finish(1.4)
        }
        Sound::Wrench => {
            let mut tape = Tape::new(0.4, seed);
            tape.noise(0.0, 0.7, 0.008, [900.0, 9000.0], 8.0);
            for (pitch, volume, fade) in
                [(410.0, 0.7, 0.05), (1130.0, 0.4, 0.08), (2470.0, 0.2, 0.05)]
            {
                tape.tone(0.0, volume, fade, [pitch * 1.03, pitch], 0.01);
            }
            tape.echo(0.08, 0.12);
            tape.finish(1.5)
        }
        Sound::Break => {
            let mut tape = Tape::new(1.4, seed);
            tape.noise(0.0, 1.2, 0.16, [50.0, 3000.0], 9.0);
            tape.tone(0.0, 1.0, 0.18, [120.0, 34.0], 0.06);
            // Plates tear and fall.
            for (start, volume, pitch) in
                [(0.0, 0.9, 310.0), (0.07, 0.6, 520.0), (0.19, 0.5, 240.0), (0.42, 0.3, 700.0)]
            {
                tape.noise(start, volume * 0.6, 0.05, [400.0, 6000.0], 6.0);
                tape.tone(start, volume * 0.5, 0.12, [pitch * 1.3, pitch], 0.05);
                tape.tone(start, volume * 0.25, 0.09, [pitch * 2.9, pitch * 2.7], 0.05);
            }
            tape.echo(0.2, 0.3);
            tape.finish(3.0)
        }
        Sound::Step => {
            let mut tape = Tape::new(0.25, seed);
            tape.tone(0.0, 1.0, 0.025, [150.0, 62.0], 0.012);
            tape.noise(0.0, 0.5, 0.012, [200.0, 1900.0], 14.0);
            tape.noise(0.05, 0.2, 0.014, [300.0, 1500.0], 10.0); // the toes
            tape.tone(0.0, 0.12, 0.05, [430.0, 415.0], 0.01);
            tape.finish(1.3)
        }
        Sound::Door => {
            let mut tape = Tape::new(0.5, seed);
            tape.noise(0.0, 0.8, 0.11, [500.0, 4200.0], 4.0); // air
            tape.tone(0.0, 0.3, 0.12, [120.0, 190.0], 0.1);
            tape.noise(0.27, 0.5, 0.012, [150.0, 1600.0], 10.0); // it stops
            tape.tone(0.27, 0.5, 0.03, [140.0, 80.0], 0.015);
            tape.finish(1.2)
        }
        Sound::Hum => {
            const LENGTH: f32 = 2.4;
            let mut tape = Tape::new(LENGTH, seed);
            let mut rng = Rng(seed);
            let mut air = 0.0;
            tape.add(0.0, |t| {
                // All of these fit into half of it, so nothing jumps where two of them overlap.
                let tones = [(100.0, 0.5), (200.0, 0.3), (300.0, 0.12), (600.0, 0.05)];
                let hum: f32 = tones.iter().map(|(pitch, v)| (t * pitch * TAU).sin() * v).sum();
                air += (rng.range(-1.0, 1.0) - air) * smoothing(900.0);
                (hum + air * 0.15) * (t / LENGTH * TAU * 0.5).sin().powi(2)
            });
            tape.finish(0.5)
        }
        Sound::Buzz => {
            let mut tape = Tape::new(0.3, seed);
            click(&mut tape, 0.0, 0.5, 3100.0);
            tape.add(0.0, |t| {
                let teeth = (t * 100.0).fract() - 0.5;
                teeth * 0.9 * (-t / 0.07).exp()
            });
            tape.noise(0.0, 0.3, 0.05, [1800.0, 7000.0], 4.0);
            tape.finish(1.2)
        }
        Sound::Drip => {
            let mut tape = Tape::new(0.7, seed);
            tape.noise(0.0, 0.35, 0.004, [900.0, 6000.0], 6.0);
            tape.tone(0.004, 1.0, 0.03, [780.0, 1500.0], 0.025);
            tape.tone(0.045, 0.35, 0.02, [1300.0, 1900.0], 0.02);
            tape.echo(0.28, 0.35);
            tape.finish(1.0)
        }
    }
}

/// A small piece of metal hitting another.
fn click(tape: &mut Tape, start: f32, volume: f32, pitch: f32) {
    tape.noise(start, volume, 0.005, [600.0, 11000.0], 10.0);
    tape.tone(start, volume * 0.5, 0.014, [pitch, pitch * 0.96], 0.01);
    tape.tone(start, volume * 0.25, 0.01, [pitch * 2.71, pitch * 2.7], 0.01);
}

/// Plays sounds over each other, for where there is nothing else that does it.
#[cfg(not(target_arch = "wasm32"))]
mod mixer {
    use super::*;

    /// More at once than this only makes noise. The oldest ones stop.
    const MAX_VOICES: usize = 40;

    #[derive(Default)]
    pub struct Mixer(Vec<Voice>);

    struct Voice {
        samples: Arc<[f32]>,
        at: f32,
        speed: f32,
        /// Left and right.
        volume: [f32; 2],
    }

    impl Mixer {
        pub fn play(&mut self, noise: Playing) {
            if self.0.len() >= MAX_VOICES {
                self.0.remove(0);
            }
            let angle = (noise.pan.clamp(-1.0, 1.0) + 1.0) * TAU / 8.0;
            self.0.push(Voice {
                samples: noise.sound.samples(),
                at: 0.0,
                speed: noise.speed,
                volume: [angle.cos(), angle.sin()].map(|side| side * noise.volume),
            });
        }

        /// The next moment, at so many samples per second.
        pub fn next(&mut self, rate: f32) -> [f32; 2] {
            let mut sum = [0.0; 2];
            self.0.retain_mut(|voice| {
                let i = voice.at as usize;
                let Some([a, b]) = voice.samples.get(i..i + 2) else { return false };
                let sample = a + (b - a) * voice.at.fract();
                sum[0] += sample * voice.volume[0];
                sum[1] += sample * voice.volume[1];
                voice.at += voice.speed * RATE as f32 / rate;
                true
            });
            // Many at once must not crackle.
            sum.map(|side| if side.abs() < 0.6 { side } else { limit(side) })
        }
    }

    /// Bends everything above 0.6 to stay below 1.
    fn limit(sample: f32) -> f32 {
        sample.signum() * (0.6 + 0.4 * ((sample.abs() - 0.6) / 0.4).tanh())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn many_sounds_at_once_do_not_crackle_and_end() {
            let mut mixer = Mixer::default();
            for _ in 0..100 {
                mixer.play(Playing { sound: Sound::Shotgun, volume: 1.0, pan: 0.5, speed: 1.0 });
            }
            let heard: Vec<_> = (0..96_000).map(|_| mixer.next(48_000.0)).collect();
            assert!(heard.iter().flatten().all(|sample| sample.abs() <= 1.0));
            assert!(heard[0..20_000].iter().any(|side| side[1] > side[0]));
            assert_eq!(heard.last(), Some(&[0.0; 2]));
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub use mixer::Mixer;

/// What the player hears.
#[cfg(not(target_arch = "wasm32"))]
pub struct Speaker {
    mixer: Arc<std::sync::Mutex<Mixer>>,
    /// Plays for as long as it exists.
    _stream: cpal::Stream,
}

#[cfg(not(target_arch = "wasm32"))]
impl Speaker {
    /// Without a working speaker the game is just silent.
    pub fn new() -> Option<Self> {
        Self::open().inspect_err(|error| log::warn!("no sound: {error}")).ok()
    }

    fn open() -> Result<Self, String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let device = cpal::default_host().default_output_device().ok_or("there is no speaker")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let config: cpal::StreamConfig = config.into();
        let (channels, rate) = (config.channels as usize, config.sample_rate as f32);
        for sound in Sound::ALL {
            sound.samples(); // not while playing
        }
        let mixer = Arc::new(std::sync::Mutex::new(Mixer::default()));
        let source = mixer.clone();
        let play = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
            let mut mixer = source.lock().unwrap_or_else(|broken| broken.into_inner());
            for all in out.chunks_mut(channels) {
                let [left, right] = mixer.next(rate);
                match all {
                    [one] => *one = (left + right) * 0.5,
                    [a, b, rest @ ..] => {
                        (*a, *b) = (left, right);
                        rest.fill(0.0);
                    }
                    [] => {}
                }
            }
        };
        let stream = device
            .build_output_stream(config, play, |error| log::warn!("sound: {error}"), None)
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { mixer, _stream: stream })
    }

    pub fn play(&mut self, noise: Playing) {
        self.mixer.lock().unwrap_or_else(|broken| broken.into_inner()).play(noise);
    }
}

/// Browsers mix by themselves. They only allow sound once someone has pressed something, so make
/// this then.
#[cfg(target_arch = "wasm32")]
pub struct Speaker {
    context: web_sys::AudioContext,
    buffers: Vec<web_sys::AudioBuffer>,
}

#[cfg(target_arch = "wasm32")]
impl Speaker {
    pub fn new() -> Option<Self> {
        Self::open().inspect_err(|error| log::warn!("no sound: {error:?}")).ok()
    }

    fn open() -> Result<Self, wasm_bindgen::JsValue> {
        let context = web_sys::AudioContext::new()?;
        let buffers = Sound::ALL.iter().map(|sound| {
            let samples = sound.samples();
            let buffer = context.create_buffer(1, samples.len() as u32, RATE as f32)?;
            buffer.copy_to_channel(&samples, 0)?;
            Ok(buffer)
        });
        let buffers = buffers.collect::<Result<_, wasm_bindgen::JsValue>>()?;
        Ok(Self { context, buffers })
    }

    pub fn play(&mut self, noise: Playing) {
        if let Err(error) = self.start(noise) {
            log::warn!("sound: {error:?}");
        }
    }

    fn start(&self, noise: Playing) -> Result<(), wasm_bindgen::JsValue> {
        if self.context.state() == web_sys::AudioContextState::Suspended {
            let _ = self.context.resume()?;
        }
        let source = self.context.create_buffer_source()?;
        source.set_buffer(Some(&self.buffers[noise.sound as usize]));
        source.playback_rate().set_value(noise.speed);
        let gain = self.context.create_gain()?;
        gain.gain().set_value(noise.volume);
        let pan = self.context.create_stereo_panner()?;
        pan.pan().set_value(noise.pan.clamp(-1.0, 1.0));
        source.connect_with_audio_node(&gain)?;
        gain.connect_with_audio_node(&pan)?;
        pan.connect_with_audio_node(&self.context.destination())?;
        source.start()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_start_at_once_and_end_quietly() {
        for (i, sound) in Sound::ALL.into_iter().enumerate() {
            assert_eq!(i, sound as usize);
            let samples = sound.samples();
            let peak = |part: &[f32]| part.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
            assert!(samples.iter().all(|s| s.is_finite() && s.abs() <= 1.3), "{sound:?}");
            let start = peak(&samples[..RATE as usize / 50]);
            assert!(start > 0.1 || sound == Sound::Hum, "{sound:?} starts with {start}");
            assert!(peak(&samples[samples.len() - 20..]) < 0.02, "{sound:?}");
        }
    }
}
