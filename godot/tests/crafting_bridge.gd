extends SceneTree

const LOGS := {
	"exa:plank_from_oak_log": "exa:wood",
	"exa:plank_from_birch_log": "exa:birch_wood",
	"exa:plank_from_pine_log": "exa:pine_wood",
}
const UTILITIES := {
	"exa:utility_tank": ["exa:tank", "储罐", 1],
	"exa:utility_pipe": ["exa:pipe", "管道", 8],
	"exa:utility_pump": ["exa:pump", "泵", 1],
	"exa:utility_valve": ["exa:valve", "阀门", 1],
	"exa:utility_generator": ["exa:utility/generator", "燃料发电机", 1],
	"exa:utility_cable": ["exa:utility/cable", "电缆", 12],
	"exa:utility_intake": ["exa:utility/intake", "取水机", 1],
	"exa:utility_purifier": ["exa:utility/purifier", "净水器", 1],
}

var failed := false
var scene: Node3D
var bridge: GameBridge
var folder: String
var recipe: String

func check(ok: bool, message: String) -> bool:
	if ok: print("PASS: ", message)
	else:
		failed = true
		push_error(message)
	return ok

func wait_for(predicate: Callable, seconds := 30.0) -> bool:
	var deadline := Time.get_ticks_msec() + int(seconds * 1000)
	while Time.get_ticks_msec() < deadline:
		bridge.advance(1.0 / 30.0, {})
		if predicate.call(): return true
		if bridge.snapshot().local_error: break
		await create_timer(0.035).timeout
	print("WAIT FAILED: ", bridge.snapshot().status, " ", bridge.craft_state())
	return false

func login(mode: String) -> bool:
	var save := folder.path_join(mode + "/world3d.bin")
	var identity := folder.path_join(mode + "/client.uuid")
	OS.set_environment("EXA_SAVE_PATH", save)
	OS.set_environment("EXA_IDENTITY_PATH", identity)
	OS.set_environment("EXA_CERT_PATH", folder.path_join(mode + "/server.cert.der"))
	bridge.set_identity_path(identity)
	bridge.start_singleplayer_mode(save, "CraftBridge", mode == "survival")
	return check(await wait_for(func():
		var snap := bridge.snapshot()
		var state := bridge.craft_state()
		return snap.connected and snap.local_running and snap.ready and state.ready and not state.demo \
			and state.game_mode == mode and (mode != "survival" or (state.available and snap.grounded))),
		"embedded %s authority ready" % mode)

func shutdown(mode: String) -> bool:
	bridge.disconnect_game()
	return check(await wait_for(func():
		var snap := bridge.snapshot()
		return not snap.shutdown_pending and not snap.connected and not snap.local_running \
			and not snap.local_error and FileAccess.file_exists(folder.path_join(mode + "/world3d.bin")), 60.0),
		"%s saved, local server stopped and transport drained" % mode)

func no_choices(rows: Array) -> bool:
	for row in rows:
		if row.available or row.choice_id != 0: return false
		for target in row.targets:
			if target.available or target.choice_id != 0: return false
	return true

func check_unavailable(mode: String) -> void:
	var state := bridge.craft_state()
	var catalog := bridge.craft_catalog()
	check(state.demo == (mode == "demo") and not state.available and state.reason != ""
		and not state.can_choose and not bridge.craft_select_profession(state.catalog_version, 0).queued
		and not catalog.get("ok", true) and catalog.get("reason", "") != ""
		and no_choices(catalog.get("rows", [])) and bridge.craft_state().pending_id == 0
		and state.action_id == 0 and state.skills.is_empty() and state.profession == "",
		"%s denies profession selection and provides no actionable catalog" % mode)

