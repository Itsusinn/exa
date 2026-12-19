extends SceneTree
## Run with the real viewport. Only the main node is stepped manually, once
## per frame. Children (including vegetation and actors) still tick normally.
class MeasuredWorld extends "res://src/main.gd":
	var terrain_usec := 0
	var meshes := 0
	var mesh_usec := 0
	var gi_resets := 0
	# Keep the metrics key. Count actual post-stream activations only.
	func _resume_static_gi() -> void:
		var was_enabled := environment.sdfgi_enabled
		super._resume_static_gi()
		if not was_enabled and environment.sdfgi_enabled: gi_resets += 1

	func expected_gi() -> bool:
		return hud.gi_toggle.button_pressed and not (_gi_pending and state.get("ready",false))
	func _mesh(data: Dictionary) -> ArrayMesh:
		var start := Time.get_ticks_usec()
		var result := super._mesh(data)
		mesh_usec += Time.get_ticks_usec()-start
		if result.get_surface_count() > 0: meshes += 1
		return result
	func _rebuild_terrain() -> void:
		var start := Time.get_ticks_usec()
		super._rebuild_terrain()
		terrain_usec = Time.get_ticks_usec()-start

const SEGMENTS := ["dirty","select","geometry","mesh","nodes","distant_sync","distant_upload","equipment","upload"]
var scene: MeasuredWorld
var report := {"phases":{}, "errors":[], "max_updates":0, "max_pending":0}
var folder: String
var samples := {}
var phase := {}
var previous := 0
var actors := []

func _initialize() -> void: call_deferred("run")

func check(ok: bool, reason: String) -> void:
	if not ok and not report.errors.has(reason):
		report.errors.append(reason)
		push_error(reason)

func stats(values: Array) -> Dictionary:
	if values.is_empty(): return {"count":0}
	values.sort()
	var result := {"count":values.size(),"max_ms":values.back()}
	for p in [50,95,99]: result["p%d_ms"%p] = values[int(values.size()*p/100.0)]
	for ms in [2,16.67,33.3,50,100]:
		var n := 0
		for v in values:
			if v > ms: n += 1
		result["over_%sms"%("33" if ms==33.3 else str(ms))] = n
	return result

func begin() -> void:
	scene.gi_resets = 0
	samples = {"near_queue":[],"near_work":[],"near_ready_wait":[],"cpu":[],"terrain":[],"frame":[],"viewport_cpu":[],"viewport_gpu":[],"upload":[],"mesh":[],"vegetation_upload":[]}
	for key in SEGMENTS:
		samples["terrain_"+key] = []
		samples["nonempty_"+key] = []
	phase = {"peak_outstanding":0,"peak_near_ready":0,"peak_near_running_or_queued":0,"peak_far_pending":0,"peak_pending":0,"near_updates":0,"far_updates":0,"meshes":0,"peak_batches":0,"peak_instances":0,"peak_fallback":0,"peak_video_bytes":0,"drain_ms":-1,"start":Time.get_ticks_msec()}

