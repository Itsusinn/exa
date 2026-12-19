extends "res://tests/industry.gd"
## Run on each revision in a separate process with fresh default-seed worlds.
var folder: String

func run() -> void:
	var sites := "--sites" in OS.get_cmdline_user_args()
	folder = ProjectSettings.globalize_path("res://../target/v10/%s-%d-%d" % [
		"sites" if sites else "ground",Time.get_unix_time_from_system(),OS.get_process_id()])
	DirAccess.make_dir_recursive_absolute(folder)
	print("V10_PATH=",folder)
	for key in ["SAVE","CERT","IDENTITY","SETTINGS"]:
		OS.set_environment("EXA_"+key+"_PATH",folder.path_join(key+".bin"))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	print(RenderingServer.get_video_adapter_name()," ",root.size," ",Engine.max_fps)
	if not (RenderingServer.get_current_rendering_method()=="forward_plus" and root.size==Vector2i(1280,800)
			and Engine.max_fps==60 and scene.v7_enabled and root.msaa_3d==Viewport.MSAA_4X):
		check(false,"expected V7 Forward+ 1280x800 60 FPS MSAA 4x")
		quit(1)
		return
	scene._singleplayer()
	check(await settle(func(): return scene.state.ready and scene.state.elapsed_seconds>=1 and not scene._gi_pending),"spawn")
	if not failed:
		scene.bridge.send_chat("/fly on")
		check(await settle(func(): return scene.state.flying),"flight")
	scene.hud.hide()
	if not failed and sites:
		# Default seed. Approach the gate and the village square from inside the near set.
		if await travel(Vector3(40.5,51,-551.5)):
			await shot("castle",Vector3(55,58,-523),Vector3(40,33,-550))
			await shot("gate",Vector3(42,32,-529.5),Vector3(40,35,-534))
		if await travel(Vector3(936.5,56,-1447.5)):
			await shot("east",Vector3(918,51,-1427),Vector3(936,38,-1448))
		if await travel(Vector3(-535.5,58,968.5)):
			await shot("village",Vector3(-557,55,945),Vector3(-535,39,968))
			await shot("porch",Vector3(-530,40,965),Vector3(-525,41,977))
	elif not failed:
		if await travel(Vector3(-191.5,37,11.5)):
			await shot("forest",Vector3(-191.5,38.58,11.5),Vector3(-191.5,36,7))
		if await travel(Vector3(192.5,91,8.5)):
			await shot("desert",Vector3(192.5,74,16.5),Vector3(197,71,15))
			await shot("snow",Vector3(192.5,77,0.5),Vector3(195,74,-3))
		if await travel(Vector3(-127.5,43,192.5)):
			await shot("wetland",Vector3(-127.5,29,192.5),Vector3(-124,26,188))
	print("V10_RESULT=", "FAIL" if failed else "PASS")
	await finish()

func travel(point: Vector3) -> bool:
	if failed: return false
	await create_timer(0.65).timeout
	scene.bridge.send_chat("/tp %s %s %s" % [point.x,point.y,point.z])
	for i in 900:
		scene._process(0.0)
		await process_frame
		if scene.state.body_position.distance_to(point)<0.1 and scene._gi_destination_ready(point) and not scene._gi_pending:
			break
	check(scene.state.body_position.distance_to(point)<0.1 and scene._gi_destination_ready(point)
		and scene.environment.sdfgi_enabled, "resident "+str(point))
	scene.first_person.hide()
	return not failed

func shot(label: String, eye: Vector3, target: Vector3) -> void:
	scene.camera.position = eye
	scene.camera.look_at(target)
	for i in 96:
		scene.present_weather_at(28800.0+i/60.0,1.0/60.0)
		await RenderingServer.frame_post_draw
	var stats: Dictionary = scene.vegetation.stats()
	check(stats.pending==0 and not stats.capped and not scene._owns_pointer,"settled "+label)
	var terrain := 0
	var plants := 0
	for node: MeshInstance3D in scene.terrain_nodes.values():
		if not node.mesh: continue
		for layer in node.mesh.get_surface_count():
			terrain += maxi(node.mesh.surface_get_array_len(layer),node.mesh.surface_get_array_index_len(layer))/3
	for kind in stats.by_kind:
		var mesh: ArrayMesh = scene.vegetation.meshes[kind]
		plants += mesh.surface_get_array_len(0)/3*int(stats.by_kind[kind])
	print("V10_COST ",label," near_triangles=",terrain," detail_triangles=",plants,
			" batches=",stats.batches," instances=",stats.instances," ",stats.by_kind)
	check(root.get_texture().get_image().save_png(folder.path_join(label+".png"))==OK,label)
