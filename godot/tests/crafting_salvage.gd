extends "res://tests/crafting_ui.gd"
## See voxel::salvage_tests::{salvage_start,salvage_audit}. Both roles share one keep.
const BED := Vector3i(-384, 40, 201)
const BOX := Vector3i(-385, 34, 198)
const BED_ID := "exa:furniture/bed"
const BOX_ID := "exa:furniture/toolbox"
const BAR := "exa:crowbar"
const LOOT := "0cb416d14abe8f7a809ffe7f00c62200"
const REPAIR := "exa:repair_crowbar_standard"
const Details = preload("res://src/crafting_details.gd")

var role := 0
var expected: Array
var prior_sessions := {}
var completed := false

func rows() -> Array:
	var result := []
	for index in scene.state.inventory_slots.size():
		var item: Dictionary = scene.state.inventory_slots[index]
		if not item.is_empty():
			result.append([index, item.item_id, item.quantity, item.get("instance_id", ""), item.get("durability", 0)])
	return result

func xp() -> Array:
	return page.view.skills.map(func(skill): return skill.xp)

func audit(label: String, revision: int, experience: Array) -> bool:
	print("SALVAGE_STEP ", role, " ", label, " rev=", scene.state.inventory_revision,
		" slots=", rows(), " xp=", xp(), " job=", page.view.profession,
		" result=", page.view.result_id, "/", page.view.result_kind, " ", page.view.result_message)
	return check(scene.state.inventory_slots.size() == 36 and scene.state.inventory_revision == revision \
		and rows() == expected and xp() == experience and page.view.life_generation == 1 \
		and page.view.pending_id == 0 and page.view.action_id == 0 and not page.view.dead, label)

func snapshot(stage: String) -> bool:
	var out := FileAccess.open(folder.path_join("%s-%d.json" % [stage, role]), FileAccess.WRITE)
	if not check(out != null, "open " + stage): return false
	out.store_string(JSON.stringify({"slots":rows(), "xp":xp(), "generation":page.view.life_generation}))
	out.flush()
	var ok := out.get_error() == OK
	out.close()
	return check(ok, "wrote " + stage)

func controls() -> bool:
	if not scene.captured: mouse(root.get_visible_rect().get_center())
	return check(scene.captured and not scene._owns_pointer, "virtual capture only")

func ready_room(reopened: bool) -> bool:
	var identity := "%d.uuid" % role
	var path := folder.path_join("survival").path_join(identity)
	var uuid := ("%02x" % role).repeat(16)
	if not check(FileAccess.get_file_as_string(path).replace("-", "") == uuid, "expected identity " + uuid): return false
	if not await login("survival", identity): return false
	var cell := BED if role == 1 else BOX
	var feet := Vector3(cell) + Vector3(2.5, 0, 0.5)
	if not check(await wait_for(func(): return scene.state.loaded_sections == 392 \
			and (DisplayServer.get_name() == "headless" or (scene.terrain_pending.is_empty() \
			and scene.terrain_uploaded.size() == 392 and scene.environment.sdfgi_enabled)), 50.0),
			"castle near terrain ready"): return false
	if not check(scene.state.body_position.distance_to(feet) < 0.1 and page.view.result_id == 0 \
		and FileAccess.get_file_as_string(path).replace("-", "") == uuid, "same first-life room and identity"): return false
	if reopened and not check(scene.state.generation != prior_sessions[role].generation, "new session"): return false
	if not controls(): return false
	scene.yaw = -PI / 2
	scene.pitch = atan2(0.25 - 1.58, 2.0)
	await layout()
	if reopened:
		if not check(scene.bridge.visual_cell(BED) == "air" and scene.bridge.visual_cell(BOX) == "air" \
			and hud.container_target.is_empty(), "both removed cells are known air"): return false
		await capture("reopened-room-%d" % role)
		return true
	var item := BED_ID if role == 1 else BOX_ID
	var hit: Dictionary = scene.bridge.block_target(scene.yaw, scene.pitch)
	if not check(hit.get("position") == cell and hit.get("item_id") == item \
		and scene.bridge.visual_cell(cell) == item, "target " + item): return false
	await capture("original-%d" % role)
	var initial: Array = JSON.parse_string(FileAccess.get_file_as_string(folder.path_join("initial-%d.json" % role)))
	expected = [
		[0, BAR, 1, initial[0][3], 60], [1, "exa:ration", 2, "", 0],
		[2, "exa:drinking_water", 2, "", 0], [3, "exa:craft/stone_hammer", 1, initial[3][3], 40],
		[8, "exa:bandage", 2, "", 0],
	]
	if role == 1: expected.insert(4, [4, "exa:craft/stone_knife", 1, initial[4][3], 24])
	return check(page.view.can_choose and page.view.profession.is_empty() and initial[0][3] != LOOT \
		and initial[0][3].length() == 32, "unassigned, full starter distinct from loot") and audit("initial", 0, [0,0,0])

