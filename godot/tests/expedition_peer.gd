extends "res://tests/village.gd"
## Launched in pairs by expedition_graphics. File markers only coordinate
## observations. All mutations go through ordinary multiplayer controls.
var role := OS.get_environment("EXA_EXPEDITION_ROLE")
var phase := OS.get_environment("EXA_EXPEDITION_PHASE")
var address := OS.get_environment("EXA_TEST_ADDRESS")
var cert := OS.get_environment("EXA_CERT_PATH")
var other := "2" if role == "1" else "1"
var fixture: Dictionary
var toolbox: Vector3i
var feet: Vector3
var winner := false
var successor_tool := ""

func barrier(label: String, freeze := false) -> bool:
	var prefix := folder.path_join(phase + "-" + label + "-")
	var marker := FileAccess.open(prefix + role, FileAccess.WRITE)
	if not check(marker != null, "write marker " + label): return false
	marker.close()
	var deadline := Time.get_ticks_msec() + 45000
	while Time.get_ticks_msec() < deadline:
		if FileAccess.file_exists(prefix + other): return true
		if not freeze: scene._process(0.0)
		await create_timer(0.02).timeout
	return check(false, "timeout waiting for peer at " + label)

func rows() -> Array:
	var result := []
	for index in scene.state.inventory_slots.size():
		var item: Dictionary = scene.state.inventory_slots[index]
		if not item.is_empty():
			result.append([index, item.item_id, item.quantity, item.get("instance_id",""), item.get("durability",0)])
	return result

func kit(tool: String) -> Array:
	return [
		[0, "exa:crowbar", 1, tool, 60],
		[1, "exa:ration", 2, "", 0],
		[2, "exa:drinking_water", 2, "", 0],
		[8, "exa:bandage", 2, "", 0],
	]

func stock(slot: int) -> Array:
	return [slot, "exa:crowbar", 1, fixture.tool, int(fixture.wear)]

func inventory_matches(expected: Array, label: String) -> bool:
	var actual := rows()
	print(label, " ", JSON.stringify(actual))
	return check(scene.state.inventory_slots.size() == 36 and actual == expected, label)

func connect_peer() -> bool:
	scene._focus_gained()
	scene._connect_game(address, "Expedition" + role, cert)
	var loaded := func():
		return scene.state.ready and scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty()
	if not check(await settle(loaded, 1200), "near terrain loaded " + scene.state.status): return false
	scene._focus_gained()
	scene._process(0.0)
	print("EXPEDITION_PEER=", role, " pid=", OS.get_process_id(), " id=", scene.state.player_id)
	return check(scene.state.connected and not scene.state.local_running and scene.state.game_mode == "survival"
		and scene._scripted_input and scene.captured and not scene._owns_pointer, "virtual survival peer")

func open_toolbox(empty: bool) -> bool:
	if not check(scene.state.body_position.distance_to(feet) < 0.1, "warehouse aisle"): return false
	look(Vector3(toolbox) + Vector3(0.5, 0.25, 0.5))
	if not check(scene.hud.container_target.get("position") == toolbox, "target generated toolbox"): return false
	press(KEY_E)
	var opened := func():
		return scene.hud.container_open and scene.state.container.get("position") == toolbox
	if not check(await settle(opened, 150), "open shared toolbox"): return false
	var view: Dictionary = scene.state.container
	if not check(view.name == "工具箱" and scene.hud.container_panel.is_visible_in_tree(), "visible toolbox panel"): return false
	if empty:
		return check(view.revision == 1 and view.items.is_empty(), "toolbox stays empty at revision one")
	if not check(view.revision == 0 and view.items.size() == 1, "one initial stack at revision zero"): return false
	var item: Dictionary = view.items[0]
	return check(item.item_id == "exa:crowbar" and item.quantity == 1 and item.get("instance_id") == fixture.tool
		and item.durability == int(fixture.wear), "original tool " + str(fixture.tool))

