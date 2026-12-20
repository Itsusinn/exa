extends SceneTree
## Run with --script res://tests/crafting_ui.gd. GUI input stays virtual.
const Logs := {
	"exa:wood":"exa:plank_from_oak_log",
	"exa:pine_wood":"exa:plank_from_pine_log",
	"exa:birch_wood":"exa:plank_from_birch_log",
}
const CraftingPanel = preload("res://src/crafting_panel.gd")
# Expected first-login labels, mechanical level, base ticks, hammer wear and material counts.
const PART_ROWS := {
	"exa:vehicle_frame":["车架", 0, 180, 3, {"铁矿石":2, "木板":4}],
	"exa:vehicle_axle":["轮轴", 0, 120, 2, {"铁矿石":2, "木板":1}],
	"exa:vehicle_seat":["驾驶座", 0, 120, 2, {"铁矿石":1, "木板":3}],
	"exa:vehicle_engine":["动力机", 1, 240, 4, {"铁矿石":2, "铜矿石":1, "废金属":2}],
	"exa:vehicle_cargo_box":["货箱", 0, 150, 2, {"铁矿石":1, "木板":4}],
}
const UTILITY_LABELS := {
	"exa:utility_tank":"储罐", "exa:utility_pipe":"管道  ·  铁矿石", "exa:utility_pump":"泵",
	"exa:utility_valve":"阀门", "exa:utility_generator":"燃料发电机",
	"exa:utility_cable":"电缆  ·  铜矿石", "exa:utility_intake":"取水机", "exa:utility_purifier":"净水器",
}

var scene: Node3D
var hud
var page
var folder := ""
var log_id := ""
var failed := false
var render_size := Vector2i.ZERO
var entry_captured := false
var prior_ticket := 0

func _initialize() -> void:
	if DisplayServer.get_name() != "headless": root.unfocusable = true
	create_timer(240.0).timeout.connect(func():
		check(false, "UI test exceeded deadline")
		finish())
	call_deferred("run")

func check(ok: bool, text: String) -> bool:
	if ok: print("PASS: ", text)
	else:
		failed = true
		push_error(text)
	return ok

func wait_for(predicate: Callable, seconds := 15.0) -> bool:
	var deadline := Time.get_ticks_msec() + int(seconds * 1000)
	while Time.get_ticks_msec() < deadline:
		scene._process(1.0 / 30.0)
		if predicate.call(): return true
		if scene.state.local_error: break
		await create_timer(0.035).timeout
	print("WAIT FAILED ", scene.state.status, " ", page.view)
	return false

func layout() -> void:
	for i in 4:
		scene._process(0.0)
		await process_frame

func key(code: Key) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.physical_keycode = code
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)
	scene._process(0.0)

func mouse(point: Vector2) -> void:
	var event := InputEventMouseButton.new()
	event.position = point
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)

func click(button: Button) -> void:
	await layout()
	if not check(is_instance_valid(button) and button.is_visible_in_tree() and not button.disabled,
			"reachable button " + (button.text if is_instance_valid(button) else "<missing>")): return
	for area: ScrollContainer in [page.list_scroll, page.detail_scroll]:
		if area.is_ancestor_of(button): area.ensure_control_visible(button)
	await process_frame
	mouse(button.get_global_rect().get_center())

func capture(stem: String) -> void:
	if DisplayServer.get_name() == "headless": return
	check(root.unfocusable and not scene._owns_pointer, "passive window")
	await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	var file := "%s-%dx%d-%d.png" % [stem, root.size.x, root.size.y, hud.menu.ui_scale.selected]
	check(image.get_size() == render_size and root.size == render_size and image.save_png(folder.path_join(file)) == OK, file)

func login(mode: String, identity := "client.uuid") -> bool:
	var base := folder.path_join(mode)
	OS.set_environment("EXA_SAVE_PATH", base.path_join("world3d.bin"))
	OS.set_environment("EXA_IDENTITY_PATH", base.path_join(identity))
	OS.set_environment("EXA_CERT_PATH", base.path_join("server.cert.der"))
	scene.bridge.set_identity_path(OS.get_environment("EXA_IDENTITY_PATH"))
	scene._singleplayer(mode == "survival")
	return check(await wait_for(func(): return scene.state.ready and scene.state.connected \
		and scene.state.local_running and scene.state.game_mode == mode and scene.state.grounded \
		and (mode == "sandbox" or page.view.get("available", false)), 45.0), "ready " + mode)

func leave() -> bool:
	scene._leave_game(false)
	return check(await wait_for(func(): return not scene.state.local_running and not scene.state.connected \
		and not scene.state.shutdown_pending and not scene.state.local_error and hud.menu.page == "home", 45.0),
		"transport drained and authority stopped")

func open_page() -> bool:
	key(KEY_TAB)
	await layout()
	if not check(hud.craft_button.is_visible_in_tree() and not scene.captured, "bag entry releases pointer"): return false
	if not entry_captured:
		await capture("bag")
		entry_captured = true
	await click(hud.craft_button)
	await layout()
	return check(page.is_visible_in_tree() and not hud.panel.visible and not hud.body_page.visible \
		and not hud.communications.visible and hud.survival_notice.visible and not scene.captured, "exclusive crafting overlay")

func recipe_button(id: String) -> Button:
	for button in page.recipes.get_children():
		if button.get_meta("recipe_id") == id: return button
	return null

func detail_buttons() -> Array:
	return page.details.find_children("*", "Button", true, false)

func inspect_layout(stem: String) -> void:
	await layout()
	var shell: Rect2 = hud.inventory_layer.get_global_rect()
	check(root.get_visible_rect().encloses(shell) and not shell.intersects(hud.survival_notice.get_global_rect()),
		stem + " fits below live HP")
	check(shell.encloses(page.action.get_global_rect()) and not page.action.get_global_rect().intersects(page.columns.get_global_rect()),
		stem + " action remains outside scrolling content")
	await capture(stem)

