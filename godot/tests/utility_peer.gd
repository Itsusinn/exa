extends "res://tests/utility_ui.gd"
## utility::peer::graphics::utility_graphics drives live and reopen.
## Only E2b viewport inputs change the world. The markers synchronize
## observations across processes, never inject state into the client.
var role := OS.get_environment("EXA_UTILITY_ROLE")
var phase := OS.get_environment("EXA_UTILITY_PHASE")
var alice := role == "alice"
var other := "bob" if alice else "alice"
var identity := OS.get_environment("EXA_IDENTITY_PATH").replace("\\", "/")
var uuid := FileAccess.get_file_as_string(identity).strip_edges()
var owner: Array
var loaded := false
var collected := false
var last_request := 0

func marker(tag: String, who: String) -> String:
	return folder.path_join("%s-%s-%s" % [phase, tag, who])

func barrier(tag: String, value := "ready", freeze := false) -> bool:
	var path := marker(tag, role)
	var output := FileAccess.open(path + ".tmp", FileAccess.WRITE)
	if not check(output != null, "write " + tag): return false
	output.store_string(value)
	output.close()
	if not check(DirAccess.rename_absolute(path + ".tmp", path) == OK, "publish " + tag): return false
	var deadline := Time.get_ticks_msec() + 45000
	while Time.get_ticks_msec() < deadline:
		if FileAccess.file_exists(marker(tag, other)): return true
		if not freeze: scene._process(1.0 / 30.0)
		await create_timer(0.02).timeout
	return check(false, "peer timeout " + tag)

func peer_value(tag: String) -> String:
	return FileAccess.get_file_as_string(marker(tag, other))

func login_key() -> Array:
	var s: Dictionary = scene.state
	return [s.generation, s.player_id, s.life_generation, s.game_mode]

func peers() -> Array:
	return scene.state.actors.filter(func(actor): return actor.kind == 0)

func idle() -> bool:
	var status: Dictionary = scene.bridge.utility_status()
	return status.state == "idle" and status.request_id == 0 and status.id == 0 and status.ticket == 0 \
		and not ui._waiting and ui._request == 0 and ui._receipt.is_empty()

func join_world() -> bool:
	# Both cold clients enter together. Poll once per frame, even on a slow draw.
	if not await barrier("boot", "ready", true): return false
	print("LOGIN start=", Time.get_unix_time_from_system(), " role=", role)
	scene._connect_game(OS.get_environment("EXA_TEST_ADDRESS"), role.capitalize(), OS.get_environment("EXA_CERT_PATH"))
	var started := Time.get_ticks_msec()
	var last := started
	var ready := false
	while Time.get_ticks_msec() - started < 60000:
		await process_frame
		var begin := Time.get_ticks_msec()
		scene._process(1.0 / 30)
		var now := Time.get_ticks_msec()
		if now - last > 250:
			print("LOGIN frame_ms=", now - last, " process_ms=", now - begin,
				" sections=", scene.state.loaded_sections, " status=", scene.state.status)
		last = now
		var s: Dictionary = scene.state
		if s.status.contains("connection lost"): break
		if s.ready and s.connected and s.grounded and s.loaded_sections == 392 and scene.terrain_pending.is_empty() \
				and s.equipment_count == 4 and inspector.records.size() == 4:
			ready = true
			break
	if not check(ready, "remote survival login and terrain " + scene.state.status): return false
	print("LOGIN ready_ms=", Time.get_ticks_msec() - started)
	if not check(await until(func(): return peers().size() == 1, 60), "peer visible"): return false
	var state: Dictionary = scene.state
	owner = login_key()
	print("JOIN ", role, " pid=", OS.get_process_id(), " uuid=", uuid, " owner=", owner,
		" user=", OS.get_user_data_dir(), " feet=", state.body_position, " peer=", peers()[0])
	var feet := Vector3(31.5 if alice else 29.5, 110, 33.5)
	if not check(state.game_mode == "survival" and state.life_generation == 1 and state.player_id > 0
			and owner == ui._identity and state.body_position.distance_to(feet) < 0.01
			and not state.local_running and idle() and not ui.visible and state.inventory_revision == 0
			and uuid == FileAccess.get_file_as_string(identity).strip_edges(), "clean login at original position"): return false
	if not await barrier("player", str(state.player_id)): return false
	return check(str(peers()[0].id) == peer_value("player") and peers()[0].id != state.player_id,
		"observer sees the other login")

func inventory_ok() -> bool:
	var slots: Array = scene.state.inventory_slots
	if slots.size() != 36: return false
	var wood := (2 if alice else 3) - int(loaded)
	var expected := {0: ["exa:wood", wood], 11: ["exa:coal_ore", 2]}
	if collected: expected[1] = ["exa:drinking_water", 3]
	for i in slots.size():
		var item: Dictionary = slots[i]
		if expected.has(i):
			if [item.get("item_id"), item.get("quantity")] != expected[i] or item.get("instance_id", "") != "":
				return false
		elif not item.is_empty(): return false
	var revision := int(loaded) + int(collected) if phase == "live" else 0
	return scene.state.inventory_revision == revision

