extends SceneTree
## One new utility::utility_bridge_fixture per run. Only virtual viewport input
## submits actions. Manual scene ticks let us inspect the UI before a reply.
const TOGGLE := "Actions/Controls/Toggle"
const LOAD := "Actions/Controls/Load"
const COLLECT := "Actions/Controls/Collect"
const REVIEW := "Actions/Loss/Review"
const CANCEL := "Confirmation/Decision/Cancel"
const CONFIRM := "Confirmation/Decision/Confirm"
const Kind = preload("res://src/industry_models.gd").Kind
var scene: Node3D
var inspector
var ui
var folder: String
var shots: String
var failed := false
var checks := 0
var review_point: Vector2
var dimensions := Vector2i(1280, 800)

func _initialize() -> void:
	if DisplayServer.get_name() != "headless": root.unfocusable = true
	create_timer(240).timeout.connect(func():
		check(false, "deadline")
		finish())
	call_deferred("run")

func check(ok: bool, description: String) -> bool:
	checks += 1
	if ok:
		print("PASS ", description)
	else:
		failed = true
		push_error(description)
	return ok

func until(predicate: Callable, seconds := 15.0) -> bool:
	var deadline := Time.get_ticks_msec() + int(seconds * 1000)
	while Time.get_ticks_msec() < deadline:
		scene._process(1.0 / 30)
		if predicate.call(): return true
		if scene.state.local_error: break
		await create_timer(0.03).timeout
	print("TIMEOUT ", scene.state.status, " ", scene.state.body_position, " ", scene.state.equipment_count,
		" ", scene.bridge.utility_status(), " ", inspector.feedback.text, " ", ui._hints.text)
	return false

func layout() -> void:
	for i in 4: await process_frame

func key(code: Key, shift := false) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.physical_keycode = code
	event.shift_pressed = shift
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)

func mouse(point: Vector2, index := MOUSE_BUTTON_LEFT) -> void:
	var event := InputEventMouseButton.new()
	event.position = point
	event.global_position = point
	event.button_index = index
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)

func aim(point: Vector3) -> void:
	var delta: Vector3 = point - scene.state.body_position - Vector3.UP * 1.58
	var yaw := atan2(delta.x, -delta.z)
	var pitch := atan2(delta.y, Vector2(delta.x, delta.z).length())
	var motion := InputEventMouseMotion.new()
	motion.position = root.get_visible_rect().get_center()
	var sensitivity: float = 0.0025 * scene.hud.menu.sensitivity.value * root.content_scale_factor
	motion.relative = Vector2(wrapf(yaw - scene.yaw, -PI, PI), scene.pitch - pitch) / sensitivity
	root.push_input(motion, true)

func inspect(id: int) -> bool:
	if inspector.opened: key(KEY_ESCAPE)
	if not scene.captured: mouse(root.get_visible_rect().get_center())
	if not check(scene.captured and not scene._owns_pointer, "first click, virtual pointer"): return false
	aim(Vector3(28.5 + id, 110.5, 30.5) if id != 4 else Vector3(33, 111.5, 31))
	if not check(scene.bridge.equipment_target(scene.yaw, scene.pitch).get("id") == id,
			"real hit #%d" % id): return false
	key(KEY_E)
	return check(inspector.opened and inspector.selected_id == id and not scene.captured
		and ui.is_visible_in_tree() and ui.target == id, "E inspects #%d" % id)

func click(path: String) -> bool:
	await layout()
	var button: Button = ui.get_node_or_null(path)
	if not check(button != null and button.is_visible_in_tree() and not button.disabled,
			"available " + path): return false
	for page in 8:
		var visible: Rect2 = inspector.scroll_area.get_global_rect()
		var point := button.get_global_rect().get_center()
		if visible.has_point(point) and root.get_visible_rect().has_point(point):
			if path == REVIEW: review_point = point
			mouse(point)
			print("CLICK ", path, " ", point)
			return true
		key(KEY_PAGEDOWN if point.y > visible.end.y else KEY_PAGEUP)
		await layout()
	return check(false, "not reachable " + path)

