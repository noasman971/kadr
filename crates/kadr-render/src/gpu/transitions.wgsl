// Combines the two sides of a transition (decision record 0154).
//
// The same functions as transition_combining/combine.rs, the reference, with
// the same names and constants, in the same order: change both together, then
// run tests/gpu_matches_cpu.rs. That file's comments explain the words used
// here (place, along, shorter side) and what each style does.
//
// The two sides are canvas-sized textures with premultiplied alpha, and their
// levels are reduced copies, made only for the styles that read them.

struct CombineSettings {
    // x: the style's number; y: progress; zw: the direction's unit step.
    style: vec4<f32>,
    // xy: the canvas in pixels; z: its shorter side; w: the blend mode.
    canvas: vec4<f32>,
};

@group(0) @binding(0) var<uniform> settings: CombineSettings;
@group(0) @binding(1) var side_sampler: sampler;
@group(0) @binding(2) var leaving_side: texture_2d<f32>;
@group(0) @binding(3) var arriving_side: texture_2d<f32>;
// A copy of the canvas below, read by the blend modes other than normal.
@group(0) @binding(4) var backdrop: texture_2d<f32>;

const PI = 3.14159265358979;
const TURN = 6.28318530717959;
const BRIGHTNESS_WEIGHTS = vec3<f32>(0.2126, 0.7152, 0.0722);
const DISC_POINTS = 12;
const LINE_POINTS = 14;
const GOLDEN_TURN = vec2<f32>(-0.7373689, 0.6754903);
const SHADOW_STRENGTH = 0.45;
const SHADOW_REACH = 0.05;
const SLAT_COUNT = 8.0;
const STRIP_COUNT = 6.0;
const GLITCH_BAND_COUNT = 22.0;
const GLITCH_STEP_COUNT = 10.0;
const CENTRE = vec2<f32>(0.5, 0.5);
const BLACK = vec4<f32>(0.0, 0.0, 0.0, 1.0);
const WHITE = vec4<f32>(1.0, 1.0, 1.0, 1.0);

// ----- Curves -----

fn soft_step(low: f32, high: f32, value: f32) -> f32 {
    let fraction = clamp((value - low) / (high - low), 0.0, 1.0);
    return fraction * fraction * (3.0 - 2.0 * fraction);
}

fn ease(progress: f32) -> f32 {
    return progress * progress * (3.0 - 2.0 * progress);
}

fn ease_strongly(progress: f32) -> f32 {
    return progress * progress * progress * (progress * (progress * 6.0 - 15.0) + 10.0);
}

fn bell(progress: f32) -> f32 {
    return max(sin(progress * PI), 0.0);
}

fn decoration(progress: f32) -> f32 {
    return soft_step(0.0, 0.14, progress) * (1.0 - soft_step(0.86, 1.0, progress));
}

// ----- Noise -----

fn hash(x: i32, y: i32, seed: i32) -> f32 {
    var bits = bitcast<u32>(x) * 0x9E3779B1u
        + bitcast<u32>(y) * 0x85EBCA77u
        + bitcast<u32>(seed) * 0xC2B2AE3Du;
    bits ^= bits >> 15u;
    bits *= 0x2C1B3C6Du;
    bits ^= bits >> 12u;
    bits *= 0x297A2D39u;
    bits ^= bits >> 15u;
    return f32(bits >> 8u) / 16777216.0;
}

fn smooth_noise(position: vec2<f32>, seed: i32) -> f32 {
    let cell = floor(position);
    let fraction = position - cell;
    let inside = fraction * fraction * (vec2<f32>(3.0) - 2.0 * fraction);
    let column = i32(cell.x);
    let row = i32(cell.y);
    let top = mix(hash(column, row, seed), hash(column + 1, row, seed), inside.x);
    let bottom = mix(hash(column, row + 1, seed), hash(column + 1, row + 1, seed), inside.x);
    return mix(top, bottom, inside.y);
}

fn clouds(position: vec2<f32>, seed: i32) -> f32 {
    let together = 0.55 * smooth_noise(position, seed)
        + 0.3 * smooth_noise(position * 2.1 + vec2<f32>(3.7, 1.3), seed + 1)
        + 0.15 * smooth_noise(position * 4.3 + vec2<f32>(7.1, 5.9), seed + 2);
    return clamp((together - 0.5) * 1.6 + 0.5, 0.0, 1.0);
}

