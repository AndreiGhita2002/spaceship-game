//! Puts things into the rooms of ships that are built from floorplans. It works in rooms of any shape,
//! and leaves space to walk around everything. All numbers are placeholders.

use glam::{Vec2, vec2};

use crate::{
    BlockKind, Deck, Display, DisplayKind, Fitting, Floorplan, Layout, MachineKind, MachineSpot,
    Panel, Prop, PropKind, Rect, Rng, RoomKind, Slat, StationKind, StationSpot, WALL_THICKNESS,
    shapes::{self, encloses},
};

/// Between things that people can't get past otherwise, in metres.
const AISLE: f32 = 1.0;
/// Between things and the wall behind them.
const TO_WALL: f32 = 0.02;
/// Places to try, in metres.
const STEP: f32 = 0.25;
/// How many of these there are at most along a room, so more than 50 m.
const MOST_STEPS: f32 = 200.0;
const TRIES: usize = 60;
/// One ceiling light is enough for this many square metres, and no room has more than `MOST_LIGHTS`.
const LIT_AREA: f32 = 30.0;
const MOST_LIGHTS: usize = 3;
/// How often to try again to fill a room.
const ATTEMPTS: u64 = 10;

/// A room that is being filled.
struct Furnisher {
    rng: Rng,
    outline: Vec<Vec2>,
    /// Nobody can walk here.
    solid: Vec<Slat>,
    /// Nothing solid may be here: doors, stairs, displays, and in front of stations.
    clear: Vec<Slat>,
}

/// Puts nothing into handmade rooms, apart from lights.
pub(crate) fn furnish(layout: &mut Layout, plan: &Floorplan, rng: &mut Rng) -> Result<(), String> {
    let mut turrets: Vec<(u8, usize, Vec2)> = Vec::new();
    for (number, deck) in layout.decks.iter().enumerate() {
        for MachineSpot { kind, shape } in &deck.machines {
            if let MachineKind::Turret(turret) = kind {
                turrets.push((*turret, number, shape.middle));
            }
        }
    }
    // Those that have a seat already.
    let seats = layout.decks.iter().flat_map(|deck| &deck.stations).map(|station| station.kind);
    let seats: Vec<StationKind> = seats.collect();
    turrets.retain(|(number, ..)| !seats.contains(&StationKind::Turret(*number)));
    let stairs = layout.stairs.clone();
    let seed = rng.bits();
    for (number, deck) in layout.decks.iter_mut().enumerate() {
        let mut clear = doors(deck);
        let here = stairs.iter().filter(|s| s.upper_deck == number || s.upper_deck + 1 == number);
        clear.extend(here.map(|stairs| Slat::from(stairs.rect.grow(AISLE))));
        // Nothing leans against walls that aren't there, and people can walk through.
        let open = plan.open_walls(number);
        clear.extend(open.iter().map(|wall| Slat::between(wall.ends[0], wall.ends[1], AISLE)));
        // What was placed by hand.
        clear.extend(deck.displays.iter().map(|display| Slat::from(display.rect)));
        let reach = Vec2::splat(AISLE);
        clear.extend(
            deck.stations
                .iter()
                .map(|station| Slat::from(Rect::new(station.pos - reach, station.pos + reach))),
        );
        let fittings = plan.decks[number].fittings.iter();
        let machines = fittings.filter(|f| matches!(f, Fitting::Machine(_))).map(Fitting::shape);
        let solid: Vec<Slat> = deck.props.iter().map(|prop| prop.shape).chain(machines).collect();
        for room in 0..deck.rooms.len() {
            let outline = deck.rooms[room].outline.clone();
            // The rest can't be in the way of anything.
            let near = |slats: &[Slat]| -> Vec<Slat> {
                let near = slats
                    .iter()
                    .filter(|slat| !shapes::far_apart(&slat.grow(AISLE * 2.0).corners(), &outline));
                near.copied().collect()
            };
            let (solid, clear) = (near(&solid), near(&clear));
            // Each has its own, so that changing one room leaves the others as they are.
            let furnisher = |attempt: u64| Furnisher {
                rng: Rng::of(seed, attempt << 48 | (number as u64) << 32 | room as u64),
                outline: outline.clone(),
                solid: solid.clone(),
                clear: clear.clone(),
            };
            let kind = deck.rooms[room].kind;
            let mut filled = furnisher(0);
            if !plan.decks[number].rooms.get(room).is_some_and(|room| room.handmade) {
                // Only this room again, as in large ships there is always one that doesn't work at once.
                let before = Before::new(deck, &turrets);
                let done = (0..ATTEMPTS).find_map(|attempt| {
                    before.restore(deck, &mut turrets);
                    let mut furnisher = furnisher(attempt);
                    fill(&mut furnisher, deck, kind, (number, &mut turrets)).map(|()| furnisher)
                });
                filled = done.ok_or(format!("there is no space for everything in the {kind:?}"))?;
            }
            let furnisher = filled;
            let lights = furnisher.lights();
            deck.lights.extend(lights);
        }
    }
    Ok(())
}

