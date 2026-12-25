struct Glyph {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

@vertex
fn vertex(@location(0) clip: vec4f, @location(1) uv: vec2f,
          @location(2) color: vec4f) -> Glyph {
    // Keep w for hardware near-plane clipping and perspective interpolation.
    return Glyph(clip, uv, color);
}

@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

@fragment
fn fragment(input: Glyph) -> @location(0) vec4f {
    // Glyph alpha is coverage. Colours are already linear and must ignore atlas RGB.
    let uv = input.uv / vec2f(textureDimensions(atlas));
    let alpha = textureSample(atlas, filtering, uv).a * input.color.a;
    return vec4f(input.color.rgb * alpha, alpha);
}