fn ripple(position: vec2<f32>, seed: i32) -> f32 {
    return 0.8 * smooth_noise(position, seed)
        + 0.2 * smooth_noise(position * 2.3 + vec2<f32>(3.7, 1.3), seed + 1) - 0.5;
}

// ----- Colours -----

fn brightness(color: vec4<f32>) -> f32 {
    return dot(color.rgb, BRIGHTNESS_WEIGHTS);
}

fn laid_over(top: vec4<f32>, bottom: vec4<f32>, part: f32) -> vec4<f32> {
    return mix(bottom, top, part);
}

fn darkened(color: vec4<f32>, amount: f32) -> vec4<f32> {
    return vec4<f32>(color.rgb * (1.0 - amount), color.a);
}

fn lit(color: vec4<f32>, light: vec3<f32>) -> vec4<f32> {
    let with_alpha = vec4<f32>(light, max(max(light.r, light.g), light.b));
    return vec4<f32>(1.0) - (vec4<f32>(1.0) - color) * (vec4<f32>(1.0) - with_alpha);
}

// ----- Places -----

fn turned(point: vec2<f32>, cosine: f32, sine: f32) -> vec2<f32> {
    return vec2<f32>(point.x * cosine - point.y * sine, point.x * sine + point.y * cosine);
}

fn mirrored(place: vec2<f32>) -> vec2<f32> {
    let wrapped = place - 2.0 * floor(place * 0.5);
    return vec2<f32>(1.0) - abs(vec2<f32>(1.0) - wrapped);
}

fn along(place: vec2<f32>, step: vec2<f32>) -> f32 {
    return dot(place - CENTRE, step) + 0.5;
}

fn offset_from_centre(place: vec2<f32>) -> vec2<f32> {
    return (place - CENTRE) * settings.canvas.xy / settings.canvas.z;
}

// ----- The two sides -----

fn leaving_at(place: vec2<f32>, level: f32) -> vec4<f32> {
    return textureSampleLevel(leaving_side, side_sampler, place, level);
}

fn arriving_at(place: vec2<f32>, level: f32) -> vec4<f32> {
    return textureSampleLevel(arriving_side, side_sampler, place, level);
}

fn coverage(place: vec2<f32>, scale: f32) -> f32 {
    let to_edge = min(place, vec2<f32>(1.0) - place) * settings.canvas.xy * scale;
    let covered = clamp(to_edge + vec2<f32>(0.5), vec2<f32>(0.0), vec2<f32>(1.0));
    return covered.x * covered.y;
}

fn level_for(spacing: f32) -> f32 {
    return log2(max(spacing, 1.0));
}

fn leaving_blurred(place: vec2<f32>, radius: f32) -> vec4<f32> {
    let radius_in_pixels = radius * settings.canvas.z;
    let level = level_for(radius_in_pixels * 0.35);
    let reach = vec2<f32>(radius_in_pixels) / settings.canvas.xy;
    var direction = vec2<f32>(1.0, 0.0);
    var total = vec4<f32>(0.0);
    for (var index = 0; index < DISC_POINTS; index += 1) {
        let distance = sqrt((f32(index) + 0.5) / f32(DISC_POINTS));
        total += leaving_at(place + direction * reach * distance, level);
        direction = turned(direction, GOLDEN_TURN.x, GOLDEN_TURN.y);
    }
    return total / f32(DISC_POINTS);
}

fn arriving_blurred(place: vec2<f32>, radius: f32) -> vec4<f32> {
    let radius_in_pixels = radius * settings.canvas.z;
    let level = level_for(radius_in_pixels * 0.35);
    let reach = vec2<f32>(radius_in_pixels) / settings.canvas.xy;
    var direction = vec2<f32>(1.0, 0.0);
    var total = vec4<f32>(0.0);
    for (var index = 0; index < DISC_POINTS; index += 1) {
        let distance = sqrt((f32(index) + 0.5) / f32(DISC_POINTS));
        total += arriving_at(place + direction * reach * distance, level);
        direction = turned(direction, GOLDEN_TURN.x, GOLDEN_TURN.y);
    }
    return total / f32(DISC_POINTS);
}

