extends "res://tests/crafting_ui.gd"
## Launched by voxel::crafting_peer_tests::crafting_graphics.
## Markers coordinate observations only. No input leaves the game viewport.
const MAKE := "exa:craft_crowbar"
const FIX := "exa:repair_crowbar_small"
const CUT := "exa:craft_stone_knife"
const BAR := "exa:crowbar"
const KNIFE := "exa:craft/stone_knife"

var role := OS.get_environment("EXA_CRAFT_ROLE")
var phase := OS.get_environment("EXA_CRAFT_PHASE")
var maker := role == "1"
var other := "2" if maker else "1"
var base := OS.get_environment("EXA_SAVE_PATH").get_base_dir()
var identity := OS.get_environment("EXA_IDENTITY_PATH")
var uuid := FileAccess.get_file_as_string(identity).strip_edges()
var chest: Vector3i
var won := false
var expected: Array
var experience := [0, 0, 0]
var job := ""
var revision := 0

func barrier(tag: String, freeze := false, seconds := 45.0) -> bool:
	var path := base.path_join(phase + "-" + tag + "-")
	var marker := FileAccess.open(path + role, FileAccess.WRITE)
	if not check(marker != null, "marker " + tag): return false
	marker.close()
	var deadline := Time.get_ticks_msec() + int(1000 * seconds)
	while Time.get_ticks_msec() < deadline:
		if FileAccess.file_exists(path + other): return true
		if not freeze: scene._process(1.0 / 30.0)
		await create_timer(0.02).timeout
	return check(false, "peer timeout " + tag)

func peers() -> Array:
	return scene.state.actors.filter(func(actor): return actor.kind == 0)

func leave() -> bool:
	scene._leave_game(false)
	return check(await wait_for(func(): return not scene.state.connected and not scene.state.ready \
		and not scene.state.local_running and not scene.state.shutdown_pending and not scene.state.local_error \
		and hud.menu.page == "home" and page.view.is_empty(), 45.0), "remote client disconnected and page cleared")

func join_world() -> bool:
	scene._focus_gained()
	scene._connect_game(OS.get_environment("EXA_TEST_ADDRESS"), "Craft" + role, OS.get_environment("EXA_CERT_PATH"))
	var ready := func():
		return scene.state.ready and scene.state.connected and scene.state.grounded and page.view.get("available", false) \
			and scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty()
	if not check(await wait_for(ready, 60.0), "remote near terrain and crafting ready"): return false
	scene._focus_gained()
	print("JOIN pid=", OS.get_process_id(), " player=", scene.state.player_id, " uuid=", uuid,
		" user=", OS.get_user_data_dir(), " feet=", scene.state.body_position, " t=", scene.state.elapsed_seconds)
	revision = 0
	return check(scene.state.game_mode == "survival" and not scene.state.local_running and scene._scripted_input \
		and not scene._owns_pointer and FileAccess.get_file_as_string(identity).strip_edges() == uuid \
		and page.view.request_id == 0 and page.view.action_id == 0 and page.view.pending_id == 0 \
		and page.view.result_id == 0 and page.start_ticket == 0 and page.view.cancel_ticket == 0 \
		and page.selected.is_empty() and page.status.text.is_empty(), "clean private session")

func rows() -> Array:
	var result := []
	for i in scene.state.inventory_slots.size():
		var entry: Dictionary = scene.state.inventory_slots[i]
		if not entry.is_empty():
			result.append([i, entry.item_id, entry.quantity, entry.get("instance_id",""), entry.get("durability",0)])
	return result

func normalized(items: Array) -> Array:
	var result := []
	for item in items:
		result.append([int(item[0]), item[1], int(item[2]), item[3], int(item[4])])
	return result

func xp() -> Array:
	return page.view.skills.map(func(skill): return skill.xp)

func ledger(step: String) -> bool:
	print("LEDGER ", step, " t=", scene.state.elapsed_seconds, " v=", scene.state.inventory_revision,
		" slots=", JSON.stringify(rows()), " xp=", xp(), " job=", page.view.profession, " result=", page.view.result_id)
	return check(scene.state.inventory_slots.size() == 36 and rows() == expected and xp() == experience \
		and page.view.profession == job and scene.state.inventory_revision == revision \
		and page.view.life_generation == scene.state.life_generation and not scene._owns_pointer, step)

