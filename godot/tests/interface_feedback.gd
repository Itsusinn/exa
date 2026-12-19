extends SceneTree
## Single headless session through the menu, HUD, container, inspection and designer.
var scene
var hud
var fx
var failed := false

func _initialize() -> void:
	run.call_deferred()

func check(ok: bool, message: String) -> void:
	if not ok:
		push_error(message)
		failed = true

func key(code: Key) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.physical_keycode = code
	for down in [true, false]:
		event.pressed = down
		root.push_input(event, true)

func settle(condition: Callable) -> bool:
	for i in 600:
		scene._process(0.0)
		if condition.call(): return true
		await create_timer(0.02).timeout
	return false

func bus_state() -> Array:
	var result := []
	for i in AudioServer.bus_count:
		result.append([AudioServer.get_bus_name(i), AudioServer.get_bus_volume_db(i),
			AudioServer.is_bus_mute(i), AudioServer.get_bus_send(i), AudioServer.get_bus_effect_count(i)])
	return result

func check_menu() -> void:
	var menu = hud.menu
	var probe := AudioServer.bus_count
	AudioServer.add_bus()
	AudioServer.set_bus_name(probe, &"FeedbackProbe")
	var capture := AudioEffectCapture.new()
	capture.buffer_length = 0.5
	AudioServer.add_bus_effect(probe, capture)
	fx.voice.bus = &"FeedbackProbe"
	await create_timer(0.15).timeout
	capture.clear_buffer()
	var before := bus_state()
	key(KEY_ENTER)
	check(menu.page == "singleplayer" and root.gui_get_focus_owner().text == "沙盒世界", "page and focus change immediately")
	check(fx.voice.playing and fx.fades.has(menu.scroll), "page transition")
	var tween: Tween = fx.fades.get(menu.scroll)
	menu.show_page("singleplayer")
	check(fx.fades.get(menu.scroll) == tween, "same page does not restart fade")
	key(KEY_ESCAPE)
	check(menu.page == "home" and fx.fades.size() == 1, "rapid back replaces active transition")
	# Dummy mixes on its own clock. A long frame before the key event can
	# consume a SceneTree timer before a single audio buffer has arrived.
	var deadline := Time.get_ticks_msec() + 240
	while Time.get_ticks_msec() < deadline:
		await process_frame
		if capture.get_frames_available() > 0 and not fx.voice.playing and fx.fades.is_empty():
			break
	var peak := 0.0
	for frame in capture.get_buffer(capture.get_frames_available()):
		peak = maxf(peak, absf(frame.x))
	check(peak > 0.001 and peak < 0.1, "quiet nonzero Dummy output")
	check(fx.fades.is_empty() and menu.scroll.modulate.a == 1.0 and not fx.voice.playing, "finite feedback")
	menu.open_settings()
	menu.ui_sound.button_pressed = false
	check(not fx.voice.playing and fx.fades.has(menu.scroll), "mute independent of motion")
	menu.ui_motion.button_pressed = false
	check(fx.fades.is_empty() and menu.scroll.modulate.a == 1.0, "disable restores opacity")
	var settings := ConfigFile.new()
	check(settings.load(OS.get_environment("EXA_SETTINGS_PATH")) == OK and not settings.get_value("audio","ui_sound")
		and not settings.get_value("interface","motion") and settings.get_value("legacy","keep") == 17, "save retains existing keys")
	key(KEY_ESCAPE)
	check(not fx.voice.playing and fx.fades.is_empty() and menu.page == "home", "disabled effects leave navigation intact")
	var restored := preload("res://src/menu.gd").new()
	root.add_child(restored)
	check(not restored.ui_motion.button_pressed and not restored.ui_sound.button_pressed, "saved toggles reload")
	restored.free()
	menu.ui_sound.button_pressed = true
	menu.ui_motion.button_pressed = true
	check(bus_state() == before, "Master and world bus untouched")
	fx.voice.bus = &"Master"
	AudioServer.remove_bus(probe)
	print("UI_DUMMY_PEAK=", peak)

func check_hud() -> void:
	# Inject read-only snapshots between host ticks, never send a synthetic transfer.
	var state: Dictionary = scene.state.duplicate()
	state.game_mode = "survival"
	state.hp = 100
	state.inventory_slots = state.inventory_slots.duplicate()
	state.inventory_slots[0] = {"item_id":"exa:stone", "name":"石块", "quantity":4, "stack_limit":64}
	hud.update_state(state, true)
	await create_timer(0.18).timeout
	state.hp = 30
	state.inventory_slots = state.inventory_slots.duplicate(true)
	state.inventory_slots[0].quantity += 1
	hud.update_state(state, true)
	check(fx.fades.has(hud.hotbar_slots[0]), "changed stack shares the frame with damage")
	check(fx.voice.playing and fx.voice.stream == fx.hit and is_equal_approx(fx.modulate.a, fx.HIT_ALPHA), "one damage cue")
	var until: int = hud.hurt_until
	await create_timer(0.45).timeout
	hud.update_state(state, true)
	check(is_equal_approx(fx.modulate.a, fx.LOW_ALPHA) and hud.hurt_until == until and not fx.voice.playing, "steady low-health warning without repeat")
	state.hp = 90
	hud.update_state(state, true)
	check(fx.modulate.a == 0.0 and not fx.voice.playing, "recovery clears edges silently")
	state.selected_slot = 1
	hud.update_state(state, true)
	check(fx.fades.has(hud.hotbar_slots[1]) and fx.voice.stream == fx.item, "hotbar change")
	await create_timer(0.2).timeout
	state.inventory_slots = state.inventory_slots.duplicate(true)
	hud.container_target = {"position":Vector3i.ZERO}
	hud.update_state(state, true)
	check(fx.fades.has(hud.interaction_hint) and not fx.voice.playing, "silent hint and equal stacks")
	hud.container_open = true
	state.container = {"revision":1, "position":Vector3i.ZERO, "items":[state.inventory_slots[0]]}
	hud.update_state(state, false)
	check(fx.fades.has(hud.inventory_layer) and hud.panel.visible, "chest opens")
	var slot: Control = hud.panel.chest_slots[0]
	slot.grab_focus()
	key(KEY_SPACE)
	check(hud.panel.selected.get("quantity") == 3 and fx.fades.has(slot), "keyboard split rounds five up to three")
	key(KEY_ESCAPE)
	check(hud.panel.selected.is_empty() and hud.container_open, "cancel selection before closing")
	hud.container_open = false
	hud.update_state(state, true)
	hud.menu.ui_motion.button_pressed = false
	state.hp = 25
	hud.update_state(state, true)
	check(fx.modulate.a == 0 and hud.health_warning.visible, "essential text survives reduced motion")
	hud.menu.ui_motion.button_pressed = true
	state.hp = 20
	hud.update_state(state, true)
	scene._focus_lost()
	check(fx.fades.is_empty() and not fx.voice.playing and fx.modulate.a == 0, "focus loss resets feedback")
	scene._focus_gained()
	state.life_generation += 1
	state.hp = 10
	hud.update_state(state, true)
	check(hud.hurt_until == 0 and not fx.voice.playing and is_equal_approx(fx.modulate.a, fx.LOW_ALPHA), "new life starts at rest")

