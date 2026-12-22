struct Parameters {
    clip: mat4x4f,
    local: mat4x4f,
    eye_srgb: vec4f,
    finish: vec4f,
    toward: vec4f,
    direct: vec4f,
    fill: vec4f,
}
fn turn(v: vec3f, c: f32, s: f32) -> vec3f {
    return vec3f(c * v.x - s * v.z, v.y, s * v.x + c * v.z);
}

struct Pose {
    ray: vec3f,
    normal: vec3f,
}

fn place_item(p:vec3f,n:vec3f,origin:vec3f,identity:vec2u)->Pose {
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
    return Pose(ray, normal);
}
