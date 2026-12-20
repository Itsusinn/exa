extends "res://tests/utility_ui.gd"
## Run after exa-client's industry test. EXA_SANDBOX_SOURCE names its UUID
## under target/industry-flow-quic. EXA_SANDBOX_RUN names a fresh UUID
## under target/r6-f3-validation containing the isolated user directory.
const UUID_PATTERN := "^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$"
const STAND := Vector3(-0.5, 81, 19)
const KINDS := [Kind.TANK, Kind.PIPE, Kind.PUMP, Kind.VALVE, Kind.PIPE, Kind.TANK]
const X := [-4, -2, -1, 0, 1, 2]
const KIT := {
	"exa:tank":2, "exa:pipe":16, "exa:pump":2, "exa:valve":4, "exa:vessel":4,
	"exa:heat_exchanger":1, "exa:pipe_rack":8, "exa:column":1, "exa:reflux_column":1,
	"exa:condenser":1, "exa:reboiler":1, "exa:tee":2,
}
const EPS := 0.000001
var total := 7000.0
var next_total := NAN
var monitoring := false
var samples := 0


func copy_file(source: String, destination: String) -> bool:
	var hash := FileAccess.get_sha256(source)
	return not hash.is_empty() and DirAccess.copy_absolute(source, destination) == OK \
		and FileAccess.get_sha256(destination) == hash


func prepare() -> bool:
	var token := OS.get_environment("EXA_SANDBOX_SOURCE")
	var run_id := OS.get_environment("EXA_SANDBOX_RUN")
	var uuid := RegEx.create_from_string(UUID_PATTERN)
	if token.length() != 36 or run_id.length() != 36 \
			or uuid.search(token) == null or uuid.search(run_id) == null:
		return false
	var target_dir := ProjectSettings.globalize_path("res://../target").simplify_path()
	var source := target_dir.path_join("industry-flow-quic").path_join(token)
	var run_dir := target_dir.path_join("r6-f3-validation").path_join(run_id)
	for path in [target_dir, source.get_base_dir(), source, run_dir.get_base_dir(), run_dir]:
		var parent := DirAccess.open(path.get_base_dir())
		if parent == null or parent.is_link(path.get_file()) or not DirAccess.dir_exists_absolute(path):
			return false
	if not OS.get_user_data_dir().replace("\\", "/").simplify_path().begins_with(run_dir + "/"):
		return false
	var pointer := target_dir.path_join("industry-flow-fixture-path.txt")
	var manifest := source.path_join("world3d.bin")
	if DirAccess.open(target_dir).is_link(pointer.get_file()) or DirAccess.open(source).is_link("world3d.bin") \
			or not FileAccess.file_exists(pointer) or not FileAccess.file_exists(manifest):
		return false
	var raw := FileAccess.get_file_as_string(pointer).strip_edges().trim_prefix("\\\\?\\")
	if raw.replace("\\", "/").simplify_path() != manifest:
		return false
	# The current v28 fixture has a MessagePack sandbox field immediately
	# after the industrial generation UUID. Confirm again with the live server.
	var bytes := FileAccess.get_file_as_bytes(manifest)
	if bytes.size() < 64 or bytes.slice(0, 8) != "DNG3D001".to_ascii_buffer() \
			or bytes[9] != 28 or bytes.slice(20, 22).hex_encode() != "d924":
		return false
	var generation := bytes.slice(22, 58).get_string_from_ascii()
	var signature := generation.to_ascii_buffer()
	signature.append(0xa7)
	signature.append_array("sandbox".to_ascii_buffer())
	if uuid.search(generation) == null or not bytes.hex_encode().contains(signature.hex_encode()):
		return false
	folder = run_dir.path_join("play")
	shots = folder.path_join("shots")
	if DirAccess.make_dir_absolute(folder) != OK or DirAccess.make_dir_absolute(shots) != OK:
		return false
	var save := folder.path_join("world3d.bin")
	if not copy_file(manifest, save):
		return false
	var archives := DirAccess.get_directories_at(source)
	if archives.size() != 4 or DirAccess.get_files_at(source).size() != 1:
		return false
	for name in ["world3d.chunks", "world3d.entities", "world3d.players", "world3d.industry"]:
		var dest := folder.path_join(name)
		if name not in archives or DirAccess.open(source).is_link(name) \
				or DirAccess.make_dir_absolute(dest) != OK:
			return false
		var dir := DirAccess.open(source.path_join(name))
		if dir == null or not dir.get_directories().is_empty() or not dir.file_exists(generation + ".rkyv"):
			return false
		# This fixture spans four regions around the origin plus the index.
		var prefixes := ["", "r--1--1-", "r--1-0-", "r-0--1-", "r-0-0-"] if name == "world3d.chunks" else [""]
		if dir.get_files().size() != prefixes.size():
			return false
		for prefix in prefixes:
			var file: String = prefix + generation + ".rkyv"
			if not dir.file_exists(file) or dir.is_link(file) \
					or not copy_file(dir.get_current_dir().path_join(file), dest.path_join(file)):
				return false
	print("SOURCE=", manifest, " SAVE=", save, " USER=", OS.get_user_data_dir())
	OS.set_environment("EXA_SAVE_PATH", save)
	for name in ["IDENTITY", "SETTINGS", "CERT", "COLUMN_DESIGN"]:
		OS.set_environment("EXA_" + name + "_PATH", folder.path_join(name + ".bin"))
	return true


