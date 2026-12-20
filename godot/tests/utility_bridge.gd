extends SceneTree
## Run utility::utility_bridge_fixture first. Only the fresh D2 UUID is accepted,
## never an arbitrary save path. All actions after setup use the public bridge.

var bridge: GameBridge
var folder: String
var yaw := 0.0
var pitch := 0.0
var failed := false
var checks := 0

func check(ok: bool, label: String) -> bool:
	checks += 1
	if ok:
		print("PASS ", label)
	else:
		failed = true
		push_error(label)
	return ok

func until(test: Callable, seconds := 15.0) -> bool:
	var deadline := Time.get_ticks_msec() + int(seconds * 1000)
	while Time.get_ticks_msec() < deadline:
		var snap := bridge.advance(1.0 / 30, {"yaw": yaw, "pitch": pitch})
		if test.call(): return true
		if snap.local_error: break
		await create_timer(0.03).timeout
	var last := bridge.snapshot()
	print("TIMEOUT ", last.status, " ", last.body_position, " ", last.grounded, " ", last.game_mode,
		" ", last.equipment_count, " ", bridge.utility_status(), " ", panel())
	return false

func login(survival: bool) -> bool:
	var path := folder.path_join("world.bin" if survival else "sandbox.bin")
	var identity := folder.path_join("alice.uuid" if survival else "sandbox.uuid")
	OS.set_environment("EXA_SAVE_PATH", path)
	OS.set_environment("EXA_IDENTITY_PATH", identity)
	bridge.set_identity_path(identity)
	bridge.start_singleplayer_mode(path, "Alice", survival)
	return check(await until(func():
		var snap := bridge.snapshot()
		return snap.local_running and snap.ready and snap.connected and snap.grounded \
			and snap.game_mode == ("survival" if survival else "sandbox") \
			and (not survival or (snap.equipment_count == 4 and absf(snap.body_position.y - 110) < 0.01)), 30.0),
		"embedded QUIC login survival=%s" % survival)

func shutdown() -> bool:
	bridge.disconnect_game()
	return check(await until(func():
		var snap := bridge.snapshot()
		return not snap.local_running and not snap.connected and not snap.shutdown_pending \
			and not snap.local_error and bridge.utility_status().state == "idle", 60.0),
		"disconnected, local checkpoint and shutdown complete")

func panel() -> Dictionary:
	return bridge.utility_panel(yaw, pitch)

func aim(id: int) -> Dictionary:
	var center := Vector3(28.5 + id, 110.5, 30.5) if id != 4 else Vector3(33, 111.5, 31)
	var delta: Vector3 = center - bridge.snapshot().body_position - Vector3.UP * 1.58
	yaw = atan2(delta.x, -delta.z)
	pitch = atan2(delta.y, Vector2(delta.x, delta.z).length())
	var view := panel()
	check(bridge.equipment_target(yaw, pitch).get("id") == id and view.get("id") == id,
		"real hit and panel #%d" % id)
	return view

func device(id: int) -> Dictionary:
	for d in bridge.equipment_state():
		if d.id == id: return d
	return {}

func prepare(action: String, argument := 0) -> Dictionary:
	return bridge.utility_prepare(panel().panel, action, argument, yaw, pitch)

func send(plan: Dictionary, destructive := false, cooldown := true) -> bool:
	if not check(plan.ok and not plan.queued and plan.confirmation == destructive,
		"preflight " + plan.get("summary", plan.reason)): return false
	var result := bridge.utility_confirm(plan.ticket, yaw, pitch) if destructive \
		else bridge.utility_submit(plan.ticket, yaw, pitch)
	if not check(result.queued and result.id == plan.id and result.request_id > 0,
		"queued only " + str(result)): return false
	bridge.utility_close()
	var waiting := bridge.utility_status()
	check(waiting.state == "pending" and not waiting.has("success") and waiting.id == result.id \
		and waiting.request_id == result.request_id and not panel().ok \
		and not bridge.utility_confirm(plan.ticket, yaw, pitch).queued \
		and not bridge.utility_submit(plan.ticket, yaw, pitch).queued,
		"private wait survives close, excludes duplicate submission")
	if not check(await until(func(): return bridge.utility_status().state == "finished"),
		"received private reply"): return false
	var receipt := bridge.utility_status()
	print("RECEIPT ", receipt)
	if not check(receipt.success and receipt.request_id == result.request_id and receipt.id == result.id \
		and not receipt.message.is_empty() and not bridge.utility_confirm(plan.ticket, yaw, pitch).queued,
		"matched request and device, replay rejected"): return false
	if not cooldown: return true
	# World and equipment subscriptions are independent. Allow the six-tick cooldown.
	var resume := Time.get_ticks_msec() + 320
	return await until(func(): return Time.get_ticks_msec() >= resume)

