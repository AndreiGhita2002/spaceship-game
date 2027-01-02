//! What is always to be heard in streets: lamps hum, bad ones buzz, and water drips. Enemies don't notice any of it, and it
//! isn't drawn like other noises. It follows from the clock and the decorations, so everyone hears the same.

use glam::Vec3;
use sim::{DT, Entity, Place, TICK_RATE, World};

use crate::{decor::Decorations, picture::clock, sounds::Sound, street_lamps::StreetLight};

/// In metres, and less far through walls.
const HUM_REACH: f32 = 9.0;
const BUZZ_REACH: f32 = 11.0;
const DRIP_REACH: f32 = 10.0;
/// The sound is twice as long, so each hum fades into the next one.
const HUM_TICKS: u64 = TICK_RATE as u64 * 6 / 5;
/// Of lamps.
const HEIGHT: f32 = 2.1;

pub struct Ambient {
    pub sound: Sound,
    pub volume: f32,
    /// On what the player is on.
    pub at: Vec3,
}

/// What starts in this tick. `lights` are those of the network that the player is in.
pub fn starting(
    world: &World,
    me: Entity,
    lights: &[StreetLight],
    decorations: &Decorations,
) -> Vec<Ambient> {
    let Some(&here) = world.entities.places.get(me) else { return Vec::new() };
    let (mut found, mut space) = (Vec::new(), None);
    let time = clock(world.tick, 0.0);
    let mut heard = |at: Vec3, reach: f32| {
        // Most are far away, and asking is slow.
        let close = at.truncate().distance(here.pos) < reach;
        let place = Place { pos: at.truncate(), ..here };
        let left = close.then(|| world.hears(me, place, at.z, reach, &mut space)).flatten();
        left.map(|left| (left / reach).clamp(0.0, 1.0))
    };
    if world.tick.is_multiple_of(HUM_TICKS) {
        // Only the loudest, or places with more lamps would be noisy.
        let hums = lights.iter().filter_map(|light| {
            let at = light.at.extend(HEIGHT);
            heard(at, HUM_REACH).map(|clear| (clear, at))
        });
        if let Some((clear, at)) = hums.max_by(|a, b| a.0.total_cmp(&b.0)) {
            found.push(Ambient { sound: Sound::Hum, volume: 0.06 * clear, at });
        }
    }
    for light in lights.iter().filter(|light| light.fault > 0.0) {
        if light.power(time) > light.power((time - DT).max(0.0)) {
            let at = light.at.extend(HEIGHT);
            if let Some(clear) = heard(at, BUZZ_REACH) {
                found.push(Ambient { sound: Sound::Buzz, volume: 0.12 * clear, at });
            }
        }
    }
    let drips =
        decorations.drips.iter().filter(|(on, drip)| *on == here.on && drip.lands(time, DT));
    for (_, drip) in drips {
        let at = drip.from.with_z(0.1);
        if let Some(clear) = heard(at, DRIP_REACH) {
            found.push(Ambient { sound: Sound::Drip, volume: 0.13 * clear, at });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use glam::Vec2;
    use sim::Biome;

    use super::*;

    #[test]
    fn lamps_close_by_hum_without_gaps_and_bad_ones_buzz() {
        let mut world = World::demo(2);
        world.change_biome(Biome::MaintenanceAccess);
        let body = sim::creatures::human();
        let ship = world.entities.ships.entities().next().unwrap();
        let me = world.add_body(body, Place { on: ship, deck: 0, pos: Vec2::ZERO }, 0.0);
        let on = world.surfaces().next().unwrap();
        let at = world.entities.structures[on].layout.decks[0].lights[0];
        let light = |at, fault| StreetLight { at, tint: Vec3::ONE, fault };
        let none = Decorations::default();
        let count = |world: &mut World, pos: Vec2, light: StreetLight, sound: Sound| {
            *world.entities.places.get_mut(me).unwrap() = Place { on, deck: 0, pos };
            let mut count = 0;
            for _ in 0..HUM_TICKS * 10 {
                world.tick += 1;
                let all = starting(world, me, &[light], &none);
                count += all.iter().filter(|ambient| ambient.sound == sound).count();
            }
            count
        };
        assert_eq!(count(&mut world, at, light(at, 0.0), Sound::Hum), 10);
        assert_eq!(count(&mut world, at, light(at, 0.0), Sound::Buzz), 0);
        assert!(count(&mut world, at, light(at, 0.1), Sound::Buzz) >= 3);
        let far = at + Vec2::splat(50.0);
        assert_eq!(count(&mut world, at, light(far, 0.1), Sound::Hum), 0);
    }
}
