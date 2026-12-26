// What surfaces are made of. All of it is worked out from noise, so there is nothing to download and
// it fits any shape. Follows common.wgsl. walls.wgsl has more of them, and scene.wgsl the bindings.

struct Surface {
    color: vec3<f32>,
    normal: vec3<f32>,
    // How much of each colour it reflects like a mirror would
    reflection: vec3<f32>,
    // How sharp those reflections are
    gloss: f32,
    // Light it gives off
    glow: vec3<f32>,
}

// These match scene.rs `Material`. 0 is a plain colour.
const PLAIN: i32 = 0;
const WORN_METAL: i32 = 1;
const RUST: i32 = 2;
const STEEL: i32 = 3;
const VERDIGRIS: i32 = 4;
const BRASS: i32 = 5;
const BONE: i32 = 6;
const FLESH: i32 = 7;
const CHITIN: i32 = 8;
const STAINED_GLASS: i32 = 9;
const WAX: i32 = 10;
const EMBER: i32 = 11;
// The ones from here on are in walls.wgsl.
const CONCRETE: i32 = 12;
const GLASS_BLOCKS: i32 = 13;
const PLANKS: i32 = 14;
const SCRIBBLED_DOOR: i32 = 15;
const MOSS: i32 = 16;
const RUG: i32 = 17;
const MOSAIC: i32 = 18;
const TREAD_PLATE: i32 = 19;
const SCRAPED_PAINT: i32 = 20;
const PEELING_PLASTER: i32 = 21;
const MOULD: i32 = 22;
const CRACKED_PAINT: i32 = 23;
const STATION_TILES: i32 = 24;
const RUST_SHEET: i32 = 25;
const METAL_STRIPS: i32 = 26;
const PINK_PLASTER: i32 = 27;

// Size of the metal plates the ship is made of. Walls have one row of them per deck.
const PLATE: vec2<f32> = vec2<f32>(2.0, 2.5);

// 0..1: is a pixel of this many metres small enough? Fine detail would shimmer from far away.
fn fine_detail(pixel: f32) -> f32 {
    return clamp(1.4 - pixel / 0.03, 0.0, 1.0);
}

// Everything a material can know about the point it is drawing.
struct Spot {
    // In the space of whatever the material is stuck to
    p: vec3<f32>,
    // Metres along the surface, for things that are laid out on it: x sideways, y up
    at: vec2<f32>,
    // The directions of `at.x` and `at.y`
    u: vec3<f32>,
    v: vec3<f32>,
    normal: vec3<f32>,
    // Size of a pixel in metres, and 0..1: is it close enough for fine detail?
    pixel: f32,
    close: f32,
}

// `at` is the position along the surface, if it matters. Up is as far up as the surface allows.
fn spot_at(p: vec3<f32>, at: vec2<f32>, normal: vec3<f32>, far: f32) -> Spot {
    let upright = abs(normal.z) < 0.99;
    let sideways = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(-normal.y, normal.x, 0.0), upright);
    let u = normalize(sideways - normal * dot(sideways, normal));
    let pixel = pixel_size(far);
    return Spot(p, at, u, cross(normal, u), normal, pixel, fine_detail(pixel));
}

// 0..1 noise that is the same however a surface is turned or curved. `size` is the size of the
// pattern in metres before it repeats, and its biggest blobs are a quarter of that.
fn blotches(p: vec3<f32>, size: vec3<f32>) -> f32 {
    // Turned, so that flat surfaces cut through the noise at an angle and hide its grid.
    let turned = vec3<f32>(
        dot(p, vec3<f32>(0.76, 0.48, 0.44)),
        dot(p, vec3<f32>(-0.65, 0.56, 0.51)),
        dot(p, vec3<f32>(0.0, -0.67, 0.74)),
    );
    return textureSampleLevel(noise, noise_sampler, turned / size, 0.0).r;
}

