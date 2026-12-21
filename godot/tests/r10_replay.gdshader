shader_type spatial;
render_mode unshaded, cull_back, depth_draw_opaque, fog_disabled;

uniform bool industrial = false;
uniform vec3 albedo_linear;
varying vec3 world_normal;
varying vec3 base_linear;

void vertex() {
	world_normal = MODEL_NORMAL_MATRIX * NORMAL;
	base_linear = industrial ? albedo_linear : CUSTOM0.rgb;
}

void fragment() {
	float light = max(0.0, dot(normalize(world_normal), normalize(vec3(0.45, 0.82, 0.35))));
	ALBEDO = base_linear * (0.35 + 0.65 * light);
}
