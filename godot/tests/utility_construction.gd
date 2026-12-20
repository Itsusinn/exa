extends "res://tests/crafting_ui.gd"
## EXA_UTILITY_RUN selects a fresh, hash-checked copy of utility_start.
## Preloaded raw materials, no harvesting. Ends before loading fuel or operating machinery.
const Journey = preload("res://tests/utility_journey.gd")
const Kind = preload("res://src/industry_models.gd").Kind
const WOOD := "exa:wood"
const STONE := "exa:stone"
const IRON := "exa:iron_ore"
const COPPER := "exa:copper_ore"
const BOX := "exa:furniture/toolbox"
const COAL := "exa:coal_ore"
const PLANK := "exa:plank"
const HAMMER := "exa:craft/stone_hammer"
const SCRAP := "exa:craft/scrap"
const TANK := "exa:tank"
const PIPE := "exa:pipe"
const VALVE := "exa:valve"
const PUMP := "exa:pump"
const CABLE := "exa:utility/cable"
const GENERATOR := "exa:utility/generator"
const INTAKE := "exa:utility/intake"
const PURIFIER := "exa:utility/purifier"
const RAW := {WOOD:4, STONE:4, IRON:12, COPPER:4, BOX:1, COAL:1}
const HOTBAR := [INTAKE, HAMMER, GENERATOR, TANK, PIPE, VALVE, CABLE, PUMP, PURIFIER]
# Recipe, effective duration in ticks, hammer wear, net inventory change.
const BOARD := ["plank_from_oak_log", 60, 0, {WOOD:-1, PLANK:4}]
const VESSEL := ["utility_tank", 180, 3, {IRON:-2, PLANK:-4, TANK:1}]
const WIRE := ["utility_cable", 81, 1, {COPPER:-1, CABLE:12}]
const JOBS := [
	BOARD, BOARD, BOARD,
	["craft_stone_hammer", 120, 0, {STONE:-2, PLANK:-1, HAMMER:1}],
	["dismantle_toolbox", 90, 2, {BOX:-1, PLANK:2, SCRAP:2}],
	VESSEL, VESSEL,
	["utility_pipe", 120, 2, {IRON:-2, PIPE:8}],
	["utility_valve", 81, 2, {IRON:-1, PLANK:-1, VALVE:1}],
	WIRE, WIRE,
	["utility_pump", 162, 3, {IRON:-1, COPPER:-1, SCRAP:-1, PUMP:1}],
	["utility_generator", 216, 4, {IRON:-2, COPPER:-1, PLANK:-2, SCRAP:-1, GENERATOR:1}],
	["utility_intake", 135, 3, {IRON:-1, PLANK:-2, INTAKE:1}],
	["utility_purifier", 162, 3, {IRON:-1, STONE:-2, PURIFIER:1}],
]
# Kind, X, Z, zero-based hotbar slot, already adjacent cables (-1 for non-powered parts).
const PLAN := [
	[Kind.TANK, 27, 40, 3, -1],
	[Kind.PUMP, 29, 40, 7, 0],
	[Kind.VALVE, 30, 40, 5, -1],
	[Kind.PIPE, 31, 40, 4, -1],
	[Kind.TANK, 32, 40, 3, -1],
	[Kind.WATER_INTAKE, 27, 39, 0, 0],
	[Kind.CABLE, 29, 39, 6, 0],
	[Kind.WATER_PURIFIER, 32, 39, 8, 0],
	[Kind.CABLE, 27, 38, 6, 0],
	[Kind.CABLE, 28, 38, 6, 1],
	[Kind.CABLE, 29, 38, 6, 2],
	[Kind.CABLE, 30, 38, 6, 1],
	[Kind.CABLE, 31, 38, 6, 1],
	[Kind.CABLE, 32, 38, 6, 1],
	[Kind.GENERATOR, 30, 37, 2, 1],
]
const WATER_HINTS := {
	6: "近区常压罐 #1 · 水源 (26, 47, 39)",
	8: "近区常压罐 #5 · 使用罐内原水",
}
# CableSleeves owns positive cable-to-cable spans plus all adjacent endpoints.
const SPANS := {7:32, 9:34, 10:2, 11:34, 12:18, 13:2, 14:32}
var player: Journey
var expected := RAW.duplicate()
var hammer_id := ""
var durability := 40
var uuid := ""


