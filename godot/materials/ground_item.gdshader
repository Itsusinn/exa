shader_type spatial;

// Same local motion as ItemVisual, independent of the instance translation.
uniform vec3 center;
uniform float metallic;
uniform float roughness;

void vertex() {
	float phase = TIME * 0.65;
	float c = cos(phase);
	float s = sin(phase);
	mat3 spin = mat3(vec3(c, 0.0, -s), vec3(0.0, 1.0, 0.0), vec3(s, 0.0, c));
	VERTEX = spin * ((VERTEX - center) * 0.38);
	VERTEX.y += 0.28 + 0.028 * sin(3.0 * phase);
	NORMAL = spin * NORMAL;
	// Match StandardMaterial3D.vertex_color_is_srgb.
	if (!OUTPUT_IS_SRGB) {
		COLOR.rgb = mix(pow((COLOR.rgb + 0.055) / 1.055, vec3(2.4)),
			COLOR.rgb / 12.92, lessThanEqual(COLOR.rgb, vec3(0.04045)));
	}
}

void fragment() {
	ALBEDO = COLOR.rgb;
	METALLIC = metallic;
	ROUGHNESS = roughness;
}