func malformed(view: Dictionary) -> void:
	for bad in [-1, 36, 256, 4294967296, 9223372036854775807, 0.1, 0.0, "0", true, null]:
		check(not bridge.utility_prepare(view.panel, "load", bad, yaw, pitch).ok,
			"reject slot %s (%s)" % [bad, type_string(typeof(bad))])
	for bad in [0, -1, 4294967297, false, "1", 1.0, null]:
		check(not bridge.utility_prepare(bad, "load", 0, yaw, pitch).ok, "reject bad panel")
		var plan := prepare("load")
		var wrong: Variant = float(plan.ticket) if bad is float else bad
		check(not bridge.utility_submit(wrong, yaw, pitch).queued \
			and not bridge.utility_submit(plan.ticket, yaw, pitch).queued, "invalid ticket consumed")
	check(not bridge.utility_prepare(view.panel, 1, 0, yaw, pitch).ok \
		and not prepare("enable", 2).ok and not prepare("discard", 1).ok \
		and not bridge.utility_prepare(view.panel, "enable", true, yaw, pitch).ok \
		and not bridge.utility_prepare(view.panel, "enable", 1, NAN, pitch).ok,
		"strict action, toggle and view validation")

func survival() -> bool:
	yaw = 0.0
	pitch = -0.8
	var ghost := bridge.equipment_preview(yaw, pitch)
	var hints := bridge.utility_preview_hints(yaw, pitch)
	print("PREVIEW ", hints)
	check(ghost.get("kind") == 13 and hints.get("power", "").contains("近区推断") \
		and hints.server_status.is_empty() and bridge.equipment_preview(yaw, pitch) == ghost,
		"hint uses real cable preview without changing placement")
	var cable := aim(2)
	check(not cable.ok and cable.hints.power.contains("发电机"), "cable read-only")
	var view := aim(1)
	print("GENERATOR ", view)
	if not check(view.ok and not view.enabled and view.fuel_mj == 0 and view.choices.size() == 2 \
		and view.choices[0].slot == 0 and view.choices[0].quantity == 2 \
		and view.choices[0].summary.contains("240000000 mJ") and view.choices[1].slot == 11 \
		and view.choices[1].summary.contains("960000000 mJ"), "wood and coal in exact slots"): return false
	malformed(view)
	var old := prepare("load")
	bridge.move_inventory(bridge.snapshot().inventory_revision, 0, 35, 1)
	if not check(await until(func(): return bridge.snapshot().inventory_slots[35].get("quantity") == 1),
		"inventory revision changed via real move"): return false
	check(not bridge.utility_submit(old.ticket, yaw, pitch).queued and panel().choices.back().slot == 35 \
		and not bridge.utility_prepare(view.panel, "load", 0, yaw, pitch).ok, "old inventory and panel rejected")
	if not await send(prepare("load", 35)): return false
	check(panel().fuel_mj == 240000000 and bridge.snapshot().inventory_slots[35].is_empty() \
		and bridge.snapshot().inventory_slots[0].quantity == 1, "only slot 35 consumed")
	var discarded := prepare("discard")
	bridge.utility_cancel()
	check(discarded.confirmation and not bridge.utility_confirm(discarded.ticket, yaw, pitch).queued,
		"cancelled discard")
	discarded = prepare("discard")
	check(not bridge.utility_submit(discarded.ticket, yaw, pitch).queued \
		and not bridge.utility_confirm(discarded.ticket, yaw, pitch).queued, "no single-click discard")
	discarded = prepare("discard")
	prepare("load", 11)
	check(not bridge.utility_confirm(discarded.ticket, yaw, pitch).queued, "selection invalidates discard")
	discarded = prepare("discard")
	aim(3)
	check(not bridge.utility_confirm(discarded.ticket, yaw, pitch).queued, "target change invalidates discard")
	if not await send(prepare("enable", 1)): return false
	if not check(await until(func(): return panel().hints.server_status.contains("供电不足")) \
		and panel().hints.water.contains("#4") and panel().drinking_water == 0 \
		and device(1).utility.fuel_mj == 240000000, "unpowered, no product, no burn, one tank"): return false
	print("UNPOWERED ", panel())
	aim(1)
	if not await send(prepare("enable", 1), false, false): return false
	if not check(await until(func(): return device(1).enabled), "generator switched on"): return false
	check(not prepare("discard").ok, "cannot discard while running")
	aim(4)
	var drain := prepare("drain")
	if not check(drain.ok and drain.confirmation, "captured running tank contents"): return false
	check(await until(func(): return bridge.utility_status().ticket == 0) \
		and not bridge.utility_status().invalidated.is_empty() \
		and not bridge.utility_confirm(drain.ticket, yaw, pitch).queued, "first stock change invalidates drain")
	view = aim(3)
	for bad in [0, -1, 65, 4294967299, 3.0, "3", true]:
		check(not bridge.utility_prepare(view.panel, "collect", bad, yaw, pitch).ok, "reject invalid batch")
	check(prepare("collect", 64).reason.contains("饮用水不足"), "whole batch denied with reason")
	if not check(await until(func(): return panel().drinking_water >= 3), "batch available"): return false
	var batch := prepare("collect", 3)
	var stock: int = panel().drinking_water
	if not check(await until(func(): return panel().drinking_water == 6),
		"powered production reached six servings"): return false
	print("POWERED ", panel())
	check(stock < 6 and panel().panel == view.panel and bridge.utility_status().ticket == batch.ticket,
		"ordinary plan and original controls survive production and view refresh")
	check(device(1).utility.fuel_mj == 238200000 and is_equal_approx(device(4).internal_energy_j, 20900.0),
		"0.25 L remaining and exact power debit")
	if not await send(batch): return false
	if not await send(prepare("enable", 0)): return false
	aim(1)
	if not await send(prepare("enable", 0)): return false
	if not await send(prepare("discard"), true): return false
	aim(4)
	drain = prepare("drain")
	bridge.utility_close()
	check(not bridge.utility_confirm(drain.ticket, yaw, pitch).queued, "close cancels drain")
	drain = prepare("drain")
	check(not bridge.utility_submit(drain.ticket, yaw, pitch).queued, "drain requires independent confirm")
	if OS.get_environment("EXA_UTILITY_EXPIRY") == "1":
		drain = prepare("drain")
		check(await until(func(): return bridge.utility_status().ticket == 0, 65) \
			and bridge.utility_status().invalidated.contains("过期") \
			and not bridge.utility_confirm(drain.ticket, yaw, pitch).queued, "60 second expiry")
	return true