func record(stage: String) -> bool:
	var data := {"slots":rows(), "xp":xp(), "profession":page.view.profession,
		"generation":scene.state.life_generation, "uuid":uuid}
	if stage == "settled":
		data.won = won
	else:
		if not check(scene.state.remains.size() == 1, "one public bag " + stage): return false
		data.bag = scene.state.remains[0].id
		data.stacks = scene.state.remains[0].stacks
	var output := FileAccess.open(base.path_join(stage + "-" + role + ".json"), FileAccess.WRITE)
	if not check(output != null, "report " + stage): return false
	output.store_string(JSON.stringify(data))
	output.close()
	return true

func choose(index: int, profession: String) -> bool:
	if not await open_page(): return false
	await click(page.tabs.skills)
	await layout()
	if not check(detail_buttons().size() == 3 and page.view.can_choose and page.view.profession.is_empty() \
		and xp() == [0,0,0], "fresh generation " + str(scene.state.life_generation)): return false
	await capture("before-job-" + profession)
	await click(detail_buttons()[index])
	if not check(page.profession_index == index and page.action.text == "确定选为" + profession \
		and page.view.pending_id == 0, "profession preview " + profession): return false
	await click(page.action)
	var request: int = page.view.pending_id
	if not check(request > 0 and await wait_for(func(): return page.view.result_id == request \
		and page.view.result_kind == "profession" and page.view.pending_id == 0), "profession accepted"): return false
	job = profession
	experience[index] = 10
	if not check(not page.view.can_choose and detail_buttons().is_empty(), "one selection only"): return false
	await capture("chosen-" + profession)
	key(KEY_ESCAPE)
	return ledger("no grant on profession choice")

func open_chest(empty: bool) -> bool:
	if not scene.captured: mouse(root.get_visible_rect().get_center())
	if not check(scene.captured and not scene._owns_pointer, "virtual look only"): return false
	var offset: Vector3 = Vector3(chest) + Vector3.ONE * 0.5 - scene.state.body_position - Vector3.UP * 1.58
	scene.yaw = atan2(offset.x, -offset.z)
	scene.pitch = atan2(offset.y, Vector2(offset.x,offset.z).length())
	scene._process(0.0)
	if not check(hud.container_target.get("position") == chest, "aim at spawn chest"): return false
	key(KEY_E)
	if not check(await wait_for(func(): return hud.container_panel.is_visible_in_tree() \
		and scene.state.container.get("position") == chest), "E opens shared chest"): return false
	await layout()
	var box: Dictionary = scene.state.container
	if empty: return check(box.items.is_empty() and box.revision == 1, "empty at revision one")
	return check(box.revision == 0 and box.items.size() == 1 and box.items[0].item_id == "exa:stone" \
		and box.items[0].quantity == 1, "single stone at revision zero")

func shift_click() -> bool:
	var slot: Control = hud.container_panel.chest_slots[0]
	var point := slot.get_global_rect().get_center()
	if not check(slot.is_visible_in_tree() and root.get_visible_rect().has_point(point), "visible chest slot"): return false
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.shift_pressed = true
	event.position = point
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)
	return true

func close_chest() -> bool:
	key(KEY_ESCAPE)
	return check(await wait_for(func(): return not hud.container_open and scene.state.container.is_empty()), "closed chest")

func select_recipe(recipe: String) -> bool:
	if not page.is_visible_in_tree() and not await open_page(): return false
	var category := "repair" if recipe == FIX else "craft"
	if page.category != category: await click(page.tabs[category])
	await layout()
	await click(recipe_button(recipe))
	await layout()
	if not check(page.selected.recipe_id == recipe, "selected " + recipe): return false
	if recipe != FIX: return true
	var target: String = expected[4][3]
	var matches := detail_buttons().filter(func(button): return button.tooltip_text == target)
	if not check(detail_buttons().size() == 2 and matches.size() == 1 and target != expected[3][3], "two distinct worn bars"): return false
	await click(matches[0])
	return check(page.target.slot == 4 and page.target.instance_id == target and page.target.durability == 20 \
		and page.reason.text.contains(target.right(8)), "target by UUID " + target)

