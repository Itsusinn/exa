// Directional fast approximate antialiasing. Only the scene color is filtered.
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var bilinear: sampler;

@vertex fn screen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let xy = vec2f(f32(index & 1u), f32(index >> 1u)) * 4.0 - 1.0;
    return vec4f(xy, 0.0, 1.0);
}

fn color(uv: vec2f) -> vec4f {
    return textureSampleLevel(scene, bilinear, uv, 0.0);
}

fn luma(rgb: vec3f) -> f32 {
    return sqrt(max(dot(rgb, vec3f(0.2126, 0.7152, 0.0722)), 0.0));
}

// Follow the midpoint of a pair of opposite pixels until the edge turns.
// A span that never ends must not blur straight, axis-aligned boundaries.
fn endpoint(at: vec2f, step_uv: vec2f, midpoint: f32, cutoff: f32) -> vec2f {
    for (var i = 1; i <= 8; i++) {
        let change = luma(color(at + f32(i) * step_uv).rgb) - midpoint;
        if abs(change) >= cutoff {
            return vec2f(f32(i), change);
        }
    }
    return vec2f(9.0, 0.0);
}

@fragment fn filter_scene(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let texel = 1.0 / vec2f(textureDimensions(scene));
    let uv = pixel.xy * texel;
    let x = vec2f(texel.x, 0.0);
    let y = vec2f(0.0, texel.y);
    let original = color(uv);
    let c = luma(original.rgb);
    let n = luma(color(uv - y).rgb);
    let s = luma(color(uv + y).rgb);
    let e = luma(color(uv + x).rgb);
    let w = luma(color(uv - x).rgb);
    let hi = max(c, max(max(n, s), max(e, w)));
    let lo = min(c, min(min(n, s), min(e, w)));
    let contrast = hi - lo;
    if contrast < max(0.055, 0.125 * hi) {
        return original;
    }
    let nw = luma(color(uv - x - y).rgb);
    let ne = luma(color(uv + x - y).rgb);
    let sw = luma(color(uv - x + y).rgb);
    let se = luma(color(uv + x + y).rgb);
    let horizontal = 2.0 * abs(n + s - 2.0*c) + abs(nw + sw - 2.0*w) + abs(ne + se - 2.0*e);
    let vertical = 2.0 * abs(w + e - 2.0*c) + abs(nw + ne - 2.0*n) + abs(sw + se - 2.0*s);
    let along_x = horizontal >= vertical;
    let pair = select(vec2f(w, e), vec2f(n, s), along_x);
    let forward = abs(pair.x - c) < abs(pair.y - c);
    let edge = select(pair.x, pair.y, forward);
    let normal = select(x, y, along_x) * select(-1.0, 1.0, forward);
    let tangent = select(y, x, along_x);
    let at = uv + 0.5 * normal;
    let midpoint = 0.5 * (edge + c);
    let cutoff = max(0.001, abs(edge - c) * 0.25);
    let a = endpoint(at, -tangent, midpoint, cutoff);
    let b = endpoint(at, tangent, midpoint, cutoff);
    let near = select(a, b, b.x < a.x);
    let span = select(0.0, 0.5 - near.x / (a.x + b.x), near.y * (c - midpoint) < 0.0);
    let local = (2.0*(n + s + w + e) + nw + ne + sw + se) / 12.0;
    let isolated = smoothstep(0.34, 1.0, abs(local - c) / contrast);
    let offset = max(span, 0.45 * isolated * isolated);
    return vec4f(color(uv + normal * offset).rgb, original.a);
}
