// The cube mesh spans [-0.5, 0.5]. Measure edge widths in pixels on each visible face.
struct Guide {
    @builtin(position) clip: vec4f,
    @location(0) local: vec3f,
    @location(1) @interpolate(flat) normal: vec3f,
    @location(2) @interpolate(flat) flags: vec2f,
}

@vertex fn guide_vertex(@location(0) point: vec3f, @location(1) normal: vec3f,
    @location(3) a: vec4f, @location(4) b: vec4f, @location(5) c: vec4f,
    @location(6) flags: vec4f) -> Guide {
    let p = vec4f(point, 1.);
    let ray = vec3f(dot(a,p), dot(b,p), dot(c,p));
    var clip = camera.clip * vec4f(ray, 1.);
    // Resolve equal-depth rounding against the selected surface in reverse Z.
    clip.z *= 1.00002;
    return Guide(clip, point, normal, flags.xy);
}

@fragment fn guide(v: Guide, @builtin(front_facing) front: bool) -> Shaded {
    let edge = (0.5 - abs(v.local)) / max(fwidth(v.local), vec3f(0.00001));
    let pixels = edge + abs(v.normal) * 10000.;
    let d = min(pixels.x, min(pixels.y, pixels.z));
    let line = 1. - smoothstep(1.0, 1.8, d);
    let border = 1. - smoothstep(2.0, 2.8, d);
    // A blocked destination can surround the eye. Show its inner faces only in that case.
    if front == (v.flags.y > 0.5) { discard; }
    if v.flags.x == 0. {
        return overlay(mix(vec3f(0.006), vec3f(1.48, 1.38, 1.12), line), border * 0.90);
    }
    let blocked = v.flags.x < 0.;
    let tint = select(vec3f(0.016, 1.17, 0.59), vec3f(1.55, 0.074, 0.03), blocked);
    let band = fract((v.clip.x + v.clip.y) / 22.);
    let hatch = select(0., 0.032, blocked && band < 0.12);
    let shade = 0.73 + dot(v.normal, vec3f(0.11,0.24,-0.08));
    let rim = 1. - smoothstep(0., 28., d);
    let fill = select(0.042, 0.014, blocked) + hatch + rim * 0.064;
    return overlay(tint * mix(shade, 1., line), mix(fill, 0.94, line));
}
