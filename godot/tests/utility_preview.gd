extends SceneTree
## Use a fresh utility::utility_bridge_fixture for each run (EXA_UTILITY_FIXTURE).
## Live checks exercise the normal Main/IndustryView path. The display matrix
## supplies example readouts separately and never applies a placement.
const Kind = preload("res://src/industry_models.gd").Kind
const RANGE := "近区推断（范围外接线未知，以服务端为准）· "
const SUMMARY := "相邻电缆 2 段，同网可见 4 台发电机，开启且有燃料 2 台。"
const EXAMPLES := "#1234567890123456789 关闭 960000000 mJ、#1234567890123456790 开启 239800000 mJ、#1234567890123456791 开启 240000000 mJ 等"
var scene: Node3D
var hud: CanvasLayer
var hint: VBoxContainer
var shots := ""
var failed := false
var checks := 0
var reads := 0
var example := {}

func _initialize() -> void:
	call_deferred("run")

func check(ok: bool, message: String) -> bool:
	checks += 1
	if ok: print("PASS ", message)
	else:
		failed = true
		push_error(message)
	return ok

func setup() -> bool:
	var token := OS.get_environment("EXA_UTILITY_FIXTURE")
	var pattern := RegEx.create_from_string("^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$")
	var folder := ProjectSettings.globalize_path("res://../target/r6-d2-validation/quic").path_join(token)
	if not check(pattern.search(token) != null and FileAccess.file_exists(folder.path_join("alice.uuid")) \
			and FileAccess.file_exists(folder.path_join("world.bin")) \
			and FileAccess.get_file_as_string(folder.path_join("utility-bridge.txt")) == token \
			and not FileAccess.file_exists(folder.path_join("started")), "fresh isolated QUIC fixture"): return false
	if DisplayServer.get_name() != "headless":
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		print("WINDOW=", root.size, " RENDERER=", RenderingServer.get_current_rendering_method())
		if not check(root.unfocusable and OS.get_environment("EXA_AUDIT_PARENT").to_int() > 0 \
				and RenderingServer.get_current_rendering_method() == "forward_plus" \
				and root.size in [Vector2i(1280, 800), Vector2i(800, 500)],
				"embedded Forward+ window"): return false
		shots = ProjectSettings.globalize_path("res://../target/r6-e2c-validation").path_join(token)
		if not check(DirAccess.make_dir_recursive_absolute(shots) == OK, "isolated screenshots"): return false
	var marker := FileAccess.open(folder.path_join("started"), FileAccess.WRITE)
	if not check(marker != null, "mark fixture in use"): return false
	marker.close()
	OS.set_environment("EXA_SAVE_PATH", folder.path_join("world.bin"))
	OS.set_environment("EXA_IDENTITY_PATH", folder.path_join("alice.uuid"))
	for key_name in ["CERT", "SETTINGS", "COLUMN_DESIGN"]:
		OS.set_environment("EXA_" + key_name + "_PATH", folder.path_join(key_name + ".bin"))
	print("FIXTURE=", folder, " SHOTS=", shots, " USER=", OS.get_user_data_dir())
	return true

func settle(ready: Callable, seconds := 30) -> bool:
	var deadline := Time.get_ticks_msec() + seconds * 1000
	while Time.get_ticks_msec() < deadline:
		scene._process(1.0 / 30)
		if ready.call(): return true
		if scene.state.local_error: break
		await create_timer(0.03).timeout
	print("TIMEOUT ", scene.state.status, " ", scene.state.body_position, " ", scene.industry.placement)
	return false

func login() -> bool:
	scene._singleplayer(true)
	return check(await settle(func():
		var s: Dictionary = scene.state
		return s.local_running and s.connected and s.ready and s.grounded and s.game_mode == "survival" \
			and s.selected_slot == 8 and s.equipment_count == 4 and absf(s.body_position.y - 110) < 0.01 \
			and s.loaded_sections == 392 and scene.terrain_pending.is_empty(), 60),
		"authenticated embedded survival login, selected cable, terrain uploaded")

func leave() -> bool:
	scene._leave_game(false)
	return check(await settle(func():
		return scene.pending_action.is_empty() and not scene.state.local_running and not scene.state.connected \
			and not scene.state.shutdown_pending and not scene.state.local_error and cleared(), 60),
		"no hints after disconnect and checkpoint")

func cleared() -> bool:
	return not hint.power.visible and not hint.water.visible and hint.power.text == "" and hint.water.text == ""

func click() -> void:
	var event := InputEventMouseButton.new()
	event.pressed = true
	event.button_index = MOUSE_BUTTON_LEFT
	scene._unhandled_input(event)

func look(yaw: float, pitch: float) -> void:
	var event := InputEventMouseMotion.new()
	var rate: float = 0.0025 * hud.menu.sensitivity.value * root.content_scale_factor
	event.relative = Vector2(yaw - scene.yaw, scene.pitch - pitch) / rate
	scene._unhandled_input(event)
	scene._process(0.0)

func key(code: Key) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.physical_keycode = code
	event.pressed = true
	scene._input(event)
	scene._process(0.0)

