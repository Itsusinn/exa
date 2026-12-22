struct Camera {
    clip: mat4x4f,
    eye_srgb: vec4f,
    detail: vec4f,
    toward: vec4f,
    direct: vec4f,
    fill: vec4f,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct Surface {
    @builtin(position) position: vec4f,
    @location(0) normal: vec3f,
    @location(1) ray: vec3f,
    @location(2) local: vec3f,
    @location(3) color: vec4f,
    @location(4) finish: vec4f,
    @location(5) @interpolate(flat) style: vec2f,
}

@vertex fn vertex(
    @location(0) p: vec3f, @location(1) n: vec3f,
    @location(2) origin: vec4f, @location(3) offset: vec4f,
    @location(4) x: vec4f, @location(5) y: vec4f, @location(6) z: vec4f,
    @location(7) nx: vec4f, @location(8) ny: vec4f, @location(9) nz: vec4f,
    @location(10) color: vec4f
) -> Surface {
    let local = offset.xyz + mat3x3f(x.xyz, y.xyz, z.xyz) * p;
    let ray = (origin.xyz - camera.eye_srgb.xyz) + local;
    let normal = normalize(mat3x3f(nx.xyz, ny.xyz, nz.xyz) * n);
    return Surface(camera.clip * vec4f(ray, 1), normal, ray, local, color,
        vec4f(x.w, y.w, z.w, nx.w), vec2f(origin.w, offset.w));
}

fn display(rgb: vec3f) -> vec3f {
    if camera.eye_srgb.w > 0.5 { return rgb; }
    return select(1.055 * pow(rgb, vec3f(1.0 / 2.4)) - 0.055,
        12.92 * rgb, rgb <= vec3f(0.0031308));
}

// One tile per 25 cm. Filter fine detail by derivatives and stretch steel and brass along U by 8 and 4.
fn grain(uv: vec2f, scale: vec2f) -> vec2f {
    let q = uv * scale;
    return sin(q + sin(q.yx * 0.43)) * (1. - smoothstep(vec2f(0.4), vec2f(3.), fwidth(q)));
}

@fragment fn fragment(v: Surface) -> @location(0) vec4f {
    let sun = normalize(camera.toward.xyz);
    let view = -normalize(v.ray);
    let base = v.color.rgb;
    let metal = v.finish.x;
    // World-aligned offsets prevent camera-relative drift. Fade distant detail to reduce shimmer.
    let kind = u32(round(v.style.y));
    let strength = array<f32,8>(0., 0.21, 0.17, 0.28, 0.12, 0.16, 0.10, 0.)[kind];
    let midpoint = array<f32,8>(1., 0.80, 0.76, 0.85, 0.84, 0.92, 0.95, 1.)[kind];
    let floor_value = array<f32,8>(1., 0.52, 0.45, 0.52, 0.56, 0.84, 0.90, 1.)[kind];
    let freq = array<f32,8>(1., 82., 61., 35., 61., 41., 61., 1.)[kind];
    let stretch = select(select(1., 4., kind == 2u), 8., kind == 1u);
    let scale = vec2f(freq / stretch, freq);
    let q = v.local * 4.;
    let normal = normalize(v.normal);
    let w4 = pow(abs(normal), vec3f(4.));
    let w = w4 / dot(w4, vec3f(1));
    let bump = vec3f(0., grain(q.zy, scale).yx) * w.x
        + vec3f(grain(q.xz, scale), 0.).xzy * w.y
        + vec3f(grain(q.xy, scale), 0.) * w.z;
    let n = normalize(normal + bump * strength * camera.detail.x * 0.45);
    let wear = array<f32,8>(1., 5.89, 10.5, 16.13, 8.19, 6.14, 9.22, 1.)[kind];
    let a = q * wear;
    let noise = dot(sin(a + sin(a.zxy)) * (1. - smoothstep(vec3f(0.4), vec3f(3.), fwidth(a))), vec3f(0.3333));
    let ramp = midpoint + noise * select(midpoint - floor_value, 1. - midpoint, noise > 0.);
    let rough = mix(v.finish.y, min(v.finish.y / midpoint, 1.) * ramp, camera.detail.y);
    let ambient = camera.fill.xyz * (0.77 + 0.23 * n.y) * indirect(v.ray,normal,camera.eye_srgb.xyz);
    let direct = camera.direct.xyz * max(0., dot(n, sun)) * sunlight(v.ray,normal);
    let highlight = max(0., dot(reflect(-sun, n), view));
    let spec = pow(highlight, mix(128., 3., rough)) * (1. - rough);
    let coat = pow(highlight, mix(150., 4., v.finish.w)) * v.finish.z;
    let lit = base * (ambient + direct * (1. - metal) + vec3f(v.style.x))
        + mix(vec3f(0.04), base, metal) * (direct * spec + ambient * metal)
        + direct * coat;
    return vec4f(display(lit), v.color.a);
}
