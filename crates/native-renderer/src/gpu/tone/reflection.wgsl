// One ray per 2x2 block. Store a signed lighting correction and the
// receiver's view depth for edge-aware reconstruction.
@group(0) @binding(4) var reflections: texture_2d<f32>;

fn trace(origin: vec3f, ray: vec3f, p: vec2i, size: vec2i) -> vec3f {
    let a = camera.clip * vec4f(origin, 1.);
    let v = camera.clip * vec4f(ray, 0.);
    let reach = min(16., (a.w - 0.05) / max(0.00001, -v.w));
    let b = a + v * reach;
    let travel = (b.xy / b.w - a.xy / a.w) * vec2f(0.5, -0.5) * vec2f(size);
    let span = max(abs(travel.x), abs(travel.y));
    if span < 3. || reach <= 0.05 { return vec3f(0.); }
    let step = clamp(span / 48., 1., 5.) / span;
    // Reciprocal view depth interpolates linearly in screen space.
    var last = a.w;
    for (var i = 1; i <= 48; i++) {
        let t = f32(i) * step;
        if t > 1. { break; }
        let pixel = vec2f(p) + vec2f(0.5) + travel * t;
        if any(pixel < vec2f(0.)) || any(pixel >= vec2f(size)) { break; }
        let z = 1. / mix(1. / a.w, 1. / b.w, t);
        let surface = 0.05 / max(textureLoad(opaque_depth, vec2i(pixel), 0), 1e-6);
        let front = min(last, z);
        let back = max(last, z);
        last = z;
        let meters = reach * t * z / b.w;
        if meters < 0.06 || back < surface { continue; }
        // Stop at the first foreground discontinuity. Do not reflect an
        // unrelated object further down the ray through the silhouette.
        if front - surface > 0.2 { break; }
        let edge = min(pixel, vec2f(size) - pixel);
        let confidence = smoothstep(0., 0.15, meters)
            * (1. - smoothstep(0.65, 1., max(meters / 16., f32(i) / 48.)))
            * smoothstep(0., 12., min(edge.x, edge.y));
        let hit = textureLoad(scene, vec2i(pixel), 0).rgb;
        return confidence * (min(hit, vec3f(4.)) - sky_color(ray, false));
    }
    return vec3f(0.);
}

@fragment fn reflection(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let size = vec2i(textureDimensions(opaque_depth));
    let p = vec2i(pixel.xy) * 2 + vec2i(1);
    if any(p >= size - 1) || textureLoad(ambient_light, p, 0).a >= 1. { return vec4f(0.); }
    let depth = textureLoad(opaque_depth, p, 0);
    if depth <= 0.05 / 32. { return vec4f(0.); }
    let origin = position_at(p, size);
    let normal = surface_normal(p, origin, size);
    if dot(normal,normal) < 0.5 { return vec4f(0.); }
    let ray = reflect(normalize(origin), normal);
    let fade = 1. - smoothstep(16., 32., length(origin));
    return vec4f(trace(origin, ray, p, size) * fade, 0.05 / depth);
}

fn slope(p: vec2i, offset: vec2i, depth: f32) -> f32 {
    let a = depth - textureLoad(opaque_depth, p - offset, 0);
    let b = textureLoad(opaque_depth, p + offset, 0) - depth;
    return select(a, b, abs(a) > abs(b));
}

fn reconstruct(p: vec2i, depth: f32) -> vec3f {
    let size = vec2i(textureDimensions(opaque_depth));
    if any(p <= vec2i(0)) || any(p >= size - 1) { return vec3f(0.); }
    // Predict the reverse depth at each tap on the local plane. A fixed
    // depth window would reject alternating scanlines on grazing surfaces.
    let gradient = vec2f(slope(p, vec2i(1,0), depth), slope(p, vec2i(0,1), depth));
    let q = (vec2f(p) - 1.) * 0.5;
    let base = vec2i(floor(q));
    let f = fract(q);
    var sum = vec3f(0.);
    var total = 0.;
    for (var i = 0; i < 4; i++) {
        let offset = vec2i(i & 1, i >> 1);
        let point = base + offset;
        if any(point < vec2i(0)) || any(point >= vec2i(textureDimensions(reflections))) { continue; }
        let sample = textureLoad(reflections, point, 0);
        let factors = mix(1. - f, f, vec2f(offset));
        let predicted = depth + dot(gradient, vec2f(point * 2 + vec2i(1) - p));
        let weight = factors.x * factors.y * (1. - smoothstep(0.01,0.05,abs(sample.a * predicted / 0.05 - 1.)));
        sum += sample.rgb * weight;
        total += weight;
    }
    return sum / max(0.5, total);
}

fn glossy(pixel: vec4f) -> vec4f {
    let p = vec2i(pixel.xy);
    let color = textureLoad(scene, p, 0);
    let diffuse = textureLoad(ambient_light, p, 0);
    var lit = color.rgb - min(color.rgb, diffuse.rgb) * occlusion(p);
    let depth = textureLoad(opaque_depth, p, 0);
    if diffuse.a < 1. && depth > 0.05 / 32. {
        lit += reconstruct(p, depth) * ((1. - diffuse.a) * 0.26);
    }
    return mapped(vec4f(lit, color.a));
}

@fragment fn hardware_glossy(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return glossy(pixel);
}

@fragment fn manual_glossy(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return encode_srgb(glossy(pixel));
}
