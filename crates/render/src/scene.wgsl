// Draws every box and cylinder, and decides what the player is allowed to see. Follows
// common.wgsl and materials.wgsl.

// Made by `fs_distance` and dust.wgsl, at a lower resolution than the screen.
@group(1) @binding(0) var distances: texture_2d<f32>;
@group(1) @binding(1) var dust: texture_2d<f32>;
// Made by noise.rs.
@group(1) @binding(2) var noise: texture_3d<f32>;
@group(1) @binding(3) var noise_sampler: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) layer: i32,
    // The number of the material, and how worn it is
    @location(4) @interpolate(flat) material: vec2<f32>,
    // Metres along the surface, sideways and up
    @location(5) surface: vec2<f32>,
    // Where the material is attached: position and rotation. Each ship shares one space.
    @location(6) attached: vec3<f32>,
    @location(7) @interpolate(flat) turn: vec4<f32>,
    // See `tear`
    @location(8) @interpolate(flat) torn: vec4<f32>,
    // For that: metres along the wall from its middle, and up, and its length and height
    @location(9) on_wall: vec4<f32>,
}

// Walls can have two materials: the left one is added to 64 times the right one, which starts at 1.
// The narrow sides are always metal.
fn side_material(both: f32, normal: vec3<f32>) -> f32 {
    if both < 64.0 {
        return both;
    }
    if abs(normal.y) < 0.5 {
        return f32(WORN_METAL);
    }
    let right = floor(both / 64.0);
    return select(right - 1.0, both - right * 64.0, normal.y > 0.0);
}

@vertex
fn vs_scene(
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) pos_layer: vec4<f32>,
    @location(3) size_opacity: vec4<f32>,
    @location(4) rotation: vec4<f32>,
    @location(5) color: vec3<f32>,
    // z: which of the frames it is in, w: how much it is bent, in radians
    @location(6) material: vec4<f32>,
    @location(7) arc: f32,
    @location(8) torn: vec4<f32>,
) -> VsOut {
    var out: VsOut;
    let frame = globals.frames[i32(material.z)];
    let bend = material.w;
    var own = pos * size_opacity.xyz;
    var own_normal = normal;
    if bend != 0.0 {
        // Around a point to its left, with the same length along the middle.
        let radius = size_opacity.x / bend;
        let turn = vec2<f32>(cos(pos.x * bend), sin(pos.x * bend));
        own = vec3<f32>(turn.y * (radius - own.y), radius - turn.x * (radius - own.y), own.z);
        own_normal = vec3<f32>(turn.x * normal.x - turn.y * normal.y, turn.y * normal.x + turn.x * normal.y, normal.z);
    }
    var falls = 0.0;
    if i32(pos_layer.w) == STREET_DETAIL && torn.z > 100.0 && torn.z < 200.0 {
        // Drops of water, which start every `torn.z - 100` seconds. See `Drip` in street_lamps.rs.
        let period = torn.z - 100.0;
        let since = fract(globals.params.y / period + material.y) * period;
        falls = 4.9 * since * since;
    } else if i32(pos_layer.w) == STREET_DETAIL && torn.z != 0.0 && torn.z < 100.0 {
        // Fans turn around their middle, `torn.z` radians in a second. See `spinning` in street_pipes.rs.
        let angle = torn.z * globals.params.y;
        let turn = vec2<f32>(cos(angle), sin(angle));
        let middle = size_opacity.z * 0.5;
        let up = own.z - middle;
        own = vec3<f32>(turn.x * own.x + turn.y * up, own.y, turn.x * up - turn.y * own.x + middle);
        own_normal = vec3<f32>(turn.x * normal.x + turn.y * normal.z, normal.y, turn.x * normal.z - turn.y * normal.x);
    }
    let local = rotate(rotation, own) + pos_layer.xyz - vec3<f32>(0.0, 0.0, falls);
    let local_normal = rotate(rotation, own_normal);
    out.world = rotate(frame.turn, local) + frame.pos.xyz;
    out.normal = rotate(frame.turn, local_normal);
    out.clip = globals.view_proj * vec4<f32>(out.world, 1.0);
    out.color = vec4<f32>(decode(color), size_opacity.w);
    out.layer = i32(pos_layer.w);
    out.material = vec2<f32>(side_material(material.x, normal), material.y);
    out.attached = local;
    out.turn = frame.turn;
    // Flat surfaces that line up share their plates, even if they are different boxes.
    let along = normalize(select(cross(vec3<f32>(0.0, 0.0, 1.0), local_normal), vec3<f32>(1.0, 0.0, 0.0), abs(local_normal.z) > 0.99));
    out.surface = vec2<f32>(dot(local, along), dot(local, cross(local_normal, along)));
    if arc >= 0.0 {
        out.surface = vec2<f32>(arc * size_opacity.x, pos.z * size_opacity.z + pos_layer.z);
    }
    if bend != 0.0 && abs(normal.z) < 0.5 {
        // By the direction that it faces, so that plates go on from one segment to the next.
        let middle = rotate(rotation, vec3<f32>(0.0, -1.0, 0.0));
        let angle = atan2(middle.y, middle.x) + pos.x * bend;
        out.surface = vec2<f32>(angle * size_opacity.x / bend, local.z);
    }
    if i32(pos_layer.w) == STREET_DOOR {
        // In the space of each part, so that its material moves along.
        let a = frame.turn;
        out.turn = vec4<f32>(a.w * rotation.xyz + rotation.w * a.xyz + cross(a.xyz, rotation.xyz), a.w * rotation.w - dot(a.xyz, rotation.xyz));
        out.attached = own;
    }
    out.torn = torn;
    out.on_wall = vec4<f32>(pos.xz, 1.0, 1.0) * size_opacity.xzxz;
    if out.layer == STREET_DOOR {
        out.on_wall = vec4<f32>(size_opacity.xyz, 0.0);
    }
    if out.layer == STREET_DETAIL {
        // See `on_street_wall`.
        let away = rotate(frame.turn, rotate(rotation, vec3<f32>(0.0, 1.0, 0.0)));
        let depth = torn.x + (pos.y + 0.5) * size_opacity.y;
        out.on_wall = vec4<f32>(away, depth);
        // The walls that face away from the camera aren't drawn either.
        let middle = rotate(frame.turn, pos_layer.xyz) + frame.pos.xyz;
        if dot(globals.camera.xy - middle.xy, away.xy) <= 0.0 || falls > pos_layer.z {
            out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        }
    }
    if out.layer == VOID_WALL {
        let middle = rotate(frame.turn, pos_layer.xyz) + frame.pos.xyz;
        let to_camera = normalize(globals.camera.xy - middle.xy);
        let away = rotate(frame.turn, rotate(rotation, vec3<f32>(0.0, 1.0, 0.0)));
        let angle = torn.z - 10.0;
        // The wall as a whole fades when the camera turns around it. Cameras of ships see all of them.
        let faces = smoothstep(0.27, 0.37, dot(to_camera, vec2<f32>(cos(angle), sin(angle))));
        out.color.a *= select(faces, 1.0, globals.feed.y >= 0.0);
        if dot(to_camera, away.xy) <= 0.0 || out.color.a <= 0.0 {
            out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        }
    }
    if out.layer == STREET_DETAIL && torn.w > 0.0 {
        // See `decal`: metres to the right and up from the middle of its lower edge, and its size.
        out.surface = vec2<f32>(-pos.x, pos.z) * size_opacity.xz;
        out.turn = vec4<f32>(size_opacity.xz, 0.0, 0.0);
    }
    if out.layer == PLATFORM && torn.w > 0.0 {
        // See `spill`: metres from its middle, and its size.
        out.surface = pos.xy * size_opacity.xy;
        out.turn = vec4<f32>(size_opacity.xy, 0.0, 0.0);
    }
    if torn.w > 0.0 && (out.layer == STREET_DETAIL || out.layer == PLATFORM) {
        // How faint it is. Opacity would dissolve it into dots.
        out.turn.z = size_opacity.w;
        out.color.a = 1.0;
    }
    if out.layer == HEARD {
        out.attached = pos * 2.0;
        if material.y < 0.5 || material.y > 2.5 {
            // Closer to the camera, so that walls don't cover it: it is heard through them.
            let nearer = out.world + normalize(globals.camera.xyz - out.world) * 2.5;
            out.clip = globals.view_proj * vec4<f32>(nearer, 1.0);
        }
    }
    if out.layer == SAMPLE {
        // Turns together with its material.
        out.attached = (pos - vec3<f32>(0.0, 0.0, 0.5)) * size_opacity.xyz;
        out.turn = rotation;
        out.surface = vec2<f32>(arc * size_opacity.x, out.attached.z + PLATE.y * 0.5);
    }
    return out;
}