func check_industry() -> void:
	scene._process(0.0)
	var view = scene.industry
	var valve: Dictionary = scene.bridge.equipment_model_layout({"kind":view.Kind.VALVE,"axis":0})
	valve.id = 31
	valve.reading = {"status":"flowing","flow_m3_s":0.001}
	view.records[valve.id] = valve
	view.show_device(valve)
	check(view.opened and fx.fades.has(view.panel), "device inspection")
	var control = view.PendingChange.Kind.CONTROL
	view._begin_change(false,control,{"opening":0.5})
	check(view.pending_revision < 0 and view.feedback.visible, "failed send does not lock controls")
	view._begin_change(true,control,{"opening":0.5})
	view._resolve_change({"revision":valve.revision+1,"opening":0.75},Time.get_ticks_msec())
	check(view.pending_revision < 0 and view.feedback.visible, "unrelated revision does not acknowledge the requested opening")
	view._begin_change(true,control,{"opening":0.5})
	view._resolve_change(valve,Time.get_ticks_msec()+2100)
	check(view.pending_revision < 0 and view.feedback.visible, "timeout permits manual retry")
	view._begin_change(true,control,{"opening":0.5})
	key(KEY_ESCAPE)
	check(not view.opened and view.pending_revision < 0 and view.panel.modulate.a == 1, "immediate inspection close discards outstanding edit")
	key(KEY_J)
	check(scene.distillation.opened and fx.fades.has(scene.distillation.panel), "designer opens during transition")
	scene.distillation.calculate.pressed.emit()
	check(scene.bridge.distillation_state().pending, "design input never waits for fade")
	scene.distillation.cancel.pressed.emit()
	key(KEY_ESCAPE)
	check(not scene.distillation.opened and not scene.bridge.distillation_state().pending, "cancel and exit")

func run() -> void:
	if DisplayServer.get_name() != "headless" or AudioServer.get_driver_name() != "Dummy":
		push_error("Use --headless --audio-driver Dummy")
		quit(1)
		return
	var folder := ProjectSettings.globalize_path("res://../target/feedback-%d-%d" % [OS.get_process_id(), Time.get_ticks_usec()])
	DirAccess.make_dir_recursive_absolute(folder)
	for suffix in ["SETTINGS","SAVE","IDENTITY","CERT","COLUMN_DESIGN"]:
		OS.set_environment("EXA_" + suffix + "_PATH", folder.path_join(suffix + ".cfg"))
	OS.set_environment("EXA_BIND","127.0.0.1:0")
	var config := ConfigFile.new()
	config.set_value("legacy","keep",17)
	config.save(OS.get_environment("EXA_SETTINGS_PATH"))
	var original := bus_state()
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	scene._focus_gained()
	hud = scene.hud
	fx = hud.feedback
	root.size = Vector2i(800,500)
	await process_frame
	for edge in fx.get_children():
		if edge is TextureRect:
			check(edge.mouse_filter == Control.MOUSE_FILTER_IGNORE and edge.size.x > 0
				and edge.size.x < fx.size.x * 0.1 and edge.size.y == fx.size.y, "passive edge strips")
	await check_menu()
	hud.menu.show_page("singleplayer")
	key(KEY_ENTER)
	if await settle(func(): return scene.state.ready):
		await check_hud()
		check_industry()
		var generation: int = scene.state.generation
		scene._leave_game(false)
		check(await settle(func(): return scene.pending_action.is_empty()), "return to menu")
		scene._singleplayer()
		check(await settle(func(): return scene.state.ready and scene.state.generation != generation), "reconnect")
		check(hud.hurt_until == 0 and not fx.critical and not fx.voice.playing, "no inherited hit or item cue")
	else:
		check(false,"isolated world starts")
	scene._leave_game(false)
	check(await settle(func(): return scene.pending_action.is_empty()), "final shutdown")
	var voice: WeakRef = weakref(fx.voice)
	scene.queue_free()
	await create_timer(0.25).timeout
	check(voice.get_ref() == null and bus_state() == original, "exit releases feedback and buses")
	print("INTERFACE_FEEDBACK=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
