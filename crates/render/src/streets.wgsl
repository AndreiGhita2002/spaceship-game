// What the walls and floors of streets are made of. One of these for each section, see street_surfaces.rs, whose numbers must
// match. They are apart from materials.wgsl, and share their noise, because in Chrome everything that a shader could draw
// makes every pixel slower. Nothing here is red, amber or green, like the lights of doors.

const PANELS: i32 = 0;
const PRESSED: i32 = 1;
const PLATED: i32 = 2;
const PAINTED: i32 = 3;
const LAPPED: i32 = 4;
const RIBBED: i32 = 5;

// What parts of doors are made of. Must match `Finish` in passages.rs.
const PLAIN_PART: i32 = 0;
const CHIPPED: i32 = 1;
const BRUSHED: i32 = 2;
const ROUGH: i32 = 3;
const TURNED: i32 = 4;
const WINDOW: i32 = 5;

// Rectangles in rows, where every other row can be shifted.
struct Laid {
    cell: vec2<f32>,
    // From its middle, in metres
    at: vec2<f32>,
    // Metres to its sides, and to the closest of them
    sides: vec2<f32>,
    edge: f32,
}

fn laid(q: vec2<f32>, size: vec2<f32>, shift: f32) -> Laid {
    let row = floor(q.y / size.y);
    let moved = vec2<f32>(q.x + shift * size.x * (row - 2.0 * floor(row * 0.5)), q.y);
    let cell = floor(moved / size);
    let at = moved - (cell + 0.5) * size;
    let sides = size * 0.5 - abs(at);
    return Laid(cell, at, sides, min(sides.x, sides.y));
}

// 1 in the gap between two of them. No thinner than a pixel, but fainter.
fn gap(edge: f32, width: f32, pixel: f32) -> f32 {
    let wide = max(width, pixel * 0.6);
    return width / wide * (1.0 - smoothstep(wide * 0.5, wide * 1.3, edge));
}

// 1 in a round spot.
fn dot_at(off: vec2<f32>, size: f32, pixel: f32) -> f32 {
    return 1.0 - smoothstep(size, size + max(pixel, 0.006), length(off));
}

