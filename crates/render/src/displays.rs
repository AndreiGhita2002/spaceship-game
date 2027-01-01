//! Screens set into the ship's floor. Their contents are flat boxes lying on the screen, so crew
//! standing on one cover it up, and nobody can read a screen they can't see.

use std::f32::consts::TAU;

use glam::{Mat3, Quat, Vec2, Vec3, vec2, vec3};
use sim::{
    Blip, BlockKind, Condition, Display, DisplayKind, Entity, FlightMode, Join, Layout, Prop,
    RadarMode, Rect, StationKind, WALL_THICKNESS, World,
};

use crate::picture::clock;
use crate::scene::{Instance, Layer, Scene, condition_color, instance};

const GREEN: Vec3 = vec3(0.3, 1.0, 0.5);
const DIM_GREEN: Vec3 = vec3(0.08, 0.32, 0.18);
const AMBER: Vec3 = vec3(1.0, 0.7, 0.2);
const RED: Vec3 = vec3(1.0, 0.15, 0.1);
const CONTACT: Vec3 = vec3(1.5, 0.55, 0.45);
const WHITE: Vec3 = vec3(0.9, 1.0, 0.95);

/// For blinking and flickering.
pub fn seconds(world: &World) -> f32 {
    clock(world.tick, 0.0)
}

/// Height of the screen surface above the floor.
const SURFACE: f32 = 0.03;
/// Size of one pixel of text, in metres.
const TEXT: f32 = 0.045;
/// Size of one radar point on the environment map, in metres of floor.
const BLIP: f32 = 0.015;
/// Height between the levels of the radar beam. Exaggerated, as the map is tiny.
const BLIP_SPACING: f32 = 0.05;

/// Draws on a horizontal surface.
struct Canvas<'a> {
    out: &'a mut Vec<Instance>,
    z: f32,
    /// Texts are upside down, for whoever looks from the other side.
    flipped: bool,
}

impl Canvas<'_> {
    /// `level` stacks things that overlap: higher ones cover lower ones.
    fn rect(&mut self, center: Vec2, size: Vec2, yaw: f32, level: u8, color: Vec3) {
        let pos = center.extend(self.z + 0.006 * f32::from(level));
        self.out.push(instance(pos, size.extend(0.006), yaw, color, Layer::Glow));
    }

    fn line(&mut self, from: Vec2, to: Vec2, width: f32, level: u8, color: Vec3) {
        let size = vec2(from.distance(to), width);
        self.rect((from + to) * 0.5, size, (to - from).to_angle(), level, color);
    }

    /// A radar point floating above the surface. Higher levels float higher.
    fn blip(&mut self, center: Vec2, level: usize, color: Vec3) {
        let pos = center.extend(self.z + 0.03 + BLIP_SPACING * level as f32);
        self.out.push(instance(pos, Vec3::splat(BLIP), 0.0, color, Layer::Glow));
    }

    fn circle(&mut self, center: Vec2, radius: f32, color: Vec3) {
        const SEGMENTS: usize = 40;
        let point = |i: usize| center + Vec2::from_angle(i as f32 / SEGMENTS as f32 * TAU) * radius;
        for i in 0..SEGMENTS {
            self.line(point(i), point(i + 1), 0.02, 0, color);
        }
    }

    /// Writes towards starboard, with the top of the letters towards the bow.
    /// `top_left` is the forward port corner. Flipped texts take the same space.
    fn text(&mut self, text: &str, top_left: Vec2, color: Vec3) {
        let end = vec2((text.chars().count() * 4) as f32 - 1.0, -5.0);
        for cell in text_cells(text) {
            let cell = if self.flipped { end - cell } else { cell };
            self.rect(top_left + cell * TEXT, Vec2::splat(TEXT), 0.0, 3, color);
        }
    }
}

/// The middle of every pixel of some text, in pixels to the right of and above its top left corner.
pub fn text_cells(text: &str) -> impl Iterator<Item = Vec2> + '_ {
    text.chars().enumerate().flat_map(|(i, c)| {
        let bits = glyph(c);
        (0..15)
            .filter(move |bit| bits >> (14 - bit) & 1 == 1)
            .map(move |bit| vec2((i * 4 + bit % 3) as f32 + 0.5, -((bit / 3) as f32) - 0.5))
    })
}

