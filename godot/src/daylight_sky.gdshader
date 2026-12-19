shader_type sky;

// Linear radiance. Static, direction-only cloud fields are evaluated once in
// the cubemap pass and shared by the background, indirect light and metals.
float lattice(vec2 p) {
	vec3 q = fract(p.xyx * vec3(0.1031, 0.11369, 0.13787));
	q += dot(q, q.yzx + 19.19);
	return fract((q.x + q.y) * q.z);
}

float field(vec2 p) {
	vec2 cell = floor(p);
	vec2 f = smoothstep(vec2(0.0), vec2(1.0), fract(p));
	return mix(mix(lattice(cell), lattice(cell + vec2(1.0, 0.0)), f.x),
			mix(lattice(cell + vec2(0.0, 1.0)), lattice(cell + vec2(1.0)), f.x), f.y);
}

float billows(vec2 p) {
	mat2 turn = mat2(vec2(1.6, 1.2), vec2(-1.2, 1.6));
	float sum = 0.0;
	float weight = 0.52;
	for (int i = 0; i < 5; i++) {
		sum += weight * field(p);
		p = turn * p + vec2(3.7, 13.9);
		weight *= 0.5;
	}
	return sum;
}

vec3 daylight(vec3 ray, float alignment) {
	vec3 horizon = vec3(0.596, 0.665, 0.712);
	if (ray.y < 0.0) {
		return mix(horizon, vec3(0.066, 0.076, 0.061), 1.0 - exp(12.0 * ray.y));
	}
	vec3 blue = mix(horizon, vec3(0.101, 0.246, 0.477), 1.0 - exp(-3.7 * ray.y));
	vec3 glow = vec3(1.0, 0.82, 0.60) * (0.14 * pow(alignment, 8.0) + 0.45 * pow(alignment, 120.0));
	// A curved projection limits compression and shimmer at grazing angles.
	vec2 p = ray.xz / (ray.y + 0.24);
	float veil = smoothstep(0.50, 0.77, billows(p * vec2(1.7, 6.2) + 23.0));
	float density = billows(p * vec2(2.8, 3.6) + vec2(7.2, -3.8));
	float cover = smoothstep(0.49, 0.68, density);
	vec3 cloud = mix(vec3(0.85, 0.86, 0.85), vec3(0.45, 0.54, 0.65), smoothstep(0.56, 0.83, density));
	float fade = smoothstep(0.025, 0.24, ray.y);
	vec3 sky_color = mix(blue, vec3(0.78, 0.83, 0.88), 0.24 * veil * fade);
	return mix(sky_color, cloud, 0.82 * cover * fade) + glow;
}

void sky() {
	float alignment = LIGHT0_ENABLED ? max(dot(EYEDIR, LIGHT0_DIRECTION), 0.0) : 0.0;
	if (AT_CUBEMAP_PASS) {
		COLOR = daylight(EYEDIR, alignment);
	} else {
		COLOR = textureLod(RADIANCE, EYEDIR, 0.0).rgb;
		// The directional light already supplies direct specular. Keep the
		// bright disk out of the filtered environment to avoid double highlights.
		if (LIGHT0_ENABLED) {
			float radius = max(LIGHT0_SIZE, 0.004);
			float disk = smoothstep(cos(radius * 1.10), cos(radius * 0.90), alignment);
			COLOR += disk * LIGHT0_COLOR * LIGHT0_ENERGY * 4.0;
		}
	}
}
