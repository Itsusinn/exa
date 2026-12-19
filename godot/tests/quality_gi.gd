extends "res://tests/scene_performance.gd"
## Live V7 clock and forest load. Compare a shaded region below the sky
## and above the hotbar. Re-enabling GI should not darken resident terrain.
var cycle: Sky
var reset_frame := -1
var capture_key := "reset"
var last_loading_shade := -1.0

func settle(name: String, destination := Vector3.INF, guard := false, minimum_ms := 0) -> bool:
	capture_key = "reset" if name == "forest_guard" else name
	reset_frame = -1
	last_loading_shade = -1.0
	report[capture_key] = []
	RenderingServer.frame_post_draw.connect(observe_transition)
	var ready := await super.settle(name,destination,guard,minimum_ms)
	# Keep readback outside the steady sample and leave the original settle
	# timer untouched if streaming finishes before probe convergence.
	while ready and reset_frame >= 0 and reset_frame <= 60: await frame()
	RenderingServer.frame_post_draw.disconnect(observe_transition)
	check(phase.gi_resets == 1 and reset_frame > 60, name+" reset count or missing curve")
	if capture_key == "reset":
		check(last_loading_shade >= 0 and not report.reset.is_empty(), "missing final direct-light frame")
		if not report.reset.is_empty():
			check(absf(report.reset[0].shade-last_loading_shade)<12.0,"jump on GI activation")
	check_fill_stopped()
	return ready

func check_fill_stopped() -> void:
	check(not RenderingServer.frame_post_draw.is_connected(scene._step_gi_fill), "GI transition still scheduled")
	for light in scene._gi_fill:
		check(not light.visible and not light.shadow_enabled and light.light_bake_mode == Light3D.BAKE_DISABLED, "GI fill leaked")

func observe_transition() -> void:
	if scene.gi_resets>0 and reset_frame<0: reset_frame = 0
	if reset_frame<0:
		if scene._gi_pending and scene.state.get("loaded_sections",0)==392 and scene.terrain_pending.size() in [1,2]:
			check(not scene.environment.sdfgi_enabled and scene.hud.gi_toggle.button_pressed,"GI during loading")
			last_loading_shade = luminance(root.get_texture().get_image())
			report[capture_key+"_loading"] = last_loading_shade
		return
	if reset_frame <= 60:
		var image := root.get_texture().get_image()
		if reset_frame in [0,1,3,12,24,36,60]:
			check(image.save_png(folder.path_join("%s_%02d.png"%[capture_key,reset_frame]))==OK,"GI transition capture")
		var shade_value := luminance(image)
		report[capture_key].append({"frame":reset_frame,"shade":shade_value,"ms":Time.get_ticks_msec()})
	reset_frame += 1

func leave(name: String) -> void:
	if name == "shutdown_clean":
		check(not scene._gi_pending and scene.environment.sdfgi_enabled, "reconnect GI")
		check(scene.environment.sky == cycle and scene.sun.directional_shadow_max_distance == 100, "reconnect sky and shadows")
	await super.leave(name)
	check(scene.environment.sky != cycle and scene.environment.sdfgi_enabled, "restore baseline sky and GI on exit")

func shade(name: String) -> float:
	await sample(name)
	check(scene.environment.sky == cycle and scene.environment.tonemap_exposure == 1.0, "sky or exposure changed")
	# V10 at the forest camera: 185 straw + 28 rush - 2 pebbles.
	check(phase.vegetation.instances == 6786 and phase.near_nodes == 143, "forest geometry changed")
	check(phase.shadow_distance == (48 if name == "low" else 100), "shadow lifecycle")
	check(phase.sdfgi == (name not in ["low","gi_off"]), "GI lifecycle")
	var image := Image.load_from_file(folder.path_join(name+".png"))
	phase.shade = luminance(image)
	print(name," luma=",phase.shade," sun=",scene.sun.rotation," sky=",scene.environment.sky.get_instance_id())
	return phase.shade

func luminance(image: Image) -> float:
	# Keep the focus-dependent first-person glove out of the lighting sample.
	var value := 0.0
	var count := 0
	for y in range(360,720,4):
		for x in range(160,880,4):
			value += image.get_pixel(x,y).get_luminance()*255.0
			count += 1
	return value/count

func route() -> void:
	check(not scene._gi_pending and scene.environment.sdfgi_enabled, "startup GI")
	cycle = scene.environment.sky
	scene.pitch = -0.24
	scene.yaw = 0
	if not await settle("forest_guard",Vector3(-191.5,37,11.5),true): return
	report.transition = report.reset
	check(phase.gi_resets==1 and not report.transition.is_empty(),"one GI activation on destination load")
	check(not scene._gi_pending, "destination GI")
	var arrival := await shade("arrival_high")
	var hold := await shade("hold_high")
	scene.hud.gi_toggle.button_pressed = false
	var direct := await shade("gi_off")
	scene.hud.gi_toggle.button_pressed = true
	var restored := await shade("gi_restored")
	scene.hud.menu.set_quality("low")
	await shade("low")
	scene.hud.menu.set_quality("high")
	var back := await shade("return_high")
	check(absf(direct-hold)>10.0, "GI has no visible effect")
	check(absf(hold-arrival)<3.0 and absf(restored-hold)<3.0 and absf(back-hold)<3.0,"inconsistent high GI")
	check_curve(report.transition, hold)
	# Additional low-rate user toggle, after all original timed samples.
	var original_cap := Engine.max_fps
	Engine.max_fps = 20
	begin()
	scene.hud.gi_toggle.button_pressed = false
	await frame()
	check_fill_stopped()
	capture_key = "slow"
	report.slow = []
	reset_frame = 0
	RenderingServer.frame_post_draw.connect(observe_transition)
	await frame()
	scene.hud.gi_toggle.button_pressed = true
	for i in 60: await frame()
	RenderingServer.frame_post_draw.disconnect(observe_transition)
	Engine.max_fps = original_cap
	check_curve(report.slow, hold)
	check_fill_stopped()
	check(scene.gi_resets == 0 and scene.environment.sdfgi_enabled, "user toggle invalidated GI again")

func check_curve(curve: Array, stable: float) -> void:
	check(curve.size() == 61, "missing GI frames")
	if curve.is_empty(): return
	var previous_shade: float = curve[0].shade
	for point in curve:
		check(point.shade >= stable-3.0 and point.shade <= curve[0].shade+3.0, "GI brightness overshoot")
		check(absf(point.shade-previous_shade)<12.0, "GI brightness jump")
		previous_shade = point.shade
	check(absf(previous_shade-stable)<3.0, "GI did not converge")
