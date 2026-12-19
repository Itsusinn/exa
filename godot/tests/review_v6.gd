extends "res://tests/editing.gd"
## Real single-player input path, then staged snapshots in the same frozen world.
var folder := ProjectSettings.globalize_path("res://../target/v6e/")
var version: String

func press(key: Key) -> void:
	var event := InputEventKey.new()
	event.pressed = true
	event.physical_keycode = key
	scene._unhandled_input(event)

func shot(label: String) -> void:
	for i in 4: await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(image.save_png(folder+version+"-"+label+".png") == OK,label)
	print(label," ",image.get_size())

func sample() -> void:
	var rid := root.get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(rid,true)
	for i in 120: await RenderingServer.frame_post_draw
	var series := [[],[],[]]
	var last := Time.get_ticks_usec()
	for i in 180:
		await RenderingServer.frame_post_draw
		var now := Time.get_ticks_usec()
		series[0].append(RenderingServer.viewport_get_measured_render_time_gpu(rid))
		series[1].append(RenderingServer.viewport_get_measured_render_time_cpu(rid))
		series[2].append((now-last)/1000.0)
		last = now
	for values in series:
		values.sort()
		print(version," ms p50/p95 ",values[89]," / ",values[170])
	RenderingServer.viewport_set_measure_render_time(rid,false)

func run() -> void:
	DirAccess.make_dir_recursive_absolute(folder)
	var path := folder+str(Time.get_ticks_usec())+"/"
	OS.set_environment("EXA_SAVE_PATH",path+"world3d.bin")
	OS.set_environment("EXA_IDENTITY_PATH",path+"client.uuid")
	OS.set_environment("EXA_CERT_PATH",path+"cert.der")
	scene = load("res://scenes/main.tscn").instantiate()
	scene._scripted_input = true
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.add_child(scene)
	current_scene = scene
	scene.hud.menu.loading_settings = true
	scene.set_process(false)
	scene.environment.sdfgi_enabled = true
	print("MSAA ",root.msaa_3d)
	version = "V11" if scene.v11_enabled else ("V6" if scene.v6_enabled else "V5")
	scene._singleplayer()
	scene._focus_gained()
	if not await settle(func(): return scene.state.ready and scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty() and not scene.state.items.is_empty()):
		check(false,"isolated world ready")
		quit(1)
		return
	var feet: Vector3 = scene.state.body_position
	var target := Vector3(floorf(feet.x)+1.5,roundf(feet.y)-0.5,floorf(feet.z)+0.5)
	aim(target)
	scene._process(0.0)
	var fx = scene.action_effects
	click(MOUSE_BUTTON_LEFT)
	check(await settle(func(): return not scene.state.inventory.is_empty()),"authoritative mine")
	if fx:
		check(await settle(func(): return fx.motions.size() == 9),"confirmed debris")
		fx.step(0.14)
	await shot("mine")
	await create_timer(0.3).timeout
	aim(target-Vector3.UP)
	click(MOUSE_BUTTON_RIGHT)
	check(await settle(func(): return scene.state.inventory.is_empty()),"authoritative placement")
	if fx:
		check(await settle(func(): return fx.motions.size() == 14),"confirmed placement")
		await shot("place")
		fx.reset_effects()
	aim(scene.state.items[0].position+Vector3.UP*0.28)
	scene.pitch = clampf(scene.pitch,-1.45,1.45)
	scene._process(0.0)
	await shot("drop")
	press(KEY_G)
	scene._process(1.0/30)
	check(await settle(func(): return not scene.state.inventory.is_empty()),"authoritative pickup")
	if fx:
		check(fx.motions.size() == 5,"local pickup particles")
		fx.step(0.12)
	await shot("pickup")
	scene._focus_lost()
	if fx: check(not scene.first_person.visible and fx.motions.is_empty(),"focus loss clears")
	scene._focus_gained()
	scene._process(0.0)
	press(KEY_F)
	scene._process(1.0/30)
	if fx: check(scene.first_person._action == "melee" and fx.pending.is_empty() and fx.motions.is_empty(),"swing without hit claim")
	aim(target)
	click(MOUSE_BUTTON_RIGHT)
	check(await settle(func(): return not scene.state.container_error.is_empty()),"authority rejects non-block supply")
	check(scene.state.container_error.contains("不是可放置方块"),"non-block rejection reason")
	if fx: check(fx.motions.is_empty() and fx.pending.is_empty(),"rejection silent")
	await create_timer(0.3).timeout
	await gallery(feet)
	if fx:
		scene._process(0.0)
		aim(target)
		var revision: int = scene.state.inventory_revision
		click(MOUSE_BUTTON_LEFT)
		click(MOUSE_BUTTON_LEFT)
		check(fx.pending.is_empty() and fx.blocked_until > Time.get_ticks_msec(),"rapid inputs cancel attribution")
		check(await settle(func(): return scene.state.inventory_revision > revision),"first rapid edit reached authority")
		check(fx.motions.is_empty(),"overlapping edits stay silent")
	scene._leave_game(false)
	check(await settle(func(): return scene.pending_action.is_empty()),"shutdown")
	scene.free()
	quit(1 if failed else 0)

