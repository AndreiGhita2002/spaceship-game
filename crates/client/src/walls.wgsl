// More materials: old walls, tiles and floors, after Iulia's board of inspiration. Follows
// materials.wgsl and uses its helpers.

// Lays the plane out over a ball, like the six sides of a dice that was blown up. Going around it is
// 4 sides of 3 m, so tiles that fit in 3 m line up everywhere, and nothing is pinched at the poles.
fn spot_on_ball(p: vec3<f32>, normal: vec3<f32>, far: f32) -> Spot {
    let size = abs(p);
    var out = spot_at(p, vec2<f32>(0.0), normal, far);
    var side = 4.0;
    if size.z > max(size.x, size.y) {
        side = select(5.0, 4.0, p.z > 0.0);
        out.u = vec3<f32>(1.0, 0.0, 0.0);
        out.v = vec3<f32>(0.0, sign(p.z), 0.0);
    } else {
        out.v = vec3<f32>(0.0, 0.0, 1.0);
        if size.x > size.y {
            side = select(2.0, 0.0, p.x > 0.0);
            out.u = vec3<f32>(0.0, sign(p.x), 0.0);
        } else {
            side = select(3.0, 1.0, p.y > 0.0);
            out.u = vec3<f32>(-sign(p.y), 0.0, 0.0);
        }
    }
    let deep = max(size.x, max(size.y, size.z));
    let angle = atan(vec2<f32>(dot(p, out.u), dot(p, out.v)) / deep);
    out.at = (angle / (PI * 0.5) + 0.5) * 3.0 + vec2<f32>(side * 3.0, 0.0);
    out.u = normalize(out.u - normal * dot(out.u, normal));
    out.v = normalize(out.v - normal * dot(out.v, normal));
    return out;
}

// Smooth noise along the surface. Different layers have nothing to do with each other.
fn sheet(q: vec2<f32>, layer: f32) -> f32 {
    return textureSampleLevel(noise, noise_sampler, vec3<f32>(q, layer * 0.377 + 0.11), 0.0).r;
}

// Tilts a normal by a slope along the surface.
fn tilt(s: Spot, normal: vec3<f32>, slope: vec2<f32>) -> vec3<f32> {
    return normalize(normal - s.u * slope.x - s.v * slope.y);
}

// Noise from big to small, for the outlines of things that peel or crumble.
fn ragged(p: vec3<f32>, size: f32, close: f32) -> f32 {
    return blotches(p, vec3<f32>(size)) * 0.62 + blotches(p + 3.7, vec3<f32>(size * 0.27)) * 0.25
        + mix(0.5, blotches(p + 1.3, vec3<f32>(size * 0.07)), close) * 0.13;
}

struct Coat {
    // 0..1: is it still there?
    on: f32,
    // 0..1: its shadow on what is below
    shadow: f32,
    // 0..1: its broken edge, seen from the side
    edge: f32,
}

// A layer of something that is there where `level` is above `limit`. `above` is the level a bit
// further up, as light comes from there.
fn coat(level: f32, above: f32, limit: f32, soft: f32) -> Coat {
    let on = smoothstep(limit - soft, limit + soft, level);
    let shadow = (1.0 - on) * smoothstep(limit - soft, limit + soft * 2.0, above);
    let edge = on * (1.0 - smoothstep(limit + soft, limit + soft + 0.025, level));
    return Coat(on, shadow, edge);
}

// 0..1: dirt that ran down from somewhere.
fn drips(s: Spot, width: f32) -> f32 {
    let run = sheet(vec2<f32>(s.at.x / width, s.at.y / 14.0), 1.0);
    let broken = sheet(vec2<f32>(s.at.x / width * 2.3, s.at.y / 2.5), 2.0);
    return smoothstep(0.50, 0.78, run * 0.65 + broken * 0.35);
}

// 0..1: depth of round holes, up to one in every square of `size` metres.
fn pits(q: vec2<f32>, size: f32, amount: f32, pixel: f32) -> f32 {
    let cell = floor(q / size);
    let seed = vec2<f32>(hash(cell + 3.0), hash(cell + 47.0));
    let radius = size * (0.08 + 0.2 * hash(cell + 91.0));
    let middle = (cell + 0.3 + 0.4 * seed) * size;
    let there = step(1.0 - amount, hash(cell + 19.0));
    // Not quite round.
    let uneven = 0.6 + 0.8 * sheet(q / (size * 1.6), 9.0);
    return there * (1.0 - smoothstep(radius * 0.5, radius + pixel, distance(q, middle) * uneven));
}

struct Tile {
    cell: vec2<f32>,
    // From the middle, in metres
    from_center: vec2<f32>,
    // Distance to the closest side
    edge: f32,
}

fn tile(q: vec2<f32>, size: f32) -> Tile {
    let cell = floor(q / size);
    let part = q - (cell + 0.5) * size;
    return Tile(cell, part, size * 0.5 - max(abs(part.x), abs(part.y)));
}

// 1 in a line of some width around where `distance` is 0. No thinner than a pixel, but fainter.
fn line(distance: f32, width: f32, pixel: f32) -> f32 {
    let wide = max(width, pixel * 0.7);
    return width / wide * (1.0 - smoothstep(wide * 0.6, wide * 1.4, abs(distance)));
}

// Splits a surface into irregular pieces about 1 big. x: distance to the border, yz: random.
fn shards(q: vec2<f32>) -> vec3<f32> {
    let base = floor(q);
    var nearest = 9.0;
    var to_center = vec2<f32>(0.0);
    var id = vec2<f32>(0.0);
    for (var i = 0; i < 9; i++) {
        let corner = base + vec2<f32>(f32(i % 3), f32(i / 3)) - 1.0;
        let seed = vec2<f32>(hash(corner + 7.0), hash(corner + 61.0));
        let offset = corner + 0.1 + 0.8 * seed - q;
        if dot(offset, offset) < nearest {
            nearest = dot(offset, offset);
            to_center = offset;
            id = seed;
        }
    }
    var edge = 9.0;
    for (var i = 0; i < 9; i++) {
        let corner = base + vec2<f32>(f32(i % 3), f32(i / 3)) - 1.0;
        let offset = corner + 0.1 + 0.8 * vec2<f32>(hash(corner + 7.0), hash(corner + 61.0)) - q;
        let between = offset - to_center;
        if dot(between, between) > 1e-4 {
            edge = min(edge, dot(0.5 * (offset + to_center), normalize(between)));
        }
    }
    return vec3<f32>(edge, id);
}

struct Lump {
    from_center: vec3<f32>,
    // 0 where it touches another one, up to about 1 in the middle
    height: f32,
    id: f32,
}

