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
		if scene.state.remains.any(func(bag): return bag.reachable):
			# A mid-jump snapshot can become unreachable during screenshot capture.
			await settle(func(): return scene.state.grounded and scene.state.pending == 0,60)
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

func press(code: Key) -> void:
	var key := InputEventKey.new()
	key.pressed = true
	key.keycode = code
	key.physical_keycode = code
	scene._input(key)

func click(control: Control) -> void:
	for i in 3: await process_frame
	var event := InputEventMouseButton.new()
	event.position = control.get_global_rect().get_center()
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)

# Use the same first-surface query as the player. The default spawn is on
# the riverbank, next to both water and grass.
func aim_for(action: String) -> bool:
	for pitch in [-1.4, -1.0, -0.8, -0.6]:
		for i in range(16):
			var look := TAU * i / 16.0
			if scene.bridge.gather_hint(look,pitch) == action:
				scene.yaw = look
				scene.pitch = pitch
				scene._process(0.0)
				return scene.state.get("gather_hint","") == action
	return false

func provisions() -> void:
	var slots: Array = scene.state.inventory_slots
	check(slots[1].item_id == "exa:ration" and slots[2].item_id == "exa:drinking_water" and slots[1].quantity == 2 and slots[2].quantity == 2, "newborn provisions")
	check(scene.hud.nutrition.visible and scene.hud.interaction_hint.actions.text.contains("K"), "meters and spawn claim hint")
	press(KEY_K)
	if not check(await settle(func(): return scene.state.claim_in > 0 and scene.state.inventory_slots[2].quantity == 3,120), "K claims emergency pair"): return
	press(KEY_3)
	check(await settle(func(): return scene.state.selected_slot == 2 and scene.state.water < 10000,120), "authoritative thirst and hotbar")
	press(KEY_U)
	check(await settle(func(): return scene.state.inventory_slots[2].quantity == 2 and scene.state.water >= 9998,120), "U drinks one water")
	await capture("water.png")
	press(KEY_TAB)
	check(await settle(func(): return scene.hud.panel.is_visible_in_tree() and scene.state.food < 10000,120), "bag stays live")
	var panel = scene.hud.panel
	await click(panel.player_slots[1])
	scene._process(0.0)
	check(panel.consume.visible and panel.consume.text.contains("食用"), "own stack use button")
	var prior: int = scene.state.needs_request
	press(KEY_U)
	await capture("provisions.png")
	scene._process(0.0)
	check(scene.state.needs_request == prior, "bag blocks world shortcut")
	await click(panel.consume)
	check(await settle(func(): return scene.state.inventory_slots[1].quantity == 2 and scene.state.food >= 9998,120), "eat one from bag")
	press(KEY_TAB)
	scene._process(0.0)
	press(KEY_1)
	await settle(func(): return scene.state.selected_slot == 0,120)
	check(await settle(func(): return scene.state.water < 10000,120), "thirst returns")
	if check(aim_for("饮水"), "natural water target"):
		check(scene.hud.interaction_hint.target.text == "水面", "drinking hint names the first water surface")
		var revision: int = scene.state.inventory_revision
		await capture("river.png")
		press(KEY_H)
		check(await settle(func(): return scene.state.needs_feedback.contains("水面") and scene.state.water >= 9998,120), "H drinks from the river")
		check(scene.state.inventory_revision == revision, "direct drinking preserves the bag")
	check(aim_for("采野果"), "natural foraging target")
	await capture("needs.png")
	press(KEY_H)
	check(await settle(func(): return scene.state.forage_in > 0 and scene.state.inventory_slots[3].get("item_id","") == "exa:berries",120), "H harvests wild berries")
	scene.pitch = -0.1

func short_rest() -> void:
	check(scene.hud.fatigue.text.contains("Z 短休"), "rest shortcut in vitals")
	press(KEY_Z)
	if not check(await settle(func(): return scene.state.rest_id > 0,120), "Z starts rest"): return
	var first: int = scene.state.rest_id
	var remaining: int = scene.state.rest_remaining
	check(scene.hud.fatigue.text.contains("Z 结束"), "active rest and cancel hint")
	await capture("rest.png")
	press(KEY_TAB)
	press(KEY_Z)
	check(await settle(func(): return scene.state.rest_id == first and scene.state.rest_remaining < remaining and scene.hud.survival_notice.text.contains("短休"),120), "rest continues in bag and Z is blocked")
	press(KEY_TAB)
	scene._process(0.0)
	press(KEY_ESCAPE)
	remaining = scene.state.rest_remaining
	press(KEY_Z)
	check(await settle(func(): return scene.hud.menu.visible and scene.state.rest_id == first and scene.state.rest_remaining < remaining,120), "menu does not pause rest or pass through Z")
	press(KEY_ESCAPE)
	scene._process(0.0)
	press(KEY_Z)
	check(await settle(func(): return scene.state.rest_id == 0,120), "Z ends current rest")
	press(KEY_Z)
	check(await settle(func(): return scene.state.rest_id > first,120), "new rest has a distinct ID")
	Input.action_press("jump")
	scene._process(1.0/30.0)
	Input.action_release("jump")
	check(await settle(func(): return scene.state.rest_id == 0 and scene.state.fatigue >= 2,120), "executed jump interrupts rest and costs fatigue")