// Old painted steel plates: faded, scuffed down to the metal, with grime and a little rust in the
// seams. `at` is the position along the surface in metres, for laying out the plates. All other
// detail comes from `p`, so surfaces can have any shape. `wear` is 0..1.
fn worn_metal(p: vec3<f32>, at: vec2<f32>, normal: vec3<f32>, paint: vec3<f32>, wear: f32, far: f32) -> Surface {
    let pixel = pixel_size(far);
    let close = fine_detail(pixel);

    // Every other row of plates is shifted.
    var grid = at;
    grid.x += PLATE.x * 0.5 * floor(at.y / PLATE.y);
    let cell = floor(grid / PLATE);
    let part = grid - cell * PLATE;
    let to_edge = min(part, PLATE - part);
    let edge = min(to_edge.x, to_edge.y);
    // No thinner than a pixel, but fainter instead.
    let gap = max(0.016, pixel * 0.7);
    let seam = (0.016 / gap) * (1.0 - smoothstep(gap * 0.5, gap * 1.5, edge));
    let along = select(part.x, part.y, to_edge.x < to_edge.y);
    let from_rivet = length(vec2<f32>(edge - 0.09, (fract(along / 0.25) - 0.5) * 0.25));
    let rivet = close * (1.0 - smoothstep(0.018, 0.018 + max(pixel, 0.008), from_rivet));

    let big = blotches(p, vec3<f32>(9.0));
    let medium = blotches(p + 3.7, vec3<f32>(2.6));
    let fine = mix(0.5, blotches(p + 1.3, vec3<f32>(0.5)), close);

    var out: Surface;
    // Uneven fading, and a slightly different batch of paint for each plate.
    var color = paint * (0.88 + 0.18 * hash(cell + 11.0)) * (0.7 + 0.6 * big) * (0.9 + 0.2 * fine);
    // Dirt gathers next to the seams.
    let grime = (1.0 - smoothstep(0.0, 0.35, edge)) * medium;
    color *= 1.0 - 0.45 * grime;

    // Scuffs down to bare metal, mostly where the paint was thin already.
    let level = medium * 0.6 + fine * 0.25 + big * 0.15;
    let limit = 0.80 - 0.35 * wear;
    let scuff = smoothstep(limit - 0.03, limit + 0.12, level);
    color = mix(color, vec3<f32>(0.125, 0.125, 0.125) * (0.5 + fine), scuff * 0.7);

    // Rust only starts where water stays, in some of the seams.
    let damp = (1.0 - smoothstep(0.0, 0.16, edge)) * wear;
    let rust = smoothstep(0.62, 0.80, big * 0.35 + medium * 0.4 + fine * 0.25 + damp * 0.27);
    color = mix(color, vec3<f32>(0.115, 0.058, 0.033) * (0.6 + 0.8 * fine), rust * 0.75);

    out.color = color * (1.0 - 0.7 * seam) * (1.0 + 0.3 * rivet);
    out.gloss = 20.0;
    out.reflection = vec3<f32>(1.0) * (0.10 + 0.22 * scuff) * (0.5 + fine) * (1.0 - rust) * (1.0 - seam);

    // Slightly dented, so that light doesn't fall on it evenly.
    let step = 0.05;
    let slope = vec3<f32>(
        blotches(p + 3.7 + vec3<f32>(step, 0.0, 0.0), vec3<f32>(2.6)),
        blotches(p + 3.7 + vec3<f32>(0.0, step, 0.0), vec3<f32>(2.6)),
        blotches(p + 3.7 + vec3<f32>(0.0, 0.0, step), vec3<f32>(2.6)),
    ) - medium;
    out.normal = normalize(normal - (slope - normal * dot(slope, normal)) / step * 0.06);
    return out;
}

// Moves a normal by the slope of some pattern, keeping only the part along the surface.
fn dent(normal: vec3<f32>, slope: vec3<f32>, amount: f32) -> vec3<f32> {
    return normalize(normal - (slope - normal * dot(slope, normal)) * amount);
}

// Which way `blotches` rises, per metre.
fn blotch_slope(p: vec3<f32>, size: f32) -> vec3<f32> {
    let step = size / 50.0;
    let scale = vec3<f32>(size);
    return (vec3<f32>(
        blotches(p + vec3<f32>(step, 0.0, 0.0), scale),
        blotches(p + vec3<f32>(0.0, step, 0.0), scale),
        blotches(p + vec3<f32>(0.0, 0.0, step), scale),
    ) - blotches(p, scale)) / step;
}

// Noise stretched along the axes, for grain, streaks and drips. Unlike `blotches` it isn't turned.
fn streaks(p: vec3<f32>, size: vec3<f32>) -> f32 {
    return textureSampleLevel(noise, noise_sampler, p / size + 0.37, 0.0).r;
}

fn hash3(p: vec3<f32>) -> vec3<f32> {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.xxy + q.yxx) * q.zyx);
}

