@group(0) @binding(0) var<uniform> clip_from_world: mat4x4f;

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) normal: vec3f,
    @location(1) base: vec3f,
}

@vertex fn terrain(@location(0) position: vec3f, @location(1) normal: vec3f,
                   @location(2) uv: vec2f, @location(3) color: vec4f,
                   @location(4) pattern_ao: vec2f) -> Varying {
    return Varying(clip_from_world * vec4f(position, 1), normal, color.rgb);
}

@vertex fn gallery(@location(0) position: vec3f, @location(1) normal: vec3f,
                   @location(2) uv: vec2f, @location(3) translation: vec3f,
                   @location(4) albedo: vec4f) -> Varying {
    // Translation only, so the local normal is already in world space.
    return Varying(clip_from_world * vec4f(position + translation, 1), normal, albedo.rgb);
}

@fragment fn shade(v: Varying) -> @location(0) vec4f {
    let light = max(0.0, dot(normalize(v.normal), normalize(vec3f(0.45, 0.82, 0.35))));
    return vec4f(v.base * (0.35 + 0.65 * light), 1);
}