impl Scene {
    /// Big letters lying below something, straight on the screen.
    pub fn add_sample_label(&mut self, text: &str, below: Vec3, camera_yaw: f32) {
        const PIXEL: f32 = 0.07;
        let top_left = vec2((text.len() * 4 - 1) as f32 * -0.5, -1.5 / PIXEL);
        let on_screen = |at: Vec2| Vec2::from_angle(camera_yaw).rotate(at * PIXEL);
        // Readable in front of bright places too.
        let plate = vec3(top_left.x * -2.0 + 3.0, 8.0, 0.0) * PIXEL + Vec3::Z * 0.01;
        let middle = below + on_screen(vec2(0.0, top_left.y - 2.5)).extend(-0.03);
        self.cubes.push(instance(middle, plate, camera_yaw, Vec3::splat(0.06), Layer::Glow));
        for cell in text_cells(text) {
            let offset = on_screen(top_left + cell);
            let size = vec3(PIXEL, PIXEL, 0.01);
            let pos = below + offset.extend(0.0);
            self.cubes.push(instance(pos, size, camera_yaw, WHITE, Layer::Glow));
        }
    }

    pub fn add_display_contents(
        &mut self,
        world: &World,
        ship: Entity,
        display: &Display,
        floor_z: f32,
        flipped: bool,
    ) {
        self.screens.extend(contents(world, ship, display, floor_z + SURFACE, flipped));
    }

    /// `active` ones have contents.
    pub fn add_panel(&mut self, world: &World, id: PanelId, active: bool, layer: Layer) {
        let Some(hanging) = Hanging::new(world, id) else { return };
        let display = hanging.display();
        let layer = if active { Layer::Screen } else { layer };
        let back = Instance { layer: layer as u8 as f32, ..background(&display, 0.0) };
        self.solid_cubes.push(hanging.hang(back));
        if active && hanging.works {
            let shown = contents(world, id.on, &display, SURFACE, false);
            self.screens.extend(shown.into_iter().map(|part| hanging.hang(part)));
        }
    }

    /// Names the station on the floor, on the side away from the bow.
    pub fn add_station_label(&mut self, kind: StationKind, pos: Vec2, floor_z: f32, flipped: bool) {
        let text = match kind {
            StationKind::Helm => "HELM",
            StationKind::Radar => "RADAR",
            StationKind::Turret(_) => "TURRET",
            StationKind::Healer => "HEAL",
            StationKind::Printer => "CLONE",
            StationKind::Locker => "LOCKER",
        };
        let width = (text.len() * 4 - 1) as f32 * TEXT;
        let mut canvas = Canvas { out: &mut self.cubes, z: floor_z, flipped };
        // Not under the tube.
        let below = if kind == StationKind::Healer { -0.72 } else { -0.42 };
        canvas.text(text, pos + vec2(-width * 0.5, below), AMBER);
    }
}

/// What a display shows, lying flat with its surface at `z`. Lowest first, as this can be drawn without
/// a depth buffer.
fn contents(
    world: &World,
    ship: Entity,
    display: &Display,
    z: f32,
    flipped: bool,
) -> Vec<Instance> {
    let mut out = Vec::new();
    let mut canvas = Canvas { out: &mut out, z, flipped };
    match display.kind {
        DisplayKind::Telemetry => telemetry(&mut canvas, world, ship, display),
        DisplayKind::ShipMap => ship_map(&mut canvas, world, ship, display),
        DisplayKind::EnvironmentMap => environment_map(&mut canvas, world, ship, display),
        DisplayKind::Air => air(&mut canvas, world, ship, display),
        DisplayKind::GunRadar(number) => gun_radar(&mut canvas, world, (ship, number), display),
    }
    out.sort_by(|a, b| a.pos.z.total_cmp(&b.pos.z));
    out
}

/// One of the `Deck::panels` of a ship.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelId {
    pub on: Entity,
    pub deck: usize,
    pub index: usize,
}

/// Where a `Panel` is, relative to its ship. Its contents are made as if it was lying on the floor, and
/// then they are shrunk and turned.
pub struct Hanging {
    kind: DisplayKind,
    /// On the surface of the wall.
    at: Vec3,
    pub facing: Vec2,
    /// It is dark if the wall is damaged.
    works: bool,
}

/// Of the contents of a panel, in metres, before they are shrunk.
const PANEL: Vec2 = vec2(1.6, 0.8);
const PANEL_SCALE: f32 = 0.75;
/// Of its middle above the floor. Walls are cut off not far above it.
const PANEL_HEIGHT: f32 = 0.85;