fn dissolved(
    leaving_place: vec2<f32>,
    arriving_place: vec2<f32>,
    level: f32,
    fraction: f32,
) -> vec4<f32> {
    if (fraction <= 0.0) {
        return leaving_at(leaving_place, level);
    }
    if (fraction >= 1.0) {
        return arriving_at(arriving_place, level);
    }
    return mix(leaving_at(leaving_place, level), arriving_at(arriving_place, level), fraction);
}

// ----- Shapes: a mask between two still pictures -----

// Behind an edge going from 0 to `end`, `softness` wide on each side.
fn behind_edge(distance: f32, end: f32, softness: f32) -> f32 {
    let edge = mix(-softness, end + softness, ease(settings.style.y));
    return 1.0 - soft_step(edge - softness, edge + softness, distance);
}

fn masked(place: vec2<f32>, arrived: f32) -> vec4<f32> {
    return mix(leaving_at(place, 0.0), arriving_at(place, 0.0), arrived);
}

fn wipe(place: vec2<f32>) -> vec4<f32> {
    return masked(place, behind_edge(along(place, settings.style.zw), 1.0, 0.06));
}

fn diagonal_wipe(place: vec2<f32>) -> vec4<f32> {
    let direction = settings.style.zw;
    let step = vec2<f32>(direction.x - direction.y, direction.x + direction.y) * 0.5;
    return masked(place, behind_edge(along(place, step), 1.0, 0.05));
}

fn circle_open(place: vec2<f32>) -> vec4<f32> {
    let half = length(settings.canvas.xy * (0.5 / settings.canvas.z));
    return masked(place, behind_edge(length(offset_from_centre(place)), half, 0.02));
}

fn circle_close(place: vec2<f32>) -> vec4<f32> {
    let half = length(settings.canvas.xy * (0.5 / settings.canvas.z));
    let edge = mix(half + 0.02, -0.02, ease(settings.style.y));
    return masked(place, soft_step(edge - 0.02, edge + 0.02, length(offset_from_centre(place))));
}

fn diamond(place: vec2<f32>) -> vec4<f32> {
    let half = settings.canvas.xy * (0.5 / settings.canvas.z);
    let centred = abs(offset_from_centre(place));
    return masked(place, behind_edge(centred.x + centred.y, half.x + half.y, 0.025));
}

fn clock_wipe(place: vec2<f32>) -> vec4<f32> {
    let centred = offset_from_centre(place);
    let angle = atan2(centred.x, -centred.y);
    let clockwise = select(angle, angle + TURN, angle < 0.0);
    return masked(place, behind_edge(clockwise / TURN, 1.0, 0.012));
}

fn noise_dissolve(place: vec2<f32>) -> vec4<f32> {
    return masked(place, behind_edge(clouds(offset_from_centre(place) * 5.0, 11), 1.0, 0.12));
}

// ----- Basic and light -----

fn dip(place: vec2<f32>, middle: vec4<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    if (progress < 0.5) {
        return mix(leaving_at(place, 0.0), middle, ease(progress * 2.0));
    }
    return mix(middle, arriving_at(place, 0.0), ease(progress * 2.0 - 1.0));
}

fn white_flash(place: vec2<f32>) -> vec4<f32> {
    let peak = 0.35;
    let progress = settings.style.y;
    var color: vec4<f32>;
    var light: f32;
    if (progress < peak) {
        color = leaving_at(place, 0.0);
        light = soft_step(0.0, peak, progress);
    } else {
        color = arriving_at(place, 0.0);
        light = 1.0 - soft_step(peak, 1.0, progress);
    }
    light = light * light;
    let brightened = min(color.rgb * (1.0 + 1.6 * light), vec3<f32>(color.a));
    return mix(vec4<f32>(brightened, color.a), WHITE, light);
}

