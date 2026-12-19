extends "res://tests/streaming_performance.gd"
## For the 60 FPS diagnostic pass --max-fps 60 before --script and
## -- --diagnostic-60 afterwards. Append --smoke for the short route.
## PASS describes only the recorded exposure. Guard recovery is not full 2 km coverage.

const MAX_RAW_BYTES := 48 * 1024 * 1024
const FarView = preload("res://src/distant_view.gd")
const Plants = preload("res://src/vegetation_view.gd")
const HEARTBEAT_MS := 5000
const MAX_MARKERS := 1024
var journal: FileAccess
var stage := ""
var marker_count := 0
var next_mark := 0
var smoke := false
var moving_ms := 0
var session_id := -1
var worst_interval := 0.0
var flight_action := ""

func mark(event: String) -> void:
	if marker_count >= MAX_MARKERS:
		check(false, "journal limit reached")
		return
	var far: Dictionary = scene.distant.stats()
	var now := Time.get_ticks_msec()
	var row := {
		"event":event, "stage":stage, "ms":now, "unix":Time.get_unix_time_from_system(),
		"window_focus":root.has_focus(), "synthetic_action":flight_action,
		"frame":Engine.get_process_frames(), "phase_frames":samples.frame.size(),
		"worst_interval_ms":worst_interval, "generation":scene.state.get("generation"),
		"position":str(scene.state.get("body_position")), "loaded":scene.state.get("loaded_sections"),
		"pending":scene.terrain_pending.size(), "near":scene.terrain_nodes.size(),
		"near_updates":phase.near_updates, "far_updates":phase.far_updates,
		"gi_pending":scene._gi_pending, "gi_resets":scene.gi_resets,
		"epoch":far.stream.get("epoch"), "center":str(far.stream.get("center")),
		"guard":far.finest_guard_ready, "coverage":far.coverage_ratio,
		"roots":far.roots_covered, "total_roots":far.roots_total,
		"far":far.nodes, "vertices":far.vertices, "stale":far.stale_results,
		"fallback":far.fallback_nodes, "expired":far.fallback_expired,
		"raw_bytes":far.stream.get("raw_bytes",0), "nodes":get_node_count(),
		"static_bytes":OS.get_static_memory_usage(),
		"video_bytes":RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_VIDEO_MEM_USED),
		"errors":report.errors.size()
	}
	if marker_count == 0: row["config"] = report.config
	journal.store_line(JSON.stringify(row))
	journal.flush()
	check(journal.get_error()==OK, "journal write failed")
	marker_count += 1
	next_mark = now+HEARTBEAT_MS
	worst_interval = 0.0

func start_stage(name: String) -> void:
	stage = name
	begin()

func begin() -> void:
	super.begin()
	phase.merge({"peak_static_bytes":0,"peak_nodes":0,"peak_far_nodes":0,"peak_raw_bytes":0,
		"peak_vertices":0,"errors_before":report.errors.size()})
	mark("begin")

func frame() -> void:
	# A window focus change clears held actions. Drive the test's virtual
	# controls again without asking Windows for focus or recapturing its cursor.
	if not flight_action.is_empty():
		scene.focused = true
		scene.captured = true
		Input.action_press(flight_action)
		Input.action_press("sprint")
	await super.frame()
	var far := scene.distant
	var veg := scene.vegetation
	var raw := int(far.snapshot.get("raw_bytes",0))
	check(far.nodes.size()<=FarView.MAX_NODES and far.vertices<=FarView.MAX_VERTICES and far.uploads_last_frame<=1,"far mesh budget")
	check(far.raw_tiles.size()<=FarView.MAX_NODES and raw<=MAX_RAW_BYTES,"far cache budget")
	check(far.fallback.size()<=FarView.MAX_FALLBACK_SECTIONS and far.fallback_vertices<=FarView.MAX_FALLBACK_VERTICES,"fallback budget")
	check(veg.instances<=Plants.MAX_INSTANCES and veg.batches.size()<=Plants.MAX_BATCHES,"vegetation budget")
	check(scene.terrain_nodes.size()<=392 and scene.terrain_uploaded.size()<=392,"near node budget")
	phase.peak_raw_bytes = maxi(phase.peak_raw_bytes,raw)
	phase.peak_nodes = maxi(phase.peak_nodes,get_node_count())
	phase.peak_static_bytes = maxi(phase.peak_static_bytes,OS.get_static_memory_usage())
	phase.peak_far_nodes = maxi(phase.peak_far_nodes,far.nodes.size())
	phase.peak_vertices = maxi(phase.peak_vertices,far.vertices)
	worst_interval = maxf(worst_interval,samples.frame.back())
	if Time.get_ticks_msec()>=next_mark: mark("tick")

