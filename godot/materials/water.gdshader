shader_type spatial;
render_mode blend_mix, diffuse_burley, specular_schlick_ggx;
#include "res://materials/weather.gdshaderinc"
uniform float rain_rate = 0.0;
uniform float water_daylight : hint_range(0.0, 1.0) = 1.0;
uniform bool sky_reflection = false;
uniform float probe_fill = 0.0;
uniform vec4 sky_weather; // daylight, storm, twilight and local sky access

// Each ring dies within its jittered cell. Overlap two offset lattices
// so quiet gaps do not line up along block or section boundaries.
vec2 rain_ring(vec2 p, float span) {
    vec2 cell = floor(p);
    vec3 seed = fract(cell.xyx * vec3(0.1031, 0.1030, 0.0973));
    seed += dot(seed, seed.yzx + 33.33);
    vec3 r = fract((seed.xxy + seed.yxx) * seed.zyx);
    float age = fract(weather_time * 1.25 + r.z);
    vec2 v = fract(p) - 0.5 + (r.xy - 0.5) * 0.32;
    float radius = length(v);
    float wave = (radius - age * 0.28) * 55.0;
    float weight = smoothstep(0.0, 0.09, age) * (1.0 - smoothstep(0.35, 1.0, age));
    weight *= (1.0 - smoothstep(0.27, 0.335, radius)) * (1.0 - smoothstep(0.015, 0.065, span));
    return v / max(radius, 0.012) * sin(wave) * exp(-0.14 * wave * wave) * weight;
}

// Forward+ reversed Z. Opaque terrain already emits the submerged faces.
// This pass sees the actual bed, banks and any intervening opaque geometry.
uniform sampler2D scene_depth : hint_depth_texture, filter_nearest, repeat_disable;
varying vec3 world_position;
varying vec3 face_normal;

void vertex() {
    world_position = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
    face_normal = MODEL_NORMAL_MATRIX * NORMAL;
}

// Analytic slopes in metres. Filter each wave before it becomes subpixel.
// Phase uses world XZ on both sides of zero and across section boundaries.
vec2 slope(vec2 p, vec2 wave, float phase, float strength, vec2 footprint) {
    float span = dot(abs(wave), footprint);
    float weight = 1.0 - smoothstep(0.7, 2.9, span);
    return normalize(wave) * cos(dot(p, wave) + phase) * strength * weight;
}

void fragment() {
    vec2 p = world_position.xz;
    vec2 footprint = fwidth(p);
    float top = max(face_normal.y, 0.0);
    // Whole cycles over Godot's default 3600 second TIME rollover.
    float t = TIME * 6.2831853;
    // Bend the wave fronts at metre scales so crossing trains do not
    // form a rigid grid. Keep the same world coordinates across sections.
    p += 0.28 * sin(vec2(dot(p, vec2(0.81, 1.23)), dot(p, vec2(-1.17, 0.63))) + t * vec2(0.05, -0.04))
       + 0.07 * sin(vec2(dot(p, vec2(-2.03, 2.51)), dot(p, vec2(2.31, 1.71))) + t * vec2(-0.1, 0.15));
    footprint = max(footprint, fwidth(p));
    vec2 swell = slope(p, vec2(3.2, 1.8), -t * 0.25, 0.037, footprint)
               + slope(p, vec2(-1.6, 5.3), t * 0.35, 0.024, footprint);
    vec2 ripple = slope(p, vec2(19.4, 9.5), -t * 0.75, 0.025, footprint)
                + slope(p, vec2(12.6, -28.7), -t * 0.95, 0.016, footprint)
                + slope(p, vec2(-34.0, -7.3), t * 1.1, 0.010, footprint);
    vec2 tilt = (swell + ripple) * top;
    if (rain_rate > 0.0 && top > 0.99) {
        float strength = rain_rate * open_surface(world_position, CAMERA_POSITION_WORLD);
        if (strength > 0.0) {
            vec2 grid = world_position.xz * 1.3;
            tilt += strength * 0.115 * (rain_ring(grid, length(footprint))
                    + rain_ring(grid + vec2(0.48, 0.53), length(footprint)));
        }
    }
    vec3 n = normalize(face_normal + vec3(tilt.x, 0.0, tilt.y));
    vec3 view_normal = normalize(mat3(VIEW_MATRIX) * n);
    float variance = dot(dFdx(view_normal), dFdx(view_normal))
                   + dot(dFdy(view_normal), dFdy(view_normal));

    float z = textureLod(scene_depth, SCREEN_UV, 0.0).r;
    vec4 hit = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, z, 1.0);
    // Use ray length, not a vertical depth difference. No hit is optically
    // thick, preventing bright sky leaks through unloaded terrain or cliffs.
    float path = z > 0.0 ? max(length(hit.xyz) / max(hit.w, 0.00001) - length(VERTEX), 0.0) : 20.0;
    float deep = smoothstep(0.15, 4.2, path);
    float grazing = pow(1.0 - clamp(dot(view_normal, VIEW), 0.0, 1.0), 5.0);
    float transmission = exp(-0.52 * path) * (1.0 - grazing);
    float far_fade = smoothstep(26.0, 48.0, length(VERTEX));
    // Keep exposed vertical walls calm and opaque. Approach the legacy
    // distant water tint at the outer edge of the near mesh.
    vec3 body = mix(vec3(0.065, 0.235, 0.205), vec3(0.017, 0.090, 0.122), deep);
    ALBEDO = mix(body, vec3(0.0685, 0.205, 0.296), far_fade);
    ALPHA = 1.0 - transmission * top * (1.0 - far_fade);
    NORMAL = view_normal;
    ROUGHNESS = mix(sqrt(0.036 + min(variance * 3.0, 0.12)), 0.86, far_fade);
    // IOR 1.333. Native GGX handles shadowed sun glints and sky radiance
    // with Schlick Fresnel. Transparent surfaces do not receive opaque SSR.
    // Forward+ indirect specular on transparent water can stay bright even
    // under a dark sky. Fade the correction out with the near wave normals.
    float night = (1.0 - water_daylight) * (1.0 - far_fade);
    SPECULAR = mix(0.357, 0.5, far_fade) * (1.0 - 0.70 * night);
    if (sky_reflection) {
        // Keep the direct shadowed GGX glints. Replace most probe-dependent
        // indirect light by a low-frequency sky fit on the exposed top.
        float day = sky_weather.x;
        float storm = sky_weather.y;
        float facing = clamp(reflect(mat3(INV_VIEW_MATRIX) * (-VIEW), n).y, 0.0, 1.0);
        vec3 horizon = mix(vec3(0.062, 0.089, 0.156), vec3(0.596, 0.665, 0.712), day);
        horizon = mix(horizon, vec3(0.97, 0.38, 0.16), sky_weather.z * 0.38 * (1.0 - storm));
        vec3 zenith = mix(vec3(0.009, 0.019, 0.052), vec3(0.101, 0.246, 0.477), day);
        vec3 sky = mix(zenith, horizon, exp(-3.7 * facing));
        sky = mix(sky, vec3(0.073, 0.088, 0.115) + day * vec3(0.29, 0.32, 0.35), storm);
        float mask = top * (1.0 - far_fade);
        AO = 1.0 - 0.94 * mask;
        ALBEDO *= 1.0 - 0.50 * probe_fill * mask;
        SPECULAR = mix(0.357, 0.5, far_fade);
        EMISSION = mask * sky_weather.w * (sky * (0.022 + 0.70 * grazing) + body * mix(0.19, 0.37, day));
    }
}