func verify_saved() -> bool:
	var water := 0
	for item in bridge.snapshot().inventory_slots:
		if item.get("item_id") == "exa:drinking_water": water += item.quantity
	return check(not device(1).enabled and device(1).utility.fuel_mj == 0 and not device(3).enabled \
		and device(3).utility.drinking_water == 3 and water == 3 and device(4).contents.is_empty() \
		and device(4).internal_energy_j == 0, "3 portable, 3 retained, empty tank and generator")

func run() -> void:
	var token := OS.get_environment("EXA_UTILITY_FIXTURE")
	var pattern := RegEx.create_from_string("^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$")
	folder = ProjectSettings.globalize_path("res://../target/r6-d2-validation/quic").path_join(token)
	if not check(pattern.search(token) != null and FileAccess.file_exists(folder.path_join("alice.uuid")) \
		and FileAccess.file_exists(folder.path_join("world.bin")) \
		and FileAccess.get_file_as_string(folder.path_join("utility-bridge.txt")) == token \
		and not FileAccess.file_exists(folder.path_join("started")), "fresh isolated D2 fixture"):
		finish()
		return
	var marker := FileAccess.open(folder.path_join("started"), FileAccess.WRITE)
	marker.close()
	print("UTILITY_RUN=", folder, " USER=", OS.get_user_data_dir())
	bridge = GameBridge.new()
	root.add_child(bridge)
	check(not panel().ok and not bridge.utility_prepare(1, "enable", 1, yaw, pitch).ok, "login required")
	var ok := await login(true)
	if ok: ok = await survival()
	var stale := prepare("drain") if ok else {}
	var released := await shutdown()
	if ok and released and await login(true):
		aim(4)
		check(bridge.utility_status().state == "idle" and stale.ok \
			and not bridge.utility_confirm(stale.ticket, yaw, pitch).queued, "no old receipt or plan after reconnect")
		ok = await send(prepare("drain"), true) and verify_saved()
		released = await shutdown()
		if ok and released and await login(true):
			verify_saved()
			released = await shutdown()
	if released:
		if await login(false):
			check(not panel().ok and not bridge.utility_prepare(1, "load", 0, yaw, pitch).ok \
				and bridge.utility_status().state == "idle", "sandbox denies survival operations")
		await shutdown()
	if not ok: failed = true
	bridge.queue_free()
	await process_frame
	finish()

func finish() -> void:
	print("UTILITY_CHECKS=", checks, " GODOT_UTILITY_BRIDGE_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func _initialize() -> void:
	create_timer(240).timeout.connect(func():
		check(false, "bridge deadline exceeded")
		finish())
	call_deferred("run")
