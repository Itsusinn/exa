extends "res://tests/crafting_ui.gd"
## Single-player survival from a fresh natural spawn. All interaction uses the main scene.
const STONE := "exa:stone"
const PLANK := "exa:plank"
const CHEST := "exa:chest"
const SHELF := "exa:furniture/shelf"
const HAMMER := "exa:craft/stone_hammer"
const KNIFE := "exa:craft/stone_knife"
const BAR := "exa:crowbar"

var tools := {}
var carpentry := 0
var mechanics := 0
var wear := 0
var wall: Vector3i
var original_wall: Dictionary

func run() -> void:
	if DisplayServer.get_name() != "headless":
		for i in 5: await process_frame
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		render_size = Vector2i(1280, 800)
		if not check(root.unfocusable and OS.has_environment("EXA_AUDIT_PARENT") \
				and RenderingServer.get_current_rendering_method() == "forward_plus", "parented Forward+"):
			finish()
			return
	var id := "%d-%d-%d" % [int(Time.get_unix_time_from_system()), OS.get_process_id(), Time.get_ticks_usec()]
	folder = ProjectSettings.globalize_path("res://../target/r5-f1-validation/runs").path_join(id)
	print("F1_RUN=", folder, " USER=", OS.get_user_data_dir())
	if not check(not DirAccess.dir_exists_absolute(folder) and DirAccess.make_dir_recursive_absolute(folder) == OK, "fresh directory"):
		finish()
		return
	OS.set_environment("EXA_SETTINGS_PATH", folder.path_join("settings.cfg"))
	OS.set_environment("EXA_IDENTITY_PATH", folder.path_join("survival/client.uuid"))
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
	await resize(Vector2i(1280, 800), 0)
	if check(scene._scripted_input and not scene._owns_pointer, "virtual input") and await login("survival"):
		if not await journey(): failed = true
	await leave()
	scene.queue_free()
	await process_frame
	finish()

