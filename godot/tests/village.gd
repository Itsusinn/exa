extends "res://tests/survival.gd"
# Default seed, quarter turn. All destinations are local village cells.
# The only starting state comes from the isolated server test checkpoint.
func cell(x: int, z: int) -> Vector3:
	return Vector3(936.5-z,36,-1447.5+x)

func look(point: Vector3) -> void:
	var v: Vector3 = point-scene.state.body_position-Vector3.UP*1.58
	scene.yaw = atan2(v.x,-v.z)
	scene.pitch = atan2(v.y,Vector2(v.x,v.z).length())
	scene._process(0.0)

func walk(x: int, z: int) -> void:
	if failed: return
	var point := cell(x,z)
	var deadline := Time.get_ticks_msec()+15000
	while Time.get_ticks_msec()<deadline:
		var offset: Vector3 = point-scene.state.body_position
		if offset.length()<0.16: break
		scene.yaw = atan2(offset.x,-offset.z)
		scene.pitch = -0.14
		Input.action_press("forward")
		scene._process(1.0/30)
		Input.action_release("forward")
		await create_timer(1.0/30).timeout
		if not scene.state.ready or scene.state.dead: break
	if not await settle(func(): return scene.state.pending==0 and scene.state.grounded,80):
		check(false,"movement ack")
	check(scene.state.body_position.distance_to(point)<0.25 and scene.captured and not scene._owns_pointer,
		"walk to %s, arrived %s" % [point,scene.state.body_position])

func visit(x: int, z: int, item: String, name: String, empty: bool) -> void:
	if failed: return
	look(cell(x,z)+Vector3.UP*0.5)
	press(KEY_E)
	if not check(await settle(func(): return scene.hud.container_open and scene.state.container.has("items"),120),"E opens "+name): return
	var stacks: Array = scene.state.container.items
	if empty:
		check(stacks.is_empty(),"still empty on return "+name)
		await capture(name+"-empty.png")
	else:
		if not check(stacks.size()==1 and stacks[0].item_id==item,"stock "+name): return
		var count: int = stacks[0].quantity
		print("STOCK ",item," x",count)
		await capture(name+".png")
		var slot: Control = scene.hud.container_panel.chest_slots[0]
		var event := InputEventMouseButton.new()
		event.position = slot.get_global_rect().get_center()
		event.button_index = MOUSE_BUTTON_LEFT
		event.shift_pressed = true
		event.pressed = true
		root.push_input(event,true)
		event.pressed = false
		root.push_input(event,true)
		var transferred := func():
			return scene.state.container.get("items",[null]).is_empty() and scene.state.inventory_slots.any(
				func(s): return s.get("item_id")==item and s.quantity==count)
		if not check(await settle(transferred,120),"withdraw "+item): return
	press(KEY_ESCAPE)
	check(await settle(func(): return scene.captured and scene.state.container.is_empty(),120),"close "+name)

func entrance(reopened := false) -> void:
	await walk(4,17)
	await walk(2,17)
	await walk(2,14)
	await walk(0,14)
	look(cell(0,0)+Vector3.UP*2)
	await capture("return.png" if reopened else "entrance.png")
	await walk(0,3)

func shop(empty: bool) -> void:
	await walk(-3,3)
	await walk(-3,0)
	await walk(-11,0)
	if not empty:
		look(cell(-11,7)+Vector3.UP*3.2)
		await capture("grocer.png")
	await walk(-11,7)
	if not empty:
		look(cell(-11,11)+Vector3.UP)
		await capture("aisle.png")
	await walk(-11,10)
	await visit(-9,10,"exa:ration","ration",empty)
	await visit(-13,10,"exa:drinking_water","water",empty)
	if failed or empty: return
	for i in 2:
		var meter: String = ["food","water"][i]
		var prior: int = scene.state[meter]
		press(KEY_2 if i==0 else KEY_3)
		if not check(await settle(func(): return scene.state.selected_slot==i+1,90),"select "+meter): return
		press(KEY_U)
		if not check(await settle(func(): return scene.state[meter]>prior+500,100),"U replenishes "+meter): return