func prepare(recipe: String, tag: String) -> bool:
	if not await select_recipe(recipe): return false
	var operation := "修理" if recipe == FIX else "制作"
	if not check(page.selected.available and page.action.text == "准备" + operation and not page.action.disabled, "eligible " + tag): return false
	await click(page.action)
	await layout()
	if not check(page.start_ticket > 0 and page.action.text == "开始" + operation and page.view.pending_id == 0 \
		and page.reason.text.contains("完成时结算"), "confirmed choice " + tag): return false
	if recipe == FIX and not check(page.reason.text.contains("+8 耐久") and page.reason.text.contains(expected[4][3].right(8)), "repair amount and UUID"): return false
	await capture("prepare-" + tag)
	return not failed

func begin(recipe: String, ticks: int) -> bool:
	var previous: int = page.view.request_id
	await click(page.action)
	var request: int = page.view.pending_id
	if not check(request > previous and page.status.text.contains("等待"), "queued " + str(request)): return false
	if not check(await wait_for(func(): return page.view.action_id == request and page.view.result_id == request \
		and page.view.result_kind == "started" and page.view.pending_id == 0 and page.progress.is_visible_in_tree()), "started " + recipe): return false
	print("START ", recipe, " ", request, " remaining=", page.view.remaining_ticks, "/", page.view.total_ticks)
	return check(page.view.recipe_id == recipe and page.view.total_ticks == ticks and page.view.remaining_ticks > 0 \
		and page.view.target_slot == (4 if recipe == FIX else -1), "own action parameters") and ledger("no advance settlement")

func complete(request: int) -> bool:
	if not check(await wait_for(func(): return page.view.result_id == request and page.view.result_kind == "completed" \
		and page.view.action_id == 0 and page.view.pending_id == 0 and page.view.request_id == request), "completed " + str(request)): return false
	revision += 1
	return true

func append_new(item: String, wear: int) -> bool:
	var slot := expected.size()
	var id: String = scene.state.inventory_slots[slot].get("instance_id","")
	if not check(id.length() == 32 and expected.all(func(row): return row[3] != id), "new instance " + id): return false
	expected.append([slot,item,1,id,wear])
	return true

func contest() -> bool:
	if not await open_chest(false): return false
	await capture("contest-ready")
	# Do not advance either bridge after the barrier until both clients have
	# independently dispatched against their own revision-zero snapshot.
	if not await barrier("opened",true): return false
	# Optional dispatch order for exercising both schedules. Neither process
	# receives a result until both have clicked. Only the server picks a winner.
	var first := OS.get_environment("EXA_CRAFT_FIRST")
	if not check(first in ["", "1", "2"], "first click preference " + first): return false
	if first == other and not await barrier("order",true): return false
	if not shift_click(): return false
	if first == role and not await barrier("order",true): return false
	if not await barrier("sent",true): return false
	if not check(await wait_for(func(): return scene.state.container.get("revision") == 1 and \
		(scene.state.inventory_revision > 0 or not scene.state.container_error.is_empty())), "transfer resolved"): return false
	won = scene.state.inventory_revision == 1
	if won:
		if not check(scene.state.container_error.is_empty(), "one winner"): return false
		revision += 1
		expected.append([expected.size(),"exa:stone",1,"",0])
	elif not check("箱子内容已变化" in scene.state.container_error, "stale loser"): return false
	if not check(scene.state.container.items.is_empty(), "shared stock depleted") or not ledger("contest"): return false
	await capture("contest-result")
	if not shift_click() or not await close_chest(): return false
	if won:
		if not await prepare(CUT,"knife") or not await begin(CUT,90 if maker else 81): return false
		if not await complete(page.view.action_id): return false
		expected.pop_back()
		expected[1][2] -= 1
		if not append_new(KNIFE,24): return false
		experience[0] += 2
	else:
		if not await select_recipe(CUT): return false
		if not check(page.action.disabled and page.reason.text.contains("不足"), "other inventory cannot supply missing stone"): return false
	if not await barrier("knife"): return false
	if not check(page.action.disabled and page.view.action_id == 0 and count_item("exa:stone") == 0, "no second knife"): return false
	await capture("knife-outcome")
	return ledger("knife resolved")

