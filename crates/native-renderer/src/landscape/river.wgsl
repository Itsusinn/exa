// Use the fixed low sun from menu_landscape.gd. All three passes share foliage time.
struct Frame {
    clip: mat4x4f,
    light: mat4x4f,
    eye: vec3f,
    time: f32,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow: texture_depth_2d;
@group(0) @binding(2) var comparison: sampler_comparison;
@group(0) @binding(3) var image: texture_2d<f32>;
@group(0) @binding(4) var linear_filter: sampler;

const sun = vec3f(-0.808, 0.438, 0.394);
const warmth = vec3f(1.0, 0.74, 0.43);
const flip = vec3f(1., -1., 1.);

struct Vertex {
    @location(0) p: vec3f,
    @location(1) normal: vec3f,
    @location(2) tint: vec3f,
    @location(3) material: vec2f,
}
struct Surface {
    @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) normal: vec3f,
    @location(2) tint: vec3f,
    @location(3) @interpolate(flat) kind: u32,
}

fn wind(v: Vertex) -> vec3f {
    let phase = dot(v.p.xz, vec2f(0.91, 1.43)) + frame.time * 1.75;
    let gust = 0.66 * sin(phase) + 0.32 * sin(phase * 1.8 + v.p.z);
    return v.p + v.material.y * vec3f(gust, -0.13 * abs(gust), 0.24 * cos(phase));
}

@vertex fn sunlight(v: Vertex) -> @builtin(position) vec4f {
    return frame.light * vec4f(wind(v), 1.);
}

fn project(v: Vertex, scale: vec3f) -> Surface {
    let p = wind(v);
    return Surface(frame.clip * vec4f(p * scale, 1.), p, v.normal, v.tint, u32(v.material.x));
}

@vertex fn mirrored(v: Vertex) -> Surface {
    return project(v, flip);
}

@vertex fn camera(v: Vertex) -> Surface {
    return project(v, vec3f(1.));
}

// Lattice noise and cloud projection ported from daylight_sky.gdshader.
fn hash(p: vec2f) -> f32 {
    var q = fract(p.xyx * vec3f(0.1031, 0.11369, 0.13787));
    q += vec3f(dot(q, q.yzx + 19.19));
    return fract((q.x + q.y) * q.z);
}

fn field(p: vec2f) -> f32 {
    let a = floor(p);
    let f = smoothstep(vec2f(0.), vec2f(1.), fract(p));
    return mix(mix(hash(a), hash(a + vec2f(1., 0.)), f.x),
               mix(hash(a + vec2f(0., 1.)), hash(a + 1.), f.x), f.y);
}

fn billows(uv: vec2f) -> f32 {
    var p = uv;
    var value = 0.;
    var weight = 0.52;
    for (var i = 0; i < 5; i++) {
        value += weight * field(p);
        p = mat2x2f(1.6, 1.2, -1.2, 1.6) * p + vec2f(3.7, 13.9);
        weight *= 0.5;
    }
    return value;
}

fn sky(ray: vec3f) -> vec3f {
    let h = max(0., ray.y);
    let blue = mix(vec3f(0.79, 0.83, 0.86), vec3f(0.062, 0.215, 0.48), 1. - exp(-6. * h));
    let p = ray.xz / (h + 0.24);
    let cloud = billows(p * vec2f(2.8, 3.6) + vec2f(7.2, -3.8));
    let cover = smoothstep(0.48, 0.69, cloud) * smoothstep(0.01, 0.19, h);
    let color = mix(vec3f(1.18, 1.08, 0.94), vec3f(0.55, 0.68, 0.83), smoothstep(0.58, 0.82, cloud));
    return mix(blue, color, cover) + warmth * 0.14 * pow(max(0., dot(ray, sun)), 8.);
}

fn visibility(p: vec3f, n: vec3f) -> f32 {
    let light = (frame.light * vec4f(p + n * 0.014, 1.)).xyz;
    let uv = light.xy * vec2f(0.5, -0.5) + 0.5;
    let edge = max(abs(light.x), abs(light.y));
    if edge >= 1. || light.z < 0. || light.z > 1. { return 1.; }
    var value = 0.;
    let texel = 1. / vec2f(textureDimensions(shadow));
    for (var i = -1; i <= 1; i++) {
        for (var j = -1; j <= 1; j++) {
            value += textureSampleCompareLevel(shadow, comparison, uv + vec2f(f32(i), f32(j)) * texel, light.z - 0.00012);
        }
    }
    return mix(value / 9., 1., smoothstep(0.91, 1., edge));
}