func edit_roof(button: MouseButton) -> void:
	scene.yaw = 0.0
	scene.pitch = 1.3
	var event := InputEventMouseButton.new()
	event.button_index = button
	event.pressed = true
	scene._unhandled_input(event)

func cold_shelter() -> void:
	check(await settle(func(): return scene.state.shelter == "露天" and scene.state.temperature_change == -2), "snow chills exposed survivor")
	check(scene.state.cold_blocks_heal and scene.hud.thermal.text.contains("失温"), "hypothermia warning")
	print("THERMAL_EXPOSED=",scene.state.temperature_change," V7=",scene.v7_enabled)
	await capture("exposed.png")
	press(KEY_4)
	check(await settle(func(): return scene.state.selected_slot == 3,120), "select plank")
	edit_roof(MOUSE_BUTTON_RIGHT)
	if not check(await settle(func(): return scene.state.shelter == "庇护" and scene.state.temperature_change == 2,120), "placed roof warms survivor"): return
	press(KEY_Z)
	check(await settle(func(): return scene.state.rest_id > 0 and scene.state.temperature_change == 5,120), "rest warms faster")
	print("THERMAL_REST=",scene.state.temperature_change," V7=",scene.v7_enabled)
	check(await settle(func(): return scene.state.temperature >= 3500 and not scene.state.healing_blocked), "warming unblocks healing")
	await capture("shelter.png")
	edit_roof(MOUSE_BUTTON_LEFT)
	check(await settle(func(): return scene.state.rest_id == 0 and scene.state.shelter == "露天" and scene.state.temperature_change == -2,120), "mining interrupts and removes cover")

func run() -> void:
	folder = ProjectSettings.globalize_path("res://../target/godot-survival-%d-%d" % [OS.get_process_id(),Time.get_ticks_usec()])
	var key := OS.get_environment("EXA_THERMAL_FIXTURE")
	if not key.is_empty() and key.is_valid_int():
		folder = ProjectSettings.globalize_path("res://../target/godot-cold-" + key)
	print("SURVIVAL_EVIDENCE=",folder)
	OS.set_environment("EXA_SAVE_PATH",folder.path_join("world3d.bin"))
	OS.set_environment("EXA_IDENTITY_PATH",folder.path_join("client.uuid"))
	OS.set_environment("EXA_CERT_PATH",folder.path_join("server.cert.der"))
	OS.set_environment("EXA_SETTINGS_PATH",folder.path_join("settings.cfg"))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	# Drive a virtual player even when the test window opens in the background.
	# Native loss/regain and first-click capture are exercised in smoke.gd.
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.focus_exited.disconnect(scene._focus_lost)
	scene.hud.menu.loading_settings = true
	scene._focus_gained()
	scene._singleplayer(true)
	if not check(await settle(func(): return scene.state.ready and scene.state.loaded_sections == 392),"survival world ready"):
		await finish()
		return
	scene._focus_gained()
	scene._process(0.0)
	check(scene.captured and not scene._owns_pointer,"scripted controls are virtual")
	if not key.is_empty():
		await cold_shelter()
		await finish()
		return
	var starter: Dictionary = scene.state.inventory_slots[0]
	check(scene.state.life_generation == 1 and starter.item_id == "exa:crowbar","first generation with starter tool")
	check(await settle(func(): return scene.state.shelter != "感知中", 120), "authority samples surroundings")
	check(scene.state.temperature == 3680 and scene.hud.thermal.visible and scene.hud.thermal.text.contains("36.80°C"), "safe spawn and live thermal HUD")
	print("THERMAL_SPAWN=",scene.state.temperature," ",scene.state.shelter," V7=",OS.get_environment("EXA_V7"))
	await provisions()
	await short_rest()
	await encounter()
	await first_aid()
	var hp: int = scene.state.hp
	await leave()
	scene._singleplayer(true)
	if not check(await settle(func(): return scene.state.ready and scene.state.loaded_sections == 392),"reopen after first aid"):
		await finish()
		return
	check(scene.state.hp == hp and scene.state.wounds[4].bandaged and scene.state.wounds[4].damage == 12 and scene.state.inventory_slots[8].quantity == 3 and scene.state.rest_id == 0, "treatment and partial recovery persist without rest")
	await encounter()
	await death_and_return(starter)