struct Cell {
    // 0 on the border with the next cell, about 0.5 in the middle
    edge: f32,
    // Random, and the same everywhere in the cell
    id: vec3<f32>,
    from_center: vec3<f32>,
    // Towards the closest other cell
    beside: vec3<f32>,
}

// Splits space into irregular cells about 1 big.
fn cells(p: vec3<f32>) -> Cell {
    let base = floor(p);
    var nearest = 9.0;
    var out: Cell;
    for (var i = 0; i < 27; i++) {
        let corner = base + vec3<f32>(f32(i % 3), f32(i / 3 % 3), f32(i / 9)) - 1.0;
        let id = hash3(corner + 50.0);
        let offset = p - corner - 0.15 - 0.7 * id;
        if dot(offset, offset) < nearest {
            nearest = dot(offset, offset);
            out.id = id;
            out.from_center = offset;
        }
    }
    // Distance to the planes halfway to the other cells.
    out.edge = 9.0;
    for (var i = 0; i < 27; i++) {
        let corner = base + vec3<f32>(f32(i % 3), f32(i / 3 % 3), f32(i / 9)) - 1.0;
        let offset = p - corner - 0.15 - 0.7 * hash3(corner + 50.0);
        let between = out.from_center - offset;
        if dot(between, between) > 1e-4 {
            let beside = normalize(between);
            let edge = -dot(0.5 * (out.from_center + offset), beside);
            if edge < out.edge {
                out.edge = edge;
                out.beside = beside;
            }
        }
    }
    return out;
}

// Distance to the border along a surface, so that borders are as wide where they cross it at an angle.
fn edge_on(cell: Cell, normal: vec3<f32>) -> f32 {
    return cell.edge / max(length(cross(cell.beside, normal)), 0.1);
}

// Eaten away by rust, with only scraps of paint left.
fn rust(p: vec3<f32>, normal: vec3<f32>, paint: vec3<f32>, close: f32) -> Surface {
    let big = blotches(p, vec3<f32>(6.0));
    let medium = blotches(p + 3.7, vec3<f32>(1.7));
    let fine = mix(0.5, blotches(p + 1.3, vec3<f32>(0.35)), close);
    let run = streaks(p, vec3<f32>(1.1, 1.1, 9.0));
    let level = big * 0.35 + medium * 0.35 + fine * 0.15 + run * 0.15;
    var color = mix(vec3<f32>(0.33, 0.115, 0.032), vec3<f32>(0.10, 0.036, 0.02), smoothstep(0.42, 0.62, level));
    color = mix(color, vec3<f32>(0.45, 0.20, 0.06), smoothstep(0.55, 0.8, fine) * 0.5);
    color *= 0.6 + 0.8 * fine;
    // Pits.
    color *= 1.0 - 0.6 * smoothstep(0.62, 0.72, medium * 0.5 + fine * 0.5);
    let scrap = smoothstep(0.375, 0.365, level);
    let lip = smoothstep(0.40, 0.375, level) - scrap;
    color = mix(color, paint * (0.7 + 0.5 * medium), scrap) * (1.0 - 0.5 * lip);
    var slope = blotch_slope(p + 3.7, 1.7) * 0.10 + blotch_slope(p + 1.3, 0.35) * 0.035 * close;
    return Surface(color, dent(normal, slope, mix(1.0, 0.2, scrap)), vec3<f32>(0.04 * scrap), 12.0, vec3<f32>(0.0));
}

// Bare steel, brushed around the vertical axis.
fn steel(p: vec3<f32>, normal: vec3<f32>, close: f32) -> Surface {
    let grain = streaks(p, vec3<f32>(7.0, 7.0, 0.35)) - 0.5;
    let fine = (streaks(p + 2.1, vec3<f32>(5.0, 5.0, 0.12)) - 0.5) * close;
    let smudge = blotches(p, vec3<f32>(4.0));
    let bright = 0.75 + 0.5 * grain + 0.6 * fine;
    let color = vec3<f32>(0.10, 0.105, 0.11) * bright;
    let reflection = vec3<f32>(0.60, 0.62, 0.65) * bright * (0.65 + 0.5 * smudge);
    let brushed = normalize(normal + vec3<f32>(0.0, 0.0, grain * 0.12 + fine * 0.25));
    return Surface(color, brushed, reflection, 38.0, vec3<f32>(0.0));
}