func capture(stem: String) -> void:
	# Synchronize the HUD and camera after E before capturing this frame.
	scene._process(0.0)
	await layout()
	check(root.get_visible_rect().encloses(inspector.panel.get_global_rect())
		and not scene.hud.interaction_hint.visible and not scene.captured and not scene._owns_pointer,
		"panel inside viewport, no world hint " + stem)
	if DisplayServer.get_name() == "headless": return
	await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(root.unfocusable and root.size == dimensions and image.get_size() == dimensions
		and image.save_png(shots.path_join(stem + ".png")) == OK, "passive capture " + stem)

func submit(path: String, reopen := false, cooldown := true) -> bool:
	var id: int = inspector.selected_id
	var before: int = scene.bridge.utility_status().request_id
	if not await click(path): return false
	var wait: Dictionary = scene.bridge.utility_status()
	if not check(wait.state == "pending" and wait.id == id and wait.request_id > before
			and not wait.has("success") and inspector.feedback.text.contains("等待"), "queued, no success yet"): return false
	if reopen:
		var old: Button = ui.get_node(path)
		mouse(old.get_global_rect().get_center())
		check(old.disabled and scene.bridge.utility_status().request_id == wait.request_id, "duplicate blocked")
		if not inspect(id): return false
		check(not ui._actions.is_visible_in_tree() and inspector.feedback.text.contains("等待")
			and scene.bridge.utility_status().state == "pending", "pending across Esc and E")
	if not check(await until(func(): return scene.bridge.utility_status().state == "finished"),
			"private reply"): return false
	var reply: Dictionary = scene.bridge.utility_status()
	print("RECEIPT ", reply)
	if not check(reply.id == id and reply.request_id == wait.request_id and reply.success
			and inspector.feedback.text.contains(reply.message) and inspector.feedback.text.begins_with("成功"),
			"matched success for #%d request %d" % [id, wait.request_id]): return false
	if cooldown:
		var resume := Time.get_ticks_msec() + 350
		if not await until(func(): return Time.get_ticks_msec() >= resume): return false
	return true

func device(id: int) -> Dictionary:
	return inspector.records.get(id, {})

func stock() -> int:
	return device(3).utility.drinking_water

func fuel() -> int:
	return device(1).utility.fuel_mj

func drinks() -> int:
	var total := 0
	for entry in scene.state.inventory_slots:
		if entry.get("item_id") == "exa:drinking_water": total += entry.quantity
	return total

func log_confirmation(stage: String) -> void:
	print("REVIEW ", stage, " scroll=", inspector.scroll_area.scroll_vertical,
		" area=", inspector.scroll_area.get_global_rect(), " review=", ui.get_node(REVIEW).get_global_rect(),
		" click=", review_point, " confirmation=", ui._confirm.get_global_rect(),
		" summary=", ui.get_node("Confirmation/Summary").get_global_rect(),
		" cancel=", ui.get_node(CANCEL).get_global_rect(), " confirm=", ui.get_node(CONFIRM).get_global_rect())

