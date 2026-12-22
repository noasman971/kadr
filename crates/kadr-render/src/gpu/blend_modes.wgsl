// Put in front of layers.wgsl and transitions.wgsl, which both use it.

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
