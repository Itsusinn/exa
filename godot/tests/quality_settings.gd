extends SceneTree
## Run in a fresh process with EXA_V7=1 and again with EXA_V7=0.
var failed := false
var scene
var menu
var path: String

func _initialize() -> void:
	call_deferred("run")

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func reopen() -> void:
	if is_instance_valid(scene):
		scene.queue_free()
		await process_frame
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	menu = scene.hud.menu
	menu.open_settings()
	await process_frame
	await process_frame

func choose(option: OptionButton, index: int) -> void:
	option.select(index)
	option.item_selected.emit(index)

func check_weather(scale: float) -> void:
	if not scene.v7_enabled:
		check(scene.weather_views.is_empty() and not menu.particles.visible, "V7 fallback")
		return
	var surface = scene.weather_views[1]
	var heights := PackedInt32Array()
	heights.resize(1089)
	var eye: Vector3 = scene.camera.global_position
	var origin := Vector2i(floori(eye.x), floori(eye.z)) - Vector2i(16,16)
	var frame := {"origin":origin, "heights":heights, "rain":1.0, "snow":0.5,
		"wetness":0.75, "seconds":42.0, "wind":0.0, "sample_revision":1}
	surface.present(frame, 0.0)
	for i in 3:
		var pool: MultiMesh = surface._batches[i].multimesh
		check(pool.instance_count == [8192,4096,768][i], "unchanged pool size")
		check(pool.visible_instance_count == int([8192,2048,768][i] * scale), "visible particle density")
	check(scene.material.get_shader_parameter("surface_wetness") == 0.75, "wetness independent of quality")
	frame.origin += Vector2i(4,0)
	surface.present(frame, 0.0)
	for batch in surface._batches:
		check(not batch.visible and batch.multimesh.visible_instance_count == 0, "stale roof map blocked")

func check_preset(i: int) -> void:
	check(menu.quality.selected == i, "preset selection %d" % i)
	check(root.msaa_3d == [Viewport.MSAA_DISABLED,Viewport.MSAA_2X,Viewport.MSAA_4X,Viewport.MSAA_4X][i], "MSAA")
	check(not root.use_taa and root.screen_space_aa == (Viewport.SCREEN_SPACE_AA_FXAA if i == 0 else Viewport.SCREEN_SPACE_AA_DISABLED), "exclusive AA")
	check(scene.environment.sdfgi_enabled == (i != 0), "SDFGI")
	check(scene.sun.shadow_enabled and scene.sun.directional_shadow_max_distance == [48,72,100,144][i], "sun range")
	check(scene.sun.directional_shadow_mode == (DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS if i < 2 else DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS), "cascades")
	check_weather([0.25,0.5,1.0,1.0][i])

