// Draws every box and cylinder, and decides what the player is allowed to see. Follows common.wgsl.

// Made by `fs_distance` and dust.wgsl, at a lower resolution than the screen.
@group(1) @binding(0) var distances: texture_2d<f32>;
@group(1) @binding(1) var dust: texture_2d<f32>;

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

// Light from the ship's ceilings.
fn ceiling_light(p: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < MAX_LIGHTS; i++) {
        let light = globals.ceiling_lights[i];
        let offset = light.pos_range.xyz - p;
        let dist = length(offset);
        // The floors between decks stop light.
        if dist >= light.pos_range.w || offset.z < -0.1 || offset.z > 2.3 {
            continue;
        }
        let edge = 1.0 - pow(dist / light.pos_range.w, 2.0);
        let facing = max(dot(normal, offset / dist) * 0.85 + 0.15, 0.0);
        let strength = facing * edge * edge / (1.0 + dist * dist * 0.12);
        if strength > 0.002 {
            sum += light.color.rgb * strength * unblocked(-offset.xy, i + 1, 0.25);
        }
    }
    return sum * 4.0;
}

// Height of the concrete slabs that make up the ground, above the lowest ones.
const SLAB: f32 = 22.0;
fn slab_height(p: vec2<f32>) -> f32 {
    let height = hash(floor(p / SLAB) + 17.0);
    return 0.25 * height + 2.2 * step(0.9, height);
}

// Colour of the concrete biome's ground, with light. `far` is the distance to the camera.
fn concrete_ground(p: vec3<f32>, base: vec3<f32>, far: f32) -> vec3<f32> {
    let world = to_world(p).xy;
    let pixel = pixel_size(far);
    let cell = floor(world / SLAB);
    let part = world - cell * SLAB;
    let to_edge = min(part, SLAB - part);
    let edge = min(to_edge.x, to_edge.y);

    // Stains, big to small. The finest ones would shimmer from far away.
    let fine = bumps(world / 0.7) * clamp(1.3 - pixel * 2.0, 0.0, 1.0);
    let stains = bumps(world / 47.0) * 0.45 + bumps(world / 11.0 + 9.0) * 0.3 + bumps(world / 2.9) * 0.15 + fine * 0.1;
    var shade = 0.68 + 0.5 * stains;
    shade *= 0.9 + 0.2 * hash(cell + 3.0);
    // Streaks where water ran along the slabs.
    shade *= 1.0 - 0.25 * smoothstep(0.6, 0.9, bumps(world * vec2<f32>(0.45, 0.03)));
    // Gaps between the slabs, no thinner than a pixel but fainter instead.
    let gap = max(0.14, pixel * 0.7);
    shade *= 1.0 - 0.6 * (0.14 / gap) * (1.0 - smoothstep(gap * 0.5, gap * 1.5, edge));

    // Raised slabs cast shadows on the ones behind them.
    let height = slab_height(world);
    let slope = CONCRETE_SUN.xy / CONCRETE_SUN.z;
    var sun = sunshine(p, max(0.3, pixel));
    for (var i = 1; i <= 4; i++) {
        let up = f32(i) * 0.6;
        if slab_height(world + slope * up) > height + up {
            sun = 0.0;
        }
    }
    return base * shade * (concrete_ambient() + CONCRETE_SUNLIGHT * CONCRETE_SUN.z * sun);
}

const CONCRETE_SUNLIGHT: vec3<f32> = vec3<f32>(1.5, 1.36, 1.12);

// Light in the shadows. The background light setting makes it stronger.
fn concrete_ambient() -> vec3<f32> {
    return vec3<f32>(0.055, 0.07, 0.095) + vec3<f32>(0.4) * globals.outside.x;
}

// Light from lamps on the megastructure.
fn lamp_light(p: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < MAX_LIGHTS; i++) {
        let lamp = globals.lamps[i];
        let offset = lamp.pos_range.xyz - p;
        let dist = length(offset);
        if dist < lamp.pos_range.w {
            let facing = max(dot(normal, offset / dist), 0.0);
            sum += lamp.color.rgb * facing * lamp_strength(dist, lamp.pos_range.w);
        }
    }
    return sum * 5.0;
}

// 0..1: can the player see this point outside the ship? Negative if it should not be drawn.
fn outside_visibility(p: vec3<f32>) -> f32 {
    let camera = globals.camera.xyz;
    // Where this pixel's line of sight crosses the deck decides whether it is seen,
    // so windows cut wedges out of the dark.
    let t = (globals.params.z - camera.z) / (p.z - camera.z);
    let on_deck = mix(camera.xy, p.xy, t);
    if p.z <= globals.params.z {
        return seen(on_deck);
    }
    // Tall things must not cover the ship when they are between it and the camera.
    let margin = 0.2;
    if all(on_deck > globals.hull.xy - margin) && all(on_deck < globals.hull.zw + margin) {
        return -1.0;
    }
    // The player sees the thing itself, not what the camera sees behind it.
    return seen(p.xy);
}

fn is_outside(layer: i32) -> bool {
    return layer == OUTSIDE || layer == OUTSIDE_GLOW || layer == GROUND || layer == DRIFTING;
}

