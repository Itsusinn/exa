extends RefCounted
## Virtual first-person input for the F0 platform. Host uses crafting_ui.gd's
## manually stepped Main scene. Only walk straight, unobstructed legs.
var test
var scene: Node3D


func _init(host: SceneTree) -> void:
	test = host
	scene = test.scene


func focus() -> bool:
	if not scene.captured:
		test.mouse(test.root.get_visible_rect().get_center())
	return test.check(scene._scripted_input and scene.captured and not scene._owns_pointer,
		"virtual world controls")


func select(slot: int) -> bool:
	if not focus() or slot < 0 or slot > 8:
		return false
	test.key(KEY_1 + slot)
	return test.check(await test.wait_for(func():
		return scene.state.selected_slot == slot and scene.hotbar_cursor == slot
	), "hotbar %d" % (slot + 1))


func look(yaw: float, pitch: float) -> void:
	var event := InputEventMouseMotion.new()
	var rate: float = 0.0025 * test.hud.menu.sensitivity.value * test.root.content_scale_factor
	event.relative = Vector2(angle_difference(scene.yaw, yaw), scene.pitch - pitch) / rate
	scene._unhandled_input(event)
	scene._process(0.0)


func aim(point: Vector3) -> void:
	var d: Vector3 = point - scene.state.body_position - Vector3.UP * 1.58
	look(atan2(d.x, -d.z), atan2(d.y, Vector2(d.x, d.z).length()))


func right_click() -> void:
	var event := InputEventMouseButton.new()
	event.position = test.root.get_visible_rect().get_center()
	event.button_index = MOUSE_BUTTON_RIGHT
	event.pressed = true
	test.root.push_input(event, true)
	event.pressed = false
	test.root.push_input(event, true)


func grounded() -> bool:
	var state: Dictionary = scene.state
	return state.connected and state.grounded and not state.flying and not state.dead \
		and absf(state.body_position.y - 48.0) < 0.01 and scene.captured and not scene._owns_pointer


func walk(x: float, z: float) -> bool:
	if not focus():
		return false
	var goal := Vector3(x, 48, z)
	var deadline := Time.get_ticks_msec() + 12000
	var steps := 0
	while Time.get_ticks_msec() < deadline and grounded():
		var d: Vector3 = goal - scene.state.body_position
		# One full step is 0.14 m. Drain unacknowledged movement before
		# trusting this position for a ray, correcting again if necessary.
		if d.length() <= 0.09:
			if scene.state.pending == 0:
				print("WALK goal=", goal, " feet=", scene.state.body_position, " steps=", steps)
				return true
			await test.process_frame
			scene._process(0.0)
			continue
		look(atan2(d.x, -d.z), -0.20)
		Input.action_press("forward")
		scene._process(1.0 / 30.0)
		Input.action_release("forward")
		steps += 1
		await test.create_timer(1.0 / 30.0).timeout
		scene._process(0.0)
	return test.check(false, "walk to %s stopped at %s" % [goal, scene.state.body_position])