func setup() -> bool:
	if not check(prepare(), "fresh verified sandbox copy"):
		return false
	if DisplayServer.get_name() == "headless":
		root.size = dimensions
	else:
		await layout()
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		if not check(root.unfocusable and OS.get_environment("EXA_AUDIT_PARENT").to_int() > 0
				and RenderingServer.get_current_rendering_method() == "forward_plus"
				and root.size == dimensions, "embedded Forward+ 1280x800"):
			return false
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene._auto_activate_controls = false
	root.focus_exited.disconnect(scene._focus_lost)
	scene._focus_gained()
	inspector = scene.industry
	ui = inspector.utility
	process_frame.connect(observe)
	return check(scene._scripted_input and not scene._owns_pointer
		and inspector.v5 == (OS.get_environment("EXA_V5") != "0"), "virtual input V5=%s" % inspector.v5)


func liters(id: int) -> float:
	var contents: Array = device(id).get("contents", [])
	if contents.is_empty():
		return 0.0
	if contents.size() != 1 or contents[0].material != "icheme:water":
		return NAN
	return contents[0].moles * 0.01801528


func flow(id: int) -> float:
	return device(id).get("reading", {}).get("flow_m3_s", NAN) * 1000.0


func circuit() -> bool:
	var state: Dictionary = scene.state
	if not (state.connected and state.ready and state.local_running and state.game_mode == "sandbox"
			and state.loaded_sections == 392 and state.equipment_count == 6 and inspector.records.size() == 6
			and not scene._owns_pointer and not ui.operating and not ui._actions.is_visible_in_tree()
			and not ui._confirm.is_visible_in_tree() and not ui._stock.is_visible_in_tree()):
		return false
	for i in KINDS.size():
		var row := device(i + 1)
		if row.get("kind") != KINDS[i] or row.origin != Vector3i(X[i], 81, 16) \
				or row.axis != 0 or not row.utility.is_empty():
			return false
	return not device(3).pump_reversed and liters(1) >= 0.0 and liters(6) > liters(1) \
		and (absf(liters(1) + liters(6) - total) < EPS or absf(liters(1) + liters(6) - next_total) < EPS) \
		and scene.bridge.utility_status().state == "idle"


func observe() -> void:
	if monitoring and not failed:
		samples += 1
		if not circuit():
			check(false, "lost sandbox, near terrain, legacy circuit or water balance at sample %d" % samples)


func measured() -> bool:
	for id in [1, 6]:
		var volume: float = device(id).get("reading", {}).get("volume_m3", NAN)
		if not is_finite(volume) or absf(volume * 1000.0 - liters(id)) > EPS:
			return false
	return is_finite(flow(3)) and is_finite(flow(4))


func mark(label: String) -> void:
	print("STAGE ", label, " t=", scene.state.elapsed_seconds, " L=", liters(1), "/", liters(6),
		" pump=", device(3).enabled, " valve=", device(4).opening,
		" L/s=", [flow(1), flow(3), flow(4), flow(6)], " samples=", samples)


func focus_world() -> bool:
	if inspector.opened or scene.hud.inventory_open:
		key(KEY_ESCAPE)
	if not scene.captured:
		mouse(root.get_visible_rect().get_center())
	return check(scene.captured and not scene._owns_pointer, "virtual world focus")


func command(line: String, feedback: String, confirmed: Callable) -> bool:
	if not focus_world():
		return false
	# Commands share a 15-tick cooldown. Keep sending aim before issuing a tank command.
	var start: int = scene.state.elapsed_seconds
	if not check(await until(func(): return scene.state.elapsed_seconds >= start + 2), "command ready"):
		return false
	key(KEY_SLASH)
	await layout()
	var hud = scene.hud
	if not check(hud.chat.has_focus() and hud.chat.text == "/", "chat focused"):
		return false
	for character in line:
		var event := InputEventKey.new()
		event.keycode = character.to_upper().unicode_at(0)
		event.physical_keycode = event.keycode
		event.unicode = character.unicode_at(0)
		event.pressed = true
		root.push_input(event, true)
		event.pressed = false
		root.push_input(event, true)
	if not check(hud.chat.text == "/" + line and (feedback.is_empty() or not hud.journal.text.contains(feedback)),
			"typed /" + line):
		return false
	key(KEY_ENTER)
	var success := await until(func():
		return (feedback.is_empty() or hud.journal.text.contains(feedback)) and confirmed.call(), 60)
	if not success:
		print("CHAT ", hud.journal.text)
	elif not feedback.is_empty() and DisplayServer.get_name() != "headless":
		await layout()
		await RenderingServer.frame_post_draw
		var path := shots.path_join(line.get_slice(" ", 1) + ".png")
		check(hud.journal.is_visible_in_tree() and root.get_texture().get_image().save_png(path) == OK,
			"chat receipt " + path)
	return check(success, "server confirmed /%s %s" % [line, feedback]) and focus_world()