func resize(dimensions: Vector2i, zoom: int) -> void:
	# The embedded child inherits the size of the hidden Windows host.
	if DisplayServer.get_name() == "headless": root.size = dimensions
	hud.menu.ui_scale.select(zoom)
	hud.menu._apply_ui_scale()
	await layout()
	check(zoom != 3 or is_equal_approx(root.content_scale_factor, 1.25), "requested UI scale")
	print("LAYOUT ",root.size, " viewport=",root.get_visible_rect(), " scale=",root.content_scale_factor)

func check_part_details(id: String) -> bool:
	var spec: Array = PART_ROWS[id]
	var row: Dictionary = page.selected
	var labels: Array = page.details.find_children("*", "Label", true, false).map(func(label): return label.text)
	var skill := "机械 0 级   /   需要 %d 级    ·    %.1f 秒    ·    成功 +2 经验" % [spec[1], spec[2]/30.0]
	if not check(row.outputs.size() == 1 and row.outputs[0].item_id == id.replace("vehicle_", "vehicle/")
		and not row.outputs[0].new_instance and row.outputs[0].quantity == 1 and spec[0] + " ×1" in labels
		and row.duration_ticks == spec[2] and skill in labels and row.materials.size() == spec[4].size()
		and "石锤    磨损 %d 点耐久    未携带" % spec[3] in labels, "output, skill, duration and wear " + id): return false
	for material in spec[4]:
		if not check("%s    0 / %d" % [material, spec[4][material]] in labels, id + " needs " + material): return false
	# Inventory preview (tools, then materials) precedes the skill gate.
	var reason := "缺少耐久足够的工具"
	if not check(page.reason.text == row.reason and row.reason.contains(reason) and page.action.disabled
		and not row.available and row.choice_id == 0 and page.start_ticket == 0, id + " " + row.reason): return false
	var revision: int = scene.state.inventory_revision
	mouse(page.action.get_global_rect().get_center())
	await layout()
	await inspect_layout(id.trim_prefix("exa:"))
	return check(page.start_ticket == 0 and page.view.pending_id == 0 and page.view.action_id == 0
		and scene.state.inventory_revision == revision and page.reason.text == row.reason, "disabled start " + id)

func inspect_utilities_and_parts() -> bool:
	# The previous click focused a plank row. Page through the live list using
	# virtual keys, then hit each visible row without auto-scrolling the button.
	var remaining := UTILITY_LABELS.duplicate()
	for id in PART_ROWS: remaining[id] = PART_ROWS[id][0]
	var initial: int = page.list_scroll.scroll_vertical
	for _step in page.recipes.get_child_count():
		var viewport: Rect2 = page.list_scroll.get_global_rect()
		for button: Button in page.recipes.get_children():
			var id: String = button.get_meta("recipe_id")
			if not remaining.has(id) or not viewport.has_point(button.get_global_rect().get_center()): continue
			mouse(button.get_global_rect().get_center())
			await layout()
			if not check(page.selected.recipe_id == id and button.text == remaining[id],
				"scroll and select %s %s" % [id, button.text]): return false
			if id in PART_ROWS:
				if not await check_part_details(id): return false
				if root.gui_get_focus_owner() != button:
					mouse(button.get_global_rect().get_center())
					await layout()
				remaining.erase(id)
				continue
			var output: Dictionary = page.selected.outputs[0]
			var quantity := 8 if id == "exa:utility_pipe" else (12 if id == "exa:utility_cable" else 1)
			var text := "%s ×%d" % [remaining[id].get_slice("  ·  ", 0), quantity]
			var labels: Array = page.details.find_children("*", "Label", true, false)
			if not check(output.quantity == quantity and page.action.disabled and page.start_ticket == 0
				and labels.any(func(label): return label.text == text), "equipment detail " + text): return false
			remaining.erase(id)
		if remaining.is_empty(): break
		var previous: int = page.list_scroll.scroll_vertical
		key(KEY_PAGEDOWN)
		await layout()
		if page.list_scroll.scroll_vertical <= previous: break
	return check(remaining.is_empty() and page.list_scroll.scroll_vertical > initial,
		"all eight utility and five vehicle crafts reachable by paging, remaining %s" % [remaining.keys()])

func check_craft_count() -> bool:
	return check(page.catalog.recipe_count == 38 and page.catalog.rows.size() == 38
		and page.recipes.get_child_count() == 28 and page.tabs.craft.text == "制作   28",
		"all 38 definitions present and 28 crafts")