impl Hanging {
    /// `None` if it doesn't exist, or not anymore.
    pub fn new(world: &World, id: PanelId) -> Option<Self> {
        let layout = &world.entities.structures.get(id.on)?.layout;
        let deck = layout.decks.get(id.deck)?;
        let panel = deck.panels.get(id.index)?;
        let number = layout.first_segment(id.deck) + panel.segment;
        let condition = world.entities.walls.get(id.on)?.condition(layout, number);
        let (middle, facing) = panel.spot(deck);
        let at = middle + facing * WALL_THICKNESS * 0.5;
        (condition != Condition::Destroyed).then_some(Self {
            kind: panel.kind,
            at: at.extend(Layout::deck_z(id.deck) + PANEL_HEIGHT),
            facing,
            works: condition == Condition::Whole,
        })
    }

    fn display(&self) -> Display {
        Display { kind: self.kind, rect: Rect::new(PANEL * -0.5, PANEL * 0.5) }
    }

    /// From lying flat to hanging: right stays right for whoever looks at it, and what was up faces them.
    fn turn(&self) -> Quat {
        let right = self.facing.perp().extend(0.0);
        Quat::from_mat3(&Mat3::from_cols(right, Vec3::Z, self.facing.extend(0.0)))
    }

    fn hang(&self, part: Instance) -> Instance {
        let (scale, turn) = (vec3(PANEL_SCALE, PANEL_SCALE, 1.0), self.turn());
        let rotation = (turn * Quat::from_array(part.rotation)).to_array();
        Instance {
            pos: self.at + turn * (part.pos * scale),
            size: part.size * scale,
            rotation,
            ..part
        }
    }

    pub fn middle(&self) -> Vec3 {
        self.at + self.facing.extend(0.0) * SURFACE
    }

    /// The middle of its upper edge.
    pub fn top(&self) -> Vec3 {
        self.middle() + Vec3::Z * PANEL.y * PANEL_SCALE * 0.5
    }

    /// A place on the floor right in front of it.
    pub fn front(&self) -> Vec2 {
        self.at.truncate() + self.facing * 0.1
    }

    /// Distance along a line to its front.
    pub fn raycast(&self, from: Vec3, dir: Vec3) -> Option<f32> {
        let back = self.turn().inverse();
        let (from, dir) = (back * (from - self.middle()), back * dir);
        let distance = -from.z / dir.z;
        let at = (from + dir * distance).truncate().abs();
        let hit = dir.z < 0.0 && distance > 0.0 && at.cmple(PANEL * 0.5 * PANEL_SCALE).all();
        hit.then_some(distance)
    }
}

/// The corners and the colour of something on a display.
pub type FlatPart = ([Vec2; 4], Vec3);

/// A panel for the HUD: its size, and everything on it, lowest first, with the middle at zero and y up. In
/// metres, before it is shrunk.
pub fn flat(world: &World, id: PanelId) -> Option<(Vec2, Vec<FlatPart>)> {
    let hanging = Hanging::new(world, id)?;
    let display = hanging.display();
    let mut parts = vec![background(&display, 0.0)];
    if hanging.works {
        parts.extend(contents(world, id.on, &display, SURFACE, false));
    }
    let corners = |part: Instance| {
        let half = part.size.truncate() * 0.5;
        let corners = [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)];
        let turn = Quat::from_array(part.rotation);
        let at = |corner: Vec2| (part.pos + turn * (corner * half).extend(0.0)).truncate();
        (corners.map(at), part.color)
    };
    Some((PANEL, parts.into_iter().map(corners).collect()))
}

pub fn background(display: &Display, floor_z: f32) -> Instance {
    let pos = display.rect.center().extend(floor_z);
    instance(pos, display.rect.size().extend(SURFACE), 0.0, vec3(0.04, 0.1, 0.09), Layer::Ship)
}

/// The forward port corner, inset by a margin.
fn top_left(display: &Display) -> Vec2 {
    vec2(display.rect.min.x + 0.15, display.rect.max.y - 0.15)
}