func close_toolbox() -> bool:
	press(KEY_ESCAPE)
	return check(await settle(func(): return scene.captured and scene.state.container.is_empty(), 150), "close toolbox")

func contest() -> bool:
	var initial := kit(fixture.starters[int(role)-1])
	if not inventory_matches(initial, "first generation"): return false
	if not check(scene.state.life_generation == 1 and scene.state.inventory_revision == 0
		and scene.state.hp == 2 and scene.state.water == 0 and scene.state.damage_in > 0, "dehydration grace"): return false
	if not await barrier("ready"): return false
	var together := func():
		return scene.state.actors.any(func(a): return a.kind == 0 and a.position.distance_to(feet) < 2.0)
	if not check(await settle(together, 150), "second player in the same aisle"): return false
	if not await open_toolbox(false): return false
	await capture("opened-" + role + ".png")
	# Do not pump either bridge between the opened barrier and dispatch. Both
	# slots must submit revision zero even if one server response is immediate.
	if not await barrier("opened", true): return false
	scene.hud.container_panel.chest_slots[0].activated.emit("chest", 0, MOUSE_BUTTON_LEFT, true)
	var resolved := func():
		return scene.state.container.get("revision") == 1 and (scene.state.inventory_revision > 0 or not scene.state.container_error.is_empty())
	if not check(await settle(resolved, 240), "authoritative transfer or rejection"): return false
	if not check(scene.state.container.items.is_empty(), "both see empty stock"): return false
	winner = scene.state.inventory_revision == 1
	if winner:
		if not check(scene.state.container_error.is_empty(), "winner accepted once"): return false
		initial.insert(3, stock(3))
	else:
		if not check(scene.state.inventory_revision == 0 and "箱子内容已变化" in scene.state.container_error, "stale transfer rejected"): return false
	if not inventory_matches(initial, "after contest"): return false
	await capture("contest-" + role + ".png")
	return await close_toolbox()

func die_and_succeed() -> bool:
	if not check(await settle(func(): return scene.state.dead, 4800), "holder dies of thirst"): return false
	if not check(scene.state.death_cause == "脱水" and scene.state.hp == 0 and scene.hud.death_screen.visible
		and not scene.captured and rows().is_empty(), "private cause and no retained items"): return false
	if not check(scene.state.remains.size() == 1 and scene.state.remains[0].stacks == 5, "five stacks dropped"): return false
	await capture("death.png")
	if not await barrier("bag"): return false
	if not check(await settle(func(): return scene.state.remains.is_empty(), 600), "peer recovery visible to dead owner"): return false
	scene.hud.successor.pressed.emit()
	var reborn := func(): return scene.state.life_generation == 2 and not scene.state.dead and scene.captured
	if not check(await settle(reborn, 600), "successor confirmed"): return false
	successor_tool = scene.state.inventory_slots[0].get("instance_id", "")
	if not check(not successor_tool.is_empty() and successor_tool != fixture.tool
		and not fixture.starters.has(successor_tool), "new starter identity"): return false
	return inventory_matches(kit(successor_tool), "successor receives only its starter kit")

func rescue() -> bool:
	press(KEY_3)
	if not check(await settle(func(): return scene.state.selected_slot == 2, 150), "select water"): return false
	press(KEY_U)
	if not check(await settle(func(): return scene.state.water > 0 and scene.state.damage_in == 0, 150), "drink before deadline"): return false
	var expected := kit(fixture.starters[int(role)-1])
	expected[2][2] = 1
	if not inventory_matches(expected, "one water consumed"): return false
	if not check(await settle(func(): return scene.state.remains.size() == 1, 4800), "one public bag"): return false
	var bag: Dictionary = scene.state.remains[0]
	if not check(bag.reachable and bag.stacks == 5 and scene.state.death_cause.is_empty()
		and not scene.state.dead and scene.state.hp == 2, "reachable drop and private cause"): return false
	await capture("bag.png")
	if not await barrier("bag"): return false
	var pick := InputEventKey.new()
	pick.pressed = true
	pick.physical_keycode = KEY_G
	scene._unhandled_input(pick)
	scene._process(1.0 / 30.0)
	if not check(await settle(func(): return scene.state.remains.is_empty() and scene.state.inventory_revision == 2, 300), "G recovers five stacks"): return false
	return inventory_matches(recovered(), "collector owns both original kits and the worn tool")

