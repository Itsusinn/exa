extends "res://tests/survival.gd"
## Run each mode in a fresh graphical user directory. No dummy session,
## simulated deltas, retries or direct bridge commands.
var draws := 0
var previous_draw := 0
var last_state := ""

func observe_draw() -> void:
	var now := Time.get_ticks_msec()
	var key := str(scene.flow) + str(scene.state.status) + str(scene.environment.sdfgi_enabled)
	if draws < 4 or now - previous_draw > 100 or key != last_state:
		var background: SubViewport = scene.hud.menu.backdrop
		var calls := background.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE,Viewport.RENDER_INFO_DRAW_CALLS_IN_FRAME) if background else -1
		print("STARTUP t=",now," draw=",draws," gap=",now-previous_draw," backdrop_calls=",calls,
			" status=",scene.state.status," near=",scene.state.loaded_sections," uploaded=",scene.terrain_uploaded.size(),
			" GI=",scene.environment.sdfgi_enabled)
	previous_draw = now
	last_state = key
	draws += 1

func ready_world() -> bool:
	return scene.state.ready and scene.state.connected and scene.state.local_running and scene.state.loaded_sections==392 and scene.terrain_uploaded.size()==392 and scene.terrain_pending.is_empty() and scene.environment.sdfgi_enabled

func run() -> void:
	var mode := "menu" if OS.get_cmdline_user_args().has("--menu") else "immediate"
	if OS.get_cmdline_user_args().has("--cancel"): mode = "cancel"
	folder = ProjectSettings.globalize_path("res://../target/r4-f2/cold/startup-"+str(Time.get_unix_time_from_system()))
	if DirAccess.make_dir_recursive_absolute(folder)!=OK or FileAccess.file_exists(folder.path_join("world3d.bin")):
		quit(1)
		return
	print("STARTUP_MODE=",mode," folder=",folder)
	var paths := {"SAVE":"world3d.bin","IDENTITY":"client.uuid","CERT":"server.cert.der","SETTINGS":"settings.cfg"}
	for key in paths: OS.set_environment("EXA_"+key+"_PATH",folder.path_join(paths[key]))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.focus_exited.disconnect(scene._focus_lost)
	scene._focus_gained()
	RenderingServer.frame_post_draw.connect(observe_draw)
	if mode=="cancel":
		scene._singleplayer()
		check(scene.entering_game and not scene.bridge.snapshot().local_running,"entry queued before first draw")
		scene.hud.menu.pages.busy.get_child(0).pressed.emit()
		for i in 4: await RenderingServer.frame_post_draw
		check(not scene.entering_game and scene.hud.menu.page=="home" and not scene.state.local_running
			and not scene.state.connected and not FileAccess.file_exists(folder.path_join("world3d.bin")),"cancelled entry stays cancelled")
		await finish_startup()
		return
	if mode=="menu":
		await RenderingServer.frame_post_draw
		var menu: Control = scene.hud.menu
		await click(menu.pages.home.find_children("*","Button",true,false)[0])
		if check(menu.page=="singleplayer","singleplayer menu opened"):
			await click(menu.pages.singleplayer.find_children("*","Button",true,false)[0])
	else:
		scene._singleplayer()
		check(not scene.bridge.snapshot().local_running,"immediate entry deferred before window draw")
		await RenderingServer.frame_post_draw
		check(not scene.bridge.snapshot().local_running,"window drawn, background still pending")
	check(scene.entering_game,"entering world")
	var deadline := Time.get_ticks_msec()+45000
	while not failed and not ready_world() and Time.get_ticks_msec()<deadline:
		await process_frame
		if not scene.entering_game and not scene.state.ready: break
	if check(ready_world(),"local world, all sections uploaded and SDFGI enabled"):
		await capture("ready.png")
		check(ready_world() and scene.captured and not scene._owns_pointer,"still connected with virtual controls")
	else:
		print("STARTUP_FAILED ",scene.state.status)
	scene.set_process(false)
	await leave()
	check(FileAccess.file_exists(folder.path_join("world3d.bin")) and not scene.state.local_error,"saved and closed")
	await finish_startup()

func finish_startup() -> void:
	RenderingServer.frame_post_draw.disconnect(observe_draw)
	scene.queue_free()
	await process_frame
	print("STARTUP_RESULT=","FAIL" if failed else "PASS")
	quit(1 if failed else 0)