fn telemetry(canvas: &mut Canvas, world: &World, ship: Entity, display: &Display) {
    let (ship, frame) = (&world.entities.ships[ship], &world.entities.frames[ship]);
    let start = top_left(display);
    let line = vec2(0.0, -0.36);
    let speed = frame.vel.length();
    // Compass style: clockwise from the starting direction.
    let heading = (-frame.heading.to_degrees()).rem_euclid(360.0) as u32;
    canvas.text(&format!("SPD {speed:03.0} M/S"), start, GREEN);
    canvas.text(&format!("HDG {heading:03}"), start + line, GREEN);
    match ship.mode {
        FlightMode::Fine => canvas.text("FINE", start + line * 2.0, GREEN),
        FlightMode::Cruise => {
            canvas.text("CRUISE", start + line * 2.0, AMBER);
            // Throttle bar.
            let bar_start = start + line * 3.0 + vec2(0.0, -0.1);
            let length = 1.9;
            let bar_end = bar_start + vec2(length, 0.0);
            canvas.line(bar_start, bar_end, 0.14, 0, DIM_GREEN);
            if ship.throttle > 0.0 {
                let filled = bar_start + vec2(length * ship.throttle, 0.0);
                canvas.line(bar_start, filled, 0.14, 1, AMBER);
            }
        }
    }

    // Which way the ship is drifting, relative to the bow.
    let radius = 0.42;
    let dial = vec2(display.rect.max.x - 0.55, display.rect.center().y);
    canvas.circle(dial, radius, DIM_GREEN);
    canvas.rect(dial, vec2(0.08, 0.2), 0.0, 1, GREEN);
    let drift = frame.to_local(frame.pos + frame.vel).truncate();
    if drift.length() > 0.2 {
        let reach = (drift / ship.mode.top_speed()).clamp_length_max(1.0) * radius;
        canvas.line(dial, dial + reach, 0.05, 2, AMBER);
    }
    // How fast it goes sideways, and to which side.
    let side = match drift.x {
        ..-0.5 => "L",
        0.5.. => "R",
        _ => " ",
    };
    let text = format!("{side}{:02.0}", drift.x.abs());
    let width = (text.len() * 4 - 1) as f32 * TEXT;
    let color = if side == " " { GREEN } else { AMBER };
    canvas.text(&text, dial + vec2(width * -0.5, -radius - 0.08), color);
}

fn air(canvas: &mut Canvas, world: &World, ship: Entity, display: &Display) {
    let air = world.entities.ships[ship].air;
    let color = if air < 0.3 { RED } else { GREEN };
    let start = top_left(display);
    canvas.text(&format!("AIR {:03.0}", air * 100.0), start, color);
    let from = start + vec2(0.0, -0.5);
    let length = display.rect.size().x - 0.3;
    canvas.line(from, from + vec2(length, 0.0), 0.2, 0, DIM_GREEN);
    if air > 0.0 {
        canvas.line(from, from + vec2(length * air, 0.0), 0.2, 1, color);
    }
}

fn ship_map(canvas: &mut Canvas, world: &World, ship: Entity, display: &Display) {
    let entities = &world.entities;
    let layout = &entities.structures[ship].layout;
    let hull = layout.hull;
    let count = layout.decks.len() as f32;
    let slot = display.rect.size() / vec2(count, 1.0);
    // Leave a margin, and a line of text above.
    let scale = ((slot - vec2(0.3, 0.6)) / hull.size()).min_element();

    for (i, deck) in layout.decks.iter().enumerate() {
        let left = display.rect.min.x + slot.x * i as f32;
        let center = vec2(left + slot.x * 0.5, display.rect.center().y - 0.15);
        let on_map = |p: Vec2| center + (p - hull.center()) * scale;
        let name = format!("DECK {}", i + 1);
        canvas.text(&name, vec2(on_map(hull.min).x, display.rect.max.y - 0.12), GREEN);

        // The floor in strips, as it can have any shape.
        const STRIPS: usize = 24;
        let step = hull.size().y / STRIPS as f32;
        for strip in 0..STRIPS {
            let y = hull.min.y + (strip as f32 + 0.5) * step;
            let ends = layout.outline.iter().zip(layout.outline.iter().cycle().skip(1));
            let crossings = ends.filter(|(a, b)| (a.y < y) != (b.y < y));
            let xs = crossings.map(|(a, b)| a.lerp(*b, (y - a.y) / (b.y - a.y)).x);
            let (min, max) = xs.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
            let size = vec2(max - min, step * 1.05) * scale;
            canvas.rect(on_map(vec2((min + max) * 0.5, y)), size, 0.0, 0, DIM_GREEN * 0.6);
        }
        for Prop { shape, .. } in &deck.props {
            let size = shape.half * 2.0 * scale;
            canvas.rect(on_map(shape.middle), size, shape.along.to_angle(), 1, DIM_GREEN);
        }
        let blink = 0.65 + 0.35 * (seconds(world) * 7.2).sin();
        let conditions = entities.walls[ship].conditions(layout);
        for (segment, condition) in
            deck.segments.iter().zip(conditions.skip(layout.first_segment(i)))
        {
            let color = match condition {
                Condition::Whole if segment.kind == BlockKind::Window => vec3(0.2, 0.6, 0.8),
                Condition::Whole if segment.kind == BlockKind::Screen => vec3(0.55, 0.4, 0.9),
                Condition::Whole => GREEN * 0.75,
                Condition::Damaged => AMBER,
                Condition::Destroyed => RED * blink,
            };
            let level = if condition == Condition::Whole { 1 } else { 2 };
            let width = if condition == Condition::Whole { 0.03 } else { 0.05 };
            let [a, b] = segment.ends.map(on_map);
            canvas.line(a, b, width, level, color);
        }
        for (_, (machine, place)) in (&entities.machines, &entities.places).join() {
            if place.on == ship && place.deck == i {
                let (shape, state) = (machine.shape, machine.state());
                let size = shape.half * 2.0 * scale;
                let blink = if Condition::of(state) == Condition::Destroyed { blink } else { 0.8 };
                let color = condition_color(state) * blink;
                canvas.rect(on_map(shape.middle), size, shape.along.to_angle(), 1, color);
            }
        }
        for (_, (door, place)) in (&entities.doors, &entities.places).join() {
            if place.on == ship && place.deck == i && !door.is_automatic() {
                let shape = door.kind.shape();
                let size = (shape.half * 2.0 * scale).max(Vec2::splat(0.05));
                let color = if door.open > 0.0 { RED } else { AMBER };
                canvas.rect(on_map(place.pos), size, shape.along.to_angle(), 1, color);
            }
        }
    }
}

