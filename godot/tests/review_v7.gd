extends "res://tests/industry.gd"
## Run once per EXA_V7 mode. Fixed visual times never advance the authority.
var folder := ProjectSettings.globalize_path("res://../target/v7e/")
var mode: String

func run() -> void:
	var water_cycle := "--water-cycle" in OS.get_cmdline_user_args()
	if water_cycle:
		folder = ProjectSettings.globalize_path("res://../target/v7-water/")
		var output := preload("res://src/app_config.gd").environment("VISUAL_PATH")
		if not output.is_empty(): folder = output.path_join("water-cycle/")
	var path := folder + str(Time.get_unix_time_from_system()) + "/"
	DirAccess.make_dir_recursive_absolute(path)
	for key in ["SAVE", "CERT", "IDENTITY", "SETTINGS"]:
		OS.set_environment("EXA_" + key + "_PATH", path + key + ".bin")
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	root.size = Vector2i(1280, 800)
	mode = "V7" if scene.v7_enabled else "V6"
	print(mode, " ", RenderingServer.get_video_adapter_name(), " MSAA ", root.msaa_3d)
	check(RenderingServer.get_current_rendering_method() == "forward_plus", "Forward+")
	scene._singleplayer()
	scene._focus_gained()
	if not await settle(func(): return scene.state.ready and scene.state.elapsed_seconds >= 1):
		check(false, "clock startup")
		await finish()
		return
	if scene.v7_enabled:
		check(scene.weather_frame.seconds == 28800 + scene.state.elapsed_seconds, "normal ClockSync")
	else:
		check(scene.weather_views.is_empty(), "static fallback")
	scene.bridge.send_chat("/fly on")
	check(await settle(func(): return scene.state.flying), "flight")
	await move_to(Vector3(-63.5,29,151.5))
	scene.camera.position = Vector3(-69,27,155)
	scene.camera.look_at(Vector3(-61,25,144))
	if water_cycle:
		scene.hud.hide()
		await check_water_cycle()
		for t in [28800,41760]:
			await measure(t)
		await finish()
		return
	for size in [Vector2i(800,500), Vector2i(1280,800)]:
		root.size = size
		await shot("hud-"+str(size.x), 28800)
		scene.hud.menu.show_page("settings")
		await create_timer(0.4).timeout
		await shot("settings-"+str(size.x), 28800)
		scene.hud.menu.hide()
	scene.hud.hide()
	for pair in [["morning",28800],["noon",43200],["sunset",63900],["night",82800],["rain",41760],["drying",47160]]:
		await shot(pair[0], pair[1])
	for t in [28800,41760]:
		await measure(t)
	if scene.v7_enabled:
		await river_mix()
	scene.camera.position = Vector3(-63,39,158)
	scene.camera.look_at(Vector3(-49,25,100))
	print("coverage ",scene.distant.coverage_ratio)
	await shot("vista", 28800)
	await move_to(Vector3(-191.5,53,0.5))
	scene.camera.position = Vector3(-191.5,38.6,11.5)
	scene.camera.rotation = Vector3(-0.24,0,0)
	await shot("forest", 41760)
	await move_to(Vector3(192.5,91,0.5))
	scene.camera.position = Vector3(192.5,77,0.5)
	scene.camera.rotation = Vector3(-0.36,-0.4,0)
	await shot("snow", 41760)
	if scene.v7_enabled: check(scene.weather_frame.snow > 0, "cold precipitation")
	await move_to(Vector3(328.5,14,327.5))
	scene.camera.position = Vector3(328.5,15.58,327.5)
	scene.camera.rotation = Vector3.ZERO
	await shot("cave", 41760)
	if scene.v7_enabled: check(scene.weather_frame.exposure == 0, "cave shelter")
	await finish()

