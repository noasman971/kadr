// Makes a side's reduced copy, half the size of the level it reads: each pixel
// reads the middle of its place there, the mean of four pixels.

@group(0) @binding(0) var side_sampler: sampler;
@group(0) @binding(1) var larger_level: texture_2d<f32>;

struct ReducedVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) place: vec2<f32>,
};

@vertex
fn whole_level_vertex(@builtin(vertex_index) vertex_index: u32) -> ReducedVertexOutput {
    let x = f32((vertex_index << 1u) & 2u);
    let y = f32(vertex_index & 2u);
    var output: ReducedVertexOutput;
    output.position = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    output.place = vec2<f32>(x, y);
    return output;
}

@fragment
fn reduced_fragment(input: ReducedVertexOutput) -> @location(0) vec4<f32> {
    return textureSampleLevel(larger_level, side_sampler, input.place, 0.0);
}