// Old copper: green where rain and air got to it, brown where it was sheltered or touched.
fn verdigris(p: vec3<f32>, normal: vec3<f32>, close: f32) -> Surface {
    let big = blotches(p + 8.0, vec3<f32>(6.0));
    let medium = blotches(p + 3.7, vec3<f32>(1.6));
    let fine = mix(0.5, blotches(p + 1.3, vec3<f32>(0.3)), close);
    let run = streaks(p, vec3<f32>(1.3, 1.3, 12.0));
    let level = big * 0.3 + medium * 0.25 + run * 0.35 + fine * 0.10;
    let green = smoothstep(0.45, 0.53, level);
    let copper = mix(vec3<f32>(0.22, 0.085, 0.04), vec3<f32>(0.07, 0.035, 0.025), medium);
    var patina = mix(vec3<f32>(0.06, 0.27, 0.22), vec3<f32>(0.24, 0.52, 0.43), smoothstep(0.42, 0.68, run + (fine - 0.5) * 0.3));
    patina *= 0.85 + 0.3 * fine;
    let color = mix(copper, patina, green);
    let slope = blotch_slope(p + 1.3, 0.3) * 0.02 * close + blotch_slope(p + 3.7, 1.6) * 0.04;
    let reflection = vec3<f32>(0.55, 0.26, 0.14) * (1.0 - green) * (0.5 + fine * 0.5);
    return Surface(color, dent(normal, slope, 0.4 + 0.6 * green), reflection, 24.0, vec3<f32>(0.0));
}

// 0..1: how deep the engraving in brass is. A row of suns between bands.
fn engraving(at: vec2<f32>, blur: f32) -> f32 {
    let tile = vec2<f32>(1.5, 1.25);
    let part = (fract(at / tile) - 0.5) * tile;
    let radius = length(part);
    let angle = atan2(part.y, part.x);
    let line = 0.013;
    let on = vec4<f32>(abs(radius - 0.15), abs(radius - 0.20), abs(radius - 0.46), abs(abs(part.y) - 0.54));
    var depth = 1.0 - smoothstep(line, line + blur, min(min(on.x, on.y), min(on.z, on.w)));
    // Long and short rays.
    let ray = (fract(angle / (2.0 * PI) * 16.0 + 0.5) - 0.5) * 2.0 * PI / 16.0 * radius;
    let long = step(0.5, fract(floor(angle / (2.0 * PI) * 16.0 + 0.5) * 0.5 + 0.25));
    let reach = mix(0.33, 0.42, long);
    if radius > 0.24 && radius < reach {
        let width = 0.032 * (reach - radius) / (reach - 0.24);
        depth = max(depth, 1.0 - smoothstep(width, width + blur, abs(ray)));
    }
    // Small dots in the bands.
    let dot_at = vec2<f32>((fract(at.x / 0.125) - 0.5) * 0.125, 0.625 - abs(part.y));
    return max(depth, 1.0 - smoothstep(0.022, 0.022 + blur, length(dot_at)));
}

// Tarnished brass, engraved like something from a church.
fn brass(p: vec3<f32>, at: vec2<f32>, normal: vec3<f32>, pixel: f32, close: f32) -> Surface {
    let big = blotches(p, vec3<f32>(5.0));
    let medium = blotches(p + 3.7, vec3<f32>(1.4));
    let fine = mix(0.5, blotches(p + 1.3, vec3<f32>(0.25)), close);
    let blur = max(0.008, pixel);
    let depth = engraving(at, blur);
    let step = 0.012;
    let slope = vec2<f32>(
        engraving(at + vec2<f32>(step, 0.0), blur),
        engraving(at + vec2<f32>(0.0, step), blur),
    ) - depth;
    let tarnish = smoothstep(0.40, 0.62, big * 0.4 + medium * 0.45 + fine * 0.15);
    let clean = (1.0 - 0.75 * tarnish) * (0.85 + 0.3 * fine);
    var color = mix(vec3<f32>(0.24, 0.135, 0.035), vec3<f32>(0.06, 0.038, 0.018), tarnish);
    color *= 1.0 - 0.85 * depth;
    let u = normalize(cross(vec3<f32>(0.0, 0.0, 1.0), normal) + vec3<f32>(1e-4, 0.0, 0.0));
    let tilt = (u * slope.x + cross(normal, u) * slope.y) * 0.35;
    let reflection = vec3<f32>(0.85, 0.56, 0.20) * clean * (1.0 - 0.9 * depth);
    let rough = blotch_slope(p + 3.7, 1.4) * 0.02;
    return Surface(color, dent(normalize(normal + tilt * close), rough, 1.0), reflection, 42.0, vec3<f32>(0.0));
}

