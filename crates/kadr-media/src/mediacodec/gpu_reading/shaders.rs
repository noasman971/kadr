//! The two programs that make a small picture from a decoder's one.
//!
//! The first reads the decoder's picture with its own Y, U and V values
//! (`GL_EXT_YUV_target`), averages those each pixel covers, and does what
//! `dynamic_range::picture_conversion` does: its numbers come from there, and the
//! steps are the same, in the same order. The second lays the planes out as a
//! `YuvPicture` holds them, four samples to a pixel, to be read back as bytes.

/// Draws one triangle over the whole target, without any vertex buffer.
pub(super) const WHOLE_TARGET: &str = "#version 300 es
void main() {
    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
";

/// Shrinks, turns upright and converts to SDR. Writes Y, U and V, 255 being 1.
pub(super) const SHRINK_AND_CONVERT: &str = "#version 300 es
#extension GL_OES_EGL_image_external_essl3 : require
#extension GL_EXT_YUV_target : require
precision highp float;
precision highp int;

uniform highp __samplerExternal2DY2YEXT decoded_picture;
uniform highp sampler2D light_table;
// The visible part of the decoded picture: its corner, then its size.
uniform vec4 visible_part;
uniform vec2 target_size;
uniform ivec2 reads_per_pixel;
// Transposed, flipped horizontally, flipped vertically.
uniform bvec3 orientation;
// What a sample of 1 is, in the picture's own codes, and what one of those codes is
// in 8 bits, over 255.
uniform float largest_code;
uniform float code_in_eight_bits;
// 0: nothing to convert, 1: an ordinary curve, 2: PQ, 3: HLG.
uniform int conversion;
uniform vec2 luma_to_position;
uniform float neutral_chroma;
uniform vec2 position_from_chroma[3];
uniform vec3 luminance_weights;
uniform vec3 to_bt709[3];
uniform vec2 scene_to_screen;
uniform vec2 tone_mapping;
uniform vec3 sdr_luma_weights;
uniform float sdr_exponent;

out vec4 written;

float light_of(float position) {
    float last_entry = float(textureSize(light_table, 0).x - 1);
    return texelFetch(light_table, ivec2(int(clamp(position, 0.0, last_entry) + 0.5), 0), 0).r;
}

float tone_mapping_gain(float light) {
    float knee = tone_mapping.x;
    float headroom = 1.0 - knee;
    float bounded = max(light, knee);
    float above = (bounded - knee) / headroom;
    float compressed = above * (1.0 + above * tone_mapping.y) / (1.0 + above);
    return min(knee + headroom * compressed, 1.0) / bounded;
}

void main() {
    vec2 corner = floor(gl_FragCoord.xy);
    vec3 sum = vec3(0.0);
    for (int row = 0; row < reads_per_pixel.y; row++) {
        for (int column = 0; column < reads_per_pixel.x; column++) {
            vec2 inside = (vec2(float(column), float(row)) + 0.5) / vec2(reads_per_pixel);
            vec2 place = (corner + inside) / target_size;
            if (orientation.y) { place.x = 1.0 - place.x; }
            if (orientation.z) { place.y = 1.0 - place.y; }
            if (orientation.x) { place = place.yx; }
            sum += texture(decoded_picture, visible_part.xy + place * visible_part.zw).xyz;
        }
    }
    vec3 code = sum / float(reads_per_pixel.x * reads_per_pixel.y) * largest_code;
    if (conversion == 0) {
        written = vec4(code * code_in_eight_bits, 1.0);
        return;
    }
    float luma_position = code.x * luma_to_position.x + luma_to_position.y;
    vec2 chroma = code.yz - neutral_chroma;
    vec3 source = vec3(
        light_of(luma_position + dot(position_from_chroma[0], chroma)),
        light_of(luma_position + dot(position_from_chroma[1], chroma)),
        light_of(luma_position + dot(position_from_chroma[2], chroma)));
    float luminance = dot(luminance_weights, source);
    vec3 light = vec3(
        dot(to_bt709[0], source), dot(to_bt709[1], source), dot(to_bt709[2], source));
    float lowest = min(min(min(light.r, light.g), light.b), 0.0);
    float kept = (luminance + 1e-20) / (luminance + 1e-20 - lowest);
    light = max(vec3(luminance) + kept * (light - luminance), 0.0);
    float brightest = max(max(light.r, light.g), light.b);
    float gain;
    if (conversion == 1) {
        gain = 1.0 / max(brightest, 1.0);
    } else if (conversion == 2) {
        gain = tone_mapping_gain(brightest);
    } else {
        gain = scene_to_screen.x * pow(max(luminance, 1e-9), scene_to_screen.y);
        gain *= tone_mapping_gain(brightest * gain);
    }
    vec3 signal = pow(clamp(light * gain, 0.0, 1.0), vec3(sdr_exponent));
    float luma = dot(sdr_luma_weights, signal);
    vec2 chroma_scale = 224.0 / (2.0 * (1.0 - sdr_luma_weights.br));
    written = vec4(
        (16.0 + 219.0 * min(luma, 1.0)) / 255.0,
        (128.0 + chroma_scale * (signal.br - luma)) / 255.0,
        1.0);
}
";

/// Lays Y out over the first rows, then U on the left and V on the right of the
/// last ones, each the average of a 2 × 2 block.
pub(super) const LAY_OUT_PLANES: &str = "#version 300 es
precision highp float;
precision highp int;

uniform highp sampler2D picture;
uniform ivec2 picture_size;
uniform int chroma_width_in_pixels;

out vec4 four_samples;

vec3 color_at(int column, int row) {
    return texelFetch(picture, min(ivec2(column, row), picture_size - 1), 0).rgb;
}

void main() {
    ivec2 pixel = ivec2(gl_FragCoord.xy);
    if (pixel.y < picture_size.y) {
        for (int index = 0; index < 4; index++) {
            four_samples[index] = color_at(pixel.x * 4 + index, pixel.y).r;
        }
        return;
    }
    int row = (pixel.y - picture_size.y) * 2;
    bool is_v = pixel.x >= chroma_width_in_pixels;
    int first = (is_v ? pixel.x - chroma_width_in_pixels : pixel.x) * 4;
    for (int index = 0; index < 4; index++) {
        int column = (first + index) * 2;
        vec3 average = 0.25 * (color_at(column, row) + color_at(column + 1, row)
            + color_at(column, row + 1) + color_at(column + 1, row + 1));
        four_samples[index] = is_v ? average.b : average.g;
    }
}
";