func matches_crowbar(row: Dictionary) -> bool:
	if row.target_item_id != "exa:crowbar" or row.targets.size() != 1: return false
	var target: Dictionary = row.targets[0]
	var slots: Array = bridge.snapshot().inventory_slots
	var slot: int = target.get("slot", -1)
	if slot < 0 or slot >= slots.size(): return false
	var item: Dictionary = slots[slot]
	return item.get("item_id") == "exa:crowbar" and target.item_id == item.item_id \
		and item.get("instance_id", "").length() == 32 and target.instance_id == item.instance_id \
		and item.get("durability", 0) > 0 and target.durability == item.durability \
		and target.durability_max >= target.durability and target.durability_max == item.get("durability_max") \
		and target.quantity == 1 and item.quantity == 1

func check_catalog_pairs() -> bool:
	var catalog := bridge.craft_catalog()
	var rows: Array = catalog.get("rows", [])
	if not check(catalog.get("ok", false) and catalog.recipe_count == 38 and rows.size() == 38
		and rows.filter(func(row): return row.operation_type == "craft").size() == 28,
		"authoritative survival catalog contains exactly 38 recipe rows including 28 crafts"): return false
	var base := "res://../server/assets/recipes/"
	var definitions: Array = JSON.parse_string(FileAccess.get_file_as_string(base + "crafting.json"))
	var practices: Array = JSON.parse_string(FileAccess.get_file_as_string(base + "practice.json"))
	var recipes := {}
	var rules := {}
	for entry in definitions: recipes[entry.id] = entry
	for entry in practices: rules[entry.recipe_id] = entry.rule
	if not check(definitions.size() == 38 and practices.size() == 38 and recipes.size() == 38
		and rules.size() == 38, "unique source recipe and practice IDs"): return false
	var skills := {"carpentry":"木工", "mechanics":"机械", "first_aid":"急救"}
	var parts := 0
	for row in rows:
		var id: String = row.recipe_id
		if not check(recipes.has(id) and rules.has(id), "unique login pair " + id): return false
		var definition: Dictionary = recipes[id]
		var rule: Dictionary = rules[id]
		if not definition.operation.has(row.operation_type) or row.skill != skills[rule.skill] \
				or row.required_level != rule.minimum_level or row.experience != rule.success_experience:
			return check(false, "wrong operation or practice " + id)
		if id.begins_with("exa:vehicle_"):
			parts += 1
			var output: Dictionary = definition.operation.craft.outputs[0].ordinary
			if not check(row.outputs.size() == 1 and row.outputs[0].item_id == output.item_id
				and row.outputs[0].quantity == 1 and not row.outputs[0].new_instance and not row.requires_target
				and row.duration_ticks == rule.base_duration_ticks and row.current_level == 0
				and row.tools.size() == 1 and row.tools[0].item_id == definition.tools[0].item_id
				and row.tools[0].required_wear == definition.tools[0].wear
				and row.materials.size() == definition.materials.size() and row.choice_id == 0
				and not row.available and not row.reason.is_empty(), "unavailable ordinary part " + id): return false
			for i in row.materials.size():
				var expected: Dictionary = definition.materials[i]
				if not check(row.materials[i].item_id == expected.item_id and row.materials[i].required == expected.quantity
					and row.materials[i].have == count_item(expected.item_id), "carried material " + expected.item_id): return false
		recipes.erase(id)
		rules.erase(id)
	return check(parts == 5 and recipes.is_empty() and rules.is_empty(), "38 matching pairs including five parts")