// Round lumps about 1 big. Only looks at the 8 closest, which is nearly always enough.
fn lumps(p: vec3<f32>) -> Lump {
    let base = floor(p - 0.5);
    var out = Lump(vec3<f32>(9.0), 9.0, 0.0);
    var nearest = 9.0;
    var second = 9.0;
    for (var i = 0; i < 8; i++) {
        let corner = base + vec3<f32>(f32(i & 1), f32((i >> 1u) & 1), f32(i >> 2u));
        let id = hash3(corner + 50.0);
        let offset = p - corner - 0.25 - 0.5 * id;
        let far = length(offset);
        if far < nearest {
            second = nearest;
            nearest = far;
            out.from_center = offset;
            out.id = id.z;
        } else {
            second = min(second, far);
        }
    }
    out.height = sqrt(smoothstep(0.0, 0.55, second - nearest));
    return out;
}

const NO_GLOW: vec3<f32> = vec3<f32>(0.0);

// Bricks of pressed glass with dim lights somewhere behind them.
fn glass_blocks(s: Spot) -> Surface {
    let block = tile(s.at, 0.75);
    let seed = hash(block.cell + 13.0);
    // Rounded corners.
    let q = abs(block.from_center) - 0.265;
    let edge = 0.07 - length(max(q, vec2<f32>(0.0))) - min(max(q.x, q.y), 0.0);
    let glass = smoothstep(-0.004, 0.008 + s.pixel, edge);
    let inside = smoothstep(0.045, 0.06, edge);

    // The waffle bends light, so that every bump shows another bit of what is behind.
    let waffle = 2.0 * PI * block.from_center / (0.75 / 9.0);
    let bump = sin(waffle) * s.close * inside;
    let wobble = vec2<f32>(sheet(s.at / 0.9, 3.0), sheet(s.at / 0.9, 4.0)) - 0.5;
    let through = s.p + s.u * (bump.x * 0.16 + wobble.x) + s.v * (bump.y * 0.16 + wobble.y);
    let light = smoothstep(0.36, 0.66, blotches(through + 2.0, vec3<f32>(6.5)));
    let detail = blotches(through * 1.7, vec3<f32>(1.3));
    var glow = vec3<f32>(0.50, 0.66, 0.60) * (0.02 + 1.35 * pow(light, 4.0)) * (0.35 + 1.1 * detail);
    glow *= 0.75 + 0.35 * bump.x * bump.y + 0.2 * bump.y;
    // Someone has a lamp on.
    let swirl = blotches(s.p + vec3<f32>(wobble, 0.0) * 1.5, vec3<f32>(0.9));
    let warm = vec3<f32>(1.0, 0.42, 0.075) * (0.10 + 1.9 * smoothstep(0.42, 0.70, swirl));
    glow = mix(glow, warm, step(0.93, seed));
    let spill = smoothstep(0.60, 0.72, blotches(through + 7.0, vec3<f32>(2.4)));
    glow += vec3<f32>(0.42, 0.17, 0.03) * spill * detail * step(seed, 0.93);
    // Thick green glass around the outside, and dirt everywhere.
    let rim = glass * (1.0 - inside);
    glow = mix(glow, vec3<f32>(0.10, 0.17, 0.13) * (0.25 + light), rim);
    let dirt = smoothstep(0.45, 0.75, blotches(s.p + 5.0, vec3<f32>(1.5))) * 0.55 + drips(s, 1.3) * 0.4;
    glow *= glass * (1.0 - dirt) * (0.65 + 0.6 * fract(seed * 7.0));

    let color = mix(vec3<f32>(0.018, 0.015, 0.012), vec3<f32>(0.022, 0.028, 0.025), glass);
    let bent = tilt(s, s.normal, cos(waffle) * 0.30 * s.close * inside + sign(block.from_center) * rim * 0.35);
    return Surface(color, bent, vec3<f32>(0.20, 0.22, 0.21) * glass * (1.0 - 0.6 * dirt), 70.0, glow);
}

// Dark stained planks with a clear grain.
fn planks(s: Spot) -> Surface {
    let width = 0.5;
    let id = floor(s.at.x / width);
    let seed = hash(vec2<f32>(id, 5.0));
    let x = s.at.x - (id + 0.5) * width;
    let edge = width * 0.5 - abs(x);
    // Growth rings cut lengthwise make long arches.
    let y = s.at.y + seed * 9.0;
    let bend = sheet(vec2<f32>(x / 1.7 + seed, y / 9.0), id);
    let rings = bend * 34.0 + x * 9.0;
    let ring = pow(0.5 + 0.5 * sin(rings * PI), 3.0);
    let fibre = sheet(vec2<f32>(x / 0.28, y / 5.0), id + 0.5);
    let pore = smoothstep(0.60, 0.72, sheet(vec2<f32>(x / 0.11, y / 2.6), id + 0.3)) * s.close;
    let worn = blotches(s.p, vec3<f32>(4.0));
    var color = vec3<f32>(0.165, 0.057, 0.022) * (0.72 + 0.35 * seed) * (0.62 + 0.75 * fibre);
    color *= (1.0 - 0.34 * ring) * (1.0 - 0.45 * pore) * (0.7 + 0.6 * worn);
    // A dark gap, and the light edge where the stain has rubbed off.
    let gap = line(edge, 0.017, s.pixel);
    let rubbed = line(edge - 0.028, 0.006, s.pixel) * smoothstep(0.48, 0.66, sheet(vec2<f32>(id, y / 1.5), 3.0));
    color = mix(color, vec3<f32>(0.36, 0.25, 0.19), rubbed * 0.6) * (1.0 - 0.95 * gap);
    let round = sign(x) * smoothstep(0.05, 0.0, edge) * 0.5;
    let rough = (ring - 0.5) * 0.10 + (fibre - 0.5) * 0.2;
    let bent = tilt(s, s.normal, vec2<f32>(round + rough * s.close, 0.0));
    return Surface(color, bent, vec3<f32>(0.045) * (1.0 - gap), 22.0, NO_GLOW);
}

