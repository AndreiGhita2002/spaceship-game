//! Screens that look like windows, although they are inside. Whoever looks through one doesn't see the
//! rest of the ship behind it, but the outside, as it is around a camera on the hull: drawn once more
//! with everything moved so that the camera is where the screen is. The shaders decide which it is
//! for each pixel, see `feed_at` in `common.wgsl`, and `post.wgsl` makes it look like a screen.

use glam::{Mat4, Quat, Vec2, Vec3, Vec4, vec2, vec3};
use sim::{
    BlockKind, Condition, Cover, Entity, Frame, Layout, MachineKind, Screen, Segment, Target,
    WALL_THICKNESS, World,
};

use crate::displays;
use crate::scene::{Instance, Layer, Scene, Viewer, instance, wall};
use crate::vision::LIGHT_HEIGHT;

/// How many can be drawn at once. Must match `common.wgsl`.
pub const MAX_FEEDS: usize = 4;
/// Straight pieces of all screens together. Must match `common.wgsl`.
pub const MAX_PANES: usize = 16;
/// Between the panels of a broken screen and around them, in metres.
const BEZEL: f32 = 0.05;
const PANEL_DEPTH: f32 = 0.04;
/// How wide the wall beside a screen is, at least.
const POST: f32 = 0.2;
/// From the middle of the wall to the middle of a panel.
const LIFT: f32 = WALL_THICKNESS * 0.5 + PANEL_DEPTH * 0.5;

/// What the player sees through one screen. Relative to the ship it is on.
pub struct Feed {
    /// Of the ship, among those of the `Picture`.
    pub frame: usize,
    /// How good the camera and the screen are, 0..1.
    pub quality: f32,
    /// The middle of the screen, on the floor.
    middle: Vec3,
    /// The front of the camera, on the floor.
    camera: Vec3,
    /// The way that the camera looks.
    facing: Vec2,
    /// Out of the screen, towards the people in front of it.
    normal: Vec2,
    /// The parts that are on, along the front of the wall.
    panes: Vec<[Vec2; 2]>,
}

/// How to draw one, in the space of the scene.
pub struct FeedView {
    /// Moves what is around the camera to where the screen is.
    pub to_screen: Mat4,
    /// How much that turns it.
    pub turn: f32,
    /// Only what is on the positive side of this plane is in front of the camera.
    pub plane: Vec4,
    pub panes: Vec<[Vec2; 2]>,
}

impl Feed {
    fn new(layout: &Layout, deck: usize, screen: &Screen) -> Option<Self> {
        let (camera_deck, shape) = layout.camera(screen.camera)?;
        let segments = &layout.decks[deck].segments[screen.segments()];
        let (first, last) = (segments.first()?, segments.last()?);
        let normal = side(first, screen).lerp(side(last, screen), 0.5).normalize();
        let middle = first.ends[0].midpoint(last.ends[1]) + normal * WALL_THICKNESS * 0.5;
        let facing = shape.along.perp();
        let camera = shape.middle + facing * shape.half.y;
        Some(Self {
            frame: 0,
            quality: 1.0,
            middle: middle.extend(Layout::deck_z(deck)),
            camera: camera.extend(Layout::deck_z(camera_deck)),
            facing,
            normal,
            panes: Vec::new(),
        })
    }

    /// `frame` is where the ship is in the scene.
    pub fn view(&self, frame: &Frame) -> FeedView {
        let place = Mat4::from_rotation_translation(frame.rotation(), frame.pos);
        let turn = self.facing.angle_to(-self.normal);
        let to_screen = Mat4::from_translation(self.middle)
            * Mat4::from_quat(Quat::from_rotation_z(turn))
            * Mat4::from_translation(-self.camera);
        let facing = frame.turn_to_world(self.facing).extend(0.0);
        let on_scene = |at: Vec2| frame.to_world(at.extend(0.0)).truncate();
        FeedView {
            to_screen: place * to_screen * place.inverse(),
            turn,
            plane: facing.extend(-facing.dot(frame.to_world(self.camera))),
            panes: self.panes.iter().map(|pane| pane.map(on_scene)).collect(),
        }
    }
}

/// The way that the picture on a segment faces.
fn side(segment: &Segment, screen: &Screen) -> Vec2 {
    let left = segment.shape().along.perp();
    if screen.left { left } else { -left }
}

/// The part of a segment that lights up. It bends together with the wall.
fn panel(segment: &Segment, screen: &Screen, z: f32, height: f32, layer: Layer) -> Instance {
    let mut panel = wall(segment, z + BEZEL, height - BEZEL * 2.0, Vec3::ONE, 0.0, layer);
    let lift = if screen.left { LIFT } else { -LIFT };
    if panel.bend != 0.0 {
        // Closer to the point that it bends around, or further away.
        panel.size.x -= lift * panel.bend;
    }
    let length = panel.size.x - BEZEL;
    panel.bend *= length / panel.size.x;
    panel.size = vec3(length, PANEL_DEPTH, panel.size.z);
    panel.pos += (side(segment, screen) * LIFT).extend(0.0);
    panel
}