func setup() -> bool:
	var token := OS.get_environment("EXA_UTILITY_RUN")
	if not check(token.is_valid_int() and token.to_int() > 0 and str(token.to_int()) == token,
			"canonical positive run number"):
		return false
	var base := ProjectSettings.globalize_path("res://../target/r6-f1a-validation").simplify_path()
	folder = base.path_join("run-" + token)
	var save := folder.path_join("survival")
	var dirs := [base, folder, save]
	for suffix in ["chunks", "players", "entities", "industry"]:
		dirs.append(save.path_join("world3d." + suffix))
	for path: String in dirs:
		var parent := DirAccess.open(path.get_base_dir())
		if not check(parent != null and not parent.is_link(path.get_file()) and parent.dir_exists(path.get_file()),
				"local checkpoint directory " + path):
			return false
	for path: String in dirs.slice(2):
		var dir := DirAccess.open(path)
		for file in dir.get_files():
			if not check(not dir.is_link(file), "local file " + file):
				return false
	var account := save.path_join("1.uuid")
	if not check(FileAccess.file_exists(account) and FileAccess.file_exists(save.path_join("world3d.bin"))
			and FileAccess.file_exists(folder.path_join("verified.txt"))
			and FileAccess.get_file_as_string(folder.path_join("verified.txt")).strip_edges() == token
			and DirAccess.make_dir_absolute(folder.path_join("started")) == OK, "verified unused copy"):
		return false
	uuid = FileAccess.get_file_as_string(account).strip_edges()
	OS.set_environment("EXA_IDENTITY_PATH", account)
	OS.set_environment("EXA_SAVE_PATH", save.path_join("world3d.bin"))
	for name in ["SETTINGS", "COLUMN_DESIGN", "CERT"]:
		OS.set_environment("EXA_" + name + "_PATH", folder.path_join(name + ".bin"))
	print("UTILITY_RUN=", folder, " USER=", OS.get_user_data_dir(), " IDENTITY=", uuid)
	return check(uuid.length() == 36, "existing UUID")


func run() -> void:
	render_size = Vector2i(1280, 800)
	if DisplayServer.get_name() != "headless":
		for i in 5:
			await process_frame
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		print("WINDOW=", root.size, " RENDERER=", RenderingServer.get_current_rendering_method())
		if not check(root.unfocusable and OS.get_environment("EXA_AUDIT_PARENT").to_int() > 0
				and root.size == render_size and RenderingServer.get_current_rendering_method() == "forward_plus",
				"hidden parent Forward+"):
			finish()
			return
	if not setup():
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
	player = Journey.new(self)
	await resize(render_size, 0)
	if not await journey():
		failed = true
	if scene.state.local_running or scene.state.connected or scene.state.shutdown_pending:
		await leave()
	scene.queue_free()
	await process_frame
	finish()


