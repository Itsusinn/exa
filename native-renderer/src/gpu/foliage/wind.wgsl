// Keep all displacement in one coordinate space for camera and light passes.
fn turn_leaf(p: vec3f, sc: vec2f) -> vec3f {
    return vec3f(sc.y * p.x + sc.x * p.z, length(sc) * p.y, sc.y * p.z - sc.x * p.x);
}

fn leaf_ray(local: vec3f, weight:f32, anchor:vec4f, variation:vec4f, eye:vec3f, time:f32, v4:bool) -> vec3f {
    let crown = anchor.w < 0.0;
    let flexible = anchor.w != 0.0;
    let delta = anchor.xyz - eye;
    let limit = select(40.0, 42.0, crown) + 4.0 * variation.z;
    let end = select(46.0, limit, v4);
    let size = 1.0 - smoothstep(end - select(14.0, 18.0, v4), end, length(delta));
    var position = turn_leaf(local, variation.xy);
    if flexible {
        let phase = variation.z * 6.2831853;
        let gust = sin(time * 1.57 + dot(anchor.xz, vec2f(0.68, 0.33)) + phase * 0.3);
        let flutter = sin(time * 3.77 + phase);
        let bend = abs(anchor.w) * weight * length(variation.xy) * (0.74 * gust + 0.26 * flutter);
        position += normalize(vec3f(0.92, 0.0, 0.39)) * bend;
    }
    return delta + position * size;
}