func check_initial_catalog() -> bool:
	if not check_catalog_pairs(): return false
	var catalog := bridge.craft_catalog()
	var rows: Array = catalog.rows
	var found := {}
	for row in rows:
		if not row.recipe_id.begins_with("exa:utility_"): continue
		if not check(UTILITIES.has(row.recipe_id) and not found.has(row.recipe_id)
			and row.operation_type == "craft" and not row.requires_target and row.outputs.size() == 1,
			"unique equipment craft " + row.recipe_id): return false
		var output: Dictionary = row.outputs[0]
		var expected: Array = UTILITIES[row.recipe_id]
		found[row.recipe_id] = true
		check([output.item_id, output.name, output.quantity] == expected and not output.new_instance
			and row.outputs_text == "%s ×%d" % [expected[1], expected[2]] and row.skill == "机械",
			"%s produces %s" % [row.recipe_id, row.outputs_text])
	check(found.size() == UTILITIES.size(), "all eight equipment recipes")
	var targets := rows.filter(func(row): return row.requires_target)
	var dismantles := targets.filter(func(row): return row.operation_type == "dismantle")
	check(targets.size() == 10 and dismantles.size() == 8 and no_choices(dismantles)
		and dismantles.all(func(row): return row.targets.is_empty() and row.reason != ""),
		"eight missing dismantle targets have reasons and no tickets")
	var repairs := targets.filter(func(row): return row.operation_type == "repair")
	check(repairs.size() == 2 and repairs[0].restore in [8, 24] and repairs[1].restore in [8, 24]
		and repairs[0].restore != repairs[1].restore and repairs.all(matches_crowbar),
		"+8 and +24 repairs match carried crowbar slot, instance, quantity and durability")
	var materials := {}
	for row in rows:
		if row.recipe_id in LOGS and row.materials.size() == 1:
			materials[row.recipe_id] = row.materials[0].item_id
	check(materials == LOGS, "three plank recipes use the exact oak, birch and pine log IDs")
	check(not bridge.craft_select_profession(catalog.catalog_version, -1).queued
		and not bridge.craft_select_profession(catalog.catalog_version, 3).queued
		and not bridge.craft_select_profession(catalog.catalog_version, 0.5).queued
		and not bridge.craft_select_profession(0.5, 0).queued,
		"negative, out-of-range and fractional profession inputs are rejected")
	return not failed

func count_item(id: String) -> int:
	var total := 0
	for entry in bridge.snapshot().inventory_slots:
		if entry.get("item_id") == id: total += entry.quantity
	return total

func get_wood() -> bool:
	var deadline := Time.get_ticks_msec() + 30000
	for walk in range(20):
		for p in range(-6, 4):
			var pitch := float(p) * 0.11
			for turn in range(48):
				if Time.get_ticks_msec() >= deadline: return false
				var yaw := TAU * float(turn) / 48.0
				var hit := bridge.block_target(yaw, pitch)
				if hit.get("item_id", "") not in LOGS.values(): continue
				recipe = LOGS.find_key(hit.item_id)
				if count_item(hit.item_id) != 0: return false
				bridge.edit_block(yaw, pitch, false)
				return await wait_for(func(): return count_item(hit.item_id) == 1 and not plank().is_empty(), 8.0)
		var yaw := TAU * float(walk) / 20.0
		for _tick in range(16):
			bridge.advance(1.0 / 30.0, {"forward": 1.0, "yaw": yaw})
			await create_timer(0.04).timeout
	return false

func plank() -> Dictionary:
	for row in bridge.craft_catalog().get("rows", []):
		if row.recipe_id == recipe and row.available and row.choice_id > 0: return row
	return {}

func facts() -> Dictionary:
	var xp := -1
	for skill in bridge.craft_state().get("skills", []):
		if skill.skill == "木工" and skill.selected: xp = skill.xp
	return {"logs": count_item(LOGS[recipe]), "planks": count_item("exa:plank"),
		"revision": bridge.snapshot().inventory_revision, "xp": xp}

func prepare(choice: int) -> int:
	var result := bridge.craft_prepare(choice)
	if not result.get("ok", false) or result.get("queued", true): return 0
	return result.get("start_ticket", 0)

func choose_profession() -> bool:
	var choice: int = plank().get("choice_id", 0)
	check(not bridge.craft_prepare(-1).ok and not bridge.craft_prepare(float(choice)).ok,
		"negative and floating point catalog choices are rejected")
	var ticket := prepare(choice)
	if not check(choice > 0 and ticket > 0 and bridge.craft_state().can_choose,
		"before profession selection %s choice=%d confirmation=%d" % [recipe, choice, ticket]): return false
	var selected := bridge.craft_select_profession(bridge.craft_state().catalog_version, 0)
	if not check(selected.queued and await wait_for(func():
		var state := bridge.craft_state()
		return state.result_id == selected.request_id and state.result_kind == "profession" \
			and state.profession == "木匠" and not state.can_choose and state.pending_id == 0 and facts().xp == 10),
		"authority confirms carpenter with 10 XP"): return false
	# Even an invalid prepare clears the selection. Test start first.
	return check(not bridge.craft_start(ticket).queued and not bridge.craft_prepare(choice).ok
		and bridge.craft_state().pending_id == 0 and plank().get("choice_id", 0) not in [0, choice],
		"profession change revokes both unused confirmation and old choice")