// Yellowed, cracked bone, or the glaze on very old ceramic.
fn bone(p: vec3<f32>, normal: vec3<f32>, pixel: f32, close: f32) -> Surface {
    let medium = blotches(p + 3.7, vec3<f32>(2.2));
    let fine = mix(0.5, blotches(p + 1.3, vec3<f32>(0.4)), close);
    let warp = vec3<f32>(medium, fine, blotches(p + 9.1, vec3<f32>(1.6))) - 0.5;
    let big = cells(p / 1.25 + warp * 0.7);
    let small = cells(p / 0.36 + warp * 1.1 + 20.0);
    // Cracks open and close along their length.
    let open = 0.010 + 0.035 * smoothstep(0.35, 0.75, medium);
    let crack = 1.0 - smoothstep(open * 0.6, open * 0.6 + 0.008 + pixel, big.edge);
    let hairline = close * (1.0 - smoothstep(0.01, 0.04, small.edge)) * smoothstep(0.42, 0.58, medium);
    var color = mix(vec3<f32>(0.66, 0.57, 0.42), vec3<f32>(0.46, 0.34, 0.20), smoothstep(0.35, 0.8, medium));
    color *= 0.9 + 0.2 * fine;
    // Dirt has crept in from the cracks.
    color = mix(color, vec3<f32>(0.23, 0.13, 0.06), 0.65 * exp(-big.edge * 16.0));
    color = mix(color, vec3<f32>(0.20, 0.12, 0.07), hairline * 0.6);
    color = mix(color, vec3<f32>(0.018, 0.012, 0.010), crack);
    // Each piece bulges a little.
    let bulge = normalize(normal + big.from_center * 0.10);
    let slope = blotch_slope(p + 3.7, 2.2) * 0.05;
    return Surface(color, dent(bulge, slope, 1.0), vec3<f32>(0.10) * (1.0 - crack), 30.0, vec3<f32>(0.0));
}

// Wet muscle, with sinew across it and veins on top.
fn flesh(p: vec3<f32>, normal: vec3<f32>, close: f32) -> Surface {
    let warp = vec3<f32>(blotches(p, vec3<f32>(3.5)), blotches(p + 5.0, vec3<f32>(3.5)), blotches(p + 9.0, vec3<f32>(3.5))) - 0.5;
    let q = p + warp * 1.6;
    let size = vec3<f32>(0.9, 0.9, 7.0);
    let fibre = streaks(q, size);
    let step = 0.02;
    let slope = (vec3<f32>(
        streaks(q + vec3<f32>(step, 0.0, 0.0), size),
        streaks(q + vec3<f32>(0.0, step, 0.0), size),
        streaks(q + vec3<f32>(0.0, 0.0, step), size),
    ) - fibre) / step;
    let medium = blotches(p + 3.7, vec3<f32>(1.8));
    var color = mix(vec3<f32>(0.13, 0.012, 0.014), vec3<f32>(0.42, 0.075, 0.06), smoothstep(0.3, 0.7, fibre));
    // Pale sinew.
    color = mix(color, vec3<f32>(0.58, 0.36, 0.28), smoothstep(0.60, 0.78, fibre) * smoothstep(0.35, 0.6, medium));
    // Veins follow the lines where noise is exactly in the middle.
    let v = p + warp * 0.8;
    let line = abs(blotches(v + 4.4, vec3<f32>(3.2)) - 0.5);
    let branch = abs(blotches(v + 7.7, vec3<f32>(1.5)) - 0.5);
    let vein = max(1.0 - smoothstep(0.008, 0.028, line), 0.7 * close * (1.0 - smoothstep(0.004, 0.022, branch)) * smoothstep(0.16, 0.05, line));
    color = mix(color, vec3<f32>(0.075, 0.018, 0.075), vein * 0.85);
    let wet = 0.16 + 0.14 * medium;
    return Surface(color, dent(normal, slope, 0.09), vec3<f32>(wet, wet * 0.85, wet * 0.8), 60.0, vec3<f32>(0.0));
}