func clinic(empty: bool) -> void:
	await walk(3,3)
	await walk(3,0)
	await walk(11,0)
	if not empty:
		look(cell(11,7)+Vector3.UP*3.6)
		await capture("clinic.png")
	await walk(11,7)
	if not empty:
		look(cell(11,11)+Vector3.UP)
		await capture("treatment.png")
	await walk(11,10)
	await visit(13,10,"exa:bandage","bandages",empty)
	if failed or empty: return
	var count: int = scene.state.inventory_slots[0].quantity
	press(KEY_TAB)
	scene._process(0.0)
	await click(scene.hud.body_button)
	var page = scene.hud.body_page
	if not check(await settle(func(): return page.is_visible_in_tree(),90),"body panel"): return
	await click(page.targets[4])
	scene._process(0.0)
	await click(page.action)
	var treated := func():
		var leg: Dictionary = scene.state.wounds[4]
		return leg.bandaged and leg.bleeding==0 and scene.state.inventory_slots[0].quantity==count-1
	if not check(await settle(treated,250),"treat left leg with clinic supplies"): return
	await capture("treated.png")
	press(KEY_TAB)
	scene._process(0.0)

func explore() -> void:
	await entrance()
	await clinic(false)
	if failed: return
	await walk(11,0)
	await walk(11,-7)
	look(cell(11,-11)+Vector3.UP)
	await capture("bedroom.png")
	await walk(11,0)
	await walk(3,0)
	await walk(3,3)
	await shop(false)
	if failed: return
	await walk(-11,0)
	await walk(-11,-7)
	look(cell(-11,-11)+Vector3.UP)
	await capture("kitchen.png")
	await walk(-11,-9)
	await walk(-9,-9)
	look(cell(-13,-12)+Vector3.UP)
	if not check(await settle(func(): return scene.state.shelter=="庇护",120),"enclosed kitchen"): return
	var hp: int = scene.state.hp
	press(KEY_Z)
	if not check(await settle(func(): return scene.state.rest_id>0 and scene.state.hp>hp and scene.state.shelter=="庇护",350),"short rest heals under roof"): return
	await capture("shelter.png")
	press(KEY_Z)
	await walk(-11,-9)
	await walk(-11,0)
	await walk(-3,0)
	await walk(-3,3)
	await walk(0,3)
	await walk(0,14)
	await walk(2,14)
	await walk(2,17)
	await walk(4,17)
	await walk(4,20)
	if failed: return
	await leave()
	if not await enter_world(): return
	check(scene.state.wounds[4].bandaged,"treatment persists")
	await entrance(true)
	await clinic(true)
	await walk(11,0)
	await walk(3,0)
	await walk(3,3)
	await shop(true)

func enter_world() -> bool:
	scene._focus_gained()
	scene._singleplayer(true)
	if not check(await settle(func(): return scene.state.ready and scene.state.loaded_sections==392 and scene.terrain_pending.is_empty()),"near terrain ready"): return false
	scene._focus_gained()
	scene._process(0.0)
	return check(scene.state.body_position.distance_to(cell(4,20))<0.25 and scene.captured and not scene._owns_pointer,"virtual controls at village approach")

func run() -> void:
	var key := OS.get_environment("EXA_VILLAGE_FIXTURE")
	if key.is_empty() or not key.is_valid_int():
		push_error("Set EXA_VILLAGE_FIXTURE and run village_survival_walk_fixture_and_kitchen_shelter")
		quit(1)
		return
	folder = ProjectSettings.globalize_path("res://../target/village-"+key)
	print("VILLAGE_EVIDENCE=",folder)
	if not FileAccess.file_exists(folder.path_join("world3d.bin")):
		quit(1)
		return
	OS.set_environment("EXA_SAVE_PATH",folder.path_join("world3d.bin"))
	OS.set_environment("EXA_IDENTITY_PATH",folder.path_join("client.uuid"))
	OS.set_environment("EXA_CERT_PATH",folder.path_join("server.cert.der"))
	OS.set_environment("EXA_SETTINGS_PATH",folder.path_join("settings.cfg"))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.focus_exited.disconnect(scene._focus_lost)
	scene.hud.menu.loading_settings = true
	if await enter_world():
		if check(scene.state.wounds[4].bleeding>0 and scene.state.inventory.is_empty(),"injured and empty-handed"):
			await explore()
	await leave()
	scene.queue_free()
	await process_frame
	print("VILLAGE_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