func layout(label: String) -> void:
	for i in 4: await process_frame
	var plate := hint.get_global_rect().grow_individual(12, 5, 12, 5)
	check(hint.visible and root.get_visible_rect().encloses(plate), label + " fits " + str(root.size))
	for control in [hud.reticle, hud.hotbar, hud.vitals, hud.top, hud.craft_notice]:
		if control.visible:
			check(not plate.intersects(control.get_global_rect()), label + " clears " + control.name)
	for line in hint.get_children():
		if not line.visible: continue
		check(line.mouse_filter == Control.MOUSE_FILTER_IGNORE and line.focus_mode == Control.FOCUS_NONE \
			and plate.encloses(line.get_global_rect()), "passive line inside plate")
		if line == hint.power or line == hint.error:
			check(line.get_visible_line_count() >= mini(2, line.get_line_count()),
				"wrapped rows visible " + str(line.get_visible_line_count()) + " of " + str(line.get_line_count()))
			continue
		var width: float = line.get_theme_font("font").get_string_size(line.text,
			HORIZONTAL_ALIGNMENT_LEFT, -1, line.get_theme_font_size("font_size")).x
		check(width <= line.size.x, "unclipped " + line.text)

func shot(label: String) -> void:
	if shots.is_empty(): return
	for i in 8: await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(image.get_size() == root.size and image.save_png(shots.path_join(label + ".png")) == OK,
		"saved " + label + " " + str(image.get_size()))

func live() -> void:
	scene._focus_gained()
	click()
	look(0, -0.8)
	var ghost: Dictionary = scene.bridge.equipment_preview(scene.yaw, scene.pitch)
	var actual: Dictionary = scene.bridge.utility_preview_hints(scene.yaw, scene.pitch)
	print("LIVE ", ghost.get("origin"), " ", actual)
	if not check(scene.captured and not scene._owns_pointer and scene.industry.preview.visible \
			and ghost.get("kind") == Kind.CABLE and ghost.valid and ghost == scene.industry.placement \
			and ghost == hud.equipment_placement and actual.power.begins_with(RANGE) \
			and hint.power.text == actual.power and hint.power.visible and not hint.water.visible \
			and hint.actions.text.contains("右键建造"), "virtual cable ghost matches bridge, unchanged"): return
	await layout("live cable")
	await shot("cable")
	look(atan2(-1.0, 2.0), -0.62)
	var adjacent: Dictionary = scene.bridge.utility_preview_hints(scene.yaw, scene.pitch)
	print("ADJACENT ", scene.industry.placement.get("origin"), " ", adjacent)
	check(scene.industry.placement.get("origin") != ghost.origin and adjacent.get("power", "") != actual.power \
		and adjacent.get("power") == hint.power.text and hint.power.text.contains("开启且有燃料"),
		"moving candidate shows nearby generator")
	await layout("adjacent cable")
	await shot("adjacent")
	look(0, 1.2)
	check(cleared() and scene.industry.placement.is_empty(), "empty sky clears diagnosis")
	look(0, -0.8)
	key(KEY_1)
	check(await settle(func(): return scene.state.selected_slot == 0 and cleared()), "wood clears diagnosis")
	key(KEY_9)
	check(await settle(func(): return scene.state.selected_slot == 8 and hint.power.visible), "cable restores diagnosis")
	key(KEY_TAB)
	check(hud.inventory_open and cleared() and not hint.visible, "inventory hides hints")
	key(KEY_ESCAPE)
	click()
	look(0, -0.8)
	check(hint.power.visible, "recapture restores current hint")
	scene._focus_lost()
	check(cleared() and not scene.captured, "focus loss clears immediately")
	scene._focus_gained()
	click()
	look(0, -0.8)
	scene._release_mouse()
	check(cleared() and not scene.captured, "pointer release clears immediately")
	click()
	look(0, -0.8)

func sample(_yaw: float, _pitch: float) -> Dictionary:
	reads += 1
	return example

func refresh(state: Dictionary) -> void:
	hud.update_utility_preview(state, true, sample, 0, 0)
	hud.update_state(state, true)