func devices_ok(mj: int, servings: int, liters: float) -> bool:
	var kinds := [Kind.GENERATOR, Kind.CABLE, Kind.WATER_PURIFIER, Kind.TANK]
	for id in range(1, 5):
		var d := device(id)
		if d.is_empty() or d.kind != kinds[id - 1] or d.origin != Vector3i(28 + id, 110, 30) \
				or d.axis != 0 or d.unit_enabled or d.pump_reversed or d.opening != 1.0: return false
	var tank := device(4)
	return stock() == servings and fuel() == mj and tank.contents.size() == 1 \
		and tank.contents[0].material == "icheme:water" and absf(tank.contents[0].moles * 0.01801528 - liters) < 1e-8 \
		and absf(tank.internal_energy_j - liters * 83600.0) < 0.0001

func revisions() -> Array:
	return [device(1).revision, device(2).revision, device(3).revision, device(4).revision]

func snapshot(tag: String, mj: int, servings: int, liters: float) -> bool:
	if not check(await until(func(): return inventory_ok() and devices_ok(mj, servings, liters) \
			and not device(1).enabled and not device(3).enabled), tag + " stocks and controls"): return false
	var version := JSON.stringify(revisions())
	print("SNAPSHOT ", tag, " revisions=", version, " fuel=", fuel(), " stock=", stock(),
		" tank=", device(4).contents, " J=", device(4).internal_energy_j,
		" bag=", scene.state.inventory_slots, " inventory_revision=", scene.state.inventory_revision)
	if not await barrier(tag, version, true): return false
	return check(peer_value(tag) == version and login_key() == owner and peers().size() == 1,
		"identical device revisions and same owner " + tag)

func cooldown() -> bool:
	var resume := Time.get_ticks_msec() + 400
	return check(await until(func(): return Time.get_ticks_msec() >= resume), "edit cooldown")

func send_once(path: String, tag := "") -> bool:
	var id: int = inspector.selected_id
	var rev: int = device(id).revision
	var version := JSON.stringify(revisions())
	var race := not tag.is_empty()
	if race:
		# No scene tick from this point until both real clicks are queued.
		if not await barrier(tag + "-ready", version, true): return false
		if not check(version == peer_value(tag + "-ready") and not device(1).enabled
				and not device(3).enabled and ui._panel > 0, tag + " same stopped controls " + version): return false
	if not await click(path): return false
	var pending: Dictionary = scene.bridge.utility_status()
	print("QUEUED ", role, " action=", path, " generation/player_id/life_generation/mode=", login_key(),
		" revision=", rev, " status=", pending)
	if not check(login_key() == owner and device(id).revision == rev and pending.state == "pending"
			and pending.id == id and pending.request_id == last_request + 1 and not pending.has("success")
			and ui._waiting and ui._request == pending.request_id and inspector.feedback.text.contains("等待"),
			"owner request queued once"): return false
	last_request = pending.request_id
	if race and not await barrier(tag + "-queued", JSON.stringify([owner, id, rev, last_request]), true): return false
	if not check(await until(func(): return scene.bridge.utility_status().state == "finished"), "private reply"): return false
	var receipt: Dictionary = scene.bridge.utility_status()
	print("RECEIPT ", role, " generation/player_id/life_generation/mode=", login_key(), " revision=", rev,
		" status=", receipt, " UI=", inspector.feedback.text)
	var prefix := "成功" if receipt.success else "未完成"
	if not check(login_key() == owner and owner == ui._identity and receipt.id == id and receipt.request_id == last_request
			and not ui._waiting and inspector.feedback.is_visible_in_tree()
			and inspector.feedback.text == prefix + " · " + receipt.message, "matched owner and UI"): return false
	if not race: return check(receipt.success, "toggle accepted")
	var won: bool = receipt.success
	var success := "已装入一件燃料。" if id == 1 else "已领取 3 份饮用水。"
	if not check(receipt.message == (success if won else "设备已变化，请重试。"), "exact server result"): return false
	if not await barrier(tag + "-won", JSON.stringify(won)): return false
	if not check(peer_value(tag + "-won") == JSON.stringify(not won), "one winner"): return false
	if id == 1: loaded = won
	else: collected = won
	if not check(await until(func(): return device(id).revision > rev and inventory_ok() \
			and ui.has_node(path) and ui.get_node(path).is_visible_in_tree() and not ui.get_node(path).disabled),
			"committed view and controls restored"): return false
	await capture(tag + "-result")
	return await cooldown()