fn environment_map(canvas: &mut Canvas, world: &World, ship: Entity, display: &Display) {
    let (radar, frame) = (&world.entities.radars[ship], &world.entities.frames[ship]);
    let center = display.rect.center();
    let radius = display.rect.size().min_element() * 0.5 - 0.08;
    // The map zooms out in manual mode, which reaches further.
    let range = radar.mode.range().max(RadarMode::Auto.range());
    let scale = radius / range;

    canvas.circle(center, radius, DIM_GREEN);
    // The map keeps the bow at the top, so it lines up with the real surroundings.
    let hull = world.entities.structures[ship].layout.hull.size() * scale;
    canvas.rect(center, hull.max(vec2(0.07, 0.12)), 0.0, 2, WHITE);

    let status = match radar.mode {
        RadarMode::Auto => "AUTO",
        RadarMode::Manual | RadarMode::Directed => "MANUAL",
        RadarMode::Off => "OFF",
    };
    let status_color = if radar.mode == RadarMode::Off { RED } else { GREEN };
    canvas.text(status, top_left(display), status_color);

    if radar.mode != RadarMode::Off {
        let range = radar.mode.range() * scale;
        if range < radius {
            canvas.circle(center, range, DIM_GREEN * 0.6);
        }
        canvas.line(center, center + Vec2::from_angle(radar.beam()) * range, 0.03, 1, GREEN * 0.6);
    }
    let mut plot = |blip: Blip, color: Vec3| {
        let at = blip.pos.extend(frame.pos.z);
        let offset = frame.to_local(at).truncate() * scale;
        if offset.length() <= radius {
            let shade = [0.4, 0.7, 1.0][blip.level];
            canvas.blip(center + offset, blip.level, color * shade * (0.3 + 0.7 * blip.freshness));
        }
    };
    radar.echoes().for_each(|blip| plot(blip, AMBER));
    radar.contacts(world.tick).for_each(|blip| plot(blip, CONTACT));
}