/// How much there was on a deck before something was added.
struct Before {
    counts: [usize; 5],
    turrets: Vec<(u8, usize, Vec2)>,
}

impl Before {
    fn new(deck: &Deck, turrets: &[(u8, usize, Vec2)]) -> Self {
        let Deck { props, stations, displays, machines, panels, .. } = deck;
        let counts = [props.len(), stations.len(), displays.len(), machines.len(), panels.len()];
        Self { counts, turrets: turrets.to_vec() }
    }

    fn restore(&self, deck: &mut Deck, turrets: &mut Vec<(u8, usize, Vec2)>) {
        let [props, stations, displays, machines, panels] = self.counts;
        deck.props.truncate(props);
        deck.stations.truncate(stations);
        deck.displays.truncate(displays);
        deck.machines.truncate(machines);
        deck.panels.truncate(panels);
        turrets.clone_from(&self.turrets);
    }
}

/// In front of and behind all gaps in the walls. They are where two segments don't meet.
fn doors(deck: &Deck) -> Vec<Slat> {
    let mut doors = Vec::new();
    for segment in &deck.segments {
        let along = segment.shape().along;
        let [_, from] = segment.ends;
        // The closest one that goes on in the same direction.
        let next = deck.segments.iter().filter_map(|other| {
            let to = other.ends[0] - from;
            let ahead = to.dot(along);
            let in_line = to.perp_dot(along).abs() < 0.05 && other.shape().along.dot(along) > 0.99;
            (in_line && ahead > -0.05).then_some(ahead)
        });
        let gap = next.min_by(f32::total_cmp).unwrap_or(0.0);
        if (0.3..4.0).contains(&gap) {
            let half = vec2(gap * 0.5 + 0.1, AISLE + 0.2);
            doors.push(Slat { middle: from + along * gap * 0.5, along, half });
        }
    }
    doors
}

/// `None` if something important doesn't fit.
fn fill(
    room: &mut Furnisher,
    deck: &mut Deck,
    kind: RoomKind,
    (number, turrets): (usize, &mut Vec<(u8, usize, Vec2)>),
) -> Option<()> {
    let station = |kind, pos| StationSpot { kind, pos };
    let display = |kind, rect| Display { kind, rect };
    match kind {
        RoomKind::Corridor | RoomKind::EmptySystem => {}
        RoomKind::Bridge => {
            // The pilot in the middle, with the display ahead.
            let area = room.area(vec2(3.4, 3.0), true)?;
            let pos = vec2(area.center().x, area.min.y + 0.6);
            deck.stations.push(station(StationKind::Helm, pos));
            let rect = Rect::new(vec2(area.min.x, area.max.y - 1.7), area.max);
            deck.displays.push(display(DisplayKind::Telemetry, rect));
            let area = room.area(vec2(2.6, 3.4), false)?;
            let pos = vec2(area.center().x, area.min.y + 0.4);
            deck.stations.push(station(StationKind::Radar, pos));
            let rect = Rect::new(vec2(area.min.x, area.max.y - 2.6), area.max);
            deck.displays.push(display(DisplayKind::EnvironmentMap, rect));
            deck.displays.push(display(DisplayKind::ShipMap, room.area(vec2(3.0, 2.6), false)?));
        }
        RoomKind::Gunnery => {
            let area = room.area(vec2(1.9, 2.9), true)?;
            let away = |(_, deck, at): &(u8, usize, Vec2)| {
                at.distance(area.center()) + 10.0 * deck.abs_diff(number) as f32
            };
            let closest =
                (0..turrets.len()).min_by(|a, b| away(&turrets[*a]).total_cmp(&away(&turrets[*b])));
            if let Some(closest) = closest {
                let (turret, ..) = turrets.remove(closest);
                let pos = vec2(area.center().x, area.min.y + 0.5);
                deck.stations.push(station(StationKind::Turret(turret), pos));
                let rect = Rect::new(vec2(area.min.x, area.max.y - 1.9), area.max);
                deck.displays.push(display(DisplayKind::GunRadar(turret), rect));
            }
            room.along_wall(deck, PropKind::Crate, vec2(1.0, 0.8));
        }
        RoomKind::Engineering => {
            let shape = room.middle(vec2(2.4, 1.4)).or_else(|| room.by_wall(vec2(2.4, 1.4)))?;
            deck.machines.push(MachineSpot { kind: MachineKind::Battery, shape });
            for _ in 0..2 {
                room.along_wall(deck, PropKind::Crate, vec2(0.9, 0.7));
            }
        }
        RoomKind::LifeSupport => {
            let shape = room.by_wall(vec2(2.2, 1.2))?;
            deck.machines.push(MachineSpot { kind: MachineKind::LifeSupport, shape });
            if let Some(panel) = air_panel(room, deck) {
                deck.panels.push(panel);
            }
        }
        RoomKind::Medbay => {
            let healer = room.area(vec2(1.5, 1.8), false)?;
            deck.stations.push(station(StationKind::Healer, healer.center()));
            let printer = room.area(vec2(1.8, 1.8), false)?;
            deck.stations.push(station(StationKind::Printer, printer.center()));
            room.along_wall(deck, PropKind::Bunk, vec2(1.8, 0.7));
        }
        RoomKind::Quarters => {
            let locker = room.by_wall(vec2(1.1, 0.7))?;
            deck.props.push(Prop { kind: PropKind::Locker, shape: locker });
            let front = locker.middle + locker.along.perp() * (locker.half.y + 0.55);
            deck.stations.push(station(StationKind::Locker, front));
            for _ in 0..3 {
                room.along_wall(deck, PropKind::Bunk, vec2(1.8, 0.7));
            }
        }
        RoomKind::Cargo => {
            for _ in 0..(room.size() / 11.0).ceil() as usize {
                let size = vec2(room.rng.range(1.0, 2.2), room.rng.range(1.0, 1.8));
                let shape = match room.rng.below(2) {
                    0 => room.by_wall(size),
                    _ => room.middle(size),
                };
                let crates = shape.map(|shape| Prop { kind: PropKind::Crate, shape });
                deck.props.extend(crates);
            }
        }
    }
    Some(())
}

