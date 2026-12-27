// Dust clouds below the flight plane. Marches a ray through 3D noise for every pixel of a small
// texture, which scene.wgsl then lays over whatever is behind the dust. Follows common.wgsl.

@group(1) @binding(0) var distances: texture_2d<f32>;
@group(1) @binding(1) var noise: texture_3d<f32>;
@group(1) @binding(2) var noise_sampler: sampler;

// Below this there is nothing left to see.
const DUST_BOTTOM: f32 = -190.0;
const STEPS: i32 = 28;
// How much a metre of the thickest dust blocks.
const THICKNESS: f32 = 0.045;

const SHADED: vec3<f32> = vec3<f32>(0.025, 0.038, 0.075);
const LIT: vec3<f32> = vec3<f32>(0.19, 0.24, 0.36);

@vertex
fn vs_dust(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    return fullscreen(index);
}

fn sample_noise(p: vec3<f32>) -> f32 {
    return textureSampleLevel(noise, noise_sampler, p, 0.0).r;
}

// 0..1. The scene moves with the player, but the clouds stay put in the megastructure.
fn density(p: vec3<f32>, detailed: bool) -> f32 {
    let world = to_world(p);
    let time = globals.params.y;
    let shape = sample_noise((world + vec3<f32>(1.6, 0.7, 0.0) * time) / vec3<f32>(330.0, 330.0, 190.0));
    var amount = shape - 0.52;
    if detailed {
        // Wisps moving a little differently from the cloud they are part of.
        let wisps = sample_noise((world + vec3<f32>(-0.6, 1.2, 0.8) * time) / vec3<f32>(71.0, 71.0, 53.0));
        amount += (wisps - 0.5) * 0.3;
    }
    let top = smoothstep(DUST_TOP, DUST_TOP - 22.0, p.z);
    if in_concrete() {
        // A thin haze everywhere, to show the rays of the sun.
        return (0.03 + 0.14 * smoothstep(0.0, 0.3, amount)) * top;
    }
    return smoothstep(0.0, 0.3, amount) * top;
}

@fragment
fn fs_dust(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(distances));
    if feed_at(clip.xy / size) != globals.feed.y {
        discard;
    }
    let camera = globals.camera.xyz;
    let end = unpack_distance(textureLoad(distances, vec2<i32>(clip.xy), 0));
    if end <= 0.0 || in_space() {
        return vec4<f32>(0.0);
    }
    let dir = pixel_ray(clip.xy / size);
    // Not skipped where the player can't see, or the edges of their view would get dark outlines.
    if dir.z > -0.05 {
        return vec4<f32>(0.0);
    }

    let enter = max((DUST_TOP - camera.z) / dir.z, 0.0);
    let leave = min((DUST_BOTTOM - camera.z) / dir.z, end);
    if leave <= enter {
        return vec4<f32>(0.0);
    }
    // Shorter steps near the top, where detail is easiest to see.
    // Uneven sampling hides the steps, but too much of it shows up as a pattern in thin haze.
    let spread = select(1.0, 0.5, in_concrete());
    let start_jitter = 0.5 + (dither(clip.xy) - 0.5) * spread;
    var light = vec3<f32>(0.0);
    var clear = 1.0;
    var previous = enter;
    for (var i = 0; i < STEPS && clear > 0.02; i++) {
        let next_t = f32(i + 1) / f32(STEPS);
        let far = (DUST_BOTTOM - camera.z) / dir.z;
        let next = min(mix(enter, far, pow(next_t, 1.4)), leave);
        let p = camera + dir * mix(previous, next, start_jitter);
        let dust = density(p, true);
        if dust > 0.0 {
            let fog = fog_amount(p);
            var color = vec3<f32>(0.0);
            if in_concrete() {
                color = vec3<f32>(0.035, 0.042, 0.055) + vec3<f32>(0.62, 0.56, 0.45) * sunshine(p, 0.5);
            } else {
            // Dust between here and the light casts a shadow.
            let shadow = density(p + SUN * 9.0, false) + density(p + SUN * 24.0, false);
            color = mix(SHADED, LIT, exp(-shadow * 2.0)) * globals.outside.x;
            for (var j = 0; j < MAX_LIGHTS; j++) {
                let lamp = globals.lamps[j];
                let dist = distance(lamp.pos_range.xyz, p);
                if dist < lamp.pos_range.w {
                    color += lamp.color.rgb * 0.7 * lamp_strength(dist, lamp.pos_range.w);
                }
            }
            }
            color = mix(color, fog_color(), fog);
            let passed = exp(-dust * THICKNESS * (next - previous));
            light += clear * (1.0 - passed) * color;
            clear *= passed;
        }
        previous = next;
        if next >= leave {
            break;
        }
    }
    // Dark colours need the precision that a square root leaves them in 8 bits.
    return vec4<f32>(sqrt(light), 1.0 - clear);
}