func recovered() -> Array:
	var expected := kit(fixture.starters[int(role)-1])
	expected[1][2] = 4
	expected[2][2] = 3
	expected[3][2] = 4
	expected.insert(3, [3, "exa:crowbar", 1, fixture.starters[int(other)-1], 60])
	expected.insert(4, stock(4))
	return expected

func verify_and_record(stage: String) -> bool:
	if not await barrier(stage + "-verify"): return false
	if not check(scene.state.ready and not scene.state.dead and scene.state.death_cause.is_empty()
		and scene.state.remains.is_empty() and not scene._owns_pointer, "living peers without remains"): return false
	if not check(scene.state.life_generation == (2 if winner else 1), stage + " generation"): return false
	if winner:
		if not check(scene.state.near_spawn, "successor at spawn"): return false
	else:
		if not await open_toolbox(true): return false
		await capture(stage + "-empty.png")
		if not await close_toolbox(): return false
	if not inventory_matches(kit(successor_tool) if winner else recovered(), stage + " per-slot ownership"): return false
	press(KEY_TAB)
	if not check(await settle(func(): return scene.hud.panel.is_visible_in_tree(), 100), "show inventory"): return false
	await capture(stage + "-inventory-" + role + ".png")
	press(KEY_TAB)
	if not check(await settle(func(): return scene.captured, 100), "return to world"): return false
	var report := FileAccess.open(folder.path_join(stage + "-" + role + ".json"), FileAccess.WRITE)
	if not check(report != null, "open inventory report"): return false
	report.store_string(JSON.stringify({"generation": scene.state.life_generation, "slots": rows()}))
	report.close()
	return await barrier(stage + "-recorded")

func exercise() -> bool:
	if not await barrier("boot", true): return false
	if not await connect_peer(): return false
	if phase == "reopen":
		var previous: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(folder.path_join("live-" + role + ".json")))
		winner = int(previous.generation) == 2
		if winner: successor_tool = previous.slots[0][3]
		return await verify_and_record("reopen")
	if not await contest(): return false
	if winner:
		if not await die_and_succeed(): return false
	else:
		if not await rescue(): return false
	if not await verify_and_record("live"): return false
	var old_id: int = scene.state.player_id
	await leave()
	if not await barrier("disconnected", true): return false
	await create_timer(0.5).timeout
	if not await connect_peer(): return false
	if not check(scene.state.player_id != old_id, "new connection to the running server"): return false
	return await verify_and_record("reconnect")

func run() -> void:
	folder = cert.get_base_dir()
	if DisplayServer.get_name() == "headless" or role not in ["1","2"] or phase not in ["live","reopen"] \
			or not address.begins_with("127.0.0.1:") or not FileAccess.file_exists(cert) \
			or not FileAccess.file_exists(folder.path_join("fixture.json")) \
			or not FileAccess.file_exists(folder.path_join(role + ".uuid")):
		push_error("Run expedition_graphics in a graphical session")
		quit(1)
		return
	fixture = JSON.parse_string(FileAccess.get_file_as_string(folder.path_join("fixture.json")))
	toolbox = Vector3i(int(fixture.box[0]), int(fixture.box[1]), int(fixture.box[2]))
	var pos: Array = fixture.feet[int(role)-1]
	feet = Vector3(pos[0], pos[1], pos[2])
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.focus_exited.disconnect(scene._focus_lost)
	scene.hud.menu.loading_settings = true
	check(await exercise(), "expedition " + phase + " role " + role)
	await leave()
	scene.queue_free()
	await process_frame
	print("EXPEDITION_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