fn light_fade(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let glow = bell(progress);
    let leaving_halo = leaving_blurred(place, 0.09);
    let arriving_halo = arriving_blurred(place, 0.09);
    let fraction = ease(clamp(progress * 1.6 - 0.6 * (1.0 - brightness(arriving_halo)), 0.0, 1.0));
    let color = mix(leaving_at(place, 0.0), arriving_at(place, 0.0), fraction);
    let halo = mix(leaving_halo, arriving_halo, fraction);
    let strength = glow * (0.25 + 0.9 * soft_step(0.3, 0.85, brightness(halo) + 0.2 * glow));
    return lit(color, halo.rgb * strength * vec3<f32>(1.0, 0.97, 0.9));
}

fn film_burn(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let drift = vec2<f32>(progress * 1.4, -progress * 0.6);
    let ragged = clouds(offset_from_centre(place) * 2.4 + drift, 41) - 0.5;
    let front = mix(-0.5, 1.5, progress);
    let position = place.x + ragged * 0.6;
    let heat = decoration(progress) * (1.0 - clamp(abs(position - front) / 0.6, 0.0, 1.0));
    let flicker = 0.9 + 0.1 * hash(i32(floor(progress * 24.0)), 0, 43);
    let color = mix(
        leaving_at(place, 0.0),
        arriving_at(place, 0.0),
        soft_step(-0.12, 0.12, front - position),
    );
    let warmth = soft_step(0.0, 0.5, heat);
    let warmed = vec4<f32>(color.rgb * (1.0 - warmth * vec3<f32>(0.0, 0.3, 0.8)), color.a);
    return lit(warmed, flicker * vec3<f32>(
        warmth,
        0.88 * soft_step(0.2, 0.85, heat),
        0.68 * soft_step(0.5, 1.0, heat),
    ));
}

// ----- Blur -----

fn blur_dissolve(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let radius = 0.055 * bell(progress);
    let fraction = soft_step(0.25, 0.75, progress);
    if (fraction <= 0.0) {
        return leaving_blurred(place, radius);
    }
    if (fraction >= 1.0) {
        return arriving_blurred(place, radius);
    }
    return mix(leaving_blurred(place, radius), arriving_blurred(place, radius), fraction);
}

fn zoom_blur(place: vec2<f32>) -> vec4<f32> {
    let growth = 2.6;
    let progress = settings.style.y;
    let travelled = ease_strongly(progress);
    let leaving_zoom = pow(growth, settings.style.z * travelled);
    let arriving_zoom = pow(growth, settings.style.z * (travelled - 1.0));
    let fraction = soft_step(0.38, 0.62, progress);
    let spread = 0.42 * bell(progress);
    let centred = place - CENTRE;
    let spacing = length(centred * settings.canvas.xy) * spread / f32(LINE_POINTS);
    let level = level_for(spacing / 1.6);
    var total = vec4<f32>(0.0);
    for (var index = 0; index < LINE_POINTS; index += 1) {
        let nearer = 1.0 + spread * ((f32(index) + 0.5) / f32(LINE_POINTS) - 0.5);
        total += dissolved(
            mirrored(CENTRE + centred * (nearer / leaving_zoom)),
            mirrored(CENTRE + centred * (nearer / arriving_zoom)),
            level,
            fraction,
        );
    }
    return total / f32(LINE_POINTS);
}

fn whip_pan(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let step = settings.style.zw;
    let travelled = ease_strongly(progress);
    let speed = 16.0 * progress * progress * (1.0 - progress) * (1.0 - progress);
    let spread = 0.34 * speed;
    let way = length(step * settings.canvas.xy);
    let level = level_for(spread * way / (f32(LINE_POINTS) * 1.6));
    var total = vec4<f32>(0.0);
    for (var index = 0; index < LINE_POINTS; index += 1) {
        let shift = travelled + spread * ((f32(index) + 0.5) / f32(LINE_POINTS) - 0.5);
        let moved = place - step * shift;
        if (along(moved, step) >= 0.0) {
            total += leaving_at(mirrored(moved), level);
        } else {
            total += arriving_at(mirrored(moved + step), level);
        }
    }
    return total / f32(LINE_POINTS);
}

// ----- Movement -----

