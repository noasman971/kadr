// Draws one layer (a picture) onto the canvas.
//
// The layer is a quad whose four corners are computed on the CPU (fit, scale,
// rotation, position) and given in clip space, with the matching texture
// coordinates (crop). The fragment shader reads the picture with bilinear
// filtering, then sharpens, keys, grades and vignettes it in the order of
// decision record 0108, exactly like cpu_compositor.rs.
//
// Layers in the normal blend mode return straight-alpha RGBA, blended over the
// canvas by the pipeline's blend state. Other blend modes read a copy of the
// canvas (the backdrop) and return the finished pixel (blend_modes.rs).

struct LayerUniforms {
    // One per corner: top-left, top-right, bottom-left, bottom-right.
    // xy: clip-space position; zw: texture coordinates (0 to 1).
    corners: array<vec4<f32>, 4>,
    // Rows of the YUV → RGB conversion: weights of (Y, U, V) in xyz, offset in w.
    // Values are the stored 8-bit values divided by 255.
    yuv_to_red: vec4<f32>,
    yuv_to_green: vec4<f32>,
    yuv_to_blue: vec4<f32>,
    // x: opacity of the layer, from 0 to 1; y: blend mode (blend_modes.rs).
    opacity: vec4<f32>,
    // Colour adjustments, applied in order, three rows each
    // (color_adjustment.rs, shader_values): exposure multiplier (2^stops),
    // contrast, saturation, temperature; tint, cosine and sine of the hue
    // angle; shadows, highlights.
    adjustments: array<vec4<f32>, 12>,
    // x: how many adjustments are used.
    adjustment_count: vec4<f32>,
    // The colour LUT (color_lookup_table.rs): x: 0 none, 1 one curve per channel,
    // 2 a cube; y: N; z: strength; w: width of a row of a 1D table's texture.
    lut_settings: vec4<f32>,
    // xyz: the domain's minimum.
    lut_domain_minimum: vec4<f32>,
    // xyz: 1 / (maximum − minimum) of the domain.
    lut_domain_scale: vec4<f32>,
    // The chroma key (picture_effects.rs): the key's Cb and Cr, similarity,
    // softness.
    key_color: vec4<f32>,
    // x: spill range; yz: the key's chroma direction; w: 1 with a key, 0 without.
    key_spill: vec4<f32>,
    // x: sharpening strength (0: none); yz: one source pixel in texture
    // coordinates.
    sharpen: vec4<f32>,
    // x: vignette amount (0: none); y: radius where darkening starts; z: where
    // it is full.
    vignette: vec4<f32>,
    // The window of the opaque layer drawn just above this one, where this one
    // is not drawn, in canvas pixels: top-left and top-right corners, then
    // bottom-right and bottom-left (going round).
    covering_corners: array<vec4<f32>, 2>,
    // x: 1 when a window covers the layer; y: how far inside its edges a pixel
    // must be, in pixels.
    covering_settings: vec4<f32>,
};

@group(0) @binding(0) var<uniform> layer: LayerUniforms;
@group(0) @binding(1) var picture_sampler: sampler;
// The RGBA picture, or the Y plane of a YUV picture.
@group(0) @binding(2) var first_plane: texture_2d<f32>;
// The U and V planes of a YUV picture (placeholders for RGBA pictures).
@group(0) @binding(3) var second_plane: texture_2d<f32>;
@group(0) @binding(4) var third_plane: texture_2d<f32>;
// The colour LUT: an N × N × N cube (red along x), or a 1D table wrapped onto
// rows. RGBA 32-bit floats, read with textureLoad (not filterable without an
// extra GPU feature), interpolated here exactly like the CPU does. A 1 × 1 × 1
// placeholder when the layer has no LUT.
@group(0) @binding(5) var color_lut: texture_3d<f32>;
// A copy of the canvas as it was before this layer, read by the blend modes
// other than normal.
@group(0) @binding(6) var backdrop: texture_2d<f32>;