/// A point on the picture, in metres to the right of its middle and up from its bottom.
fn on_panel(panel: &Instance, screen: &Screen, at: Vec2) -> (Vec3, f32) {
    let sign = if screen.left { 1.0 } else { -1.0 };
    let (right, out) = (-sign * at.x, sign * PANEL_DEPTH * 0.5);
    let angle = if panel.bend == 0.0 { 0.0 } else { right * panel.bend / panel.size.x };
    let own = if panel.bend == 0.0 {
        vec2(right, out)
    } else {
        let radius = panel.size.x / panel.bend;
        vec2(angle.sin() * (radius - out), radius - angle.cos() * (radius - out))
    };
    let rotation = Quat::from_array(panel.rotation);
    let yaw = (rotation * Vec3::X).truncate().to_angle() + angle;
    (panel.pos + rotation * own.extend(at.y), yaw)
}

impl Scene {
    /// The screens on the player's deck. Returns the numbers of the segments that they see through.
    pub fn add_feeds(&mut self, world: &World, ship: Entity, viewer: Viewer) -> Vec<usize> {
        let deck = viewer.deck;
        let layout = &world.entities.structures[ship].layout;
        let segments = &layout.decks[deck].segments;
        let mut clear = Vec::new();
        if layout.decks[deck].screens.is_empty() {
            return clear;
        }
        let eye = viewer.eye.truncate();
        let space = world.space(&world.entities.frames[ship]).only(ship);
        let height = Layout::deck_z(deck) + LIGHT_HEIGHT;
        let is_seen = |at: Vec2| {
            let (dir, distance) = (at - eye).normalize_and_length();
            space.level(eye.extend(height), dir, distance, Cover::Low) > distance - 0.1
        };
        for screen in &layout.decks[deck].screens {
            let works = world.working(ship, MachineKind::Camera(screen.camera));
            let is_in_front = |from: Vec3, segment: &Segment| {
                (from.truncate() - segment.middle()).dot(side(segment, screen))
                    > WALL_THICKNESS * 0.5
            };
            let Some(mut feed) = Feed::new(layout, deck, screen) else { continue };
            let (mut on, mut health) = (Vec::new(), 1.0_f32);
            for i in screen.segments() {
                let segment = &segments[i];
                let state = world.state(Target::Segment(ship, layout.first_segment(deck) + i));
                if Condition::of(state) != Condition::Whole || !is_in_front(viewer.eye, segment) {
                    continue;
                }
                if works <= 0.0 {
                    // The camera of the player only sees the backs of walls that are between them,
                    // so then the message is there.
                    let behind = !is_in_front(viewer.camera, segment);
                    let screen = Screen { left: screen.left != behind, ..*screen };
                    self.add_error(world, segment, &screen, Layout::deck_z(deck), behind);
                    continue;
                }
                let front = side(segment, screen) * WALL_THICKNESS * 0.5;
                let pane = segment.ends.map(|end| end + front);
                on.push(i);
                health = health.min(state);
                match feed.panes.last_mut() {
                    // Straight ones that touch are one.
                    Some(last)
                        if last[1].distance(pane[0]) < 1e-3
                            && (last[1] - last[0])
                                .normalize()
                                .dot((pane[1] - pane[0]).normalize())
                                > 0.99999 =>
                    {
                        last[1] = pane[1];
                    }
                    _ => feed.panes.push(pane),
                }
            }
            let seen = |pane: &[Vec2; 2]| {
                (0..=16).any(|i| is_seen(pane[0].lerp(pane[1], 0.02 + 0.06 * i as f32)))
            };
            feed.panes.retain(seen);
            // Up to the corners, or else a strip of the ship stays behind the posts. Not where a screen
            // is broken, which is why only the ends of the whole one count.
            let segments = &segments[screen.segments()];
            for (end, of) in [(0, segments.first()), (1, segments.last())] {
                let Some(at) = of.map(|of| of.ends[end] + side(of, screen) * WALL_THICKNESS * 0.5)
                else {
                    continue;
                };
                for pane in &mut feed.panes {
                    if pane[end].distance(at) < 1e-3 {
                        pane[end] += (pane[end] - pane[1 - end]).normalize() * POST;
                    }
                }
            }
            let total: usize = self.feeds.iter().map(|feed| feed.panes.len()).sum();
            let fits = self.feeds.len() < MAX_FEEDS && total + feed.panes.len() <= MAX_PANES;
            if !feed.panes.is_empty() && fits {
                // Dents in the screen disturb the picture as well.
                feed.quality = works * (0.4 + 0.6 * health);
                self.feeds.push(feed);
                clear.extend(on);
            }
        }
        clear
    }

