extends "res://tests/industry.gd"
## Separate cold processes for both profiles. Freeze uploads while sampling.
const WATER := Rect2i(375,435,325,140)
const FOREST := Rect2i(160,360,720,360)
const CENTER := Rect2i(320,200,640,400)
var folder: String
var curves: FileAccess
var enhanced: bool

func run() -> void:
	var river := "--river" in OS.get_cmdline_user_args()
	enhanced = preload("res://src/app_config.gd").environment("V9") != "0"
	folder = ProjectSettings.globalize_path("res://../target/v9/%s-%d-%d" % [
		"river" if river else "land",int(enhanced),OS.get_process_id()])
	DirAccess.make_dir_recursive_absolute(folder)
	print("V9_PATH=",folder)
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
	check(await settle(func(): return scene.state.ready and scene.state.elapsed_seconds>=1 and not scene._gi_pending), "clock and spawn ready")
	if failed:
		print(scene.state.status)
		await finish()
		return
	scene.bridge.send_chat("/fly on")
	check(await settle(func(): return scene.state.flying), "flight")
	if failed:
		print(scene.state.status)
		await finish()
		return
	scene.hud.hide()
	scene.first_person.hide()
	if river:
		await river_review()
	else:
		await land_review()
	print("V9_RESULT=", "FAIL" if failed else "PASS")
	await finish()

func travel(point: Vector3) -> void:
	await create_timer(0.65).timeout
	scene.bridge.send_chat("/tp %s %s %s" % [point.x,point.y,point.z])
	for i in 600:
		scene._process(0.0)
		await process_frame
		if scene.state.body_position.distance_to(point)<0.1 and scene._gi_destination_ready(point) and not scene._gi_pending:
			break
	check(scene.state.body_position.distance_to(point)<0.1 and scene._gi_destination_ready(point)
		and scene.environment.sdfgi_enabled, "resident "+str(point))
	scene.first_person.hide()

func river_review() -> void:
	await travel(Vector3(-63.5,29,151.5))
	if failed: return
	scene.camera.position = Vector3(-69,27,155)
	scene.camera.look_at(Vector3(-61,25,144))
	curves = FileAccess.open(folder.path_join("river.csv"), FileAccess.WRITE)
	curves.store_line("time,frame,water,bank")
	for pair in [["day",28800],["night",82800],["rain",41760],["sunset",63900]]:
		await observe(pair[0],pair[1],WATER,pair[0] in ["day","rain"])
		if pair[0] in ["day","night"]:
			await transition(pair[0],pair[1])
	curves.close()

func land_review() -> void:
	await travel(Vector3(-191.5,37,11.5))
	if failed: return
	scene.camera.position = Vector3(-191.5,38.58,11.5)
	scene.camera.rotation = Vector3(-0.24,0,0)
	await observe("forest",28800,FOREST,true)
	await observe("forest_rain",41760,FOREST,false)
	scene.camera.position = Vector3(-223.5,29.65,44.5)
	scene.camera.rotation = Vector3(-0.16,PI/2,0)
	check(scene.bridge.visual_cell(Vector3i(-224,27,44))=="exa:stone","stone at cave mouth")
	await observe("mouth",28800,CENTER,false)
	await travel(Vector3(328.5,14,327.5))
	if failed: return
	scene.camera.position = Vector3(328.5,15.58,327.5)
	scene.camera.rotation = Vector3.ZERO
	await observe("cave",28800,CENTER,false)
	check(scene.weather_frame.exposure==0,"sheltered cave")
	await observe("cave_night",82800,CENTER,false)
	for i in 300:
		scene._process(0.0)
		await process_frame
		if scene.distant.stats().finest_guard_ready: break
	scene.first_person.hide()
	scene.camera.position = Vector3(320.5,75,343.5)
	scene.camera.rotation = Vector3(-0.40,0,0)
	print("coverage=",scene.distant.coverage_ratio)
	await observe("vista",28800,CENTER,false)

func luminance(image: Image, area: Rect2i) -> float:
	var sum := 0.0
	var count := 0
	for y in range(area.position.y,area.end.y,4):
		for x in range(area.position.x,area.end.x,4):
			sum += image.get_pixel(x,y).get_luminance()
			count += 1
	return 255.0*sum/count

func observe(label: String, seconds: float, area: Rect2i, measure: bool) -> void:
	var rid := root.get_viewport_rid()
	var times := PackedFloat32Array()
	RenderingServer.viewport_set_measure_render_time(rid,measure)
	for i in (216 if measure else 72):
		scene.present_weather_at(seconds+i/60.0,1.0/60.0)
		await RenderingServer.frame_post_draw
		if measure and i>=96:
			times.append(RenderingServer.viewport_get_measured_render_time_gpu(rid))
	RenderingServer.viewport_set_measure_render_time(rid,false)
	if measure:
		times.sort()
		check(times[59]>0.0,"GPU sample")
		print(label," GPU ms p50/p95 ",times[59]," / ",times[113])
	var image := root.get_texture().get_image()
	check(image.save_png(folder.path_join(label+".png"))==OK,label)
	var value := luminance(image,area)
	print(label," luma=",value," exposure=",scene.weather_frame.exposure)
	if enhanced:
		check(scene.environment.tonemap_exposure==1.0 and scene.environment.volumetric_fog_enabled,"high atmosphere")
		if label=="forest": check(value>45.0 and value<90.0,"shaded forest")
		if label in ["mouth","cave","cave_night"]: check(value>1.0 and value<45.0,"dim rock detail")

func transition(label: String, seconds: float) -> void:
	scene.hud.gi_toggle.button_pressed = false
	for i in 36:
		scene.present_weather_at(seconds,1.0/60.0)
		await RenderingServer.frame_post_draw
	var previous := 0.0
	var peak := 0.0
	for i in range(-1,61):
		if i==0: scene.hud.gi_toggle.button_pressed = true
		scene.present_weather_at(seconds,1.0/60.0)
		await RenderingServer.frame_post_draw
		var image := root.get_texture().get_image()
		var value := luminance(image,WATER)
		curves.store_line("%s,%d,%.3f,%.3f"%[label,i,value,luminance(image,Rect2i(130,380,180,200))])
		if i>=0: peak = maxf(peak,absf(value-previous))
		previous = value
		if i in [-1,0,4,12,36,60]:
			check(image.save_png(folder.path_join("%s_%d.png"%[label,i]))==OK,label+str(i))
	print(label," peak=",peak," stable=",previous)
	if enhanced:
		check(peak<10.0,"bounded water transition")
		if label=="day": check(previous>100.0 and previous<175.0,"daytime river")
		if label=="night": check(previous>30.0 and previous<75.0,"moonlit river")
