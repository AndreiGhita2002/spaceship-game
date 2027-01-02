// Shared by scene.wgsl and dust.wgsl: added to the start of both.

const MAX_LIGHTS: i32 = 16;

const MAX_FRAMES: i32 = 8;
const MAX_PANES: i32 = 16;

struct Light {
    // w: how far it reaches, or 0 if unused. Negative if it reaches other decks
    pos_range: vec4<f32>,
    // w: angle that its row of `visibility` is turned by. For `lamps`: how much of it comes back from everything around
    color: vec4<f32>,
}

// Something that moves with everything on it, like a ship.
struct Frame {
    pos: vec4<f32>,
    // Quaternion
    turn: vec4<f32>,
}

struct Globals {
    view_proj: mat4x4<f32>,
    // From the screen back to the space of the scene
    inverse_view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    // xy: the player's position, zw: the direction they look in
    viewer: vec4<f32>,
    // x: cos of half the view cone, y: time in seconds, z: eye height, w: fog distance
    params: vec4<f32>,
    // The outline of the closest ship, in its own space. xy: min, zw: max
    hull: vec4<f32>,
    // Where that ship is. xy: position, zw: cos and sin of its heading
    hull_place: vec4<f32>,
    // What the player stands on, in the megastructure: the scene is drawn relative to it, but
    // heights are the same. xy: position, zw: cos and sin of its heading
    base: vec4<f32>,
    // x: 1 if we must encode to sRGB ourselves, yz: size of the scene in pixels,
    // w: 1 to see everything
    output: vec4<f32>,
    // x: 0..1, light outside that doesn't come from lamps
    // y: the biome. 0: towers, 1: concrete, 2: space
    // z: how high the roof of the closest ship is on average, in its own space
    outside: vec4<f32>,
    // rgb: colour of the outside where the player can't see it, or if w is 1, what to multiply its
    // brightness with
    unseen: vec4<f32>,
    // Nothing on the negative side of this plane is drawn: what is behind a camera
    clip: vec4<f32>,
    // Screens that show the outside, see feeds.rs. x: number of `panes`, y: which feed is being drawn, or
    // -1 for what the player sees by themselves, z: how much the space of this feed is turned
    feed: vec4<f32>,
    // The ends of every straight part of a screen
    panes: array<vec4<f32>, MAX_PANES>,
    // x: the feed that it shows
    pane_feeds: array<vec4<f32>, MAX_PANES>,
    lamps: array<Light, MAX_LIGHTS>,
    ceiling_lights: array<Light, MAX_LIGHTS>,
    frames: array<Frame, MAX_FRAMES>,
    doors: array<Door, MAX_UNCOVERED>,
}

// Matches renderer.rs.
const MAX_UNCOVERED: i32 = 16;

// The closest doors in sight, as boxes on the floors of streets, closest first. See `Uncovered` in passages.rs.
struct Door {
    // xy: the direction along it, zw: half of its size along that and across
    shape: vec4<f32>,
    // xy: its middle, z: how high it is, or 0 without one, w: 0..1, how much of it is drawn
    at: vec4<f32>,
}

@group(0) @binding(0) var<uniform> globals: Globals;
// Distance to the nearest sight blocker for each angle from -PI to PI. See vision.rs.
// The first row is for the player, and the others for the ceiling lights.
@group(0) @binding(1) var visibility: texture_2d<f32>;

const PI: f32 = 3.14159265;

// These match scene.rs `Layer`.
const SHIP: i32 = 0;
const CREATURE: i32 = 1;
const OUTSIDE: i32 = 2;
const ALWAYS: i32 = 3;
const OTHER_DECK: i32 = 4;
const GLOW: i32 = 5;
const OUTSIDE_GLOW: i32 = 6;
const GROUND: i32 = 7;
const DRIFTING: i32 = 8;
const WALL: i32 = 9;
const SAMPLE: i32 = 10;
const PLATFORM: i32 = 11;
const HEARD: i32 = 12;
const OVERLAY: i32 = 14;
const SCREEN: i32 = 13;
const HULL: i32 = 15;
const SOLID: i32 = 16;
const STREET_WALL: i32 = 17;
const STREET_DOOR: i32 = 18;
const STREET_DETAIL: i32 = 19;
const STREET_HANGING: i32 = 20;
const VOID_WALL: i32 = 21;

// Light reaches this far into walls, so they show up. Matches the wall thickness.
const WALL_DEPTH: f32 = 0.3;
// The player notices everything this close, even behind them.
const NEAR_RADIUS: f32 = 1.3;
// Matches scene.rs.
const EYE_HEIGHT: f32 = 0.7;

const FOG_COLOR: vec3<f32> = vec3<f32>(0.018, 0.03, 0.05);