// Concrete that was cast in panels long ago, and has been crumbling in the rain ever since.
fn concrete(s: Spot) -> Surface {
    let big = blotches(s.p, vec3<f32>(7.0));
    let medium = blotches(s.p + 3.7, vec3<f32>(1.6));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.22)), s.close);
    var color = mix(vec3<f32>(0.185, 0.170, 0.115), vec3<f32>(0.315, 0.300, 0.235), smoothstep(0.3, 0.7, big * 0.6 + medium * 0.4));
    color *= 0.82 + 0.36 * fine;
    let wet = drips(s, 1.9);
    color *= 1.0 - 0.50 * wet;
    let lime = smoothstep(0.55, 0.8, sheet(vec2<f32>(s.at.x / 1.2, s.at.y / 9.0), 6.0));
    color = mix(color, vec3<f32>(0.34, 0.33, 0.27), lime * 0.35);

    // Where the skin has come off, mostly next to the joints.
    let panel = vec2<f32>(3.0, 1.5);
    let from_joint = (0.5 - abs(fract(s.at / panel + 0.17) - 0.5)) * panel;
    let joint = min(from_joint.x, from_joint.y);
    let level = ragged(s.p + 6.0, 4.0, s.close) + 0.09 * exp(-joint * 7.0);
    let above = ragged(s.p + 6.0 + s.v * 0.035, 4.0, s.close) + 0.09 * exp(-joint * 7.0);
    let hollow = smoothstep(0.545, 0.565, level);
    // The broken edge throws a shadow into it.
    let shadow = hollow * (1.0 - smoothstep(0.545, 0.565, above));
    let crumbs = blotches(s.p + 8.0, vec3<f32>(0.42));
    color = mix(color, vec3<f32>(0.25, 0.235, 0.185) * (0.35 + 1.3 * crumbs), hollow * 0.8);
    color *= 1.0 - 0.45 * shadow;

    let small = pits(s.at, 0.075, 0.40, s.pixel) * s.close;
    let large = pits(s.at + 5.3, 0.19, 0.30, s.pixel);
    let hole = max(small, large) * (1.0 - hollow);
    let wander = (sheet(s.at / 0.8, 8.0) - 0.5) * 0.05;
    let seam = line(joint + wander, 0.012, s.pixel);
    color *= (1.0 - 0.75 * hole) * (1.0 - 0.65 * seam);

    var slope = blotch_slope(s.p + 1.3, 0.22) * 0.010 * s.close + blotch_slope(s.p + 3.7, 1.6) * 0.03;
    slope += blotch_slope(s.p + 8.0, 0.42) * 0.11 * hollow;
    return Surface(color, dent(s.normal, slope, 1.0), vec3<f32>(0.0), 8.0, NO_GLOW);
}

// Distance to a zigzag of a marker pen, `half` long to both sides.
fn zigzag(q: vec2<f32>, half: f32, height: f32, every: f32) -> f32 {
    let x = clamp(q.x, -half, half);
    let wave = abs(fract(x / every) - 0.5) * 2.0;
    let tall = height * (0.55 + 0.45 * sin(x * 5.0 + 1.0));
    let steep = 2.0 * tall / every;
    return length(vec2<f32>(q.x - x, (q.y - (wave - 0.5) * tall) / sqrt(1.0 + steep * steep)));
}

// Distance to a row of loops, like a signature that isn't one.
fn loops(q: vec2<f32>, half: f32, size: f32) -> f32 {
    let i = clamp(round(q.x / size), -round(half / size), round(half / size));
    let radius = size * (0.55 + 0.5 * hash(vec2<f32>(i, 9.0)));
    let middle = vec2<f32>(i * size, size * 0.5 * (hash(vec2<f32>(i, 31.0)) - 0.5));
    let stretched = (q - middle) * vec2<f32>(1.0, 0.7);
    let under = length(vec2<f32>(max(abs(q.x) - half, 0.0), q.y + size * 0.9 + 0.12 * q.x));
    return min(abs(length(stretched) - radius), under);
}

fn turned(q: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(q.x * c + q.y * s, q.y * c - q.x * s);
}

// A steel door that everyone who passes writes on.
fn scribbled_door(s: Spot) -> Surface {
    let big = blotches(s.p, vec3<f32>(6.0));
    let medium = blotches(s.p + 3.7, vec3<f32>(1.4));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.2)), s.close);
    var color = vec3<f32>(0.42, 0.50, 0.52) * (0.80 + 0.40 * big) * (0.94 + 0.12 * fine);
    color = mix(color, vec3<f32>(0.21, 0.23, 0.22), smoothstep(0.60, 0.82, medium) * 0.7);
    let scratched = smoothstep(0.66, 0.74, sheet(turned(s.at, 0.5) / vec2<f32>(0.25, 4.0), 5.0));
    color = mix(color, vec3<f32>(0.24, 0.26, 0.26), scratched * 0.35 * s.close);

    // Each door is 3 m wide and high, with something else written on it.
    let door = floor(s.at / 3.0);
    let q = s.at - (door + 0.5) * 3.0;
    let r = vec2<f32>(hash(door + 2.0), hash(door + 23.0)) - 0.5;
    // Pens skip where the paint is rough.
    let ink = 0.72 + 0.28 * smoothstep(0.35, 0.5, fine);
    let orange = line(zigzag(turned(q - vec2<f32>(0.85, -0.45 + r.y * 0.4), 0.25), 0.36, 0.75, 0.20), 0.034, s.pixel);
    color = mix(color, vec3<f32>(0.62, 0.27, 0.09), orange * 0.8 * ink);
    let coral = line(zigzag(turned(q - vec2<f32>(-0.15 + r.x * 0.3, -0.35), -0.3 + r.x), 0.33, 0.42, 0.17), 0.014, s.pixel);
    color = mix(color, vec3<f32>(0.72, 0.10, 0.12), coral * 0.9 * ink);
    let violet = line(zigzag(turned(q - vec2<f32>(-0.1, 1.1), 0.05), 0.24, 0.20, 0.07), 0.008, s.pixel);
    color = mix(color, vec3<f32>(0.33, 0.22, 0.50), violet * 0.7);
    let slash = line(zigzag(turned(q - vec2<f32>(0.62, 0.42 + r.x * 0.4), 0.45 + r.y * 0.4), 0.62, 0.50, 0.36), 0.030, s.pixel);
    let tag = line(loops(turned(q - vec2<f32>(-0.75, -0.85 + r.y * 0.3), 0.15), 0.34, 0.20), 0.019, s.pixel);
    let thin = line(loops(turned(q - vec2<f32>(-0.75 + r.x * 0.4, 0.98), 0.35 * r.y + 0.2), 0.34, 0.13), 0.009, s.pixel);
    color = mix(color, vec3<f32>(0.016, 0.016, 0.020), max(slash, max(tag, thin * 0.8)) * ink);

    // A notice, with strips torn off the bottom.
    let paper = turned(q - vec2<f32>(-0.95, 0.18), 0.04);
    let strip = floor(paper.x / 0.075);
    let bottom = -0.24 - 0.13 * step(0.45, hash(vec2<f32>(strip, door.x))) + 0.03 * medium;
    let inside = min(0.29 - abs(paper.x), min(0.30 - paper.y, paper.y - bottom));
    let note = smoothstep(-0.003, 0.003 + s.pixel, inside);
    let row = floor(paper.y / 0.058);
    let words = step(0.35, hash(vec2<f32>(floor(paper.x / 0.03), row))) * step(abs(paper.x), 0.22)
        * step(-0.2, paper.y) * step(0.45, fract(paper.y / 0.058));
    let sheet_color = vec3<f32>(0.66, 0.63, 0.61) * (0.85 + 0.3 * medium) * (1.0 - 0.6 * words * s.close);
    color = mix(color * (1.0 - 0.4 * smoothstep(-0.035, 0.0, inside)), sheet_color, note);

    // Dents and chips with rust in them, and the frame.
    let dots = max(pits(s.at + 1.7, 0.30, 0.18, s.pixel), pits(s.at, 0.09, 0.10, s.pixel) * s.close);
    let flecks = smoothstep(0.60, 0.64, ragged(s.p + 9.0, 1.1, s.close)) * smoothstep(0.52, 0.60, fine);
    let chip = max(dots, flecks) * (1.0 - note);
    color = mix(color, vec3<f32>(0.055, 0.045, 0.040), chip * 0.85);
    let frame = 1.5 - max(abs(q.x), abs(q.y));
    let gap = line(frame, 0.025, s.pixel);
    color = mix(color, vec3<f32>(0.16, 0.08, 0.045), smoothstep(0.10, 0.0, frame) * medium) * (1.0 - 0.9 * gap);
    let slope = blotch_slope(s.p + 3.7, 1.4) * 0.03;
    let reflection = vec3<f32>(0.07) * (1.0 - note) * (1.0 - chip) * (1.0 - gap);
    return Surface(color, dent(s.normal, slope, 1.0), reflection, 24.0, NO_GLOW);
}