func river_mix() -> void:
	scene._focus_gained()
	var sound: Node = scene.weather_views[2]
	var bus := AudioServer.get_bus_index(sound.bus_name)
	var capture := AudioEffectCapture.new()
	capture.buffer_length = 4.0
	AudioServer.add_bus_effect(bus, capture)
	for i in 90:
		scene.present_weather_at(41760.0 + i / 30.0, 1.0 / 30.0)
		await create_timer(1.0 / 30.0).timeout
	var samples := capture.get_buffer(capture.get_frames_available())
	AudioServer.remove_bus_effect(bus, 0)
	var wav := AudioStreamWAV.new()
	wav.format = AudioStreamWAV.FORMAT_16_BITS
	wav.mix_rate = int(AudioServer.get_mix_rate())
	wav.stereo = true
	var pcm := PackedByteArray()
	pcm.resize(samples.size() * 4)
	var peak := 0.0
	for i in samples.size():
		var sample := samples[i]
		peak = maxf(peak, maxf(absf(sample.x), absf(sample.y)))
		pcm.encode_s16(i*4, roundi(clampf(sample.x,-1,1)*32767))
		pcm.encode_s16(i*4+2, roundi(clampf(sample.y,-1,1)*32767))
	wav.data = pcm
	print("River pre-fader peak ",peak," frames ",samples.size())
	check(peak > 0 and peak < 1 and wav.save_to_wav(folder+"river.wav") == OK, "live river mix")
	scene._focus_lost()
	scene.present_weather_at(41764, 0.03)
	check(not sound.active and AudioServer.is_bus_mute(bus), "focus loss")
	scene._focus_gained()

func move_to(point: Vector3) -> void:
	await create_timer(0.6).timeout
	scene.bridge.send_chat("/tp %s %s %s" % [point.x,point.y,point.z])
	check(await settle(func(): return scene.state.body_position.distance_to(point) < 0.1 and scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty()), "loaded "+str(point))
	for i in 48:
		scene._process(0.0)
		await process_frame

func check_water_cycle() -> void:
	var brightness := {}
	for pair in [["morning",28800],["sunset",63900],["night",82800],["dawn",21600],["rain",41760]]:
		var image := await shot(pair[0], pair[1])
		var sum := 0.0
		var count := 0
		for y in range(435,575,4):
			for x in range(375,700,4):
				sum += image.get_pixel(x,y).get_luminance()
				count += 1
		brightness[pair[0]] = sum * 255.0 / count
	print("WATER_CYCLE ", brightness)
	check(brightness.morning > 100 and brightness.morning < 175, "daytime river")
	if scene.v7_enabled:
		check(brightness.night > 30 and brightness.night < brightness.morning * 0.75, "readable darker river")
	else:
		check(absf(brightness.night - brightness.morning) < 5, "static V6 river")

func shot(label: String, seconds: float) -> Image:
	var frame: Dictionary = scene.present_weather_at(seconds, 0.25)
	for i in 64: await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(image.save_png(folder+mode+"-"+label+".png") == OK, label)
	if frame.is_empty(): return image
	print(label," exposure ",frame.exposure," rain ",frame.rain," snow ",frame.snow," wet ",frame.wetness)
	if label == "rain": check(frame.rain > 0 and frame.exposure == 1, "open river")
	if label == "drying": check(frame.rain == 0 and frame.wetness > 0, "drying bank")
	return image

func measure(seconds: float) -> void:
	var rid := root.get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(rid,true)
	var series := [[],[],[],[]]
	var last := Time.get_ticks_usec()
	var prior := -1
	var changes := 0
	for i in 360:
		scene.present_weather_at(seconds + i / 60.0, 1.0 / 60.0)
		if scene.v7_enabled:
			var tick: int = scene.weather_views[0]._tick
			if tick != prior and i >= 120: changes += 1
			prior = tick
		await RenderingServer.frame_post_draw
		var now := Time.get_ticks_usec()
		if i >= 120:
			series[0].append(RenderingServer.viewport_get_measured_render_time_gpu(rid))
			series[1].append(RenderingServer.viewport_get_measured_render_time_cpu(rid))
			series[2].append((now-last)/1000.0)
		last = now
	RenderingServer.viewport_set_measure_render_time(rid,false)
	if scene.v7_enabled:
		check(changes >= 2, "dynamic sky ticks")
		for i in 40:
			last = Time.get_ticks_usec()
			scene.bridge.weather_sample(Vector3i(scene.camera.position.floor()))
			series[3].append((Time.get_ticks_usec()-last)/1000.0)
	for values in series:
		if values.is_empty(): continue
		values.sort()
		print(mode," ",seconds," ms p50/p95 ",values[values.size()/2-1]," / ",values[values.size()*95/100-1])