func finish(name: String) -> void:
	super.finish(name)
	if name.ends_with("_startup"):
		check(scene.state.generation>session_id and phase.meshes>0 and phase.far_updates>0,name+" missing fresh world")
	phase.passed = report.errors.size()==phase.errors_before
	mark("pass" if phase.passed else "fail")

func recovered() -> bool:
	if not near_ready() or scene._gi_pending or not scene.distant.fallback.is_empty(): return false
	var pos: Vector3 = scene.state.body_position
	var center := Vector2i(floori(pos.x/16.0),floori(pos.z/16.0))
	var stream: Dictionary = scene.distant.snapshot
	return stream.get("generation",-1)==session_id and stream.get("epoch",0)>0 and stream.get("center")==center and scene.distant.stats().finest_guard_ready

func recover(name: String, target: Vector3, jump := false) -> bool:
	start_stage(name)
	if jump:
		while Time.get_ticks_msec()-phase.start<600: await frame()
		mark("before_tp "+str(target))
		scene.bridge.send_chat("/tp %s %s %s"%[target.x,target.y,target.z])
	var ready := false
	var next_probe := 0
	while Time.get_ticks_msec()-phase.start<90000 and report.errors.is_empty():
		await frame()
		if not scene.state.ready or scene.state.generation!=session_id: break
		if Time.get_ticks_msec()<next_probe: continue
		next_probe = Time.get_ticks_msec()+100
		if scene.state.body_position.distance_to(target)<0.5 and recovered():
			ready = true
			break
	check(ready,name+" destination, guard or cleanup timeout")
	finish(name)
	return report.errors.is_empty()

func rapid_return(prefix: String, site: Vector3) -> void:
	# Render and pump the real session throughout. Wait for the authoritative
	# position at the river, but deliberately do not drain its mesh queue.
	start_stage(prefix+"river_turn")
	var epoch: int = scene.distant.snapshot.epoch
	var river := Vector3(-63.5,29,151.5)
	mark("before_tp "+str(river))
	scene.bridge.send_chat("/tp -63.5 29 151.5")
	var acknowledged := false
	while Time.get_ticks_msec()-phase.start<15000 and report.errors.is_empty():
		await frame()
		if not scene.state.ready or scene.state.generation!=session_id: break
		if scene.state.body_position.distance_to(river)<0.1:
			acknowledged = true
			mark("river_ack")
			break
	check(acknowledged,prefix+" river teleport failed")
	finish(stage)
	if not report.errors.is_empty(): return
	if await recover(prefix+"return",site,true):
		check(scene.distant.snapshot.epoch>epoch,prefix+" stale epoch after return")

func fly(name: String, direction: int) -> void:
	var action := "right" if direction>0 else "left"
	var start_x: float = scene.state.body_position.x
	start_stage(name)
	flight_action = action
	var duration := 5000 if smoke else 30000
	var started := Time.get_ticks_msec()
	while Time.get_ticks_msec()-started<duration and report.errors.is_empty():
		await frame()
		check(scene.state.ready and scene.state.connected and scene.state.flying and scene.state.generation==session_id,name+" lost flight")
	flight_action = ""
	scene.focused = root.has_focus()
	Input.action_release(action)
	Input.action_release("sprint")
	phase.moving_ms = Time.get_ticks_msec()-started
	moving_ms += phase.moving_ms
	var end_x: float = scene.state.body_position.x
	phase.distance = direction*(end_x-start_x)
	phase.boundaries = absi(floori(end_x/16.0)-floori(start_x/16.0))
	check(phase.distance>=duration*0.006 and phase.boundaries>=2 and phase.near_updates>0 and phase.meshes>0,name+" missing motion or streaming")
	finish(name)