// `s.at` is along the floor or the wall, and then up from the floor.
fn street_surface(look: i32, is_floor: bool, s: Spot) -> Surface {
    let big = blotches(s.p, vec3<f32>(7.0));
    let medium = blotches(s.p + 3.7, vec3<f32>(1.7));
    let fine = mix(0.5, blotches(s.p + 1.3, vec3<f32>(0.24)), s.close);
    let uneven = (0.72 + 0.56 * big) * (0.84 + 0.32 * fine);
    var color = vec3<f32>(0.095);
    var shine = 0.0;
    var slope = vec2<f32>(0.0);
    // Where the top layer has come off.
    let worn = medium * 0.55 + big * 0.25 + fine * 0.2;

    if look == PANELS {
        // Large and smooth, with a bolt in each corner.
        let plate = laid(s.at, select(vec2<f32>(1.8, 2.5), vec2<f32>(2.0, 1.0), is_floor), 0.5);
        let strokes = sheet(s.at / vec2<f32>(5.0, 0.3), 2.0);
        color = vec3<f32>(0.104, 0.110, 0.117) * uneven * (0.9 + 0.2 * hash(plate.cell + 5.0)) * (0.85 + 0.3 * strokes);
        shine = 0.16 + 0.16 * strokes;
        let bolt = dot_at(plate.sides - 0.1, 0.02, s.pixel) * s.close;
        let inset = gap(abs(s.at.y - 0.3), 0.012, s.pixel) * select(1.0, 0.0, is_floor);
        let scuff = smoothstep(0.58, 0.7, worn) * select(0.3, 0.6, is_floor);
        color = mix(color, vec3<f32>(0.066, 0.068, 0.070) * (0.6 + 0.8 * fine), scuff);
        color *= (1.0 - 0.65 * max(gap(plate.edge, 0.016, s.pixel), inset)) * (1.0 - 0.45 * bolt);
    } else if look == PRESSED {
        // Dark sheets with a raised square in each field, and floors with round holes.
        let field = laid(s.at, vec2<f32>(select(0.42, 1.2, is_floor)), 0.0);
        color = vec3<f32>(0.061, 0.067, 0.074) * uneven * (0.9 + 0.2 * hash(field.cell + 17.0));
        shine = 0.16;
        if is_floor {
            let hole = laid(s.at, vec2<f32>(0.1), 0.5);
            let inside = smoothstep(0.07, 0.07 + max(s.pixel, 0.006), field.edge);
            color *= 1.0 - inside * mix(0.12, 0.5 * dot_at(hole.at, 0.022, s.pixel), s.close);
        } else {
            // Light from above falls on its upper side.
            let rim = smoothstep(0.05, 0.062, field.edge) * (1.0 - smoothstep(0.075, 0.09, field.edge));
            let upright = select(0.0, sign(field.at.y), field.sides.y < field.sides.x);
            color *= 1.0 + rim * (0.55 * upright - 0.12);
            color *= 1.0 + 0.12 * smoothstep(0.075, 0.09, field.edge);
        }
        let scuff = smoothstep(0.57, 0.68, worn);
        color = mix(color, vec3<f32>(0.115, 0.12, 0.125) * (0.6 + 0.8 * fine), scuff * 0.22);
        color *= 1.0 - 0.6 * gap(field.edge, 0.011, s.pixel);
    } else if look == PLATED {
        let plate = laid(s.at, select(vec2<f32>(1.2, 2.5), vec2<f32>(1.6, 0.8), is_floor), 0.5);
        let seam = gap(plate.edge, 0.014, s.pixel);
        color = vec3<f32>(0.068, 0.074, 0.083) * uneven * (0.85 + 0.3 * hash(plate.cell + 11.0));
        shine = 0.14 + 0.2 * fine;
        if is_floor {
            // Raised strokes, which alternate in direction.
            let one = laid(s.at, vec2<f32>(0.1), 0.0);
            let odd = abs(one.cell.x + one.cell.y) % 2.0;
            let turned = vec2<f32>(one.at.x + one.at.y, one.at.x - one.at.y) * 0.707;
            let stroke = abs(select(turned, turned.yx, odd > 0.5)) / vec2<f32>(0.045, 0.014);
            let raised = (1.0 - smoothstep(0.7, 1.3, max(stroke.x, stroke.y))) * s.close;
            color *= 0.86 + 0.5 * raised;
            shine += 0.25 * raised;
        } else {
            let along = (fract(s.at.y / 0.16) - 0.5) * 0.16;
            let rivet = dot_at(vec2<f32>(plate.sides.x - 0.06, along), 0.014, s.pixel) * s.close;
            color *= 1.0 + 0.5 * rivet;
        }
        // Rust, but dull.
        let rust = smoothstep(0.55, 0.7, worn + 0.12 * (1.0 - smoothstep(0.0, 0.15, plate.edge)));
        color = mix(color, vec3<f32>(0.062, 0.047, 0.038) * (0.6 + 0.8 * fine), rust * 0.8);
        shine *= 1.0 - rust;
        color *= 1.0 - 0.7 * seam;
    } else if look == PAINTED {
        // Two colours on walls, with a line between them.
        let high = smoothstep(0.0, max(s.pixel, 0.004), s.at.y - 0.72);
        var paint = mix(vec3<f32>(0.046, 0.062, 0.082), vec3<f32>(0.138, 0.141, 0.136), high);
        paint *= 1.0 - 0.7 * gap(abs(s.at.y - 0.72), 0.018, s.pixel);
        if is_floor {
            paint = vec3<f32>(0.072, 0.083, 0.096);
        }
        let limit = select(0.56, 0.53, is_floor);
        let bare = smoothstep(limit, limit + 0.018, worn);
        let rim = smoothstep(limit - 0.025, limit, worn) * (1.0 - bare);
        color = paint * uneven * (1.0 + 0.35 * rim);
        // Steel below it, and a seam between sheets.
        color = mix(color, vec3<f32>(0.060, 0.065, 0.070) * (0.5 + fine), bare);
        let plate = laid(s.at, vec2<f32>(1.6, 2.5), 0.0);
        color *= 1.0 - 0.6 * gap(select(plate.sides.x, plate.edge, is_floor), 0.013, s.pixel);
        shine = 0.08 + 0.2 * bare;
    } else if look == LAPPED {
        // On walls there are long strips. Each one lies over the one below it, and is welded to it.
        let strip = laid(s.at, select(vec2<f32>(2.6, 0.32), vec2<f32>(1.5, 1.5), is_floor), select(0.5, 0.0, is_floor));
        color = mix(vec3<f32>(0.066, 0.072, 0.080), vec3<f32>(0.088, 0.095, 0.104), hash(strip.cell + 29.0)) * uneven;
        shine = 0.15;
        let end = gap(strip.sides.x, 0.014, s.pixel);
        if is_floor {
            // Square plates with a frame, whose grooves go the other way in every other one.
            let other = fract((strip.cell.x + strip.cell.y) * 0.5) > 0.25;
            let groove = abs(fract(select(s.at.x, s.at.y, other) / 0.075) - 0.5) * 0.075;
            color *= 1.0 - 0.3 * s.close * smoothstep(0.02, 0.028, groove) * step(0.1, strip.edge);
            color *= 1.0 - 0.65 * max(end, gap(strip.sides.y, 0.014, s.pixel));
        } else {
            let up = strip.at.y + 0.16;
            let weld = bumps(vec2<f32>(s.at.x * 60.0, 3.0)) * s.close;
            color *= 1.0 + 0.4 * (1.0 - smoothstep(0.012, 0.03, up)) * (0.5 + weld);
            color *= 1.0 - 0.6 * smoothstep(0.275, 0.318, up);
            color *= 1.0 - 0.6 * end;
        }
        let rust = smoothstep(0.58, 0.7, worn);
        color = mix(color, vec3<f32>(0.058, 0.047, 0.040) * (0.6 + 0.8 * fine), rust * 0.7);
        shine *= 1.0 - rust;
    } else {
        if is_floor {
            // A grating over something dark, in frames.
            let frame = laid(s.at, vec2<f32>(1.2, 1.2), 0.0);
            let hole = laid(s.at, vec2<f32>(0.2, 0.06), 0.0);
            let open = smoothstep(0.008, 0.008 + max(s.pixel, 0.006), hole.edge);
            let inside = smoothstep(0.05, 0.05 + max(s.pixel, 0.006), frame.edge);
            // From far away it is as dark as it is on average.
            color = vec3<f32>(0.084, 0.089, 0.095) * uneven;
            color *= 1.0 - 0.78 * inside * mix(0.55, open, s.close);
            color *= 1.0 - 0.6 * gap(frame.edge, 0.01, s.pixel);
            shine = 0.12;
        } else {
            // Bent sheets, with a rail.
            let wave = s.at.x * 2.0 * PI / 0.2;
            slope.x = cos(wave) * 0.55 * s.close;
            color = vec3<f32>(0.088, 0.095, 0.1) * uneven * (0.86 + 0.2 * sin(wave) * s.close);
            let rail = 1.0 - smoothstep(0.045, 0.045 + max(s.pixel, 0.005), abs(s.at.y - 0.62));
            slope.x *= 1.0 - rail;
            color = mix(color, vec3<f32>(0.06, 0.064, 0.07) * uneven, rail);
            let rust = smoothstep(0.58, 0.7, worn);
            color = mix(color, vec3<f32>(0.06, 0.047, 0.039), rust * 0.7);
            shine = 0.16 * (1.0 - rust);
        }
    }
    if !is_floor {
        // Dirt from the floor.
        color *= 0.62 + 0.38 * smoothstep(0.0, 0.16 + 0.3 * medium, s.at.y);
    }
    return Surface(color, tilt(s, s.normal, slope), vec3<f32>(shine), 22.0, vec3<f32>(0.0));
}