func enter(first: bool) -> bool:
	scene._singleplayer(false)
	if not check(await until(func(): return scene.state.ready and scene.state.connected \
			and scene.state.local_running and scene.state.grounded, 60)
			and scene.state.game_mode == "sandbox", "live local sandbox"):
		return false
	if first and not await command("tp -0.5 81 19", "",
			func(): return scene.state.body_position.distance_to(STAND) < 0.05):
		return false
	if not check(await until(func(): return circuit() and measured() and scene.terrain_pending.is_empty() \
			and scene.state.body_position.distance_to(STAND) < 0.05, 60),
			"392 sections, six legacy devices, both tanks measured at station"):
		return false
	monitoring = true
	mark("loaded" if first else "reopened")
	return true


func contents() -> Dictionary:
	var bag := {}
	for cell: Dictionary in scene.state.inventory_slots:
		if not cell.is_empty():
			bag[cell.item_id] = bag.get(cell.item_id, 0) + cell.quantity
	return bag


func target(id: int) -> bool:
	if not focus_world():
		return false
	var center := Vector3(1, 1.5, 1) if id == 1 else Vector3.ONE * 0.5
	aim(Vector3(device(id).origin) + center)
	scene._process(1.0 / 30.0)
	return check(scene.bridge.equipment_target(scene.yaw, scene.pitch).get("id") == id,
		"aim at #%d" % id)


func open_panel(id: int) -> bool:
	if not target(id):
		return false
	key(KEY_E)
	await layout()
	if not check(inspector.opened and inspector.selected_id == id and not scene.captured
			and circuit(), "E opens legacy panel #%d" % id):
		return false
	if id != 3:
		return true
	return check(inspector.pump_controls.is_visible_in_tree()
		and inspector.pump_direction.text.contains("−X") and inspector.details.text.contains("泵向 +X")
		and inspector.arrows[id].global_transform.basis.x.is_equal_approx(Vector3.RIGHT)
		and ui._hints.is_visible_in_tree() and ui._hints.text.contains("测试动力"),
		"+X arrow and sandbox test power, no survival actions")


func supplies() -> bool:
	var expected := contents()
	var rev: int = scene.state.inventory_revision
	for item in KIT:
		expected[item] = expected.get(item, 0) + KIT[item]
	if not await command("industry kit", "已领取工业测试补给", func():
			return scene.state.inventory_revision == rev + 1 and contents() == expected):
		return false
	print("KIT ", contents())
	var right := liters(6)
	for amount in [0, 3000]:
		if not target(1):
			return false
		var before: int = device(1).revision
		var line := "industry drain 1" if amount == 0 else "industry fill 1 3000 293.15"
		var reply := "设备 1 已排空，外部排出已记账" if amount == 0 else "已向设备 1 注入 3000 L 测试水（293.15 K）"
		next_total = right + amount
		if not await command(line, reply, func():
			return device(1).revision > before and absf(liters(1) - amount) < EPS \
				and liters(6) == right and measured()):
			return false
		total = next_total
		next_total = NAN
		mark(line)
		if not check_exchange(amount):
			return false
	if not await open_panel(1):
		return false
	await capture("tank")
	return check(liters(1) < liters(6) and device(1).reading.pressure_pa < device(6).reading.pressure_pa,
		"lower inlet pressure and lower water level")


func check_exchange(amount: int) -> bool:
	if amount == 0:
		return check(device(1).contents.is_empty(), "inlet drained completely")
	return check(absf(device(1).reading.temperature_k - 293.15) < EPS, "fill temperature")