func matrix(state: Dictionary) -> void:
	# The HUD receives deliberate conflicts. No fake device enters IndustryView.
	scene.industry.preview.hide()
	hud.clear_utility_preview()
	hud.equipment_target = {}
	hud.container_target = {}
	hud.equipment_placement = {"kind":Kind.WATER_INTAKE, "origin":Vector3i.ZERO, "axis":0,
		"axis_count":1, "name":"取水机", "tank":false, "valid":true, "reason":""}
	var build: Dictionary = hud.equipment_placement
	state.merge({"near_spawn":true, "claim_in":0, "gather_hint":"饮水", "hp":20}, true)
	example = {"water":"近区常压罐 #4 · 水源 (30, 110, 29)", "power":RANGE + SUMMARY + EXAMPLES}
	refresh(state)
	refresh(state)
	check(reads == 1, "stable candidate read once")
	for field in ["revision", "equipment_revision", "generation", "life_generation", "player_id"]:
		var before := reads
		state[field] += 1
		refresh(state)
		check(reads == before + 1, field + " refreshes")
	for change in [{"dead":true}, {"demo":true}, {"connected":false}, {"ready":false},
			{"game_mode":"sandbox"}, {"life_generation":0}]:
		hud.update_utility_preview(state.merged(change, true), true, sample, 0, 0)
		check(cleared(), "clears " + str(change))
		refresh(state)
		check(hint.power.visible, "eligible again")
	for water in ["近区未接罐，请与一台常压罐底层侧面相邻。", "近区邻接多台常压罐，无法确定接罐。",
			"周围尚未加载，接罐或水源未知。", "近区已邻接常压罐，未找到可用水源，请检查正下方、同层或岸边。"]:
		example.water = water
		build.origin += Vector3i.RIGHT
		refresh(state)
		check(hint.water.text == water and hint.target.text.contains("可建造") and not hint.invalid,
			"diagnosis independent of legality " + water)
	check(hint.actions.text.contains("H 饮水") and hint.actions.text.contains("K 领食水") \
		and hint.detail.text.contains("消耗 1 件"), "survival actions and cost retained")
	for size in [Vector2i(1280, 800), Vector2i(800, 500)]:
		if shots.is_empty(): root.size = size
		elif size != root.size: continue
		for scale in [0, 3]:
			hud.menu.ui_scale.select(scale)
			hud.menu._apply_ui_scale()
			for i in 3:
				refresh(state)
				await process_frame
			await layout("long power + missing source")
			check(hint.power.text == example.power and hint.power.max_lines_visible == 2 \
				and hint.power.get_line_count() > 2, "long generator details bounded")
			if scale == 0: await shot("matrix-intake")
	hud.menu.ui_scale.select(0)
	hud.menu._apply_ui_scale()
	build.kind = Kind.WATER_PURIFIER
	build.name = "净水器"
	example.water = "近区常压罐 #4 · 使用罐内原水"
	hud.equipment_target = {"name":"常压罐", "empty":false}
	state.container_error = "服务端已拒绝上次请求"
	for i in 3:
		refresh(state)
		await process_frame
	check(hint.water.text == example.water and hint.error.text == state.container_error \
		and hint.actions.text.contains("E 查看") and hint.target.text.contains("目标 常压罐"), "target and error retained")
	await layout("purifier with server error")
	await shot("matrix-purifier")
	example = {"power":RANGE + "相邻电缆 0 段，未见接线，需与电缆面相邻。"}
	hud.equipment_target = {}
	hud.container_target = {"position":Vector3i.ZERO}
	hud.block_target = {"name":"箱子"}
	state.container_error = ""
	for device in [[Kind.GENERATOR,"发电机"], [Kind.CABLE,"电缆"], [Kind.PUMP,"泵"]]:
		build.kind = device[0]
		build.name = device[1]
		build.axis_count = 3 if build.kind == Kind.PUMP else 1
		refresh(state)
		check(not hint.water.visible and hint.power.text == example.power \
			and hint.actions.text.contains("E 打开箱子"), "power only " + build.name)
	var previous := reads
	build.axis = 1
	refresh(state)
	check(reads == previous + 1 and hint.actions.text.contains("R 旋转") and hint.detail.text.contains("Y 轴"),
		"axis change and rotation retained")
	build.valid = false
	build.reason = "位置被占用或尚未加载"
	refresh(state)
	check(cleared() and hint.error.text == build.reason and hud.reticle.text == "×" \
		and not hint.actions.text.contains("右键建造"), "blocked placement wins")
	build.valid = true
	refresh(state)
	hud.pipe_route = {"active":true, "valid":false, "held":2}
	refresh(state)
	check(cleared() and hint.target.text.contains("铺管"), "route clears utility lines")
	hud.pipe_route = {}
	refresh(state)
	build.kind = Kind.VALVE
	refresh(state)
	check(cleared(), "ordinary equipment has no diagnosis")

func run() -> void:
	if DisplayServer.get_name() != "headless":
		for i in 5: await process_frame
	else:
		root.size = Vector2i(1280, 800)
	if setup():
		scene = load("res://scenes/main.tscn").instantiate()
		root.add_child(scene)
		scene.set_process(false)
		scene._auto_activate_controls = false
		hud = scene.hud
		hint = hud.interaction_hint
		hud.menu.loading_settings = true
		hud.player_name.text = "Alice"
		scene.bridge.set_identity_path(OS.get_environment("EXA_IDENTITY_PATH"))
		if check(scene._scripted_input, "scripted pointer required") and await login():
			await live()
			var generation: int = scene.state.generation
			if await leave() and await login():
				check(scene.state.generation != generation and cleared(), "relogin starts clear")
				scene._focus_gained()
				click()
				look(0, -0.8)
				check(hint.power.visible, "fresh preview after relogin")
				await matrix(scene.state.duplicate())
		await leave()
		scene.queue_free()
		await process_frame
	print("PREVIEW_CHECKS=", checks, " GODOT_UTILITY_PREVIEW_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