func frame() -> void:
	var start := Time.get_ticks_usec()
	var delta := (start-previous)/1000000.0 if previous else 0.0
	previous = start
	scene.terrain_usec = 0
	scene.mesh_usec = 0
	scene.meshes = 0
	scene._process(delta)
	samples.cpu.append((Time.get_ticks_usec()-start)/1000.0)
	for entry in actors:
		entry.data.position.x = entry.x+0.35*sin((start-phase.start*1000)/350000.0)
		entry.node.sync_actor(entry.data)
	var pending := scene.terrain_pending.size()
	var updates := scene.terrain_updates_last_frame
	report.max_updates = maxi(report.max_updates,updates)
	report.max_pending = maxi(report.max_pending,pending)
	check(updates<=2 and pending<=392,"terrain scheduling limit")
	if scene.state.ready:
		var near := scene.near_stats
		check(near.ready>=0 and near.ready<=near.outstanding,"near ready slots")
		check(near.error.is_empty() and near.pending==pending and near.air<=392 and near.outstanding<=2,"near worker state or bounds")
		check(scene.terrain_total_updates_last_frame<=2 and scene.near_timings.size()==updates,"shared upload budget")
		phase.peak_near_ready = maxi(phase.peak_near_ready,near.ready)
		phase.peak_near_running_or_queued = maxi(phase.peak_near_running_or_queued,near.outstanding-near.ready)
		phase.peak_outstanding = maxi(phase.peak_outstanding,near.outstanding)
		phase.peak_far_pending = maxi(phase.peak_far_pending,scene.distant.snapshot.get("pending",0))
		for timing in scene.near_timings:
			samples.near_queue.append(timing.x/1000.0)
			samples.near_work.append(timing.y/1000.0)
			samples.near_ready_wait.append(timing.z/1000.0)
	phase.peak_pending = maxi(phase.peak_pending,pending)
	phase.near_updates += updates
	phase.far_updates += scene.distant.uploads_last_frame
	phase.meshes += scene.meshes
	if updates or pending: phase.drain_ms = -1
	if phase.drain_ms < 0 and phase.near_updates and near_ready():
		phase.drain_ms = Time.get_ticks_msec()-phase.start
	samples.terrain.append(scene.terrain_usec/1000.0)
	for key in SEGMENTS:
		var ms := float(scene.get("terrain_"+key+"_usec_last_frame"))/1000.0 if scene.state.ready else 0.0
		samples["terrain_"+key].append(ms)
		if scene.meshes: samples["nonempty_"+key].append(ms)
	if scene.meshes:
		samples.upload.append(scene.terrain_usec/1000.0)
		samples.mesh.append(scene.mesh_usec/1000.0)
	var veg := scene.vegetation
	phase.peak_batches = maxi(phase.peak_batches,veg.batches.size())
	phase.peak_instances = maxi(phase.peak_instances,veg.instances)
	phase.peak_fallback = maxi(phase.peak_fallback,scene.distant.fallback.size())
	phase.peak_video_bytes = maxi(phase.peak_video_bytes,RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_VIDEO_MEM_USED))
	await process_frame
	samples.frame.append((Time.get_ticks_usec()-start)/1000.0)
	check(scene.environment.sdfgi_enabled == scene.expected_gi(),"unexpected GI state after render")
	var rid := root.get_viewport_rid()
	samples.viewport_cpu.append(RenderingServer.viewport_get_measured_render_time_cpu(rid))
	samples.viewport_gpu.append(RenderingServer.viewport_get_measured_render_time_gpu(rid))
	if veg.uploads_last_frame: samples.vegetation_upload.append(veg.upload_usec_last_frame/1000.0)

func near_ready() -> bool:
	return scene.state.get("ready",false) and scene.state.loaded_sections==392 and scene.terrain_pending.is_empty() and scene.terrain_uploaded.size()==392