func cancel_craft() -> bool:
	var choice: int = plank().get("choice_id", 0)
	var cleared := prepare(choice)
	bridge.craft_clear_selection()
	if not check(choice > 0 and cleared > 0 and not bridge.craft_start(cleared).queued,
		"fresh choice for same recipe works and explicit clear revokes confirmation"): return false
	var first := prepare(choice)
	var second := prepare(choice)
	if not check(first > 0 and second > 0 and first != second and not bridge.craft_start(first).queued,
		"reselecting revokes the first unconsumed confirmation"): return false
	var before := facts()
	var slots: Array = bridge.snapshot().inventory_slots
	var skills: Array = bridge.craft_state().skills
	var started := bridge.craft_start(second)
	if not check(started.queued and started.request_id > 0 and not bridge.craft_start(second).queued,
		"replacement confirmation queues exactly once"): return false
	var pending := bridge.craft_state()
	var rows: Array = bridge.craft_catalog().get("rows", [])
	if not check(pending.pending_id == started.request_id and pending.cancel_ticket > 0
		and rows.size() == 38 and rows.any(func(row): return not row.targets.is_empty())
		and no_choices(rows) and not bridge.craft_prepare(choice).ok,
		"pending start has cancellation and no usable row or nested ticket"): return false
	var canceled := bridge.craft_cancel(pending.cancel_ticket)
	if not check(canceled.queued and canceled.request_id > started.request_id and await wait_for(func():
		var state := bridge.craft_state()
		return state.result_id == canceled.request_id and state.result_status == "interrupted" \
			and state.pending_id == 0 and state.action_id == 0),
		"immediate cancellation confirmed by authority"): return false
	return check(before.logs == 1 and before.planks == 0 and before.xp == 10 and before.revision > 0
		and facts() == before and slots == bridge.snapshot().inventory_slots and skills == bridge.craft_state().skills
		and not bridge.craft_cancel(pending.cancel_ticket).queued,
		"cancellation cannot repeat and preserves %s" % [before])

func reopen(expected: Dictionary, identity: String) -> bool:
	if not await shutdown("survival") or not await login("survival"): return false
	if not check_catalog_pairs(): return false
	# PlayerData restores carried items but starts a new connection revision.
	var restored := expected.duplicate()
	restored.revision = 0
	var state := bridge.craft_state()
	return check(identity.length() == 36 and identity == FileAccess.get_file_as_string(
		folder.path_join("survival/client.uuid")).strip_edges() and state.profession == "木匠"
		and not state.can_choose and state.pending_id == 0 and state.action_id == 0 and facts() == restored,
		"same identity reopens as carpenter with %s" % [restored])

func reconnect_with_confirmation(identity: String) -> bool:
	var choice: int = plank().get("choice_id", 0)
	var ticket := prepare(choice)
	if not check(choice > 0 and ticket > 0 and bridge.craft_state().pending_id == 0,
		"disconnect with unused choice=%d confirmation=%d" % [choice, ticket]): return false
	if not await reopen(facts(), identity): return false
	var before := facts()
	var fresh: int = plank().get("choice_id", 0)
	return check(fresh > 0 and fresh != choice and not bridge.craft_start(ticket).queued
		and not bridge.craft_prepare(choice).ok and bridge.craft_state().pending_id == 0
		and bridge.craft_state().action_id == 0 and facts() == before,
		"same recipe available after reconnect, old confirmation and choice rejected without changes")