func control(id: int, value: int) -> bool:
	if not await open_panel(id):
		return false
	var button: Button = inspector.pump_switch if id == 3 else inspector.valve_buttons[value]
	var rev: int = device(id).revision
	var point := button.get_global_rect().get_center()
	if not check(button.is_visible_in_tree() and not button.disabled and root.get_visible_rect().has_point(point)
			and (id != 3 or button.text == ("启动泵" if value else "停止泵")), "click " + button.text):
		return false
	mouse(point)
	if not check(inspector.pending_revision == rev and await until(func():
		var row := device(id)
		var matched: bool = row.enabled == bool(value) if id == 3 else row.opening == value * 0.25
		return inspector.pending_revision < 0 and row.revision > rev and matched and circuit()
	), "authoritative edit #%d rev > %d" % [id, rev]):
		return false
	var resume := Time.get_ticks_msec() + 350
	return check(await until(func(): return Time.get_ticks_msec() >= resume), "edit cooldown")


func stopped() -> bool:
	return measured() and flow(1) == 0 and flow(3) == 0 and flow(4) == 0 and flow(6) == 0


func stable(label: String, enabled: bool, opening: float) -> bool:
	if not check(await until(stopped), label + " zero flow"):
		return false
	var left := liters(1)
	var right := liters(6)
	var start: int = scene.state.elapsed_seconds
	var deadline := Time.get_ticks_msec() + 6000
	while Time.get_ticks_msec() < deadline:
		scene._process(1.0 / 30.0)
		if not stopped() or liters(1) != left or liters(6) != right or not circuit() \
				or device(3).enabled != enabled or device(4).opening != opening:
			return check(false, "unexpected transfer or control change " + label)
		if scene.state.elapsed_seconds >= start + 2:
			mark(label)
			return check(true, "both tanks stable " + label)
		await create_timer(0.035).timeout
	return check(false, "world clock stalled " + label)


func pumping(label: String, opening: float) -> bool:
	# Start a fresh volume interval *after* the authoritative control echo.
	var left := liters(1)
	var right := liters(6)
	if not check(await until(func():
		return circuit() and measured() and device(3).enabled and device(4).opening == opening \
			and flow(3) > 0 and absf(flow(3) - flow(4)) < EPS and absf(flow(1) + flow(3)) < EPS \
			and absf(flow(6) - flow(3)) < EPS and left - liters(1) > 1 and liters(6) - right > 1
	), label + " positive +X flow against head, paired volume change"):
		return false
	mark(label)
	var rate := "%+.3f L/s" % flow(3)
	if not check(inspector.details.text.contains(rate)
			and (not inspector.v5 or inspector.dashboard.primary.text.contains(rate)),
			"live panel " + rate):
		return false
	await capture(label)
	return true


func restart() -> bool:
	var before := {}
	for row: Dictionary in scene.bridge.equipment_state():
		row.erase("reading")
		before[row.id] = row
	var bag: Array = scene.state.inventory_slots.duplicate(true)
	var slot: int = scene.state.selected_slot
	var generation: int = scene.state.generation
	var identity := OS.get_environment("EXA_IDENTITY_PATH")
	var uuid := FileAccess.get_file_as_string(identity).strip_edges()
	print("UUID=", uuid, " INVENTORY=", bag)
	monitoring = false
	if not await leave() or not check(before.size() == 6 and inspector.records.is_empty() and inspector.nodes.is_empty()
			and RegEx.create_from_string(UUID_PATTERN).search(uuid) != null, "cleared all devices"):
		return false
	if not await enter(false):
		return false
	var after := {}
	for row: Dictionary in scene.bridge.equipment_state():
		row.erase("reading")
		after[row.id] = row
	return check(after == before and scene.state.generation != generation and scene.state.inventory_slots == bag
		and scene.state.selected_slot == slot and FileAccess.get_file_as_string(identity).strip_edges() == uuid,
		"new session, same six device facts, identity, bag and selection")


func exercise() -> bool:
	if not await enter(true) or not check(liters(1) > 0 and liters(1) < 3000 and liters(6) > 4000,
			"QUIC already pumped uphill, 7000 L"):
		return false
	if not await supplies() or not await stable("before", false, 0.5):
		return false
	if not await control(3, 1) or not await pumping("running", 0.5):
		return false
	if not await control(4, 0) or not await stable("closed", true, 0.0):
		return false
	await capture("closed")
	if not await control(4, 1) or not await pumping("resumed", 0.25):
		return false
	if not await control(3, 0) or not await stable("stopped", false, 0.25):
		return false
	await capture("stopped")
	if not await restart() or not await stable("restored", false, 0.25):
		return false
	if not await control(3, 1) or not await pumping("restarted", 0.25):
		return false
	return await control(3, 0) and await stable("final", false, 0.25)


func run() -> void:
	if not await setup():
		failed = true
		finish()
		return
	if not await exercise():
		failed = true
	monitoring = false
	if scene.state.connected or scene.state.local_running or scene.state.shutdown_pending:
		await leave()
	scene.queue_free()
	await process_frame
	finish()


func finish() -> void:
	print("SANDBOX_CHECKS=", checks, " SAMPLES=", samples)
	print("GODOT_UTILITY_SANDBOX_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