func inspect_catalog() -> bool:
	if not await open_page(): return false
	if not check_craft_count(): return false
	var names := {}
	for id in Logs.values(): names[recipe_button(id).text] = true
	await click(recipe_button(Logs["exa:wood"]))
	print("MATERIALS ", names, " ", page.selected.recipe_id, " ", page.reason.text)
	check(names.size() == 3 and page.action.disabled and page.reason.text.contains("不足"), "three species and missing materials")
	var reward := "成功 +%d 经验" % page.selected.experience
	check(page.details.find_children("*", "Label", true, false).any(func(item): return item.text.ends_with(reward)),
		"uncapped real recipe shows catalog reward")
	await inspect_layout("materials")
	if not await inspect_utilities_and_parts(): return false
	var old: Button = page.recipes.get_child(0)
	page.list_scroll.scroll_vertical = 10000
	await layout()
	var scroll: int = page.list_scroll.scroll_vertical
	await layout()
	check(scroll > 0 and page.list_scroll.scroll_vertical == scroll and old == page.recipes.get_child(0),
		"catalog and scroll remain stable")
	await click(page.tabs.dismantle)
	await layout()
	check(page.recipes.get_child_count() == 8 and page.selected.targets.is_empty() and page.action.disabled \
		and page.reason.text.contains("清空"), "all missing furniture with empty-and-retrieve hint")
	await inspect_layout("dismantle")
	await click(page.tabs.repair)
	await layout()
	if not check(page.recipes.get_child_count() == 2 and detail_buttons().size() == 1, "two repairs on one carried crowbar"): return false
	for recipe in page.recipes.get_children():
		await click(recipe)
		await layout()
		await click(detail_buttons()[0])
		if not check(page.target.get("instance_id") == scene.state.inventory_slots[0].instance_id and page.target.quantity == 1 \
			and page.target.durability == 60 and page.action.disabled and page.reason.text.contains("已选") \
			and page.reason.text.contains(page.target.instance_id.right(8)) and page.reason.text.contains(page.target.reason),
			"target slot, UUID, condition and refusal " + recipe.text): return false
	await resize(Vector2i(800,500), 3)
	await inspect_layout("repair")
	key(KEY_PAGEDOWN)
	await layout()
	check(page.detail_scroll.scroll_vertical > 0, "detail scroll reaches tool requirements")
	await capture("tools")
	await click(page.tabs.skills)
	await layout()
	if not check(detail_buttons().size() == 3 and page.view.profession.is_empty() and page.view.skills.size() == 3,
		"three unchosen skills"): return false
	await click(detail_buttons()[0])
	await inspect_layout("profession")
	await click(page.back)
	check(page.profession_index == -1 and page.view.profession.is_empty() and page.view.pending_id == 0, "back declines profession")
	await click(detail_buttons()[1])
	scene._focus_lost()
	await layout()
	check(not page.visible and page.profession_index == -1 and page.view.pending_id == 0, "blur revokes profession confirmation")
	scene._focus_gained()
	if not await open_page(): return false
	await click(detail_buttons()[0])
	await resize(Vector2i(1280,800), 0)
	await inspect_layout("profession")
	var old_profession: Button = page.action
	await click(old_profession)
	if not check(not old_profession.is_inside_tree() and page.view.pending_id > 0, "profession button retired"): return false
	old_profession.pressed.emit()
	if not check(await wait_for(func(): return page.view.result_kind == "profession" and page.view.profession == "木匠"),
			"server selected carpenter"): return false
	check(not page.view.can_choose and detail_buttons().is_empty() and page.view.skills[0].xp == 10, "single profession and 10 XP")
	await inspect_layout("skills")
	key(KEY_C)
	await layout()
	check(hud.panel.visible and not page.visible, "C returns to bag")
	key(KEY_B)
	await layout()
	check(hud.body_page.visible and not hud.craft_button.visible, "body excludes craft")
	key(KEY_B)
	key(KEY_C)
	await layout()
	key(KEY_F6)
	var focus := root.gui_get_focus_owner()
	check(page.visible and focus and hud.inventory_layer.is_ancestor_of(focus), "C then F6 focuses the overlay")
	key(KEY_SLASH)
	await layout()
	check(hud.chat.has_focus() and not page.visible and not hud.craft_button.visible, "chat takes exclusive focus")
	key(KEY_ESCAPE)
	check(not hud.inventory_open and not hud.chat.has_focus() and not scene.captured, "Esc returns to free mouse")
	return not failed

func count_item(id: String) -> int:
	var n := 0
	for item in scene.state.inventory_slots:
		if item.get("item_id", "") == id: n += item.quantity
	return n

func collect_log() -> bool:
	mouse(root.get_visible_rect().get_center())
	if not check(scene.captured and not scene._owns_pointer, "virtual first click"): return false
	var deadline := Time.get_ticks_msec() + 30000
	for walk in 20:
		for p in range(-6, 4):
			scene.pitch = float(p) * 0.11
			for turn in 48:
				if Time.get_ticks_msec() > deadline: return false
				scene.yaw = TAU * float(turn) / 48.0
				var hit: Dictionary = scene.bridge.block_target(scene.yaw, scene.pitch)
				if hit.get("item_id", "") not in Logs: continue
				log_id = hit.item_id
				mouse(root.get_visible_rect().get_center())
				return await wait_for(func(): return count_item(log_id) == 1 and scene.state.grounded)
		scene.yaw = TAU * float(walk) / 20.0
		Input.action_press("forward")
		for tick in 16:
			scene._process(1.0 / 30.0)
			await create_timer(0.04).timeout
		Input.action_release("forward")
	return false

func prepare_log() -> bool:
	if not page.is_visible_in_tree() and not await open_page(): return false
	if page.category != "craft": await click(page.tabs.craft)
	await layout()
	if not check_craft_count(): return false
	await click(recipe_button(Logs[log_id]))
	await layout()
	if not check(page.selected.available and page.selected.recipe_id == Logs[log_id], "available " + log_id): return false
	await click(page.action)
	return check(page.start_ticket > 0 and page.action.text == "开始制作", "prepared using displayed choice")

func invalidated(ticket: int, message: String) -> bool:
	# Negative probe only. Every successful action must use the live GUI button.
	return check(ticket > 0 and page.start_ticket == 0 and not scene.bridge.craft_start(ticket).queued \
		and page.view.pending_id == 0 and count_item(log_id) == 1, message)

