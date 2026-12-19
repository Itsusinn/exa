extends "res://tests/editing.gd"
## Window sizes never exceed the initial Forward+ budget. Read only the game viewport.
const SIZES := [Vector2i(1280,800),Vector2i(1280,720),Vector2i(800,500)]
var folder := ProjectSettings.globalize_path("res://../target/v12/review-%d-%d/" % [OS.get_process_id(),Time.get_ticks_usec()])
var hud

func resize_for(index: int) -> void:
	root.size = SIZES[index]
	hud.menu.ui_scale.select(index+1)
	hud.menu._apply_ui_scale()
	for frame in 6: await process_frame
	check(root.size == SIZES[index] and Engine.max_fps == 60,"window and cap")

func shot(label: String) -> void:
	for frame in 9:
		if scene.state.ready: hud.update_state(scene.state,scene.captured)
		await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	var file := "%dx%d-%s.png" % [root.size.x,root.size.y,label]
	check(image.get_size() == (Vector2i(1152,720) if root.size == SIZES[1] else root.size),"canvas resolution")
	check(not scene._owns_pointer and Input.mouse_mode == Input.MOUSE_MODE_VISIBLE,"virtual input")
	check(image.save_png(folder+file) == OK,file)

func sample() -> void:
	var rid := root.get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(rid,true)
	for i in 32: await RenderingServer.frame_post_draw
	var series := [[],[],[]]
	var last := Time.get_ticks_usec()
	for i in 64:
		await RenderingServer.frame_post_draw
		var now := Time.get_ticks_usec()
		series[0].append(RenderingServer.viewport_get_measured_render_time_gpu(rid))
		series[1].append(RenderingServer.viewport_get_measured_render_time_cpu(rid))
		series[2].append((now-last)/1000.0)
		last = now
	for values in series:
		values.sort()
		print("V12_TIME ms p50/p95 ",values[31]," / ",values[60])
	RenderingServer.viewport_set_measure_render_time(rid,false)

func tank_slot() -> int:
	for i in 9:
		if scene.state.inventory_slots[i].get("item_id") == "exa:tank": return i
	return -1

func run() -> void:
	if (RenderingServer.get_current_rendering_method() != "forward_plus" or root.size != SIZES[0]
			or Engine.max_fps != 60 or DisplayServer.get_name() == "headless" or AudioServer.get_driver_name() != "Dummy"):
		push_error("Expected Forward+ 1280x800 --max-fps 60")
		quit(1)
		return
	print("V12_PATH=",folder," ",RenderingServer.get_video_adapter_name())
	DirAccess.make_dir_recursive_absolute(folder)
	for key in ["SETTINGS","SAVE","IDENTITY","CERT","COLUMN_DESIGN"]:
		OS.set_environment("EXA_"+key+"_PATH",folder+key+".cfg")
	OS.set_environment("EXA_BIND","127.0.0.1:0")
	scene = load("res://scenes/main.tscn").instantiate()
	scene._scripted_input = true
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.add_child(scene)
	scene.set_process(false)
	scene._auto_activate_controls = false
	hud = scene.hud
	hud.menu.loading_settings = true
	for i in SIZES.size():
		await resize_for(i)
		hud.menu.show_page("home")
		await shot("home")
		hud.menu.show_page("singleplayer")
		await shot("solo")
		hud.menu.open_settings()
		await shot("settings")
	hud.menu.show_page("home")
	await resize_for(0)
	scene._singleplayer()
	scene._focus_gained()
	if not await settle(func(): return scene.state.ready and scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty() and not scene._gi_pending):
		check(false,"world ready")
	else:
		check(scene.environment.sdfgi_enabled and root.msaa_3d == Viewport.MSAA_4X,"SDFGI and 4x MSAA")
		check(not scene.captured and hud.mouse_hint.visible,"free on entry")
		scene.bridge.send_chat("/industry kit")
		if await settle(func(): return tank_slot() >= 0):
			scene._select_hotbar(tank_slot())
			check(await settle(func(): return scene.state.selected_slot == tank_slot()),"hold tank")
			await gallery()
		else: check(false,"tank kit")
	scene._leave_game(false)
	check(await settle(func(): return scene.pending_action.is_empty()),"shutdown")
	scene.free()
	quit(1 if failed else 0)

func gallery() -> void:
	var feet: Vector3 = scene.state.body_position
	aim(feet+Vector3(0,-0.5,-3))
	scene._process(0.0)
	var view = scene.industry
	var design = scene.distillation
	var valve: Dictionary = scene.bridge.equipment_model_layout({"kind":view.Kind.VALVE,"axis":0})
	valve.id = 31
	valve.reading = {"status":"flowing","flow_m3_s":-1234.56789,"temperature_k":323.15,"pressure_pa":150250.0}
	view.records[valve.id] = valve
	for i in SIZES.size():
		await resize_for(i)
		scene._focus_gained()
		scene._process(0.0)
		scene.present_weather_at(28800,1.0)
		await shot("free")
		click(MOUSE_BUTTON_LEFT)
		scene._process(0.0)
		check(scene.captured and view.preview.visible,"live placement")
		scene.first_person.present(scene.state,true,0.5)
		hud.held_until = Time.get_ticks_msec()+5000
		hud.update_state(scene.state,true)
		await shot("tank")
		if i == 0: await sample()
		scene.present_weather_at(82800,1.0)
		await shot("night")
		scene.present_weather_at(28800,1.0)
		scene._release_mouse()
		hud.inventory_open = true
		scene._process(0.0)
		hud.panel.player_slots[tank_slot()].grab_focus()
		await shot("bag")
		hud.panel.player_slots[tank_slot()].activated.emit("player",tank_slot(),MOUSE_BUTTON_LEFT,false)
		await shot("selected")
		hud.panel.clear_selection()
		hud.log_open = true
		hud.update_state(scene.state,false)
		await shot("journal")
		scene._close_inventory()
		hud.equipment_open = true
		hud.update_state(scene.state,false)
		view.show_device(valve)
		view.valve_buttons[2].grab_focus()
		await shot("valve")
		view._feedback("设备设置已被其他操作更新，请读取当前设置。".repeat(3),true)
		view.detail_switch.button_pressed = true
		await shot("conflict")
		view.close()
		check(design.show_design(scene),"design")
		design.fields.trays.get_line_edit().grab_focus()
		await shot("design")
		design._calculate()
		check(await settle(func(): return not design.result_spec.is_empty()),"steady state")
		design._show_report()
		await shot("report")
		var area: Rect2 = design.scroll.get_global_rect()
		check(area.encloses(design.reading.get_global_rect()) and area.encloses(design.profile.get_global_rect()),"report includes both lines")
		scene._close_distillation()