func contest(id: int) -> bool:
	if not inspect(id): return false
	scene._process(0.0)
	if id == 1:
		if not await click("Actions/Fuels/Slot0"): return false
		if not check(ui._slot == 0 and ui._item == "exa:wood" and ui.get_node(LOAD).text == "装入第 1 格 × 1",
				"one wood from slot zero"): return false
	else:
		if not await click("Actions/Batch/One"): return false
		for i in 2:
			if not await click("Actions/Batch/Plus1"): return false
		if not check(ui._amount == 3 and ui.get_node(COLLECT).text.contains("3 份"), "whole batch"): return false
	var tag := "load" if id == 1 else "collect"
	await capture(tag + "-ready")
	return await send_once(LOAD if id == 1 else COLLECT, tag)

func toggle(id: int, enabled: bool) -> bool:
	if alice:
		if not inspect(id): return false
		scene._process(0.0)
		if not check(device(id).enabled != enabled, "toggle changes state"): return false
		if not await send_once(TOGGLE) or not await cooldown(): return false
	return check(await until(func(): return device(id).enabled == enabled), "switch #%d = %s" % [id, enabled])

func production() -> bool:
	if not inspect(3) or not await barrier("before-power"): return false
	if not await toggle(3, true): return false
	if not check(await until(func(): return device(3).reading.get("status", "").contains("供电不足") \
			and ui._hints.text.contains("供电不足")) and devices_ok(240000000, 0, 3.25)
			and not device(1).enabled and inventory_ok(), "no power, no output or fuel burn"): return false
	await capture("unpowered")
	if not await barrier("unpowered") or not await toggle(1, true): return false
	if not inspect(3): return false
	if not check(await until(func(): return device(3).reading.get("status", "").contains("原水不足") \
			and devices_ok(238200000, 6, 0.25) and ui._stock.text.contains("6 份"), 35)
			and device(1).enabled and device(3).enabled and inventory_ok(), "six servings, 1800000 mJ spent"): return false
	await capture("six")
	if not await barrier("six") or not await toggle(1, false): return false
	if not await barrier("generator-off") or not await toggle(3, false): return false
	if not await snapshot("stopped", 238200000, 6, 0.25): return false
	return await cooldown()

func exercise() -> bool:
	if not await join_world(): return false
	if phase == "live":
		if not await snapshot("initial", 0, 0, 3.25): return false
		if not await contest(1) or not await snapshot("loaded", 240000000, 0, 3.25): return false
		if not await production() or not await contest(3): return false
	else:
		loaded = FileAccess.get_file_as_string(folder.path_join("live-load-won-" + role)) == "true"
		collected = FileAccess.get_file_as_string(folder.path_join("live-collect-won-" + role)) == "true"
	if not await snapshot("final", 238200000, 3, 0.25): return false
	if phase == "reopen":
		if not check(JSON.stringify(revisions()) == FileAccess.get_file_as_string(folder.path_join("live-final-" + role)),
				"same control revisions after restart"): return false
		for id in [1, 3]:
			if not inspect(id): return false
			await capture("reopen-" + str(id))
			if not check(idle() and ui.get_node(TOGGLE).text == "启动" and not inspector.feedback.visible
					and ui._stock.text.contains("238200000 mJ" if id == 1 else "3 份"), "no old UI state"): return false
	var status: Dictionary = scene.bridge.utility_status()
	var count := (6 if alice else 2) if phase == "live" else 0
	if not check(status.request_id == count and last_request == count and not ui._waiting
			and inventory_ok() and login_key() == owner, "no retries or foreign requests"): return false
	return await barrier("done")

func run() -> void:
	for i in 5: await process_frame
	root.unfocusable = true
	DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
	folder = OS.get_environment("EXA_SAVE_PATH").replace("\\", "/").get_base_dir()
	shots = folder.path_join("screens-" + phase + "-" + role)
	print("renderer=", RenderingServer.get_current_rendering_method(), " window=", root.size, " shots=", shots)
	if not check(role in ["alice", "bob"] and phase in ["live", "reopen"]
			and folder.get_file() == FileAccess.get_file_as_string(folder.path_join("utility-peer.txt"))
			and not uuid.is_empty() and identity == folder.path_join(role + ".uuid")
			and DisplayServer.get_name() != "headless" and RenderingServer.get_current_rendering_method() == "forward_plus"
			and root.unfocusable and OS.get_environment("EXA_AUDIT_PARENT").to_int() > 0 and root.size == dimensions
			and not DirAccess.dir_exists_absolute(shots) and DirAccess.make_dir_recursive_absolute(shots) == OK,
			"fresh F2a login and embedded Forward+ window"):
		finish()
		return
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
	if check(scene._scripted_input and not scene._owns_pointer, "virtual input only"):
		await layout()
		check(await exercise(), phase + " " + role)
		await leave()
	scene.queue_free()
	await process_frame
	finish()

func finish() -> void:
	print("UTILITY_PEER_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
