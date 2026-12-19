extends SceneTree
## Real Forward+ comparison using the game scene, demo terrain and authored
## industrial meshes. Never starts an authority or writes player settings.
const Lighting = preload("res://src/world_lighting.gd")
const Models = preload("res://src/industry_models.gd")
const WARMUP_FRAMES := 96
const SAMPLE_FRAMES := 64
var scene: Node3D
var output := ""
var failed := false
var report := {}
var viewport_rid: RID
var fixtures: Node3D

func _initialize() -> void:
	call_deferred("run")

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func run() -> void:
	if DisplayServer.get_name() == "headless":
		push_error("Lighting review requires a real graphical Forward+ viewport")
		quit(1)
		return
	create_timer(85.0).timeout.connect(func():
		push_error("Lighting review exceeded 85 seconds")
		quit(1))
	output = preload("res://src/app_config.gd").environment("VISUAL_PATH")
	if output.is_empty(): output = ProjectSettings.globalize_path("res://../target/lighting-review")
	if DirAccess.make_dir_recursive_absolute(output) != OK:
		push_error("Cannot create lighting evidence directory: "+output)
		quit(1)
		return
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	# Prevent all test-only changes from reaching settings.cfg.
	scene.hud.menu.loading_settings = true
	scene.hud.menu.set_antialiasing("msaa4")
	scene.hud.gi_toggle.button_pressed = true
	scene.hud.fov_slider.value = 72.0
	scene._demo()
	scene._focus_lost()
	root.size = Vector2i(1280,800)
	var settled := false
	for frame in range(360):
		await process_frame
		if frame > 90 and scene.state.get("ready",false) and scene.terrain_pending.is_empty():
			settled = true
			break
	check(settled,"offline terrain finishes loading before lighting review")
	check(scene.terrain_nodes.size() > 0,"actual game terrain exists")
	check(scene.material != null,"actual voxel shader exists")
	check(scene.environment.sky.sky_material is ShaderMaterial,"game defaults to V2 daylight")
	scene.set_process(false)
	scene.hud.visible = false
	# Keep this historical phase-two comparison independent of later weathering.
	scene.material.set_shader_parameter("surface_weathering_strength",0.0)
	_add_equipment()
	viewport_rid = root.get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(viewport_rid,true)
	report = {
		"engine":Engine.get_version_info().string,
		"adapter":RenderingServer.get_video_adapter_name(),
		"renderer":RenderingServer.get_current_rendering_method(),
		"resolution":[root.size.x,root.size.y],
		"warmup_frames":WARMUP_FRAMES,"samples_per_view":SAMPLE_FRAMES,
		"timing_note":"Viewport GPU and render CPU timestamps exclude script/game simulation; CPU setup is separate. Wall intervals include vsync/scheduling. GPU clock state can affect comparisons.",
		"reflection_note":"SSR only has visible depth/color. Screen-edge/offscreen fallback uses approximate sky/SDFGI, not exact hidden geometry.",
		"views":{},"differences":{}
	}
	var views := [
		{"name":"outdoor","eye":Vector3(28.5,8.58,32.5),"at":Vector3(28.5,8.5,21.0)},
		{"name":"shadow","eye":Vector3(38.8,9.8,29.0),"at":Vector3(36.5,8.2,26.0)},
		{"name":"interior","eye":Vector3(28.5,8.8,23.5),"at":Vector3(26.5,8.8,18.5)},
		{"name":"metal","eye":Vector3(34.0,10.0,46.0),"at":Vector3(32.0,8.4,40.0)}
	]
	for view in views:
		for enhanced in [false,true]:
			_apply_profile(enhanced)
			scene.camera.position = view.eye
			scene.camera.look_at(view.at)
			await _warmup()
			var name: String = view.name+("-after" if enhanced else "-before")
			report.views[name] = await _measure()
			await _capture(name)
		var difference := _difference(view.name+"-before",view.name+"-after")
		report.differences[view.name] = difference
		check(difference.get("changed_samples",0) >= 16,"profile changes rendered geometry/lighting: "+view.name)
		# The historical -after capture is enhanced V1. Match its phase-2 fog
		# and weathering here to isolate the daylight change at the same pose.
		var pose: Transform3D = scene.camera.transform
		var direction: Vector3 = scene.sun.global_basis.z
		var angle: float = scene.sun.light_angular_distance
		var energy: float = scene.sun.light_energy
		var ao: float = scene.environment.ssao_intensity
		Lighting.apply(scene.environment,scene.sun)
		Lighting.apply_atmosphere(scene.environment,false)
		var sky: Sky = scene.environment.sky
		var shader_material := sky.sky_material as ShaderMaterial
		check(shader_material != null and shader_material.shader == Lighting.DAYLIGHT_SKY,"V2 uses daylight shader")
		check(sky.process_mode == Sky.PROCESS_MODE_QUALITY and sky.radiance_size == Sky.RADIANCE_SIZE_256,"static radiance budget")
		check(scene.sun.global_basis.z.is_equal_approx(direction) and scene.sun.shadow_enabled and scene.sun.light_angular_distance > angle,"V2 softens shadows without redirecting the sun")
		check(scene.sun.light_color.r > scene.sun.light_color.b and scene.sun.light_energy <= energy,"warm sun with bounded direct energy")
		check(scene.environment.ssao_intensity < ao and scene.environment.sdfgi_enabled,"lighter contact occlusion preserves GI")
		check(scene.environment.ssr_enabled and scene.environment.ssr_max_steps == 48 and scene.environment.reflected_light_source == Environment.REFLECTION_SOURCE_SKY,"V2 preserves SSR and fallback")
		check(scene.environment.tonemap_mode == Environment.TONE_MAPPER_ACES and is_equal_approx(scene.environment.tonemap_exposure,1.0),"V2 matches V1 exposure")
		await _warmup()
		var current: String = view.name+"-v2"
		report.views[current] = await _measure()
		await _capture(current)
		check(scene.camera.transform.is_equal_approx(pose) and scene.environment.sky == sky,"stable camera and sky through V2 sampling")
		var delta := _difference(view.name+"-after",current)
		report.differences[current] = delta
		check(delta.get("changed_samples",0) >= 16,"V2 changes the V1 render: "+view.name)
		if view.name == "metal":
			check(delta.get("white_fraction",1.0) <= delta.get("previous_white_fraction",0.0) + 0.01,"V2 limits added white clipping in equipment view")
	await _review_sky()
	# Keep the last V2 metal profile and restored camera for the SSR pair.
	check(scene.environment.sky.sky_material is ShaderMaterial,"SSR pair uses V2 sky")
	scene.environment.ssr_enabled = false
	await _warmup()
	report.views["metal-ssr-off"] = await _measure()
	await _capture("metal-ssr-off")
	scene.environment.ssr_enabled = true
	await _warmup()
	report.views["metal-ssr-on"] = await _measure()
	await _capture("metal-ssr-on")
	report.differences["ssr"] = _difference("metal-ssr-off","metal-ssr-on")
	check(report.differences.ssr.get("changed_samples",0) >= 4,"SSR produces a visible change on authored equipment")
	await _edge_motion()
	# The existing player GI switch remains effective through either profile.
	scene.hud.gi_toggle.button_pressed = false
	for enhanced in [false,true]:
		Lighting.apply(scene.environment,scene.sun,enhanced)
		if enhanced: Lighting.apply_atmosphere(scene.environment,false)
		check(not scene.environment.sdfgi_enabled,"profile preserves disabled player GI setting")
	await _warmup()
	report.views["metal-no-gi"] = await _measure()
	await _capture("metal-no-gi")
	Lighting.apply(scene.environment,scene.sun)
	check(not scene.environment.sdfgi_enabled and scene.environment.reflected_light_source == Environment.REFLECTION_SOURCE_SKY,"V2 preserves sky reflections with GI disabled")
	Lighting.apply_distance_horizon(scene.environment)
	check(scene.environment.fog_depth_begin >= 320.0 and scene.environment.fog_depth_end >= 1950.0,"V2 preserves distant terrain visibility")
	scene.hud.gi_toggle.button_pressed = true
	check(scene.environment.sdfgi_enabled,"player GI switch restores indirect light")
	RenderingServer.viewport_set_measure_render_time(viewport_rid,false)
	report["passed"] = not failed
	var file := FileAccess.open(output.path_join("metrics.json"),FileAccess.WRITE)
	check(file != null,"lighting metrics can be written")
	if file != null: file.store_string(JSON.stringify(report,"  "))
	print("LIGHTING_REVIEW_PATH=",output)
	print("GODOT_LIGHTING_RESULT=","FAIL" if failed else "PASS")
	scene.queue_free()
	await process_frame
	quit(1 if failed else 0)