fn cover(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let step = settings.style.zw;
    let eased = ease_strongly(progress);
    let moved = place + step * (1.0 - eased);
    let arriving = arriving_at(moved, 0.0);
    let ahead = max(along(moved, step) - 1.0, 0.0);
    let shadow = SHADOW_STRENGTH * exp(-ahead / SHADOW_REACH) * soft_step(0.0, 0.12, progress) * arriving.a;
    let below = darkened(leaving_at(place, 0.0), max(shadow, 0.3 * eased));
    return laid_over(arriving, below, coverage(moved, 1.0));
}

fn reveal(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let step = settings.style.zw;
    let eased = ease_strongly(progress);
    let moved = place - step * eased;
    let leaving = leaving_at(moved, 0.0);
    let behind = max(-along(moved, step), 0.0);
    let shadow = SHADOW_STRENGTH * exp(-behind / SHADOW_REACH)
        * (1.0 - soft_step(0.88, 1.0, progress)) * leaving.a;
    let below = darkened(arriving_at(place, 0.0), max(shadow, 0.3 * (1.0 - eased)));
    return laid_over(leaving, below, coverage(moved, 1.0));
}

fn stretch(place: vec2<f32>) -> vec4<f32> {
    let longest = 7.0;
    let progress = settings.style.y;
    let step = settings.style.zw;
    let away_from_middle = abs(2.0 * progress - 1.0);
    let pull = ease(1.0 - away_from_middle);
    let length = 1.0 + (longest - 1.0) * pull * pull;
    let position = along(place, step);
    let leaving_position = position / length;
    let arriving_position = 1.0 - (1.0 - position) / length;
    return dissolved(
        place + step * (leaving_position - position),
        place + step * (arriving_position - position),
        0.0,
        soft_step(0.4, 0.6, progress),
    );
}

fn spin(place: vec2<f32>) -> vec4<f32> {
    let whole_angle = 1.9;
    let progress = settings.style.y;
    let travelled = ease_strongly(progress);
    let middle = bell(progress);
    let spread = 0.4 * middle * middle;
    let fraction = soft_step(0.42, 0.58, progress);
    let centred = offset_from_centre(place) * (1.0 / (1.0 + 0.35 * middle));
    let spacing = length(centred) * settings.canvas.z * spread / f32(LINE_POINTS);
    let level = level_for(spacing / 1.6);
    let small_turn = spread / f32(LINE_POINTS);
    let first_angle = -whole_angle * travelled - spread * 0.5 + small_turn * 0.5;
    var turned_point = turned(centred, cos(first_angle), sin(first_angle));
    let to_place = vec2<f32>(settings.canvas.z) / settings.canvas.xy;
    var total = vec4<f32>(0.0);
    for (var index = 0; index < LINE_POINTS; index += 1) {
        let arriving = turned(turned_point, cos(whole_angle), sin(whole_angle));
        total += dissolved(
            mirrored(CENTRE + turned_point * to_place),
            mirrored(CENTRE + arriving * to_place),
            level,
            fraction,
        );
        turned_point = turned(turned_point, cos(small_turn), sin(small_turn));
    }
    return total / f32(LINE_POINTS);
}

fn shrink(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let eased = ease(progress);
    let scale = max(1.0 - eased, 0.001);
    let fading = 1.0 - soft_step(0.85, 1.0, progress);
    let leaving_place = CENTRE + (place - CENTRE) * (1.0 / scale);
    let leaving = leaving_at(leaving_place, level_for(1.0 / scale));
    let half = settings.canvas.xy * (0.5 * scale / settings.canvas.z);
    let centred = offset_from_centre(place) - vec2<f32>(0.0, 0.02);
    let distance = length(max(abs(centred) - half, vec2<f32>(0.0)));
    let shadow = 0.55 * exp(-distance / 0.07) * soft_step(0.0, 0.1, progress) * fading * leaving.a;
    let behind_place = CENTRE + (place - CENTRE) * (1.0 / (1.12 - 0.12 * eased));
    let below = darkened(
        arriving_at(behind_place, 0.0),
        1.0 - (1.0 - shadow) * (1.0 - 0.4 * (1.0 - eased)),
    );
    return laid_over(leaving, below, coverage(leaving_place, scale) * fading);
}