func complete_craft() -> bool:
	var row := plank()
	if not check(not row.is_empty(), "same recipe has a usable choice after stale ticket rejection"):
		return false
	var ticket := prepare(row.get("choice_id", 0))
	var before := facts()
	var slots: Array = bridge.snapshot().inventory_slots
	var skills: Array = bridge.craft_state().skills
	if not check(ticket > 0 and row.duration_ticks == 54 and before.logs == 1
		and before.planks == 0 and before.xp == 10, "fresh carpenter plan for 54 ticks with %s" % [before]):
		return false
	var started := bridge.craft_start(ticket)
	if not check(started.queued and started.request_id > 0, "fresh confirmation queued after reconnect"):
		return false
	var id: int = started.request_id
	var remaining: int = row.duration_ticks + 1
	for sample in range(2):
		if not check(await wait_for(func():
			var state := bridge.craft_state()
			return state.result_kind == "started" and state.result_id == id and state.action_id == id \
				and state.recipe_id == recipe and state.total_ticks == row.duration_ticks \
				and state.remaining_ticks > 0 and state.remaining_ticks < remaining, 8.0),
			"authoritative started progress sample %d" % (sample + 1)): return false
		remaining = bridge.craft_state().remaining_ticks
		if not check(facts() == before and slots == bridge.snapshot().inventory_slots
			and skills == bridge.craft_state().skills, "action=%d %s remaining=%d/%d unchanged %s" % [
			id, recipe, remaining, row.duration_ticks, before]): return false
	if not check(await wait_for(func():
		var state := bridge.craft_state()
		return state.result_kind == "completed" and state.result_id == id and state.pending_id == 0 \
			and state.action_id == 0 and state.remaining_ticks == 0, 12.0),
		"same request completed and action cleared"): return false
	var after := facts()
	return check(after.logs == before.logs - 1 and after.planks == before.planks + 4
		and after.revision == before.revision + 1 and after.xp == 12 and not bridge.craft_start(ticket).queued,
		"single settlement %s -> %s" % [before, after])

func survival() -> bool:
	if not await login("survival") or not check_initial_catalog(): return false
	var identity := FileAccess.get_file_as_string(folder.path_join("survival/client.uuid")).strip_edges()
	if not check(await get_wood(), "real block edit supplies one usable log"): return false
	if not await choose_profession() or not await cancel_craft(): return false
	if not await reconnect_with_confirmation(identity) or not await complete_craft(): return false
	return await reopen(facts(), identity)

func run() -> void:
	var run_id := "%d-%d-%d" % [int(Time.get_unix_time_from_system()), OS.get_process_id(), Time.get_ticks_usec()]
	folder = ProjectSettings.globalize_path("res://../target/r7-e1a-validation/bridge").path_join(run_id)
	print("CRAFTING_RUN=", folder, " USER=", OS.get_user_data_dir())
	if DirAccess.dir_exists_absolute(folder) or DirAccess.make_dir_recursive_absolute(folder) != OK:
		check(false, "cannot create fresh isolated test folder")
		finish()
		return
	OS.set_environment("EXA_SETTINGS_PATH", folder.path_join("settings.cfg"))
	OS.set_environment("EXA_IDENTITY_PATH", folder.path_join("survival/client.uuid"))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	bridge = scene.bridge
	bridge.start_demo()
	check_unavailable("demo")
	check(not bridge.craft_prepare(0.5).ok and not bridge.craft_start(0).queued and not bridge.craft_cancel(0).queued,
		"invalid float, missing confirmation and cancellation are rejected")
	var ok := await survival()
	var released := await shutdown("survival")
	if ok and released:
		if await login("sandbox"): check_unavailable("sandbox")
		await shutdown("sandbox")
	if not ok: failed = true
	scene.queue_free()
	await process_frame
	finish()

func finish() -> void:
	print("GODOT_CRAFTING_BRIDGE_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func _initialize() -> void:
	# Fail closed even if a script error interrupts an awaited test coroutine.
	create_timer(240.0).timeout.connect(func():
		check(false, "crafting bridge test deadline exceeded")
		finish())
	call_deferred("run")
