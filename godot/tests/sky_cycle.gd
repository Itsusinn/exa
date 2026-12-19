extends SceneTree
## --path godot --script res://tests/sky_cycle.gd
## Headless covers state. A graphical run also samples the actual Forward+ sky.
const Lighting = preload("res://src/world_lighting.gd")
const Cycle = preload("res://src/sky_cycle.gd")

class Fixture extends Node3D:
	var sun := DirectionalLight3D.new()
	var environment := Environment.new()
	var water_material := ShaderMaterial.new()

var host := Fixture.new()
var cycle := Cycle.new()
var failed := false

func _initialize() -> void:
	call_deferred("_run")

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func sample(hour: float, rain := 0.0, snow := 0.0, cloud := 0.0, wind := 0.0, delta := 2.0) -> void:
	var frame := {"seconds": hour * 3600.0, "cloud": cloud, "rain": rain, "snow": snow, "wind": wind}
	frame.make_read_only()
	cycle.present(frame, delta)

func _run() -> void:
	root.add_child(host)
	host.add_child(host.sun)
	host.add_child(cycle)
	var env := host.environment
	var sun := host.sun
	Lighting.apply(env, sun)
	Lighting.apply_distance_horizon(env)
	var original := env.sky
	var morning := sun.global_basis.z
	var energy := sun.light_energy
	var color := sun.light_color
	var fog := env.fog_light_color
	host.water_material.shader = preload("res://materials/water.gdshader")
	env.sdfgi_enabled = true
	cycle.setup(host)
	sample(8.0)
	var sky := env.sky
	var mat := sky.sky_material as ShaderMaterial
	check(sky != original and sky.process_mode == Sky.PROCESS_MODE_INCREMENTAL, "one incremental sky")
	check(sun.global_basis.z.is_equal_approx(morning) and sun.light_color.is_equal_approx(color)
		and is_equal_approx(sun.light_energy, energy), "08:00 matches daylight")
	for i in 30:
		sample(8.0, 0.8, 0.0, 0.7, 0.6, 0.01)
	check(is_equal_approx(sun.light_energy, energy), "interpolated weather is rate limited")
	sample(8.0, 1.0)
	check(sun.light_energy < energy * 0.3, "rain attenuates direct light")
	sample(8.0, 0.0, 1.0)
	check(sun.light_energy < energy * 0.3, "snow attenuates direct light")
	sample(11.0)
	var calm: Vector2 = mat.get_shader_parameter("drift")
	sample(11.0, 0.0, 0.0, 0.9, 1.0)
	check(calm.distance_to(mat.get_shader_parameter("drift")) > 0.1 and sun.light_energy < energy * 0.5,
		"wind changes drift and clouds attenuate sunlight")
	var previous := Vector3.ZERO
	var previous_water := 0.0
	for minute in range(1441):
		sample(minute / 60.0)
		var water: float = host.water_material.get_shader_parameter("water_daylight")
		check(absf(water - previous_water) < 0.025, "continuous water twilight at minute %d" % minute)
		if minute == 0 or minute == 720:
			check(water == float(minute == 720), "water midnight and noon endpoints")
		previous_water = water
		var solar: Vector3 = mat.get_shader_parameter("solar")
		check(absf(solar.dot(sun.global_basis.z)) > 0.99999 and sun.global_basis.z.y >= -0.00001,
			"visible body aligns with caster at minute %d" % minute)
		check(minute == 0 or solar.distance_to(previous) < 0.01, "continuous solar orbit")
		previous = solar
		if minute == 360 or minute == 1080:
			check(sun.light_energy < 0.001, "no shadow jump at horizon")
		if minute == 720:
			check(solar.y > morning.y and sun.light_energy > energy, "bright noon")
	check(sun.light_color.b > sun.light_color.r and sun.light_energy > 0.1 and sun.light_energy < 0.2,
		"readable moonlight at midnight")
	env.sdfgi_enabled = false
	sample(0.0, 0, 0, 0, 0, 0)
	check(host.water_material.get_shader_parameter("water_daylight") == 1.0, "no extra dimming without GI")
	env.sdfgi_enabled = true
	sample(0.0, 0, 0, 0, 0, 0)
	check(host.water_material.get_shader_parameter("water_daylight") == 0.0, "night correction after GI toggle")
	sample(24.0 + 8.0)
	check(sun.global_basis.z.is_equal_approx(morning) and sky == env.sky and mat == sky.sky_material,
		"24 hour period and stable resources")
	check(env.fog_depth_begin == 320.0 and env.fog_depth_end == 1950.0 and env.fog_density == 1.0
		and env.sdfgi_read_sky_light and env.reflected_light_source == Environment.REFLECTION_SOURCE_SKY,
		"distance and sky consumers preserved")
	if DisplayServer.get_name() != "headless":
		await _pixels()
	sample(0.0)
	env.sdfgi_enabled = true
	cycle.reset_view()
	check(host.water_material.get_shader_parameter("water_daylight") == 1.0, "restore static water")
	check(env.sky == original and env.sdfgi_enabled and sun.global_basis.z.is_equal_approx(morning)
		and env.fog_light_color.is_equal_approx(fog) and is_equal_approx(sun.light_energy, energy),
		"session reset preserves player GI and restores static lighting")
	env.sdfgi_enabled = false
	sample(15.0)
	check(env.sky == sky and not env.sdfgi_enabled, "reuse with disabled GI")
	Lighting.apply(env, sun, false)
	var explicit := env.sky
	sample(0.0)
	cycle.reset_view()
	sample(12.0)
	check(env.sky == explicit and sun.global_basis.z.is_equal_approx(morning), "explicit lighting wins")
	host.free()
	if not failed:
		print("SKY_CYCLE_OK ", DisplayServer.get_name())
	quit(1 if failed else 0)

func _pixels() -> void:
	var camera := Camera3D.new()
	camera.environment = host.environment
	host.add_child(camera)
	camera.make_current()
	sample(8.0)
	camera.look_at(host.sun.global_basis.z)
	var daylight: Image = await _capture()
	var center := daylight.get_size() / 2
	check(daylight.get_pixelv(center).get_luminance() > daylight.get_pixelv(center + Vector2i(55, 0)).get_luminance() + 0.02,
		"visible sun follows shadow caster")
	sample(20.0)
	var night: Image = await _capture()
	var patch := center + Vector2i(120, 0)
	check(night.get_pixelv(patch).get_luminance() < daylight.get_pixelv(patch).get_luminance(),
		"rendered sky dims after sunset")
	check(night.get_pixelv(center).get_luminance() > night.get_pixelv(patch).get_luminance() + 0.1,
		"moon crosses the same line of sight twelve hours later")

func _capture() -> Image:
	for i in 24:
		await process_frame
	await RenderingServer.frame_post_draw
	return root.get_texture().get_image()