// How far a point on a damaged wall is from the next hole, in metres. Below 0 there is nothing left.
// `torn` is either where the middles of its holes are and half of their widths, or if the wall is
// gone, how much of it still hangs on to its neighbours at both ends, and -1 as y.
fn tear(torn: vec4<f32>, on_wall: vec4<f32>) -> f32 {
    if torn.y == 0.0 {
        return 1.0;
    }
    let at = on_wall.xy;
    let length = on_wall.z;
    let height = on_wall.w;
    let seed = fract(dot(torn, vec4<f32>(7.31, 3.17, 5.53, 2.71))) * 40.0;
    let rough = (bumps(at * 6.5 + seed) - 0.5) * 0.24 + (bumps(at * 21.0 + seed) - 0.5) * 0.09;
    if torn.y < 0.0 {
        // More is left at the bottom.
        let lean = 1.25 - 0.75 * at.y / height;
        let start = select(-1.0, torn.x * lean - (at.x + length * 0.5), torn.x > 0.0);
        let end = select(-1.0, torn.z * lean - (length * 0.5 - at.x), torn.z > 0.0);
        return max(start, end) + rough * 0.7;
    }
    // Open at the top, as walls are cut off there anyway.
    let above = min(0.32, height * 0.5) - at.y;
    let first = max(abs(at.x - torn.x) - torn.y, above);
    let second = max(abs(at.x - torn.z) - torn.w, above);
    return min(first, select(1.0, second, torn.w > 0.0)) + rough;
}

struct CeilingLight {
    // To multiply the colour of the surface with
    diffuse: vec3<f32>,
    // To add on top of it, by how shiny the surface is
    reflected: vec3<f32>,
}

// Light from the ship's ceilings.
fn ceiling_light(p: vec3<f32>, normal: vec3<f32>, gloss: f32) -> CeilingLight {
    var sum = CeilingLight(vec3<f32>(0.0), vec3<f32>(0.0));
    let to_camera = normalize(globals.camera.xyz - p);
    for (var i = 0; i < MAX_LIGHTS; i++) {
        let light = globals.ceiling_lights[i];
        let offset = light.pos_range.xyz - p;
        let dist = length(offset);
        let range = abs(light.pos_range.w);
        // The floors between decks stop light.
        if dist >= range || (light.pos_range.w > 0.0 && (offset.z < -0.1 || offset.z > 2.3)) {
            continue;
        }
        let dir = offset / dist;
        let edge = 1.0 - pow(dist / range, 2.0);
        let facing = max(dot(normal, dir) * 0.85 + 0.15, 0.0);
        let strength = edge * edge / (1.0 + dist * dist * 0.12);
        if strength * facing > 0.002 {
            let color = light.color.rgb * strength * unblocked(-offset.xy, i + 1, light.color.w, 0.25);
            sum.diffuse += color * facing;
            sum.reflected += color * pow(max(dot(normal, normalize(dir + to_camera)), 0.0), gloss);
        }
    }
    sum.diffuse *= 4.0;
    return sum;
}