func run() -> void:
	var folder := ProjectSettings.globalize_path("res://../target/v8-quality/%d-%d" % [OS.get_process_id(),Time.get_ticks_usec()])
	if DirAccess.make_dir_recursive_absolute(folder) != OK:
		quit(1)
		return
	for key in ["SAVE","IDENTITY","CERT","SETTINGS"]:
		OS.set_environment("EXA_"+key+"_PATH", folder.path_join(key.to_lower()+".cfg"))
	path = OS.get_environment("EXA_SETTINGS_PATH")
	await reopen()
	check_preset(2)
	check(not FileAccess.file_exists(path), "fresh launch does not write")
	choose(menu.quality, 4)
	await reopen()
	check(menu.quality.selected == 4 and root.msaa_3d == Viewport.MSAA_4X, "first custom inherits active values")
	var legacy := ConfigFile.new()
	legacy.set_value("video","antialiasing","taa")
	legacy.set_value("video","gi",false)
	legacy.set_value("video","fov",83)
	legacy.set_value("input","sensitivity",1.5)
	legacy.set_value("audio","world_volume",41)
	legacy.set_value("audio","world_muted",true)
	legacy.set_value("other","keep",17)
	check(legacy.save(path) == OK, "legacy fixture")
	var original := FileAccess.get_sha256(path)
	await reopen()
	check(menu.quality.selected == 4 and root.use_taa and not scene.environment.sdfgi_enabled, "legacy custom")
	check(FileAccess.get_sha256(path) == original, "read-only migration")
	await create_timer(0.35).timeout
	for size in [Vector2i(800,500), Vector2i(1280,800)]:
		root.size = size
		await process_frame
		await process_frame
		var scroll: ScrollContainer = menu.scroll
		var back: Control = menu.pages.settings.get_child(-1)
		scroll.ensure_control_visible(back)
		await process_frame
		var overflow: bool = scroll.get_child(0).size.y > scroll.size.y
		if size.y == 500: check(overflow, "small window exercises scrolling")
		check((not overflow or scroll.scroll_vertical > 0) and scroll.get_global_rect().encloses(back.get_global_rect().grow(-1)), "return fully visible after scrolling")
		scroll.ensure_control_visible(menu.quality)
		await process_frame
		check(scroll.get_global_rect().encloses(menu.quality.get_global_rect().grow(-1)), "preset visible")
		scene._focus_lost()
		scene._focus_gained()
		check(not scene.captured and menu.page == "settings", "settings survives focus loss")
	check(FileAccess.get_sha256(path) == original, "focus and resize do not persist migration")
	for i in 4:
		choose(menu.quality, i)
		check_preset(i)
		await reopen()
		check_preset(i)
	choose(menu.quality, 4)
	check(root.use_taa and not scene.environment.sdfgi_enabled, "restore migrated custom")
	choose(menu.quality, 2)
	choose(menu.quality, 4)
	choose(menu.antialiasing, 3)
	menu.gi_toggle.button_pressed = true
	check(menu.quality.selected == 4, "custom remains explicit even when equal to high")
	await reopen()
	check(menu.quality.selected == 4 and scene.environment.sdfgi_enabled and root.msaa_3d == Viewport.MSAA_4X, "explicit custom reload")
	choose(menu.quality, 1)
	choose(menu.shadows, 3)
	choose(menu.particles, 0)
	check(menu.quality.selected == 4, "manual override")
	choose(menu.quality, 2)
	await reopen()
	choose(menu.quality, 4)
	check(scene.sun.directional_shadow_max_distance == 144 and root.msaa_3d == Viewport.MSAA_2X, "recover saved custom")
	check_weather(0.25)
	check(scene.camera.fov == 83 and menu.sensitivity.value == 1.5, "other controls")
	var saved := ConfigFile.new()
	check(saved.load(path) == OK and saved.get_value("other","keep") == 17, "unknown settings retained")
	check(saved.get_value("audio","world_volume") == 41 and saved.get_value("audio","world_muted"), "audio retained")
	check_pending_gi()
	await check_gi_cancel()
	scene.queue_free()
	# Let Dummy drain stopped menu playback before tearing down the audio server.
	await create_timer(0.25).timeout
	print("QUALITY_SETTINGS ", "FAIL" if failed else "PASS", " ", folder)
	quit(1 if failed else 0)

# Simulate snapshot and terrain messages arriving on different frames.
func check_pending_gi() -> void:
	menu.gi_toggle.button_pressed = true
	var before := FileAccess.get_sha256(path)
	scene.state = {"ready":true,"demo":false,"body_position":Vector3.ZERO,"loaded_sections":392}
	scene.terrain_nodes[Vector3i.ZERO] = scene.terrain_root
	for z in range(-3,4):
		for x in range(-3,4):
			scene.distant.near_counts[Vector2i(x,z)] = 8
			for y in 8:
				scene.terrain_uploaded[Vector3i(x,y,z)*16] = true
	scene._sync_static_gi()
	check(not scene._gi_pending and scene.environment.sdfgi_enabled, "resident start")
	scene.state.body_position = Vector3(-16,0,0)
	scene._sync_static_gi()
	check(scene._gi_pending and not scene.environment.sdfgi_enabled, "old 392 sections cannot resume")
	check(menu.gi_toggle.button_pressed and FileAccess.get_sha256(path) == before, "suspension preserves preference")
	choose(menu.quality, 0)
	choose(menu.quality, 2)
	check(menu.gi_toggle.button_pressed and not scene.environment.sdfgi_enabled, "preset waits for resident geometry")
	scene.state.body_position = Vector3(0,16,0)
	scene.terrain_pending[Vector3i.ZERO] = true
	scene._sync_static_gi()
	check(scene._gi_pending and not scene.environment.sdfgi_enabled, "second jump waits for uploads")
	scene.terrain_pending.clear()
	scene._sync_static_gi()
	check(not scene._gi_pending and scene.environment.sdfgi_enabled, "latest destination wins")
	scene.state.body_position.y += 16.0
	scene._sync_static_gi()
	check(not scene._gi_pending and scene.environment.sdfgi_enabled, "resident vertical jump")
	scene.state.body_position.x = 64
	scene._sync_static_gi()
	check(not scene.environment.sdfgi_enabled, "incomplete destination")
	menu.gi_toggle.button_pressed = false
	scene.state.body_position = Vector3.ZERO
	scene._sync_static_gi()
	check(not scene._gi_pending and not scene.environment.sdfgi_enabled, "off during load stays off")
	menu.gi_toggle.button_pressed = true
	scene.state.body_position.x = 64
	scene._sync_static_gi()
	scene.state.ready = false
	scene._reset_static_gi()
	check(scene.environment.sdfgi_enabled and scene._gi_position == Vector3.INF, "disconnect cancels suspension")
	scene.terrain_nodes.clear()
	scene.terrain_uploaded.clear()
	scene.distant.near_counts.clear()

