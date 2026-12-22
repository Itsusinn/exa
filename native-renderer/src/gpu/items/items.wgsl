struct Parameters {
    clip: mat4x4f,
    local: mat4x4f,
    eye_srgb: vec4f,
    finish: vec4f,
    toward: vec4f,
    direct: vec4f,
    fill: vec4f,
}
@group(0) @binding(0) var<uniform> params: Parameters;

struct Surface {
    @builtin(position) clip: vec4f,
    @location(0) normal: vec3f,
    @location(1) color: vec3f,
    @location(2) uv: vec2f,
    @location(3) @interpolate(flat) pattern: f32,
    @location(4) ray: vec3f,
}

fn turn(v: vec3f, c: f32, s: f32) -> vec3f {
    return vec3f(c * v.x - s * v.z, v.y, s * v.x + c * v.z);
}

@vertex fn vertex(@location(0) p: vec3f, @location(1) n: vec3f,
    @location(2) color: vec3f, @location(3) uv: vec2f,
    @location(4) pattern: f32, @location(5) origin: vec3f,
    @location(6) identity: vec2u) -> Surface {
    var local = (params.local * vec4f(p, 1)).xyz;
    // ground_local uses positive uniform scale. Centre offsets and bobbing leave directions unchanged.
    var normal = normalize((params.local * vec4f(n, 0)).xyz);
    // Batches share one phase. Cancel initial rotation and bobbing around the model centre only for single items.
    if params.finish.w > 0.5 && identity.y != 0u {
        let birth = bitcast<f32>(identity.y);
        let now = params.finish.z;
        local = turn(local, cos(birth), sin(birth));
        local.y += 0.028 * (sin(3.0 * (now - birth)) - sin(3.0 * now));
        normal = turn(normal, cos(birth), sin(birth));
    }
    let ray = (origin - params.eye_srgb.xyz) + local;
    return Surface(params.clip * vec4f(ray, 1), normal, color, uv, pattern, ray);
}

fn display(rgb: vec3f) -> vec3f {
    if params.eye_srgb.w > 0.5 { return rgb; }
    return select(1.055 * pow(rgb, vec3f(1.0 / 2.4)) - 0.055,
        12.92 * rgb, rgb <= vec3f(0.0031308));
}

@fragment fn fragment(v: Surface) -> @location(0) vec4f {
    let sun = normalize(params.toward.xyz);
    let n = normalize(v.normal);
    let metal = params.finish.x;
    let rough = params.finish.y;
    let diffuse = max(0.0, dot(n, sun));
    let ambient = params.fill.xyz * (0.77 + 0.23 * n.y);
    let direct = params.direct.xyz * diffuse * sunlight(v.ray,n);
    let spec = pow(max(0.0, dot(reflect(-sun, n), -normalize(v.ray))),
        mix(96.0, 3.0, rough)) * (1.0 - rough);
    let grain = sin(v.uv.x * 73.0 + 2.5 * sin(v.uv.y * 5.0));
    let base = v.color * select(1.0, 1.0 + 0.09 * grain, v.pattern == 1.0);
    let lit = base * (ambient + direct * (1.0 - metal))
        + mix(vec3f(0.04), base, metal) * (direct * spec + ambient * metal);
    return vec4f(display(lit), 1);
}
