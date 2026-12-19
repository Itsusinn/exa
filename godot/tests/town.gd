extends "res://tests/village.gd"
var completed := false
var bridge_fixture := OS.get_environment("EXA_ROAD_FIXTURE")
# Default seed, region (-2,-1). One initial teleport to the east exit.
# Reuse the virtual movement, aim, inventory and capture helpers.
func cell(x: int, z: int) -> Vector3:
	if not bridge_fixture.is_empty():
		var h := 25.0
		if z == 31 and x <= 22: h = 26
		if z == 30: h = 26.5
		if z == 29 or z == 28 or (z == 27 and x <= 22): h = 27
		if x == 24 and z <= 27: h = 26
		if z == 25 and x >= 27: h = 27
		if z == 25 and x >= 42: h = 28
		if z == 25 and x >= 45: h = 29
		return Vector3(x + 0.5, h, z + 0.5)
	return Vector3(x + 0.5, 30 if x <= -276 else 29, z + 0.5)

func ready_near(point: Vector3) -> bool:
	var section := Vector3i(floori(point.x / 16), floori(point.y / 16), floori(point.z / 16)) * 16
	return scene.state.ready and scene.state.body_position.distance_to(point) < 0.25 and scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty() and scene.bridge.has_chunk(section)

func defend() -> bool:
	# Both the warehouse and the shop across the street can pursue us.
	var reach := 2.25
	var target: Dictionary = {}
	for actor in scene.state.actors:
		var d: float = actor.position.distance_to(scene.state.body_position)
		if actor.kind == 1 and d < reach:
			target = actor
			reach = d
	if target.is_empty(): return false
	look(target.position+Vector3.UP)
	var key := InputEventKey.new()
	key.physical_keycode = KEY_F
	key.pressed = true
	scene._unhandled_input(key)
	scene._process(1.0/30)
	await create_timer(0.5).timeout
	scene._process(0.0)
	print("TOWN_MELEE id=",target.id," from HP=",target.hp," feet=",scene.state.body_position," HP=",scene.state.hp)
	return true

func warehouse() -> void:
	await walk(-249,-85)
	look(cell(-254,-80)+Vector3.UP*2.0)
	await capture("warehouse.png")
	await walk(-254,-84)
	if not check(scene.state.actors.any(func(a): return a.id==0x817f07fb and a.hp==30),"warehouse guard present"): return
	before_step = defend
	await walk(-254,-77)
	if not check(scene.state.hp>0 and not scene.state.dead and not scene.entities.has(0x817f07fb),"aisle clear after melee"): return
	look(cell(-256,-77)+Vector3.UP*0.25)
	if not check(await settle(func(): return scene.bridge.block_target(scene.yaw,scene.pitch).get("item_id")=="exa:furniture/toolbox" and not scene.hud.container_target.is_empty(),120),"toolbox targeted from aisle"): return
	await capture("toolbox.png")
	press(KEY_E)
	if not check(await settle(func(): return scene.hud.container_open and scene.state.container.has("items"),120),"open toolbox"): return
	var stack: Dictionary = scene.state.container.items[0]
	var tool: String = stack.get("instance_id","")
	if not check(not tool.is_empty() and stack.item_id=="exa:crowbar","worn tool has identity"): return
	await capture("tool.png")
	scene.hud.container_panel.chest_slots[0].activated.emit("chest",0,MOUSE_BUTTON_LEFT,true)
	check(await settle(func(): return scene.state.inventory_slots[0].get("instance_id")==tool and scene.state.container.get("items",[null]).is_empty()),"tool moves once")
	press(KEY_ESCAPE)
	check(await settle(func(): return scene.captured and scene.state.container.is_empty()),"close toolbox")
	await walk(-254,-84)

func climb() -> void:
	await walk(-273,-84)
	if failed: return
	look(cell(-276,-84))
	await capture("step.png")
	await walk(-279,-84)
	check(scene.state.body_position.y > 29.9, "road steps climb without jumping")
	await walk(-273,-84)
	await walk(-279,-84)