// ----- Pieces -----

fn blinds(place: vec2<f32>) -> vec4<f32> {
    let across = select(place.x, place.y, settings.style.z > 0.5) * SLAT_COUNT;
    let slat = min(floor(across), SLAT_COUNT - 1.0);
    let inside = across - slat;
    let own_progress = clamp(settings.style.y * 1.4 - 0.4 * slat / (SLAT_COUNT - 1.0), 0.0, 1.0);
    let softness = 0.05;
    let edge = mix(-softness, 1.0 + softness, ease(own_progress));
    let arrived = 1.0 - soft_step(edge - softness, edge + softness, inside);
    let shadow = 0.5 * bell(own_progress) * exp(-abs(inside - edge) / 0.16);
    return darkened(masked(place, arrived), shadow);
}

fn split_doors(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let step = settings.style.zw;
    let eased = ease_strongly(progress);
    let from_middle = dot(place - CENTRE, step);
    let door_side = select(1.0, -1.0, from_middle < 0.0);
    let opening = eased * 0.5;
    let leaving = leaving_at(place - step * (door_side * opening), 0.0);
    let length = dot(settings.canvas.xy, step);
    let door = clamp((abs(from_middle) - opening) * length + 1.0 - 0.5 * eased, 0.0, 1.0);
    let into_gap = max(opening - abs(from_middle), 0.0);
    let shadow = SHADOW_STRENGTH * exp(-into_gap / SHADOW_REACH)
        * (1.0 - soft_step(0.8, 1.0, progress)) * leaving.a;
    let zoom = 1.1 - 0.1 * eased;
    let below = darkened(
        arriving_at(CENTRE + (place - CENTRE) * (1.0 / zoom), 0.0),
        max(shadow, 0.35 * (1.0 - eased)),
    );
    return laid_over(leaving, below, door);
}

fn slices(place: vec2<f32>) -> vec4<f32> {
    let across = place.x * STRIP_COUNT;
    let strip = min(floor(across), STRIP_COUNT - 1.0);
    let way = select(-1.0, 1.0, fract(strip * 0.5) < 0.25);
    let own_progress = clamp(settings.style.y * 1.4 - 0.4 * strip / (STRIP_COUNT - 1.0), 0.0, 1.0);
    let travelled = ease_strongly(own_progress);
    let leaving_row = place.y - way * travelled;
    let arriving_row = leaving_row + way;
    let leaving_part = clamp(
        min(leaving_row, 1.0 - leaving_row) * settings.canvas.y + 0.5,
        0.0,
        1.0,
    );
    let color = mix(
        arriving_at(vec2<f32>(place.x, arriving_row), 0.0),
        leaving_at(vec2<f32>(place.x, leaving_row), 0.0),
        leaving_part,
    );
    let to_seam = min(across - strip, 1.0 - (across - strip));
    return darkened(color, 0.35 * bell(own_progress) * exp(-to_seam / 0.06));
}

fn blink(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let openness = ease(abs(2.0 * progress - 1.0));
    let centred = (place - CENTRE) * 2.0;
    let lid = mix(-0.14, 1.95, openness) * (1.0 - 0.36 * centred.x * centred.x);
    let seen = 1.0 - soft_step(lid - 0.12, lid + 0.12, abs(centred.y));
    let radius = 0.02 * (1.0 - openness);
    var color: vec4<f32>;
    if (progress < 0.5) {
        color = leaving_blurred(place, radius);
    } else {
        color = arriving_blurred(place, radius);
    }
    return mix(BLACK, color, seen);
}

// ----- Effects -----

fn pixelate(place: vec2<f32>) -> vec4<f32> {
    let largest_square = 0.085;
    let progress = settings.style.y;
    let steps = floor(ease(1.0 - abs(2.0 * progress - 1.0)) * 10.0);
    let fraction = soft_step(0.4, 0.6, progress);
    let square = max(largest_square * steps * 0.1 * settings.canvas.z, 1.0);
    if (steps < 1.0) {
        return dissolved(place, place, 0.0, fraction);
    }
    let cell = floor((place - CENTRE) * settings.canvas.xy * (1.0 / square));
    let middle = CENTRE + ((cell + CENTRE) * square) / settings.canvas.xy;
    return dissolved(middle, middle, level_for(square * 0.7), fraction);
}