// Contribution of red, green and blue to brightness (BT.709).
const BRIGHTNESS_WEIGHTS = vec3<f32>(0.2126, 0.7152, 0.0722);
// Cb = (B − Y) / 1.8556 and Cr = (R − Y) / 1.5748 (BT.709).
const CHROMA_BLUE_SCALE = 1.8556;
const CHROMA_RED_SCALE = 1.5748;
// Red added and blue removed at temperature +1.
const TEMPERATURE_STRENGTH = 0.1;
// Green removed at tint +1; red and blue each get half of it.
const TINT_STRENGTH = 0.1;
// The light added at highlights or shadows +1, where their tone is strongest.
const TONE_STRENGTH = 0.25;
// Scales b·(1 − b)² and b²·(1 − b) to 1 at their peaks.
const TONE_CURVE_PEAK_SCALE = 6.75;

fn brightness_of(rgb: vec3<f32>) -> f32 {
    return dot(rgb, BRIGHTNESS_WEIGHTS);
}

fn chroma_of(rgb: vec3<f32>) -> vec2<f32> {
    let brightness = brightness_of(rgb);
    return vec2<f32>((rgb.b - brightness) / CHROMA_BLUE_SCALE, (rgb.r - brightness) / CHROMA_RED_SCALE);
}

// The colour with the same brightness and its chroma changed by `change` (Cb, Cr).
fn with_chroma_changed(rgb: vec3<f32>, change: vec2<f32>) -> vec3<f32> {
    let red_change = CHROMA_RED_SCALE * change.y;
    let blue_change = CHROMA_BLUE_SCALE * change.x;
    let green_change = -(BRIGHTNESS_WEIGHTS.r * red_change + BRIGHTNESS_WEIGHTS.b * blue_change)
        / BRIGHTNESS_WEIGHTS.g;
    return rgb + vec3<f32>(red_change, green_change, blue_change);
}

fn adjust_color(color: vec3<f32>) -> vec3<f32> {
    var rgb = color;
    let adjustment_count = u32(layer.adjustment_count.x);
    for (var index = 0u; index < adjustment_count; index += 1u) {
        let first = layer.adjustments[index * 3u];
        let second = layer.adjustments[index * 3u + 1u];
        let third = layer.adjustments[index * 3u + 2u];
        rgb = rgb * first.x;
        rgb = (rgb - vec3<f32>(0.5)) * first.y + vec3<f32>(0.5);
        if (third.x != 0.0 || third.y != 0.0) {
            let tone = clamp(brightness_of(rgb), 0.0, 1.0);
            let shadow_weight = TONE_CURVE_PEAK_SCALE * tone * (1.0 - tone) * (1.0 - tone);
            let highlight_weight = TONE_CURVE_PEAK_SCALE * tone * tone * (1.0 - tone);
            rgb = rgb + vec3<f32>(TONE_STRENGTH * (third.x * shadow_weight + third.y * highlight_weight));
        }
        let brightness = brightness_of(rgb);
        rgb = vec3<f32>(brightness) + (rgb - vec3<f32>(brightness)) * first.z;
        let chroma = chroma_of(rgb);
        let turned = vec2<f32>(
            chroma.x * second.y - chroma.y * second.z,
            chroma.x * second.z + chroma.y * second.y,
        );
        rgb = with_chroma_changed(rgb, turned - chroma);
        let temperature_shift = TEMPERATURE_STRENGTH * first.w;
        let tint_shift = TINT_STRENGTH * second.x;
        rgb = clamp(
            rgb + vec3<f32>(
                temperature_shift + tint_shift / 2.0,
                -tint_shift,
                -temperature_shift + tint_shift / 2.0,
            ),
            vec3<f32>(0.0),
            vec3<f32>(1.0),
        );
    }
    return rgb;
}

fn cube_entry(base: vec3<i32>, offset: vec3<i32>) -> vec3<f32> {
    return textureLoad(color_lut, base + offset, 0).rgb;
}