func stale_actions() -> bool:
	if not await prepare_log(): return false
	var ticket: int = page.start_ticket
	await click(page.tabs.skills)
	if not invalidated(ticket, "category revokes confirmation"): return false
	if not await prepare_log(): return false
	ticket = page.start_ticket
	await inspect_layout("confirm")
	key(KEY_SLASH)
	await layout()
	if not invalidated(ticket, "chat overlay revokes confirmation"): return false
	key(KEY_ESCAPE)
	if not await prepare_log(): return false
	ticket = page.start_ticket
	key(KEY_ESCAPE)
	if not invalidated(ticket, "close revokes confirmation"): return false
	if not await prepare_log(): return false
	ticket = page.start_ticket
	prior_ticket = ticket
	scene._focus_lost()
	await layout()
	check(not scene.captured and not page.is_visible_in_tree(), "focus loss releases overlay")
	scene._focus_gained()
	if not invalidated(ticket, "focus loss revokes confirmation"): return false
	if not await prepare_log(): return false
	# Exercise the production rejection UI by revoking the ticket just before the click.
	scene.bridge.craft_clear_selection()
	await click(page.action)
	if not check(page.status.text.contains("失效") and page.view.pending_id == 0, "stale confirmation shows bridge rejection"): return false
	if not await prepare_log(): return false
	ticket = page.start_ticket
	if not await leave() or not await login("survival"): return false
	return invalidated(ticket, "same identity cannot reuse prior confirmation") and check(page.status.text.is_empty() \
		and page.selected.is_empty() and not page.visible and page.view.profession == "木匠", "clean UI and persisted profession")

func start_log() -> bool:
	if not await prepare_log(): return false
	var old_start: Button = page.action
	var old_row := recipe_button(Logs[log_id])
	var version: int = page.view.catalog_version
	await click(old_start)
	var request: int = page.view.pending_id
	if not check(request > 0 and page.status.text.contains("等待") and count_item(log_id) == 1, "queued without settlement"): return false
	if not check(not old_start.is_inside_tree() and not old_row.is_inside_tree() and version != page.view.catalog_version, "catalog controls retired"): return false
	old_start.pressed.emit()
	old_row.pressed.emit()
	if not check(page.view.pending_id == request and page.selected.choice_id == 0 and page.start_ticket == 0 \
		and page.status.text.contains("等待") and root.gui_get_focus_owner() == page.tabs.craft, "detached controls cannot rebind or take focus"): return false
	return check(await wait_for(func(): return page.view.action_id == request and page.view.result_kind == "started" \
		and page.progress.visible and page.view.remaining_ticks > 0), "authoritative progress %d" % request)

func work() -> bool:
	if not check(await collect_log(), "world input collected one log"): return false
	if not await stale_actions(): return false
	if not await start_log(): return false
	await inspect_layout("started")
	key(KEY_TAB)
	check(hud.craft_notice.visible and not scene.captured, "world progress and free mouse")
	key(KEY_TAB)
	if not check(hud.bag_notice.visible and hud.bag_notice.text.contains("剩余"), "bag retains live progress"): return false
	key(KEY_C)
	await layout()
	if not check(page.action.text == "取消行动", "cancel accessible after reopening"): return false
	await click(page.action)
	if not check(await wait_for(func(): return page.view.result_kind == "interrupted" and page.view.action_id == 0),
		"authority interrupted"): return false
	check(count_item(log_id) == 1 and count_item("exa:plank") == 0 and page.view.skills[0].xp == 10 \
		and page.status.text.contains("取消"), "cancel preserved material and XP")
	if not await start_log(): return false
	var moving: int = page.view.action_id
	key(KEY_TAB)
	mouse(root.get_visible_rect().get_center())
	Input.action_press("forward")
	scene._process(1.0 / 30.0)
	Input.action_release("forward")
	if not check(await wait_for(func(): return page.view.result_id == moving and page.view.result_kind == "interrupted" \
		and page.view.action_id == 0 and scene.state.grounded and hud.craft_notice.text.contains("移动")),
		"movement interrupted same request outside overlay"): return false
	check(count_item(log_id) == 1 and page.view.skills[0].xp == 10, "movement preserved material and XP")
	await resize(Vector2i(800,500), 3)
	if not await start_log(): return false
	var request: int = page.view.action_id
	var ticks: int = page.view.remaining_ticks
	var button: Button = page.action
	if not check(await wait_for(func(): return page.view.action_id == request and page.view.remaining_ticks < ticks \
		and page.action == button), "progress updates without rebuilding controls"): return false
	await inspect_layout("started")
	key(KEY_TAB)
	await capture("world-progress")
	if not check(await wait_for(func(): return page.view.result_id == request and page.view.result_kind == "completed" \
		and page.view.action_id == 0 and page.view.pending_id == 0), "completion at same request ID"): return false
	await layout()
	await capture("complete")
	return check(hud.craft_notice.visible and hud.craft_notice.text.contains("完成") and count_item(log_id) == 0 \
		and count_item("exa:plank") == 4 and page.view.skills[0].xp == 12, "once-only plank and XP settlement outside overlay")

func excluded(mode: String) -> void:
	key(KEY_TAB)
	key(KEY_C)
	await layout()
	check(hud.panel.visible and not hud.craft_button.visible and not page.visible and page.view.is_empty(), mode + " excludes crafting")
	key(KEY_TAB)

func fresh_identity() -> bool:
	if not await leave() or not await login("survival", "second.uuid"): return false
	var base := folder.path_join("survival")
	var original := FileAccess.get_file_as_string(base.path_join("client.uuid")).strip_edges()
	var second := FileAccess.get_file_as_string(base.path_join("second.uuid")).strip_edges()
	if not check(original.length() == 36 and second.length() == 36 and second != original and prior_ticket > 0 \
		and not scene.bridge.craft_start(prior_ticket).queued and page.view.profession.is_empty() \
		and page.view.can_choose and page.view.pending_id == 0 and page.view.action_id == 0 and page.view.result_id == 0 \
		and page.start_ticket == 0 and page.selected.is_empty() and page.status.text.is_empty() \
		and not hud.bag_notice.visible and not hud.craft_notice.visible, "new identity has no stale ticket, selection or feedback"): return false
	if not await open_page(): return false
	return check(page.category == "craft" and page.view.skills.all(func(skill): return skill.xp == 0), "new identity opens default page with zero XP")

