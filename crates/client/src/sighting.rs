//! Which people, bullets and so on the player sees, on any floor. At their own height the shaders decide that for each
//! pixel, with the map of what is in sight. Everywhere else this does, by the same rules as for enemies.

use glam::Vec3;
use sim::{Cover, Entity, Frame, Join, Line, Space, World};

use crate::scene::{Instance, ON_OTHER_LEVEL, ON_SCREENS};

/// Between these heights compared to the player's feet, points are on their level, in metres.
const LEVEL: std::ops::Range<f32> = -1.0..2.2;
/// The same for the feet of others.
const FEET: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sighting {
    /// Around the player, so that what is out of sight still has to be hidden.
    Level,
    /// Further up or down, with nothing in between.
    Clear,
    /// Further up or down and out of sight, but cameras may see it.
    Screens,
    Hidden,
}

impl Sighting {
    pub fn is_seen(self) -> bool {
        matches!(self, Self::Level | Self::Clear)
    }

    /// Tells the shaders.
    pub fn mark(self, instances: &mut [Instance]) {
        let wear = match self {
            Self::Clear => ON_OTHER_LEVEL,
            Self::Screens => ON_SCREENS,
            Self::Level | Self::Hidden => return,
        };
        instances.iter_mut().for_each(|instance| instance.wear = wear);
    }
}

pub struct Watcher<'a> {
    world: &'a World,
    me: Entity,
    base: Frame,
    space: Space<'a>,
    eyes: Vec3,
    /// In the world.
    feet: f32,
}

impl<'a> Watcher<'a> {
    pub fn new(world: &'a World, me: Entity) -> Self {
        let base = world.entities.frames[world.entities.places[me].on];
        let feet = base.pos.z + world.feet_z(me);
        Self { world, me, base, space: world.space(&base), eyes: world.eyes(me), feet }
    }

    /// `at` is relative to `on`.
    pub fn point(&self, on: Entity, at: Vec3) -> Sighting {
        let at = self.world.entities.frames[on].to_world(at);
        if LEVEL.contains(&(at.z - self.feet)) {
            return Sighting::Level;
        }
        let line = Line::Sight(Cover::Low);
        match self.space.is_clear(self.eyes, self.base.to_local(at), line) {
            true => Sighting::Clear,
            false => self.on_screens(at),
        }
    }

    pub fn body(&self, who: Entity) -> Sighting {
        let on = self.world.entities.places[who].on;
        let frame = &self.world.entities.frames[on];
        let at = frame.to_world(self.world.entities.places[who].pos.extend(self.world.feet_z(who)));
        if who == self.me || (at.z - self.feet).abs() < FEET {
            Sighting::Level
        } else if self.world.could_see(self.me, who) {
            Sighting::Clear
        } else {
            self.on_screens(at)
        }
    }

    /// They only show what is outside and below.
    fn on_screens(&self, at: Vec3) -> Sighting {
        let entities = &self.world.entities;
        let mut ships = (&entities.ships, &entities.frames, &entities.structures).join();
        let aboard = ships.any(|(_, (_, frame, structure))| {
            structure.layout.covers(frame.to_local(at).truncate())
        });
        if aboard || at.z > self.feet { Sighting::Hidden } else { Sighting::Screens }
    }
}

#[cfg(test)]
mod tests {
    use glam::{Vec2, vec2, vec3};
    use sim::{Layout, Place, PlayerId, Simulation};

    use super::*;

    #[test]
    fn people_upstairs_see_what_happens_outside_but_not_below_deck() {
        let mut world = World::demo(1);
        let player = PlayerId(1);
        world.join(player);
        let (ship, me) = (world.spawn.on, world.player(player).unwrap());
        let platform = world.surfaces().next().unwrap();
        let mut from = |on: Entity, deck: usize, pos: Vec2| {
            world.entities.places[me] = Place { on, deck, pos };
            world.clone()
        };
        let sees = |world: &World, on: Entity, deck: usize, pos: Vec2| {
            Watcher::new(world, me).point(on, pos.extend(Layout::deck_z(deck) + 1.0))
        };
        let upstairs = from(ship, 0, Vec2::ZERO);
        assert_eq!(sees(&upstairs, platform, 0, vec2(2.0, 0.0)), Sighting::Screens, "walls");
        assert_eq!(sees(&upstairs, ship, 1, vec2(2.0, 0.0)), Sighting::Hidden);
        // Bullets shot out of the hatch belong to the ship.
        assert_eq!(sees(&upstairs, ship, 1, vec2(8.0, 4.3)), Sighting::Screens);
        let below = from(ship, 1, Vec2::ZERO);
        assert_eq!(sees(&below, platform, 0, vec2(2.0, 0.0)), Sighting::Level);
        let outside = from(platform, 0, Vec2::ZERO);
        assert_eq!(sees(&outside, ship, 0, vec2(2.0, 0.0)), Sighting::Hidden, "not up");
        // From the rim of the roof they see all of the platform, but not from its middle.
        let far = vec2(6.0, 0.0);
        let rim = from(ship, Layout::ROOF, vec2(5.6, 0.0));
        assert_eq!(sees(&rim, platform, 0, far), Sighting::Clear);
        let place = Place { on: platform, deck: 0, pos: far };
        let above = rim.position(place).with_z(rim.position(rim.entities.places[me]).z);
        let above = rim.entities.frames[platform].to_local(above);
        assert_eq!(Watcher::new(&rim, me).point(platform, above), Sighting::Level);
        let near = rim.entities.frames[platform].to_local(vec3(6.4, 0.0, -1.6));
        let middle = from(ship, Layout::ROOF, Vec2::ZERO);
        assert_eq!(Watcher::new(&middle, me).point(platform, near), Sighting::Screens);
    }
}