func gallery(feet: Vector3) -> void:
	# Freeze world uploads. Use paired actor rows for a reproducible camera.
	scene.hud.interaction_hint.hide()
	scene.camera.position = feet + Vector3(0,1.58,0)
	scene.camera.rotation = Vector3(-0.21,0,0)
	scene.camera.fov = 72
	scene.last_actors = []
	scene.last_items = []
	for kind in 2:
		scene.last_actors.append({"kind":kind,"id":100+kind,"hp":10,"yaw":PI,"position":feet+Vector3(kind*1.5-0.75,0,-2.7)})
	for i in 4:
		scene.last_items.append({"id":i,"item_id":["exa:crowbar","exa:stone","exa:field_supplies","exa:tank"][i],"position":feet+Vector3(i*0.45-0.7,0,-1.8)})
	scene._sync_actors()
	scene._sync_items()
	var hand = scene.first_person
	if hand: hand.present(scene.state,true,0.5)
	await sample()
	await shot("pair")
	if not hand: return
	for actor in scene.last_actors:
		var node = scene.entities[actor.id]
		node.set_process(false)
		actor.position.x += 0.42
		node.sync_actor(actor)
		node._advance(0.12)
	await shot("stride")
	for actor in scene.last_actors:
		actor.hp -= 1
		scene.entities[actor.id].sync_actor(actor)
	await shot("hurt")
	for actor in scene.last_actors:
		actor.position += Vector3(0,18,-29)
		var node = scene.entities[actor.id]
		node.sync_actor(actor)
		node._process(0.2)
		node._process(0.2)
		check(node._far,"far mesh")
	scene.camera.rotation.x = 0.49
	scene.camera.fov = 55
	hand.present(scene.state,true,0.5)
	await shot("far")
	scene.camera.rotation.x = -0.21
	scene.camera.fov = 72
	var staged: Dictionary = scene.state.duplicate()
	staged.selected_slot = 0
	for id in ["","crowbar","stone","field_supplies","tank"]:
		staged.inventory_slots = [{} if id.is_empty() else {"item_id":"exa:"+id,"quantity":1}]
		hand.present(staged,true,0.5)
		await shot("held-"+("empty" if id.is_empty() else id))
		hand.play_action({"crowbar":"melee","stone":"mine","field_supplies":"pickup"}.get(id,"place"))
		hand.present(staged,true,0.125)
		await shot("reach-"+("empty" if id.is_empty() else id))
	var wall := MeshInstance3D.new()
	wall.mesh = BoxMesh.new()
	scene.camera.add_child(wall)
	wall.position.z = -0.8
	for fov in [55,100]:
		scene.camera.fov = fov
		hand.present(staged,true,0.5)
		await shot("wall-"+str(fov))
