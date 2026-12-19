shader_type spatial;
render_mode cull_disabled, diffuse_burley, specular_disabled;

uniform float bend = 0.0;
uniform bool v4_enabled = true;
uniform bool crown = false;

void vertex() {
    vec3 anchor = MODEL_MATRIX[3].xyz;
    // Use the main camera even in shadow passes. Shrink the whole instance
    // around its anchor, never individual vertices around the camera.
    float distance_m = distance(anchor, MAIN_CAM_INV_VIEW_MATRIX[3].xyz);
    float size = 1.0 - smoothstep(32.0, 46.0, distance_m);
    if (v4_enabled) {
        // Stable per anchor across reordering, shadows and section rebuilds.
        // Ground detail ends at 40..44 m, crowns at 42..46 m.
        float end_m = (crown ? 42.0 : 40.0) + 4.0 * INSTANCE_CUSTOM.r;
        size = 1.0 - smoothstep(end_m - 18.0, end_m, distance_m);
    }
    if (bend > 0.0) {
        float phase = INSTANCE_CUSTOM.r * TAU;
        float gust = sin(TIME * 1.57 + dot(anchor.xz, vec2(0.68, 0.33)) + phase * 0.3);
        float flutter = sin(TIME * 3.77 + phase);
        // Project world wind into the rotated, uniformly scaled instance.
        vec3 wind = transpose(MODEL_NORMAL_MATRIX) * vec3(0.92, 0.0, 0.39);
        VERTEX += normalize(wind) * bend * COLOR.a * (0.74 * gust + 0.26 * flutter);
    }
    VERTEX *= size;
    COLOR.rgb *= mix(vec3(0.77, 0.87, 0.98), vec3(1.19, 1.08, 0.83), INSTANCE_CUSTOM.g);
}

void fragment() {
    ALBEDO = COLOR.rgb;
    ROUGHNESS = 0.94;
    BACKLIGHT = COLOR.rgb * (bend > 0.0 ? 0.38 : 0.0);
    if (v4_enabled && bend > 0.0) {
        // Approximate a spray of leaves with a softly sky-facing normal.
        // Keep shadowed foliage dependent on incident light.
        vec3 sky = VIEW_MATRIX[1].xyz;
        NORMAL = normalize(NORMAL + sky * (crown ? 0.42 : 0.24));
        ALBEDO *= crown ? 1.18 : 1.08;
        BACKLIGHT = ALBEDO * vec3(0.72, 0.78, 0.54);
    }
}