func disconnect_during_work() -> bool:
	var old: int = scene.state.player_id
	var session: int = scene.state.generation
	if not check(peers().size() == 1, "present before disconnect"): return false
	var remote: int = peers()[0].id
	if not await barrier("before-disconnect"): return false
	if maker:
		if not await prepare(MAKE,"abort"): return false
		var ticket: int = page.start_ticket
		if not await begin(MAKE,135): return false
		var cancel: int = page.view.cancel_ticket
		var start_second: int = scene.state.elapsed_seconds
		if not check(cancel > 0 and page.view.remaining_ticks > 60, "disconnect with time left"): return false
		if not await leave(): return false
		if not await barrier("absent",true) or not await join_world(): return false
		# Only stale negative probes call the bridge directly.
		if not check(scene.state.player_id != old and scene.state.generation != session and not scene.bridge.craft_start(ticket).queued \
			and not scene.bridge.craft_cancel(cancel).queued, "old start and cancel tickets rejected"): return false
		if not check(await wait_for(func(): return scene.state.elapsed_seconds >= start_second + 7), "past old 135 ticks"): return false
		if not check(page.view.action_id == 0 and page.view.pending_id == 0 and page.view.result_id == 0 \
			and page.view.request_id == 0 and page.status.text.is_empty(), "no replay"): return false
	else:
		var prior: int = page.view.result_id
		if not check(await wait_for(func(): return peers().is_empty(), 45.0), "peer actually left"): return false
		if not await barrier("absent"): return false
		if not check(await wait_for(func(): return peers().size() == 1, 60.0) and scene.state.player_id == old \
			and scene.state.generation == session and peers()[0].id != remote \
			and page.view.result_id == prior and page.view.action_id == 0, "observer continuity"): return false
	if not await barrier("returned"): return false
	return ledger("past old deadline")

func simultaneous() -> bool:
	var recipe := MAKE if maker else FIX
	if not await prepare(recipe,"dual") or not await barrier("prepared"): return false
	if not await begin(recipe,135 if maker else 60): return false
	var action: int = page.view.action_id
	var remaining: int = page.view.remaining_ticks
	var samples := []
	var observe := func():
		samples.append({"second":scene.state.elapsed_seconds, "remaining":page.view.remaining_ticks, "ticks":page.view.total_ticks})
	observe.call()
	if not await barrier("active"): return false
	if not check(await wait_for(func(): return page.view.action_id == action and page.view.recipe_id == recipe \
		and page.view.remaining_ticks < remaining and page.view.remaining_ticks > 0, 3.0), "still progressing after both started"): return false
	print("OVERLAP ", recipe, " id=", action, " ticks=", remaining, " -> ", page.view.remaining_ticks)
	observe.call()
	await capture("dual-active")
	# Narrow the uncertainty when starts straddle a ClockSync boundary.
	var progressed := func():
		if page.view.action_id != action: return true
		observe.call()
		return page.view.remaining_ticks <= remaining - 20
	if not check(await wait_for(progressed, 4.0), "sample progress"): return false
	var sample := FileAccess.open(base.path_join("active-" + role + ".json"), FileAccess.WRITE)
	if not check(sample != null, "write active samples"): return false
	sample.store_string(JSON.stringify(samples))
	sample.close()
	if not await complete(action): return false
	expected[0][4] -= 3 if maker else 1
	expected[2][2] -= 3 if maker else 1
	if maker:
		expected[1][2] -= 2
		if not append_new(BAR,60): return false
	else:
		expected[4][4] = 28
	experience[2] += 2
	if not await barrier("completed"): return false
	if not ledger("exactly one settlement") or not record("settled"): return false
	await click(page.tabs.skills)
	await layout()
	await capture("dual-earned")
	key(KEY_ESCAPE)
	return not failed