func review(stem: String) -> bool:
	if not await click(REVIEW): return false
	await layout()
	var status: Dictionary = scene.bridge.utility_status()
	if not check(status.ticket > 0 and status.ticket == ui._ticket and ui._confirm.is_visible_in_tree()
			and ui.get_node(CANCEL).has_focus() and not ui.get_node(CONFIRM).has_focus(),
			"original ticket, cancel focused " + stem): return false
	var area: Rect2 = inspector.scroll_area.get_global_rect()
	if stem == "drain-expanded":
		log_confirmation("expanded")
		check(area.encloses(ui._confirm.get_global_rect()), "full expanded confirmation in scroll area")
		for path in ["Confirmation/Summary", CANCEL, CONFIRM]:
			check(area.encloses(ui.get_node(path).get_global_rect()), "fully visible " + path)
		check(ui.get_node(REVIEW).get_global_rect().end.x < ui.get_node(CONFIRM).get_global_rect().position.x,
			"review separated horizontally from confirm")
	check(area.encloses(ui._confirm.get_global_rect()) and ui.get_node(REVIEW).get_global_rect().end.x
		< ui.get_node(CONFIRM).get_global_rect().position.x, "summary and both buttons visible, clear of original click")
	var text: String = ui.get_node("Confirmation/Summary").text
	check(text.contains("%d mJ" % fuel()) and text.contains("不返还") if inspector.selected_id == 1
		else text.contains("mol") and text.contains("内能") and text.contains("不会获得"), "loss shown " + text)
	if stem == "drain-review":
		check(text.begins_with("排空常压罐 #4 将损失全部原水（约 0.25 L），不会获得饮用水。")
			and text.contains("13.877 mol，内能约 20900 J") and not device(4).contents.is_empty()
			and status.state != "pending" and drinks() == 3, "quarter liter loss shown before confirmation")
	if not stem.is_empty(): await capture(stem)
	if stem == "drain-review": return await check_drain_readings(status.ticket)
	return true

func check_world_gauge() -> void:
	var panel: Node3D = inspector.nodes[4].get_node("Instruments")
	var volume: Label3D = panel.get_node("Volume")
	var quantity: Label3D = panel.get_node("Quantity")
	check(volume.text == "0.25 L / 7.125 m³" and quantity.text == "液量  0.004%",
		"world gauge " + volume.text + " " + quantity.text)
	for label: Label3D in [volume, quantity]:
		var width := label.get_aabb().size.x * label.scale.x
		check(label.is_visible_in_tree() and width > 0 and width <= panel.get_node("Face").scale.x,
			"world label fits face %s width %.5f m" % [label.name, width])
	if DisplayServer.get_name() == "headless": return
	# Photograph the same live device head-on without moving the player's camera.
	var view := SubViewport.new()
	view.size = dimensions
	view.world_3d = scene.get_world_3d()
	view.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(view)
	var camera := Camera3D.new()
	view.add_child(camera)
	camera.fov = 45
	camera.position = panel.global_position + panel.global_basis.z * 0.82
	camera.look_at(panel.global_position)
	await layout()
	await RenderingServer.frame_post_draw
	var image := view.get_texture().get_image()
	check(image.get_size() == dimensions and image.save_png(shots.path_join("world-tank.png")) == OK,
		"live tank from inspection camera")
	view.queue_free()

func check_drain_readings(ticket: int) -> bool:
	var amount := "0.25 / 7125.1 L"
	var area: Rect2 = inspector.scroll_area.get_global_rect()
	if inspector.v5:
		await check_world_gauge()
		var board = inspector.dashboard
		check(board.primary.text == "液量  0.004%" and board.metrics.text.get_slice("\n", 0) == amount
			and area.encloses(board.primary.get_global_rect()) and area.encloses(board.metrics.get_global_rect()),
			"quarter liter gauge in view " + board.primary.text + " " + board.metrics.text.get_slice("\n", 0))
		key(KEY_PAGEDOWN)
		await layout()
		var toggle: Button = inspector.detail_switch
		if not check(area.encloses(toggle.get_global_rect()), "tank detail toggle in view"): return false
		mouse(toggle.get_global_rect().get_center())
		await layout()
	key(KEY_PAGEDOWN)
	await layout()
	var details: Label = inspector.details
	check(details.is_visible_in_tree() and details.text.split("\n").has("液量  " + amount)
		and area.encloses(details.get_global_rect()), "quarter liter tank detail in view " + amount)
	await capture("drain-details")
	# Restore the original review layout before exercising cancellation and Esc.
	if inspector.v5:
		var toggle: Button = inspector.detail_switch
		if not area.has_point(toggle.get_global_rect().get_center()):
			key(KEY_PAGEUP)
			await layout()
		if not check(area.has_point(toggle.get_global_rect().get_center()), "collapse control reachable"): return false
		mouse(toggle.get_global_rect().get_center())
		await layout()
		check(not details.visible, "tank detail collapsed")
	key(KEY_PAGEUP)
	await layout()
	return check(scene.bridge.utility_status().ticket == ticket and ui._confirm.is_visible_in_tree()
		and not device(4).contents.is_empty() and drinks() == 3, "reading details preserves original drain ticket")

