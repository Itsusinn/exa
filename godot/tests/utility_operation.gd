extends "res://tests/utility_construction.gd"
## Run the F1a station on a verified, single-use survival copy. Inherit the
## passive Main runner, Journey, startup audit, screenshots and graceful leave.
const DRINK := "exa:drinking_water"
const BATCH := 11
const FULL_FUEL := 1200000000
const MAIN_CABLE := Vector3i(30, 48, 38)
const NORTH := Vector2(30.5, 34.5)
const EAST := Vector2(35.5, 34.5)
const SOUTH := Vector2(35.5, 43.5)
const VALVE_FEET := Vector2(30.5, 43.5)
const TOGGLE := "Actions/Controls/Toggle"
var produced := 0
var timeline: FileAccess
var spare_slots: Array


func setup() -> bool:
	var token := OS.get_environment("EXA_UTILITY_RUN")
	if not check(token.is_valid_int() and token.to_int() > 0 and str(token.to_int()) == token,
			"canonical positive run number"):
		return false
	var target := ProjectSettings.globalize_path("res://../target").simplify_path()
	var base := target.path_join("r6-f1b-validation")
	folder = base.path_join("run-" + token)
	var save := folder.path_join("survival")
	var dirs := [target, base, folder, save]
	for suffix in ["chunks", "players", "entities", "industry"]:
		dirs.append(save.path_join("world3d." + suffix))
	for path: String in dirs:
		var parent := DirAccess.open(path.get_base_dir())
		if not check(parent != null and not parent.is_link(path.get_file()) and parent.dir_exists(path.get_file()),
				"local directory " + path):
			return false
	var run_dir := DirAccess.open(folder)
	if not check(not run_dir.is_link("verified.txt") and not run_dir.is_link("copied.log")
			and FileAccess.get_file_as_string(folder.path_join("verified.txt")).strip_edges() == token
			and not run_dir.dir_exists("started"), "verified unused copy"):
		return false
	var manifest := FileAccess.get_file_as_string(folder.path_join("copied.log")).replace("\\", "/")
	var rows := manifest.replace("\r", "").split("\n", false)
	var files := 0
	for path: String in dirs.slice(3):
		var dir := DirAccess.open(path)
		for file in dir.get_files():
			var full := path.path_join(file)
			if dir.is_link(file):
				return check(false, "linked checkpoint file")
			var input := FileAccess.open(full, FileAccess.READ)
			if not check(input != null and rows.has("%s %d %s" % [
					FileAccess.get_sha256(full).to_upper(), input.get_length(), full]), "verified " + file):
				return false
			input.close()
			files += 1
	var account := save.path_join("1.uuid")
	if not check(files == 12 and rows.size() == files and FileAccess.file_exists(account)
			and FileAccess.file_exists(save.path_join("world3d.bin"))
			and DirAccess.make_dir_absolute(folder.path_join("started")) == OK, "fresh F1a checkpoint"):
		return false
	uuid = FileAccess.get_file_as_string(account).strip_edges()
	OS.set_environment("EXA_IDENTITY_PATH", account)
	OS.set_environment("EXA_SAVE_PATH", save.path_join("world3d.bin"))
	for name in ["SETTINGS", "COLUMN_DESIGN", "CERT"]:
		OS.set_environment("EXA_" + name + "_PATH", folder.path_join(name + ".bin"))
	timeline = FileAccess.open(folder.path_join("started/timeline.jsonl"), FileAccess.WRITE)
	print("UTILITY_RUN=", folder, " USER=", OS.get_user_data_dir(), " IDENTITY=", uuid)
	return check(uuid.length() == 36 and timeline != null, "existing UUID and fresh timeline")