// Moving things would give away what is going on out of sight.
fn is_hidden(layer: i32, visible: f32) -> bool {
    return visible < 0.0 || (layer == DRIFTING && globals.unseen.w > 0.5 && visible < 0.5);
}

// Colour of something outside, by how well the player can see it.
fn outside_color(color: vec3<f32>, visible: f32) -> vec3<f32> {
    var unseen = globals.unseen.rgb;
    if globals.unseen.w > 0.5 {
        unseen *= dot(color, vec3<f32>(0.3, 0.6, 0.1));
    }
    return mix(unseen, color, visible);
}

// Puts dust in front of something `far` away from the camera.
fn behind_dust(color: vec3<f32>, pixel: vec2<f32>, far: f32) -> vec3<f32> {
    let size = textureDimensions(dust);
    let at = pixel / globals.output.yz * vec2<f32>(size) - 0.5;
    let corner = floor(at);
    let part = at - corner;
    var total = vec4<f32>(0.0);
    var weights = 0.0;
    // Smooth scaling, but mostly from pixels that are as far away, so that edges stay sharp.
    for (var i = 0; i < 4; i++) {
        let step = vec2<f32>(f32(i & 1), f32(i >> 1u));
        let texel = clamp(vec2<i32>(corner + step), vec2<i32>(0), vec2<i32>(size) - 1);
        let texel_far = unpack_distance(textureLoad(distances, texel, 0));
        let near = mix(1.0 - part, part, step);
        var weight = near.x * near.y / (1.0 + abs(texel_far - far)) + 1e-6;
        if texel_far <= 0.0 {
            weight = 1e-8;
        }
        total += textureLoad(dust, texel, 0) * weight;
        weights += weight;
    }
    total /= weights;
    return color * (1.0 - total.a) + total.rgb * total.rgb;
}

// Distance to the outside for dust.wgsl, drawn before everything else.
@fragment
fn fs_distance(in: VsOut) -> @location(0) vec4<f32> {
    if in.color.a < 0.5 {
        discard;
    }
    if !is_outside(in.layer) {
        return vec4<f32>(0.0);
    }
    let visible = outside_visibility(in.world);
    if is_hidden(in.layer, visible) {
        discard;
    }
    return pack_distance(distance(in.world, globals.camera.xyz));
}

@vertex
fn vs_background(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    return fullscreen(index);
}

// The gaps between everything outside.
@fragment
fn fs_background(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let camera = globals.camera.xyz;
    let dir = pixel_ray(clip.xy / globals.output.yz);
    let visible = seen(camera.xy + dir.xy * ((globals.params.z - camera.z) / dir.z));
    return vec4<f32>(encode(outside_color(behind_dust(fog_color(), clip.xy, FAR), visible)), 1.0);
}

@fragment
fn fs_scene(in: VsOut) -> @location(0) vec4<f32> {
    if in.color.a <= dither(floor(in.clip.xy)) {
        discard;
    }
    let camera = globals.camera.xyz;
    // Lights the port and stern sides differently, as those are the ones the camera sees.
    let normal = normalize(in.normal);
    let sunlight = 0.35 + 0.65 * max(dot(normal, SUN), 0.0);
    var color = in.color.rgb;
    if in.layer == GROUND {
        color = concrete_ground(in.world, color, distance(in.world, camera));
    } else if (in.layer == OUTSIDE || in.layer == DRIFTING) && in_concrete() {
        // Moved out a little, so that nothing shades itself.
        let sun = max(dot(normal, concrete_sun()), 0.0) * sunshine(in.world + normal * 0.2, 0.3);
        color *= concrete_ambient() * (1.0 + 0.5 * normal.z) + CONCRETE_SUNLIGHT * sun;
    } else if in.layer == OUTSIDE || in.layer == DRIFTING {
        color *= sunlight * 0.6 * globals.outside.x + lamp_light(in.world, normal);
    } else if in.layer != GLOW && in.layer != OUTSIDE_GLOW {
        color *= sunlight * 0.3 + ceiling_light(in.world, normal);
    }
    var alpha = 1.0;

    if is_outside(in.layer) {
        let visible = outside_visibility(in.world);
        if is_hidden(in.layer, visible) {
            discard;
        }
        color = mix(color, fog_color(), fog_amount(in.world));
        if in.world.z < DUST_TOP {
            color = behind_dust(color, in.clip.xy, distance(in.world, camera));
        }
        color = outside_color(color, visible);
    } else if in.layer == CREATURE || in.layer == GLOW {
        alpha = seen(in.world.xy);
        if alpha < 0.02 {
            discard;
        }
    } else if in.layer == SHIP || in.layer == OTHER_DECK {
        // Remembered without its lighting, which may have changed.
        let grey = dot(in.color.rgb, vec3<f32>(0.3, 0.6, 0.1)) * sunlight;
        let remembered = grey * vec3<f32>(0.22, 0.26, 0.36);
        var visible = seen(in.world.xy);
        // The camera can look at the far side of a wall that the player can't.
        let hidden_side = in.normal.z < 0.5
            && dot(in.normal.xy, globals.viewer.xy - in.world.xy) < 0.0;
        if (hidden_side || in.layer == OTHER_DECK) && globals.output.w < 0.5 {
            visible = 0.0;
        }
        color = mix(remembered, color, visible);
    }
    return vec4<f32>(encode(color), alpha);
}