// Cushions of moss.
fn moss(s: Spot) -> Surface {
    let warp = vec3<f32>(blotches(s.p, vec3<f32>(1.7)), blotches(s.p + 5.0, vec3<f32>(1.7)), blotches(s.p + 9.0, vec3<f32>(1.7))) - 0.5;
    let q = s.p + warp * 0.5;
    let cushion = lumps(q / 0.62);
    let tuft = lumps(q / 0.15 + 20.0);
    // Tiny branches with darkness in between.
    let twigs = 1.0 - abs(blotches(s.p + 1.3, vec3<f32>(0.24)) - 0.5) * 13.0;
    let thin_twigs = 1.0 - abs(blotches(s.p + 6.1, vec3<f32>(0.14)) - 0.5) * 11.0;
    let lace = mix(0.45, clamp(max(twigs, thin_twigs * 0.8), 0.0, 1.0), s.close);
    let round = 1.0 - smoothstep(0.15, 0.80, length(cushion.from_center));
    let height = cushion.height * (0.25 + 0.75 * round) * (0.25 + 0.75 * tuft.height);
    let kind = cushion.id * 0.45 + blotches(s.p, vec3<f32>(2.5)) * 0.8 + (tuft.id - 0.5) * 0.35;
    var tint = mix(vec3<f32>(0.036, 0.088, 0.016), vec3<f32>(0.090, 0.150, 0.026), smoothstep(0.3, 0.8, kind));
    tint = mix(tint, vec3<f32>(0.27, 0.26, 0.065), smoothstep(0.78, 1.00, kind));
    let color = tint * (0.03 + 2.1 * height) * (0.22 + 1.6 * lace);
    let bent = normalize(s.normal * 0.8 + cushion.from_center * 0.9 + tuft.from_center * 0.6 * s.close);
    return Surface(color, bent, vec3<f32>(0.0), 8.0, NO_GLOW);
}

// 0..1: the flowers and vines of the rug, repeated in mirrored tiles of `size` metres.
fn flowers(q: vec2<f32>, size: f32, pixel: f32) -> f32 {
    let part = (fract(q / size) - 0.5) * 2.0;
    let m = abs(part);
    let blur = 0.05 + pixel * 2.0 / size;
    // A big flower in the middle, in rings of petals.
    let r = length(part);
    let angle = atan2(part.y, part.x);
    let petals = 0.40 + 0.06 * abs(sin(angle * 5.0));
    var ink = 1.0 - smoothstep(petals, petals + blur, r);
    ink *= smoothstep(0.02, 0.02 + blur, abs(r - 0.27 - 0.03 * cos(angle * 10.0)));
    ink *= smoothstep(0.0, blur, abs(r - 0.12));
    // Small ones in the corners.
    let c = m - 1.0;
    let bud = 0.24 + 0.05 * cos(atan2(c.y, c.x) * 8.0);
    ink = max(ink, (1.0 - smoothstep(bud, bud + blur, length(c))) * smoothstep(0.0, blur, abs(length(c) - 0.10)));
    // Curling leaves between them.
    let leaf_at = turned(m - vec2<f32>(0.72, 0.42), 0.9 + 1.2 * (m.x - 0.7));
    let leaf = length(leaf_at * vec2<f32>(4.6, 13.0) + vec2<f32>(0.0, 6.0 * leaf_at.x * leaf_at.x)) - 1.0;
    let other_at = turned(m.yx - vec2<f32>(0.74, 0.34), 0.5);
    let other = length(other_at * vec2<f32>(5.5, 15.0)) - 1.0;
    ink = max(ink, 1.0 - smoothstep(0.0, 0.35 + blur, min(leaf, other)));
    let vine = abs(length(m - vec2<f32>(1.0, 0.0)) - 0.62);
    return max(ink, 0.9 * (1.0 - smoothstep(0.018, 0.018 + blur, vine)));
}

// An old patterned rug: dark where it was sheltered, down to the pale threads where people walked.
fn rug(s: Spot) -> Surface {
    // One rug for every 3 m, with borders around it.
    let q = s.at - (floor(s.at / 3.0) + 0.5) * 3.0;
    let border = 1.5 - max(abs(q.x), abs(q.y));
    let field = step(0.40, border);
    let in_band = step(0.30, border) * (1.0 - field);
    var ink = 0.0;
    if field > 0.5 {
        ink = max(flowers(q, 0.65, s.pixel), 0.55 * flowers(q + 0.21, 0.26, s.pixel));
    } else if in_band > 0.5 {
        ink = flowers(s.at, 0.10, s.pixel);
    } else {
        ink = flowers(s.at + 0.15, 0.30, s.pixel);
    }
    let lines = max(line(border - 0.40, 0.010, s.pixel), max(line(border - 0.30, 0.010, s.pixel), line(border - 0.02, 0.02, s.pixel)));

    let big = blotches(s.p + 4.0, vec3<f32>(7.5));
    let medium = blotches(s.p + 3.7, vec3<f32>(1.5));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.10)), s.close);
    let worn = smoothstep(0.44, 0.66, big * 0.75 + medium * 0.25);
    // Bits of the pattern are gone, thread by thread.
    let eaten = smoothstep(0.30, 0.52, fine * 0.55 + medium * 0.55);
    ink *= mix(1.0, eaten, 0.75);
    let ground = mix(vec3<f32>(0.017, 0.013, 0.012), vec3<f32>(0.120, 0.078, 0.050), smoothstep(0.1, 0.75, worn + (medium - 0.5) * 0.5));
    let thread = mix(vec3<f32>(0.018, 0.095, 0.115), vec3<f32>(0.56, 0.49, 0.41), smoothstep(0.35, 0.85, worn + (medium - 0.5) * 0.5));
    var color = mix(ground, thread, ink * (0.8 + 0.4 * fine));
    color = mix(color, vec3<f32>(0.010, 0.009, 0.010), lines * 0.85);
    // Wear along the threads, and the weave itself.
    let pulled = smoothstep(0.64, 0.78, sheet(s.at / vec2<f32>(0.30, 5.0), 4.0) * 0.6 + sheet(s.at / vec2<f32>(4.0, 0.35), 7.0) * 0.5);
    color = mix(color, vec3<f32>(0.24, 0.19, 0.14), pulled * 0.35);
    let weave = sin(s.at * 2.0 * PI / 0.035);
    color *= (0.62 + 0.76 * fine) * (1.0 + 0.16 * weave.x * weave.y * s.close);
    return Surface(color, dent(s.normal, blotch_slope(s.p + 1.3, 0.10), 0.006 * s.close), vec3<f32>(0.0), 8.0, NO_GLOW);
}