# Display-only fixtures. Mount a separate panel in the same HUD layout. It has
# no bridge, input callback or start ticket. Never call prepare or submit here.
func display_cases() -> bool:
	if render_size == Vector2i(1280,800): await resize(render_size, 0)
	var before: Dictionary = scene.bridge.craft_state()
	var slots: Array = scene.state.inventory_slots
	var sample := CraftingPanel.new()
	sample.view = before.duplicate(true)
	sample.catalog = page.catalog
	sample.columns.custom_minimum_size = page.columns.custom_minimum_size
	for skill in sample.view.skills:
		match skill.skill:
			"木工":
				skill.xp = skill.max_xp - 1
				skill.next_xp = skill.max_xp
				skill.level = skill.max_level - 1
			"机械":
				skill.xp = skill.max_xp
				skill.next_xp = -1
				skill.level = skill.max_level
			"急救":
				# Crossing an intermediate threshold must not cap the reward.
				skill.xp = skill.next_xp - 1
	page.hide()
	page.get_parent().add_child(sample)
	sample.show()
	sample.progress.hide()
	sample.status.hide()
	hud.inventory_title.text = "展示夹具  ·  未提交"
	var cases := {
		"exa:craft_bandage":"成功 +2 经验",
		"exa:dismantle_chest":"成功最多 +1 经验",
		"exa:repair_crowbar_standard":"经验已满",
		"exa:repair_crowbar_small":"经验已满",
	}
	var seen := 0
	for original in page.catalog.rows:
		if not cases.has(original.recipe_id): continue
		seen += 1
		var row: Dictionary = original.duplicate(true)
		for skill in sample.view.skills:
			if skill.skill == row.skill: row.current_level = skill.level
		if row.operation_type == "dismantle":
			row.targets = [{"slot":0, "name":"箱子", "quantity":7, "instance_id":"",
				"available":false, "reason":"仅展示拆解数量。"}]
		elif row.operation_type == "repair":
			row.targets[0].slot = 35
			row.targets[0].durability = 12
			row.targets[0].reason = "仅展示修理目标。"
		sample.category = row.operation_type
		sample._rebuild()
		sample._select(row)
		var expected: String = cases[row.recipe_id]
		var labels := sample.details.find_children("*", "Label", true, false)
		check(labels.any(func(item): return item.text.begins_with(row.skill) and item.text.ends_with(expected) \
			and (not expected.contains("已满") or not item.text.contains("+"))),
			"display fixture %s %s" % [row.recipe_id, expected])
		if not row.requires_target: continue
		sample.target = row.targets[0]
		sample._show_confirmation()
		var text := sample.reason.text
		if row.operation_type == "dismantle":
			var choices := sample.details.find_children("*", "Button", true, false)
			check(choices.size() == 1 and choices[0].text.contains("箱子 ×7") and text.contains("快捷栏 1 的箱子") \
				and text.contains("本次只拆 1 件") and not text.contains("×7"), "display fixture stack of seven, dismantle one")
		else:
			var id: String = row.targets[0].instance_id
			var lines := text.split("\n")
			var mode := "小修" if row.recipe_id.ends_with("_small") else "常修"
			check(lines.size() == 2 and lines[0].contains("背包 27") and lines[0].contains("撬棍") \
				and lines[0].contains("耐久 12/60") and lines[0].ends_with("#" + id.right(8)) and not text.contains(id) \
				and lines[1].begins_with(mode) and lines[1].contains("+%d 耐久" % row.restore) and lines[1].ends_with("完成时结算"),
				"display fixture repair slot, condition, instance and amount")
		for i in 5:
			hud.inventory_layer.reset_size()
			await process_frame
		var shell: Rect2 = hud.inventory_layer.get_global_rect()
		var hint := sample.reason.get_global_rect()
		var back := sample.back.get_global_rect()
		var submit := sample.action.get_global_rect()
		check(root.get_visible_rect().encloses(shell) and not shell.intersects(hud.survival_notice.get_global_rect()) \
			and shell.encloses(hint) and shell.encloses(back) and shell.encloses(submit) \
			and not hint.intersects(back) and not hint.intersects(submit) and not back.intersects(submit) \
			and submit.position.y >= sample.columns.get_global_rect().end.y \
			and sample.reason.get_visible_line_count() == sample.reason.get_line_count() \
			and sample.reason.get_line_count() <= 2, "display fixture footer fits " + row.recipe_id)
		await capture("fixture-" + row.recipe_id.trim_prefix("exa:"))
	sample.hide()
	sample.queue_free()
	page.show()
	await layout()
	return check(seen == cases.size() and before == scene.bridge.craft_state() and slots == scene.state.inventory_slots \
		and page.start_ticket == 0, "display fixtures leave real player unchanged") and not failed

# Fixed test fixtures only. Rust validates the full archive and region references.
static func fixture_uuid(value: String) -> bool:
	return value.length() == 36 and value != "00000000-0000-0000-0000-000000000000" \
		and RegEx.create_from_string("^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$").search(value) != null

