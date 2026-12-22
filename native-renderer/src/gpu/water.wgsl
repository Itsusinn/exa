// World-space waves and bed transmission. Sample only the opaque pass.
@group(2) @binding(4) var bed_depth: texture_depth_2d;

fn slope(p: vec2f, wave: vec2f, phase: f32, strength: f32, footprint: vec2f) -> vec2f {
    let weight = 1.0 - smoothstep(0.7, 2.9, dot(abs(wave), footprint));
    return normalize(wave) * cos(dot(p, wave) + phase) * strength * weight;
}

fn wave_normal(v: Surface) -> vec3f {
    let t = camera.water.x * 6.2831853;
    var p = camera.eye_srgb.xz + v.ray.xz;
    var footprint = fwidth(p);
    p += 0.72 * sin(vec2f(dot(p, vec2f(-0.37, 0.41)), dot(p, vec2f(0.52, 0.25))) + t * vec2f(-0.03, 0.02));
    p += 0.28 * sin(vec2f(dot(p, vec2f(0.81, 1.23)), dot(p, vec2f(-1.17, 0.63))) + t * vec2f(0.05, -0.04))
        + 0.07 * sin(vec2f(dot(p, vec2f(-2.03, 2.51)), dot(p, vec2f(2.31, 1.71))) + t * vec2f(-0.1, 0.15));
    footprint = max(footprint, fwidth(p));
    // Cross the primary swell with a longer train so distant ridges break up.
    let tilt = slope(p, vec2f(3.2, 1.8), -t * 0.25, 0.021, footprint)
             + slope(p, vec2f(0.62, 2.63), t * 0.19, 0.020, footprint)
             + slope(p, vec2f(2.14, -0.81), -t * 0.16, 0.015, footprint)
             + slope(p, vec2f(-1.6, 5.3), t * 0.35, 0.024, footprint)
             + slope(p, vec2f(19.4, 9.5), -t * 0.75, 0.025, footprint)
             + slope(p, vec2f(12.6, -28.7), -t * 0.95, 0.016, footprint)
             + slope(p, vec2f(-34.0, -7.3), t * 1.1, 0.010, footprint);
    let rain = rain_normal(v.ray, v.normal);
    return normalize(rain + vec3f(tilt.x, 0.0, tilt.y) * max(v.normal.y, 0.0));
}

@fragment fn optical(v: Surface) -> @location(0) vec4f {
    let meters = length(v.ray);
    let far = smoothstep(26.0, 48.0, meters);
    let top = max(v.normal.y, 0.0);
    let mask = top * (1.0 - far);
    let normal = normalize(mix(v.normal, wave_normal(v), mask));
    let dx = dpdx(normal);
    let dy = dpdy(normal);
    let variance = dot(dx, dx) + dot(dy, dy);
    let view = -normalize(v.ray);
    let z = textureLoad(bed_depth, vec2i(v.clip.xy), 0);
    // Both samples lie on one ray. For reverse infinite depth their distances are inversely proportional to Z.
    let path = select(20.0, max(0.0, meters * (v.clip.z / max(z, 1e-8) - 1.0)), z > 0.0);
    let deep = smoothstep(0.15, 4.2, path);
    let grazing = pow(1.0 - clamp(dot(normal, view), 0.0, 1.0), 5.0);
    let transmission = exp(-0.52 * path) * (1.0 - grazing);
    let body = mix(vec3f(0.065, 0.235, 0.205), vec3f(0.017, 0.090, 0.122), deep);
    let tint = mix(body, vec3f(0.0685, 0.205, 0.296), far);
    let rough = mix(sqrt(0.036 + min(variance * 3.0, 0.12)), 0.86, far);
    let night = (1.0 - camera.water.y) * mask;
    let specular = mix(0.357, 0.5, far) * (1.0 - 0.70 * night);
    // Retain half the hemispherical fill in open water. The rest comes from the local sky fit.
    let local = camera.water.z >= 0.0;
    let ao = select(1.0, mix(1.0, 0.06 + 0.44 * camera.water.z, mask), local);
    let material = Finish(tint, normal, rough, 0., 0.16 * specular * specular, ao, 1.);
    let ambient = camera.fill.xyz * (0.77 + 0.23 * normal.y) * indirect(v.ray,normal,camera.eye_srgb.xyz);
    let lit = illuminate(material, view, normalize(camera.toward.xyz), camera.direct.xyz * sunlight(v.ray,v.normal), ambient);
    let ray = reflect(-view, normal);
    var reflected = sky_color(ray, true);
    var fill = vec3f(0.0);
    if local {
        let day = camera.solar_day.w;
        let storm = camera.clouds.w;
        let overcast = vec3f(0.073, 0.088, 0.115) + day * vec3f(0.29, 0.32, 0.35);
        let broad = mix(sky_color(ray, false), overcast, storm);
        reflected = mix(broad, reflected, 0.20 * (1.0 - storm)) * camera.water.z;
        fill = body * mix(0.19, 0.37, day) * camera.water.z;
    }
    let sky = reflected * (0.022 + 0.70 * grazing) * camera.water.w;
    return vec4f(display(horizon(lit + (sky + fill) * mask, v.ray)), 1.0 - transmission * mask);
}