func finish() -> void:
	print("GODOT_CRAFTING_SURVIVAL_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func target() -> Dictionary:
	return scene.bridge.block_target(scene.yaw, scene.pitch)

func aim(point: Vector3) -> void:
	var offset: Vector3 = point - scene.state.body_position - Vector3(0, 1.58, 0)
	scene.yaw = atan2(offset.x, -offset.z)
	scene.pitch = clampf(atan2(offset.y, Vector2(offset.x, offset.z).length()), -1.45, 1.45)

func focus_world() -> bool:
	if not scene.captured: mouse(root.get_visible_rect().get_center())
	return check(scene.captured and not scene._owns_pointer, "virtual world controls")

func select_slot(slot: int) -> bool:
	if not check(slot >= 0 and slot < 9, "valid hotbar index") or not focus_world(): return false
	key(KEY_1 + slot)
	return check(await wait_for(func(): return scene.state.selected_slot == slot and scene.hotbar_cursor == slot), "hotbar %d" % (slot + 1))

func walk(angle: float, ticks: int) -> void:
	scene.yaw = angle
	Input.action_press("forward")
	for i in ticks:
		scene._process(1.0 / 30.0)
		await create_timer(0.036).timeout
	Input.action_release("forward")
	await create_timer(0.15).timeout
	await layout()
	print("FEET ", scene.state.body_position)

func slot_of(id: String) -> int:
	return scene.state.inventory_slots.find_custom(func(row): return row.get("item_id", "") == id)

func move_to_bag(slot: int) -> bool:
	if not check(slot >= 0 and slot < 9, "occupied hotbar source"): return false
	key(KEY_TAB)
	await layout()
	var item: Dictionary = scene.state.inventory_slots[slot]
	var bag_slot: int = scene.state.inventory_slots.find({}, 9)
	if not check(bag_slot >= 9 and not item.is_empty() and hud.panel.player_slots[slot].is_visible_in_tree() \
			and hud.panel.player_slots[bag_slot].is_visible_in_tree(), "space to rearrange"): return false
	mouse(hud.panel.player_slots[slot].get_global_rect().get_center())
	await layout()
	mouse(hud.panel.player_slots[bag_slot].get_global_rect().get_center())
	if not check(await wait_for(func(): return scene.state.inventory_slots[slot].is_empty() \
			and scene.state.inventory_slots[bag_slot] == item), "bag move %d -> %d" % [slot, bag_slot]): return false
	key(KEY_TAB)
	return focus_world()

func bare() -> bool:
	if not scene.state.inventory_slots[7].is_empty() and not await move_to_bag(7): return false
	if scene.state.selected_slot != 7 and not await select_slot(7): return false
	return scene.state.inventory_slots[7].is_empty() and scene.captured and not scene._owns_pointer

func mine(hit: Dictionary) -> bool:
	if not await bare() or hit.is_empty(): return false
	var before := count_item(hit.item_id)
	var revision: int = scene.state.inventory_revision
	await create_timer(0.25).timeout
	if not check(hit == target(), "bare mine %s at %s" % [hit.item_id, hit.position]): return false
	mouse(root.get_visible_rect().get_center())
	return check(await wait_for(func(): return scene.state.inventory_revision == revision + 1 \
		and count_item(hit.item_id) == before + 1 and target().get("position") != hit.position, 4.0),
		"collected %s x%d" % [hit.item_id, before + 1])

func harvest() -> bool:
	if not await select_slot(7): return false
	await walk(0, 16)
	await walk(PI / 2, 29)
	# The default spawn has a pine just east of the clearing. Step under
	# the canopy after taking the first two blocks, then look straight up.
	for i in 7:
		if i < 2:
			aim(Vector3(40.5, 24.5 + i, 26.5))
		else:
			if i == 2: await walk(PI / 2, 7)
			scene.yaw = PI
			scene.pitch = 1.45
		var hit := target()
		if i == 0: log_id = hit.get("item_id", "")
		print("TREE ", hit)
		if not check(log_id in Logs and hit.get("item_id") == log_id, "natural trunk"): return false
		if not await mine(hit): return false
	# Dig through the soil under the trunk. Wait for a full landing
	# after each edit before using the next crosshair query.
	await walk(PI, 2)
	scene.pitch = -1.45
	for material in ["exa:grass", "exa:dirt", "exa:dirt", "exa:dirt", STONE, STONE]:
		var hit := target()
		print("DIG ", hit)
		if not check(hit.get("item_id") == material, "soil and rock"): return false
		if not await mine(hit): return false
		if not check(await wait_for(func(): return scene.state.grounded and absf(scene.state.body_position.y - hit.position.y) < 0.01), "landed"): return false
	# Clear a recess at eye height to later place a chest against its back wall.
	scene.pitch = 0.0
	scene.yaw = 0.0
	if not check(target().get("item_id") == STONE, "stone at eye height"): return false
	wall = target().position
	if not await mine(target()): return false
	original_wall = target()
	return check(original_wall.get("position") == wall + Vector3i.FORWARD, "recess ready")

func tally() -> Dictionary:
	var totals := {}
	for row in scene.state.inventory_slots:
		if not row.is_empty(): totals[row.item_id] = totals.get(row.item_id, 0) + row.quantity
	return totals

func audit(label: String, expected: Dictionary) -> bool:
	var slots := {}
	for i in scene.state.inventory_slots.size():
		var row: Dictionary = scene.state.inventory_slots[i]
		if row.is_empty(): continue
		slots[i] = [row.item_id, row.quantity]
		if row.has("instance_id"): slots[i].append_array([row.instance_id, row.durability])
	print("LEDGER ", label, " rev=", scene.state.inventory_revision, " xp=", carpentry, "/0/", mechanics, " slots=", slots)
	if not check(tally() == expected, "exact inventory " + label):
		print("EXPECTED ", expected)
		return false
	var skills: Array = page.view.skills
	if not check(page.view.profession == "" and page.view.life_generation == 1 \
			and skills[0].xp == carpentry and skills[0].level == int(carpentry >= 10) \
			and skills[1].xp == 0 and skills[2].xp == mechanics, "unassigned skills " + label): return false
	for id in [BAR, HAMMER, KNIFE]:
		if not expected.has(id): continue
		var item: Dictionary = scene.state.inventory_slots[slot_of(id)]
		var maximum: int = {BAR:60, HAMMER:40, KNIFE:24}[id]
		var uuid: String = item.get("instance_id", "")
		if not tools.has(id):
			if not check(uuid.length() == 32 and uuid != "0".repeat(32) and uuid not in tools.values(), "fresh " + id): return false
			tools[id] = uuid
		if not check(item.quantity == 1 and uuid == tools[id] and item.durability_max == maximum \
				and item.durability == maximum - (wear if id == HAMMER else 0), "condition " + id): return false
	return true

func choose(id: String) -> bool:
	if not page.is_visible_in_tree() and not await open_page(): return false
	var category := "dismantle" if id == "exa:dismantle_chest" else "craft"
	if page.category != category: await click(page.tabs[category])
	await layout()
	await click(recipe_button(id))
	await layout()
	return check(not failed and page.selected.recipe_id == id, "view " + id)

func job(id: String, ticks: int, delta: Dictionary, cost := 0) -> bool:
	if not await choose(id): return false
	var expected := tally()
	var slot := -1
	if id == "exa:dismantle_chest":
		slot = slot_of(CHEST)
		if not check(detail_buttons().size() == 1 and page.selected.targets[0].slot == slot, "one chest stack"): return false
		await click(detail_buttons()[0])
		if not check(page.target.slot == slot and page.target.item_id == CHEST and page.target.quantity == 2, "selected two in slot %d" % slot): return false
	if not check(page.selected.available and page.selected.duration_ticks == ticks and not page.action.disabled, "eligible %d ticks" % ticks): return false
	await click(page.action)
	if not check(page.start_ticket > 0 and page.action.text.begins_with("开始"), "prepared " + page.reason.text): return false
	if slot >= 0:
		if not check(page.reason.text.contains("本次只拆 1 件"), "explicit one-unit confirmation"): return false
		await layout()
		await capture("dismantle")
	var before: Array = scene.state.inventory_slots
	var revision: int = scene.state.inventory_revision
	var skills: Array = page.view.skills
	var previous_request: int = page.view.request_id
	await click(page.action)
	var start := Time.get_ticks_msec()
	var request: int = page.view.pending_id
	if not check(request > previous_request and await wait_for(func(): return page.view.action_id == request \
			and page.view.result_id == request and page.view.result_kind == "started", 4.0), "server started %d" % request): return false
	if not check(page.view.ticks_per_second == 30 and page.view.result_status == "success" and page.view.result_message == "开始制作。" \
			and page.view.recipe_id == id and page.view.target_slot == slot and page.view.total_ticks == ticks \
			and page.view.remaining_ticks > 0 and page.progress.visible and scene.state.inventory_slots == before \
			and scene.state.inventory_revision == revision and skills == page.view.skills, "exact start without payment"): return false
	if not check(await wait_for(func(): return page.view.remaining_ticks > 0 and page.view.remaining_ticks < ticks - 6 \
			and page.view.action_id == request and page.progress.value > 0, 3.0), "progress"): return false
	if id == "exa:craft_stone_knife": await capture("progress")
	if id == "exa:craft_stone_hammer":
		key(KEY_TAB)
		await layout()
		if not check(hud.craft_notice.is_visible_in_tree() and hud.craft_notice.text.contains("剩余"), "world HUD progress"): return false
		await capture("hud-progress")
	if not check(await wait_for(func(): return page.view.result_id == request and page.view.action_id == 0 \
			and page.view.result_kind == "completed" and scene.state.inventory_revision == revision + 1, 8.0),
			"server completed %d" % request): return false
	print("JOB ", request, " ", id, " ticks=", ticks, " observed_ms=", Time.get_ticks_msec() - start, " delta=", delta, " wear=", cost)
	if not check(page.view.result_status == "success" and page.view.result_message == "制作完成。" \
			and page.view.pending_id == 0, "completion receipt"): return false
	for item in delta:
		expected[item] = expected.get(item, 0) + delta[item]
		if expected[item] == 0: expected.erase(item)
	wear += cost
	if id == "exa:craft_stone_hammer": mechanics += 2
	else: carpentry += 2
	if slot >= 0 and not check(scene.state.inventory_slots[slot].get("item_id") == CHEST \
			and scene.state.inventory_slots[slot].quantity == 1, "same slot 2 -> 1"): return false
	return audit(id, expected)

func practice() -> bool:
	for i in 7:
		if not await job(Logs[log_id], 60 if i < 5 else 54, {log_id:-1, PLANK:4}): return false
		if i == 2:
			if not await job("exa:craft_stone_hammer", 120, {STONE:-2, PLANK:-1, HAMMER:1}): return false
			if not await choose("exa:craft_shelf"): return false
			if not check(count_item(PLANK) == 11 and page.action.disabled and not page.selected.available \
					and page.reason.text == "技能等级不足，需要 1 级，当前 0 级。", "shelf locked despite hammer and wood"): return false
			await capture("locked")
		if i == 4:
			if not await choose("exa:craft_shelf"): return false
			if not check(carpentry == 10 and page.selected.current_level == 1 and page.selected.required_level == 1 \
					and page.selected.available and not page.action.disabled, "practice unlocks shelf"): return false
			await capture("unlocked")
	if not await job("exa:craft_stone_knife", 81, {STONE:-1, PLANK:-1, KNIFE:1}): return false
	for i in 2:
		if not await job("exa:craft_chest", 108, {PLANK:-8, CHEST:1}, 1): return false
	key(KEY_TAB)
	return true

func held_tool(id: String) -> bool:
	var slot := slot_of(id)
	if not check(slot >= 0 and slot < 9, "tool on hotbar") or not await select_slot(slot): return false
	scene.pitch = 1.15
	for i in 14:
		scene._process(1.0 / 30.0)
		await process_frame
	if not check(hud.hotbar.visible and hud.hotbar_slots[slot].selected and hud.hotbar_slots[slot].item.item_id == id \
			and scene.first_person._held == id and scene.first_person._item.is_visible_in_tree(), "first person " + id): return false
	await capture(id.get_file())
	return true

func at_chest() -> bool:
	return target().get("item_id") == CHEST and target().position == wall \
		and scene.bridge.container_target(scene.yaw, scene.pitch).get("position") == wall

func open_storage() -> bool:
	if not focus_world() or not check(at_chest(), "aiming at own chest"): return false
	key(KEY_E)
	if not check(await wait_for(func(): return hud.container_open and hud.container_panel.is_visible_in_tree() \
			and scene.state.container.get("position") == wall and not scene.captured), "E opens placed chest"): return false
	await layout()
	return true

func quick_transfer(cell: Control, deposit: bool) -> bool:
	if not check(cell.is_visible_in_tree() and root.get_visible_rect().encloses(cell.get_global_rect()) \
			and cell.item.item_id == PLANK and cell.item.quantity == 10, "visible ten planks"): return false
	var revision: int = scene.state.inventory_revision
	var storage_revision: int = scene.state.container.revision
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.shift_pressed = true
	event.position = cell.get_global_rect().get_center()
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)
	if not check(await wait_for(func(): return scene.state.inventory_revision == revision + 1 \
			and scene.state.container.get("revision") == storage_revision + 1), "both revisions +1"): return false
	await layout()
	var items: Array = scene.state.container.items
	print("STORAGE ", wall, " rev=", scene.state.container.revision, " contents=", items)
	if not deposit: return check(items.is_empty() and count_item(PLANK) == 10, "withdraw ten planks")
	return check(count_item(PLANK) == 0 and items.size() == 1 \
		and items[0].item_id == PLANK and items[0].quantity == 10, "deposit ten planks")