// Beetle shell: dark scales that change colour with the angle.
fn chitin(p: vec3<f32>, normal: vec3<f32>, view: vec3<f32>, close: f32) -> Surface {
    let warp = blotches(p, vec3<f32>(3.0)) - 0.5;
    // Longer up and down.
    let scale = cells((p + warp * 0.5) * vec3<f32>(1.7, 1.7, 1.05));
    let fine = mix(0.5, blotches(p + 1.3, vec3<f32>(0.3)), close);
    let groove = 1.0 - smoothstep(0.012, 0.075, edge_on(scale, normal));
    // Scales overlap the ones below, so they stick out at the bottom.
    let tilt = scale.from_center * vec3<f32>(0.55, 0.55, 0.45) - vec3<f32>(0.0, 0.0, 0.10);
    let bent = normalize(normal + tilt * 0.8);
    let facing = clamp(dot(bent, view), 0.0, 1.0);
    let hue = facing * 1.15 + scale.id.x * 0.22 + warp * 0.5;
    let sheen = 0.5 + 0.5 * sin(hue * 5.5);
    let film = mix(vec3<f32>(0.42, 0.10, 0.55), vec3<f32>(0.06, 0.50, 0.30), sheen);
    let ridge = 0.8 + 0.4 * streaks(p, vec3<f32>(0.35, 0.35, 5.0));
    let color = vec3<f32>(0.012, 0.014, 0.018) + film * 0.10 * ridge;
    let reflection = (film * 0.85 + 0.03) * ridge * (1.0 - 0.92 * groove) * (0.7 + 0.6 * fine);
    return Surface(color * (1.0 - 0.8 * groove), bent, reflection, 55.0, vec3<f32>(0.0));
}

// Church windows, lit from behind.
fn stained_glass(p: vec3<f32>, normal: vec3<f32>, pixel: f32) -> Surface {
    let pane = cells(p / 0.92);
    let edge = edge_on(pane, normal);
    let colors = array<vec3<f32>, 5>(
        vec3<f32>(0.62, 0.020, 0.022),
        vec3<f32>(0.020, 0.085, 0.60),
        vec3<f32>(0.80, 0.33, 0.025),
        vec3<f32>(0.020, 0.30, 0.13),
        vec3<f32>(0.26, 0.035, 0.42),
    );
    let tint = colors[i32(pane.id.z * 4.999)];
    let width = 0.04;
    let lead = 1.0 - smoothstep(width, width + 0.02 + pixel, edge);
    // Uneven, hand-made glass, dirty next to the lead.
    let swirl = blotches(p + pane.id * 9.0, vec3<f32>(1.6, 1.6, 1.6));
    let thick = 0.35 + 1.1 * swirl;
    let clean = smoothstep(width, width + 0.14, edge);
    let glow = tint * thick * (0.35 + 0.65 * clean) * (0.75 + 0.5 * pane.id.x) * 1.15;
    let color = mix(tint * 0.10, vec3<f32>(0.055, 0.057, 0.06), lead);
    // Rounded lead, and each pane set at its own angle.
    let bent = normalize(normal + mix((pane.id - 0.5) * 0.16, pane.from_center * 0.4, lead));
    let reflection = mix(vec3<f32>(0.10), vec3<f32>(0.22), lead);
    return Surface(color, bent, reflection, mix(90.0, 16.0, lead), glow * (1.0 - lead));
}

// Layers of candle wax that ran down and set, each with a rounded lip at the bottom. x: how thick
// it is, y: how far above the end of its layer.
fn wax_layers(p: vec3<f32>) -> vec2<f32> {
    // Runs reach down by different lengths. Smooth, unlike the other noise.
    let run = bumps(p.xy / 0.42 + 40.0) * 0.6 + bumps(p.xy / 1.4 + 9.0) * 0.6;
    let up = fract(p.z / 1.3 + run * 1.3);
    let lip = smoothstep(0.0, 0.09, up);
    return vec2<f32>(lip * (1.0 - 0.75 * smoothstep(0.05, 0.9, up)) + run * 0.35, up);
}