func succession() -> bool:
	if maker:
		if not check(await wait_for(func(): return scene.state.dead, 140.0), "death reached"): return false
		if not check(hud.death_screen.is_visible_in_tree() and scene.state.hp == 0 and scene.state.death_cause == "脱水" \
			and rows().is_empty() and scene.state.remains.size() == 1 and scene.state.remains[0].stacks == expected.size(), "entire kit dropped"): return false
		await capture("death")
	else:
		if not check(await wait_for(func(): return scene.state.remains.size() == 1, 140.0) \
			and not scene.state.dead and scene.state.death_cause.is_empty(), "public remains, private cause"): return false
		if not ledger("unaffected survivor"): return false
		await capture("witness")
	if not await barrier("death"): return false
	if maker:
		await click(hud.successor)
		if not check(await wait_for(func(): return not scene.state.dead and scene.state.life_generation == 2 \
			and scene.state.grounded and page.view.get("life_generation") == 2 and page.view.can_choose), "successor ready"): return false
		var starter: String = scene.state.inventory_slots[0].get("instance_id","")
		if not check(starter.length() == 32 and expected.all(func(row): return row[3] != starter) \
			and page.view.result_id == 0 and page.view.action_id == 0 and page.view.pending_id == 0 \
			and page.view.request_id == 0 and page.start_ticket == 0, "new starter and reset commands"): return false
		expected = [[0,BAR,1,starter,60],[1,"exa:ration",2,"",0],[2,"exa:drinking_water",2,"",0],[8,"exa:bandage",2,"",0]]
		experience = [0,0,0]
		job = ""
		revision = 0
		if not ledger("successor baseline") or not await choose(1,"医护员"): return false
	if not await barrier("successor"): return false
	return ledger("successor and observer")

func verify() -> bool:
	if not await barrier("verify") or not check(await wait_for(func(): return peers().size() == 1), "two living peers"): return false
	if not maker:
		if not await open_chest(true): return false
		await capture("empty")
		if not await close_chest(): return false
	if not check(scene.state.life_generation == (2 if maker else 1) and not scene.state.dead \
		and not page.view.can_choose and page.view.action_id == 0 and page.view.pending_id == 0, "final lives"): return false
	if not ledger("final " + phase) or not record(phase): return false
	key(KEY_TAB)
	await layout()
	if not check(hud.panel.is_visible_in_tree(), "inventory visible"): return false
	await capture("inventory")
	key(KEY_C)
	await layout()
	await click(page.tabs.skills)
	await layout()
	if not check(detail_buttons().is_empty(), "profession locked"): return false
	await capture("skills")
	key(KEY_ESCAPE)
	return await barrier("verified")

func exercise() -> bool:
	var fixture: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(base.path_join("fixture.json")))
	chest = Vector3i(int(fixture.chest[0]),int(fixture.chest[1]),int(fixture.chest[2]))
	if not await barrier("boot",true) or not await join_world(): return false
	if not await barrier("joined") or not check(await wait_for(func(): return peers().size() == 1), "peer visible"): return false
	if phase == "reopen":
		var previous: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(base.path_join("live-" + role + ".json")))
		expected = normalized(previous.slots)
		experience = previous.xp.map(func(n): return int(n))
		job = previous.profession
		return await verify()
	expected = normalized(fixture.initial[int(role)-1])
	if not check(scene.state.life_generation == 1 and scene.state.hp == (2 if maker else 100), "initial lives") or not ledger("initial"): return false
	if not await choose(2 if maker else 0, "机械师" if maker else "木匠"): return false
	if not await contest() or not await disconnect_during_work(): return false
	if not await simultaneous() or not await succession(): return false
	return await verify()

func run() -> void:
	for i in 5: await process_frame
	root.unfocusable = true
	DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS,true)
	render_size = Vector2i(1280,800)
	print("renderer=", RenderingServer.get_current_rendering_method(), " window=", root.size)
	folder = base.path_join("screens-" + phase + "-" + role)
	if not check(DisplayServer.get_name() != "headless" and RenderingServer.get_current_rendering_method() == "forward_plus" \
		and root.unfocusable and OS.get_environment("EXA_AUDIT_PARENT").to_int() > 0 and root.size == render_size \
		and not DirAccess.dir_exists_absolute(folder) and DirAccess.make_dir_recursive_absolute(folder) == OK, "fresh parented Forward+ window"):
		finish()
		return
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
	if check(scene._scripted_input and not scene._owns_pointer, "virtual input only"):
		await layout()
		check(await exercise(), phase + " role " + role)
		await leave()
	scene.queue_free()
	await process_frame
	finish()

func finish() -> void:
	print("CRAFTING_PEER_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