/// On a whole wall of the room, rather one that the camera sees.
fn air_panel(room: &Furnisher, deck: &Deck) -> Option<Panel> {
    let sides = deck.segments.iter().enumerate().filter_map(|(i, segment)| {
        let left = segment.shape().along.perp();
        let inside = |dir: Vec2| encloses(&room.outline, segment.middle() + dir * 0.3);
        let (at_left, at_right) = (inside(left), inside(-left));
        let fits = segment.kind == BlockKind::Wall && segment.length() > 0.9;
        let facing = if at_left { left } else { -left };
        (fits && at_left != at_right).then_some((i, at_left, facing))
    });
    let seen = |facing: &Vec2| facing.dot(vec2(-0.6, -0.8));
    let best = sides.max_by(|(.., a), (.., b)| seen(a).total_cmp(&seen(b)))?;
    Some(Panel { kind: DisplayKind::Air, segment: best.0, left: best.1 })
}

fn overlap(a: &Slat, b: &Slat) -> bool {
    shapes::overlap(&a.corners(), &b.corners()).is_some()
}

impl Furnisher {
    fn size(&self) -> f32 {
        shapes::edges(&self.outline).map(|(a, b)| a.perp_dot(b)).sum::<f32>() * 0.5
    }

    /// Below 0 outside of the room.
    fn to_edge(&self, p: Vec2) -> f32 {
        let away = |(a, b)| Slat::between(a, b, 0.0).distance(p);
        let nearest = shapes::edges(&self.outline).map(away).fold(f32::INFINITY, f32::min);
        if encloses(&self.outline, p) { nearest } else { -nearest }
    }

    /// Is it completely in the room, and not in a wall?
    fn is_inside(&self, shape: &Slat) -> bool {
        let to_wall = WALL_THICKNESS * 0.5;
        let grown = shape.grow(to_wall);
        shape.corners().iter().all(|p| self.to_edge(*p) >= to_wall - 0.01)
            && !self.outline.iter().any(|corner| grown.contains(*corner))
    }

    /// Everywhere that something with no particular direction could be.
    fn places(&self, size: Vec2) -> Vec<Vec2> {
        let min = self.outline.iter().copied().reduce(Vec2::min).unwrap_or_default();
        let max = self.outline.iter().copied().reduce(Vec2::max).unwrap_or_default();
        // Huge rooms don't need to be looked at as closely.
        let step = STEP.max((max - min).max_element() / MOST_STEPS);
        let count = ((max - min - size) / step).floor();
        if count.min_element() < 0.0 {
            return Vec::new();
        }
        let spare = max - min - size - count * step;
        let first = min + (size + spare) * 0.5;
        let row = |y| (0..=count.x as u32).map(move |x| first + vec2(x as f32, y as f32) * step);
        (0..=count.y as u32).flat_map(row).collect()
    }

