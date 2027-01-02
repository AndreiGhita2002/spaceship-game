// What the walls and floors of streets are made of. One of these for each section, see street_surfaces.rs, whose numbers must
// match. They are apart from materials.wgsl, and share their noise, because in Chrome everything that a shader could draw
// makes every pixel slower. Nothing here is red, amber or green, like the lights of doors.

const CAST: i32 = 0;
const TILED: i32 = 1;
const PLATED: i32 = 2;
const PAINTED: i32 = 3;
const BRICKS: i32 = 4;
const RIBBED: i32 = 5;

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

    if look == CAST {
        let slab = laid(s.at, select(vec2<f32>(2.4, 0.64), vec2<f32>(3.0), is_floor), 0.0);
        let batch = 0.9 + 0.2 * hash(slab.cell + 5.0);
        color = mix(vec3<f32>(0.072, 0.074, 0.073), vec3<f32>(0.118, 0.118, 0.112), medium) * uneven * batch;
        var seam = gap(slab.edge, 0.014, s.pixel);
        if !is_floor {
            // Holes from what held the mould.
            let from_hole = vec2<f32>(slab.sides.x - 0.3, abs(slab.at.y));
            seam = max(seam, dot_at(from_hole, 0.022, s.pixel));
        }
        color *= 1.0 - 0.6 * seam;
    } else if look == TILED {
        if is_floor || s.at.y < 1.0 {
            let size = select(0.2, 0.5, is_floor);
            let one = laid(s.at, vec2<f32>(size), 0.0);
            let chance = hash(one.cell + 17.0);
            let odd = abs(one.cell.x + one.cell.y) % 2.0;
            let band = !is_floor && one.cell.y > 3.5;
            color = select(vec3<f32>(0.150, 0.158, 0.158), vec3<f32>(0.050, 0.060, 0.072), band);
            if is_floor {
                color = mix(vec3<f32>(0.066, 0.071, 0.077), vec3<f32>(0.088, 0.092, 0.094), odd);
            }
            color *= uneven * (0.88 + 0.2 * chance);
            shine = 0.16;
            // More of them are missing where the wall is bad.
            let gone = step(chance, 0.25 * smoothstep(0.52, 0.7, big));
            color = mix(color, vec3<f32>(0.048, 0.046, 0.044) * (0.6 + 0.8 * fine), gone);
            shine *= 1.0 - gone;
            color *= 1.0 - 0.55 * gap(one.edge, 0.009, s.pixel);
        } else {
            color = vec3<f32>(0.098, 0.1, 0.098) * uneven;
        }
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
        color = mix(color, vec3<f32>(0.066, 0.070, 0.073) * (0.65 + 0.7 * fine), bare);
        shine = 0.1 * (1.0 - bare);
    } else if look == BRICKS {
        let brick = laid(s.at, select(vec2<f32>(0.32, 0.11), vec2<f32>(0.44, 0.22), is_floor), 0.5);
        let chance = hash(brick.cell + 29.0);
        color = mix(vec3<f32>(0.062, 0.060, 0.060), vec3<f32>(0.092, 0.088, 0.086), chance) * uneven;
        // A few are much darker.
        color *= 1.0 - 0.4 * step(0.9, hash(brick.cell + 71.0));
        let mortar = gap(brick.edge, 0.012, s.pixel);
        color = mix(color, vec3<f32>(0.045, 0.045, 0.045), mortar * 0.8);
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
