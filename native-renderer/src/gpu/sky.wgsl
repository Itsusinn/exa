// Linear radiance from the synchronized R7 sky. No local clock or camera translation.
fn lattice(p: vec2f) -> f32 {
    let q = fract(p.xyx * vec3f(0.1031, 0.11369, 0.13787));
    let r = q + vec3f(dot(q, q.yzx + vec3f(19.19)));
    return fract((r.x + r.y) * r.z);
}

fn field(p: vec2f) -> f32 {
    let cell = floor(p);
    let f = smoothstep(vec2f(0), vec2f(1), fract(p));
    return mix(mix(lattice(cell), lattice(cell + vec2f(1, 0)), f.x),
        mix(lattice(cell + vec2f(0, 1)), lattice(cell + vec2f(1)), f.x), f.y);
}

fn billows(start: vec2f) -> f32 {
    let turn = mat2x2f(vec2f(1.6, 1.2), vec2f(-1.2, 1.6));
    var p = start;
    var sum = 0.0;
    var weight = 0.52;
    for (var i = 0; i < 5; i++) {
        sum += weight * field(p);
        p = turn * p + vec2f(3.7, 13.9);
        weight *= 0.5;
    }
    return sum;
}

fn stars(ray: vec3f) -> f32 {
    let p = ray.xz * 194.0 / (1.0 + ray.y);
    let cell = floor(p);
    let seed = lattice(cell);
    let center = vec2f(0.25) + 0.5 * vec2f(lattice(cell + vec2f(17)), lattice(cell - vec2f(31)));
    let point = 1.0 - smoothstep(0.0, 0.26, length(fract(p) - center));
    return point * smoothstep(0.976, 1.0, seed) * smoothstep(0.08, 0.45, ray.y);
}

fn atmosphere(ray: vec3f, facing: f32, detail: bool) -> vec3f {
    let day = camera.solar_day.w;
    let storm = camera.clouds.w;
    let sunward = max(facing, 0.0);
    let amber = camera.fog_dusk.w * (0.22 + 0.78 * pow(sunward, 4.0)) * (1.0 - storm);
    var rim = mix(vec3f(0.062, 0.089, 0.156), vec3f(0.596, 0.665, 0.712), day);
    rim = mix(rim, vec3f(1.04, 0.299, 0.103), amber);
    rim = mix(rim, vec3f(0.073, 0.088, 0.115) + day * vec3f(0.29, 0.32, 0.35), storm);
    if ray.y < 0.0 {
        let ground = mix(vec3f(0.025, 0.034, 0.055), vec3f(0.066, 0.076, 0.061), day);
        return mix(rim, ground, 1.0 - exp(12.0 * ray.y));
    }
    let zenith = mix(vec3f(0.009, 0.019, 0.052), vec3f(0.101, 0.246, 0.477), day);
    var sky_rgb = mix(rim, zenith, 1.0 - exp(-3.7 * ray.y));
    if detail {
        if day < 0.4 {
            sky_rgb += vec3f(0.54, 0.65, 0.78) * stars(ray) * (1.0 - smoothstep(0.0, 0.4, day));
        }
        let p = ray.xz / (ray.y + 0.24);
        let drift = camera.clouds.xy;
        let veil = smoothstep(0.50, 0.77, billows(p * vec2f(1.7, 6.2) + vec2f(23) + drift * 0.42));
        let density = billows(p * vec2f(2.8, 3.6) + vec2f(7.2, -3.8) + drift);
        let cover = smoothstep(0.49, 0.68, density + 0.48 * camera.clouds.z);
        let fade = smoothstep(0.025, 0.24, ray.y);
        var cloud = mix(vec3f(0.85, 0.86, 0.85), vec3f(0.45, 0.54, 0.65), smoothstep(0.56, 0.83, density));
        cloud = mix(vec3f(0.056, 0.077, 0.122), cloud, day);
        cloud = mix(cloud, vec3f(0.92, 0.337, 0.175), amber) * (1.0 - 0.53 * storm);
        sky_rgb = mix(sky_rgb, mix(rim, vec3f(0.78, 0.83, 0.88), day), 0.24 * veil * fade);
        sky_rgb = mix(sky_rgb, cloud, mix(0.82, 1.0, storm) * cover * fade);
    }
    let glow = vec3f(1.0, 0.82, 0.60) * day * (0.14 * pow(sunward, 8.0) + 0.45 * pow(sunward, 120.0))
        + vec3f(0.11, 0.16, 0.25) * (1.0 - day) * pow(max(-facing, 0.0), 90.0);
    return sky_rgb + glow * (1.0 - storm);
}

fn sky_color(ray: vec3f, detail: bool) -> vec3f {
    if camera.toward.w > 0.5 {
        return atmosphere(ray, clamp(dot(ray, camera.solar_day.xyz), -1.0, 1.0), detail);
    }
    let glare = max(0.0, dot(ray, normalize(camera.toward.xyz)));
    return mix(vec3f(0.72, 0.84, 0.92), vec3f(0.14, 0.38, 0.70), sqrt(clamp(ray.y, 0.0, 1.0)))
        + vec3f(1.0, 0.88, 0.65) * (0.22 * pow(glare, 32.0) + pow(glare, 800.0));
}

@fragment fn sky(v: SkyVertex) -> @location(0) vec4f {
    let ray = normalize(v.ray);
    var rgb = sky_color(ray, true);
    if camera.toward.w > 0.5 {
        let facing = dot(ray, camera.solar_day.xyz);
        let sun_disk = smoothstep(cos(0.013), cos(0.0106), facing);
        let moon_disk = smoothstep(cos(0.015), cos(0.012), -facing);
        let sunlight = mix(vec3f(3.5, 0.97, 0.25), vec3f(4.08, 3.55, 2.86), camera.solar_day.w);
        let disks = sunlight * sun_disk + vec3f(1.6, 1.88, 2.2) * moon_disk;
        rgb += disks * smoothstep(-0.012, 0.01, ray.y) * (1.0 - camera.clouds.w);
    }
    return vec4f(display(rgb), 1);
}
