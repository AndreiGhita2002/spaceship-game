// Draws every box and cylinder, and decides what the player is allowed to see.

struct Globals {
    view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    // xy: the player's position, zw: the direction they look in
    viewer: vec4<f32>,
    // x: cos of half the view cone, y: unused, z: eye height, w: fog distance
    params: vec4<f32>,
    // The ship's outline. xy: min, zw: max
    hull: vec4<f32>,
    // x: 1 if we must encode to sRGB ourselves
    output: vec4<f32>,
}

@group(0) @binding(0) var<uniform> globals: Globals;
// Distance to the nearest sight blocker for each angle from -PI to PI. See vision.rs.
@group(0) @binding(1) var visibility: texture_2d<f32>;

const PI: f32 = 3.14159265;

// These match scene.rs `Layer`.
const SHIP: i32 = 0;
const CREATURE: i32 = 1;
const OUTSIDE: i32 = 2;
const ALWAYS: i32 = 3;
const OTHER_DECK: i32 = 4;

// Light reaches this far into walls, so they show up. Matches the wall thickness.
const WALL_DEPTH: f32 = 0.3;
// The player notices everything this close, even behind them.
const NEAR_RADIUS: f32 = 1.3;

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

// 0..1: can the player see this point on the deck?
fn seen(p: vec2<f32>) -> f32 {
    let offset = p - globals.viewer.xy;
    let dist = length(offset);
    if dist < 0.01 {
        return 1.0;
    }
    let rays = i32(textureDimensions(visibility).x);
    let ray = (atan2(offset.y, offset.x) + PI) / (2.0 * PI) * f32(rays) - 0.5;
    let first = i32(floor(ray));
    let a = textureLoad(visibility, vec2<i32>((first + rays) % rays, 0), 0).r;
    let b = textureLoad(visibility, vec2<i32>((first + 1) % rays, 0), 0).r;
    let reach = max(a, b) + WALL_DEPTH;
    let clear = 1.0 - smoothstep(reach, reach + 0.06, dist);

    let cos_half = globals.params.x;
    let cone = smoothstep(cos_half - 0.025, cos_half + 0.025, dot(offset / dist, globals.viewer.zw));
    let near = 1.0 - smoothstep(NEAR_RADIUS - 0.4, NEAR_RADIUS, dist);
    return clear * max(cone, near);
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) layer: i32,
}

@vertex
fn vs_scene(
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) pos_layer: vec4<f32>,
    @location(3) size_opacity: vec4<f32>,
    @location(4) rotation: vec4<f32>,
    @location(5) color: vec3<f32>,
) -> VsOut {
    var out: VsOut;
    out.world = rotate(rotation, pos * size_opacity.xyz) + pos_layer.xyz;
    out.normal = rotate(rotation, normal);
    out.clip = globals.view_proj * vec4<f32>(out.world, 1.0);
    out.color = vec4<f32>(decode(color), size_opacity.w);
    out.layer = i32(pos_layer.w);
    return out;
}

@fragment
fn fs_scene(in: VsOut) -> @location(0) vec4<f32> {
    if in.color.a <= dither(floor(in.clip.xy)) {
        discard;
    }
    let camera = globals.camera.xyz;
    // Lights the port and stern sides differently, as those are the ones the camera sees.
    let sun = normalize(vec3<f32>(-0.45, -0.15, 0.85));
    let light = 0.35 + 0.65 * max(dot(normalize(in.normal), sun), 0.0);
    var color = in.color.rgb * light;
    var alpha = 1.0;

    if in.layer == OUTSIDE {
        // Where this pixel's line of sight crosses the deck decides whether it is seen,
        // so windows cut wedges out of the dark.
        let t = (globals.params.z - camera.z) / (in.world.z - camera.z);
        var on_deck = mix(camera.xy, in.world.xy, t);
        let is_above = in.world.z > globals.params.z;
        if is_above {
            // Tall things must not cover the ship when they are between it and the camera.
            let margin = 0.2;
            if all(on_deck > globals.hull.xy - margin) && all(on_deck < globals.hull.zw + margin) {
                discard;
            }
            // The player sees the thing itself, not what the camera sees behind it.
            on_deck = in.world.xy;
        }
        let visible = seen(on_deck);
        // Fog by depth and distance, but not by zoom.
        let offset = in.world - vec3<f32>(globals.viewer.xy, 0.0);
        let fog = 1.0 - exp(-pow(length(offset) / globals.params.w, 2.0) * 3.0);
        color = mix(color, FOG_COLOR, fog) * visible;
    } else if in.layer == CREATURE {
        alpha = seen(in.world.xy);
        if alpha < 0.02 {
            discard;
        }
    } else if in.layer == SHIP || in.layer == OTHER_DECK {
        let grey = dot(color, vec3<f32>(0.3, 0.6, 0.1));
        let remembered = grey * vec3<f32>(0.22, 0.26, 0.36);
        var visible = seen(in.world.xy);
        // The camera can look at the far side of a wall that the player can't.
        let hidden_side = in.normal.z < 0.5
            && dot(in.normal.xy, globals.viewer.xy - in.world.xy) < 0.0;
        if hidden_side || in.layer == OTHER_DECK {
            visible = 0.0;
        }
        color = mix(remembered, color, visible);
    }
    return vec4<f32>(encode(color), alpha);
}
