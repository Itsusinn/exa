struct Glyph {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

@vertex
fn vertex(@location(0) clip: vec4f, @location(1) uv: vec2f,
          @location(2) color: vec4f) -> Glyph {
    // 保留 w，光栅化器负责近面裁剪和透视插值。
    return Glyph(clip, uv, color);
}

@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

@fragment
fn fragment(input: Glyph) -> @location(0) vec4f {
    // 字形 alpha 表示覆盖率。颜色已经是线性值，不能再用图集 RGB 调制。
    let uv = input.uv / vec2f(textureDimensions(atlas));
    let alpha = textureSample(atlas, filtering, uv).a * input.color.a;
    return vec4f(input.color.rgb * alpha, alpha);
}
