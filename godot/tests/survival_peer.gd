extends "res://tests/survival.gd"
## Run two separate processes against the rescue-quic checkpoint. No OS input.
func run() -> void:
	var role := OS.get_environment("EXA_RESCUE_ROLE")
	var address := OS.get_environment("EXA_TEST_ADDRESS")
	var cert := OS.get_environment("EXA_CERT_PATH")
	folder = cert.get_base_dir()
	if not role in ["1","2"] or address.is_empty() or not FileAccess.file_exists(cert):
		push_error("Missing isolated peer fixture")
		quit(1)
		return
	OS.set_environment("EXA_IDENTITY_PATH",folder.path_join(role + ".uuid"))
	OS.set_environment("EXA_SETTINGS_PATH",folder.path_join(role + ".cfg"))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.focus_exited.disconnect(scene._focus_lost)
	scene._focus_gained()
	scene._connect_game(address,"Rescue" + role,cert)
	if check(await settle(func(): return scene.state.ready and scene.state.loaded_sections == 392,900),"peer ready"):
		check(not scene._owns_pointer and scene.state.game_mode == "survival","virtual survival controls")
		if role == "1": await owner()
		else: await collector()
	await finish()

func pickup() -> void:
	var event := InputEventKey.new()
	event.pressed = true
	event.physical_keycode = KEY_G
	scene._unhandled_input(event)
	scene._process(1.0 / 30.0)

func owner() -> void:
	var tool: Dictionary = scene.state.inventory_slots[0]
	if not check(await settle(func(): return scene.state.dead,600),"fatal hypothermia"): return
	check(scene.state.death_cause == "失温" and scene.hud.death_screen.visible and not scene.captured,"private cause")
	await capture("owner.png")
	# Wait for the other client to see the real transfer acknowledged.
	if not check(await settle(func(): return FileAccess.file_exists(folder.path_join("partial.ok")),900),"collector acknowledged"): return
	scene.hud.successor.pressed.emit()
	if not check(await settle(func(): return scene.state.life_generation == 2 and scene.captured,300),"successor ready"): return
	check(scene.state.death_cause.is_empty() and scene.state.remains[0].reachable,"death cleared and remainder reachable")
	pickup()
	check(await settle(func(): return scene.state.remains.is_empty() and scene.state.inventory.count(tool) == 1,300),"successor recovers original tool")
	check(scene.state.inventory_slots[1].quantity == 3 and scene.state.inventory_slots[8].quantity == 4,"only remaining quantities recovered")
	await capture("successor.png")

func collector() -> void:
	if not check(await settle(func(): return not scene.state.remains.is_empty(),900),"public bag arrives"): return
	check(scene.state.death_cause.is_empty() and scene.state.hp == 100 and scene.state.remains[0].reachable,"other player stays healthy")
	await capture("collector.png")
	pickup()
	if not check(await settle(func(): return scene.state.inventory_slots[1].quantity == 64,300),"one ration fits"): return
	check(scene.state.remains.size() == 1 and scene.state.remains[0].stacks == 4,"partial bag retained")
	var signal_file := FileAccess.open(folder.path_join("partial.ok"),FileAccess.WRITE)
	signal_file.close()
	check(await settle(func(): return scene.state.remains.is_empty(),900),"successor pickup synchronized")