fn glitch_jump(band: i32, tick: i32, seed: i32, share: f32, reach: f32, power: f32) -> f32 {
    if (hash(band, tick, seed) < share * power) {
        return (hash(band, tick, seed + 1) - 0.5) * reach * power;
    }
    return 0.0;
}

fn glitch(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let power = bell(progress);
    let tick = i32(floor(progress * GLITCH_STEP_COUNT));
    let large_band = i32(floor(place.y * GLITCH_BAND_COUNT * 0.3 + hash(tick, 0, 5)));
    let small_band = i32(floor(place.y * GLITCH_BAND_COUNT + hash(tick, 1, 5)));
    let jump = glitch_jump(large_band, tick, 51, 0.6, 0.16, power)
        + glitch_jump(small_band, tick, 61, 0.45, 0.3, power);
    let split = 0.022 * power * (0.4 + hash(tick, 2, 5)) + jump * 0.12;
    let switch_after = soft_step(0.25, 0.75, progress);
    let left_place = mirrored(place + vec2<f32>(jump - split, 0.0));
    let middle_place = mirrored(place + vec2<f32>(jump, 0.0));
    let right_place = mirrored(place + vec2<f32>(jump + split, 0.0));
    var left: vec4<f32>;
    var middle: vec4<f32>;
    var right: vec4<f32>;
    if (hash(large_band, small_band, 71) < switch_after) {
        left = arriving_at(left_place, 0.0);
        middle = arriving_at(middle_place, 0.0);
        right = arriving_at(right_place, 0.0);
    } else {
        left = leaving_at(left_place, 0.0);
        middle = leaving_at(middle_place, 0.0);
        right = leaving_at(right_place, 0.0);
    }
    return vec4<f32>(right.r, middle.g, left.b, max(max(left.a, middle.a), right.a));
}

fn vapour_wipe(place: vec2<f32>) -> vec4<f32> {
    let softness = 0.2;
    let raggedness = 0.6;
    let progress = settings.style.y;
    let step = settings.style.zw;
    let drift = step * (-1.1 * progress);
    let mist = clouds(offset_from_centre(place) * 3.4 + drift, 23) - 0.5;
    let reach = raggedness * 0.5 + softness;
    let edge = mix(-reach, 1.0 + reach, progress);
    let position = along(place, step) + mist * raggedness;
    let arrived = 1.0 - soft_step(edge - softness, edge + softness, position);
    let color = masked(place, arrived);
    let thickness = 4.0 * arrived * (1.0 - arrived);
    let light = 0.34 * thickness * (0.7 + mist);
    return lit(color, light * vec3<f32>(0.96, 0.98, 1.0));
}

fn wave(place: vec2<f32>) -> vec4<f32> {
    let softness = 0.008;
    let height = 0.055;
    let progress = settings.style.y;
    let step = settings.style.zw;
    let across = dot(place - CENTRE, vec2<f32>(-step.y, step.x));
    let ripple = height * (0.62 * sin(across * TURN * 2.2 + progress * 9.0)
        + 0.38 * sin(across * TURN * 4.7 - progress * 7.0));
    let reach = height + softness;
    let edge = mix(-reach, 1.0 + reach, ease(progress));
    let distance = along(place, step) + ripple - edge;
    let shown = decoration(progress);
    let near = exp(-(distance / 0.09) * (distance / 0.09));
    let bend = 0.018 * shown * near * sin(distance * 70.0);
    let bent = place + step * bend;
    let color = dissolved(bent, bent, 0.0, 1.0 - soft_step(-softness, softness, distance));
    let gleam = 0.4 * shown * exp(-(distance / 0.014) * (distance / 0.014));
    return lit(color, gleam * vec3<f32>(0.9, 0.97, 1.0));
}