func check_expanded_review() -> bool:
	var before: Dictionary = scene.bridge.utility_status()
	key(KEY_PAGEDOWN)
	await layout()
	var toggle: Button = inspector.detail_switch
	if not check(inspector.scroll_area.get_global_rect().encloses(toggle.get_global_rect()),
			"expand before cancellation"): return false
	mouse(toggle.get_global_rect().get_center())
	await layout()
	key(KEY_PAGEDOWN)
	await layout()
	if not await click(CANCEL) or not revoked("cancel with details open"): return false
	if not await review("drain-expanded"): return false
	var current: Dictionary = scene.bridge.utility_status()
	if not check(inspector.details.is_visible_in_tree() and toggle.button_pressed
			and current.ticket != before.ticket and current.request_id == before.request_id,
			"new ticket without submission while details stay open"): return false
	mouse(review_point)
	await layout()
	log_confirmation("after repeated click")
	return check(scene.bridge.utility_status().request_id == before.request_id and not device(4).contents.is_empty()
		and scene.bridge.utility_status().ticket == current.ticket, "original click does not drain")

func revoked(label: String) -> bool:
	return check(scene.bridge.utility_status().ticket == 0 and not ui._confirm.is_visible_in_tree()
		and scene.bridge.utility_status().state != "pending", label)

func load_fuel() -> bool:
	if not inspect(2): return false
	check(not ui._actions.visible and ui._hints.text.contains("近区推断") and ui._hints.text.contains("发电机"),
		"read-only cable, limited network")
	await capture("cable")
	if not inspect(1): return false
	await layout()
	key(KEY_TAB)
	check(inspector.panel.is_ancestor_of(root.gui_get_focus_owner()), "initial Tab stays inside inspector")
	key(KEY_TAB)
	key(KEY_TAB, true)
	check(inspector.panel.is_ancestor_of(root.gui_get_focus_owner()), "Shift+Tab stays inside inspector")
	key(KEY_PAGEDOWN)
	await layout()
	check(inspector.scroll_area.scroll_vertical > 0, "PgDn scrolls")
	key(KEY_PAGEUP)
	await layout()
	check(inspector.scroll_area.scroll_vertical == 0, "PgUp returns to actions")
	var selected: int = scene.state.selected_slot
	for code in [KEY_F, KEY_G, KEY_1, KEY_SLASH, KEY_K, KEY_H, KEY_E]: key(code)
	check(not scene.attack and not scene.pickup and scene.state.selected_slot == selected
		and not scene.hud.chat.has_focus() and inspector.opened, "world actions suppressed")
	if not await click("Actions/Fuels/Slot0"): return false
	if not check(ui._slot == 0 and ui.get_node("Actions/Fuels/Slot0").text.contains("240000000 mJ"),
			"wood selected"): return false
	if not await click("Actions/Fuels/Slot11"): return false
	if not check(ui._slot == 11 and ui.get_node("Actions/Fuels/Slot11").text.contains("960000000 mJ")
			and ui.get_node(LOAD).text.contains("12"), "coal slot and single dose"): return false
	await capture("coal")
	if not await submit(LOAD, true): return false
	if not check(await until(func(): return fuel() == 960000000 and scene.state.inventory_slots[11].quantity == 1)
			and scene.state.inventory_slots[0].quantity == 2, "only twelfth slot debited"): return false
	if not await review("discard-review"): return false
	if not await click(CANCEL) or not revoked("discard cancelled"): return false
	if not await review("") or not await click("Actions/Fuels/Slot0"): return false
	if not revoked("other selection cancels"): return false
	if not await review(""): return false
	scene._focus_lost()
	check(not inspector.opened and not scene.captured and fuel() == 960000000, "blur closes, no burn")
	scene._focus_gained()
	if not revoked("blur revokes") or not inspect(1) or not await review(""): return false
	if not inspect(3) or not revoked("change target via Esc and E"): return false
	return not failed