fn curve_entry(index: i32) -> vec3<f32> {
    let row_width = i32(layer.lut_settings.w);
    return textureLoad(color_lut, vec3<i32>(index % row_width, index / row_width, 0), 0).rgb;
}

// Same arithmetic as ColorLookupTable::look_up and LayerColorLut::apply.
fn look_up_color(color: vec3<f32>) -> vec3<f32> {
    let kind = layer.lut_settings.x;
    if (kind == 0.0) {
        return color;
    }
    let size = layer.lut_settings.y;
    let position = clamp(
        (color - layer.lut_domain_minimum.xyz) * layer.lut_domain_scale.xyz,
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    ) * (size - 1.0);
    let lower = min(floor(position), vec3<f32>(size - 2.0));
    let fraction = position - lower;
    var looked_up: vec3<f32>;
    if (kind == 2.0) {
        let base = vec3<i32>(lower);
        // Along red, then green, then blue.
        let red_00 = mix(cube_entry(base, vec3<i32>(0, 0, 0)), cube_entry(base, vec3<i32>(1, 0, 0)), fraction.x);
        let red_10 = mix(cube_entry(base, vec3<i32>(0, 1, 0)), cube_entry(base, vec3<i32>(1, 1, 0)), fraction.x);
        let red_01 = mix(cube_entry(base, vec3<i32>(0, 0, 1)), cube_entry(base, vec3<i32>(1, 0, 1)), fraction.x);
        let red_11 = mix(cube_entry(base, vec3<i32>(0, 1, 1)), cube_entry(base, vec3<i32>(1, 1, 1)), fraction.x);
        let green_0 = mix(red_00, red_10, fraction.y);
        let green_1 = mix(red_01, red_11, fraction.y);
        looked_up = mix(green_0, green_1, fraction.z);
    } else {
        let index = vec3<i32>(lower);
        looked_up = vec3<f32>(
            mix(curve_entry(index.x).r, curve_entry(index.x + 1).r, fraction.x),
            mix(curve_entry(index.y).g, curve_entry(index.y + 1).g, fraction.y),
            mix(curve_entry(index.z).b, curve_entry(index.z + 1).b, fraction.z),
        );
    }
    return clamp(mix(color, looked_up, layer.lut_settings.z), vec3<f32>(0.0), vec3<f32>(1.0));
}

// The chroma key (apply_chroma_key in picture_effects.rs): the colour with its
// spill removed, and in w how much of it is kept (0 keyed out, 1 kept).
fn keyed(rgb: vec3<f32>) -> vec4<f32> {
    if (layer.key_spill.w == 0.0) {
        return vec4<f32>(rgb, 1.0);
    }
    let chroma = chroma_of(rgb);
    let distance = length(chroma - layer.key_color.xy);
    let past_the_key = distance - layer.key_color.z;
    let softness = layer.key_color.w;
    var opacity: f32;
    if (softness > 0.0) {
        opacity = clamp(past_the_key / softness, 0.0, 1.0);
    } else {
        opacity = select(0.0, 1.0, past_the_key > 0.0);
    }
    let spill_range = layer.key_spill.x;
    if (spill_range <= 0.0) {
        return vec4<f32>(rgb, opacity);
    }
    let spill = 1.0 - clamp(past_the_key / spill_range, 0.0, 1.0);
    let direction = layer.key_spill.yz;
    let removed = spill * max(dot(chroma, direction), 0.0);
    let despilled = with_chroma_changed(rgb, -removed * direction);
    return vec4<f32>(clamp(despilled, vec3<f32>(0.0), vec3<f32>(1.0)), opacity);
}