fn heat_haze(place: vec2<f32>) -> vec4<f32> {
    let progress = settings.style.y;
    let power = bell(progress);
    let grain = offset_from_centre(place) * vec2<f32>(9.0, 5.0) + vec2<f32>(0.0, progress * 5.0);
    let bend = vec2<f32>(ripple(grain, 31), ripple(grain, 37)) * (0.07 * power * settings.canvas.z);
    let bent = mirrored(place + bend / settings.canvas.xy);
    let level = level_for(1.0 + 0.004 * power * settings.canvas.z);
    return dissolved(bent, bent, level, soft_step(0.25, 0.75, progress));
}

fn shake(place: vec2<f32>) -> vec4<f32> {
    let points = 6;
    let progress = settings.style.y;
    let power = bell(progress);
    let shift = vec2<f32>(sin(progress * 40.0) * 0.055, cos(progress * 33.0 + 1.0) * 0.045) * power;
    let speed = vec2<f32>(cos(progress * 40.0) * 0.05, -sin(progress * 33.0 + 1.0) * 0.04) * power;
    let angle = sin(progress * 27.0) * 0.06 * power;
    let zoom = 1.0 + 0.2 * power;
    let turned_point = turned(offset_from_centre(place), cos(angle), sin(angle)) * (1.0 / zoom);
    let to_place = vec2<f32>(settings.canvas.z) / settings.canvas.xy;
    let level = level_for(length(speed) * settings.canvas.z / (f32(points) * 1.6));
    let fraction = soft_step(0.42, 0.58, progress);
    var total = vec4<f32>(0.0);
    for (var index = 0; index < points; index += 1) {
        let instant = (f32(index) + 0.5) / f32(points) - 0.5;
        let read = mirrored(CENTRE + (turned_point + shift + speed * instant) * to_place);
        total += dissolved(read, read, level, fraction);
    }
    return total / f32(points);
}

// The combined colour at `place`, premultiplied. The numbers are those of
// combine.rs.
fn combine(place: vec2<f32>) -> vec4<f32> {
    switch (u32(settings.style.x + 0.5)) {
        case 0u: { return dip(place, BLACK); }
        case 1u: { return dip(place, WHITE); }
        case 2u: { return white_flash(place); }
        case 3u: { return light_fade(place); }
        case 4u: { return blur_dissolve(place); }
        case 5u: { return zoom_blur(place); }
        case 6u: { return cover(place); }
        case 7u: { return reveal(place); }
        case 8u: { return wipe(place); }
        case 9u: { return diagonal_wipe(place); }
        case 10u: { return whip_pan(place); }
        case 11u: { return stretch(place); }
        case 12u: { return spin(place); }
        case 13u: { return circle_open(place); }
        case 14u: { return circle_close(place); }
        case 15u: { return diamond(place); }
        case 16u: { return clock_wipe(place); }
        case 17u: { return blinds(place); }
        case 18u: { return split_doors(place); }
        case 19u: { return slices(place); }
        case 20u: { return blink(place); }
        case 21u: { return pixelate(place); }
        case 22u: { return glitch(place); }
        case 23u: { return noise_dissolve(place); }
        case 24u: { return vapour_wipe(place); }
        case 25u: { return wave(place); }
        case 26u: { return heat_haze(place); }
        case 27u: { return film_burn(place); }
        case 28u: { return shrink(place); }
        default: { return shake(place); }
    }
}

// One triangle larger than the canvas.
@vertex
fn whole_canvas_vertex(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vertex_index << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vertex_index & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn combined_at(position: vec4<f32>) -> vec4<f32> {
    let color = combine(position.xy / settings.canvas.xy);
    return clamp(color, vec4<f32>(0.0), vec4<f32>(1.0));
}

// Laid over the canvas by the pipeline's blending.
@fragment
fn combined_fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return combined_at(position);
}

// The finished pixel, in a blend mode other than normal.
@fragment
fn combined_blended_fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let color = combined_at(position);
    let backdrop_value = textureLoad(backdrop, vec2<i32>(position.xy), 0).rgb;
    if (color.a <= 0.0) {
        return vec4<f32>(backdrop_value, 1.0);
    }
    let straight = clamp(color.rgb / color.a, vec3<f32>(0.0), vec3<f32>(1.0));
    let mixed = mix(backdrop_value, blended(settings.canvas.w, backdrop_value, straight), color.a);
    return vec4<f32>(mixed, 1.0);
}