fn encode(color: vec3<f32>) -> vec3<f32> {
    if globals.output.x < 0.5 {
        return color;
    }
    let c = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

// 0..1 noise with an even, fine pattern, for dissolving without blending.
fn dither(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

// Colours are written in Rust as they should look on screen; lighting needs linear light.
fn decode(color: vec3<f32>) -> vec3<f32> {
    return pow(color, vec3<f32>(2.2));
}

// Rotates by a unit quaternion.
fn rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// How far it is to the first wall in the two known directions next to `offset`. `row` and `turn` are as in `unblocked`.
fn sight_reaches(offset: vec2<f32>, row: i32, turn: f32) -> vec2<f32> {
    let rays = i32(textureDimensions(visibility).x);
    let angle = fract((atan2(offset.y, offset.x) - turn + PI) / (2.0 * PI));
    let first = i32(floor(angle * f32(rays) - 0.5));
    let a = textureLoad(visibility, vec2<i32>((first + rays) % rays, row), 0).r;
    let b = textureLoad(visibility, vec2<i32>((first + 1) % rays, row), 0).r;
    return vec2<f32>(a, b);
}

fn sight_reach(offset: vec2<f32>, row: i32, turn: f32) -> f32 {
    let reaches = sight_reaches(offset, row, turn);
    return max(reaches.x, reaches.y);
}

// 0..1: is there nothing in the way between two points on a deck? `row` is the map of the first,
// which is turned by `turn`.
fn unblocked(offset: vec2<f32>, row: i32, turn: f32, softness: f32) -> f32 {
    let reach = sight_reach(offset, row, turn) + WALL_DEPTH;
    return 1.0 - smoothstep(reach, reach + softness, length(offset));
}

// 0..1: can the player see this point on the deck?
fn seen(p: vec2<f32>) -> f32 {
    let offset = p - globals.viewer.xy;
    let dist = length(offset);
    if dist < 0.01 || globals.output.w > 0.5 {
        return 1.0;
    }
    return unblocked(offset, 0, 0.0, 0.06) * faced(offset);
}

// Is that where the player looks, or close to them? No matter what is in the way.
fn faced(offset: vec2<f32>) -> f32 {
    let dist = max(length(offset), 0.01);

    let cos_half = globals.params.x;
    let cone = smoothstep(cos_half - 0.025, cos_half + 0.025, dot(offset / dist, globals.viewer.zw));
    let near = 1.0 - smoothstep(NEAR_RADIUS - 0.4, NEAR_RADIUS, dist);
    return max(cone, near);
}

const SUN: vec3<f32> = vec3<f32>(-0.4623, -0.1541, 0.8732);

// There is only dust below this height, so things on the flight plane stay clear.
const DUST_TOP: f32 = -5.0;
// Further than anything that is drawn.
const FAR: f32 = 2048.0;

// Stores a distance in an ordinary 8 bit texture, as WebGL2 may not be able to draw to others.
// 0 means there is no outside to see at this pixel.
fn pack_distance(distance: f32) -> vec4<f32> {
    let parts = fract(clamp(distance / FAR, 0.0, 0.9999) * vec3<f32>(1.0, 255.0, 65025.0));
    return vec4<f32>(parts - parts.yzz * vec3<f32>(1.0 / 255.0, 1.0 / 255.0, 0.0), 1.0);
}

fn unpack_distance(texel: vec4<f32>) -> f32 {
    return dot(texel.rgb, vec3<f32>(1.0, 1.0 / 255.0, 1.0 / 65025.0)) * FAR;
}

// One triangle that covers the whole screen, behind everything.
fn fullscreen(index: u32) -> vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 1.0, 1.0);
}

// Direction the camera looks in at a point on the screen. 0..1 from the top left.
fn pixel_ray(at: vec2<f32>) -> vec3<f32> {
    let ndc = vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.5, 1.0);
    let point = globals.inverse_view_proj * ndc;
    return normalize(point.xyz / point.w - globals.camera.xyz);
}

// Which feed the player sees when they look towards a point, or -1. `margin` is how far behind the
// screen it has to be.
fn feed_towards(p: vec2<f32>, margin: f32) -> f32 {
    let eye = globals.viewer.xy;
    for (var i = 0; i < i32(globals.feed.x); i++) {
        let a = globals.panes[i].xy;
        let along = globals.panes[i].zw - a;
        let size = length(along);
        let normal = vec2<f32>(-along.y, along.x) / size;
        let before = dot(eye - a, normal);
        let after = dot(p - a, normal);
        if before * after >= 0.0 || abs(after) < margin {
            continue;
        }
        let crossing = mix(eye, p, before / (before - after));
        let part = dot(crossing - a, along) / (size * size);
        if part < 0.0 || part > 1.0 || unblocked(crossing - eye, 0, globals.feed.z, 0.06) < 0.5 {
            continue;
        }
        return globals.pane_feeds[i].x;
    }
    return -1.0;
}

// The same for a pixel. 0..1 from the top left. What counts is where its line of sight is at the
// height of the top of windows, as low walls hide what is below.
fn feed_at(at: vec2<f32>) -> f32 {
    if globals.feed.x < 0.5 {
        return -1.0;
    }
    let camera = globals.camera.xyz;
    let dir = pixel_ray(at);
    return feed_towards(camera.xy + dir.xy * ((globals.params.z - 0.35 - camera.z) / dir.z), 0.0);
}

fn in_concrete() -> bool {
    return globals.outside.y == 1.0;
}