func explore(prefix: String, site: Vector3) -> void:
	scene.pitch = -0.55
	scene.yaw = 0.0
	start_stage(prefix+"flight_enable")
	scene.bridge.send_chat("/fly on")
	while Time.get_ticks_msec()-phase.start<10000 and not scene.state.flying: await frame()
	check(scene.state.flying,prefix+" flight not enabled")
	finish(stage)
	if not report.errors.is_empty(): return
	if not await recover(prefix+"arrival",site,true): return
	await rapid_return(prefix,site)
	if not report.errors.is_empty(): return
	# Reverse without waiting for uploads, then continue beyond the previous turn.
	for i in range(2 if smoke else 10):
		await fly(prefix+"leg_%02d"%i,-1 if i%3==1 else 1)
		if not report.errors.is_empty(): return
	start_stage(prefix+"brake")
	for i in 60: await frame()
	finish(stage)
	if not await recover(prefix+"drain",scene.state.body_position): return
	if not await recover(prefix+"observe_site",site,true): return
	start_stage(prefix+"observe")
	var duration := 3000 if smoke else 30000
	while Time.get_ticks_msec()-phase.start<duration and report.errors.is_empty():
		await frame()
		check(near_ready() and scene.state.generation==session_id and scene.state.body_position.distance_to(site)<0.5,"stationary world changed")
	check(recovered(),prefix+" stationary guard missing")
	finish(stage)

func session(prefix: String, site: Vector3) -> void:
	stage = prefix+"startup"
	scene._singleplayer()
	if await settle(stage,Vector3.INF,true):
		session_id = scene.state.generation
		if report.errors.is_empty(): await explore(prefix,site)
	stage = prefix+"disconnect"
	mark("before_leave")
	# IDs do not keep CPU-side resources alive. Include empty meshes and
	# temporary coverage, and exclude intentionally cached vegetation assets.
	var resources := {}
	for meshes in [scene.terrain_nodes,scene.distant.nodes]:
		for node: MeshInstance3D in meshes.values():
			resources[node.mesh.get_instance_id()] = true
	for entry in scene.distant.fallback.values():
		resources[entry.node.mesh.get_instance_id()] = true
	for batch in scene.vegetation.batches.values():
		resources[batch.node.multimesh.get_instance_id()] = true
	await leave(stage)
	await frame()
	var far := scene.distant
	phase.resources_at_leave = resources.size()
	phase.resources_retained = 0
	for id in resources:
		if is_instance_id_valid(id): phase.resources_retained += 1
	check(phase.resources_at_leave>0 and phase.resources_retained==0,"world mesh or MultiMesh references survived disconnect")
	check(not scene.state.local_running and not scene.state.local_error and not scene.state.shutdown_pending,"local server shutdown failed")
	check(scene.near_stats.is_empty() and scene.near_timings.is_empty(),"near worker state retained")
	check(scene.terrain_root.get_child_count()==0 and far.fallback_root.get_child_count()==0 and far.get_child_count()==1,"retired GPU nodes remain in tree")
	check(far.snapshot.is_empty() and far.raw_tiles.is_empty() and far.active.is_empty() and far.uploaded_sections.is_empty() and far.vertices==0,"far cache retained")
	check(scene.vegetation.sections.is_empty() and scene.vegetation.pending.is_empty() and scene.entities.is_empty() and scene.item_nodes.is_empty(),"scene retained")
	check(FileAccess.file_exists(folder.path_join("world3d.bin")),"missing save")
	finish(stage)