func _apply_profile(enhanced: bool) -> void:
	Lighting.apply(scene.environment,scene.sun,enhanced)
	if enhanced: Lighting.apply_atmosphere(scene.environment,false)
	check(scene.environment.sdfgi_enabled,"profile preserves enabled GI")
	check(scene.environment.tonemap_mode == Environment.TONE_MAPPER_ACES,"profile preserves ACES")
	check(is_equal_approx(scene.environment.tonemap_exposure,1.0),"comparison uses fixed exposure")
	check(scene.environment.sky != null,"sky fallback resource exists")
	check(scene.environment.sky.sky_material is ProceduralSkyMaterial,"both legacy profiles retain procedural sky")
	check(scene.environment.ssr_enabled == enhanced,"SSR follows selected profile")
	if enhanced:
		check(scene.environment.reflected_light_source == Environment.REFLECTION_SOURCE_SKY,"sky reflection fallback remains enabled")
		check(scene.environment.ssr_max_steps > 0 and scene.environment.ssr_max_steps <= 64,"SSR work is bounded")

func _review_sky() -> void:
	var original: Transform3D = scene.camera.transform
	var toward_sun: Vector3 = scene.sun.global_basis.z.normalized()
	scene.camera.position = Vector3(28.5,160.0,32.5)
	scene.camera.look_at(scene.camera.position + toward_sun)
	await _warmup()
	await _capture("sky-sun-v2")
	var image := root.get_texture().get_image()
	var center := Vector2i(Vector2(image.get_size()) * 0.5)
	var core := image.get_pixelv(center).get_luminance()
	var ring := image.get_pixelv(center + Vector2i(40,0)).get_luminance()
	check(core > ring + 0.025,"sun disk aligns with directional shadow caster")
	# Mirrored pixels have equal elevation and sun alignment. Their difference
	# isolates cloud structure from the clear sky gradient and solar glow.
	var away := Vector3(-toward_sun.x,toward_sun.y,-toward_sun.z)
	scene.camera.look_at(scene.camera.position + away)
	await _warmup()
	await _capture("sky-clouds-v2")
	image = root.get_texture().get_image()
	var cloud_delta := 0.0
	var clipped := 0
	var samples := 0
	for y in range(0,center.y,4):
		for x in range(0,image.get_width(),4):
			var pixel := image.get_pixel(x,y)
			if pixel.get_luminance() > 0.99: clipped += 1
			samples += 1
			var mirror := image.get_pixel(image.get_width()-1-x,y)
			cloud_delta += absf(pixel.get_luminance()-mirror.get_luminance())
	cloud_delta /= maxi(samples,1)
	report["sky"] = {"sun":core,"ring":ring,"cloud_delta":cloud_delta,"clipped":clipped,"samples":samples}
	check(cloud_delta > 0.008,"cloud field has visible structure")
	check(clipped < samples * 0.01,"sky away from the sun retains highlight detail")
	scene.camera.transform = original