func storage() -> bool:
	if not await held_tool(HAMMER) or not await held_tool(KNIFE): return false
	scene.pitch = 0.0
	if not await select_slot(slot_of(CHEST)) or not check(target() == original_wall, "placement backing"): return false
	var before: Array = scene.state.inventory_slots
	var revision: int = scene.state.inventory_revision
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_RIGHT
	event.position = root.get_visible_rect().get_center()
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)
	if not check(await wait_for(func(): return scene.state.inventory_revision == revision + 1 \
			and count_item(CHEST) == 1 and at_chest()), "place one of two chests"): return false
	if not await bare() or not await open_storage(): return false
	if not check(scene.state.container.items.is_empty(), "new empty chest"): return false
	if not await quick_transfer(hud.container_panel.player_slots[slot_of(PLANK)], true): return false
	var stored: Dictionary = scene.state.container
	await capture("stored")
	key(KEY_ESCAPE)
	if not check(await wait_for(func(): return scene.state.container.is_empty()), "storage closed"): return false
	var locked: Array = scene.state.inventory_slots
	var locked_revision: int = scene.state.inventory_revision
	var last: int = page.view.request_id
	if not await choose("exa:craft_shelf"): return false
	if not check(page.reason.text == "随身材料不足。" and page.selected.choice_id == 0 and page.action.disabled \
			and page.selected.materials[0].have == 0 and page.selected.materials[0].required == 8 \
			and page.selected.current_level == 1 and count_item(PLANK) == 0, "stored wood unavailable to shelf"): return false
	await capture("insufficient")
	key(KEY_TAB)
	if not focus_world() or not check(at_chest() and scene.state.container_error == "", "nonempty target"): return false
	mouse(root.get_visible_rect().get_center())
	if not check(await wait_for(func(): return scene.state.container_error == "请先取空容器再破坏。"), "authority refuses nonempty chest"): return false
	if not check(at_chest() and page.view.request_id == last and scene.state.inventory_slots == locked \
			and scene.state.inventory_revision == locked_revision, "no payment or duplicate collection"): return false
	if not await open_storage() or not check(scene.state.container == stored, "same stored contents"): return false
	if not await quick_transfer(hud.container_panel.chest_slots[0], false): return false
	key(KEY_ESCAPE)
	if not check(await wait_for(func(): return scene.state.container.is_empty()), "empty chest closed"): return false
	if not focus_world() or not at_chest() or not await mine(target()): return false
	if not check(scene.state.inventory_slots == before and target() == original_wall, "exact place and pickup round trip"): return false
	if not await job("exa:craft_shelf", 135, {PLANK:-8, SHELF:1}, 2): return false
	if not await job("exa:dismantle_chest", 68, {CHEST:-1, PLANK:6}, 2): return false
	key(KEY_TAB)
	if not focus_world() or not await bare(): return false
	scene.yaw = PI / 2
	if not check(target().get("item_id") == STONE, "another stone") or not await mine(target()): return false
	scene.yaw = 0.0
	return true