# Exercise both V7 modes without requiring the live benchmark's V7 profile.
func check_gi_cancel() -> void:
	menu.gi_toggle.button_pressed = false
	await reopen()
	check(not scene.environment.sdfgi_enabled, "saved direct lighting")
	scene._demo()
	scene.set_process(true)
	for i in 600:
		await process_frame
		if scene.state.get("ready",false) and not scene._gi_pending: break
	check(scene.state.get("ready",false) and not scene._gi_pending and scene.terrain_nodes.size()>0, "demo ready")
	check(not scene.environment.sdfgi_enabled and scene._gi_fill.is_empty(), "disabled GI never starts fill")
	if scene.v9_enabled:
		check_atmosphere()
	else:
		check(not scene.atmosphere and not scene.environment.volumetric_fog_enabled, "legacy lighting")
	var sky: Sky = scene.environment.sky
	menu.gi_toggle.button_pressed = true
	await process_frame
	check(RenderingServer.frame_post_draw.is_connected(scene._step_gi_fill), "transition started")
	menu.gi_toggle.button_pressed = false
	for i in 40: await process_frame
	check(not scene.environment.sdfgi_enabled and scene.environment.sky == sky, "cancel retains sky and direct lighting")
	check(not RenderingServer.frame_post_draw.is_connected(scene._step_gi_fill), "cancel removes callback")
	for light in scene._gi_fill: check(not light.visible, "cancel hides fill")
	menu.gi_toggle.button_pressed = true
	await process_frame
	scene._disconnect_game()
	check(not RenderingServer.frame_post_draw.is_connected(scene._step_gi_fill), "disconnect cancels transition")
	check(not scene.environment.volumetric_fog_enabled and not scene.water_material.get_shader_parameter("sky_reflection"), "disconnect clears atmosphere")

func check_atmosphere() -> void:
	var env: Environment = scene.environment
	var sky := env.sky
	var lights: Array = scene.atmosphere.get_children()
	var water: ShaderMaterial = scene.water_material
	check(not scene.atmosphere.visible and lights.size()==2, "no bounce on direct fallback")
	for level in [0,1,2,3,0]:
		choose(menu.quality,level)
		scene.present_weather_at(82800,0.25)
		check(env.volumetric_fog_enabled == (level>=2), "volume budget")
		check(scene.atmosphere.visible == (level!=0), "bounce follows GI")
		check(env.tonemap_exposure==1.0 and env.sky==sky and lights==scene.atmosphere.get_children(), "stable sky, exposure and lights")
		check(water.get_shader_parameter("sky_reflection") and water.get_shader_parameter("sky_weather").x==0.0,"moonlit reflection")
		for light in lights:
			check(not light.shadow_enabled and light.light_bake_mode==Light3D.BAKE_DISABLED and light.light_specular==0.0, "diffuse only")
	choose(menu.quality,2)
	menu.gi_toggle.button_pressed = false
