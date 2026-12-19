uniform sampler2D roof_map : filter_nearest, repeat_disable;
uniform vec2 roof_origin;
uniform float weather_time = 0.0;

float roof_height(vec2 xz) {
    vec2 cell = floor(xz) - roof_origin;
    if (any(lessThan(cell, vec2(0.0))) || any(greaterThanEqual(cell, vec2(33.0)))) {
        return -1.0;
    }
    return texelFetch(roof_map, ivec2(cell), 0).r;
}

float open_surface(vec3 p, vec3 eye) {
    float fade = 1.0 - smoothstep(10.0, 14.5, distance(p, eye));
    if (fade <= 0.0) return 0.0;
    float h = roof_height(p.xz);
    return h > 0.0 && abs(p.y - h) < 0.025 ? fade : 0.0;
}
