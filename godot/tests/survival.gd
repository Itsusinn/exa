extends SceneTree
var scene: Node3D
var failed := false
var folder := ""

func _initialize() -> void: call_deferred("run")

func check(ok: bool, message: String) -> bool:
	if ok: print("PASS: ",message)
	else:
		failed = true
		push_error(message)
	return ok

func settle(until: Callable, steps := 450) -> bool:
	for i in range(steps):
		scene._process(0.0)
		if until.call(): return true
		await create_timer(0.02).timeout
	return false

func capture(file: String) -> void:
	if DisplayServer.get_name() == "headless": return
	for i in range(6): await process_frame
	await RenderingServer.frame_post_draw
	check(root.get_texture().get_image().save_png(folder.path_join(file)) == OK,"capture "+file)

func leave() -> void:
	scene._leave_game(false)
	check(await settle(func(): return scene.pending_action.is_empty() and not scene.state.local_running),"shutdown drains saves")

func finish() -> void:
	await leave()
	scene.queue_free()
	await process_frame
	print("GODOT_SURVIVAL_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func walk_toward(point: Vector3) -> void:
	var offset: Vector3 = point - scene.state.body_position
	scene.yaw = fposmod(atan2(offset.x,-offset.z),TAU)
	Input.action_press("forward")
	Input.action_press("jump")
	scene._process(1.0/30.0)
	Input.action_release("forward")
	Input.action_release("jump")
	await create_timer(1.0/30.0).timeout

func return_to_bag(where: Vector3) -> bool:
	# Enemies survive the first life and can block the route back. Fight
	# through them with ordinary melee input before sending the pickup.
	for i in range(480):
		if scene.state.dead or not scene.state.ready: return false
		if scene.state.remains.any(func(bag): return bag.reachable): return true
		var nearest := 2.35
		var target: Dictionary = {}
		for actor in scene.state.actors:
			var d: float = actor.position.distance_to(scene.state.body_position)
			if actor.kind == 1 and d < nearest:
				target = actor
				nearest = d
		if target.is_empty():
			await walk_toward(where)
			continue
		var delta: Vector3 = target.position - scene.state.body_position
		scene.yaw = fposmod(atan2(delta.x,-delta.z),TAU)
		scene.pitch = clampf(atan2(delta.y-0.58,Vector2(delta.x,delta.z).length()),-1.45,1.45)
		var strike := InputEventKey.new()
		strike.physical_keycode = KEY_F
		strike.pressed = true
		scene._unhandled_input(strike)
		scene._process(1.0/30.0)
		await create_timer(1.0/30.0).timeout
	return false

func run() -> void:
	folder = ProjectSettings.globalize_path("res://../target/godot-survival-%d-%d" % [OS.get_process_id(),Time.get_ticks_usec()])
	print("SURVIVAL_EVIDENCE=",folder)
	OS.set_environment("EXA_SAVE_PATH",folder.path_join("world3d.bin"))
	OS.set_environment("EXA_IDENTITY_PATH",folder.path_join("client.uuid"))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene.hud.menu.loading_settings = true
	scene._focus_gained()
	scene._singleplayer(true)
	if not check(await settle(func(): return scene.state.ready and scene.state.loaded_sections == 392),"survival world ready"):
		await finish()
		return
	var starter: Dictionary = scene.state.inventory_slots[0]
	check(scene.state.life_generation == 1 and starter.item_id == "exa:crowbar","first generation with starter tool")
	for i in range(300):
		var nearest := INF
		var point := Vector3.ZERO
		for actor in scene.state.actors:
			var d: float = actor.position.distance_to(scene.state.body_position)
			if actor.kind == 1 and d < nearest:
				nearest = d
				point = actor.position
		if nearest < 1.5 or nearest == INF: break
		await walk_toward(point)
	print("ENCOUNTER=",scene.state.body_position)
	var slash := InputEventKey.new()
	slash.keycode = KEY_SLASH
	slash.pressed = true
	scene._input(slash)
	check(scene.hud.chat.has_focus() and scene.hud.survival_notice.visible, "journal retains live survival status")
	scene.hud.chat.text = "unsent"
	if not check(await settle(func(): return scene.state.dead,1600),"enemy damage ends the first life"):
		await finish()
		return
	var where: Vector3 = scene.state.body_position
	check(scene.state.hp == 0 and scene.state.inventory.is_empty() and scene.state.pending == 0,"dead player has no inventory or predictions")
	check(scene.hud.death_screen.visible and not scene.captured and scene.remains_nodes.size() == 1,"death screen releases mouse and leaves a public bag")
	if scene.v6_enabled:
		check(not scene.first_person.visible and scene.action_effects.pending.is_empty() and scene.action_effects.motions.is_empty(),"death clears hand and action effects")
	check(not scene.hud.hotbar.visible and not scene.hud.panel.visible and not scene.hud.communications.visible and not scene.hud.chat.has_focus(),"death hides inventory, hotbar and chat")
	check(not scene.hud.inventory_layer.visible and scene.hud.chat.text.is_empty(), "death clears draft and shared workspace")
	check(not scene.hud.survival_notice.visible and not scene.hud.vitals.visible,"death hides survival readouts")
	var feedback = scene.hud.feedback
	check(not feedback.voice.playing and feedback.fades.is_empty() and feedback.modulate.a == 0.0,
		"death clears transient sounds, slot highlights and low health edges")
	await capture("death.png")
	await leave()
	scene._singleplayer(true)
	if not check(await settle(func(): return scene.state.ready and scene.state.dead),"reopening cannot bypass death"):
		await finish()
		return
	check(scene.state.body_position == where and scene.state.remains.size() == 1,"death position and one bag survive restart")
	scene.hud.successor.pressed.emit()
	scene.hud.successor.pressed.emit()
	if not check(await settle(func(): return not scene.state.dead and scene.state.life_generation == 2),"double confirmation creates one successor"):
		await finish()
		return
	check(scene.captured and not scene.hud.death_screen.visible and scene.state.inventory.size() == 1 and scene.state.inventory[0].instance_id != starter.instance_id,"fresh starter and restored controls")
	check(scene.hud.hurt_until == 0 and not feedback.critical, "successor has no previous injury")
	if scene.v6_enabled:
		check(scene.first_person.visible and scene.first_person._action.is_empty() and scene.action_effects.pending.is_empty(),"successor starts with a fresh hand pose")
	if not check(await return_to_bag(where),"successor reaches the public bag alive"):
		await finish()
		return
	var target := where
	if not scene.state.remains.is_empty(): target = scene.state.remains[0].position
	var aim: Vector3 = target + Vector3.UP * 0.25 - scene.camera.position
	scene.yaw = fposmod(atan2(aim.x,-aim.z),TAU)
	scene.pitch = clampf(atan2(aim.y,Vector2(aim.x,aim.z).length()),-1.45,1.45)
	scene._process(0.0)
	await capture("remains.png")
	var pick := InputEventKey.new()
	pick.physical_keycode = KEY_G
	pick.pressed = true
	scene._unhandled_input(pick)
	scene._process(1.0/30.0)
	check(await settle(func(): return scene.state.remains.is_empty() and scene.state.inventory.count(starter) == 1,120),"G recovers the original instance exactly once")
	await finish()