func run() -> void:
	smoke = "--smoke" in OS.get_cmdline_user_args()
	folder = ProjectSettings.globalize_path("res://../target/v8-stability/%d-%d"%[Time.get_unix_time_from_system(),OS.get_process_id()])
	print("STABILITY_PATH=",folder)
	if DirAccess.dir_exists_absolute(folder) or DirAccess.make_dir_recursive_absolute(folder)!=OK:
		quit(1)
		return
	journal = FileAccess.open(folder.path_join("events.jsonl"),FileAccess.WRITE)
	if not journal:
		quit(1)
		return
	# client/src/local_server.rs binds loopback port zero independently per start.
	var paths := {"SAVE":"world3d.bin","IDENTITY":"client.uuid","CERT":"cert.der","SETTINGS":"settings.cfg"}
	for key in paths:
		var variable: String = "EXA_"+key+"_PATH"
		var path := folder.path_join(paths[key])
		OS.set_environment(variable,path)
		if OS.get_environment(variable)!=path:
			quit(1)
			return
	root.size = Vector2i(1280,800)
	# The engine consumes --max-fps before get_cmdline_args() on Windows.
	var uncapped := "--uncapped" in OS.get_cmdline_user_args()
	var diagnostic := "--diagnostic-60" in OS.get_cmdline_user_args()
	var required_cap := 60 if diagnostic else (0 if uncapped else 120)
	Engine.max_fps = required_cap
	print("STABILITY_CAP=",Engine.max_fps)
	check(not diagnostic or (not uncapped and AudioServer.get_driver_name()=="Dummy"),"invalid diagnostic flags or audio")
	DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
	scene = MeasuredWorld.new()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	scene.hud.menu.loading_settings = true
	RenderingServer.viewport_set_measure_render_time(root.get_viewport_rid(),true)
	report.config = {"smoke":smoke,"adapter":RenderingServer.get_video_adapter_name(),
		"renderer":RenderingServer.get_current_rendering_method(),"driver":RenderingServer.get_current_rendering_driver_name(),
		"engine":Engine.get_version_info().string,"viewport":str(root.size),"cap":Engine.max_fps,
		"vsync":DisplayServer.window_get_vsync_mode(),"sdfgi":scene.environment.sdfgi_enabled,
		"msaa":root.msaa_3d,"v7":scene.v7_enabled,"dll_sha256":FileAccess.get_sha256("res://bin/debug/exa_godot.dll")}
	check(report.config.renderer=="forward_plus" and report.config.driver=="vulkan" and report.config.sdfgi and scene.v7_enabled and root.msaa_3d==Viewport.MSAA_4X and root.size==Vector2i(1280,800),"unexpected renderer")
	check(report.config.cap==required_cap and report.config.vsync==DisplayServer.VSYNC_DISABLED,"unexpected frame limit")
	check(scene.hud.menu.quality.selected==2 and scene.sun.directional_shadow_max_distance==100 and scene.hud.menu.particles.selected==2,"expected high preset")
	if report.errors.is_empty(): await session("first_",Vector3(64.5,110,32.5))
	if report.errors.is_empty(): await session("reconnect_",Vector3(-200.5,110,300.5))
	report.moving_ms = moving_ms
	check(moving_ms>=(20000 if smoke else 600000),"movement time incomplete")
	journal.close()
	report.passed = report.errors.is_empty()
	var file := FileAccess.open(folder.path_join("metrics.json"),FileAccess.WRITE)
	if file:
		file.store_string(JSON.stringify(report))
		file.flush()
		check(file.get_error()==OK,"metrics write failed")
		file.close()
	else: check(false,"metrics open failed")
	scene.queue_free()
	await process_frame
	print("STABILITY_RESULT=", "PASS" if report.errors.is_empty() else "FAIL", " moving_ms=",moving_ms," smoke=",smoke)
	quit(0 if report.errors.is_empty() else 1)