static func fixture_generation(path: String, sandbox: bool) -> String:
	var data := FileAccess.get_file_as_bytes(path)
	# v29 array16, size [0,128,0], seed 12345, two empty arrays, str8(36).
	if data.size() < 140 or data.slice(0, 8) != "DNG3D001".to_ascii_buffer() \
			or data.slice(8, 24).hex_encode() != "dc00101d9300cc8000cd30399090d924":
		return ""
	var key := data.slice(24, 60).get_string_from_ascii()
	var reference := data.slice(22, 60)
	if not fixture_uuid(key) or data[60] != 0xc0 \
			or data.slice(61, 99) != reference or data.slice(99, 137) != reference:
		return ""
	# These fixtures fit in four regions around zero. Each column encodes
	# as a pair of fixints. Locate the industry and mode fields in order.
	var pos := 138
	var columns := data[137] - 0x90
	if data[137] == 0xdc:
		columns = data[138] * 256 + data[139]
		pos = 140
	elif columns < 0 or columns > 15:
		return ""
	if columns == 0 or pos + 3 * columns + 47 > data.size() - 43:
		return ""
	for _i in columns:
		if data[pos] != 0x92:
			return ""
		for coord in [data[pos + 1], data[pos + 2]]:
			if coord > 15 and coord < 0xf0:
				return ""
		pos += 3
	if data.slice(pos, pos + 38) != reference:
		return ""
	pos += 38
	var mode := "sandbox" if sandbox else "survival"
	if data[pos] != 0xa0 + mode.length() \
			or data.slice(pos + 1, pos + 1 + mode.length()) != mode.to_ascii_buffer():
		return ""
	# FrontierReference = [generation, [vehicles, residents, scores]].
	# The survival fixture has exactly one registered life.
	var tail := data.size() - 43
	var counts := "93000000" if sandbox else "93000001"
	if data[tail] != 0x92 or data.slice(tail + 1, tail + 39) != reference \
			or data.slice(tail + 39).hex_encode() != counts:
		return ""
	return key

static func fixture_files(save: String, sandbox: bool, expanded: bool) -> PackedStringArray:
	var invalid := PackedStringArray()
	var dir := DirAccess.open(save)
	if dir == null:
		return invalid
	dir.include_hidden = true
	var files := PackedStringArray(["world3d.bin"])
	if not sandbox:
		files.append("1.uuid")
		if expanded:
			files.append_array(PackedStringArray(["1.uuid.lock", "world3d.bin.lock"]))
	var actual := dir.get_files()
	var directories := dir.get_directories()
	if actual.size() != files.size() or directories.size() != 5:
		return invalid
	for name in files:
		if name not in actual or dir.is_link(name):
			return invalid
		if name.ends_with(".lock"):
			var lock := FileAccess.open(save.path_join(name), FileAccess.READ)
			if lock == null or lock.get_length() != 0:
				return invalid
			lock.close()
	if not sandbox and not fixture_uuid(FileAccess.get_file_as_string(save.path_join("1.uuid"))):
		return invalid
	var key := fixture_generation(save.path_join("world3d.bin"), sandbox)
	if key.is_empty():
		return invalid
	var archive := key + ".rkyv"
	for name: String in ["world3d.chunks", "world3d.players", "world3d.entities", "world3d.industry", "world3d.frontier"]:
		if name not in directories or dir.is_link(name):
			return invalid
		var child := DirAccess.open(save.path_join(name))
		if child == null:
			return invalid
		child.include_hidden = true
		var entries := child.get_files()
		if not child.get_directories().is_empty() or archive not in entries:
			return invalid
		var regions := []
		if name == "world3d.chunks":
			regions = ["r--1--1-", "r--1-0-", "r-0--1-", "r-0-0-"] if expanded else ["r-0-0-"]
		for entry: String in entries:
			if child.is_link(entry) or not entry.ends_with(".rkyv"):
				return invalid
			if entry != archive:
				# An unchanged region may predate the index. Match each coordinate once.
				if entry.length() <= archive.length():
					return invalid
				var prefix := entry.left(entry.length() - archive.length())
				var id := entry.trim_prefix(prefix).trim_suffix(".rkyv")
				if prefix not in regions or not fixture_uuid(id):
					return invalid
				regions.erase(prefix)
			var relative: String = name.path_join(entry)
			var input := FileAccess.open(save.path_join(relative), FileAccess.READ)
			if input == null or input.get_length() == 0:
				return invalid
			if name == "world3d.frontier" and input.get_buffer(8) != "DNGFRT01".to_ascii_buffer():
				return invalid
			input.close()
			files.append(relative)
		if not regions.is_empty():
			return invalid
	return files

# Construction and operation inherit this same single-use copy check.
func survival_checkpoint(token: String, location: String, expanded: bool) -> bool:
	if not check(token.is_valid_int() and token.to_int() > 0 and str(token.to_int()) == token,
			"canonical positive run number"): return false
	var target := ProjectSettings.globalize_path("res://../target").simplify_path()
	var base := target.path_join(location)
	folder = base.path_join("run-" + token)
	var save := folder.path_join("survival")
	for path: String in [target, base, folder, save]:
		var parent := DirAccess.open(path.get_base_dir())
		if not check(parent != null and not parent.is_link(path.get_file()) and parent.dir_exists(path.get_file()),
				"local checkpoint " + path): return false
	var run_dir := DirAccess.open(folder)
	if not check(run_dir != null, "open run directory"): return false
	run_dir.include_hidden = true
	if not check(run_dir.get_directories() == PackedStringArray(["survival"])
			and run_dir.get_files() == PackedStringArray(["copied.log", "verified.txt"])
			and not run_dir.is_link("verified.txt") and not run_dir.is_link("copied.log")
			and FileAccess.get_file_as_string(folder.path_join("verified.txt")).strip_edges() == token,
			"verified unused copy"): return false
	var manifest := FileAccess.get_file_as_string(folder.path_join("copied.log")).replace("\\", "/")
	var rows := manifest.replace("\r\n", "\n").trim_suffix("\n").split("\n")
	var files := fixture_files(save, false, expanded)
	if not check(files.size() == (13 if expanded else 8) and rows.size() == files.size(),
			"complete survival checkpoint"): return false
	for file: String in files:
		var full := save.path_join(file)
		var input := FileAccess.open(full, FileAccess.READ)
		var hash := FileAccess.get_sha256(full).to_upper()
		if not check(input != null and hash.length() == 64 and rows.has("%s %d %s" % [
				hash, input.get_length(), full]), "verified " + file): return false
		input.close()
	return check(DirAccess.make_dir_absolute(folder.path_join("started")) == OK, "exclusive start")

