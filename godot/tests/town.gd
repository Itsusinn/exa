extends "res://tests/village.gd"
var completed := false
# Default seed, region (-2,-1). One initial teleport to the east exit.
# Reuse the virtual movement, aim, inventory and capture helpers.
func cell(x: int, z: int) -> Vector3:
	return Vector3(x + 0.5, 30 if x <= -276 else 29, z + 0.5)

func ready_near(point: Vector3) -> bool:
	var section := Vector3i(floori(point.x / 16), floori(point.y / 16), floori(point.z / 16)) * 16
	return scene.state.ready and scene.state.body_position.distance_to(point) < 0.25 and scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty() and scene.bridge.has_chunk(section)

func warehouse() -> void:
	await walk(-249,-85)
	look(cell(-254,-80)+Vector3.UP*2.0)
	await capture("warehouse.png")
	await walk(-254,-84)
	await walk(-254,-77)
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
	await walk(-275,-84)
	if failed: return
	scene.yaw = -PI/2
	scene.pitch = -0.26
	for i in 14:
		Input.action_press("forward")
		scene._process(1.0/30)
		Input.action_release("forward")
		await create_timer(1.0/30).timeout
	await settle(func(): return scene.state.pending==0 and scene.state.grounded)
	if not check(scene.state.body_position.x > -275 and scene.state.body_position.y < 29.1,"walking stops at uphill step"): return
	await capture("step.png")
	Input.action_press("jump")
	Input.action_press("forward")
	scene._process(1.0/30)
	Input.action_release("jump")
	Input.action_release("forward")
	await create_timer(1.0/30).timeout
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

func run() -> void:
	folder = ProjectSettings.globalize_path("res://../target/r3d/town-"+str(Time.get_unix_time_from_system()))
	if DirAccess.make_dir_recursive_absolute(folder) != OK or FileAccess.file_exists(folder.path_join("world3d.bin")):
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
	if check(await settle(func(): return scene.state.ready and scene.state.loaded_sections==392,900),"initial world"):
		scene._focus_gained()
		await tour()
	check(completed,"walk, loot and return completed")
	await leave()
	scene.queue_free()
	await process_frame
	print("TOWN_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