fn wax(p: vec3<f32>, normal: vec3<f32>, view: vec3<f32>, close: f32) -> Surface {
    let step = 0.02;
    let layer = wax_layers(p);
    let slope = (vec3<f32>(
        wax_layers(p + vec3<f32>(step, 0.0, 0.0)).x,
        wax_layers(p + vec3<f32>(0.0, step, 0.0)).x,
        wax_layers(p + vec3<f32>(0.0, 0.0, step)).x,
    ) - layer.x) / step;
    let soot = smoothstep(0.5, 0.8, blotches(p + 6.0, vec3<f32>(3.0)));
    let thick = clamp(layer.x, 0.0, 1.0);
    var color = mix(vec3<f32>(0.40, 0.22, 0.09), vec3<f32>(0.66, 0.50, 0.29), thick);
    color *= (1.0 - 0.5 * soot) * (0.6 + 0.4 * smoothstep(0.0, 0.05, layer.y));
    // Light seeps through where it is thin, more so towards the flame at the top.
    let top = smoothstep(-0.6, 1.0, normal.z);
    let rim = pow(1.0 - clamp(dot(normal, view), 0.0, 1.0), 2.0);
    let glow = vec3<f32>(0.40, 0.11, 0.018) * (0.08 + 0.6 * top * top + 0.35 * rim) * (1.3 - thick) * (1.0 - 0.6 * soot);
    return Surface(color, dent(normal, clamp(slope, vec3<f32>(-5.0), vec3<f32>(5.0)), 0.20), vec3<f32>(0.12), 34.0, glow);
}

// Black rock that is still molten inside.
fn ember(p: vec3<f32>, normal: vec3<f32>, pixel: f32, close: f32) -> Surface {
    let medium = blotches(p + 3.7, vec3<f32>(1.8));
    let fine = mix(0.5, blotches(p + 1.3, vec3<f32>(0.4)), close);
    let warp = vec3<f32>(medium, fine, blotches(p + 9.1, vec3<f32>(1.3))) - 0.5;
    let rock = cells(p / 0.85 + warp * 0.65);
    // Heat moves around slowly.
    let time = globals.params.y;
    let heat = smoothstep(0.36, 0.66, blotches(p + vec3<f32>(0.0, 0.0, time * 0.05), vec3<f32>(5.0)));
    let width = 0.008 + 0.055 * heat;
    let crack = 1.0 - smoothstep(width * 0.4, width + 0.02 + pixel, rock.edge);
    let near = exp(-rock.edge * 16.0) * heat;
    var glow = mix(vec3<f32>(0.55, 0.035, 0.004), vec3<f32>(1.5, 0.62, 0.12), crack * heat) * crack * (0.12 + heat);
    glow += vec3<f32>(0.22, 0.022, 0.003) * near;
    let color = vec3<f32>(0.040, 0.037, 0.038) * (0.5 + fine) * (0.7 + 0.6 * rock.id.x) * (1.0 - crack);
    let slope = blotch_slope(p + 1.3, 0.4) * 0.05 * close + blotch_slope(p + 3.7, 1.8) * 0.10;
    let bent = dent(normalize(normal + rock.from_center * 0.55), slope, 1.0);
    return Surface(color, bent, vec3<f32>(0.07) * (1.0 - crack), 14.0, glow);
}

// The surface of a material. `spot` is in the space of whatever the material is stuck to, and so is
// `view`, the direction to the camera. `paint` and `wear` only matter to some. `far` is the distance
// to the camera.
fn material_surface(
    material: i32, spot: Spot, view: vec3<f32>, paint: vec3<f32>, wear: f32, far: f32,
) -> Surface {
    let p = spot.p;
    let normal = spot.normal;
    let pixel = spot.pixel;
    let close = spot.close;
    switch material {
        case PLAIN: { return Surface(paint, normal, vec3<f32>(0.0), 20.0, vec3<f32>(0.0)); }
        case WORN_METAL: { return worn_metal(p, spot.at, normal, paint, wear, far); }
        case RUST: { return rust(p, normal, paint, close); }
        case STEEL: { return steel(p, normal, close); }
        case VERDIGRIS: { return verdigris(p, normal, close); }
        case BRASS: { return brass(p, spot.at, normal, pixel, close); }
        case BONE: { return bone(p, normal, pixel, close); }
        case FLESH: { return flesh(p, normal, close); }
        case CHITIN: { return chitin(p, normal, view, close); }
        case STAINED_GLASS: { return stained_glass(p, normal, pixel); }
        case WAX: { return wax(p, normal, view, close); }
        case EMBER: { return ember(p, normal, pixel, close); }
        default: { return wall_surface(material, spot); }
    }
}
