shader_type spatial;
render_mode blend_mix, cull_disabled, depth_draw_never, unshaded, shadows_disabled;
#include "res://materials/weather.gdshaderinc"

uniform int kind;
uniform float wind;
varying vec3 point_world;
varying float opacity;

vec3 seeds(float id) {
    vec3 p = fract(vec3(id) * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.xxy + p.yxx) * p.zyx);
}

void vertex() {
    vec3 a = seeds(float(INSTANCE_ID + 1));
    vec3 b = seeds(float(INSTANCE_ID + 9013));
    vec3 eye = CAMERA_POSITION_WORLD;
    vec3 p = a * vec3(32.0, 16.0, 32.0);
    vec3 right = INV_VIEW_MATRIX[0].xyz;
    vec3 up = INV_VIEW_MATRIX[1].xyz;
    vec2 q = UV - 0.5;
    float impact = weather_time * 2.0 + b.z;
    float age = fract(impact);
    // All trajectories repeat exactly after 64 world seconds. Wind changes
    // the gust amplitude without multiplying absolute time by a changing rate.
    float phase = 6.2831853 * (weather_time / 64.0 * (6.0 + floor(b.x * 5.0)) + a.y);
    vec2 gust = vec2(sin(phase), cos(phase)) * wind;
    if (kind != 2) {
        float speed = kind == 0 ? 7.0 + floor(b.z * 12.0) * 0.25 : 0.75 + floor(b.z * 4.0) * 0.25;
        p.y -= speed * weather_time;
        p.xz += vec2(1.0, 0.5) * weather_time + gust * (kind == 0 ? 0.55 : 1.35);
        p.y = eye.y + mod(p.y - eye.y + 8.0, 16.0) - 8.0;
    } else {
        p.xz += seeds(float(INSTANCE_ID + 1) + mod(floor(impact), 128.0) * 773.0).xz * 7.0;
    }
    p.xz = eye.xz + mod(p.xz - eye.xz + 16.0, 32.0) - 16.0;
    float h = roof_height(p.xz);
    if (kind == 2) {
        p.y = h + 0.008;
    }
    float d = distance(p, eye);
    opacity = smoothstep(0.85, 2.2, d) * (1.0 - smoothstep(10.0, 14.5, d));
    if (h < 0.0 || p.y <= h || (kind == 2 && h == 0.0)) opacity = 0.0;
    if (kind != 2) opacity *= 1.0 - smoothstep(6.0, 8.0, abs(p.y - eye.y));
    if (kind == 0) {
        vec3 fall = vec3(1.0 + gust.y * 0.45, -8.5, 0.5 - gust.x * 0.45);
        vec3 side = cross(fall, INV_VIEW_MATRIX[2].xyz);
        side /= max(length(side), 0.001);
        p += side * q.x * (0.009 + d * 0.001) + fall * q.y * (0.017 + b.y * 0.012);
        opacity *= 0.26;
    } else if (kind == 1) {
        p += (right * q.x + up * q.y) * (0.018 + b.y * 0.024);
        opacity *= 0.67 + 0.12 * sin(phase * 3.0);
    } else {
        // A tiny ballistic droplet above the impact point.
        p += right * sign(b.x - 0.5) * age * 0.16;
        p.y += 0.52 * age - 1.226 * age * age;
        p += (right * q.x + up * q.y) * 0.034;
        opacity *= 0.58 * (1.0 - smoothstep(0.22, 0.42, age));
    }
    point_world = p;
    VERTEX = p - eye;
}

void fragment() {
    float h = roof_height(point_world.xz);
    if (opacity <= 0.0 || h < 0.0 || point_world.y <= h ||
        (kind == 2 && (h == 0.0 || point_world.y > h + 0.12))) discard;
    vec2 q = UV * 2.0 - 1.0;
    float coverage = 1.0 - smoothstep(0.12, 1.0, dot(q, q));
    ALBEDO = kind == 1 ? vec3(0.83, 0.89, 0.96) : vec3(0.55, 0.67, 0.76);
    ALPHA = opacity * coverage;
}