// 1 if a mosaic tile has fallen off. `offset` picks a neighbour of the tile under the spot.
fn tile_missing(s: Spot, here: Tile, size: f32, offset: vec2<f32>) -> f32 {
    let to_middle = offset * size - here.from_center;
    let middle = s.p + s.u * to_middle.x + s.v * to_middle.y;
    let level = blotches(middle + 2.0, vec3<f32>(6.0)) * 0.72 + hash(here.cell + offset + 5.0) * 0.20;
    return step(0.475, level);
}

// Little tiles falling off a wall, with ribs in the mortar behind.
fn mosaic(s: Spot) -> Surface {
    let size = 0.25;
    let here = tile(s.at, size);
    let gone = tile_missing(s, here, size, vec2<f32>(0.0));
    let seed = hash(here.cell + 71.0);
    let medium = blotches(s.p + 3.7, vec3<f32>(1.2));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.16)), s.close);

    // The tile, with uneven sides.
    let edge = here.edge + (fine - 0.5) * 0.010;
    let joint = 1.0 - smoothstep(0.006, 0.012 + s.pixel, edge);
    var face = vec3<f32>(0.60, 0.51, 0.325) * (0.84 + 0.24 * seed) * (0.85 + 0.3 * fine);
    face *= 1.0 - 0.7 * pits(s.at, 0.06, 0.12, s.pixel) * s.close;
    face = mix(face, vec3<f32>(0.23, 0.20, 0.135), joint);
    let face_slope = sign(here.from_center) * step(abs(here.from_center.yx), abs(here.from_center.xy)) * smoothstep(0.022, 0.006, edge) * 0.5;

    // Ribbed mortar, crumbling in places, with deeper holes.
    let rib = sin(s.at.x * 2.0 * PI / 0.05);
    let rib_slope = cos(s.at.x * 2.0 * PI / 0.05);
    let crumbled = smoothstep(0.50, 0.60, blotches(s.p + 6.0, vec3<f32>(1.9)));
    let ribs = s.close * (1.0 - crumbled) * step(0.012, here.edge);
    let crumbs = blotches(s.p + 8.0, vec3<f32>(0.40));
    var back = vec3<f32>(0.40, 0.365, 0.285) * (0.55 + 0.9 * mix(0.5, crumbs, 0.4 + 0.6 * crumbled)) * (1.0 + 0.40 * rib * ribs);
    let hole_seed = hash(floor(here.cell * 0.5) + 33.0);
    let hole = step(0.86, hole_seed);
    back = mix(back, vec3<f32>(0.085, 0.10, 0.135) * (1.0 + 0.45 * rib * ribs), hole);
    // Shadows of the tiles above and beside.
    let deep = mix(0.055, 0.10, hole);
    let above = 1.0 - tile_missing(s, here, size, vec2<f32>(0.0, 1.0));
    let beside = 1.0 - tile_missing(s, here, size, vec2<f32>(-1.0, 0.0));
    let from_top = size * 0.5 - here.from_center.y;
    let from_side = here.from_center.x + size * 0.5;
    let shade = max(above * (1.0 - smoothstep(deep, deep + 0.012, from_top)), beside * (1.0 - smoothstep(deep * 0.55, deep * 0.55 + 0.012, from_side)));
    back *= 1.0 - 0.82 * shade;

    let slope = mix(face_slope, vec2<f32>(rib_slope * 0.55 * ribs, 0.0), gone);
    var bent = tilt(s, s.normal, slope);
    bent = dent(bent, blotch_slope(s.p + 8.0, 0.40), 0.10 * gone * (0.3 + 0.7 * crumbled));
    let color = mix(face, back, gone) * (0.85 + 0.3 * medium);
    return Surface(color, bent, vec3<f32>(0.03 * (1.0 - gone)), 14.0, NO_GLOW);
}

// Height of the ovals on a tread plate, in groups of five that alternate in direction.
fn treads(at: vec2<f32>) -> f32 {
    // Diagonal, and still repeating every 3 m.
    let size = 3.0 / (3.0 * sqrt(2.0));
    let q = vec2<f32>(at.x + at.y, at.y - at.x) / sqrt(2.0);
    let here = tile(q, size);
    let odd = abs(here.cell.x + here.cell.y) % 2.0;
    let part = select(here.from_center, here.from_center.yx, odd > 0.5) / size;
    let i = clamp(round(part.y / 0.165), -2.0, 2.0);
    let oval = vec2<f32>(part.x / 0.43, (part.y - i * 0.165) / 0.062);
    return sqrt(max(1.0 - dot(oval, oval), 0.0));
}

// Steel floor plate.
fn tread_plate(s: Spot) -> Surface {
    let step_size = 0.006;
    let height = treads(s.at);
    let slope = vec2<f32>(treads(s.at + vec2<f32>(step_size, 0.0)), treads(s.at + vec2<f32>(0.0, step_size))) - height;
    let medium = blotches(s.p + 3.7, vec3<f32>(1.3));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.16)), s.close);
    let raised = smoothstep(0.0, 0.25, height);
    // Feet keep the tops bright, and dirt stays between them.
    let clean = mix(0.12 + 0.35 * medium, 0.95, raised) * (0.65 + 0.7 * fine);
    let foot = 1.0 - 0.6 * raised * (1.0 - smoothstep(0.1, 0.5, height));
    let bent = dent(tilt(s, s.normal, clamp(slope / step_size * 0.040, vec2<f32>(-1.2), vec2<f32>(1.2))), blotch_slope(s.p + 1.3, 0.16), 0.010 * s.close);
    let color = vec3<f32>(0.075, 0.076, 0.078) * (0.5 + clean) * foot;
    return Surface(color, bent, vec3<f32>(0.50, 0.51, 0.52) * clean * foot, 26.0, NO_GLOW);
}