func finish(name: String) -> void:
	phase.elapsed_ms = Time.get_ticks_msec()-phase.start
	phase.erase("start")
	phase.frames = samples.frame.size()
	for key in samples: phase[key] = stats(samples[key])
	phase.upload_over_2ms_fraction = float(phase.upload.over_2ms)/phase.upload.count if phase.upload.count else null
	phase.distant = scene.distant.stats()
	phase.near_worker = scene.near_stats.duplicate()
	phase.far_pending = phase.distant.stream.get("pending",0)
	phase.distant.erase("stream")
	phase.distant.erase("active_keys")
	phase.vegetation = scene.vegetation.stats()
	phase.near_nodes = scene.terrain_nodes.size()
	phase.gi_resets = scene.gi_resets
	phase.gi_pending = scene._gi_pending
	phase.compact_poll = scene.distant.compact_poll
	phase.last_stamp = scene.distant.last_stamp
	check(scene.bridge.has_method("take_near_mesh"),"missing async near DLL")
	check(phase.compact_poll and scene.bridge.has_method("distant_fallback_priority"),"missing incremental DLL")
	if phase.far_updates>0: check(phase.last_stamp>=0,"missing incremental tile rows")
	if name=="flight": check(not phase.gi_resets,"ordinary flight reset GI")
	if near_ready():
		check(phase.near_nodes>0 and scene.distant.uploaded_sections.size()==392,name+" missing near geometry")
		for origin: Vector3i in scene.terrain_nodes:
			var node: MeshInstance3D = scene.terrain_nodes[origin]
			check(node.visible and node.mesh.get_surface_count()>0 and scene.bridge.has_chunk(origin),name+" missing or obsolete section")
		if phase.distant.finest_guard_ready:
			var center: Vector2i = scene.distant.snapshot.center
			for z in range(center.y-4,center.y+5):
				for x in range(center.x-4,center.x+5):
					var key := Vector3i(x*16,1,z*16)
					var near_complete: bool = scene.distant.near_counts.get(Vector2i(x,z),0)==8
					check(near_complete != scene.distant.active.has(key),name+" missing or duplicated guard")
	phase.preset = scene.hud.menu.quality.selected
	phase.sdfgi = scene.environment.sdfgi_enabled
	phase.msaa = root.msaa_3d
	phase.shadow_distance = scene.sun.directional_shadow_max_distance
	phase.position = str(scene.state.get("body_position"))
	report.phases[name] = phase
	print(name," ",phase.frames," frames, meshes ",phase.meshes," pending ",phase.peak_pending," drain ",phase.drain_ms," guard ",phase.distant.finest_guard_ready)

func settle(name: String, destination := Vector3.INF, guard := false, minimum_ms := 0) -> bool:
	begin()
	if destination.is_finite():
		scene.bridge.send_chat("/tp %s %s %s" % [destination.x,destination.y,destination.z])
	var deadline: int = phase.start+(90000 if guard else 30000)
	var ready := false
	while Time.get_ticks_msec()<deadline:
		await frame()
		if not near_ready() or not phase.near_updates or Time.get_ticks_msec()-phase.start<minimum_ms: continue
		if destination.is_finite() and scene.state.body_position.distance_to(destination)>0.1: continue
		if guard and (not scene.distant.nodes.size() or not scene.distant.stats().finest_guard_ready): continue
		ready = true
		break
	check(ready,name+" destination or queue timeout")
	for origin in scene.terrain_nodes:
		check(scene.bridge.has_chunk(origin),"unloaded terrain retained a node")
	finish(name)
	return ready

func leave(name: String) -> void:
	scene._leave_game(false)
	begin()
	while not scene.pending_action.is_empty() and Time.get_ticks_msec()-phase.start<15000: await frame()
	var clean: bool = scene.pending_action.is_empty() and scene.terrain_pending.is_empty() and scene.terrain_nodes.is_empty() and scene.terrain_uploaded.is_empty() and scene.distant.nodes.is_empty() and scene.distant.fallback.is_empty() and scene.vegetation.batches.is_empty() and not scene.state.connected
	check(clean,name+" retained world")
	report[name] = clean

func route() -> void:
	var combined := {"cpu":[],"terrain":[],"frame":[]}
	scene.pitch = -0.55
	var index := 0
	for destination in [Vector3(64.5,110,32.5),Vector3(80.5,110,32.5),Vector3(96.5,110,32.5),Vector3(-200.5,110,300.5)]:
		index += 1
		if not await settle("tp%d"%index,destination,false,2500): return
		check(phase.meshes>0,"empty teleport")
		for key in combined: combined[key].append_array(samples[key])
	report.frames = combined.frame.size()
	for key in combined: report[key] = stats(combined[key])
	var start_x: float = scene.state.body_position.x
	scene._focus_gained()
	scene.yaw = 0.0
	Input.action_press("right")
	Input.action_press("sprint")
	begin()
	while Time.get_ticks_msec()-phase.start<7000: await frame()
	Input.action_release("right")
	Input.action_release("sprint")
	phase.distance = scene.state.body_position.x-start_x
	finish("flight")
	report.flight = phase
	check(phase.distance>=60 and scene.state.connected and phase.near_updates>0 and phase.meshes>0,"accelerated flight or streaming failed")
	begin()
	for i in 150: await frame()
	while not near_ready() and Time.get_ticks_msec()-phase.start<30000: await frame()
	check(near_ready(),"flight queue did not drain")
	finish("recovery")
	await RenderingServer.frame_post_draw
	root.get_texture().get_image().save_png(folder.path_join("world.png"))
	# Preserve the original 150-frame measurement and screenshot. A final
	# predicted step can cross another boundary after input is released.
	if not phase.distant.finest_guard_ready:
		begin()
		while Time.get_ticks_msec()-phase.start<90000:
			await frame()
			if near_ready() and scene.distant.stats().finest_guard_ready: break
		finish("guard_recovery")
		check(near_ready() and phase.distant.finest_guard_ready,"guard did not recover after stopping")

