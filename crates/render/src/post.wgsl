// The style of the picture, put over the finished scene. See look.rs. The HUD comes afterwards.
// Stands alone, without common.wgsl.

struct Post {
    // xy: size of the scene in its own pixels, z: how many pixels of the screen each covers,
    // w: 1 if the screen encodes to sRGB by itself
    scene: vec4<f32>,
    // Where the pattern is attached, so that it stays on the floor when the camera moves. z: seconds
    anchor: vec4<f32>,
    // x: strength on what is seen, y: strength on what is not, z: pattern, w: number of shades
    dither: vec4<f32>,
    // tint, contrast, outline, glow
    first: vec4<f32>,
    // grain, scanlines, fringe, vignette
    second: vec4<f32>,
    dark: vec4<f32>,
    middle: vec4<f32>,
    bright: vec4<f32>,
    unseen: vec4<f32>,
    // xy: how many blocks cover the screen. More than the scene has if that is scaled up smoothly
    grid: vec4<f32>,
    // How good the picture of each feed is, 0..1. See feeds.rs
    feeds: vec4<f32>,
}

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var scene: texture_2d<f32>;
// x: how visible it is to the player, y: which way it faces, z: how far away it is. See `about`
@group(0) @binding(2) var facts: texture_2d<f32>;
// What is on the displays, always as sharp as the screen. Empty if the scene is too, and has them itself.
@group(0) @binding(3) var screens: texture_2d<f32>;

@vertex
fn vs_post(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 1.0, 1.0);
}

fn inside(at: vec2<f32>) -> vec2<i32> {
    return vec2<i32>(clamp(at, vec2<f32>(0.0), post.scene.xy - 1.0));
}

fn color_at(at: vec2<f32>) -> vec3<f32> {
    return textureLoad(scene, inside(at), 0).rgb;
}

fn facts_at(at: vec2<f32>) -> vec3<f32> {
    let here = textureLoad(facts, inside(at), 0).rgb;
    // Displays are as flat as the floor.
    return vec3<f32>(here.x, select(here.y, 0.86, here.y > 0.998), here.z);
}

// Which feed is shown here, or -1.
fn feed_at(at: vec2<f32>) -> i32 {
    let marked = textureLoad(facts, inside(at), 0).a;
    return select(-1, clamp(i32(round((marked - 0.1) / 0.15)), 0, 3), marked < 0.8 && marked > 0.05);
}

fn is_scaled() -> bool {
    return any(post.scene.xy != post.grid.xy);
}

// How to mix the four pixels around a place in the scene.
struct Between {
    corner: vec2<f32>,
    part: vec2<f32>,
}

fn between(at: vec2<f32>) -> Between {
    return Between(floor(at), at - floor(at));
}

// Smooth, if the scene is scaled up.
fn smooth_color(at: vec2<f32>) -> vec3<f32> {
    if !is_scaled() {
        return color_at(at);
    }
    let b = between(at);
    let x = vec2<f32>(1.0, 0.0);
    let above = mix(color_at(b.corner), color_at(b.corner + x), b.part.x);
    let below = mix(color_at(b.corner + x.yx), color_at(b.corner + 1.0), b.part.x);
    return mix(above, below, b.part.y);
}

// 0..1: is there a display here, with nothing in front of it?
fn uncovered(at: vec2<f32>) -> f32 {
    let b = between(at);
    let x = vec2<f32>(1.0, 0.0);
    let above = mix(textureLoad(facts, inside(b.corner), 0).y, textureLoad(facts, inside(b.corner + x), 0).y, b.part.x);
    let below = mix(textureLoad(facts, inside(b.corner + x.yx), 0).y, textureLoad(facts, inside(b.corner + 1.0), 0).y, b.part.x);
    return smoothstep(0.9, 0.99, mix(above, below, b.part.y));
}

// What is on a display at this pixel of the screen.
fn screen_at(clip: vec2<f32>, at: vec2<f32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(screens));
    let pixel = vec2<i32>(clip);
    if any(pixel < vec2<i32>(0)) || any(pixel >= size) {
        return vec4<f32>(0.0);
    }
    let here = textureLoad(screens, pixel, 0);
    if here.a == 0.0 {
        return here;
    }
    return here * uncovered(at);
}

