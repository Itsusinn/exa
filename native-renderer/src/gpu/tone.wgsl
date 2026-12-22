// Fixed scene exposure and white point of one. Hill fit, see docs/r10/native-quality.md.
@group(0) @binding(0) var scene: texture_2d<f32>;

@vertex fn triangle(@builtin(vertex_index) corner: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32(corner & 1u), f32(corner >> 1u));
    return vec4f(4. * uv - 1., 0., 1.);
}

fn response(level: vec3f) -> vec3f {
    let signal = level * (level + 0.0245786) - 0.000090537;
    let shoulder = 0.238081 + level * (0.432951 + 0.983729 * level);
    return signal / shoulder;
}

fn mapped(sample: vec4f) -> vec4f {
    let linear = max(sample.rgb, vec3f(0.));
    let adapted = mat3x3f(
        vec3f(0.59719, 0.07600, 0.02840),
        vec3f(0.35458, 0.90834, 0.13383),
        vec3f(0.04823, 0.01566, 0.83777)
    ) * linear;
    let bias = 1.8;
    let relative = response(bias * adapted) / response(vec3f(bias));
    let rgb = mat3x3f(
        vec3f(1.60475, -0.10208, -0.00327),
        vec3f(-0.53108, 1.10813, -0.07276),
        vec3f(-0.07367, -0.00605, 1.07602)
    ) * relative;
    return vec4f(saturate(rgb), sample.a);
}

@fragment fn hardware_srgb(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return mapped(textureLoad(scene, vec2i(pixel.xy), 0));
}

@fragment fn manual_srgb(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return encode_srgb(mapped(textureLoad(scene, vec2i(pixel.xy), 0)));
}

fn encode_srgb(c: vec4f) -> vec4f {
    let upper = 1.055 * pow(c.rgb, vec3f(1. / 2.4)) - 0.055;
    return vec4f(select(upper, 12.92 * c.rgb, c.rgb <= vec3f(0.0031308)), c.a);
}