func _warmup() -> void:
	# Let the radiance cubemap and SDFGI history settle after every profile/camera change.
	for frame in range(WARMUP_FRAMES): await process_frame

func _measure() -> Dictionary:
	var gpu: Array[float] = []
	var cpu: Array[float] = []
	var setup: Array[float] = []
	var wall: Array[float] = []
	var previous := Time.get_ticks_usec()
	for frame in range(SAMPLE_FRAMES):
		await process_frame
		await RenderingServer.frame_post_draw
		var now := Time.get_ticks_usec()
		wall.append(float(now-previous)/1000.0)
		previous = now
		gpu.append(RenderingServer.viewport_get_measured_render_time_gpu(viewport_rid))
		cpu.append(RenderingServer.viewport_get_measured_render_time_cpu(viewport_rid))
		setup.append(RenderingServer.get_frame_setup_time_cpu())
	return {"gpu_ms":_summary(gpu),"render_cpu_ms":_summary(cpu),"render_setup_cpu_ms":_summary(setup),"wall_frame_ms":_summary(wall)}

func _summary(samples: Array[float]) -> Dictionary:
	var positive: Array[float] = []
	for value in samples:
		if is_finite(value) and value > 0.0: positive.append(value)
	if positive.is_empty():
		return {"available":false,"valid_samples":0,"total_samples":samples.size(),"reason":"Renderer returned no positive finite timing; unavailable is not zero cost."}
	positive.sort()
	return {"available":true,"valid_samples":positive.size(),"total_samples":samples.size(),"p50":positive[positive.size()/2],"p95":positive[mini(int(ceil(positive.size()*0.95))-1,positive.size()-1)],"max":positive.back()}