// Many coats of green and grey, scraped down again and again.
fn scraped_paint(s: Spot) -> Surface {
    let big = blotches(s.p + 3.0, vec3<f32>(6.0));
    let medium = blotches(s.p + 3.7, vec3<f32>(1.5));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.14)), s.close);
    // Long strokes of the scraper, up and across.
    let up = sheet(s.at / vec2<f32>(1.5, 9.0), 1.0) * 0.6 + sheet(s.at / vec2<f32>(0.35, 7.0), 2.0) * 0.4;
    let across = sheet(s.at / vec2<f32>(9.0, 1.7), 3.0) * 0.6 + sheet(s.at / vec2<f32>(6.0, 0.3), 4.0) * 0.4;
    let grit = (fine - 0.5) * 0.30;
    var color = mix(vec3<f32>(0.090, 0.125, 0.092), vec3<f32>(0.155, 0.175, 0.125), smoothstep(0.35, 0.65, up));
    color = mix(color, vec3<f32>(0.075, 0.125, 0.125), smoothstep(0.50, 0.60, across + grit * 0.4) * 0.6);
    color = mix(color, vec3<f32>(0.026, 0.040, 0.033), smoothstep(0.52, 0.58, medium * 0.45 + across * 0.55 + grit) * 0.85);
    color = mix(color, vec3<f32>(0.255, 0.290, 0.200), smoothstep(0.565, 0.60, up * 0.75 + medium * 0.25 + grit * 0.6) * 0.75);
    color = mix(color, vec3<f32>(0.190, 0.062, 0.022), smoothstep(0.56, 0.66, big * 0.40 + up * 0.35 + fine * 0.25) * 0.75);
    // One pale stripe on every side.
    let from_stripe = abs(fract(s.at.x / 3.0) - 0.66) * 3.0;
    let stripe = 0.62 - from_stripe * 0.75 + (medium - 0.5) * 0.35 + (up - 0.5) * 0.7 + grit * 1.6;
    let stripe_coat = coat(stripe, stripe + (blotch_slope(s.p + 1.3, 0.14) * 0.01).z, 0.44, 0.03);
    color = mix(color * (1.0 - 0.3 * stripe_coat.shadow), vec3<f32>(0.47, 0.53, 0.265) * (0.8 + 0.4 * fine), stripe_coat.on * 0.92);
    // Thin scratches.
    let scratch = max(line(from_stripe - 0.62, 0.008, s.pixel), line(fract(s.at.y / 1.5) - 0.3 + 0.01 * medium, 0.006, s.pixel) * step(0.5, big));
    color = mix(color, vec3<f32>(0.36, 0.36, 0.25), scratch * 0.6 * smoothstep(0.35, 0.6, fine + medium - 0.5));
    let slope = blotch_slope(s.p + 1.3, 0.14) * 0.010 * s.close + blotch_slope(s.p + 3.7, 1.5) * 0.02;
    return Surface(color * (0.85 + 0.3 * fine), dent(s.normal, slope, 1.0), vec3<f32>(0.03), 16.0, NO_GLOW);
}

// Thin plaster coming off in sheets, with older colours below.
fn peeling_plaster(s: Spot) -> Surface {
    let big = blotches(s.p, vec3<f32>(6.0));
    let medium = blotches(s.p + 3.7, vec3<f32>(1.4));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.18)), s.close);
    let brushed = sheet(s.at / vec2<f32>(0.5, 4.0), 2.0);
    var color = vec3<f32>(0.60, 0.425, 0.29) * (0.78 + 0.3 * brushed + 0.14 * fine);
    // Stretched upwards, as it tears along the wall.
    let q = s.p * vec3<f32>(1.0, 1.0, 0.6);
    let lift = s.v * 0.022;
    let older = coat(ragged(q + 11.0, 3.4, s.close), ragged(q + 11.0 + lift, 3.4, s.close), 0.515, 0.006);
    color = mix(color * (1.0 - 0.35 * older.shadow), vec3<f32>(0.68, 0.62, 0.47) * (0.9 + 0.2 * medium), older.on);
    let newer = coat(ragged(q, 5.0, s.close), ragged(q + lift, 5.0, s.close), 0.475, 0.006);
    let white = mix(vec3<f32>(0.62, 0.52, 0.47), vec3<f32>(0.66, 0.65, 0.61), smoothstep(0.35, 0.6, big)) * (0.88 + 0.16 * brushed + 0.10 * fine);
    color = mix(color * (1.0 - 0.45 * newer.shadow), white, newer.on);
    color *= 1.0 + 0.12 * max(newer.edge, older.edge * (1.0 - newer.on));
    // A few holes down to something brown.
    let hole = smoothstep(0.735, 0.75, ragged(s.p + 17.0, 1.6, s.close));
    color = mix(color, vec3<f32>(0.16, 0.10, 0.045), hole);
    let slope = blotch_slope(s.p + 1.3, 0.18) * 0.006 * s.close + blotch_slope(s.p + 3.7, 1.4) * 0.018;
    return Surface(color, dent(s.normal, slope, 1.0), vec3<f32>(0.0), 8.0, NO_GLOW);
}

// A white wall that has been damp for years.
fn mould(s: Spot) -> Surface {
    let big = blotches(s.p + 5.0, vec3<f32>(6.0));
    let medium = blotches(s.p + 3.7, vec3<f32>(1.3));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.15)), s.close);
    // Many thin drips of different lengths.
    let run = sheet(s.at / vec2<f32>(0.9, 9.0), 1.0) * 0.35 + sheet(s.at / vec2<f32>(0.30, 3.0), 2.0) * 0.35
        + mix(0.5, sheet(s.at / vec2<f32>(0.11, 1.6), 3.0), s.close) * 0.30;
    // Darker further down.
    let down = 0.62 - s.p.z * 0.20;
    let black = down * 0.55 + big * 0.45 + (run - 0.5) * 1.5 + (medium - 0.5) * 0.45 + (fine - 0.5) * 0.45;
    var color = vec3<f32>(0.68, 0.68, 0.58) * (0.85 + 0.25 * fine);
    color = mix(color, vec3<f32>(0.27, 0.25, 0.21), smoothstep(0.34, 0.54, black) * 0.9);
    color = mix(color, vec3<f32>(0.030, 0.027, 0.025), smoothstep(0.48, 0.76, black));
    // Algae where the water runs.
    let from_water = abs(fract(s.at.x / 3.0) - 0.62) * 3.0;
    let algae = smoothstep(0.35, 0.75, 0.85 - from_water * 1.3 + (run - 0.5) * 1.6 + (medium - 0.5) * 0.6);
    let green = mix(vec3<f32>(0.27, 0.31, 0.075), vec3<f32>(0.085, 0.092, 0.012), smoothstep(0.35, 0.65, black));
    color = mix(color, green * (0.7 + 0.6 * fine), algae * 0.85);
    // Flakes that came off leave clean white.
    let bare = smoothstep(0.665, 0.685, ragged(s.p + 13.0, 1.5, s.close));
    color = mix(color, vec3<f32>(0.74, 0.74, 0.70), bare * 0.9);
    let slope = blotch_slope(s.p + 1.3, 0.15) * 0.008 * s.close + blotch_slope(s.p + 3.7, 1.3) * 0.02;
    return Surface(color, dent(s.normal, slope, 1.0), vec3<f32>(0.03) * algae, 24.0, NO_GLOW);
}