    /// Space on the floor that nothing solid will be put on, in the middle or anywhere.
    fn area(&mut self, size: Vec2, central: bool) -> Option<Rect> {
        let slat = |middle| Slat { middle, along: Vec2::X, half: size * 0.5 };
        let fits = |middle: &Vec2| {
            let shape = slat(*middle);
            let taken = self.solid.iter().chain(&self.clear).any(|other| overlap(&shape, other));
            !taken && self.is_inside(&shape)
        };
        let places: Vec<Vec2> = self.places(size).into_iter().filter(fits).collect();
        let at = if central {
            let middle = places.iter().sum::<Vec2>() / places.len().max(1) as f32;
            let away = |p: &Vec2| p.distance(middle);
            places.into_iter().min_by(|a, b| away(a).total_cmp(&away(b)))?
        } else {
            self.pick(&places)?
        };
        self.clear.push(slat(at));
        Some(Rect::new(at - size * 0.5, at + size * 0.5))
    }

    /// Something solid that people can walk around.
    fn middle(&mut self, size: Vec2) -> Option<Slat> {
        let slat = |middle| Slat { middle, along: Vec2::X, half: size * 0.5 };
        let fits = |middle: &Vec2| {
            let (shape, around) = (slat(*middle), slat(*middle).grow(AISLE));
            !self.clear.iter().any(|other| overlap(&shape, other))
                && !self.solid.iter().any(|other| overlap(&around, other))
                && self.is_inside(&around)
        };
        let places: Vec<Vec2> = self.places(size).into_iter().filter(fits).collect();
        let shape = slat(self.pick(&places)?);
        self.solid.push(shape);
        Some(shape)
    }

    /// Something solid with its back to a wall, which its `along` follows. The front is on the left of
    /// that, and stays free.
    fn by_wall(&mut self, size: Vec2) -> Option<Slat> {
        let edges: Vec<(Vec2, Vec2)> = shapes::edges(&self.outline).collect();
        for _ in 0..TRIES {
            let (a, b) = edges[self.rng.below(edges.len() as u32) as usize];
            let (along, length) = (b - a).normalize_and_length();
            let spare = length - size.x - WALL_THICKNESS;
            if spare < 0.0 {
                continue;
            }
            let at = (WALL_THICKNESS + size.x) * 0.5 + spare * self.rng.unit();
            let out = WALL_THICKNESS * 0.5 + TO_WALL + size.y * 0.5;
            let half = size * 0.5;
            let shape = Slat { middle: a + along * at + along.perp() * out, along, half };
            let front = Slat {
                middle: shape.middle + along.perp() * (half.y + AISLE * 0.5),
                half: vec2(half.x, AISLE * 0.5),
                ..shape
            };
            let around = shape.grow(AISLE);
            let free = !self.clear.iter().any(|other| overlap(&shape, other))
                && !self.solid.iter().any(|other| overlap(&around, other));
            if free && self.is_inside(&shape) && self.is_inside(&front) {
                self.solid.push(shape);
                self.clear.push(front);
                return Some(shape);
            }
        }
        None
    }

    /// If there is space.
    fn along_wall(&mut self, deck: &mut Deck, kind: PropKind, size: Vec2) {
        deck.props.extend(self.by_wall(size).map(|shape| Prop { kind, shape }));
    }

    fn pick(&mut self, places: &[Vec2]) -> Option<Vec2> {
        (!places.is_empty()).then(|| places[self.rng.below(places.len() as u32) as usize])
    }

    /// Far from the walls and from each other.
    fn lights(&self) -> Vec<Vec2> {
        let count = ((self.size() / LIT_AREA).ceil() as usize).clamp(1, MOST_LIGHTS);
        let places = self.places(Vec2::splat(STEP));
        let mut lights: Vec<Vec2> = Vec::new();
        for _ in 0..count {
            let score = |p: &Vec2| {
                let others = lights.iter().map(|light| light.distance(*p) * 0.5);
                others.fold(self.to_edge(*p), f32::min)
            };
            let best = places.iter().max_by(|a, b| score(a).total_cmp(&score(b)));
            lights.extend(best.copied());
        }
        lights
    }
}