    /// What a panel shows without a camera.
    fn add_error(&mut self, world: &World, on: &Segment, screen: &Screen, z: f32, behind: bool) {
        // Out of the player's sight, but it has to be readable. See `shows_through` in scene.wgsl.
        let wear = if behind { 2.0 } else { 0.0 };
        let height = BlockKind::Wall.shown_height();
        let mut back = panel(on, screen, z, height, Layer::Screen);
        (back.color, back.wear) = (vec3(0.03, 0.05, 0.16), wear);
        let time = displays::seconds(world);
        let blink = if (time * 1.4).fract() < 0.65 { 1.0 } else { 0.25 };
        let camera = format!("CAM {}", screen.camera + 1);
        let red = vec3(1.0, 0.2, 0.15);
        let lines = [
            (camera.as_str(), 0.055, 0.42, vec3(0.75, 0.85, 1.0)),
            ("NO SIGNAL", 0.036, 0.03, red * blink),
            ("CHECK HULL", 0.03, -0.25, vec3(1.0, 0.7, 0.2)),
        ];
        for (text, pixel, top, color) in lines {
            let width = (text.len() * 4 - 1) as f32;
            for cell in displays::text_cells(text) {
                let at = vec2(cell.x - width * 0.5, cell.y - 0.5) * pixel;
                let (pos, yaw) = on_panel(&back, screen, at + vec2(0.0, back.size.z * 0.5 + top));
                let size = vec3(pixel, 0.012, pixel);
                let cell = instance(pos, size, yaw, color, Layer::Glow);
                self.screens.push(Instance { wear, ..cell });
            }
        }
        self.walls.push(back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_are_where_their_cameras_are() {
        let layout = Layout::demo();
        let screens = layout
            .decks
            .iter()
            .enumerate()
            .flat_map(|(i, d)| d.screens.iter().map(move |s| (i, s)));
        let mut cameras = Vec::new();
        for (deck, screen) in screens {
            cameras.push(screen.camera);
            let feed = Feed::new(&layout, deck, screen).expect("it has a camera");
            assert!(!layout.covers(feed.camera.truncate()), "it is outside");
            // Wherever the ship is.
            let frame = Frame { pos: vec3(30.0, -8.0, 0.0), heading: 0.7, ..Default::default() };
            let view = feed.view(&frame);
            // What is in front of the camera is behind the screen.
            let ahead = feed.camera + feed.facing.extend(0.0) * 3.0;
            let shown = view.to_screen.transform_point3(frame.to_world(ahead));
            let shown = frame.to_local(shown).truncate();
            let segments = &layout.decks[deck].segments[screen.segments()];
            let middle = segments[0].ends[0].midpoint(segments.last().unwrap().ends[1]);
            assert!((shown - middle).dot(feed.normal) < -2.5);
            assert!((shown - middle).perp_dot(feed.normal).abs() < 1e-3);
            assert!(view.plane.dot(frame.to_world(ahead).extend(1.0)) > 2.9);
        }
        let count = cameras.len();
        cameras.sort();
        cameras.dedup();
        assert!(count > 0 && cameras.len() == count, "every screen has its own camera");
    }

    #[test]
    fn points_on_panels_are_on_the_side_that_shows_the_picture() {
        for bend in [0.0, 0.4, -0.4] {
            for left in [true, false] {
                let segment = Segment {
                    ends: [vec2(1.0, 2.0), vec2(2.0, 3.0)],
                    bend,
                    past: [0.0; 2],
                    kind: sim::BlockKind::Screen,
                    wall: Default::default(),
                    wear: 0.5,
                    materials: [None; 2],
                    hull: false,
                };
                let screen = Screen { first: 0, count: 1, left, camera: 0 };
                let panel = panel(&segment, &screen, 0.0, 1.3, Layer::Ship);
                let normal = side(&segment, &screen);
                let at = |x| on_panel(&panel, &screen, vec2(x, 0.5)).0.truncate();
                assert!((at(0.3) - at(-0.3)).normalize().dot(normal.perp()) > 0.99, "to the right");
                let (a, b) = (at(-panel.size.x * 0.5), at(panel.size.x * 0.5));
                for (point, end) in [(a, segment.ends[0]), (b, segment.ends[1])] {
                    let end = if left { segment.ends[0] + segment.ends[1] - end } else { end };
                    let away = (point - end).dot(normal);
                    assert!((0.1..0.3).contains(&away), "{away} {bend} {left}");
                    assert!(point.distance(end) < 0.3);
                }
            }
        }
    }
}