func run() -> void:
	var label := preload("res://src/app_config.gd").environment("PERF_LABEL").validate_filename()
	if label.is_empty(): label = "current"
	folder = ProjectSettings.globalize_path("res://../target/v8-final/%s-%d-%d"%[label,Time.get_unix_time_from_system(),OS.get_process_id()])
	DirAccess.make_dir_recursive_absolute(folder)
	print("STREAMING_PERFORMANCE_PATH=",folder)
	for key in ["SAVE","IDENTITY","CERT","SETTINGS"]:
		OS.set_environment("EXA_"+key+"_PATH",folder.path_join({"SAVE":"world3d.bin","IDENTITY":"client.uuid","CERT":"cert.der","SETTINGS":"settings.cfg"}[key]))
	root.size = Vector2i(1280,800)
	# Godot consumes --max-fps before get_cmdline_args(). Use a user
	# argument to opt into the slower diagnostic before creating the scene.
	var required_cap := 60 if "--diagnostic-60" in OS.get_cmdline_user_args() else 120
	if required_cap == 60 or "--max-fps" not in OS.get_cmdline_args():
		Engine.max_fps = required_cap
	print("BENCHMARK_CAP=",Engine.max_fps)
	if "--disable-vsync" not in OS.get_cmdline_args(): DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
	scene = MeasuredWorld.new()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	scene.hud.menu.loading_settings = true
	check(scene.hud.menu.quality.selected==2 and scene.sun.directional_shadow_max_distance==100 and scene.hud.menu.particles.selected==2,"expected high preset")
	RenderingServer.viewport_set_measure_render_time(root.get_viewport_rid(),true)
	report.merge({"label":label,"seed":12345,"renderer":RenderingServer.get_current_rendering_method(),"adapter":RenderingServer.get_video_adapter_name(),"engine":Engine.get_version_info().string,"viewport":str(root.size),"sdfgi":scene.environment.sdfgi_enabled,"msaa":root.msaa_3d,"cap":Engine.max_fps,"vsync":DisplayServer.window_get_vsync_mode(),"dll_sha256":FileAccess.get_sha256("res://bin/debug/exa_godot.dll"),"build":"just build / dev","v7":scene.v7_enabled})
	check(report.renderer=="forward_plus" and report.sdfgi and report.v7 and root.msaa_3d==Viewport.MSAA_4X and report.cap==required_cap and report.vsync==DisplayServer.VSYNC_DISABLED and root.size==Vector2i(1280,800),"unexpected rendering configuration")
	if not report.errors.is_empty():
		print(report)
		quit(1)
		return
	scene._singleplayer()
	if await settle("startup"):
		var generation: int = scene.state.generation
		scene.bridge.send_chat("/fly on")
		begin()
		for i in 150: await frame()
		finish("warmup")
		await route()
		await leave("disconnect_clean")
		scene._singleplayer()
		if await settle("reconnect",Vector3.INF,true):
			check(scene.state.generation!=generation and phase.meshes>0 and phase.far_updates>0,"missing fresh session work")
		await leave("shutdown_clean")
	report.passed = report.errors.is_empty()
	var file := FileAccess.open(folder.path_join("metrics.json"),FileAccess.WRITE)
	file.store_string(JSON.stringify(report,"\t"))
	file.close()
	print("STREAMING_PERFORMANCE=",JSON.stringify(report))
	scene.queue_free()
	await process_frame
	quit(0 if report.passed else 1)