func finish() -> void:
	if timeline != null:
		timeline.close()
	print("GODOT_UTILITY_OPERATION_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)


func device(id: int) -> Dictionary:
	return scene.industry.records[id]


func status(id: int) -> String:
	return device(id).reading.get("status", "")


func fuel() -> int:
	return device(15).utility.fuel_mj


func stock() -> int:
	return device(8).utility.drinking_water


func liters(id: int) -> float:
	var contents: Array = device(id).contents
	if contents.is_empty():
		return 0.0
	if contents.size() != 1 or contents[0].material != "icheme:water":
		return NAN
	# process.rs water mass in kg, density 1 kg/L. Use facts even when
	# the instruments are still starting up or have no valid reading.
	return contents[0].moles * 0.01801528


func facts() -> Dictionary:
	var result := {}
	for row: Dictionary in scene.bridge.equipment_state():
		row.erase("reading")
		result[row.id] = row
	return result


func mark(label: String) -> void:
	var state: Dictionary = scene.state
	var devices := {}
	for id in scene.industry.records:
		var row := device(id)
		devices[id] = row.duplicate()
		for field in ["ports", "pipe_ends", "thermal", "column_design"]:
			devices[id].erase(field)
		devices[id].origin = [row.origin.x, row.origin.y, row.origin.z]
	var event := {
		"label":label, "ms":Time.get_ticks_msec(), "uuid":uuid, "devices":devices,
		"left_l":liters(1), "right_l":liters(5), "fuel_mj":fuel(), "stock":stock(),
		"skills":page.view.skills, "profession":page.view.profession,
		"produced":stock() if produced == 0 else produced,
	}
	for field in ["elapsed_seconds", "generation", "player_id", "life_generation", "hp",
			"body_position", "selected_slot", "inventory_revision", "inventory_slots",
			"equipment_revision", "equipment_geometry_revision", "food", "water", "claim_in",
			"needs_request", "needs_feedback"]:
		event[field] = state[field]
	timeline.store_line(JSON.stringify(event, "", true, true))
	timeline.flush()
	print("STAGE ", label, " t=", state.elapsed_seconds, " liters=", liters(1), "/", liters(5),
		" mJ=", fuel(), " stock=", stock(), " pump=", status(2), " intake=", status(6),
		" purifier=", status(8), " bag=", state.inventory_revision, " water=", state.water)


func stable(label: String) -> bool:
	var before := facts()
	var start: int = scene.state.elapsed_seconds
	var deadline := Time.get_ticks_msec() + 6000
	while Time.get_ticks_msec() < deadline:
		scene._process(1.0 / 30.0)
		if not scene.state.connected or facts() != before:
			mark("unstable-" + label)
			return check(false, "unexpected change during " + label)
		if scene.state.elapsed_seconds >= start + 2:
			mark(label)
			return check(true, "stable through online dispatches " + label)
		await create_timer(0.035).timeout
	return check(false, "world clock stalled during " + label)


func travel(points: Array) -> bool:
	if scene.industry.opened:
		key(KEY_ESCAPE)
	for point: Vector2 in points:
		if not await player.walk(point.x, point.y):
			return false
	return player.focus()


func target_device(id: int) -> bool:
	if not await travel([]):
		return false
	var y := 0.65 if id in [6, 8] else 0.5
	player.aim(Vector3(device(id).origin) + Vector3(0.5, y, 0.5))
	await layout()
	return check(scene.bridge.equipment_target(scene.yaw, scene.pitch).get("id") == id,
		"world hit #%d" % id)


func inspect(id: int) -> bool:
	if not await target_device(id):
		return false
	key(KEY_E)
	await layout()
	return check(scene.industry.opened and scene.industry.selected_id == id and not scene.captured,
		"inspecting #%d" % id)


func action(path: String) -> bool:
	for i in 8:
		await layout()
		var button: Button = scene.industry.utility.get_node_or_null(path)
		if not check(button != null and button.is_visible_in_tree() and not button.disabled, path):
			return false
		var visible: Rect2 = scene.industry.scroll_area.get_global_rect()
		var point := button.get_global_rect().get_center()
		if visible.has_point(point) and root.get_visible_rect().has_point(point):
			mouse(point)
			return true
		key(KEY_PAGEDOWN if point.y > visible.end.y else KEY_PAGEUP)
	return check(false, "unreachable " + path)


func cooldown() -> bool:
	var resume := Time.get_ticks_msec() + 350
	return await wait_for(func(): return Time.get_ticks_msec() >= resume)


func session() -> Array:
	var state: Dictionary = scene.state
	return [state.generation, state.player_id, state.life_generation]


func submit(path: String, confirmed: Callable) -> bool:
	var id: int = scene.industry.selected_id
	var rev: int = device(id).revision
	var previous: int = scene.bridge.utility_status().request_id
	var owner := session()
	if not await action(path):
		return false
	var pending: Dictionary = scene.bridge.utility_status()
	if not check(pending.state == "pending" and pending.id == id and pending.request_id > previous,
			"queued %s #%d" % [path, id]):
		return false
	if not await wait_for(func(): return scene.bridge.utility_status().state != "pending"):
		return false
	var result: Dictionary = scene.bridge.utility_status()
	print("RECEIPT ", owner, " ", result)
	if not check(result.state == "finished" and result.id == id and result.request_id == pending.request_id
			and result.success and session() == owner and scene.industry.feedback.text.contains(result.message),
			"matched personal receipt"):
		return false
	if not check(await wait_for(func(): return device(id).revision > rev and confirmed.call())
			and session() == owner, "confirmed device and bag #%d" % id):
		return false
	return await cooldown()


func toggle(id: int, enabled: bool) -> bool:
	return scene.industry.selected_id == id and device(id).enabled != enabled and await submit(
		TOGGLE, func(): return device(id).enabled == enabled)


func control(id: int, on: bool) -> bool:
	if not await inspect(id):
		return false
	var view = scene.industry
	var button: Button = view.pump_switch if id == 2 else view.valve_buttons[4 if on else 0]
	var rev: int = device(id).revision
	var point := button.get_global_rect().get_center()
	if not check(button.is_visible_in_tree() and not button.disabled and root.get_visible_rect().has_point(point),
			"visible control " + button.text):
		return false
	mouse(point)
	if not check(view.pending_revision == rev and await wait_for(func():
		var d := device(id)
		var correct: bool = d.enabled == on and not d.pump_reversed if id == 2 else d.opening == float(on)
		return view.pending_revision < 0 and d.revision > rev and correct
	), "authoritative setting #%d on=%s" % [id, on]):
		return false
	mark("control-%d-%s" % [id, on])
	return await cooldown()


func load_one(slot: int, dose: int) -> bool:
	var before: Array = scene.state.inventory_slots.duplicate(true)
	var revision: int = scene.state.inventory_revision
	var after := fuel() + dose
	if not await action("Actions/Fuels/Slot%d" % slot):
		return false
	if not check(scene.industry.utility._slot == slot and before[slot].quantity == 1,
			"selected fuel slot %d" % slot):
		return false
	before[slot] = {}
	if not await submit("Actions/Controls/Load", func():
		return scene.state.inventory_revision == revision + 1 and scene.state.inventory_slots == before \
			and fuel() == after
	):
		return false
	mark("load-slot-%d" % slot)
	return true


func start_station() -> bool:
	if not await travel([NORTH]) or not await inspect(15):
		return false
	if not await load_one(9, 240000000) or not await load_one(14, 960000000):
		return false
	if not await toggle(15, true) or not await stable("no-load"):
		return false
	await capture("no-load")
	if not check(fuel() == FULL_FUEL, "no idle burn") or not await toggle(15, false):
		return false
	for id in [6, 8]:
		var x: float = device(id).origin.x + 0.5
		if not await travel([Vector2(x, 34.5), Vector2(x, 36.5)]) or not await inspect(id):
			return false
		if not await toggle(id, true) or not await wait_for(func():
			return status(id).contains("供电不足" if id == 6 else "原水不足")
		):
			return false
		mark("without-power-%d" % id)
		await capture("without-power-%d" % id)
		if not await travel([Vector2(x, 34.5)]):
			return false
	if not await stable("unpowered") or not check(fuel() == FULL_FUEL and liters(1) == 0.0
			and liters(5) == 0.0 and stock() == 0, "no free intake or production"):
		return false
	if not await travel([NORTH]) or not await inspect(15) or not await toggle(15, true):
		return false
	if not check(await wait_for(func(): return liters(1) > 0 and status(6) == "取水中" and fuel() < FULL_FUEL),
			"powered intake"):
		return false
	mark("powered")
	await capture("powered")
	return true


func transfer() -> bool:
	if not await travel([EAST, SOUTH, VALVE_FEET]) or not await control(3, false):
		return false
	if not await travel([Vector2(29.5, 43.5)]) or not await control(2, true):
		return false
	var start := liters(1)
	var energy := fuel()
	if not check(liters(5) == 0 and stock() == 0, "right side still dry"):
		return false
	if not await travel([VALVE_FEET]) or not await inspect(3):
		return false
	var deadline := Time.get_ticks_msec() + 60000
	while liters(1) < maxf(start + 50, 1350):
		if Time.get_ticks_msec() >= deadline or liters(5) != 0 or stock() != 0 or not scene.state.connected:
			return check(false, "closed valve fill failed")
		scene._process(1.0 / 30.0)
		await create_timer(0.035).timeout
	if not check(liters(5) == 0 and stock() == 0 and fuel() < energy and device(3).opening == 0
			and device(2).enabled and status(6) == "取水中"
			and absf(liters(1) - roundf(liters(1) / 10) * 10) < 0.000001,
			"closed valve, intake in 10 L steps beyond pump port"):
		return false
	mark("closed-valve")
	await capture("closed-valve")
	if not await control(3, true) or not await travel([Vector2(29.5, 43.5)]) or not await inspect(2):
		return false
	if not check(await wait_for(func():
		return liters(5) > 1.0 and stock() >= 4 and status(8) == "净水中" \
			and device(2).reading.get("flow_m3_s", 0) > 0
	), "forward flow and right tank supplies purifier"):
		return false
	mark("pumping")
	await layout()
	await capture("pumping")
	return await travel([VALVE_FEET, Vector2(30.5, 41.5)])


func stopped_loads() -> bool:
	for id in [2, 6, 8]:
		# Walking back to the switch can take longer than the remaining
		# storage capacity. At the cable cut we explicitly require demand.
		if id == 8 and stock() == 64 and not device(15).enabled and status(8).contains("库存已满"):
			continue
		if not status(id).contains("供电不足"):
			return false
	return true


func cable_cycle() -> bool:
	if not await target_device(12):
		return false
	await capture("wire-live")
	var geometry: int = scene.state.equipment_geometry_revision
	if not check(device(12).origin == MAIN_CABLE and stock() < 64 and liters(5) > 1 and status(8) == "净水中",
			"live demand at cut"):
		return false
	mouse(root.get_visible_rect().get_center())
	if not check(await wait_for(func():
		return scene.state.inventory_revision == 3 and scene.state.equipment_geometry_revision > geometry \
			and scene.state.equipment_count == 14 and not scene.industry.records.has(12) \
			and count_item(CABLE) == 18 and scene.state.inventory_slots[6].get("quantity") == 18 \
			and stopped_loads()
	), "returned cable, all three loads lack power"):
		return false
	mark("wire-cut")
	await capture("wire-cut")
	var shutdown := facts()
	var lost := stock()
	var energy := fuel()
	var raw := liters(1) + liters(5)
	if not await travel([VALVE_FEET, Vector2(29.5, 43.5)]) or not await inspect(2):
		return false
	if not await stable("outage") or not check(facts() == shutdown and lost < 64 and device(15).enabled
			and device(2).enabled and device(6).enabled and device(8).enabled and liters(5) > 0.5,
			"fuel and both tanks frozen while demanding power"):
		return false
	await capture("outage-pump")
	if not await travel([VALVE_FEET, Vector2(30.5, 41.5)]) or not await player.select(6):
		return false
	player.aim(Vector3(MAIN_CABLE) + Vector3(0.5, 0, 0.5))
	await layout()
	var ghost: Dictionary = scene.bridge.equipment_preview(scene.yaw, scene.pitch)
	if not check(facts() == shutdown and ghost.get("valid", false) and ghost.origin == MAIN_CABLE
			and ghost.kind == Kind.CABLE and ghost == scene.industry.placement
			and scene.industry.preview.is_visible_in_tree(), "only replace missing cable"):
		return false
	await capture("wire-preview")
	geometry = scene.state.equipment_geometry_revision
	player.right_click()
	if not check(await wait_for(func():
		return scene.state.inventory_revision == 4 and scene.state.equipment_geometry_revision > geometry \
			and scene.state.equipment_count == 15 and scene.industry.records.has(16) and count_item(CABLE) == 17
	) and device(16).origin == MAIN_CABLE and device(16).kind == Kind.CABLE and not scene.industry.records.has(12)
			and scene.state.inventory_slots == spare_slots, "new #16 replaces #12 for one cable"):
		return false
	if not check(await wait_for(func():
		return stock() >= lost + 2 and liters(1) + liters(5) > raw and fuel() < energy \
			and status(8) == "净水中" and status(6) == "取水中" and device(2).reading.get("flow_m3_s", 0) > 0
	), "intake, pumping and purified output resume"):
		return false
	mark("restored")
	if not await player.select(2) or not await target_device(16):
		return false
	await capture("wire-restored")
	return true


func stop_generation() -> bool:
	if not await travel([VALVE_FEET, SOUTH, EAST, NORTH]) or not await inspect(15):
		return false
	if not await toggle(15, false) or not await wait_for(stopped_loads):
		return false
	produced = stock()
	# Before any withdrawal all production is still on the machine. Check
	# the visible mass balance without reading the authority's exchange ledger.
	var total_l := liters(1) + liters(5) + 0.5 * produced
	if not check(absf(total_l - roundf(total_l / 10) * 10) < 0.000001
			and produced > BATCH and fuel() > 0 and liters(1) > 0 and liters(5) > 0,
			"retained fuel, raw water and spare servings") or not await stable("generator-off"):
		return false
	await capture("generator-off")
	if not await target_device(15) or not check(not device(15).empty and scene.state.container_error == "",
			"nonempty stopped generator"):
		return false
	var frozen := facts()
	mouse(root.get_visible_rect().get_center())
	if not check(await wait_for(func(): return scene.state.container_error.contains("仍有物料，不能拆除"))
			and scene.state.inventory_revision == 4 and facts() == frozen, "nonempty removal refused"):
		return false
	print("REFUSAL ", scene.state.container_error)
	await capture("protected")
	return await cooldown()


func need(code: Key, message: String, revision: int) -> bool:
	var prior: int = scene.state.needs_request
	var owner := session()
	key(code)
	if not await wait_for(func(): return scene.state.needs_request > prior):
		return false
	print("NEEDS ", owner, " ", scene.state.needs_request, " ", scene.state.needs_feedback)
	if not check(session() == owner and scene.state.needs_feedback.contains(message)
			and await wait_for(func(): return scene.state.inventory_revision == revision),
			"personal needs reply " + message):
		return false
	return await cooldown()


func collect_and_drink() -> bool:
	if not await travel([Vector2(32.5, 34.5), Vector2(32.5, 36.5)]) or not await inspect(8):
		return false
	if not await action("Actions/Batch/One") or not await action("Actions/Batch/Plus10"):
		return false
	if not check(scene.industry.utility._amount == BATCH and stock() == produced and count_item(DRINK) == 0,
			"eleven servings from untouched stock"):
		return false
	await layout()
	await capture("batch")
	if not await submit("Actions/Controls/Collect", func():
		return scene.state.inventory_revision == 5 and count_item(DRINK) == BATCH and stock() == produced - BATCH
	):
		return false
	mark("collected")
	await capture("collected")
	var slot := -1
	for i in 9:
		if scene.state.inventory_slots[i].get("item_id") == DRINK:
			slot = i
	if not check(slot >= 0, "portable water in hotbar") or not await travel([]) or not await player.select(slot):
		return false
	if not await wait_for(func(): return scene.state.water < 9990):
		return false
	var prior: int = scene.state.water
	if not await need(KEY_U, "已使用 饮用水", 6):
		return false
	if not check(scene.state.water > prior and count_item(DRINK) == BATCH - 1 and scene.state.claim_in == 0
			and scene.state.inventory_slots[slot].quantity == BATCH - 1, "one purified serving consumed before K"):
		return false
	mark("U")
	await capture("drank")
	return true


func pond_and_claim() -> bool:
	if not await travel([Vector2(32.5, 34.5), Vector2(25.5, 34.5), Vector2(25.5, 37.5)]):
		return false
	player.aim(Vector3(25.5, 48, 39.5))
	if not check(await wait_for(func():
		return scene.state.water < 9995 and scene.bridge.gather_hint(scene.yaw, scene.pitch) == "饮水"
	), "pond targeted after natural thirst"):
		return false
	var before: Array = scene.state.inventory_slots.duplicate(true)
	var water: int = scene.state.water
	mark("pond")
	await capture("pond")
	if not await need(KEY_H, "已从水面饮水", 6) or not check(scene.state.water > water
			and scene.state.inventory_slots == before and scene.state.near_spawn and scene.state.claim_in == 0,
			"H restored water without changing inventory"):
		return false
	mark("H")
	await capture("direct-drink")
	if not await need(KEY_K, "已领取口粮和饮用水各一份、绷带两件", 7):
		return false
	if not check(scene.state.claim_in > 0 and count_item(DRINK) == BATCH
			and count_item("exa:ration") == 1 and count_item("exa:bandage") == 2,
			"one separate emergency bundle"):
		return false
	mark("K")
	await capture("claim")
	return true


func final_state() -> bool:
	var state: Dictionary = scene.state
	var slots: Array = state.inventory_slots
	var totals := {}
	for cell: Dictionary in slots:
		if not cell.is_empty():
			totals[cell.item_id] = totals.get(cell.item_id, 0) + cell.quantity
	var gear := facts()
	for id in gear:
		var spec: Array = PLAN[(12 if id == 16 else id) - 1]
		var d: Dictionary = gear[id]
		if d.kind != spec[0] or d.origin != Vector3i(spec[1], 48, spec[2]) or d.axis != 0 \
				or d.enabled != (id in [2, 6, 8]) or d.pump_reversed:
			return check(false, "station identity or control #%d" % id)
	return check(gear.size() == 15 and gear.has(16) and not gear.has(12) and device(3).opening == 1.0
		and fuel() > 0 and stock() == produced - BATCH and liters(1) > 0 and liters(5) > 0
		and totals == {HAMMER:1, PIPE:7, CABLE:17, DRINK:BATCH, "exa:ration":1, "exa:bandage":2}
		and slots[1] == spare_slots[1] and slots[1].instance_id == hammer_id and slots[1].durability == 13
		and slots[4] == spare_slots[4] and slots[6] == spare_slots[6] and state.items.is_empty()
		and state.life_generation == 1 and state.hp == 100 and not state.flying and not state.dead
		and page.view.profession == "" and page.view.skills.map(func(skill): return skill.xp) == [6, 0, 24]
		and state.claim_in > 0, "same character, hammer, spares, loads on, generator off")


func restart() -> bool:
	if not await travel([Vector2(25.5, 34.5), Vector2(26.0, 35.0)]):
		return false
	# Face the cable row with no emergency prompt. Select a non-buildable
	# stack to avoid an overlapping placement preview.
	if not await player.select(1):
		return false
	await overview("west")
	if not await travel([Vector2(34.5, 35.0)]):
		return false
	await overview("east")
	if not await travel([NORTH]):
		return false
	await overview("station")
	var frozen := facts()
	var state: Dictionary = scene.state.duplicate(true)
	var path := OS.get_environment("EXA_SAVE_PATH")
	mark("before-restart")
	if not final_state() or not await leave():
		return false
	print("STOPPED ", path, " sha256=", FileAccess.get_sha256(path))
	if not await enter(15) or not await wait_for(stopped_loads):
		return false
	if not check(scene.state.generation != state.generation and facts() == frozen
			and scene.state.inventory_revision == 0 and scene.state.inventory_slots == state.inventory_slots
			and scene.state.selected_slot == state.selected_slot and scene.state.elapsed_seconds >= state.elapsed_seconds
			and scene.state.body_position.distance_to(state.body_position) < 0.01,
			"new session restores identity, position, slots and all device facts"):
		return false
	if not await stable("reopened") or not final_state() or not player.focus():
		return false
	await overview("reopened")
	if not await inspect(15):
		return false
	await capture("reopened-generator")
	if not check(frozen == facts(), "no offline or online progress while off"):
		return false
	mark("final")
	if not await leave():
		return false
	print("STOPPED ", path, " sha256=", FileAccess.get_sha256(path))
	return not failed


func journey() -> bool:
	if not check(scene._scripted_input and not scene._owns_pointer, "virtual input required") or not await enter(15):
		return false
	expected = {HAMMER:1, PIPE:7, CABLE:17, WOOD:1, COAL:1}
	durability = 13
	if not station(equipment(15)) or not audit("F1a", 0):
		return false
	var slots: Array = scene.state.inventory_slots
	if not check(slots[4].get("item_id") == PIPE and slots[6].get("item_id") == CABLE
			and slots[9].get("item_id") == WOOD and slots[14].get("item_id") == COAL
			and scene.state.items.is_empty() and scene.state.needs_request == 0
			and scene.state.body_position.distance_to(Vector3(30.5, 48, 34.5)) < 0.1,
			"F1a starting position and slots"):
		return false
	mark("initial")
	if not await start_station():
		return false
	spare_slots = scene.state.inventory_slots.duplicate(true)
	if not await transfer() or not await cable_cycle() or not await stop_generation():
		return false
	var frozen := [fuel(), liters(1), liters(5)]
	if not await collect_and_drink() or not await pond_and_claim():
		return false
	if not check(frozen == [fuel(), liters(1), liters(5)], "only collected stock changed"):
		return false
	return await restart()