# Separate run on a verified copy of utility_start. Only terrain and raw supplies
# are preloaded. Every output, tool change and skill award comes from the server.
func part_checkpoint(token: String) -> bool:
	return survival_checkpoint(token, "r7-e1a-validation", false)

func part_job(recipe: String, ticks: int, axle_number := 0) -> bool:
	var dismantle := recipe == "exa:dismantle_toolbox"
	var category := "dismantle" if dismantle else "craft"
	if page.category != category:
		await click(page.tabs[category])
		await layout()
	await click(recipe_button(recipe))
	await layout()
	if not check(page.selected.recipe_id == recipe and page.selected.available
		and page.selected.duration_ticks == ticks, "eligible %s %d ticks" % [recipe,ticks]): return false
	if dismantle:
		if not check(detail_buttons().size() == 1 and page.selected.targets[0].slot == 13, "one toolbox"): return false
		await click(detail_buttons()[0])
	var before: Array = scene.state.inventory_slots.duplicate(true)
	var revision: int = scene.state.inventory_revision
	var skills: Array = page.view.skills.duplicate(true)
	var previous: int = page.view.request_id
	if axle_number == 2:
		if not check(page.status.visible and page.status.text.contains("轮轴") and page.status.text.contains("完成"),
			"first completion still visible before preparing second axle"): return false
	await click(page.action)
	if not check(page.start_ticket > 0 and page.reason.text.contains("完成时结算")
		and page.reason.text.contains("%.1f 秒" % (ticks/30.0)), "confirmation " + recipe): return false
	if axle_number > 0:
		if not check(page.reason.text.contains("轮轴") and page.action.text == "开始制作"
			and count_item("exa:vehicle/axle") == axle_number-1, "prepare axle %d" % axle_number): return false
		if axle_number == 1:
			scene.bridge.craft_clear_selection()
			await click(page.action)
			if not check(page.status.visible and page.status.text.contains("失效") and page.start_ticket == 0 and page.view.pending_id == 0
				and scene.state.inventory_slots == before and page.view.skills == skills, "revoked axle start"): return false
			await layout()
			await capture("axle-rejected")
			await click(page.action)
			if not check(page.start_ticket > 0 and page.action.text == "开始制作", "retry axle"): return false
		if not check(page.status.text.is_empty() and not page.status.visible
			and page._feedback.is_empty() and page._until == 0, "clean confirmation for axle %d" % axle_number): return false
		await inspect_layout("axle-%d" % axle_number)
		if not check(page.status.text.is_empty() and not page.status.visible, "no stale feedback before axle %d start" % axle_number): return false
	await click(page.action)
	var request: int = page.view.pending_id
	if not check(request > previous and await wait_for(func():
		return page.view.action_id == request and page.view.result_kind == "started" \
			and page.view.recipe_id == recipe and page.view.total_ticks == ticks and page.progress.visible \
			and page.progress.value > 0 and page.view.remaining_ticks > 0, 5.0)
		and scene.state.inventory_revision == revision and scene.state.inventory_slots == before
		and page.view.skills == skills, "running without payment " + recipe): return false
	if axle_number > 0:
		if not check(page.status.text.contains("轮轴") and page.status.text.contains("剩余")
			and not page.status.text.contains("失效"), "axle progress replaces previous feedback"): return false
		await capture("axle-running-%d" % axle_number)
	if not check(await wait_for(func():
		return page.view.result_id == request and page.view.result_kind == "completed" \
			and page.view.result_status == "success" and page.view.pending_id == 0 and page.view.action_id == 0 \
			and scene.state.inventory_revision == revision+1), "single settlement " + recipe): return false
	if axle_number > 0:
		var stacks: Array = scene.state.inventory_slots.filter(func(item): return item.get("item_id") == "exa:vehicle/axle")
		if not check(stacks.size() == 1 and stacks[0].quantity == axle_number and stacks[0].stack_limit == 64
			and not stacks[0].has("instance_id") and count_item("exa:iron_ore") == 10-2*axle_number
			and count_item("exa:plank") == 7-axle_number and scene.state.inventory_slots[1].durability == 37-2*axle_number
			and page.view.skills[2].xp == 4+2*axle_number and page.status.text.contains("轮轴")
			and page.status.visible and page.status.text.contains("完成"), "axle stack %d and payment" % axle_number): return false
		print("AXLE_STACK ", stacks[0].quantity, " iron=", count_item("exa:iron_ore"), " boards=", count_item("exa:plank"),
			" hammer=", scene.state.inventory_slots[1].durability, " mechanics=", page.view.skills[2].xp)
		await capture("axle-complete-%d" % axle_number)
	print("PART_JOB ", recipe, " request=", request, " ticks=", ticks, " revision=", revision+1)
	return true