func produce() -> bool:
	if not await submit(TOGGLE): return false
	if not check(await until(func(): return device(3).enabled and ui._hints.text.contains("供电不足"))
			and ui._hints.text.contains("常压罐 #4") and ui._hints.text.contains("以服务端为准")
			and fuel() == 960000000 and stock() == 0, "no power, no production, no burn"): return false
	await capture("unpowered")
	if not await click("Actions/Batch/Max") or not await click(COLLECT): return false
	check(inspector.feedback.text.contains("饮用水不足") and drinks() == 0 and stock() == 0
		and scene.bridge.utility_status().state != "pending", "no partial fulfillment")
	await capture("batch-denied")
	if not inspect(1) or not await submit(TOGGLE, false, false): return false
	if not check(await until(func(): return device(1).enabled and ui.get_node(REVIEW).disabled),
			"running generator cannot discard"): return false
	if not inspect(4) or not await review(""): return false
	if not check(await until(func(): return scene.bridge.utility_status().ticket == 0)
			and inspector.feedback.visible and not ui._confirm.visible, "changing water invalidates old drain"): return false
	if not inspect(3): return false
	if not await click("Actions/Batch/One"): return false
	for i in 2:
		if not await click("Actions/Batch/Plus1"): return false
	var focus := root.gui_get_focus_owner()
	var previous := stock()
	if not check(previous < 6 and await until(func(): return stock() == 6)
			and focus == root.gui_get_focus_owner() and focus == ui.get_node("Actions/Batch/Plus1")
			and ui._amount == 3 and ui._stock.text.contains("6 份"), "live stock preserves batch and focus"): return false
	check(fuel() == 958200000 and is_equal_approx(device(4).internal_energy_j, 20900.0), "six doses cost 1800000 mJ")
	await capture("batch-ready")
	if not await submit(COLLECT): return false
	if not check(await until(func(): return drinks() == 3 and stock() == 3), "three portable, three remain"): return false
	await capture("collected")
	if not await submit(TOGGLE): return false
	if not check(await until(func(): return not device(3).enabled), "purifier stopped"): return false
	if not inspect(1) or not await submit(TOGGLE): return false
	if not check(await until(func(): return not device(1).enabled), "generator stopped"): return false
	if not await review("discard-final") or not await submit(CONFIRM): return false
	if not check(await until(func(): return fuel() == 0) and scene.state.inventory_slots[11].quantity == 1,
			"discard confirmed, no refund"): return false
	if not check(await until(func():
		var tank := device(4)
		var reading := preload("res://src/industry_dashboard.gd").live_reading(tank)
		return is_equal_approx(tank.internal_energy_j, 20900.0) and reading.get("capacity_m3", 0.0) > 0 \
			and is_equal_approx(reading.get("volume_m3", -1.0), 0.00025)),
		"quarter liter measurement and energy synchronized"): return false
	if not inspect(4) or not await review("drain-review"): return false
	if not await click(CANCEL) or not revoked("cancel drain"): return false
	if not await review(""): return false
	if inspector.v5 and not await check_expanded_review(): return false
	key(KEY_ESCAPE)
	if not revoked("Esc revokes drain"): return false
	if not inspect(4) or not await review("") or not await submit(CONFIRM): return false
	if not check(await until(func(): return device(4).contents.is_empty() and device(4).internal_energy_j == 0)
			and drinks() == 3, "drained after second click, no product"): return false
	key(KEY_ESCAPE)
	return check(not inspector.opened and not scene.captured and not scene._owns_pointer
		and root.gui_get_focus_owner() == null, "Esc releases keyboard and pointer")

