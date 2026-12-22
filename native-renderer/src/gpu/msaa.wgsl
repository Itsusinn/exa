// Resolve to the nearest covered sample so single-sample labels cannot leak through edges.
@group(0) @binding(0) var depths: texture_depth_multisampled_2d;

@vertex fn triangle(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32(i&1u), f32(i>>1u))*4.0 - 1.0, 0.0, 1.0);
}

fn first_pair(p: vec2i) -> f32 {
    return max(textureLoad(depths, p, 0), textureLoad(depths, p, 1));
}

@fragment fn nearest2(@builtin(position) pixel: vec4f) -> @builtin(frag_depth) f32 {
    return first_pair(vec2i(pixel.xy));
}

@fragment fn nearest4(@builtin(position) pixel: vec4f) -> @builtin(frag_depth) f32 {
    let p = vec2i(pixel.xy);
    return max(first_pair(p), max(textureLoad(depths, p, 2), textureLoad(depths, p, 3)));
}