// Light for looking at materials, the same everywhere: a big lamp, a weak one on the other side, and
// a made up room to reflect.
fn sample_light(surface: Surface, normal: vec3<f32>, view: vec3<f32>) -> vec3<f32> {
    let key = normalize(vec3<f32>(-0.38, 0.30, 0.85));
    let fill = normalize(vec3<f32>(0.35, -0.90, 0.15));
    let diffuse = 0.13 + 0.07 * normal.z + 1.05 * max(dot(normal, key), 0.0) + 0.16 * max(dot(normal, fill), 0.0);
    // Everything reflects more at a flat angle.
    let edge = pow(1.0 - clamp(dot(normal, view), 0.0, 1.0), 5.0);
    let any_reflection = step(0.001, surface.reflection.g);
    let reflection = mix(surface.reflection, vec3<f32>(1.0), edge * 0.5 * any_reflection * surface.gloss / (surface.gloss + 40.0));
    let mirrored = reflect(-view, normal);
    // Rough surfaces blur the room into one grey.
    let sharp = surface.gloss / (surface.gloss + 25.0);
    let window = smoothstep(0.2, 0.75, dot(mirrored, fill)) * 0.5;
    let room = mix(0.22, 0.06 + 0.5 * smoothstep(-0.15, 0.55, mirrored.z) + window, sharp);
    let highlight = pow(max(dot(normal, normalize(key + view)), 0.0), surface.gloss) * (0.4 + surface.gloss * 0.035);
    return surface.color * diffuse + reflection * (room + highlight) + surface.glow;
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

// The sun outside the megastructure, in megastructure space. It is off to port, so the ship is
// between it and the wall.
const SPACE_SUN: vec3<f32> = vec3<f32>(-0.8152, -0.2398, 0.5275);
const SPACE_SUNLIGHT: vec3<f32> = vec3<f32>(1.75, 1.66, 1.5);
// Top of the walls and bottom of the ship.
const SHIP_TOP: f32 = 2.5;
const SHIP_BOTTOM: f32 = -2.8;

// There is no air to scatter light into the shadows.
fn space_ambient() -> vec3<f32> {
    return vec3<f32>(0.010, 0.012, 0.018) + vec3<f32>(0.25) * globals.outside.x;
}

// 0..1: does the sun outside the megastructure reach this point?
fn space_sunshine(point: vec3<f32>, blur: f32) -> f32 {
    let p = to_hull(point);
    let sun = turn_to_hull(to_scene(SPACE_SUN));
    // How much of the ship a ray towards the sun goes through.
    // The roof is lower at its edges than a box, so it must not be in its own shadow.
    let beside = any(p.xy < globals.hull.xy - 0.4) || any(p.xy > globals.hull.zw + 0.4);
    let top = select(SHIP_TOP, globals.outside.z, beside);
    let a = (vec3<f32>(globals.hull.xy, SHIP_BOTTOM) - p) / sun;
    let b = (vec3<f32>(globals.hull.zw, top) - p) / sun;
    let near = min(a, b);
    let far = max(a, b);
    let enter = max(max(near.x, near.y), max(near.z, 0.0));
    let leave = min(min(far.x, far.y), far.z);
    return 1.0 - smoothstep(0.0, blur, leave - enter);
}

// How far the panels on the wall stick out. Takes metres along the wall and up.
fn wall_height(p: vec2<f32>) -> f32 {
    let row = floor(p.y / 9.0);
    let big = hash(vec2<f32>(floor(p.x / 17.0 + hash(vec2<f32>(row, 5.0))), row) + 31.0);
    let small = hash(floor(p / vec2<f32>(4.25, 3.0)) + 57.0);
    return 1.4 * step(0.72, big) + 0.5 * step(0.8, small);
}

// Colour of the megastructure's outer wall, with light. `far` is the distance to the camera.
fn outer_wall(p: vec3<f32>, normal: vec3<f32>, base: vec3<f32>, far: f32) -> vec3<f32> {
    // Where it is cut open to look at the ship.
    if normal.z > 0.5 {
        return vec3<f32>(0.012, 0.013, 0.017);
    }
    let light = max(dot(normal, to_scene(SPACE_SUN)), 0.0);
    // Only the front has any detail.
    if dot(normal, to_scene(vec3<f32>(-1.0, 0.0, 0.0))) < 0.5 {
        return base * 0.7 * (space_ambient() + SPACE_SUNLIGHT * light * space_sunshine(p, 0.1));
    }
    let at = to_world(p).yz;
    let pixel = pixel_size(far);

    let height = wall_height(at);
    var shade = 0.7 + 0.35 * hash(floor(at / vec2<f32>(4.25, 3.0)) + 11.0);
    shade *= 0.75 + 0.5 * bumps(at / vec2<f32>(23.0, 40.0));
    // Streaks running down.
    shade *= 1.0 - 0.3 * smoothstep(0.55, 0.9, bumps(at * vec2<f32>(0.9, 0.05)));
    // Seams, no thinner than a pixel but fainter instead.
    let part = fract(at / vec2<f32>(4.25, 3.0)) * vec2<f32>(4.25, 3.0);
    let to_edge = min(part, vec2<f32>(4.25, 3.0) - part);
    let gap = max(0.07, pixel * 0.7);
    shade *= 1.0 - 0.55 * (0.07 / gap) * (1.0 - smoothstep(gap * 0.5, gap * 1.5, min(to_edge.x, to_edge.y)));

    // Panels that stick out cast shadows on the ones behind them.
    var sun = space_sunshine(p, max(0.1, pixel));
    for (var i = 1; i <= 6; i++) {
        let out = f32(i) * 0.3;
        if wall_height(at + SPACE_SUN.yz / -SPACE_SUN.x * out) > height + out {
            sun = 0.0;
        }
    }
    return base * shade * (space_ambient() + SPACE_SUNLIGHT * light * sun);
}

// Colour of the sky. Takes a direction in megastructure space, which must point down.
fn stars(dir: vec3<f32>) -> vec3<f32> {
    let pixel = 0.354 / globals.output.z;
    let flat_dir = dir.xy / -dir.z;
    var light = vec3<f32>(0.0);
    // Many faint ones and a few bright ones.
    for (var i = 0; i < 2; i++) {
        let size = select(0.045, 0.014, i == 0);
        let cell = floor(flat_dir / size);
        let seed = cell + f32(i) * 91.0;
        let spot = (cell + 0.15 + 0.7 * vec2<f32>(hash(seed + 3.0), hash(seed + 47.0))) * size;
        let off = distance(normalize(vec3<f32>(spot, -1.0)), dir) / pixel;
        let brightness = pow(hash(seed + 19.0), select(3.0, 7.0, i == 0)) * select(1.0, 0.5, i == 0);
        let tint = mix(vec3<f32>(1.0, 0.8, 0.6), vec3<f32>(0.7, 0.85, 1.0), hash(seed + 73.0));
        let radius = select(1.6, 1.1, i == 0);
        light += tint * brightness * (1.0 - smoothstep(radius * 0.4, radius, off));
    }
    return light;
}

const CONCRETE_SUNLIGHT: vec3<f32> = vec3<f32>(1.5, 1.36, 1.12);

// Light in the shadows. The background light setting makes it stronger.
fn concrete_ambient() -> vec3<f32> {
    return vec3<f32>(0.055, 0.07, 0.095) + vec3<f32>(0.4) * globals.outside.x;
}

// Light from lamps on the megastructure.
fn lamp_light(p: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    // A bit where no big lamp is near, or ships would be black.
    var sum = select(vec3<f32>(0.0), vec3<f32>(0.1, 0.105, 0.12), globals.lamps[0].color.w > 0.0);
    for (var i = 0; i < MAX_LIGHTS; i++) {
        let lamp = globals.lamps[i];
        let offset = lamp.pos_range.xyz - p;
        let dist = length(offset);
        if dist < lamp.pos_range.w {
            // Some of it comes back from everything around, so that what faces away isn't black.
            let facing = max(dot(normal, offset / dist), 0.0) + lamp.color.w;
            let light = lamp.color.rgb * facing * lamp_strength(dist, lamp.pos_range.w) * 5.0;
            // The wall right behind a big lamp would be nothing but white.
            sum += light / (1.0 + select(0.0, 0.12, lamp.color.w > 0.0) * light.r);
        }
    }
    return sum;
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
    if globals.feed.y >= 0.0 {
        return 1.0;
    }
    // Tall things must not cover the ship when they are between it and the camera.
    let margin = 0.2;
    let on_ship = to_hull(vec3<f32>(on_deck, 0.0)).xy;
    if all(on_ship > globals.hull.xy - margin) && all(on_ship < globals.hull.zw + margin) {
        return -1.0;
    }
    // The player sees the thing itself, not what the camera sees behind it.
    return seen(p.xy);
}

// Like the above for platforms: people on the same level see them like they see a ship.
fn platform_visibility(p: vec3<f32>, normal: vec3<f32>) -> f32 {
    if p.z < globals.params.z - 1.5 {
        return outside_visibility(p);
    }
    if is_hidden_side(p, normal) {
        return 0.0;
    }
    return seen(p.xy);
}

// The same for people, bullets and what they leave behind. Looking down at the outside from a deck
// above, they are seen exactly where the surface behind them is.
// `wear` can say that it is on another level, see ON_OTHER_LEVEL in scene.rs.
fn thing_visibility(p: vec3<f32>, wear: f32) -> f32 {
    if wear > 2.5 && globals.feed.y < 0.0 && globals.output.w < 0.5 {
        return select(faced(p.xy - globals.viewer.xy), 0.0, wear > 3.5);
    }
    // Lower than the floor that the player stands on.
    if p.z < globals.params.z - 1.0 {
        let on_ship = to_hull(p).xy;
        if any(on_ship < globals.hull.xy) || any(on_ship > globals.hull.zw) {
            return outside_visibility(p);
        }
    }
    return seen(p.xy);
}

// Ships from outside are tall, so there is a hole in them around players who are behind them.
fn hides_player(p: vec3<f32>, pixel: vec2<f32>) -> bool {
    // The camera is above them, so nothing lower than their feet is in the way, like the roof that they stand on.
    if p.z < globals.params.z + 0.1 {
        return false;
    }
    let to_player = vec3<f32>(globals.viewer.xy, globals.params.z + 0.7) - globals.camera.xyz;
    let to_pixel = p - globals.camera.xyz;
    let ahead = normalize(to_player);
    let along = dot(to_pixel, ahead);
    // What stands behind them can't cover them, like the wall that they climb on.
    let level = normalize(to_player.xy + vec2<f32>(1e-5, 0.0));
    if along > length(to_player) - 0.1 || dot(to_pixel.xy - to_player.xy, level) > -0.2 {
        return false;
    }
    return 1.0 - smoothstep(1.6, 2.6, length(to_pixel - ahead * along)) > dither(pixel);
}

// Matches `STREETS` in passages.rs: how high the floors of streets are.
const STREETS: f32 = -2.6;
// Nobody sees streets that are further away.
const OPENED_RANGE: f32 = 70.0;
// How bright whatever covers streets is for someone in them, compared to other things out of sight.
const COVER_LIGHT: f32 = 0.25;

// Whatever streets are dug into covers them, except where someone on the same level has a street in sight
// behind it. Also behind them, but not around corners.
fn is_opened(p: vec3<f32>) -> bool {
    if abs(globals.params.z - EYE_HEIGHT - STREETS) > 0.5 || p.z < STREETS || globals.feed.y >= 0.0
        || distance(p.xy, globals.viewer.xy) > OPENED_RANGE {
        return false;
    }
    let away = p - globals.camera.xyz;
    // Down to the floor.
    let reach = away.xy * ((p.z - STREETS) / max(-away.z, 0.01));
    for (var i = 0; i <= 12; i++) {
        let offset = p.xy + reach * (f32(i) / 12.0) - globals.viewer.xy;
        // Not into walls, as there is nothing to see behind their edges.
        if length(offset) < sight_reach(offset, 0, 0.0) + 0.02 {
            return true;
        }
    }
    return false;
}

// Doors in sight are never covered, no matter what else is there.
fn is_before_door(p: vec3<f32>, pixel: vec2<f32>) -> bool {
    if p.z < STREETS || globals.feed.y >= 0.0 {
        return false;
    }
    let away = p - globals.camera.xyz;
    for (var i = 0; i < MAX_UNCOVERED; i++) {
        let door = globals.doors[i];
        if door.at.z <= 0.0 {
            return false;
        }
        // Into the space of the box.
        let along = door.shape.xy;
        let across = vec2<f32>(-along.y, along.x);
        let offset = p.xy - door.at.xy;
        let start = vec3<f32>(dot(offset, along), dot(offset, across), p.z - STREETS - door.at.z * 0.5);
        let dir = vec3<f32>(dot(away.xy, along), dot(away.xy, across), away.z);
        let half = vec3<f32>(door.shape.zw, door.at.z * 0.5);
        // Nothing is exactly parallel to it.
        let step = 1.0 / select(dir, vec3<f32>(1e-5), abs(dir) < vec3<f32>(1e-5));
        let middle = -start * step;
        let size = abs(step) * half;
        let enters = middle - size;
        let leaves = middle + size;
        let near = max(max(enters.x, enters.y), max(enters.z, 0.0));
        if near < min(leaves.x, min(leaves.y, leaves.z)) && door.at.w > dither(pixel) {
            return true;
        }
    }
    return false;
}

// Floors come before the walls of streets: where someone sees a floor behind a wall, it is left out. Otherwise
// the ends of walls would stand on the floor at every corner.
// `skipped` is further than the wall is thick, as the floor in front of it doesn't count.
fn is_in_front(p: vec3<f32>, skipped: f32) -> bool {
    if !is_opened(p) {
        return false;
    }
    let away = p - globals.camera.xyz;
    let reach = away.xy * ((p.z - STREETS) / max(-away.z, 0.01));
    let start = skipped / max(length(reach), 0.001);
    for (var i = 0; i <= 12; i++) {
        let offset = p.xy + reach * mix(start, 1.0, f32(i) / 12.0) - globals.viewer.xy;
        // The shorter one, or else there would be holes in walls seen from a flat angle.
        let reaches = sight_reaches(offset, 0, 0.0);
        if start < 1.0 && length(offset) < min(reaches.x, reaches.y) - 0.02 {
            return true;
        }
    }
    return false;
}

// The camera can look at the far side of a wall that the player can't.
fn is_hidden_side(p: vec3<f32>, normal: vec3<f32>) -> bool {
    return normal.z < 0.5 && dot(normal.xy, globals.viewer.xy - p.xy) < 0.0 && globals.output.w < 0.5;
}

// Where the wall is that the camera would see if this thing didn't hang on it. What someone sees of both is the same.
// `on_wall` has the way that the wall faces, and how far it is.
fn on_street_wall(p: vec3<f32>, on_wall: vec4<f32>) -> vec3<f32> {
    let away = p - globals.camera.xyz;
    let wall = p + away * (on_wall.w / max(-dot(away.xy, on_wall.xy), 0.1));
    return vec3<f32>(wall.xy, max(wall.z, STREETS + 0.01));
}

// Things below the ceiling are there where the floor below them is in sight, and doors always show.
fn is_hanging_left_out(p: vec3<f32>, is_lamp: bool, pixel: vec2<f32>) -> bool {
    if !in_streets() || is_before_door(p, pixel) {
        return true;
    }
    // They fade where they are above the player, and where they look as if they were.
    let offset = p.xy - globals.viewer.xy;
    let to_player = vec3<f32>(globals.viewer.xy, globals.params.z) - globals.camera.xyz;
    let ahead = normalize(p - globals.camera.xyz);
    let beside = length(to_player - ahead * dot(to_player, ahead));
    // Lamps are small, so they only do in front of them.
    let shown = select(smoothstep(1.2, 3.4, min(length(offset), beside)), smoothstep(0.45, 0.9, beside), is_lamp);
    if shown <= dither(pixel) {
        return true;
    }
    return globals.output.w < 0.5 && length(offset) > sight_reach(offset, 0, 0.0) + 0.02;
}

// How much a flat plate on a wall covers what is behind it. Must match street_decals.rs. `at` is in metres to the
// right and up from the middle of its lower edge, and `seed` makes each one different.
fn decal(kind: i32, at: vec2<f32>, size: vec2<f32>, seed: f32, far: f32) -> f32 {
    let q = at + abs(seed) * vec2<f32>(37.0, 53.0);
    if kind >= 16 {
        // Paint that came off in places.
        let square = vec2<i32>(clamp(vec2<f32>(at.x / size.x + 0.5, at.y / size.y) * vec2<f32>(3.0, 5.0), vec2<f32>(0.0), vec2<f32>(2.9, 4.9)));
        let bit = ((kind - 16) >> u32(square.y * 3 + square.x)) & 1;
        let worn = bumps(q * 34.0) * 0.6 + bumps(q * 11.0) * 0.4;
        return f32(bit) * (0.35 + 0.55 * smoothstep(0.2, 0.36, worn));
    }
    if kind == 3 {
        // From a corner along the wall, up or down, with a branch. `along` goes from 0 to 1.
        let along = select(0.5 + at.x / size.x, 0.5 - at.x / size.x, seed > 0.0);
        let rises = fract(abs(seed) * 7.0) < 0.5;
        let up = select(1.0 - at.y / size.y, at.y / size.y, rises);
        let bends = (bumps(vec2<f32>(along * 5.0, seed * 91.0)) - 0.5) * 0.4 + (bumps(vec2<f32>(along * 19.0, seed * 57.0)) - 0.5) * 0.14;
        let main = abs(up - 0.2 - along * 0.5 - bends * smoothstep(0.0, 0.2, along));
        let other = abs(up - 0.4 - (along - 0.35) * 1.3 - bends * 0.6) + select(0.0, 9.0, along < 0.35);
        // Never thinner than a pixel, but fainter then.
        let pixel = pixel_size(far);
        let wide = mix(0.011, 0.002, along);
        let edge = max(wide, pixel * 0.7);
        let near = min(main, other + 0.004) * size.y;
        let fades = 1.0 - smoothstep(0.75, 1.0, along);
        return fades * (1.0 - smoothstep(edge * 0.5, edge, near)) * clamp(wide / pixel * 1.6, 0.45, 1.0);
    }
    // Runs down, in some places further than in others.
    let down = 1.0 - at.y / size.y;
    let fine = select(11.0, 30.0, kind == 1);
    let side = 1.0 - smoothstep(0.55, 1.0, abs(at.x) / size.x * 2.0);
    let reach = 0.35 + 0.9 * bumps(vec2<f32>(q.x * fine, seed * 91.0));
    let runs = 1.0 - smoothstep(reach * 0.5, reach, down);
    let patches = 0.7 + 0.3 * bumps(q * vec2<f32>(45.0, 9.0));
    return side * runs * patches * select(0.8, 0.95, kind == 1);
}

// How deep a puddle (kind 4) or a stain (kind 5) on a floor is, from 0 at its edge to about 1. Must match street_decals.rs.
// `at` is in metres from its middle. With a negative seed it spreads from a wall, which is on the side where y is lowest.
fn spill(at: vec2<f32>, size: vec2<f32>, seed: f32) -> f32 {
    var q = at / size * 2.0;
    if seed < 0.0 {
        q.y = (q.y + 1.0) * 0.5;
    }
    let p = at + abs(seed) * vec2<f32>(37.0, 53.0);
    let rough = bumps(p * 1.9) * 0.5 + bumps(p * 4.7) * 0.25 + bumps(p * 13.0) * 0.06;
    // Nothing is left where the plate ends.
    return 1.0 - length(q) - rough * smoothstep(0.0, 0.5, length(q));
}

// Matches `TOP` and `WALLS` in passages.rs.
const VOID_WALLS_FROM: f32 = STREETS + 1.32;
const VOID_WALLS: f32 = 35.0;

// 0..1: how much of the tall walls of the void is there. They must never cover the player, their ship, or anything that they
// could see, and fade a long way before that.
fn void_wall_shown(at: vec3<f32>, torn: vec4<f32>) -> f32 {
    // Lamps fade with the wall that they are on, and not for what is beside them.
    let angle = torn.z - 10.0;
    let p = at - select(vec3<f32>(0.0), vec3<f32>(cos(angle), sin(angle), 0.0) * 3.2, torn.w > 0.0);
    var shown = 1.0 - smoothstep(0.7, 1.0, (p.z - VOID_WALLS_FROM) / VOID_WALLS);
    if globals.feed.y >= 0.0 {
        return shown;
    }
    let camera = globals.camera.xyz;
    let away = p - camera;
    let level = normalize(away.xy);
    // What it covers on the level of the player.
    let eye = globals.params.z;
    let covered = p.xy + away.xy * ((p.z - eye) / max(-away.z, 0.01));
    // Walls behind them don't cover them.
    let to_player = smoothstep(4.0, 12.0, distance(covered, globals.viewer.xy));
    shown = min(shown, max(to_player, smoothstep(-2.0, 0.0, dot(p.xy - globals.viewer.xy, level))));
    let on_ship = to_hull(vec3<f32>(covered, 0.0)).xy;
    let closest = clamp(on_ship, globals.hull.xy, globals.hull.zw);
    let own = to_hull(vec3<f32>(p.xy, 0.0)).xy;
    let to_ship = smoothstep(1.0, 8.0, distance(on_ship, closest));
    let is_behind = dot(own - closest, normalize(own - to_hull(vec3<f32>(camera.xy, 0.0)).xy));
    shown = min(shown, max(to_ship, smoothstep(-2.0, 0.0, is_behind)));
    // From a bit above the player down to the lowest floors.
    let first = p.xy + away.xy * (max(p.z - eye - 3.0, 0.0) / max(-away.z, 0.01));
    let last = p.xy + away.xy * ((p.z - STREETS) / max(-away.z, 0.01));
    for (var i = 0; i < 8; i++) {
        let offset = mix(first, last, f32(i) / 7.0) - globals.viewer.xy;
        let inside = sight_reach(offset, 0, 0.0) - length(offset);
        shown = min(shown, 1.0 - smoothstep(0.5, 5.0, inside));
    }
    return shown * (1.0 - window_to_door(p));
}

// 0..1: how far the tall walls are open here, to show a door in sight behind them. Its edge is soft.
fn window_to_door(p: vec3<f32>) -> f32 {
    let ahead = normalize(p - globals.camera.xyz);
    var open = 0.0;
    for (var i = 0; i < MAX_UNCOVERED; i++) {
        let door = globals.doors[i];
        if door.at.z <= 0.0 {
            break;
        }
        let to_door = vec3<f32>(door.at.xy, STREETS + door.at.z * 0.5) - p;
        let far = dot(to_door, ahead);
        // Walls behind it don't cover it.
        if far > 0.0 {
            let offset = ahead * far - to_door;
            let along = door.shape.xy;
            let own = vec3<f32>(dot(offset.xy, along), dot(offset.xy, vec2<f32>(-along.y, along.x)), offset.z);
            let beside = length(max(abs(own) - vec3<f32>(door.shape.zw, door.at.z * 0.5), vec3<f32>(0.0)));
            open = max(open, door.at.w * (1.0 - smoothstep(0.3, 1.2, beside)));
        }
    }
    return open;
}

// Is the player on the same level as the streets?
fn in_streets() -> bool {
    return abs(globals.params.z - EYE_HEIGHT - STREETS) < 0.5;
}

// Doors are a bit higher than what covers the streets, so they have to go where nobody sees them. Those in sight
// are always whole, even in front of floors, so that their lights show. `wear` is how far they have faded in, see
// `DoorsInSight` in passages.rs.
fn is_door_left_out(p: vec3<f32>, wear: f32, pixel: vec2<f32>) -> bool {
    if !in_streets() {
        return p.z > STREETS + 1.3 && globals.output.w < 0.5 && wear <= dither(pixel);
    }
    return (globals.output.w < 0.5 && wear <= dither(pixel)) || is_over_player(p, pixel);
}

// The top of a door fades where it would cover the head of the player who walks through.
fn is_over_player(p: vec3<f32>, pixel: vec2<f32>) -> bool {
    if p.z < STREETS + 1.15 {
        return false;
    }
    let to_player = vec3<f32>(globals.viewer.xy, globals.params.z + 0.4) - globals.camera.xyz;
    let to_pixel = p - globals.camera.xyz;
    let ahead = normalize(to_player);
    let along = dot(to_pixel, ahead);
    if along > length(to_player) + 0.1 {
        return false;
    }
    return 1.0 - smoothstep(0.5, 1.1, length(to_pixel - ahead * along)) > dither(pixel);
}

// How bright a lamp in streets is. Must match `power` in street_lamps.rs.
fn lamp_power(fault: f32) -> f32 {
    if fault < 0.01 {
        return 1.0;
    }
    let period = 5.0 + fault * 6.0;
    let step = u32(fract(globals.params.y / period + fault * 7.3) * period * 7.0);
    return select(1.0, 0.3, step < 7u && ((0x65u >> step) & 1u) == 1u);
}

// Grilles are higher than what covers the streets. That part is only there where someone sees the wall behind it.
fn sticks_out(p: vec3<f32>, on_wall: vec4<f32>) -> bool {
    if p.z < STREETS + 1.3 {
        return false;
    }
    if !in_streets() {
        return true;
    }
    // Just in front of the wall.
    let offset = p.xy - on_wall.xy * (on_wall.w - 0.1) - globals.viewer.xy;
    return globals.output.w < 0.5 && length(offset) > sight_reach(offset, 0, 0.0) + 0.1;
}

// Is something else drawn here? Behind screens that is the outside instead of the ship. When drawing that,
// it is everything else, and what is behind the camera.
fn is_replaced(p: vec3<f32>, layer: i32) -> bool {
    if globals.feed.x < 0.5 {
        return false;
    }
    let clip = globals.view_proj * vec4<f32>(p, 1.0);
    let feed = feed_at(vec2<f32>(clip.x, -clip.y) / clip.w * 0.5 + 0.5);
    if globals.feed.y < 0.0 {
        // The wall itself stays, and so does the floor, but nothing below it.
        return feed >= 0.0 && (p.z < globals.params.z - 1.0 || feed_towards(p.xy, 0.31) >= 0.0);
    }
    // The ship that the camera is on is behind it.
    if feed != globals.feed.y || (!is_outside(layer) && dot(globals.clip, vec4<f32>(p, 1.0)) < 0.0) {
        return true;
    }
    // Tall things must not cover the room.
    return p.z > globals.params.z && feed_towards(p.xy, 0.0) != feed;
}

// Messages on the backs of screens, see `add_error` in feeds.rs.
fn shows_through(layer: i32, wear: f32) -> bool {
    return (layer == GLOW || layer == SCREEN) && wear > 1.5 && wear < 2.5;
}

fn is_platform(layer: i32) -> bool {
    return layer == PLATFORM || layer == STREET_WALL || layer == STREET_DOOR || layer == STREET_DETAIL
        || layer == STREET_HANGING;
}

fn is_outside(layer: i32) -> bool {
    return layer == OUTSIDE || layer == OUTSIDE_GLOW || layer == GROUND || layer == DRIFTING
        || layer == WALL || is_platform(layer) || layer == SOLID || layer == VOID_WALL;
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
    if is_replaced(in.world, in.layer) || in.color.a < 0.5 || in.layer == HEARD || tear(in.torn, in.on_wall) < 0.0 {
        discard;
    }
    if in.layer == HULL && hides_player(in.world, floor(in.clip.xy)) {
        discard;
    }
    if in.layer == VOID_WALL && void_wall_shown(in.world, in.torn) < 0.5 {
        discard;
    }
    if !is_outside(in.layer) {
        return vec4<f32>(0.0);
    }
    var visible = 1.0;
    if !is_platform(in.layer) {
        visible = outside_visibility(in.world);
    }
    if is_hidden(in.layer, visible) {
        discard;
    }
    return pack_distance(distance(in.world, globals.camera.xyz));
}

@vertex
fn vs_background(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    return fullscreen(index);
}

// How strong a sound is drawn. `at` is -1..1, and it moves towards +X. `shape` is how sharp it is (0 is buba,
// 1 is kiki), how far it spreads to each side in radians, a random number, and its age, 0..1.
fn heard_shape(at: vec2<f32>, shape: vec4<f32>) -> f32 {
    let out = length(at);
    if out > 1.0 {
        return 0.0;
    }
    let angle = atan2(at.y, at.x);
    return mix(buba(out, angle, shape), kiki(out, angle, shape), shape.x);
}

// Spikes with hard edges, which jump out and jitter.
fn kiki(out: f32, angle: f32, shape: vec4<f32>) -> f32 {
    let spread = shape.y;
    let around = spread > 3.1;
    let age = shape.w;
    if abs(angle) > spread {
        return 0.0;
    }
    let count = select(4.0, 13.0, around);
    let turn = (angle / spread * 0.5 + 0.5) * count;
    let spike = floor(turn);
    // New ones a few times, instead of moving smoothly.
    let random = hash(vec2<f32>(spike + 3.0, floor(shape.z) + floor(age * 4.0) * 17.0));
    var long = 0.45 + 0.55 * random;
    if around && spike % 2.0 > 0.5 {
        long *= 0.6;
    }
    let tooth = 1.0 - abs(fract(turn) * 2.0 - 1.0);
    let grown = 1.0 - pow(1.0 - min(age * 1.6, 1.0), 4.0);
    let edge = grown * long * mix(select(0.0, 0.42, around), 1.0, tooth);
    // They leave the middle.
    let start = select(0.1, 0.25, around);
    let hollow = edge * (start + (1.0 - start) * age * age) * select(1.0, 0.6 + 0.4 * tooth, around);
    return select(0.0, 1.0 - 0.6 * age * age, out < edge && out > hollow);
}

// Round, wobbling waves with soft edges, which swell and fade.
fn buba(out: f32, angle: f32, shape: vec4<f32>) -> f32 {
    let age = shape.w;
    let around = shape.y > 3.1;
    let grown = sin(min(age * 1.15, 1.0) * 1.5708);
    let wobble = 1.0 + 0.06 * sin(angle * 3.0 + shape.z + age * 5.0) + 0.04 * sin(angle * 2.0 - shape.z * 1.7 - age * 4.0);
    let r = out * wobble / 0.88;
    let width = 0.2 + 0.04 * age;
    var side = 1.0;
    if !around {
        // Round ends: thinner towards them.
        let end = clamp(abs(angle) / shape.y, 0.0, 1.0);
        side = sqrt(1.0 - end * end);
    }
    let first = smoothstep(width * side + 0.001, width * side * 0.35, abs(r - (grown - width)));
    let second = smoothstep(width * side * 0.8 + 0.001, 0.0, abs(r - (grown - width) * 0.45)) * 0.6;
    let blob = smoothstep(0.34, 0.0, r) * (1.0 - age);
    return max(max(first, second) * step(0.001, side), blob) * (1.0 - age * age);
}

struct Pixel {
    @location(0) color: vec4<f32>,
    // For post.wgsl
    @location(1) about: vec4<f32>,
}

// How visible it is, which way it faces and how far away it is, to find edges with.
fn about(visible: f32, normal: vec3<f32>, far: f32) -> vec4<f32> {
    // Different for all sides of a box that the camera sees.
    let side = dot(normal, vec3<f32>(0.08, 0.33, 0.36)) + 0.5;
    // Most precise around the player.
    let offset = far - distance(globals.camera.xyz, vec3<f32>(globals.viewer.xy, globals.params.z));
    let depth = 0.5 + 0.5 * offset / (4.0 + abs(offset));
    // Blended by the same rules as the colour, so w has to be 1. Only feeds aren't blended, and say which
    // they are.
    let feed = select(1.0, 0.1 + 0.15 * globals.feed.y, globals.feed.y >= 0.0);
    return vec4<f32>(clamp(visible, 0.0, 1.0), side, depth, feed);
}

// The gaps between everything outside.
@fragment
fn fs_background(@builtin(position) clip: vec4<f32>) -> Pixel {
    let camera = globals.camera.xyz;
    let at = clip.xy / globals.output.yz;
    if feed_at(at) != globals.feed.y {
        discard;
    }
    let dir = pixel_ray(at);
    let visible = seen(camera.xy + dir.xy * ((globals.params.z - camera.z) / dir.z));
    var color = vec3<f32>(0.0);
    if in_space() {
        color = stars(normalize(to_world(dir) - to_world(vec3<f32>(0.0))));
    } else {
        color = behind_dust(fog_color(), clip.xy, FAR);
    }
    return Pixel(vec4<f32>(encode(outside_color(color, visible)), 1.0), about(visible, vec3<f32>(0.0), FAR));
}

// The only material that most of the game uses, see `fs_sample`.
@fragment
fn fs_scene(in: VsOut, @builtin(front_facing) front: bool) -> Pixel {
    let edge = cut_out(in);
    let outer = normalize(select(-in.normal, in.normal, front));
    var normal = outer;
    var surface = Surface(in.color.rgb, normal, vec3<f32>(0.0), 20.0, vec3<f32>(0.0));
    if front && in.material.x > 0.0 {
        // Into the space of the material and back.
        let back = vec4<f32>(-in.turn.xyz, in.turn.w);
        let far = distance(in.world, globals.camera.xyz);
        surface = worn_metal(in.attached, in.surface, rotate(back, outer), in.color.rgb, in.material.y, far);
        normal = rotate(in.turn, surface.normal);
    }
    return shade(in, front, edge, outer, normal, surface);
}

// Walls and floors that can be made of anything. TODO: too slow in Chrome once there are many.
@fragment
fn fs_material(in: VsOut, @builtin(front_facing) front: bool) -> Pixel {
    let edge = cut_out(in);
    let outer = normalize(select(-in.normal, in.normal, front));
    var normal = outer;
    var surface = Surface(in.color.rgb, normal, vec3<f32>(0.0), 20.0, vec3<f32>(0.0));
    if front {
        let camera = globals.camera.xyz;
        let back = vec4<f32>(-in.turn.xyz, in.turn.w);
        let far = distance(in.world, camera);
        let view = rotate(back, normalize(camera - in.world));
        let spot = spot_at(in.attached, in.surface, rotate(back, outer), far);
        surface = material_surface(i32(in.material.x), spot, view, in.color.rgb, in.material.y, far);
        normal = rotate(in.turn, surface.normal);
    }
    return shade(in, front, edge, outer, normal, surface);
}

// Walls, floors and doors of streets, which are only made of what is in streets.wgsl. The material is the number of their look,
// or of the finish of a part of a door.
@fragment
fn fs_street(in: VsOut, @builtin(front_facing) front: bool) -> Pixel {
    let edge = cut_out(in);
    let outer = normalize(select(-in.normal, in.normal, front));
    var normal = outer;
    var surface = Surface(in.color.rgb, normal, vec3<f32>(0.0), 20.0, vec3<f32>(0.0));
    let is_floor = in.layer == PLATFORM && outer.z > 0.5;
    if front && in.layer == STREET_DOOR && i32(in.material.x) != PLAIN_PART {
        let back = vec4<f32>(-in.turn.xyz, in.turn.w);
        let far = distance(in.world, globals.camera.xyz);
        surface = door_surface(i32(in.material.x), in.color.rgb, in.attached, rotate(back, outer), in.on_wall.xyz, far);
        normal = rotate(in.turn, surface.normal);
    }
    if front && (is_floor || (in.layer == STREET_WALL && outer.z < 0.5)) {
        let back = vec4<f32>(-in.turn.xyz, in.turn.w);
        var spot = spot_at(in.attached, in.surface, rotate(back, outer), distance(in.world, globals.camera.xyz));
        if is_floor {
            // Along the streets of its section.
            let angle = in.material.y;
            spot.u = vec3<f32>(cos(angle), sin(angle), 0.0);
            spot.v = vec3<f32>(-sin(angle), cos(angle), 0.0);
            spot.at = vec2<f32>(dot(in.attached, spot.u), dot(in.attached, spot.v));
        }
        surface = street_surface(i32(in.material.x), is_floor, spot);
        normal = rotate(in.turn, surface.normal);
    }
    return shade(in, front, edge, outer, normal, surface);
}

// Leaves out what isn't there, and returns how far it is to the edge of what is.
fn cut_out(in: VsOut) -> f32 {
    var edge = 1.0;
    if in.layer != HEARD {
        edge = tear(in.torn, in.on_wall);
    }
    if edge < 0.0 || is_replaced(in.world, in.layer) || (in.layer == SOLID && (is_opened(in.world) || is_before_door(in.world, floor(in.clip.xy))))
        || (in.layer == STREET_WALL && is_in_front(in.world, 0.06))
        || (in.layer == STREET_DETAIL && (is_in_front(on_street_wall(in.world, in.on_wall), 0.06) || sticks_out(in.world, in.on_wall)))
        || (in.layer == STREET_HANGING && is_hanging_left_out(in.world, in.torn.z >= 200.0, floor(in.clip.xy)))
        || (in.layer == STREET_DOOR && is_door_left_out(in.world, in.material.y, floor(in.clip.xy))) {
        discard;
    }
    if in.layer != HEARD && in.color.a <= dither(floor(in.clip.xy)) {
        discard;
    }
    if in.layer == VOID_WALL && void_wall_shown(in.world, in.torn) <= dither(floor(in.clip.xy)) {
        discard;
    }
    if in.layer == HULL && hides_player(in.world, floor(in.clip.xy)) {
        discard;
    }
    return edge;
}

// `outer` is the way that the surface itself faces, and `normal` has the bumps of its material.
fn shade(in: VsOut, front: bool, edge: f32, outer: vec3<f32>, bumpy: vec3<f32>, made_of: Surface) -> Pixel {
    let camera = globals.camera.xyz;
    var paint = in.color.rgb;
    var surface = made_of;
    var normal = bumpy;
    var covers = 1.0;
    if in.layer == PLATFORM && in.torn.w > 0.0 {
        let deep = spill(in.surface, in.turn.xy, in.material.y);
        if deep < 0.01 {
            discard;
        }
        if in.torn.w < 4.5 {
            // Water, and a damp edge around it.
            let water = smoothstep(0.1, 0.14, deep);
            covers = mix(0.3 * smoothstep(0.0, 0.08, deep), 0.8, water);
            let waves = vec2<f32>(bumps(in.surface * 7.0), bumps(in.surface * 7.0 + 31.0)) - 0.5;
            normal = normalize(normal + vec3<f32>(waves * 0.05, 0.0));
            // The ceiling shows in it, with things hanging there, and that moves along with the camera.
            let up = reflect(normalize(in.world - camera), normal);
            let above = in.world.xy + up.xy / max(up.z, 0.2) * 2.4;
            let bright = smoothstep(0.35, 0.65, bumps(above * vec2<f32>(0.9, 2.3)));
            let rim = smoothstep(0.1, 0.13, deep) * (1.0 - smoothstep(0.13, 0.19, deep));
            surface.color = mix(paint, vec3<f32>(0.085, 0.105, 0.125), water * max(bright * 0.75, rim * 0.6));
            surface.reflection = vec3<f32>(0.35) * water;
            surface.gloss = 60.0;
        } else {
            // Darker in patches, and where its edge dried.
            let patches = 0.55 + 0.45 * smoothstep(0.3, 0.7, bumps(in.surface * 3.1 + in.material.y * 71.0));
            let dried = smoothstep(0.02, 0.06, deep) * (1.0 - smoothstep(0.06, 0.16, deep));
            covers = smoothstep(0.0, 0.1, deep) * min(patches + dried * 0.35, 1.0) * 0.65;
        }
        covers *= in.turn.z;
    }
    if !front {
        // Walls are hollow, which shows where they are torn.
        paint = vec3<f32>(0.022, 0.019, 0.017);
        surface.color = paint;
    }
    // Bare metal right at the edge, and soot around it.
    let soot = smoothstep(0.0, 0.16, edge - 0.02);
    surface.color = mix(paint * 0.18, surface.color, soot);
    surface.color = mix(vec3<f32>(0.42, 0.38, 0.33), surface.color, select(1.0, smoothstep(0.012, 0.03, edge), front));
    // Lights the port and stern sides differently, as those are the ones the camera sees.
    let sunlight = 0.35 + 0.65 * max(dot(normal, SUN), 0.0);
    var color = surface.color;
    let outdoors = in.layer == OUTSIDE || in.layer == HULL || in.layer == DRIFTING || is_platform(in.layer)
        || in.layer == SOLID || in.layer == VOID_WALL;
    let full_bright = globals.outside.w > 0.5 && in.layer != GROUND && in.layer != WALL && in.layer != GLOW
        && in.layer != OUTSIDE_GLOW && in.layer != HEARD && in.layer != OVERLAY;
    if full_bright {
        // Only as different as it takes to see which way things face.
        color = color * (0.55 + 0.6 * sunlight) + surface.reflection * 0.25 + surface.glow;
    } else if in.layer == GROUND {
        color = concrete_ground(in.world, color, distance(in.world, camera));
    } else if in.layer == WALL {
        color = outer_wall(in.world, normal, color, distance(in.world, camera));
    } else if outdoors && in_space() {
        let sun = max(dot(normal, to_scene(SPACE_SUN)), 0.0) * space_sunshine(in.world + normal * 0.2, 0.1);
        color *= space_ambient() + SPACE_SUNLIGHT * sun + lamp_light(in.world, normal);
    } else if outdoors && in_concrete() {
        // Moved out a little, so that nothing shades itself.
        let sun = max(dot(normal, to_scene(CONCRETE_SUN)), 0.0) * sunshine(in.world + normal * 0.2, 0.3);
        color *= concrete_ambient() * (1.0 + 0.5 * normal.z) + CONCRETE_SUNLIGHT * sun;
    } else if outdoors {
        color *= sunlight * 0.6 * globals.outside.x + lamp_light(in.world, normal);
    } else if in.layer != GLOW && in.layer != OUTSIDE_GLOW && in.layer != HEARD && in.layer != OVERLAY {
        let light = ceiling_light(in.world, normal, surface.gloss);
        color = color * (sunlight * 0.3 + light.diffuse) + surface.reflection * light.reflected + surface.glow;
    }
    if !full_bright && (is_platform(in.layer) || in.layer == HULL) {
        // Lamp posts, and light coming out of ships.
        let light = ceiling_light(in.world, normal, surface.gloss);
        color += surface.color * light.diffuse + surface.reflection * light.reflected + surface.glow;
    }
    var seen_at = in.world;
    var facing = outer;
    var alpha = covers;
    if in.layer == STREET_DETAIL {
        if in.torn.w > 0.0 {
            alpha = decal(i32(in.torn.w), in.surface, in.turn.xy, in.material.y, distance(in.world, camera)) * in.turn.z;
            if alpha < 0.02 {
                discard;
            }
        }
        if in.torn.z > 100.0 {
            color = max(color, surface.color * 0.5);
        }
        seen_at = on_street_wall(in.world, in.on_wall);
        facing = in.on_wall.xyz;
    }
    if (in.layer == STREET_WALL || in.layer == STREET_DOOR || in.layer == STREET_DETAIL) && is_hidden_side(seen_at, facing) {
        // Without any light they would look like holes. Doors are paler, and as large as they look from the front.
        color = max(color, surface.color * select(1.5, 0.3, in.layer == STREET_DOOR));
    }
    if in.layer == STREET_HANGING {
        // The lamps are lower.
        color = max(color, surface.color * (0.25 + 0.15 * outer.z));
        if in.torn.z >= 200.0 && in.torn.z < 300.0 {
            // The tube of a lamp. Paler than its light, as it is too bright to see its colour.
            color = mix(surface.color, vec3<f32>(1.0), 0.45) * lamp_power(in.torn.z - 200.0);
        }
    }
    var visible = 1.0;

    if is_outside(in.layer) {
        if is_platform(in.layer) {
            visible = platform_visibility(seen_at, facing);
            if in.layer == STREET_DOOR && in_streets() {
                // Only if someone could see all of it is it drawn at all.
                visible = select(faced(in.world.xy - globals.viewer.xy), 1.0, globals.output.w > 0.5);
            } else if in.layer == STREET_DOOR && visible >= 0.0 && globals.feed.y < 0.0 {
                // From a ship they can also be in sight, but below it they are always there.
                visible = max(visible, in.material.y * faced(in.world.xy - globals.viewer.xy));
            }
        } else {
            visible = outside_visibility(in.world);
        }
        if is_hidden(in.layer, visible) {
            discard;
        }
        color = mix(color, fog_color(), fog_amount(in.world));
        if in.layer == VOID_WALL {
            // Up into the dark.
            color *= 1.0 - 0.8 * smoothstep(0.2, 0.85, (in.world.z - VOID_WALLS_FROM) / VOID_WALLS);
            // The glass of lamps. Their metal is 1.
            color = select(color, surface.color, in.torn.w > 1.5);
        }
        if in.world.z < DUST_TOP {
            color = behind_dust(color, in.clip.xy, distance(in.world, camera));
        }
        if in.layer == SOLID && outer.z > 0.5 && in_streets() {
            // What covers the streets is darker than their floors, and never in sight from there.
            // Its sides are the walls of the void.
            color = outside_color(color, 0.0) * COVER_LIGHT;
        } else {
            color = outside_color(color, visible);
        }
    } else if in.layer == CREATURE || in.layer == GLOW {
        alpha = select(thing_visibility(in.world, in.material.y), 1.0, shows_through(in.layer, in.material.y));
        visible = alpha;
        if alpha < 0.02 {
            discard;
        }
    } else if in.layer == HEARD {
        alpha = in.color.a * heard_shape(in.attached.xy, in.torn);
        if in.material.y < 0.5 || in.material.y > 2.5 {
            alpha *= 1.0 - thing_visibility(in.world, in.material.y);
        }
        visible = alpha;
        if alpha < 0.02 {
            discard;
        }
    } else if in.layer == SHIP || in.layer == SCREEN || in.layer == OTHER_DECK {
        // Remembered without its lighting, which may have changed.
        // Wear is fainter too, so that the walls stay easy to make out.
        let plain = mix(paint, surface.color, 0.55);
        let grey = dot(plain, vec3<f32>(0.3, 0.6, 0.1)) * sunlight;
        let remembered = grey * vec3<f32>(0.22, 0.26, 0.36);
        visible = seen(in.world.xy);
        if is_hidden_side(in.world, outer) || (in.layer == OTHER_DECK && globals.output.w < 0.5) {
            visible = 0.0;
        }
        if shows_through(in.layer, in.material.y) {
            visible = 1.0;
        }
        color = mix(remembered, color, visible);
    }
    if in.layer == HULL {
        visible = faced(in.world.xy - globals.viewer.xy);
        color = outside_color(color, visible);
    }
    var facts = about(visible, outer, distance(in.world, camera));
    if in.layer == SCREEN {
        // No direction gets this far, so post.wgsl knows where nothing covers the display.
        facts.y = 1.0;
    }
    return Pixel(vec4<f32>(encode(color), alpha), facts);
}

// The spheres that show the materials. They are apart from `fs_scene`, because in Chrome every pixel
// gets slower with each material that a shader could use, even where it doesn't.
@fragment
fn fs_sample(in: VsOut) -> Pixel {
    let camera = globals.camera.xyz;
    // Into the space of the material and back.
    let back = vec4<f32>(-in.turn.xyz, in.turn.w);
    let view = normalize(camera - in.world);
    let own_normal = rotate(back, normalize(in.normal));
    let far = distance(in.world, camera);
    let material = i32(in.material.x);
    var spot = spot_at(in.attached, in.surface, own_normal, far);
    if material >= CONCRETE {
        spot = spot_on_ball(in.attached, own_normal, far);
    }
    let surface = material_surface(material, spot, rotate(back, view), in.color.rgb, in.material.y, far);
    let normal = rotate(in.turn, surface.normal);
    return Pixel(vec4<f32>(encode(sample_light(surface, normal, view)), 1.0), about(1.0, in.normal, far));
}

// What is on the displays, for post.wgsl to put on them. Multiplied by alpha already.
@fragment
fn fs_screens(in: VsOut) -> @location(0) vec4<f32> {
    let alpha = select(thing_visibility(in.world, in.material.y), 1.0, shows_through(in.layer, in.material.y));
    return vec4<f32>(encode(in.color.rgb) * alpha, alpha);
}
