struct Interpolants {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

@vertex
fn vertex(@location(0) position: vec2f, @location(1) uv: vec2f,
          @location(2) color: vec4f) -> Interpolants {
    return Interpolants(vec4f(position, 0.0, 1.0), uv, color);
}

@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

fn linear(rgb: vec3f) -> vec3f {
    return select(pow((rgb + 0.055) / 1.055, vec3f(2.4)),
                  rgb / 12.92, rgb <= vec3f(0.04045));
}

@fragment
fn fragment(input: Interpolants) -> @location(0) vec4f {
    // egui premultiplies sRGB values. Recover straight colour before premultiplying and blending in linear space.
    let c = input.color * textureSample(atlas, filtering, input.uv);
    if c.a == 0.0 {
        // Color32 supports additive light at zero alpha.
        return vec4f(linear(c.rgb), 0.0);
    }
    return vec4f(linear(c.rgb / c.a) * c.a, c.a);
}