func loot_box() -> bool:
	if not check(hud.container_target.get("position") == BOX and scene.state.container_error.is_empty(), "intact toolbox"): return false
	mouse(root.get_visible_rect().get_center())
	if not check(await wait_for(func(): return "取空" in scene.state.container_error) \
		and scene.bridge.visual_cell(BOX) == BOX_ID, "stock blocks mining"): return false
	if not audit("stock protected", 0, [0,0,0]): return false
	await capture("stock-protected")
	key(KEY_E)
	if not check(await wait_for(func(): return hud.container_open and scene.state.container.get("position") == BOX),
		"E opened original toolbox"): return false
	await layout()
	var stock: Dictionary = scene.state.container
	if not check(stock.revision == 0 and stock.items.size() == 1, "one untouched stack"): return false
	var tool: Dictionary = stock.items[0]
	if not check(tool.item_id == BAR and tool.instance_id == LOOT and tool.durability == 35 \
		and tool.durability_max == 60 and tool.quantity == 1, "generated 35/60 " + LOOT): return false
	await capture("toolbox-stock")
	var slot: Control = hud.container_panel.chest_slots[0]
	var event := InputEventMouseButton.new()
	event.position = slot.get_global_rect().get_center()
	if not check(slot.is_visible_in_tree() and root.get_visible_rect().has_point(event.position), "visible loot slot"): return false
	event.button_index = MOUSE_BUTTON_LEFT
	event.shift_pressed = true
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)
	if not check(await wait_for(func(): return scene.state.container.get("revision") == 1 \
		and scene.state.container.items.is_empty() and scene.state.inventory_slots[4] == tool), "one Shift-click empties toolbox"): return false
	expected.insert(4, [4, BAR, 1, LOOT, 35])
	if not audit("loot", 1, [0,0,0]): return false
	await capture("toolbox-empty")
	key(KEY_ESCAPE)
	if not check(await wait_for(func(): return not hud.container_open and scene.state.container.is_empty()), "closed toolbox"): return false
	return controls()

func select_recipe(category: String, id: String) -> bool:
	if page.category != category: await click(page.tabs[category])
	await layout()
	await click(recipe_button(id))
	await layout()
	return check(not failed and page.selected.get("recipe_id") == id, "selected " + id)

func select_target(index: int, slot: int, reason := "") -> bool:
	var buttons := detail_buttons()
	if not check(buttons.size() == page.selected.targets.size() and index < buttons.size(), "candidate button exists"): return false
	var button: Button = buttons[index]
	await click(button)
	await layout()
	var item: Dictionary = scene.state.inventory_slots[slot]
	var target: Dictionary = page.target
	var uuid: String = item.get("instance_id", "")
	var wear: int = item.get("durability", 0)
	print("SALVAGE_TARGET ", button.text, " id=", button.tooltip_text, " reason=", page.reason.text)
	return check(target.get("slot") == slot and target.item_id == item.item_id and target.quantity == item.quantity \
		and target.instance_id == uuid and target.durability == wear and button.tooltip_text == uuid \
		and button.text.contains(Details.slot_name(slot)) and page.reason.text.contains(Details.slot_name(slot)) \
		and (uuid.is_empty() or (button.text.contains("#" + uuid.right(8)) and button.text.contains("%d/60" % wear) \
		and page.reason.text.contains("#" + uuid.right(8)))) and target.available == reason.is_empty() \
		and page.action.disabled == (not reason.is_empty()) and (target.choice_id > 0) == reason.is_empty() \
		and (target.reason.is_empty() if reason.is_empty() else (target.reason.contains(reason) \
		and page.reason.text.contains(target.reason))), "candidate identity and eligibility")

func inspect_costs(stem: String) -> bool:
	var captions := {
		"bed":["回收   木板 ×6", "回收   布料 ×2", "石锤    磨损 2 点耐久"],
		"bandage":["绷带 ×1", "布料    2 / 2", "石刀    磨损 1 点耐久"],
		"toolbox":["回收   木板 ×2", "回收   废金属 ×2", "石锤    磨损 2 点耐久"],
		"repair":["废金属    2 / 2", "石锤    磨损 2 点耐久"],
	}
	var labels: Array = page.details.find_children("*", "Label", true, false)
	for caption in captions[stem]:
		if not check(labels.any(func(line): return line.text == caption), "detail " + caption): return false
	var tool: Dictionary = scene.state.inventory_slots[4 if stem == "bandage" else 3]
	for line: Label in labels:
		if line.tooltip_text != tool.instance_id: continue
		page.detail_scroll.ensure_control_visible(line)
		await layout()
		if not check(line.text.contains("%d/%d" % [tool.durability, tool.durability_max]) \
			and line.text.contains(tool.instance_id.right(8)) and line.is_visible_in_tree() \
			and page.detail_scroll.get_global_rect().has_point(line.get_global_rect().get_center()), "tool wear visible"): return false
		await capture(stem + "-cost")
		return not failed
	return check(false, "missing tool condition")

