// Local blade vertices share world-space wind, even across rotated instances.
struct Sprig {
    @builtin(position) clip: vec4f,
    @location(0) color: vec3f,
    @location(1) direct:vec3f,
    @location(2) ray:vec3f,
    @location(3) normal:vec3f,
}
fn turn_leaf(p: vec3f, sc: vec2f) -> vec3f {
    return vec3f(sc.y * p.x + sc.x * p.z, length(sc) * p.y, sc.y * p.z - sc.x * p.x);
}

@vertex fn sprout(@location(0) local: vec3f, @location(1) normal: vec3f, @location(2) pigment: vec4f,
                  @location(3) anchor: vec4f, @location(4) variation: vec4f) -> Sprig {
    let v4 = enabled(128u);
    let crown = anchor.w < 0.0;
    let flexible = anchor.w != 0.0;
    let delta = anchor.xyz - camera.eye_srgb.xyz;
    let limit = select(40.0, 42.0, crown) + 4.0 * variation.z;
    let end = select(46.0, limit, v4);
    let size = 1.0 - smoothstep(end - select(14.0, 18.0, v4), end, length(delta));
    var position = turn_leaf(local, variation.xy);
    if flexible {
        let phase = variation.z * 6.2831853;
        let time = camera.material.z;
        let gust = sin(time * 1.57 + dot(anchor.xz, vec2f(0.68, 0.33)) + phase * 0.3);
        let flutter = sin(time * 3.77 + phase);
        let bend = abs(anchor.w) * pigment.a * length(variation.xy) * (0.74 * gust + 0.26 * flutter);
        position += normalize(vec3f(0.92, 0.0, 0.39)) * bend;
    }
    let clip = camera.clip * vec4f(delta + position * size, 1.0);
    var n = normalize(turn_leaf(normal, variation.xy));
    var base = pigment.rgb * mix(vec3f(0.77, 0.87, 0.98), vec3f(1.19, 1.08, 0.83), variation.w);
    var back = select(vec3f(0.0), vec3f(0.38), flexible);
    if v4 && flexible {
        n = normalize(n + vec3f(0.0, select(0.24, 0.42, crown), 0.0));
        base *= select(1.08, 1.18, crown);
        back = vec3f(0.72, 0.78, 0.54);
    }
    let facing = dot(n, normalize(camera.toward.xyz));
    let direct = camera.direct.xyz * (vec3f(max(0.0, facing)) + back * max(0.0, -facing));
    let fill = camera.fill.xyz * (0.77 + 0.23 * n.y);
    return Sprig(clip, base * fill, base * direct, delta + position * size, select(-n,n,facing>=0.));
}

@fragment fn foliage(v: Sprig) -> @location(0) vec4f {
    return vec4f(display(v.color + v.direct * sunlight(v.ray,v.normal)), 1.0);
}