func _capture(name: String) -> void:
	await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(image != null and not image.is_empty(),"viewport image exists: "+name)
	if image == null or image.is_empty(): return
	check(image.save_png(output.path_join(name+".png")) == OK,"screenshot saved: "+name)

func _difference(before: String, after: String) -> Dictionary:
	var a := Image.load_from_file(output.path_join(before+".png"))
	var b := Image.load_from_file(output.path_join(after+".png"))
	if a == null or b == null or a.get_size() != b.get_size():
		check(false,"comparison images exist at equal dimensions")
		return {}
	var changed := 0
	var previous_white := 0
	var white := 0
	var samples := 0
	var total := 0.0
	# Central/lower frame prioritizes geometry over the changed sky background.
	for y in range(int(b.get_height()*0.25),b.get_height(),4):
		for x in range(int(b.get_width()*0.1),int(b.get_width()*0.9),4):
			var ca := a.get_pixel(x,y)
			var cb := b.get_pixel(x,y)
			if ca.get_luminance() > 0.99: previous_white += 1
			if cb.get_luminance() > 0.99: white += 1
			var delta := absf(ca.r-cb.r)+absf(ca.g-cb.g)+absf(ca.b-cb.b)
			total += delta
			samples += 1
			if delta > 0.015: changed += 1
	return {"changed_samples":changed,"samples":samples,"mean_rgb_abs_sum":total/maxi(samples,1),
		"previous_white_fraction":float(previous_white)/maxi(samples,1),"white_fraction":float(white)/maxi(samples,1)}

func _add_equipment() -> void:
	# Add a few real game models before any GI warmup; these are visual targets,
	# not authoritative construction and not a replacement gameplay test.
	fixtures = Node3D.new()
	fixtures.name = "LightingEquipmentTargets"
	scene.add_child(fixtures)
	var library = Models.new()
	var kinds := [4,9,5]
	var origins := [Vector3(28,7,39),Vector3(31,7,39),Vector3(35,7,39)]
	var metals := 0
	for i in range(kinds.size()):
		var request := {"kind":kinds[i],"axis":0,"diameter":2,"height":3,"pipe_ends":[],"column_design":{}}
		var layout: Dictionary = scene.bridge.equipment_model_layout(request)
		check(not layout.is_empty(),"Rust supplies equipment layout")
		var mesh: ArrayMesh = library.build(layout)
		check(mesh.get_surface_count() > 0,"authored equipment mesh loads")
		for surface in range(mesh.get_surface_count()):
			var material := mesh.surface_get_material(surface) as BaseMaterial3D
			if material != null and material.metallic > 0.9: metals += 1
		var node := MeshInstance3D.new()
		node.mesh = mesh
		node.position = origins[i]
		node.gi_mode = GeometryInstance3D.GI_MODE_STATIC
		fixtures.add_child(node)
	check(metals > 0,"reflection targets include real imported metal surfaces")

func _edge_motion() -> void:
	var original: Transform3D = scene.camera.transform
	# Pan targets toward the viewport edge. Review the frames for popping; a sky
	# fallback cannot preserve the exact reflection of offscreen objects.
	for frame in range(72):
		scene.camera.rotation.y = original.basis.get_euler().y + float(frame)*0.006
		await process_frame
		if frame in [0,23,47,71]: await _capture("reflection-motion-%02d" % frame)
	scene.camera.transform = original
	await _warmup()
	await _capture("reflection-return")