func perform(stem: String, slot: int, ticks: int, cancel := false) -> bool:
	var id: String = page.selected.recipe_id
	var before := rows()
	var skills := xp()
	var revision: int = scene.state.inventory_revision
	if not cancel and not await inspect_costs(stem): return false
	if not check(page.action.text.begins_with("准备") and page.selected.available and page.selected.duration_ticks == ticks \
		and page.selected.experience == 2, "ready and duration " + id): return false
	await click(page.action)
	page.detail_scroll.scroll_vertical = 0
	if not check(page.start_ticket > 0 and page.action.text.begins_with("开始") and page.reason.text.contains("完成时结算"),
		"prepared " + id): return false
	if slot >= 0 and not check(page.reason.text.contains(Details.slot_name(slot)) and page.reason.text.contains(page.target.name) \
		and (page.reason.text.contains("本次只拆 1 件") if id != REPAIR else (page.reason.text.contains(LOOT.right(8)) \
		and page.reason.text.contains("35/60") and page.reason.text.contains("+24"))), "bound confirmation"): return false
	await inspect_layout(stem + "-confirm")
	if failed: return false
	await click(page.action)
	var request: int = page.view.pending_id
	if not check(request > 0 and await wait_for(func(): return page.view.action_id == request and page.view.result_id == request \
		and page.view.result_kind == "started" and page.view.recipe_id == id and page.view.target_slot == slot \
		and page.view.total_ticks == ticks and page.view.remaining_ticks > 0 and page.progress.visible), "started %d" % request): return false
	if not check(rows() == before and xp() == skills and scene.state.inventory_revision == revision, "uncharged at start"): return false
	if cancel:
		if not check(page.action.text == "取消行动", "cancel visible"): return false
		await capture(stem + "-running")
		await click(page.action)
		var cancellation: int = page.view.pending_id
		return check(cancellation > request and await wait_for(func(): return page.view.result_id == cancellation \
			and page.view.result_kind == "interrupted" and page.view.action_id == 0 and page.status.text.contains("取消")),
			"cancelled %d by %d" % [request, cancellation])
	if not check(await wait_for(func(): return page.view.result_id == request and page.view.result_kind == "completed" \
		and page.view.pending_id == 0 and page.view.action_id == 0 and scene.state.inventory_revision == revision + 1),
		"completed %d with one revision" % request): return false
	await layout()
	await capture(stem + "-complete")
	return not failed

func dismantle() -> bool:
	var cell := BED if role == 1 else BOX
	var id := BED_ID if role == 1 else BOX_ID
	var stem := "bed" if role == 1 else "toolbox"
	var hit: Dictionary = scene.bridge.block_target(scene.yaw, scene.pitch)
	if not check(scene.captured and hit.get("position") == cell and hit.item_id == id, "left click on " + stem): return false
	mouse(root.get_visible_rect().get_center())
	if not check(await wait_for(func(): return scene.bridge.visual_cell(cell) == "air" and count_item(id) == 1 \
		and scene.terrain_pending.is_empty()), "recovered one " + stem): return false
	expected.insert(5, [5, id, 1, "", 0])
	if not audit("collected " + stem, role, [0,0,0]): return false
	await capture(stem + "-removed")
	if not await open_page() or not await select_recipe("dismantle", "exa:dismantle_" + stem): return false
	if not await select_target(0, 5): return false
	if not await perform(stem, 5, 90): return false
	expected[3][4] = 38
	expected[5] = [5, "exa:plank", 6 if role == 1 else 2, "", 0]
	expected.insert(6, [6, "exa:craft/cloth" if role == 1 else "exa:craft/scrap", 2, "", 0])
	if not audit("salvaged " + stem, role + 1, [2,0,0] if role == 1 else [0,0,2]): return false
	key(KEY_C)
	await layout()
	await capture(stem + "-materials")
	key(KEY_C)
	await layout()
	return not failed

func bandage() -> bool:
	if not await select_recipe("craft", "exa:craft_bandage"): return false
	if not await perform("bandage", -1, 60): return false
	expected.remove_at(6)
	expected[4][4] = 23
	expected[6][2] = 3
	return audit("two starter bandages plus one crafted", 3, [2,2,0])