// The colour a layer draws (straight alpha, before its opacity): `sampled`
// sharpened with its neighbours' mean brightness, keyed, graded and
// vignetted at `across_window`.
fn shaded(sampled: vec4<f32>, neighbours_brightness: f32, across_window: vec2<f32>) -> vec4<f32> {
    var rgb = sampled.rgb;
    let sharpen_strength = layer.sharpen.x;
    if (sharpen_strength > 0.0) {
        let detail = brightness_of(rgb) - neighbours_brightness;
        rgb = clamp(rgb + vec3<f32>(sharpen_strength * detail), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let key = keyed(rgb);
    rgb = look_up_color(adjust_color(key.rgb));
    let vignette_amount = layer.vignette.x;
    if (vignette_amount > 0.0) {
        let darkening = smoothstep(layer.vignette.y, layer.vignette.z, length(across_window));
        rgb = rgb * (1.0 - vignette_amount * darkening);
    }
    return vec4<f32>(rgb, sampled.a * key.a);
}

// Whether a canvas point is inside the covering window by the margin.
fn is_covered(point: vec2<f32>) -> bool {
    if (layer.covering_settings.x == 0.0) {
        return false;
    }
    var corners = array<vec2<f32>, 4>(
        layer.covering_corners[0].xy,
        layer.covering_corners[0].zw,
        layer.covering_corners[1].xy,
        layer.covering_corners[1].zw,
    );
    for (var index = 0u; index < 4u; index += 1u) {
        let start = corners[index];
        let edge = corners[(index + 1u) % 4u] - start;
        let edge_length = length(edge);
        if (edge_length <= 0.0) {
            return false;
        }
        let signed_distance = (edge.x * (point.y - start.y) - edge.y * (point.x - start.x)) / edge_length;
        if (signed_distance < layer.covering_settings.y) {
            return false;
        }
    }
    return true;
}

fn screen(backdrop_value: vec3<f32>, source: vec3<f32>) -> vec3<f32> {
    return backdrop_value + source - backdrop_value * source;
}

// The blend modes of blend_modes.rs (W3C Compositing and Blending), by index.
fn blended(mode: f32, backdrop_value: vec3<f32>, source: vec3<f32>) -> vec3<f32> {
    switch (u32(mode + 0.5)) {
        case 1u: {
            return backdrop_value * source;
        }
        case 2u: {
            return screen(backdrop_value, source);
        }
        case 3u: {
            // Hard light with the two swapped.
            return select(
                screen(source, 2.0 * backdrop_value - vec3<f32>(1.0)),
                source * 2.0 * backdrop_value,
                backdrop_value <= vec3<f32>(0.5),
            );
        }
        case 4u: {
            return min(backdrop_value + source, vec3<f32>(1.0));
        }
        case 5u: {
            return min(backdrop_value, source);
        }
        case 6u: {
            return max(backdrop_value, source);
        }
        case 7u: {
            let lifted = select(
                sqrt(backdrop_value),
                ((16.0 * backdrop_value - vec3<f32>(12.0)) * backdrop_value + vec3<f32>(4.0)) * backdrop_value,
                backdrop_value <= vec3<f32>(0.25),
            );
            let darker = backdrop_value
                - (vec3<f32>(1.0) - 2.0 * source) * backdrop_value * (vec3<f32>(1.0) - backdrop_value);
            let lighter = backdrop_value + (2.0 * source - vec3<f32>(1.0)) * (lifted - backdrop_value);
            return select(lighter, darker, source <= vec3<f32>(0.5));
        }
        case 8u: {
            return abs(backdrop_value - source);
        }
        default: {
            return source;
        }
    }
}

// The finished pixel of a layer in a blend mode other than normal: `color`
// (straight alpha, before opacity) blended with the backdrop at `position`.
fn over_backdrop(color: vec4<f32>, position: vec4<f32>) -> vec4<f32> {
    let backdrop_value = textureLoad(backdrop, vec2<i32>(position.xy), 0).rgb;
    let source = clamp(color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let coverage = color.a * layer.opacity.x;
    let mixed = mix(backdrop_value, blended(layer.opacity.y, backdrop_value, source), coverage);
    return vec4<f32>(mixed, 1.0);
}

struct LayerVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) texture_coordinates: vec2<f32>,
    // From −1 (left or top edge of the window) to 1 (right or bottom edge).
    @location(1) across_window: vec2<f32>,
};

// Drawn as a 4-vertex triangle strip, one vertex per corner.
@vertex
fn layer_vertex(@builtin(vertex_index) corner_index: u32) -> LayerVertexOutput {
    let corner = layer.corners[corner_index];
    var output: LayerVertexOutput;
    output.position = vec4<f32>(corner.xy, 0.0, 1.0);
    output.texture_coordinates = corner.zw;
    output.across_window = vec2<f32>(f32(corner_index & 1u), f32(corner_index >> 1u)) * 2.0 - vec2<f32>(1.0);
    return output;
}

fn rgba_sample(coordinates: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(first_plane, picture_sampler, coordinates, 0.0);
}

fn yuv_sample(coordinates: vec2<f32>) -> vec4<f32> {
    let yuv = vec3<f32>(
        textureSampleLevel(first_plane, picture_sampler, coordinates, 0.0).r,
        textureSampleLevel(second_plane, picture_sampler, coordinates, 0.0).r,
        textureSampleLevel(third_plane, picture_sampler, coordinates, 0.0).r,
    );
    let rgb = vec3<f32>(
        dot(layer.yuv_to_red.xyz, yuv) + layer.yuv_to_red.w,
        dot(layer.yuv_to_green.xyz, yuv) + layer.yuv_to_green.w,
        dot(layer.yuv_to_blue.xyz, yuv) + layer.yuv_to_blue.w,
    );
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// The steps to the four neighbours sharpening reads: left, right, up, down.
fn neighbour_step(index: u32) -> vec2<f32> {
    let step = layer.sharpen.yz;
    switch (index) {
        case 0u: {
            return vec2<f32>(-step.x, 0.0);
        }
        case 1u: {
            return vec2<f32>(step.x, 0.0);
        }
        case 2u: {
            return vec2<f32>(0.0, -step.y);
        }
        default: {
            return vec2<f32>(0.0, step.y);
        }
    }
}

fn rgba_color(input: LayerVertexOutput) -> vec4<f32> {
    let coordinates = input.texture_coordinates;
    var neighbours_brightness = 0.0;
    if (layer.sharpen.x > 0.0) {
        for (var index = 0u; index < 4u; index += 1u) {
            neighbours_brightness += brightness_of(rgba_sample(coordinates + neighbour_step(index)).rgb) / 4.0;
        }
    }
    return shaded(rgba_sample(coordinates), neighbours_brightness, input.across_window);
}

fn yuv_color(input: LayerVertexOutput) -> vec4<f32> {
    let coordinates = input.texture_coordinates;
    var neighbours_brightness = 0.0;
    if (layer.sharpen.x > 0.0) {
        for (var index = 0u; index < 4u; index += 1u) {
            neighbours_brightness += brightness_of(yuv_sample(coordinates + neighbour_step(index)).rgb) / 4.0;
        }
    }
    return shaded(yuv_sample(coordinates), neighbours_brightness, input.across_window);
}

@fragment
fn rgba_layer_fragment(input: LayerVertexOutput) -> @location(0) vec4<f32> {
    if (is_covered(input.position.xy)) {
        discard;
    }
    let color = rgba_color(input);
    return vec4<f32>(color.rgb, color.a * layer.opacity.x);
}

@fragment
fn yuv_layer_fragment(input: LayerVertexOutput) -> @location(0) vec4<f32> {
    if (is_covered(input.position.xy)) {
        discard;
    }
    let color = yuv_color(input);
    return vec4<f32>(color.rgb, color.a * layer.opacity.x);
}

@fragment
fn rgba_blended_layer_fragment(input: LayerVertexOutput) -> @location(0) vec4<f32> {
    if (is_covered(input.position.xy)) {
        discard;
    }
    return over_backdrop(rgba_color(input), input.position);
}

@fragment
fn yuv_blended_layer_fragment(input: LayerVertexOutput) -> @location(0) vec4<f32> {
    if (is_covered(input.position.xy)) {
        discard;
    }
    return over_backdrop(yuv_color(input), input.position);
}