func login(survival: bool) -> bool:
	var path := folder.path_join("world.bin" if survival else "sandbox.bin")
	var identity := folder.path_join("alice.uuid" if survival else "sandbox.uuid")
	OS.set_environment("EXA_SAVE_PATH", path)
	OS.set_environment("EXA_IDENTITY_PATH", identity)
	scene.bridge.set_identity_path(identity)
	scene._singleplayer(survival)
	return check(await until(func():
		var s: Dictionary = scene.state
		return s.ready and s.connected and s.local_running and s.grounded and s.loaded_sections == 392 \
			and s.game_mode == ("survival" if survival else "sandbox") and scene.terrain_pending.is_empty() \
			and (not survival or (s.equipment_count == 4 and absf(s.body_position.y - 110) < 0.01)), 60),
		"real world ready survival=%s" % survival)

func leave() -> bool:
	scene._leave_game(false)
	return check(await until(func():
		var s: Dictionary = scene.state
		return not s.connected and not s.local_running and not s.shutdown_pending and not s.local_error \
			and scene.hud.menu.page == "home" and scene.bridge.utility_status().state == "idle", 45),
		"checkpoint saved, disconnected, no pending reply")

func pump_slot() -> int:
	for i in 9:
		if scene.state.inventory_slots[i].get("item_id") == "exa:pump": return i
	return -1

func sandbox() -> bool:
	mouse(root.get_visible_rect().get_center())
	key(KEY_SLASH)
	await layout()
	if not check(scene.hud.chat.has_focus(), "sandbox chat open"): return false
	scene.hud.chat.insert_text_at_caret("industry kit")
	key(KEY_ENTER)
	if not check(await until(func(): return pump_slot() >= 0), "sandbox test kit"): return false
	key(KEY_ESCAPE)
	mouse(root.get_visible_rect().get_center())
	key(KEY_1 + pump_slot())
	if not check(await until(func(): return scene.state.selected_slot == pump_slot()), "pump selected"): return false
	var feet: Vector3 = scene.state.body_position
	var preview := {}
	for z in range(-3, 4):
		for x in range(-3, 4):
			aim(Vector3(floorf(feet.x) + x + 0.5, feet.y - 0.5, floorf(feet.z) + z + 0.5))
			var candidate: Dictionary = scene.bridge.equipment_preview(scene.yaw, scene.pitch)
			if candidate.get("valid", false) and candidate.kind == Kind.PUMP:
				preview = candidate
				break
		if not preview.is_empty(): break
	if not check(not preview.is_empty(), "valid sandbox pump preview"): return false
	mouse(root.get_visible_rect().get_center(), MOUSE_BUTTON_RIGHT)
	if not check(await until(func(): return scene.state.equipment_count == 1), "sandbox pump built"): return false
	# Placement and pump controls share the server's six-tick edit cooldown.
	var ready_at := Time.get_ticks_msec() + 350
	if not await until(func(): return Time.get_ticks_msec() >= ready_at): return false
	aim(Vector3(preview.origin) + Vector3.ONE * 0.5)
	key(KEY_E)
	await layout()
	if not check(inspector.opened and inspector.pump_controls.is_visible_in_tree() and not ui._actions.visible
			and not ui._stock.visible
			and ui._hints.text.contains("测试动力") and not ui.operating, "sandbox keeps pump controls only"): return false
	await capture("sandbox-pump")
	mouse(inspector.pump_switch.get_global_rect().get_center())
	return check(await until(func(): return device(inspector.selected_id).enabled and inspector.pending_revision < 0)
		and scene.bridge.utility_status().state == "idle", "legacy pump toggled")

