// Signed heights. Work in eye-relative metres to keep cell boundaries stable.
@group(0) @binding(1) var<storage, read> heights: array<i32, 1089>;

fn roof_height(ray: vec3f) -> f32 {
    let cell = floor((camera.eye_srgb.xz - camera.roof_wind_time.xy) + ray.xz);
    if any(cell < vec2f(0)) || any(cell >= vec2f(33)) { return -1.0; }
    return f32(heights[u32(cell.y) * 33u + u32(cell.x)]);
}

fn open_surface(ray: vec3f) -> f32 {
    let fade = 1.0 - smoothstep(10.0, 14.5, length(ray));
    if fade <= 0.0 { return 0.0; }
    let h = roof_height(ray);
    return select(0.0, fade, h > 0.0 && abs(ray.y + camera.eye_srgb.y - h) < 0.025);
}

fn rain_ring(p: vec2f, span: f32) -> vec2f {
    let cell = floor(p);
    var seed = fract(cell.xyx * vec3f(0.1031, 0.1030, 0.0973));
    seed += vec3f(dot(seed, seed.yzx + vec3f(33.33)));
    let r = fract((seed.xxy + seed.yxx) * seed.zyx);
    let age = fract(camera.roof_wind_time.w * 1.25 + r.z);
    let v = fract(p) - vec2f(0.5) + (r.xy - vec2f(0.5)) * 0.32;
    let radius = length(v);
    let wave = (radius - age * 0.28) * 55.0;
    let weight = smoothstep(0.0, 0.09, age) * (1.0 - smoothstep(0.35, 1.0, age))
        * (1.0 - smoothstep(0.27, 0.335, radius)) * (1.0 - smoothstep(0.015, 0.065, span));
    return v / max(radius, 0.012) * sin(wave) * exp(-0.14 * wave * wave) * weight;
}

fn rain_normal(ray: vec3f, n: vec3f) -> vec3f {
    let span = length(fwidth(ray.xz));
    if camera.wet_rain_grid_water.w > 0.5 && camera.wet_rain_grid_water.y > 0.0 && n.y > 0.99 {
        let strength = camera.wet_rain_grid_water.y * open_surface(ray);
        if strength > 0.0 {
            let grid = (camera.eye_srgb.xz + ray.xz) * 1.3;
            let tilt = strength * 0.115 * (rain_ring(grid, span) + rain_ring(grid + vec2f(0.48, 0.53), span));
            return normalize(n + vec3f(tilt.x, 0, tilt.y));
        }
    }
    return n;
}

struct Drop {
    @builtin(position) clip: vec4f,
    @location(0) ray: vec3f,
    @location(1) q: vec2f,
    @location(2) opacity: f32,
    @location(3) @interpolate(flat) kind: u32,
}

fn seeds(id: f32) -> vec3f {
    var p = fract(id * vec3f(0.1031, 0.1030, 0.0973));
    p += vec3f(dot(p, p.yxz + vec3f(33.33)));
    return fract((p.xxy + p.yxx) * p.zyx);
}

// Fixed ranges for the three independent batches. Wrap in world space every 64 game seconds.
@vertex fn drop_vertex(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> Drop {
    let corners = array<vec2f, 6>(vec2f(-1,-1), vec2f(1,-1), vec2f(1,1), vec2f(-1,-1), vec2f(1,1), vec2f(-1,1));
    let q = corners[vertex] * 0.5;
    let kind = select(select(0u, 1u, instance >= 8192u), 2u, instance >= 12288u);
    let id = f32(instance - array<u32,3>(0u,8192u,12288u)[kind]);
    let a = seeds(id + 1.0);
    let b = seeds(id + 9013.0);
    let time = camera.roof_wind_time.w;
    let eye = camera.eye_srgb.xyz;
    let right = normalize(camera.inverse_clip[0].xyz);
    let up = normalize(camera.inverse_clip[1].xyz);
    let back = -normalize(camera.inverse_clip[3].xyz);
    let impact = time * 2.0 + b.z;
    let age = fract(impact);
    let phase = 6.2831853 * (time / 64.0 * (6.0 + floor(b.x * 5.0)) + a.y);
    let gust = vec2f(sin(phase), cos(phase)) * camera.roof_wind_time.z;
    var horizontal = a.xz * 32.0;
    var y = 0.0;
    if kind != 2u {
        let speed = select(7.0 + floor(b.z * 12.0) * 0.25, 0.75 + floor(b.z * 4.0) * 0.25, kind == 1u);
        y = fract(a.y - (speed * time + eye.y) / 16.0 + 0.5) * 16.0 - 8.0;
        horizontal += vec2f(1.0, 0.5) * time + gust * select(0.55, 1.35, kind == 1u);
    } else {
        horizontal += seeds(id + 1.0 + (floor(impact) % 128.0) * 773.0).xz * 7.0;
    }
    let offset = fract(horizontal / 32.0 - fract(eye.xz / 32.0) + vec2f(0.5)) * 32.0 - vec2f(16);
    var ray = vec3f(offset.x, y, offset.y);
    let h = roof_height(ray);
    if kind == 2u { ray.y = h + 0.008 - eye.y; }
    let d = length(ray);
    var opacity = smoothstep(0.85, 2.2, d) * (1.0 - smoothstep(10.0, 14.5, d));
    if h < 0.0 || ray.y + eye.y <= h || (kind == 2u && h == 0.0) { opacity = 0.0; }
    if kind != 2u { opacity *= 1.0 - smoothstep(6.0, 8.0, abs(ray.y)); }
    if opacity <= 0.0 {
        return Drop(vec4f(0,0,-1,1), ray, q, 0.0, kind);
    }
    if kind == 0u {
        let fall = vec3f(1.0 + gust.y * 0.45, -8.5, 0.5 - gust.x * 0.45);
        let side = cross(fall, back);
        ray += side / max(length(side), 0.001) * q.x * (0.009 + d * 0.001)
            + fall * q.y * (0.017 + b.y * 0.012);
        opacity *= 0.26;
    } else if kind == 1u {
        ray += (right * q.x + up * q.y) * (0.018 + b.y * 0.024);
        opacity *= 0.67 + 0.12 * sin(phase * 3.0);
    } else {
        ray += right * sign(b.x - 0.5) * age * 0.16;
        ray.y += 0.52 * age - 1.226 * age * age;
        ray += (right * q.x + up * q.y) * 0.034;
        opacity *= 0.58 * (1.0 - smoothstep(0.22, 0.42, age));
    }
    return Drop(camera.clip * vec4f(ray, 1), ray, q, opacity, kind);
}

@fragment fn precipitation(drop: Drop) -> @location(0) vec4f {
    let h = roof_height(drop.ray);
    let y = drop.ray.y + camera.eye_srgb.y;
    if drop.opacity <= 0.0 || h < 0.0 || y <= h || (drop.kind == 2u && (h == 0.0 || y > h + 0.12)) {
        discard;
    }
    let coverage = 1.0 - smoothstep(0.12, 1.0, 4.0 * dot(drop.q, drop.q));
    let rgb = select(vec3f(0.55, 0.67, 0.76), vec3f(0.83, 0.89, 0.96), drop.kind == 1u);
    return vec4f(display(rgb), drop.opacity * coverage);
}