fn brightness(color: vec3<f32>) -> f32 {
    return dot(color, vec3<f32>(0.3, 0.59, 0.11));
}

fn random(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.1031);
    q += dot(q, q.zyx + 31.32);
    return fract((q.x + q.y) * q.z);
}

fn grid2(p: vec2<f32>) -> f32 {
    let a = floor(p);
    return fract(a.x * 0.5 + a.y * a.y * 0.75);
}

// 0..1, evenly spread.
fn threshold(p: vec2<f32>) -> f32 {
    if post.dither.z < 0.5 {
        return grid2(p * 0.5) * 0.25 + grid2(p) + 0.03;
    } else if post.dither.z < 1.5 {
        // Diagonal strokes, a bit uneven.
        let stroke = fract((p.x + p.y) / 5.0);
        return clamp(abs(stroke * 2.0 - 1.0) * 0.85 + random(vec3<f32>(p, 1.0)) * 0.15, 0.02, 0.98);
    }
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

// Light that spills over from bright things.
fn glow(at: vec2<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let scale = post.scene.y / 300.0;
    for (var ring = 0; ring < 3; ring++) {
        let radius = (1.5 + 3.5 * f32(ring * ring)) * scale;
        for (var i = 0; i < 8; i++) {
            let angle = (f32(i) + f32(ring) * 0.33) * 0.7854;
            let there = at + vec2<f32>(cos(angle), sin(angle)) * radius;
            let screen = screen_at((there + 0.5) / post.scene.xy * post.grid.xy * post.scene.z, there);
            let color = color_at(there) * (1.0 - screen.a) + screen.rgb;
            let most = max(color.r, max(color.g, color.b));
            sum += color * smoothstep(0.45, 0.95, most) / f32(ring + 1);
        }
    }
    return sum / 14.67;
}

// 0..1: is this the edge of something?
fn edge(at: vec2<f32>, here: vec3<f32>) -> f32 {
    let wide = max(1.0, round(post.scene.y / 700.0));
    let x = vec2<f32>(wide, 0.0);
    let y = vec2<f32>(0.0, wide);
    let left = facts_at(at - x);
    let right = facts_at(at + x);
    let up = facts_at(at - y);
    let down = facts_at(at + y);
    // Only the closer side gets a line, so that it is thin.
    let step = max(left.z + right.z, up.z + down.z) - 2.0 * here.z;
    let turn = max(abs(right.y - here.y), abs(down.y - here.y));
    return max(smoothstep(0.02, 0.05, step), smoothstep(0.1, 0.25, turn) * 0.7);
}

// What a camera sees, as its screen shows it. `cell` is the block of the picture, for patterns.
fn through_screen(feed: i32, place: vec2<f32>, cell: vec2<f32>) -> vec3<f32> {
    let bad = 1.0 - post.feeds[feed];
    let time = post.anchor.z;
    let own = smooth_color(place);
    let size = post.scene.y / 400.0;
    // Bad ones slip sideways in bands.
    let band = floor(cell.y / post.grid.y * 38.0 + time * 1.7);
    let tick = floor(time * 9.0) % 512.0;
    let slips = step(1.0 - bad * 0.75, random(vec3<f32>(band, tick, 1.0)));
    let slip = (random(vec3<f32>(band, tick, 2.0)) - 0.5) * slips * bad * 90.0 * size;
    let there = place + vec2<f32>(slip, 0.0);
    // The colours don't quite line up.
    let fringe = vec2<f32>((1.1 + 5.0 * bad) * size, 0.0);
    var color = own;
    if feed_at(there) == feed {
        color = smooth_color(there);
    }
    if feed_at(there - fringe) == feed {
        color.r = smooth_color(there - fringe).r;
    }
    if feed_at(there + fringe) == feed {
        color.b = smooth_color(there + fringe).b;
    }
    color = mix(color, vec3<f32>(brightness(color)), bad * 0.7);
    // Screens are never quite black.
    color = color * 1.1 + vec3<f32>(0.010, 0.016, 0.024);
    // Now and then the picture is lost.
    let lost = step(1.0 - bad * bad * 0.5, random(vec3<f32>(floor(time * 5.0) % 512.0, f32(feed), 3.0)));
    let snow = random(vec3<f32>(floor(cell / 2.0), floor(time * 24.0) % 64.0));
    color = mix(color, vec3<f32>(snow * 0.5), clamp(bad * bad * 0.6 + lost * 0.6, 0.0, 0.9));
    let period = 4.0;
    color *= 1.0 - 0.3 * step(period * 0.5, cell.y % period);
    let bar = fract(time * 0.11 - cell.y / post.grid.y);
    return color * (1.0 + (0.12 + 0.4 * bad) * smoothstep(0.9, 0.99, bar));
}

fn decode(color: vec3<f32>) -> vec3<f32> {
    return select(pow((color + 0.055) / 1.055, vec3<f32>(2.4)), color / 12.92, color <= vec3<f32>(0.04045));
}

@fragment
fn fs_post(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let block = post.scene.z;
    // In blocks, for patterns, and then in pixels of the scene.
    let cell = floor(clip.xy / block);
    let place = (cell + 0.5) * (post.scene.xy / post.grid.xy) - 0.5;
    let at = floor(place + 0.5);
    let here = facts_at(at);
    let visible = here.x;
    let from_center = cell / post.grid.xy * 2.0 - 1.0;
    let corner = dot(from_center, from_center) * 0.5;

    var color = smooth_color(place);
    let feed = feed_at(at);
    if feed >= 0 {
        color = through_screen(feed, place, cell);
    } else if post.second.z > 0.0 {
        // None out of sight: what fades there is made of dots, and those would turn into coloured bands.
        let shift = from_center * corner * post.second.z * post.scene.y * 0.008 * smoothstep(0.3, 0.9, visible);
        color.r = smooth_color(place + shift).r;
        color.b = smooth_color(place - shift).b;
    }
    let screen = screen_at(clip.xy, place);
    color = color * (1.0 - screen.a) + screen.rgb;
    if post.first.w > 0.0 {
        color += glow(at) * post.first.w * 1.6;
    }
    // Darkens shadows and brightens light.
    color = 0.3 * pow(max(color, vec3<f32>(0.0)) / 0.3, vec3<f32>(1.0 + post.first.y));

    // Strong colours mean something, like people and displays, so they stay clear.
    let most = max(color.r, max(color.g, color.b));
    let least = min(color.r, min(color.g, color.b));
    let strong = smoothstep(0.55, 0.85, (most - least) / max(most, 0.01)) * smoothstep(0.15, 0.4, most);
    if post.first.x > 0.0 {
        let light = clamp(brightness(color), 0.0, 1.0);
        var tinted = mix(post.dark.rgb, post.middle.rgb, min(light * 2.0, 1.0));
        tinted = mix(tinted, post.bright.rgb, max(light * 2.0 - 1.0, 0.0));
        tinted = mix(light * post.unseen.rgb, tinted, visible);
        color = mix(color, tinted, post.first.x * (1.0 - 0.75 * strong));
    }
    if post.first.z > 0.0 {
        let line = edge(at, here) * post.first.z;
        // Dark lines would be lost in the dark, so there they are faint and light.
        let inked = mix(color + post.unseen.rgb * 0.16, color * 0.12, smoothstep(0.1, 0.25, brightness(color)));
        color = mix(color, inked, line);
    }
    color *= 1.0 - post.second.w * smoothstep(0.1, 1.0, corner) * 0.85;
    if post.second.x > 0.0 {
        // 24 frames per second, like film.
        let frame = floor(post.anchor.z * 24.0) % 64.0;
        color += (random(vec3<f32>(cell, frame)) - 0.5) * post.second.x * 0.16;
    }

    // Displays have to stay readable.
    let dither = mix(post.dither.y, post.dither.x * (1.0 - 0.8 * strong), visible) * (1.0 - screen.a);
    if dither > 0.0 {
        // By brightness, so that colours stay the same.
        let light = clamp(brightness(color), 0.0, 1.0);
        let steps = post.dither.w - 1.0;
        let shade = floor(light * steps + threshold(cell - post.anchor.xy)) / steps;
        color = mix(color, color * shade / max(light, 0.004), dither);
    }
    if post.second.y > 0.0 {
        let period = max(block, 3.0);
        let row = floor(clip.y) % period;
        color *= 1.0 - post.second.y * 0.5 * step(period - 1.5, row);
    }
    color = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    if post.scene.w > 0.5 {
        color = decode(color);
    }
    return vec4<f32>(color, 1.0);
}