fn finish(rgb: vec3f) -> vec3f {
    // Preserve brushed highlights and snow tones in the shoulder. The attachment converts linear to sRGB.
    return clamp(rgb * (1. + rgb * 0.22) / (0.8 + rgb), vec3f(0.), vec3f(1.));
}

fn shade(s: Surface, eye: vec3f) -> vec3f {
    let p = s.p;
    let v = normalize(eye - p);
    if s.kind == 9u { return finish(sky(-v)); }
    let n = normalize(s.normal);
    let grain = select(vec2f(p.x + p.z, p.y), p.xz, abs(n.y) > 0.5);
    var base = s.tint;
    if s.kind == 1u || s.kind == 2u || s.kind == 3u || s.kind == 7u {
        let uv = select(grain, vec2f(p.x + p.z, p.y * 0.12), s.kind == 3u);
        base *= 0.57 + field(uv * 3.7) * 0.46 + field(uv * 26.) * 0.39;
        if s.kind == 7u {
            let row = floor(p.y * 4.);
            let block = vec2f((p.x + p.z) * 1.65 + row * 0.5, p.y * 4.);
            let joint = abs(fract(block) - 0.5);
            if abs(n.y) < 0.5 { base *= 1. - 0.46 * smoothstep(0.44, 0.5, max(joint.x, joint.y)); }
        }
    }
    if s.kind == 4u {
        base *= 0.72 + 0.3 * field(grain * 3.5) + 0.29 * field(grain * 17.);
    }
    let shadowing = visibility(p, n);
    var cosine = max(dot(n, sun), 0.);
    if s.kind == 4u { cosine = 0.14 + 0.86 * abs(dot(n, sun)); }
    let ambient = mix(vec3f(0.07, 0.085, 0.09), vec3f(0.33, 0.43, 0.59), n.y * 0.5 + 0.5);
    var color = base * (ambient + warmth * 2.12 * cosine * shadowing);
    if s.kind == 0u { color *= 1.7; }
    if s.kind == 5u || s.kind == 6u {
        let r = reflect(-v, n);
        let horizon = smoothstep(-0.19, 0.22, r.y);
        let env = mix(vec3f(0.14, 0.16, 0.145), vec3f(0.75, 0.85, 1.), horizon);
        let spec = pow(max(0., dot(r, sun)), 18.);
        let brush = field(vec2f((p.x + p.z) * 5., p.y * 45.));
        let fresnel = pow(1. - clamp(dot(v, n), 0., 1.), 4.);
        color = color * 0.68 + base * env * (0.39 + fresnel) + warmth * spec * shadowing * 2.6;
        color *= 0.91 + 0.16 * brush;
    }
    // Shoreline wetness and contact occlusion at tank foundations.
    if s.kind == 1u { color *= mix(0.38, 1., smoothstep(0., 0.28, p.y)); }
    if s.kind == 5u { color *= mix(0.44, 1., smoothstep(1.5, 1.98, p.y)); }
    let fog = pow(clamp((distance(p, eye) - 16.) / 100., 0., 1.), 1.08);
    return finish(mix(color, vec3f(0.51, 0.655, 0.83), fog * 0.86));
}

@fragment fn reflection(s: Surface) -> @location(0) vec4f {
    if s.p.y < 0. && s.kind != 9u { discard; }
    return vec4f(shade(s, frame.eye * flip), 1.);
}

fn water(s: Surface) -> vec3f {
    let p = s.p;
    let t = frame.time;
    let a = field(p.xz * vec2f(1.4, 7.2) + vec2f(0.17, 0.65) * t) - 0.5;
    let b = field(p.xz * vec2f(4.1, 14.3) - vec2f(0.38, 0.9) * t) - 0.5;
    let wave = a + b * 0.55 + 0.13 * sin(p.z * 9. + p.x * 2. + t);
    let n = normalize(vec3f(b * 0.09, 1., wave * 0.19));
    let eye = normalize(frame.eye - p);
    let uv = (frame.clip * vec4f(p, 1.)).xy * s.clip.w * vec2f(0.5, -0.5) + 0.5;
    let reflected = textureSampleLevel(image, linear_filter, uv + n.xz * vec2f(0.08, 0.27), 0.).rgb;
    let weight = 0.32 + 0.65 * pow(1. - max(0., dot(n, eye)), 3.);
    let shade_factor = visibility(p, vec3f(0., 1., 0.));
    let river = s.tint * (0.47 + 0.45 * shade_factor + 0.24 * wave);
    return mix(river, reflected, weight) + vec3f(0.23, 0.32, 0.33) * smoothstep(0.54, 0.83, wave);
}

@fragment fn lit(s: Surface) -> @location(0) vec4f {
    if s.kind == 8u { return vec4f(water(s), 1.); }
    return vec4f(shade(s, frame.eye), 1.);
}
