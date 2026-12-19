extends "res://tests/review_v6.gd"
## Inherit actual mine/place/pickup/reject/overlap tests on an isolated server.
## Only gallery() stages snapshots. Run with --script, without native input.
const STEP := 1.0 / 60.0

func run() -> void:
	folder = ProjectSettings.globalize_path("res://../target/v11/review-%d/" % OS.get_process_id())
	OS.set_environment("EXA_SETTINGS_PATH",folder+"settings.cfg")
	print("V11_PATH=",folder)
	if (RenderingServer.get_current_rendering_method() != "forward_plus" or root.size != Vector2i(1280,800)
			or Engine.max_fps != 60 or DisplayServer.get_name() == "headless"):
		push_error("Expected Forward+ 1280x800 with --max-fps 60")
		quit(1)
		return
	await super.run()

func shot(label: String) -> void:
	check(scene._scripted_input and not scene._owns_pointer,"virtual input "+label)
	if label in ["mine","place","pickup"] and scene.first_person:
		scene.first_person.present(scene.state,true,0.135)
	await super.shot(label)

func cost(label: String, node: Node3D) -> void:
	var surfaces := 0
	var triangles := 0
	for part: MeshInstance3D in node.find_children("*","MeshInstance3D",true,false):
		if not part.is_visible_in_tree() or not part.mesh: continue
		for surface in part.mesh.get_surface_count():
			surfaces += 1
			triangles += part.mesh.surface_get_array_index_len(surface) / 3
	print("V11_COST ",label," surfaces=",surfaces," triangles=",triangles)

func gallery(feet: Vector3) -> void:
	check(scene.v6_enabled and scene.first_person.visible and root.msaa_3d == Viewport.MSAA_4X,"hand installed, MSAA 4x")
	if failed: return
	check(await settle(func(): return not scene._gi_pending and scene.environment.sdfgi_enabled),"GI ready")
	version = "V11" if scene.v11_enabled else "V6"
	print("V11_MODE=",version," ",root.size," ",Engine.max_fps," ",RenderingServer.get_video_adapter_name())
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
	for node in scene.entities.values(): node.set_process(false)
	for node in scene.item_nodes.values(): node.set_process(false)
	var hand = scene.first_person
	hand.present(scene.state,true,0.5)
	await sample()
	await shot("pair")
	cost("player",scene.entities[100])
	cost("enemy",scene.entities[101])
	# Keep the planted and swinging boots clear of the staged ground items.
	for node in scene.item_nodes.values(): node.hide()
	for frame in 32:
		for actor in scene.last_actors:
			var node = scene.entities[actor.id]
			if frame < 16:
				actor.position.z += 0.045
				actor.yaw += (0.05 if actor.kind else -0.05)
			if frame == 17: actor.hp -= 1
			node.sync_actor(actor)
			node._advance(STEP)
		if frame in [4,9,15,17,21,31]:
			await shot("stride-%02d" % frame)
	for actor in scene.last_actors:
		actor.position += Vector3(0,18,-29)
		var node = scene.entities[actor.id]
		node.sync_actor(actor)
		node._process(0.2)
		check(node._far,"far mesh")
		cost("far",node)
	scene.camera.rotation.x = 0.49
	scene.camera.fov = 55
	hand.present(scene.state,true,0.5)
	await shot("far")
	scene.camera.rotation.x = -0.21
	scene.camera.fov = 72
	# Keep actual inventory unchanged and hide the unrelated hotbar selection.
	scene.hud.hotbar.hide()
	var staged: Dictionary = scene.state.duplicate()
	staged.selected_slot = 0
	for pair in [["","melee"],["crowbar","melee"],["stone","mine"],["field_supplies","pickup"],["tank","place"]]:
		var id: String = pair[0]
		var label := "empty" if id.is_empty() else id
		staged.inventory_slots = [{} if id.is_empty() else {"item_id":"exa:"+id,"quantity":1}]
		hand.present(staged,true,0.5)
		cost(label,hand)
		await shot(label+"-00")
		hand.play_action(pair[1])
		for frame in range(1,25):
			hand.present(staged,true,STEP)
			if frame in [4,9,13,18,24]:
				await shot(label+"-%02d" % frame)
	var wall := MeshInstance3D.new()
	wall.mesh = BoxMesh.new()
	scene.camera.add_child(wall)
	wall.position.z = -0.8
	for fov in [55,100]:
		scene.camera.fov = fov
		hand.present(staged,true,0.5)
		await shot("wall-"+str(fov))
	wall.free()
	scene.camera.fov = 72
	for frame in 28:
		if frame < 16: staged.position.x += 0.05
		if frame == 8: staged.inventory_slots = [{"item_id":"exa:crowbar","quantity":1}]
		hand.present(staged,true,STEP)
		if frame in [7,11,15,20,27]: await shot("switch-%02d" % frame)
	hand.reset_view()
	await tank_preview(feet)

# Resume the live client. The tank and its preview come from the test kit and
# the normal placement path. No construction command is sent here.
func tank_preview(feet: Vector3) -> void:
	scene.bridge.send_chat("/industry kit")
	check(await settle(func(): return tank_slot() >= 0),"sandbox kit")
	if failed: return
	scene._select_hotbar(tank_slot())
	check(await settle(func(): return scene.state.selected_slot == tank_slot()),"tank selection")
	for dz in range(-4,5):
		for dx in range(-4,5):
			aim(Vector3(floorf(feet.x)+dx+0.5,feet.y-0.5,floorf(feet.z)+dz+0.5))
			scene._process(0.0)
			if not scene.bridge.equipment_preview(scene.yaw,scene.pitch).get("valid",false): continue
			scene.first_person.present(scene.state,true,0.5)
			check(scene.industry.preview.visible and scene.hud.hotbar.visible and scene.hud.interaction_hint.visible,"live preview and HUD")
			await shot("preview")
			scene._select_hotbar(0)
			check(await settle(func(): return scene.state.selected_slot == 0),"restore selection")
			return
	check(false,"no valid tank target")

func tank_slot() -> int:
	for slot in 9:
		if scene.state.inventory_slots[slot].get("item_id","") == "exa:tank": return slot
	return -1

func sample() -> void:
	var rid := root.get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(rid,true)
	var series := [[],[],[],[]]
	var last := Time.get_ticks_usec()
	for frame in 144:
		var start := Time.get_ticks_usec()
		for actor in scene.last_actors:
			var node = scene.entities[actor.id]
			actor.position.z += 0.035 if frame % 48 < 24 else -0.035
			node.sync_actor(actor)
			node._advance(STEP)
		if frame % 24 == 0: scene.first_person.play_action("melee")
		scene.first_person.present(scene.state,true,STEP)
		var script_us := Time.get_ticks_usec() - start
		scene.present_weather_at(28800.0 + STEP*frame,STEP)
		await RenderingServer.frame_post_draw
		var now := Time.get_ticks_usec()
		if frame >= 48:
			series[0].append(RenderingServer.viewport_get_measured_render_time_gpu(rid))
			series[1].append(RenderingServer.viewport_get_measured_render_time_cpu(rid))
			series[2].append((now-last)/1000.0)
			series[3].append(script_us)
		last = now
	for i in series.size():
		series[i].sort()
		print("V11_TIME ",["gpu_ms","cpu_ms","interval_ms","pose_us"][i]," p50/p95 ",series[i][47]," / ",series[i][91])
	RenderingServer.viewport_set_measure_render_time(rid,false)
	for node in scene.entities.values(): node._reset_motion()
