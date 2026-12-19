shader_type sky;

// World-space linear radiance. No TIME, camera position or per-frame light
// dependency. Only the controller's sampled clock and weather invalidate it.
uniform vec3 solar = vec3(0.0, 1.0, 0.0);
uniform vec2 drift;
uniform float coverage;
uniform float storm;
uniform float day = 1.0;
uniform float dusk;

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
// Stereographic coordinates avoid a seam and a dense pole at the zenith.
float stars(vec3 ray) {
	vec2 p = ray.xz * 194.0 / (1.0 + ray.y);
	vec2 cell = floor(p);
	float seed = lattice(cell);
	vec2 centre = 0.25 + 0.5 * vec2(lattice(cell + 17.0), lattice(cell - 31.0));
	float point = 1.0 - smoothstep(0.0, 0.26, length(fract(p) - centre));
	return point * smoothstep(0.976, 1.0, seed) * smoothstep(0.08, 0.45, ray.y);
}

vec3 atmosphere(vec3 ray, float facing) {
	float sunward = max(facing, 0.0);
	float moonward = max(-facing, 0.0);
	float amber = dusk * (0.22 + 0.78 * pow(sunward, 4.0)) * (1.0 - storm);
	vec3 horizon = mix(vec3(0.062, 0.089, 0.156), vec3(0.596, 0.665, 0.712), day);
	horizon = mix(horizon, vec3(1.04, 0.299, 0.103), amber);
	horizon = mix(horizon, vec3(0.073, 0.088, 0.115) + day * vec3(0.29, 0.32, 0.35), storm);
	if (ray.y < 0.0) {
		vec3 ground = mix(vec3(0.025, 0.034, 0.055), vec3(0.066, 0.076, 0.061), day);
		return mix(horizon, ground, 1.0 - exp(12.0 * ray.y));
	}
	vec3 zenith = mix(vec3(0.009, 0.019, 0.052), vec3(0.101, 0.246, 0.477), day);
	vec3 sky_color = mix(horizon, zenith, 1.0 - exp(-3.7 * ray.y));
	if (day < 0.4) {
		sky_color += vec3(0.54, 0.65, 0.78) * stars(ray) * (1.0 - smoothstep(0.0, 0.4, day));
	}
	vec2 p = ray.xz / (ray.y + 0.24);
	float veil = smoothstep(0.50, 0.77, billows(p * vec2(1.7, 6.2) + 23.0 + drift * 0.42));
	float density = billows(p * vec2(2.8, 3.6) + vec2(7.2, -3.8) + drift);
	float cover = smoothstep(0.49, 0.68, density + 0.48 * coverage);
	float fade = smoothstep(0.025, 0.24, ray.y);
	vec3 cloud = mix(vec3(0.85, 0.86, 0.85), vec3(0.45, 0.54, 0.65), smoothstep(0.56, 0.83, density));
	cloud = mix(vec3(0.056, 0.077, 0.122), cloud, day);
	cloud = mix(cloud, vec3(0.92, 0.337, 0.175), amber);
	cloud *= 1.0 - 0.53 * storm;
	sky_color = mix(sky_color, mix(horizon, vec3(0.78, 0.83, 0.88), day), 0.24 * veil * fade);
	sky_color = mix(sky_color, cloud, mix(0.82, 1.0, storm) * cover * fade);
	vec3 glow = vec3(1.0, 0.82, 0.60) * day * (0.14 * pow(sunward, 8.0) + 0.45 * pow(sunward, 120.0));
	glow += vec3(0.11, 0.16, 0.25) * (1.0 - day) * pow(moonward, 90.0);
	return sky_color + glow * (1.0 - storm);
}

void sky() {
	float facing = clamp(dot(EYEDIR, solar), -1.0, 1.0);
	if (AT_CUBEMAP_PASS) {
		COLOR = atmosphere(EYEDIR, facing);
	} else {
		COLOR = textureLod(RADIANCE, EYEDIR, 0.0).rgb;
		// Keep disks out of indirect light and filtered specular.
		float sun_disk = smoothstep(cos(0.013), cos(0.0106), facing);
		float moon_disk = smoothstep(cos(0.015), cos(0.012), -facing);
		vec3 sunlight = mix(vec3(3.5, 0.97, 0.25), vec3(4.08, 3.55, 2.86), day);
		vec3 disks = sunlight * sun_disk + vec3(1.6, 1.88, 2.2) * moon_disk;
		COLOR += disks * smoothstep(-0.012, 0.01, EYEDIR.y) * (1.0 - storm);
	}
}