// A part of a door. `p` is in metres from the middle of its bottom, along its own sides, so the pattern moves along with it.
fn door_surface(finish: i32, paint: vec3<f32>, p: vec3<f32>, normal: vec3<f32>, size: vec3<f32>, far: f32) -> Surface {
    let pixel = pixel_size(far);
    let close = fine_detail(pixel);
    let facing = abs(normal);
    // How far the edges of this side are.
    var sides = size * 0.5 - abs(p - vec3<f32>(0.0, 0.0, size.z * 0.5)) + facing * 9.0;
    var at = select(p.yz, p.xz, facing.y > facing.x);
    if facing.z > 0.7 {
        at = p.xy;
    }
    let is_round = finish == TURNED;
    if is_round {
        let out = length(p.xy);
        at = vec2<f32>(out, 0.0);
        sides = vec3<f32>(select(9.0, size.x * 0.5 - out, facing.z > 0.7));
    }
    let edge = min(sides.x, min(sides.y, sides.z));
    // Different for parts of different sizes.
    let q = p + size.zxy * 3.1;
    let medium = blotches(q, vec3<f32>(1.3));
    let fine = mix(0.5, blotches(q + 1.3, vec3<f32>(0.2)), close);
    let strokes = sheet(vec2<f32>(at.x / 0.3, at.y / 5.0), 4.0);
    var color = paint * (0.74 + 0.52 * medium) * (0.86 + 0.28 * fine);
    var shine = 0.1;
    if finish == WINDOW {
        // Something bright far away shows in it.
        let band = fract((at.x + at.y) * 1.7);
        let glare = smoothstep(0.25, 0.3, band) * (1.0 - smoothstep(0.5, 0.55, band));
        return Surface(paint * (0.8 + 0.5 * glare + 0.3 * fine), normal, vec3<f32>(0.5), 50.0, vec3<f32>(0.0));
    }
    if finish == BRUSHED {
        color = paint * (0.7 + 0.6 * strokes) * (0.86 + 0.28 * fine);
        color *= 1.0 + 0.4 * (1.0 - smoothstep(0.004, 0.014, edge));
        shine = 0.3;
    } else if finish == ROUGH {
        // Edges are bare where people brush against them.
        let rubbed = (1.0 - smoothstep(0.004, 0.02 + 0.03 * medium, edge)) * (0.4 + fine);
        color = mix(color, vec3<f32>(0.13, 0.135, 0.14), clamp(rubbed, 0.0, 1.0) * 0.7);
        let rust = smoothstep(0.56, 0.68, medium * 0.7 + fine * 0.3);
        color = mix(color, vec3<f32>(0.054, 0.044, 0.038), rust * 0.6);
    } else {
        // Paint that is gone at edges and in scratches.
        if is_round {
            color *= 0.8 + 0.4 * strokes;
        } else {
            let wide = min(size.z, max(size.x, size.y)) > 0.35;
            color *= 1.0 - 0.5 * gap(abs(edge - 0.055), 0.009, pixel) * select(0.0, 1.0, wide);
        }
        let level = medium * 0.5 + fine * 0.5 + 0.3 * exp(-edge * 45.0);
        let scratch = smoothstep(0.66, 0.7, sheet(vec2<f32>(at.y * 1.6 + at.x * 0.3, at.x / 9.0), 6.0)) * close;
        let bare = max(smoothstep(0.66, 0.70, level), scratch * 0.5);
        color = mix(color, vec3<f32>(0.135, 0.14, 0.145) * (0.6 + 0.8 * fine), bare * 0.85);
        shine = 0.1 + 0.25 * bare;
    }
    return Surface(color, normal, vec3<f32>(shine), 24.0, vec3<f32>(0.0));
}