// Thick red paint that cracked, on top of pitted iron.
fn cracked_paint(s: Spot) -> Surface {
    let medium = blotches(s.p + 3.7, vec3<f32>(1.5));
    let fine = blotches(s.p + 1.3, vec3<f32>(0.13));
    let grit = mix(0.5, fine, s.close);
    var iron = mix(vec3<f32>(0.060, 0.030, 0.017), vec3<f32>(0.170, 0.068, 0.022), smoothstep(0.35, 0.7, medium));
    iron = mix(iron, vec3<f32>(0.095, 0.088, 0.080), smoothstep(0.55, 0.7, blotches(s.p + 6.0, vec3<f32>(2.2))) * 0.7);
    iron *= 0.25 + 1.5 * grit;

    let piece = shards(s.at / 0.135 + (medium - 0.5) * 0.8);
    // Whole pieces come off, so the outline follows the cracks.
    let level = ragged(s.p, 4.2, s.close) + (piece.y - 0.5) * 0.05;
    let above = ragged(s.p + s.v * 0.028, 4.2, s.close) + (piece.y - 0.5) * 0.05;
    let paint = coat(level, above, 0.485, 0.007);
    let crack = line(piece.x, 0.045, s.pixel / 0.135) * (0.60 + 0.40 * smoothstep(0.62, 0.50, level));
    var red = vec3<f32>(0.56, 0.036, 0.028) * (0.85 + 0.25 * piece.z) * (0.88 + 0.24 * grit);
    red = mix(red, vec3<f32>(0.42, 0.085, 0.022), smoothstep(0.56, 0.72, medium) * 0.6);
    red *= 1.0 - 0.80 * crack;
    red *= 1.0 - 0.35 * paint.edge;
    let color = mix(iron * (1.0 - 0.7 * paint.shadow), red, paint.on);

    let gritty = blotch_slope(s.p + 1.3, 0.13) * mix(0.030, 0.003, paint.on) * s.close;
    let curled = blotch_slope(s.p, 4.2) * 0.15 * paint.edge;
    let slope = gritty + curled + blotch_slope(s.p + 3.7, 1.5) * 0.02;
    return Surface(color, dent(s.normal, slope, 1.0), vec3<f32>(0.05 * paint.on), 26.0, NO_GLOW);
}

// White tiles in a station nobody cleans, with a green row.
fn station_tiles(s: Spot) -> Surface {
    let size = 0.5;
    let here = tile(s.at, size);
    let seed = hash(here.cell + 41.0);
    let medium = blotches(s.p + 3.7, vec3<f32>(1.3));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.15)), s.close);
    // One row in six.
    let green = 1.0 - step(0.5, abs(here.cell.y - 6.0 * floor(here.cell.y / 6.0) - 1.0));
    var color = mix(vec3<f32>(0.70, 0.66, 0.54), vec3<f32>(0.008, 0.140, 0.062), green) * (0.86 + 0.18 * seed);
    color *= 0.90 + 0.16 * medium;
    let dirt = vec3<f32>(0.115, 0.078, 0.030);
    // It runs down out of the joints.
    let below_joint = size * 0.5 - here.from_center.y;
    let run = sheet(s.at / vec2<f32>(0.22, 6.0), 2.0);
    let zone = smoothstep(0.47, 0.70, blotches(s.p + 9.0, vec3<f32>(4.5)));
    let streak = smoothstep(0.44, 0.78, run + zone * 0.22 - below_joint * 0.10) * (0.25 + 0.75 * zone);
    // Brown where it is thin, dark where it is thick.
    color = mix(color, color * dirt * 4.0, streak * 0.65);
    color = mix(color, dirt, streak * streak * 0.5);
    let film = zone * smoothstep(0.35, 0.7, medium) * 0.35;
    color = mix(color, dirt * 2.2, film);
    let smear = smoothstep(0.12, 0.0, here.edge) * smoothstep(0.4, 0.7, medium) * 0.45;
    color = mix(color, dirt * 1.5, smear);
    // Dark joints, wider where they are rotten.
    let width = 0.010 + 0.014 * zone * medium;
    let joint = 1.0 - smoothstep(width, width + 0.006 + s.pixel, here.edge + (fine - 0.5) * 0.008);
    color = mix(color, vec3<f32>(0.022, 0.020, 0.013), joint);
    // A few knocked out bits.
    let broken = step(0.93, seed) * (1.0 - smoothstep(0.052, 0.062, length(here.from_center - 0.08) + (fine - 0.5) * 0.09));
    color = mix(color, vec3<f32>(0.20, 0.115, 0.055) * (0.3 + 1.2 * fine), broken);
    let side = step(abs(here.from_center.yx), abs(here.from_center));
    let slope = sign(here.from_center) * side * smoothstep(0.035, 0.010, here.edge) * 0.45 + (vec2<f32>(seed, fract(seed * 7.0)) - 0.5) * 0.05;
    let shine = 0.16 * (1.0 - joint) * (1.0 - broken) * (1.0 - 0.8 * streak);
    return Surface(color, tilt(s, s.normal, slope), vec3<f32>(shine), 85.0, NO_GLOW);
}

// A sheet of steel left to rust evenly.
fn rust_sheet(s: Spot) -> Surface {
    let big = blotches(s.p + 2.0, vec3<f32>(7.0));
    let medium = blotches(s.p + 3.7, vec3<f32>(1.8));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.14)), s.close);
    let run = sheet(s.at / vec2<f32>(1.6, 11.0), 1.0);
    let thin = sheet(s.at / vec2<f32>(0.35, 5.0), 2.0);
    let level = run * 0.45 + medium * 0.30 + thin * 0.25;
    var color = mix(vec3<f32>(0.080, 0.036, 0.018), vec3<f32>(0.330, 0.095, 0.035), smoothstep(0.40, 0.60, level));
    color = mix(color, vec3<f32>(0.44, 0.215, 0.120), smoothstep(0.53, 0.70, level + (fine - 0.5) * 0.12) * 0.6);
    color = mix(color, vec3<f32>(0.125, 0.092, 0.110), smoothstep(0.53, 0.70, big) * 0.75);
    color *= 0.84 + 0.32 * fine;
    // Dark specks and pale scuffs.
    color *= 1.0 - 0.55 * smoothstep(0.66, 0.74, fine * 0.6 + thin * 0.4) * s.close;
    color = mix(color, vec3<f32>(0.40, 0.29, 0.21), smoothstep(0.62, 0.72, ragged(s.p + 21.0, 0.8, s.close)) * 0.25);
    let slope = blotch_slope(s.p + 1.3, 0.14) * 0.004 * s.close + blotch_slope(s.p + 3.7, 1.8) * 0.025;
    return Surface(color, dent(s.normal, slope, 1.0), vec3<f32>(0.10, 0.075, 0.065), 11.0, NO_GLOW);
}

// Uneven strips: x: distance to the closest joint, y: number of the joint, z: number of the strip.
fn strips(x: f32, size: f32, seed: f32) -> vec3<f32> {
    let i = floor(x / size);
    let part = x - i * size;
    // Most are split in two.
    let split = size * (0.28 + 0.44 * hash(vec2<f32>(i, seed)));
    let whole = step(0.72, hash(vec2<f32>(i, seed + 9.0)));
    var out = vec3<f32>(part, i, i);
    if size - part < out.x {
        out = vec3<f32>(size - part, i + 1.0, i);
    }
    if whole < 0.5 {
        out.z += 0.5 * step(split, part);
        if abs(part - split) < out.x {
            out = vec3<f32>(abs(part - split), i + 0.5, out.z);
        }
    }
    return out;
}