func intake_display() -> void:
	# Display fixture only. No fake equipment reaches the bridge or the world.
	var sample := preload("res://src/industry_view.gd").new()
	root.add_child(sample)
	var data := device(3).duplicate(true) as Dictionary
	data.kind = Kind.WATER_INTAKE
	data.name = "取水机  ·  展示夹具"
	data.utility = {}
	data.reading = {"status":"暂停：供电不足。"}
	sample.show_device(data)
	var controls := sample.utility
	controls.kind = data.kind
	controls._title.visible = not sample.v5
	controls._title.text = data.name
	controls.show()
	controls._actions.show()
	controls._build({"enabled":false})
	controls._render_hints({"server_status":data.reading.status, "water":"近区常压罐 #4 · 水源 (31, 109, 30)",
		"power":"近区推断（范围外接线未知，以服务端为准）· 相邻电缆 1 段，同网可见 3 台发电机，开启且有燃料 0 台。#1 关闭 240000000 mJ、#20 关闭 960000000 mJ、#300 关闭 960000000 mJ"})
	await layout()
	check(controls.get_node(TOGGLE).is_visible_in_tree() and controls.get_node(TOGGLE).text == "启动"
		and not controls.has_node(COLLECT) and sample.scroll_area.get_global_rect().encloses(controls._hints.get_global_rect()),
		"intake fixture and wrapped water and power hints")
	if DisplayServer.get_name() != "headless":
		await RenderingServer.frame_post_draw
		check(root.get_texture().get_image().save_png(shots.path_join("intake-fixture.png")) == OK,
			"intake display only")
	sample.queue_free()
	await process_frame

func setup() -> bool:
	var token := OS.get_environment("EXA_UTILITY_FIXTURE")
	var pattern := RegEx.create_from_string("^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$")
	folder = ProjectSettings.globalize_path("res://../target/r6-d2-validation/quic").path_join(token)
	if not check(pattern.search(token) != null and FileAccess.file_exists(folder.path_join("alice.uuid"))
			and FileAccess.file_exists(folder.path_join("world.bin"))
			and FileAccess.get_file_as_string(folder.path_join("utility-bridge.txt")) == token
			and not FileAccess.file_exists(folder.path_join("started")), "fresh D2 fixture"): return false
	var marker := FileAccess.open(folder.path_join("started"), FileAccess.WRITE)
	if not check(marker != null, "mark single use"): return false
	marker.close()
	shots = ProjectSettings.globalize_path("res://../target/r6-e2b-validation/shots").path_join(token)
	if not check(DirAccess.make_dir_recursive_absolute(shots) == OK, "evidence directory"): return false
	print("UTILITY_UI_RUN=", folder, " USER=", OS.get_user_data_dir(), " SHOTS=", shots)
	for entry in ["CERT", "SETTINGS", "COLUMN_DESIGN"]:
		OS.set_environment("EXA_" + entry + "_PATH", shots.path_join(entry + ".bin"))
	OS.set_environment("EXA_IDENTITY_PATH", folder.path_join("alice.uuid"))
	OS.set_environment("EXA_SAVE_PATH", folder.path_join("world.bin"))
	if OS.get_environment("EXA_AUDIT_SIZE") == "800x500": dimensions = Vector2i(800, 500)
	if DisplayServer.get_name() == "headless":
		root.size = dimensions
	else:
		for i in 5: await process_frame
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		if not check(root.unfocusable and OS.has_environment("EXA_AUDIT_PARENT")
				and RenderingServer.get_current_rendering_method() == "forward_plus" and root.size == dimensions,
				"embedded Forward+ " + str(dimensions)): return false
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene._auto_activate_controls = false
	root.focus_exited.disconnect(scene._focus_lost)
	scene._focus_gained()
	scene.hud.menu.loading_settings = true
	inspector = scene.industry
	ui = inspector.utility
	print("V5=", inspector.v5, " SIZE=", root.size)
	return check(scene._scripted_input and not scene._owns_pointer and not ui.visible, "virtual input, logged out")

func run() -> void:
	if not await setup():
		finish()
		return
	var ok := await login(true)
	if ok: ok = await load_fuel()
	if ok: ok = await produce()
	if ok: await intake_display()
	var released := await leave()
	if ok and released and await login(true):
		check(fuel() == 0 and drinks() == 3 and stock() == 3 and device(4).contents.is_empty()
			and scene.bridge.utility_status().state == "idle" and not ui.visible, "reopened saved state, cleared UI")
		released = await leave()
	if ok and released and await login(false):
		ok = await sandbox()
		await leave()
	if not ok: failed = true
	scene.queue_free()
	await process_frame
	finish()

func finish() -> void:
	print("UTILITY_UI_CHECKS=", checks, " GODOT_UTILITY_UI_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