func part_workshop() -> bool:
	if not await login("survival", "1.uuid") or not await open_page() or not check_craft_count(): return false
	if not check(page.view.profession.is_empty() and page.view.skills.all(func(skill): return skill.xp == 0)
		and count_item("exa:iron_ore") == 12 and count_item("exa:wood") == 4
		and count_item("exa:craft/stone_hammer") == 0, "raw checkpoint, no profession or hammer"): return false
	# A separate fresh copy reaches the engine with enough scrap but only 4 XP.
	if OS.get_environment("EXA_PARTS_GATE") == "1":
		if not await part_job("exa:plank_from_oak_log", 60) or not await part_job("exa:craft_stone_hammer", 120) \
			or not await part_job("exa:dismantle_toolbox", 90): return false
		await click(page.tabs.craft)
		await layout()
		await click(recipe_button("exa:vehicle_engine"))
		await layout()
		await inspect_layout("engine-gate")
		return check(page.selected.recipe_id == "exa:vehicle_engine" and page.view.skills[2].xp == 4
			and page.selected.materials.all(func(item): return item.enough)
			and page.selected.tools[0].instances[0].enough and page.selected.choice_id == 0
			and page.action.disabled and page.start_ticket == 0 and page.view.pending_id == 0
			and page.reason.text.contains("技能等级不足，需要 1 级，当前 0 级"), "engine skill gate with supplies")
	for i in 3:
		if not await part_job("exa:plank_from_oak_log", 60): return false
	if not await part_job("exa:craft_stone_hammer", 120) or not await part_job("exa:vehicle_frame", 180): return false
	for i in [1,2]:
		if not await part_job("exa:vehicle_axle", 120, i): return false
	if not await part_job("exa:vehicle_seat", 120): return false
	await click(recipe_button("exa:vehicle_cargo_box"))
	await layout()
	if not check(page.action.disabled and page.reason.text.contains("随身材料不足")
		and count_item("exa:plank") == 2 and page.view.skills[2].xp == 10, "missing boards despite level 1"): return false
	if not await part_job("exa:dismantle_toolbox", 81) or not await part_job("exa:vehicle_engine", 216) \
		or not await part_job("exa:vehicle_cargo_box", 135): return false
	if not check(scene.state.inventory_slots[1].durability == 23 and page.view.skills[2].xp == 16
		and page.view.skills[0].xp == 6 and count_item("exa:plank") == 0 and count_item("exa:wood") == 1
		and count_item("exa:craft/scrap") == 0 and count_item("exa:furniture/toolbox") == 0
		and count_item("exa:iron_ore") == 2 and count_item("exa:copper_ore") == 3
		and count_item("exa:stone") == 2 and count_item("exa:coal_ore") == 1,
		"materials, hammer and final experience"): return false
	key(KEY_TAB)
	await layout()
	var player := preload("res://tests/utility_journey.gd").new(self)
	for recipe in PART_ROWS:
		var id: String = recipe.replace("vehicle_", "vehicle/")
		var index: int = scene.state.inventory_slots.find_custom(func(item): return item.get("item_id") == id)
		if not check(index in range(9) and count_item(id) == (2 if id.ends_with("/axle") else 1),
				"crafted hotbar stack " + id) or not await player.select(index): return false
		if not check(is_instance_valid(scene.first_person) and await wait_for(func():
			return scene.first_person.visible and scene.first_person._held == id and scene.first_person._switch == 0.0)
			and hud.hotbar_slots[index].selected and hud.held_name.text == PART_ROWS[recipe][0]
			and hud.equipment_placement.is_empty() and scene.state.inventory_slots[index].use_verb.is_empty()
			and scene.state.inventory_slots[index].restore == 0,
			"held supply " + id): return false
		await capture("held-" + id.get_file())
	key(KEY_TAB)
	await layout()
	await capture("parts-bag")
	var slots: Array = scene.state.inventory_slots.duplicate(true)
	if not await leave() or not await login("survival", "1.uuid") or not await open_page(): return false
	return check_craft_count() and check(slots == scene.state.inventory_slots and page.view.skills[2].xp == 16,
		"reconnected with all parts and both axles in one stack")

func run() -> void:
	if DisplayServer.get_name() != "headless":
		for i in 5: await process_frame
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS,true)
		render_size = Vector2i(800,500) if OS.get_environment("EXA_AUDIT_SIZE") == "800x500" else Vector2i(1280,800)
		if not check(root.unfocusable and OS.has_environment("EXA_AUDIT_PARENT") and RenderingServer.get_current_rendering_method() == "forward_plus", "parented Forward+ window"):
			finish()
			return
	var id := "%d-%d-%d" % [int(Time.get_unix_time_from_system()), OS.get_process_id(), Time.get_ticks_usec()]
	folder = ProjectSettings.globalize_path("res://../target/r7-e1a-validation/ui").path_join(id)
	var token := OS.get_environment("EXA_PARTS_RUN")
	if not token.is_empty():
		if not part_checkpoint(token):
			finish()
			return
	elif not check(not DirAccess.dir_exists_absolute(folder) and DirAccess.make_dir_recursive_absolute(folder) == OK, "fresh directory"):
		finish()
		return
	print("CRAFTING_UI_RUN=", folder, " USER=", OS.get_user_data_dir())
	OS.set_environment("EXA_SETTINGS_PATH", folder.path_join("settings.cfg"))
	OS.set_environment("EXA_IDENTITY_PATH", folder.path_join("survival/client.uuid" if token.is_empty() else "survival/1.uuid"))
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
	if not check(scene._scripted_input and not scene._owns_pointer, "virtual input only"):
		scene.queue_free()
		await process_frame
		finish()
		return
	await resize(Vector2i(1280,800), 0)
	if not token.is_empty():
		if not await part_workshop(): failed = true
		if scene.state.local_running or scene.state.connected or scene.state.shutdown_pending:
			await leave()
		scene.queue_free()
		await process_frame
		finish()
		return
	scene._demo()
	await layout()
	await excluded("demo")
	await leave()
	if await login("survival"):
		if not await inspect_catalog() or not await work() or not await fresh_identity() or not await display_cases(): failed = true
	if await leave() and await login("sandbox"):
		await excluded("sandbox")
		await leave()
	scene.queue_free()
	await process_frame
	finish()

func finish() -> void:
	print("GODOT_CRAFTING_UI_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