func journey() -> bool:
	var birth := {BAR:1, "exa:ration":2, "exa:drinking_water":2, "exa:bandage":2}
	if not audit("birth", birth): return false
	if not await harvest(): return false
	birth.merge({log_id:7, "exa:grass":1, "exa:dirt":3, STONE:3})
	if not audit("harvest", birth): return false
	if not await move_to_bag(slot_of("exa:grass")) or not await move_to_bag(slot_of("exa:dirt")): return false
	if not await practice(): return false
	if not await storage(): return false
	var final := {BAR:1, KNIFE:1, HAMMER:1, CHEST:1, SHELF:1, PLANK:8, STONE:1, "exa:grass":1, "exa:dirt":3,
		"exa:ration":2, "exa:drinking_water":2, "exa:bandage":2}
	if not check(carpentry == 24 and mechanics == 2 and wear == 6, "net cost and XP"): return false
	if not audit("final", final): return false
	var slots: Array = scene.state.inventory_slots
	var skills: Array = page.view.skills
	var account := OS.get_environment("EXA_IDENTITY_PATH")
	var identity := FileAccess.get_file_as_string(account).strip_edges()
	print("ACCOUNT ", identity, " save=", OS.get_environment("EXA_SAVE_PATH"))
	if not await leave(): return false
	if not check(identity.length() == 36 and FileAccess.file_exists(OS.get_environment("EXA_SAVE_PATH")), "saved world and UUID"): return false
	if not await login("survival"): return false
	if not check(FileAccess.get_file_as_string(account).strip_edges() == identity and scene.state.inventory_slots == slots \
			and page.view.skills == skills and page.view.action_id == 0 and page.view.pending_id == 0, "same identity, slots and skills"): return false
	scene.pitch = 0.0
	scene.yaw = 0.0
	if not check(await wait_for(func(): return target() == original_wall and scene.bridge.container_target(scene.yaw, scene.pitch).is_empty()), "reopened recess remains empty"): return false
	if not audit("reopened", final): return false
	if not await open_page(): return false
	await click(page.tabs.skills)
	await layout()
	if not check(page.category == "skills" and detail_buttons().size() == 3, "still free to choose"): return false
	await capture("reopened")
	return not failed