/// Like the environment map, with the turret at the edge of it, as it only sees one side.
fn gun_radar(canvas: &mut Canvas, world: &World, (ship, number): (Entity, u8), display: &Display) {
    canvas.text(&format!("GUN {}", number + 1), top_left(display), GREEN);
    let entities = &world.entities;
    let Some(turret) = world.turret(ship, number) else { return };
    let (Some(radar), frame) = (entities.radars.get(turret), &entities.frames[ship]) else {
        return;
    };
    let pos = entities.places[turret].pos;
    let half = display.rect.size() * 0.5 - 0.1;
    let outwards = entities.machines[turret].shape.along.perp();
    // How far the edge of the display is from its middle, that way.
    let edge = (half / outwards.abs().max(Vec2::splat(1e-3))).min_element();
    let start = display.rect.center() - outwards * edge;
    let scale = edge * 2.0 / RadarMode::Directed.range();
    let is_on = |at: Vec2| (at - display.rect.center()).abs().cmple(half + 1e-3).all();
    canvas.rect(start, vec2(0.12, 0.12), outwards.to_angle(), 2, WHITE);
    if radar.mode == RadarMode::Off {
        canvas.text("OFF", top_left(display) - vec2(0.0, 0.36), RED);
        return;
    }

    // As far as it goes before the edge of the display.
    let ray = |angle: f32| {
        let way = Vec2::from_angle(angle);
        let to_edge = (half * way.signum() - (start - display.rect.center())) / way;
        start + way * to_edge.min_element().clamp(0.0, edge * 2.0)
    };
    canvas.line(start, ray(radar.beam()), 0.03, 1, GREEN * 0.6);
    // Where shells go.
    canvas.line(start, ray(world.turret_aim(turret)), 0.015, 2, AMBER * 0.7);
    let mut plot = |blip: Blip, color: Vec3| {
        let offset = frame.to_local(blip.pos.extend(frame.pos.z)).truncate() - pos;
        let at = start + offset * scale;
        if is_on(at) {
            let shade = [0.4, 0.7, 1.0][blip.level];
            canvas.blip(at, blip.level, color * shade * (0.3 + 0.7 * blip.freshness));
        }
    };
    radar.echoes().for_each(|blip| plot(blip, AMBER));
    radar.contacts(world.tick).for_each(|blip| plot(blip, CONTACT));
}

/// A 3x5 pixel font. Each octal digit is one row, top first.
fn glyph(c: char) -> u16 {
    match c {
        'A' => 0o25755,
        'B' => 0o65656,
        'C' => 0o34443,
        'D' => 0o65556,
        'E' => 0o74647,
        'F' => 0o74644,
        'G' => 0o34553,
        'H' => 0o55755,
        'I' => 0o72227,
        'J' => 0o11152,
        'K' => 0o55655,
        'L' => 0o44447,
        'M' => 0o57755,
        'N' => 0o65555,
        'O' => 0o25552,
        'P' => 0o65644,
        'Q' => 0o25563,
        'R' => 0o65655,
        'S' => 0o34216,
        'T' => 0o72222,
        'U' => 0o55557,
        'V' => 0o55552,
        'W' => 0o55577,
        'X' => 0o55255,
        'Y' => 0o55222,
        'Z' => 0o71247,
        '0' => 0o75557,
        '1' => 0o26227,
        '2' => 0o71747,
        '3' => 0o71717,
        '4' => 0o55711,
        '5' => 0o74717,
        '6' => 0o74757,
        '7' => 0o71111,
        '8' => 0o75757,
        '9' => 0o75717,
        '/' => 0o11244,
        '-' => 0o00700,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use sim::World;

    use super::*;

    fn panel(world: &World) -> PanelId {
        PanelId { on: world.entities.ships.entities().next().unwrap(), deck: 0, index: 0 }
    }

    #[test]
    fn panels_are_hit_from_the_front_and_break_with_their_wall() {
        let mut world = World::demo(7);
        let id = panel(&world);
        let hanging = Hanging::new(&world, id).unwrap();
        let out = hanging.facing.extend(0.8);
        let from = hanging.middle() + out * 5.0;
        let distance = hanging.raycast(from, -out.normalize()).unwrap();
        assert!((distance - out.length() * 5.0).abs() < 1e-3);
        assert_eq!(hanging.raycast(from, out.normalize()), None);
        let behind = hanging.middle() - out * 5.0;
        assert_eq!(hanging.raycast(behind, out.normalize()), None);

        let whole = flat(&world, id).unwrap().1.len();
        let layout = world.entities.structures[id.on].layout.clone();
        let number = layout.first_segment(id.deck) + layout.decks[0].panels[0].segment;
        world.entities.walls[id.on].0[number] = 50;
        assert!(flat(&world, id).unwrap().1.len() < whole, "it goes dark");
        world.entities.walls[id.on].0[number] = 0;
        assert!(flat(&world, id).is_none());
    }

    #[test]
    fn everything_on_panels_fits() {
        let world = World::demo(7);
        let (size, shapes) = flat(&world, panel(&world)).unwrap();
        let corners = shapes.iter().flat_map(|(corners, _)| corners);
        assert!(corners.clone().all(|at| at.abs().cmple(size * 0.5 + 1e-4).all()));
    }
}