func repair() -> bool:
	if not await select_recipe("repair", REPAIR): return false
	if not check(page.selected.targets.size() == 2 and page.selected.current_level == 0 \
		and page.selected.required_level == 1 and page.selected.duration_ticks == 120, "two candidates at mechanics 0"): return false
	if not await select_target(0, 0, "耐久上限") or not await select_target(1, 4, "技能等级不足"): return false
	await capture("repair-locked")
	await click(page.tabs.skills)
	await layout()
	if not check(detail_buttons().size() == 3 and page.view.can_choose, "three professions"): return false
	await click(detail_buttons()[2])
	if not check(page.action.text == "确定选为机械师" and page.reason.text.contains("+10"), "mechanic confirmation"): return false
	await inspect_layout("mechanic")
	await click(page.action)
	var request: int = page.view.pending_id
	if not check(request > 0 and await wait_for(func(): return page.view.result_id == request and page.view.result_kind == "profession" \
		and page.view.profession == "机械师" and not page.view.can_choose), "mechanic selected"): return false
	if not audit("profession gives XP only", 3, [0,0,12]): return false
	for cancel in [true, false]:
		if not await select_recipe("repair", REPAIR): return false
		if not check(page.selected.targets.size() == 2 and page.selected.current_level == 1 and page.selected.restore == 24,
			"standard unlocked"): return false
		if not await select_target(0, 0, "耐久上限"): return false
		if cancel: await capture("repair-over-cap")
		if not await select_target(1, 4): return false
		if not await perform("cancel" if cancel else "repair", 4, 108, cancel): return false
		if cancel:
			if not audit("cancel preserved both tools, hammer, scrap and XP", 3, [0,0,12]): return false
			await capture("interrupted")
	expected.remove_at(6)
	expected[3][4] = 36
	expected[4][4] = 59
	return audit("only looted UUID repaired", 4, [0,0,14])

func visit(reopened: bool) -> bool:
	if not await ready_room(reopened): return false
	var stage := "reopened" if reopened else "settled"
	if reopened:
		expected = prior_sessions[role].slots
		if not audit("restored", 0, [2,2,0] if role == 1 else [0,0,14]): return false
		if not await open_page(): return false
	else:
		if role == 2 and not await loot_box(): return false
		if not await dismantle(): return false
		if role == 1:
			if not await bandage(): return false
		elif not await repair(): return false
		prior_sessions[role] = {"generation":scene.state.generation, "slots":rows()}
	if not check(page.view.profession == ("" if role == 1 else "机械师") \
		and page.view.can_choose == (role == 1), stage + " profession"): return false
	if role == 2:
		if not await select_recipe("repair", REPAIR): return false
		var candidates := detail_buttons()
		if not check(candidates.size() == 2 and candidates[0].text.contains("60/60") and candidates[1].text.contains("59/60") \
			and candidates[1].tooltip_text == LOOT, stage + " distinct tools displayed"): return false
		await capture(stage + "-tools")
	await click(page.tabs.skills)
	await layout()
	await capture("%s-skills-%d" % [stage, role])
	key(KEY_C)
	await layout()
	if not check(hud.panel.is_visible_in_tree() and rows() == expected, "bag and stable results"): return false
	await capture("%s-bag-%d" % [stage, role])
	key(KEY_TAB)
	return snapshot(stage) and not failed

func run() -> void:
	var id := OS.get_environment("EXA_SALVAGE_RUN")
	if not check(id.is_valid_int() and id.to_int() > 0 and str(id.to_int()) == id, "decimal checkpoint key"):
		finish()
		return
	folder = ProjectSettings.globalize_path("res://../target/r5-f2-validation/run-" + id)
	print("SALVAGE_RUN=", folder, " USER=", OS.get_user_data_dir())
	if not check(FileAccess.file_exists(folder.path_join("survival/world3d.bin")) \
		and not DirAccess.dir_exists_absolute(folder.path_join("started")) \
		and DirAccess.make_dir_absolute(folder.path_join("started")) == OK, "fresh unused checkpoint"):
		finish()
		return
	render_size = Vector2i(1280,800)
	if DisplayServer.get_name() != "headless":
		for i in 5: await process_frame
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		if not check(root.unfocusable and OS.has_environment("EXA_AUDIT_PARENT") \
			and RenderingServer.get_current_rendering_method() == "forward_plus", "parented Forward+"):
			finish()
			return
	OS.set_environment("EXA_SETTINGS_PATH", folder.path_join("settings.cfg"))
	OS.set_environment("EXA_IDENTITY_PATH", folder.path_join("survival/1.uuid"))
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
	check(scene._scripted_input, "virtual input only")
	await resize(render_size, 0)
	for reopened in [false, true]:
		for participant in [1, 2]:
			if failed: break
			role = participant
			var ok := await visit(reopened)
			if not await leave() or not ok: failed = true
	scene.queue_free()
	await process_frame
	completed = not failed and prior_sessions.size() == 2
	finish()

func finish() -> void:
	var passed := completed and not failed
	print("GODOT_CRAFTING_SALVAGE_RESULT=", "PASS" if passed else "FAIL")
	quit(0 if passed else 1)
