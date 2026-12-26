struct Camera {
    clip: mat4x4f,
    inverse_clip: mat4x4f,
    eye: vec4f,
    material: vec4f,
    toward: vec4f,
    direct: vec4f,
    fill: vec4f,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct Surface {
    @builtin(position) position: vec4f,
    @location(0) rgb: vec3f,
    @location(1) opacity: f32,
    @location(2) direct:vec3f,
    @location(3) ray:vec3f,
    @location(4) normal:vec3f,
}

@vertex fn vertex(
    @location(0) point: vec3f, @location(1) normal: vec3f, @location(2) color: vec3f,
    @location(3) a: vec4f, @location(4) b: vec4f, @location(5) c: vec4f,
) -> Surface {
    return shade(point, normal, color, a, b, c, 1.0);
}

@vertex fn particle(
    @location(0) point: vec3f, @location(1) normal: vec3f,
    @location(3) a: vec4f, @location(4) b: vec4f, @location(5) c: vec4f,
    @location(6) tint: vec4f,
) -> Surface {
    return shade(point, normal, tint.rgb, a, b, c, tint.a);
}

fn shade(point: vec3f, normal: vec3f, color: vec3f, a: vec4f, b: vec4f, c: vec4f, opacity: f32) -> Surface {
    let vertex = vec4f(point, 1);
    let relative = vec3f(dot(a, vertex), dot(b, vertex), dot(c, vertex));
    // The wrist has different lateral and depth scales. Use the cofactor matrix
    // for all positive-determinant joint transforms and normalize away its scale.
    let n = normalize(vec3f(dot(cross(b.xyz, c.xyz), normal),
        dot(cross(c.xyz, a.xyz), normal), dot(cross(a.xyz, b.xyz), normal)));
    let sun = normalize(camera.toward.xyz);
    let direct = camera.direct.xyz * max(0.0, dot(n, sun));
    return Surface(camera.clip * vec4f(relative, 1), color, opacity, color * direct, relative, n);
}

@fragment fn fragment(v: Surface) -> Shaded {
    let probe = indirect(v.ray,v.normal,camera.eye.xyz);
    let fill = camera.fill.xyz * (0.77 + 0.23 * v.normal.y);
    let ambient = v.rgb * fill * probe;
    let local = v.rgb * eye_light(v.ray, v.normal, fill * probe);
    let rgb = ambient + local + v.direct * sunlight(v.ray,v.normal);
    return Shaded(vec4f(rgb, v.opacity), vec4f(select(vec3f(0.), ambient, v.opacity == 1.), v.opacity));
}
