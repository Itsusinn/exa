extends "res://tests/crafting_survival.gd"
## Start a fresh default-seed survival server. Supply EXA_TEST_ADDRESS,
## EXA_CERT_PATH, EXA_IDENTITY_PATH and EXA_SETTINGS_PATH in an isolated folder.
## No preloaded resources, modified map, console commands or direct gameplay RPCs.
const IRON := "exa:iron_ore"
const FRAME := "exa:vehicle/frame"
const AXLE := "exa:vehicle/axle"
const SEAT := "exa:vehicle/seat"
var receipt := 0

func finish() -> void:
	print("R7_SURVIVAL_DRIVE_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func run() -> void:
	# The embedded Windows host can reset the flag during window startup.
	if DisplayServer.get_name() != "headless":
		for i in 5: await process_frame
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		if not check(root.unfocusable, "passive graphics window"):
			finish()
			return
	var cert := OS.get_environment("EXA_CERT_PATH")
	var address := OS.get_environment("EXA_TEST_ADDRESS")
	folder = cert.get_base_dir()
	if not check(not address.is_empty() and FileAccess.file_exists(cert) \
			and OS.has_environment("EXA_IDENTITY_PATH") and OS.has_environment("EXA_SETTINGS_PATH"), "isolated authority"):
		finish()
		return
	render_size = Vector2i(1280, 800)
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene._auto_activate_controls = false
	root.focus_exited.disconnect(scene._focus_lost)
	scene._focus_gained()
	hud = scene.hud
	page = hud.craft_page
	hud.menu.loading_settings = true
	await resize(render_size, 0)
	if not check(scene._scripted_input and not scene._owns_pointer, "virtual controls only"):
		finish()
		return
	scene._connect_game(address, "Prospector", cert)
	if check(await wait_for(func(): return scene.state.ready and scene.state.grounded \
			and scene.state.loaded_sections == 392 and scene.state.game_mode == "survival", 40.0), "natural spawn"):
		if not await prospect(): failed = true
	await leave()
	scene.queue_free()
	await process_frame
	finish()

func approach(point: Vector2) -> bool:
	for i in 160:
		var feet: Vector3 = scene.state.body_position
		var offset := point - Vector2(feet.x, feet.z)
		if offset.length() < 0.09:
			await create_timer(0.2).timeout
			await layout()
			print("ARRIVED ", scene.state.body_position)
			return true
		scene.yaw = atan2(offset.x, -offset.y)
		Input.action_press("forward")
		if feet.x > 46 and feet.y < 25.2: Input.action_press("jump")
		scene._process(1.0 / 30.0)
		Input.action_release("forward")
		Input.action_release("jump")
		await create_timer(0.036).timeout
	print("STALLED ", scene.state.body_position, " goal=", point)
	return false

func prospect() -> bool:
	print("BIRTH ", tally(), " ", scene.state.body_position)
	if not check(tally() == {BAR:1, "exa:ration":2, "exa:drinking_water":2, "exa:bandage":2}, "standard first life"): return false
	if not await select_slot(7): return false
	await walk(0, 16)
	await walk(PI / 2, 29)
	for i in 3:
		if i == 2:
			if not await approach(Vector2(40.5, 26.5)): return false
			scene.pitch = 1.45
		else:
			aim(Vector3(40.01, 25.5 + i, 26.5))
		var wood := target()
		print("PINE ", wood)
		if wood.get("item_id") != "exa:pine_wood" or not await mine(wood): return false
	if not await approach(Vector2(41.5, 26.5)): return false
	if not await approach(Vector2(49.5, 29.5)): return false
	await capture("exploration")
	scene.pitch = -1.45
	for i in 30:
		if scene.state.body_position.y < 9.1: break
		var hit := target()
		print("SHAFT ", hit)
		if not await mine(hit): return false
		if not await wait_for(func(): return scene.state.grounded and scene.state.body_position.y < hit.position.y + 0.1, 3.0): return false
	if not check(absf(scene.state.body_position.y - 9.0) < 0.1, "iron stratum"): return false
	# Clear a level three-wide drive in the vein. Every block must be
	# reachable by the real crosshair and credited to the backpack.
	for depth in range(5):
		for dx in [0, -1, 1]:
			if depth == 0 and dx == 0: continue
			for dy in [1, 0, 2]:
				var cell := Vector3i(49 + dx, 9 + dy, 29 - depth)
				aim(Vector3(cell) + Vector3.ONE * 0.5)
				var hit := target()
				print("GALLERY ", cell, " ", hit)
				if hit.get("position") != cell or not await mine(hit): return false
	print("HARVEST ", tally())
	if not check(count_item(IRON) == 27 and count_item(STONE) == 10, "mined ore and stone"): return false
	for i in 3:
		if not await produce("exa:plank_from_pine_log", PLANK, 4): return false
	if not await produce("exa:craft_stone_hammer", HAMMER, 1): return false
	if not await produce("exa:vehicle_frame", FRAME, 1): return false
	for i in 2:
		if not await produce("exa:vehicle_axle", AXLE, 1): return false
	if not await produce("exa:vehicle_seat", SEAT, 1): return false
	var hammer: Dictionary = scene.state.inventory_slots[slot_of(HAMMER)]
	if not check(count_item(PLANK) == 2 and count_item(IRON) == 20 and count_item(STONE) == 8 \
			and hammer.durability == 31 and count_item(FRAME) == 1 and count_item(AXLE) == 2 \
			and count_item(SEAT) == 1, "materials, parts and hammer wear"): return false
	await capture("parts")
	key(KEY_TAB)
	await layout()
	if not focus_world(): return false
	aim(Vector3(49.5, 9.0, 27.5))
	for i in 6:
		scene._process(1.0 / 30.0)
		await create_timer(0.035).timeout
	key(KEY_V)
	if not await command("放置车架 · 背包 ", FRAME): return false
	if not await command("装配与维护"): return false
	if not await command("安装前轴 · 背包 ", AXLE): return false
	if not await command("安装后轴 · 背包 ", AXLE): return false
	if not await command("安装车座 · 背包 ", SEAT): return false
	if not await command("返回车辆"): return false
	await capture("assembled")
	if not await command("检查车辆") or not await command("上车"): return false
	if not check(await wait_for(func(): return scene.state.frontier.driving), "driver seated"): return false
	key(KEY_ESCAPE)
	if not focus_world(): return false
	var origin: Vector3 = scene.state.body_position
	var ack: int = scene.state.frontier.ack
	await walk(0, 14)
	for i in 36:
		scene._process(1.0 / 30.0)
		await create_timer(0.035).timeout
	if not check(await drain_inputs(), "drive settled"): return false
	print("DRIVE ", origin, " -> ", scene.state.body_position, " ", scene.state.frontier)
	await capture("drive")
	return check(scene.state.frontier.driving and scene.state.frontier.ack > ack \
		and scene.state.pending == 0 and scene.state.body_position.z < origin.z - 0.2 \
		and scene.state.frontier.vehicles[0].driver == scene.state.player_id \
		and absf(scene.state.frontier.vehicles[0].anchor.z - scene.state.body_position.z) < 0.01, "acknowledged pedal drive")

func drain_inputs() -> bool:
	for i in 60:
		await layout()
		if scene.state.pending == 0: return true
		await create_timer(0.035).timeout
	return false

func produce(id: String, output: String, amount: int) -> bool:
	if not await choose(id): return false
	var before := count_item(output)
	var revision: int = scene.state.inventory_revision
	if not check(page.selected.available and not page.action.disabled, "available " + id): return false
	await click(page.action)
	if not check(page.start_ticket > 0, "confirm " + id): return false
	await click(page.action)
	var ticket: int = page.view.pending_id
	if not check(ticket > 0 and await wait_for(func(): return page.view.result_id == ticket \
			and page.view.result_kind == "completed" and page.view.result_status == "success", 12.0), "completed " + id): return false
	print("CRAFT ", id, " ", tally())
	return check(scene.state.inventory_revision == revision + 1 and count_item(output) == before + amount, "credit " + output)

func command(prefix: String, part := "") -> bool:
	await create_timer(0.26).timeout
	await layout()
	var panel = scene.frontier
	var before := 0 if part.is_empty() else count_item(part)
	var rev: int = scene.state.inventory_revision
	for button in panel.buttons.get_children():
		if not button.text.begins_with(prefix): continue
		panel.actions.ensure_control_visible(button)
		await process_frame
		if not check(button.is_visible_in_tree() and not button.disabled, "control " + prefix): return false
		mouse(button.get_global_rect().get_center())
		if prefix in ["装配与维护", "返回车辆"]: return true
		receipt += 1
		var expected := "车辆请求 #%d  成功" % receipt
		if not check(await wait_for(func(): return panel.feedback.text.contains(expected), 3.0), expected):
			print("REJECT ", panel.feedback.text)
			return false
		print("SERVICE ", panel.feedback.text, " ", panel.description.text)
		return part.is_empty() or check(count_item(part) == before - 1 and scene.state.inventory_revision == rev + 1, "debit " + part)
	print("MISSING ", prefix, " ", panel.description.text, " ", panel.feedback.text)
	return false