func first_aid() -> void:
	if not check(await settle(func(): return scene.state.wounds[4].bleeding > 0,160), "enemy opens left leg wound"): return
	check(scene.hud.health_warning.text.contains("流血"),"emergency HUD")
	press(KEY_SLASH)
	scene.hud.chat.text = "/spawn"
	scene.hud.chat.text_submitted.emit("/spawn")
	press(KEY_TAB)
	if not check(await settle(func(): return scene.state.near_spawn and scene.state.dressing_id == 0,120), "return to safety with wound"): return
	await capture("bleeding.png")
	press(KEY_TAB)
	scene._process(0.0)
	await click(scene.hud.body_button)
	var page = scene.hud.body_page
	if not check(await settle(func(): return page.is_visible_in_tree(),60),"body tab by mouse"): return
	await click(page.targets[4])
	scene._process(0.0)
	check(page.selected == 4 and page.targets[4].text.contains("流血") and page.targets.size() == 6, "six targets and leg warning")
	check(not scene.hud.survival_notice.get_global_rect().intersects(page.get_global_rect()) and root.get_visible_rect().encloses(page.get_global_rect()), "body fits below warnings")
	await click(page.action)
	if not check(await settle(func(): return scene.state.dressing_id > 0,80), "click starts dressing"): return
	press(KEY_ENTER)
	check(await settle(func(): return scene.state.dressing_id == 0 and page.status.text.contains("取消"),80), "keyboard cancels with feedback")
	check(scene.state.inventory_slots[8].quantity == 4,"cancel costs nothing")
	press(KEY_ENTER)
	check(await settle(func(): return scene.state.dressing_id > 0,80),"restart dressing")
	press(KEY_TAB)
	scene._process(0.0)
	Input.action_press("jump")
	scene._process(1.0/30.0)
	Input.action_release("jump")
	check(await settle(func(): return scene.state.dressing_id == 0 and scene.state.grounded and scene.state.needs_feedback.contains("移动"),80),"jump interrupts without consuming")
	press(KEY_TAB)
	scene._process(0.0)
	press(KEY_B)
	scene._process(0.0)
	check(page.status.text.contains("移动") and scene.state.inventory_slots[8].quantity == 4, "body reports interruption")
	press(KEY_B)
	scene._process(0.0)
	press(KEY_B)
	scene._process(0.0)
	press(KEY_UP)
	scene._process(0.0)
	press(KEY_DOWN)
	scene._process(0.0)
	press(KEY_ENTER)
	check(await settle(func(): return page.progress.value > 5 and page.status.text.contains("左腿"),80), "keyboard selects and starts dressing")
	await capture("dressing.png")
	check(await settle(func(): return scene.state.wounds[4].bandaged and scene.state.inventory_slots[8].quantity == 3,220), "one bandage spent after completion")
	check(scene.state.wounds[4].damage == 16 and scene.state.wounds[4].bleeding == 0, "damage persists after treatment")
	await capture("bandaged.png")
	press(KEY_TAB)
	scene._process(0.0)
	press(KEY_Z)
	check(await settle(func(): return scene.state.wounds[4].damage == 12,350),"rest heals local injury")
	press(KEY_Z)
	scene._process(0.0)

func encounter() -> void:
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

func death_and_return(starter: Dictionary) -> void:
	var private_view: Dictionary = scene.bridge.frontier_panel(scene.yaw,scene.pitch)
	check(not private_view.is_empty() and private_view.buttons.has("刷新首页"),"living character can track claims")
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
	check(scene.bridge.frontier_panel(scene.yaw,scene.pitch).is_empty() and not scene.frontier.panel.visible,"death revokes private frontier view")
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
	var cause: String = scene.state.death_cause
	var details: String = scene.hud.death_details.text + scene.hud.death_health.text
	check(cause in ["战斗","失血"] and scene.hud.death_title.text.contains(cause) and details.contains("流血"),"cause and final vitals")
	await capture("death.png")
	await leave()
	scene._singleplayer(true)
	if not check(await settle(func(): return scene.state.ready and scene.state.dead),"reopening cannot bypass death"):
		await finish()
		return
	check(scene.state.death_cause == cause and scene.hud.death_details.text + scene.hud.death_health.text == details,"death cause, time, location and vitals survive reopen")
	check(scene.state.body_position == where and scene.state.remains.size() == 1,"death position and one bag survive restart")
	scene.hud.successor.pressed.emit()
	scene.hud.successor.pressed.emit()
	if not check(await settle(func(): return not scene.state.dead and scene.state.life_generation == 2),"double confirmation creates one successor"):
		await finish()
		return
	check(scene.state.death_cause.is_empty() and scene.state.temperature == 3680 and scene.state.cold.is_empty(), "successor starts warm")
	check(scene.captured and not scene.hud.death_screen.visible and scene.state.inventory.size() == 4 and scene.state.claim_in > 0 and scene.state.needs_request == 0 and scene.state.inventory[0].instance_id != starter.instance_id,"fresh starter and restored controls")
	check(scene.hud.hurt_until == 0 and not feedback.critical, "successor has no previous injury")
	var fresh: Dictionary = scene.bridge.frontier_panel(scene.yaw,scene.pitch)
	check(not fresh.is_empty() and fresh.feedback.is_empty() and not scene.bridge.frontier_press(private_view.version,0),"successor rejects previous life buttons")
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