// Polished metal in uneven strips, wearing off the mortar it was set in.
fn metal_strips(s: Spot) -> Surface {
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.16)), s.close);
    let medium = blotches(s.p + 3.7, vec3<f32>(0.9));
    let across = strips(s.at.x, 0.375, 3.0);
    let up = strips(s.at.y, 0.5, 5.0);
    // Some joints are hairlines and others wide open, more so on the uprights.
    let open = pow(hash(vec2<f32>(across.y, 17.0)), 3.0) * 0.075 * smoothstep(0.3, 0.5, sheet(vec2<f32>(across.y * 0.37, s.at.y / 3.0), 1.0));
    let bite = (medium - 0.5) * 0.050 + (fine - 0.5) * 0.035;
    let gone = smoothstep(0.56, 0.66, ragged(s.p + 4.0, 2.4, s.close)) * 0.09;
    let edge_x = across.x - 0.008 - open - max(bite, -0.002) - gone;
    let edge_y = up.x - 0.007 - 0.02 * pow(hash(vec2<f32>(up.y, 29.0)), 4.0) - max(bite, -0.002) * 0.8 - gone;
    // Rounded corners.
    let corner = vec2<f32>(0.035) - vec2<f32>(edge_x, edge_y);
    let edge = 0.035 - length(max(corner, vec2<f32>(0.0))) - min(max(corner.x, corner.y), 0.0);
    let metal = smoothstep(-0.002, 0.003 + s.pixel, edge);

    let seed = hash(vec2<f32>(across.z * 2.0, up.z * 2.0) + 3.0);
    let brushed = sheet(s.at / vec2<f32>(0.10, 2.2), seed * 9.0);
    let scratch = smoothstep(0.66, 0.72, sheet(turned(s.at, seed * 2.0) / vec2<f32>(0.10, 1.8), 6.0)) * s.close;
    let bright = 0.62 + 0.30 * seed + 0.40 * (brushed - 0.5) * s.close - 0.25 * scratch;
    let mortar = vec3<f32>(0.21, 0.19, 0.135) * (0.35 + 1.3 * fine);
    // Dark right next to the metal.
    let shadow = smoothstep(-0.030, 0.0, edge);
    let color = mix(mortar * (1.0 - 0.88 * shadow), vec3<f32>(0.16, 0.162, 0.165) * bright, metal);
    let from_side = sign(fract(s.at.x / 0.375) - 0.5);
    let lip = smoothstep(0.014, 0.0, edge) * metal * 0.5;
    var bent = tilt(s, s.normal, vec2<f32>(from_side * lip + (brushed - 0.5) * 0.10 * s.close, (seed - 0.5) * 0.14));
    bent = dent(bent, blotch_slope(s.p + 1.3, 0.16), 0.035 * (1.0 - metal) * s.close);
    return Surface(color, bent, vec3<f32>(0.80, 0.81, 0.82) * bright * metal, 34.0, NO_GLOW);
}

// How strongly the top layer of pink plaster holds on: bigger and rounder than `ragged`.
fn round_sheet(q: vec3<f32>) -> f32 {
    return blotches(q, vec3<f32>(6.2)) * 0.74 + blotches(q + 3.7, vec3<f32>(1.1)) * 0.26;
}

// Pink plaster over pink plaster, each layer with its own edge.
fn pink_plaster(s: Spot) -> Surface {
    let big = blotches(s.p + 7.0, vec3<f32>(6.5));
    let medium = blotches(s.p + 3.7, vec3<f32>(1.4));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.20)), s.close);
    let lift = s.v * 0.03;
    // Bare wall at the bottom of it all.
    var color = vec3<f32>(0.28, 0.20, 0.27) * (0.45 + 1.1 * fine) * (0.8 + 0.4 * medium);
    color *= 1.0 - 0.6 * pits(s.at, 0.10, 0.5, s.pixel) * s.close;
    let first = coat(ragged(s.p + 19.0, 3.6, s.close), ragged(s.p + 19.0 + lift, 3.6, s.close), 0.445, 0.007);
    let peach = mix(vec3<f32>(0.80, 0.50, 0.38), vec3<f32>(0.70, 0.36, 0.32), smoothstep(0.45, 0.75, medium)) * (0.86 + 0.28 * fine);
    color = mix(color * (1.0 - 0.45 * first.shadow), peach, first.on);
    let stain = smoothstep(0.62, 0.72, ragged(s.p + 31.0, 1.5, s.close)) * first.on;
    color = mix(color, vec3<f32>(0.60, 0.25, 0.12), stain * 0.55);
    // Bigger and rounder sheets on top.
    let q = s.p + 2.0;
    let last = coat(round_sheet(q), round_sheet(q + lift), 0.505, 0.004);
    let rose = mix(vec3<f32>(0.47, 0.085, 0.145), vec3<f32>(0.52, 0.19, 0.31), smoothstep(0.40, 0.62, big)) * (0.84 + 0.2 * fine + 0.14 * medium);
    color = mix(color * (1.0 - 0.45 * last.shadow), rose, last.on);
    // The broken edge shows how thick it is.
    color = mix(color, vec3<f32>(0.50, 0.40, 0.42), last.edge * 0.25 + first.edge * 0.2 * (1.0 - last.on));
    let rough = blotch_slope(s.p + 1.3, 0.20) * mix(0.014, 0.006, last.on) * s.close;
    let slope = rough + blotch_slope(s.p + 3.7, 1.4) * 0.03 + blotch_slope(q, 6.2) * 0.25 * last.edge;
    return Surface(color, dent(s.normal, slope, 1.0), vec3<f32>(0.0), 8.0, NO_GLOW);
}

// The surface of the materials in this file. Called by `material_surface`.
fn wall_surface(material: i32, s: Spot) -> Surface {
    switch material {
        case CONCRETE: { return concrete(s); }
        case GLASS_BLOCKS: { return glass_blocks(s); }
        case PLANKS: { return planks(s); }
        case SCRIBBLED_DOOR: { return scribbled_door(s); }
        case MOSS: { return moss(s); }
        case RUG: { return rug(s); }
        case MOSAIC: { return mosaic(s); }
        case TREAD_PLATE: { return tread_plate(s); }
        case SCRAPED_PAINT: { return scraped_paint(s); }
        case PEELING_PLASTER: { return peeling_plaster(s); }
        case MOULD: { return mould(s); }
        case CRACKED_PAINT: { return cracked_paint(s); }
        case STATION_TILES: { return station_tiles(s); }
        case RUST_SHEET: { return rust_sheet(s); }
        case METAL_STRIPS: { return metal_strips(s); }
        default: { return pink_plaster(s); }
    }
}
