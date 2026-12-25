@group(0) @binding(0) var<uniform> camera: Camera;

struct SkyVertex {
    @builtin(position) clip: vec4f,
    @location(0) ray: vec3f,
}
@vertex fn background(@builtin(vertex_index) i: u32) -> SkyVertex {
    let xy = array<vec2f, 3>(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    let clip = vec4f(xy[i], 0, 1);
    return SkyVertex(clip, (camera.inverse_clip * clip).xyz);
}

@fragment fn sky(v: SkyVertex) -> Shaded {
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
    return shaded(rgb, vec3f(0.));
}

// Match R7 radial depth fog in linear light. Never alter alpha, coverage or depth.
fn horizon(rgb: vec3f, ray: vec3f) -> vec3f {
    let mode = camera.material.y;
    if mode < 0.5 { return rgb; }
    let layered = mode > 1.5;
    let begin = select(320.0, 52.0, layered);
    let meters = length(ray);
    if meters <= begin { return rgb; }
    let t = smoothstep(begin, 1950.0, meters);
    let opacity = select(t*t, 0.68 * pow(t, 0.58), layered);
    let haze = select(vec3f(0.520996, 0.597202, 0.637597), camera.fog_dusk.xyz, camera.toward.w > 0.5);
    let sky_light = sky_color(ray / meters, false);
    let light = select(sky_light, mix(haze, sky_light, 0.74), layered);
    return mix(rgb, light, opacity);
}

struct Surface {
    @builtin(position) clip: vec4f,
    @location(0) normal: vec3f,
    @location(1) color: vec3f,
    @location(2) uv: vec2f,
    @location(3) ao: f32,
    @location(4) @interpolate(flat) pattern: u32,
    @location(5) @interpolate(flat) flags: u32,
    @location(6) ray: vec3f,
}
@vertex fn terrain(@location(0) position: vec3f, @location(1) normal: vec3f,
    @location(2) color: vec3f, @location(3) uv: vec2f, @location(4) ao: f32,
    @location(5) pattern: u32, @location(6) flags: u32) -> Surface {
    let ray = position - camera.eye.xyz;
    return Surface(camera.clip * vec4f(ray, 1), normal, color, uv, ao, pattern, flags, ray);
}

fn corner(bits: u32, shift: u32) -> f32 {
    return 1.0 - 0.18 * f32((bits >> shift) & 3u);
}

@fragment fn solid(v: Surface) -> Shaded {
    let uv = v.uv;
    let bits = v.flags >> 8u;
    let ao = mix(mix(corner(bits, 0u), corner(bits, 2u), uv.x),
                 mix(corner(bits, 6u), corner(bits, 4u), uv.x), uv.y);
    let mask = v.flags >> 16u;
    let edges = vec4f(uv.y, 1.0 - uv.x, 1.0 - uv.y, uv.x);
    let exposed = (vec4u(mask) & vec4u(1, 2, 4, 8)) != vec4u(0);
    let bevel = select(vec4f(0), vec4f(1) - smoothstep(vec4f(0), vec4f(0.024), edges), exposed);
    let edge = max(max(bevel.x, bevel.y), max(bevel.z, bevel.w));

    // Show grain, grit and leaf patterns nearby. Fade detail as it shrinks below a pixel.
    let fade = 1.0 - smoothstep(0.015, 0.075, length(fwidth(uv)));
    let p = v.pattern;
    let grain = sin(uv.x * 73.0 + 2.5 * sin(uv.y * 5.0));
    let cell = floor(uv * 18.0);
    let fleck = fract(52.982 * fract(dot(cell, vec2f(0.0671, 0.00584)))) - 0.5;
    var detail = 0.19 * fleck;
    if p == 1u || p == 12u || p == 5u || p == 6u { detail = 0.09 * grain; }
    if p == 4u || p == 13u || p == 14u { detail = 0.46 * fleck; }
    if p == 2u || p == 8u || p == 9u { detail = 0.31 * fleck; }
    let tag = v.flags & 255u;
    var base = pow(v.color, vec3f(2.2));
    if tag != 255u {
        if (tag & 32u) != 0u { base *= 0.88; }
        if (tag & 128u) != 0u { base *= vec3f(0.96, 1.03, 0.93); }
    }
    let diffuse = max(0.0, dot(v.normal, normalize(camera.toward.xyz)));
    let ambient = camera.fill.xyz * (0.77 + 0.23 * v.normal.y) * indirect(v.ray,v.normal,camera.eye.xyz);
    let light = ambient + camera.direct.xyz * diffuse * sunlight(v.ray,v.normal);
    let diffuse_color = base * mix(v.ao, ao, 0.8) * (1.0 + fade * (detail + 0.18 * edge));
    return shaded(horizon(diffuse_color * light, v.ray), diffuse_color * ambient);
}

@fragment fn water(v: Surface) -> Shaded {
    let ray = normalize(v.ray);
    let grazing = pow(1.0 - abs(dot(ray, v.normal)), 4.0);
    let tilted = rain_normal(v.ray, v.normal);
    let reflected = sky_color(reflect(ray, tilted), true);
    let daylight = select(1.0, camera.solar_day.w, camera.toward.w > 0.5);
    let tint = mix(pow(v.color, vec3f(2.2)) * (0.22 + 0.78 * daylight), reflected, 0.12 + 0.68 * grazing);
    return overlay(horizon(tint, v.ray), 0.53 + 0.34 * grazing);
}