func finish() -> void:
	print("GODOT_UTILITY_CONSTRUCTION_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)


func enter(count: int) -> bool:
	if not await login("survival", "1.uuid"):
		return false
	return check(await wait_for(func():
		return scene.state.loaded_sections == 392 and scene.state.equipment_count == count \
			and scene.industry.records.size() == count and (DisplayServer.get_name() == "headless" \
			or (scene.terrain_pending.is_empty() and scene.terrain_uploaded.size() == 392 \
			and scene.environment.sdfgi_enabled)), 60.0)
		and FileAccess.get_file_as_string(OS.get_environment("EXA_IDENTITY_PATH")).strip_edges() == uuid,
		"same identity, terrain and %d devices loaded" % count)


func audit(label: String, revision: int, jobs: int = JOBS.size()) -> bool:
	var state: Dictionary = scene.state
	var totals := {}
	var slots := {}
	for i in state.inventory_slots.size():
		var item: Dictionary = state.inventory_slots[i]
		if item.is_empty():
			continue
		slots[i] = [item.item_id, item.quantity]
		totals[item.item_id] = totals.get(item.item_id, 0) + item.quantity
		if item.item_id == HAMMER:
			if hammer_id.is_empty():
				hammer_id = item.get("instance_id", "")
			if not check(i == 1 and hammer_id.length() == 32 and hammer_id != "0".repeat(32)
					and item.instance_id == hammer_id and item.durability == durability
					and item.durability_max == 40, "same hammer %d/40" % durability):
				return false
	var xp: Array = page.view.skills.map(func(skill): return skill.xp)
	print("LEDGER ", label, " rev=", state.inventory_revision, " slots=", slots,
		" xp=", xp, " tool=", hammer_id, " durability=", durability)
	return check(state.inventory_slots.size() == 36 and totals == expected and state.inventory_revision == revision
		and state.life_generation == 1 and not state.dead and not state.flying and state.hp == 100
		and state.claim_in == 0 and page.view.life_generation == 1 and page.view.profession == ""
		and xp == [mini(jobs, 3) * 2, 0, maxi(0, jobs - 3) * 2]
		and page.view.action_id == 0 and page.view.pending_id == 0, "settled inventory and XP " + label)


# Keep the list and details on the actual GUI input path, including scrolling.
func press(button: Button) -> bool:
	await layout()
	if not check(is_instance_valid(button) and button.is_visible_in_tree() and not button.disabled,
			"visible enabled button"):
		return false
	for area: ScrollContainer in [page.list_scroll, page.detail_scroll]:
		if not area.is_ancestor_of(button):
			continue
		var viewport := area.get_global_rect()
		for scroll in 24:
			var point := button.get_global_rect().get_center()
			if viewport.has_point(point):
				break
			var wheel := InputEventMouseButton.new()
			wheel.position = viewport.get_center()
			wheel.button_index = MOUSE_BUTTON_WHEEL_UP if point.y < viewport.position.y else MOUSE_BUTTON_WHEEL_DOWN
			wheel.pressed = true
			root.push_input(wheel, true)
			wheel.pressed = false
			root.push_input(wheel, true)
			await layout()
		if not check(viewport.has_point(button.get_global_rect().get_center()), "scrolled to " + button.text):
			return false
	mouse(button.get_global_rect().get_center())
	return true


func craft(index: int) -> bool:
	var spec: Array = JOBS[index]
	var recipe: String = "exa:" + spec[0]
	var slot := 13 if index == 4 else -1
	var category := "dismantle" if slot >= 0 else "craft"
	if page.category != category:
		if not await press(page.tabs[category]):
			return false
		await layout()
	if not await press(recipe_button(recipe)):
		return false
	await layout()
	if not check(page.selected.recipe_id == recipe and page.selected.available
			and page.selected.duration_ticks == spec[1] and page.selected.experience == 2, "eligible " + recipe):
		return false
	if slot >= 0:
		if not check(detail_buttons().size() == 1 and page.selected.targets[0].slot == slot,
				"one empty toolbox in slot 13") or not await press(detail_buttons()[0]):
			return false
		if not check(page.target.slot == slot and page.target.item_id == BOX
				and page.target.quantity == 1, "selected toolbox"):
			return false
	if not await press(page.action):
		return false
	if not check(page.start_ticket > 0 and page.action.text.begins_with("开始")
			and page.reason.text.contains("完成时结算")
			and (slot < 0 or page.reason.text.contains("本次只拆 1 件")), "prepared " + recipe):
		return false
	if slot >= 0:
		await layout()
		await capture("toolbox")
	var before: Array = scene.state.inventory_slots.duplicate(true)
	var skills: Array = page.view.skills.duplicate(true)
	var previous: int = page.view.request_id
	if not await press(page.action):
		return false
	var request: int = page.view.pending_id
	if not check(request > previous and await wait_for(func():
		return page.view.action_id == request and page.view.result_id == request \
			and page.view.result_kind == "started" and page.view.result_status == "success" \
			and page.view.recipe_id == recipe and page.view.target_slot == slot \
			and page.view.total_ticks == spec[1] and page.view.ticks_per_second == 30 \
			and page.view.remaining_ticks > 0 and page.view.remaining_ticks < spec[1] \
			and page.progress.visible and page.progress.value > 0, 4.0)
			and scene.state.inventory_revision == index and scene.state.inventory_slots == before
			and page.view.skills == skills, "running before payment " + recipe):
		return false
	if index in [5, 12, 14]:
		await capture(spec[0])
	if not check(await wait_for(func():
		return page.view.result_id == request and page.view.result_kind == "completed" \
			and page.view.result_status == "success" and page.view.pending_id == 0 \
			and page.view.action_id == 0 and scene.state.inventory_revision == index + 1
	), "completed " + recipe):
		return false
	for item in spec[3]:
		expected[item] = expected.get(item, 0) + spec[3][item]
		if expected[item] == 0:
			expected.erase(item)
	durability -= spec[2]
	print("JOB ", index + 1, " request=", request, " recipe=", recipe, " slot=", slot, " ticks=", spec[1])
	return audit(recipe, index + 1, index + 1)


func workshop() -> bool:
	if not audit("raw", 0, 0):
		return false
	for i in RAW.size():
		var item: Dictionary = scene.state.inventory_slots[i + 9]
		if not check(item.get("item_id") == RAW.keys()[i] and item.quantity == RAW.values()[i],
				"original slot %d" % (i + 9)):
			return false
	if not await open_page():
		return false
	for i in JOBS.size():
		if not await craft(i):
			return false
	for i in HOTBAR.size():
		if not check(scene.state.inventory_slots[i].get("item_id") == HOTBAR[i], "hotbar " + HOTBAR[i]):
			return false
	key(KEY_TAB)
	await layout()
	return player.focus()


func preview(id: int, spec: Array, origin: Vector3i) -> bool:
	var ghost: Dictionary = scene.bridge.equipment_preview(scene.yaw, scene.pitch)
	var hit: Dictionary = scene.bridge.block_target(scene.yaw, scene.pitch)
	var hint: VBoxContainer = hud.interaction_hint
	print("CANDIDATE ", id, " hit=", hit, " origin=", ghost.get("origin"), " kind=", ghost.get("kind"),
		" reason=", ghost.get("reason"), " water=", hint.water.text, " power=", hint.power.text)
	if not check(hit.get("position") == origin + Vector3i.DOWN and ghost.get("valid", false)
			and ghost.origin == origin and ghost.kind == spec[0] and ghost.axis == 0
			and ghost == scene.industry.placement and ghost == hud.equipment_placement
			and scene.industry.preview.is_visible_in_tree() and hint.actions.is_visible_in_tree()
			and hint.actions.text.contains("右键建造"), "authorized preview %d" % id):
		return false
	if spec[4] < 0:
		return check(not hint.water.visible and not hint.power.visible, "plain tank/pipe/valve preview")
	var hints: Dictionary = scene.bridge.utility_preview_hints(scene.yaw, scene.pitch)
	return check(hints.get("server_status") == "" and hints.water == WATER_HINTS.get(id, "")
		and hint.water.text == hints.water and hint.water.visible == WATER_HINTS.has(id)
		and hint.power.is_visible_in_tree() and hint.power.text == hints.power
		and hints.power.contains("相邻电缆 %d 段" % spec[4])
		and root.get_visible_rect().encloses(hint.get_global_rect()), "live water/power %d" % id)


func equipment(count: int) -> Dictionary:
	var facts := {}
	for device: Dictionary in scene.bridge.equipment_state():
		var id: int = device.id
		if id < 1 or id > count:
			return {}
		var spec: Array = PLAN[id - 1]
		var node: MeshInstance3D = scene.industry.nodes.get(id)
		if not is_instance_valid(node) or not node.is_visible_in_tree() or node.mesh == null \
				or node.position != Vector3(device.origin) or device.origin != Vector3i(spec[1], 48, spec[2]) \
				or device.kind != spec[0] or device.axis != 0 or not device.empty or device.enabled \
				or device.pump_reversed or not device.contents.is_empty() or device.internal_energy_j != 0.0:
			print("UNEXPECTED ", device)
			return {}
		var row := device.duplicate(true)
		# Runtime readings are derived and may be refreshed during reload.
		row.erase("reading")
		facts[id] = row
	return facts


func build(id: int) -> bool:
	var spec: Array = PLAN[id - 1]
	var origin := Vector3i(spec[1], 48, spec[2])
	var slot: int = spec[3]
	var item: String = HOTBAR[slot]
	if id == 6:
		if not await player.walk(35.5, 43.5) or not await player.walk(35.5, 36.5):
			return false
	if not await player.walk(origin.x + 0.5, origin.z + (3.5 if id <= 5 else -2.5)):
		return false
	if not await player.select(slot):
		return false
	player.aim(Vector3(origin) + Vector3(0.5, 0, 0.5))
	await layout()
	if not preview(id, spec, origin):
		return false
	if id in [2, 6, 8, 11, 15]:
		await capture("preview-%02d" % id)
	var before: Array = scene.state.inventory_slots.duplicate(true)
	if not check(before[slot].get("item_id") == item, "placing " + item):
		return false
	var remaining: int = before[slot].quantity - 1
	before.remove_at(slot)
	var geometry: int = scene.state.equipment_geometry_revision
	player.right_click()
	if not check(await wait_for(func():
		return scene.state.inventory_revision == 15 + id and scene.state.equipment_count == id \
			and scene.state.equipment_geometry_revision > geometry and scene.industry.records.has(id)
	) and scene.state.container_error.is_empty()
			and equipment(id).size() == id, "one item spent for one real device %d" % id):
		return false
	var after: Array = scene.state.inventory_slots.duplicate()
	var stack: Dictionary = after.pop_at(slot)
	if not check(after == before and stack.get("quantity", 0) == remaining
			and (stack.is_empty() if remaining == 0 else stack.item_id == item), "selected slot only"):
		return false
	expected[item] -= 1
	if expected[item] == 0:
		expected.erase(item)
	print("BUILT ", id, " ", item, " at ", origin, " feet=", scene.state.body_position)
	if not audit(item, 15 + id):
		return false
	# Allow the six-step edit cooldown after the confirmed placement.
	for step in 7:
		scene._process(1.0 / 30.0)
		await create_timer(1.0 / 30.0).timeout
	return player.grounded()


func station(facts: Dictionary) -> bool:
	if not check(facts.size() == 15 and facts[3].opening == 1.0 and not facts[2].pump_reversed
			and facts[15].utility == {"fuel_mj":0} and facts[8].utility == {"drinking_water":0}
			and facts[1].diameter == 2 and facts[1].height == 3
			and facts[5].diameter == 2 and facts[5].height == 3, "two tanks and idle equipment"):
		return false
	for i in range(1, 5):
		var a: Dictionary = facts[i].ports[1]
		var b: Dictionary = facts[i + 1].ports[0]
		if not check(a.position == Vector3(28 + i, 48.5, 40.5) and a.position == b.position
				and a.normal == Vector3i.RIGHT and b.normal == Vector3i.LEFT, "port pair %d" % i):
			return false
	for id in SPANS:
		var wire: MeshInstance3D = scene.industry.nodes[id].get_node_or_null("CableSleeves")
		if not check(is_instance_valid(wire) and wire.is_visible_in_tree() and wire.mesh != null
				and wire.get_meta("shape").x == SPANS[id], "cable spans %d" % id):
			return false
	return true


func overview(label: String) -> void:
	player.aim(Vector3(30.5, 48.8, 40.0))
	await layout()
	var state: Dictionary = scene.state
	print("STATION ", label, " feet=", state.body_position, " yaw=", scene.yaw, " pitch=", scene.pitch,
		" slot=", state.selected_slot, " water=", state.water, " food=", state.food, " time=", state.elapsed_seconds)
	await capture(label)


func journey() -> bool:
	if not check(scene._scripted_input and not scene._owns_pointer, "virtual input required") or not await enter(0):
		return false
	if not check(scene.state.body_position.distance_to(Vector3(30.5, 48, 43.5)) < 0.01
			and scene.state.items.is_empty() and scene.state.needs_request == 0,
			"raw-only F0 station") or not await workshop():
		return false
	for id in range(1, PLAN.size() + 1):
		if not await build(id):
			return false
		if id == 5:
			await overview("tank-line")
	var facts := equipment(PLAN.size())
	if not station(facts) or not check(expected == {HAMMER:1, PIPE:7, CABLE:17, WOOD:1, COAL:1}
			and durability == 13 and scene.state.inventory_slots[9].item_id == WOOD
			and scene.state.inventory_slots[14].item_id == COAL, "both fuels untouched and spares counted"):
		return false
	await overview("wired")
	if not await player.walk(30.5, 31.75):
		return false
	await overview("front")
	if not await player.walk(34.5, 33.5):
		return false
	await overview("east")
	if not await player.walk(30.5, 34.5):
		return false
	await overview("shutdown")
	var state: Dictionary = scene.state
	var skills: Array = page.view.skills
	var path := OS.get_environment("EXA_SAVE_PATH")
	var hash_before := FileAccess.get_sha256(path)
	if not await leave():
		return false
	if not check(FileAccess.file_exists(path) and FileAccess.get_sha256(path) != hash_before,
			"checkpoint committed") or not await enter(15):
		return false
	var reopened: Dictionary = scene.state
	var restored := equipment(PLAN.size())
	if not check(reopened.generation != state.generation and restored == facts
			and reopened.body_position.distance_to(state.body_position) < 0.01
			and reopened.inventory_slots == state.inventory_slots and reopened.selected_slot == state.selected_slot
			and page.view.skills == skills and reopened.elapsed_seconds >= state.elapsed_seconds,
			"new session, same device facts, position, inventory and progression"):
		return false
	# PlayerData::restore keeps the slots but starts a new connection at revision zero.
	if not station(restored) or not audit("reopened", 0) or not player.focus():
		return false
	await overview("reopened")
	if not await leave():
		return false
	print("STOPPED ", path, " sha256=", FileAccess.get_sha256(path))
	return not failed
