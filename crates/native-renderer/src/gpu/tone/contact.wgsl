// Reconstruct camera-relative positions using the current jittered projection.
// Only opaque geometry contributes to the depth field.
@group(0) @binding(1) var ambient_light: texture_2d<f32>;
@group(0) @binding(2) var opaque_depth: texture_depth_2d;
@group(0) @binding(3) var<uniform> camera: Camera;

const radius = 0.45;

fn position_at(p: vec2i, size: vec2i) -> vec3f {
    let uv = (vec2f(p) + 0.5) / vec2f(size);
    let ray = camera.inverse_clip * vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.);
    let depth = textureLoad(opaque_depth, p, 0);
    return ray.xyz * (0.05 / max(depth, 0.000001));
}

// Use the shorter one-sided derivative to avoid tilted normals at silhouettes.
fn tangent(p: vec2i, step: vec2i, center: vec3f, size: vec2i) -> vec3f {
    let a = center - position_at(p - step, size);
    let b = position_at(p + step, size) - center;
    return select(a, b, dot(a, a) > dot(b, b));
}

fn blocker(p: vec2i, center: vec3f, normal: vec3f, size: vec2i) -> f32 {
    if any(p < vec2i(0)) || any(p >= size) { return 0.; }
    let delta = position_at(p, size) - center;
    let d2 = dot(delta, delta);
    let falloff = 1. - smoothstep(0.0, radius * radius, d2);
    return max(0., dot(delta, normal) * inverseSqrt(max(1e-8, d2)) - 0.055) * falloff;
}

fn surface_normal(p: vec2i, center: vec3f, size: vec2i) -> vec3f {
    let dx = tangent(p, vec2i(1, 0), center, size);
    let dy = tangent(p, vec2i(0, 1), center, size);
    if max(dot(dx,dx), dot(dy,dy)) >= radius * radius { return vec3f(0.); }
    let axis = cross(dx, dy);
    let facing = select(axis, -axis, dot(axis, center) > 0.);
    return facing * inverseSqrt(max(dot(axis,axis), 1e-20));
}

fn occlusion(p: vec2i) -> f32 {
    let size = vec2i(textureDimensions(opaque_depth));
    if any(p <= vec2i(0)) || any(p >= size - 1) { return 0.; }
    let depth = textureLoad(opaque_depth, p, 0);
    if depth <= 0.05 / 40. { return 0.; }
    let center = position_at(p, size);
    let meters = length(center);
    let normal = surface_normal(p, center, size);
    if dot(normal,normal) < 0.5 { return 0.; }
    let focal = 0.5 * f32(size.y) / length(camera.inverse_clip[1].xyz);
    let pixels = clamp(radius * focal * depth / 0.05, 2., 64.);
    // At each azimuth keep the highest nearby horizon, not the number of
    // samples that hit the same wall. Fixed directions avoid temporal noise.
    var sum = 0.;
    for (var i = 0; i < 8; i++) {
        let a = f32(i) * 0.78539816;
        let dir = vec2f(cos(a), sin(a));
        let inner = vec2i(round(dir * max(1., pixels * 0.14)));
        let outer = vec2i(round(dir * pixels * 0.54));
        sum += max(blocker(p + inner, center, normal, size),
                   blocker(p + outer, center, normal, size));
    }
    let legacy = select(0.65, 0.50, (u32(camera.material.x) & 128u) != 0u);
    let intensity = select(legacy, 0.38, camera.toward.w > 0.5);
    return intensity * saturate(0.25 * sum) * (1. - smoothstep(24., 40., meters));
}

fn contacts(pixel: vec4f) -> vec4f {
    let p = vec2i(pixel.xy);
    let color = textureLoad(scene, p, 0);
    let diffuse = textureLoad(ambient_light, p, 0).rgb;
    return mapped(vec4f(color.rgb - min(color.rgb, diffuse) * occlusion(p), color.a));
}

@fragment fn hardware_contacts(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return contacts(pixel);
}

@fragment fn manual_contacts(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return encode_srgb(contacts(pixel));
}