func tour() -> void:
	var start := Time.get_ticks_msec()
	scene.bridge.send_chat("/tp -239.5 29 -83.5")
	if not check(await settle(func(): return ready_near(cell(-240,-84)),900),"east exit loads"): return
	print("TOWN_NEAR_MS=",Time.get_ticks_msec()-start)
	look(cell(-268,-84)+Vector3.UP)
	await capture("street.png")
	await warehouse()
	if failed: return
	var tool: String = scene.state.inventory_slots[0].get("instance_id","")
	if not check(not tool.is_empty(),"warehouse visit completed"): return
	await climb()
	if failed: return
	await walk(-284,-85)
	look(cell(-289,-80)+Vector3.UP*2.0)
	await capture("grocer.png")
	await walk(-289,-84)
	await walk(-289,-77)
	await visit(-287,-77,"exa:ration","ration",false)
	if failed: return
	await leave()
	check(scene.terrain_nodes.is_empty() and scene.terrain_pending.is_empty(),"disconnect releases meshes")
	scene._focus_gained()
	scene._singleplayer()
	if not check(await settle(func(): return ready_near(cell(-289,-77)),900),"reopen shop"): return
	scene._focus_gained()
	check(scene.state.inventory_slots[0].get("instance_id")==tool,"tool identity persists")
	await visit(-287,-77,"exa:ration","ration",true)
	# A separate aerial inspection after the on-foot route and persistence checks.
	if failed: return
	scene.bridge.send_chat("/fly on")
	if not check(await settle(func(): return scene.state.flying),"enable overview after tour"): return
	await create_timer(0.7).timeout
	scene.bridge.send_chat("/tp -276 62 -61")
	if not check(await settle(func(): return ready_near(Vector3(-276,62,-61)),900),"overview near columns ready"): return
	look(Vector3(-276,29,-86))
	for i in 50:
		scene._process(0.0)
		await process_frame
	await capture("overview.png")
	check(scene.captured and not scene._owns_pointer and scene.state.loaded_sections == 392,"virtual controls and 49 near columns")
	completed = not failed

# Seed 200 from the native test. No teleport, jump or flight.
func cross_bridge() -> void:
	check(ready_near(cell(26,32)), "road spawn")
	await walk(25,32)
	await walk(25,31)
	await walk(21,31)
	await walk(21,27)
	await walk(24,27)
	await walk(24,25)
	look(cell(33,25))
	await capture("approach.png")
	await walk(33,25)
	look(cell(36,24))
	await capture("deck.png")
	await walk(40,25)
	look(cell(43,25))
	await capture("rise.png")
	await walk(46,25)
	look(cell(36,25))
	await capture("bank.png")
	await walk(33,25)
	await walk(24,25)
	check(scene.state.grounded and not scene.state.flying and not scene._owns_pointer, "walked both ways")
	completed = not failed

func run() -> void:
	folder = ProjectSettings.globalize_path("res://../target/r3d/town-"+str(Time.get_unix_time_from_system()))
	if DirAccess.make_dir_recursive_absolute(folder) != OK or FileAccess.file_exists(folder.path_join("world3d.bin")):
		quit(1)
		return
	if not bridge_fixture.is_empty():
		folder = ProjectSettings.globalize_path("res://../target/r3e-"+bridge_fixture)
		if not bridge_fixture.is_valid_int() or not FileAccess.file_exists(folder.path_join("world3d.bin")):
			quit(1)
			return
	print("TOWN_EVIDENCE=",folder)
	var names := {"SAVE":"world3d.bin","IDENTITY":"client.uuid","CERT":"server.cert.der","SETTINGS":"settings.cfg"}
	for key in names:
		OS.set_environment("EXA_"+key+"_PATH",folder.path_join(names[key]))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.focus_exited.disconnect(scene._focus_lost)
	scene.hud.menu.loading_settings = true
	scene._focus_gained()
	scene._singleplayer()
	var loaded := await settle(func(): return scene.state.ready and scene.state.loaded_sections==392 and scene.terrain_pending.is_empty(),1200)
	if not loaded: print("TOWN_INITIAL=",scene.state.status," sections=",scene.state.loaded_sections," pending=",scene.terrain_pending.size())
	if check(loaded,"initial world"):
		scene._focus_gained()
		if bridge_fixture.is_empty(): await tour()
		else: await cross_bridge()
	check(completed,"walk completed")
	await leave()
	scene.queue_free()
	await process_frame
	print("TOWN_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