fn in_space() -> bool {
    return globals.outside.y == 2.0;
}

fn fog_color() -> vec3<f32> {
    if in_concrete() {
        return vec3<f32>(0.10, 0.105, 0.11);
    }
    return FOG_COLOR * globals.outside.x;
}

// Fog by depth and distance, but not by zoom.
fn fog_amount(p: vec3<f32>) -> f32 {
    if in_space() {
        return 0.0;
    }
    let offset = p - vec3<f32>(globals.viewer.xy, 0.0);
    return 1.0 - exp(-pow(length(offset) / globals.params.w, 2.0) * 3.0);
}

// How bright a lamp on the megastructure is at some distance.
fn lamp_strength(dist: f32, range: f32) -> f32 {
    let edge = max(1.0 - pow(dist / range, 2.0), 0.0);
    return edge * edge / (1.0 + pow(dist / 14.0, 2.0));
}

// From the space of the scene to that of the megastructure.
fn to_world(p: vec3<f32>) -> vec3<f32> {
    let turn = globals.base.zw;
    return vec3<f32>(
        p.x * turn.x - p.y * turn.y + globals.base.x,
        p.x * turn.y + p.y * turn.x + globals.base.y,
        p.z,
    );
}

// The other way, for directions.
fn to_scene(v: vec3<f32>) -> vec3<f32> {
    let turn = globals.base.zw;
    return vec3<f32>(v.x * turn.x + v.y * turn.y, v.y * turn.x - v.x * turn.y, v.z);
}

// From the space of the scene to that of the closest ship.
fn turn_to_hull(v: vec3<f32>) -> vec3<f32> {
    let turn = globals.hull_place.zw;
    return vec3<f32>(v.x * turn.x + v.y * turn.y, v.y * turn.x - v.x * turn.y, v.z);
}

fn to_hull(p: vec3<f32>) -> vec3<f32> {
    return turn_to_hull(p - vec3<f32>(globals.hull_place.xy, 0.0));
}

fn hash(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Smooth random values, with a period of about 1.
fn bumps(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let part = p - cell;
    let t = part * part * (3.0 - 2.0 * part);
    let near = mix(hash(cell), hash(cell + vec2<f32>(1.0, 0.0)), t.x);
    let far = mix(hash(cell + vec2<f32>(0.0, 1.0)), hash(cell + vec2<f32>(1.0, 1.0)), t.x);
    return mix(near, far, t.y);
}

// The sun of the concrete biome, in megastructure space. It lights everything that the broken
// ceiling lets it. The ceiling is never drawn, as the camera would be looking through it.
const CONCRETE_SUN: vec3<f32> = vec3<f32>(-0.3714, 0.2785, 0.8857);
const CEILING_Z: f32 = 110.0;
const PANEL: f32 = 34.0;
const BEAM: f32 = 1.5;

// 0..1: how much of the ceiling is there. `blur` is the width of the edges in metres.
fn ceiling(p: vec2<f32>, blur: f32) -> f32 {
    let cell = floor(p / PANEL);
    let part = p - cell * PANEL;
    // Beams run along the edges of the panels, and mostly survived.
    let to_edge = min(part, PANEL - part);
    let line = floor(p / PANEL + 0.5);
    let has_beam = vec2<f32>(
        step(0.2, hash(vec2<f32>(line.x, cell.y) + 71.0)),
        step(0.2, hash(vec2<f32>(cell.x, line.y) + 137.0)),
    );
    let beams = (1.0 - smoothstep(vec2<f32>(BEAM - blur), vec2<f32>(BEAM + blur), to_edge)) * has_beam;
    // Panels are missing in clusters, and some have bits broken off.
    let missing = hash(cell) * 0.5 + bumps(cell * 0.31 + 5.0);
    let bite = 13.0 * smoothstep(0.5, 0.85, bumps(p / 9.0) * 0.8 + bumps(p / 2.3) * 0.2);
    let panel = step(missing, 0.9) * smoothstep(bite - blur, bite + blur, min(to_edge.x, to_edge.y) + 0.01 + blur);
    return max(panel, max(beams.x, beams.y));
}

// 0..1: does sunlight reach this point? Only for the concrete biome.
fn sunshine(p: vec3<f32>, blur: f32) -> f32 {
    let world = to_world(p);
    let slope = CONCRETE_SUN.xy / CONCRETE_SUN.z;
    var light = 1.0 - ceiling(world.xy + slope * (CEILING_Z - world.z), blur);
    let local_slope = turn_to_hull(to_scene(vec3<f32>(slope, 0.0))).xy;
    // The ship.
    if p.z < -3.0 {
        let half = (globals.hull.zw - globals.hull.xy) * 0.5;
        let offset = abs(to_hull(p).xy - local_slope * p.z - (globals.hull.xy + globals.hull.zw) * 0.5) - half;
        light *= smoothstep(-blur, blur, max(offset.x, offset.y));
    }
    return light;
}

// Size in metres of a pixel at some distance from the camera.
fn pixel_size(far: f32) -> f32 {
    return far * 0.354 / globals.output.z;
}

