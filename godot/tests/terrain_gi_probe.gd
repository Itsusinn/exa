extends "res://tests/streaming_performance.gd"
## One isolated Forward+ session per run. Track ArrayMesh lifetime on the CPU.
## Neither object death nor Godot memory counters tell us when Vulkan frees VRAM.
class ProbeWorld extends MeasuredWorld:
	var baseline := ""
	var watched := {}
	var tracking := false
	var resets := 0

	# Preserve pre-optimization and always-on controls only in the probe.
	func expected_gi() -> bool:
		if not baseline.is_empty(): return hud.gi_toggle.button_pressed
		return super.expected_gi()

	func _sync_static_gi() -> void:
		if baseline.is_empty():
			var before := gi_resets
			super._sync_static_gi()
			resets += gi_resets - before
			return
		var feet: Vector3 = state.body_position
		if feet.distance_squared_to(_gi_position) >= 256.0:
			_stop_gi_fill()
			_gi_pending = true
		_gi_position = feet
		if not _gi_pending or not _gi_destination_ready(feet): return
		_gi_pending = false
		if baseline == "legacy":
			RenderingServer.frame_pre_draw.connect(_legacy_reset, CONNECT_ONE_SHOT)

	func _legacy_reset() -> void:
		environment.sdfgi_enabled = false
		resets += 1
		RenderingServer.frame_post_draw.connect(_resume_static_gi, CONNECT_ONE_SHOT)

	func _mesh(data: Dictionary) -> ArrayMesh:
		var result := super._mesh(data)
		if tracking and result.get_surface_count() > 0:
			watched[result.get_instance_id()] = true
		return result

var world: ProbeWorld
var trace: FileAccess
var mode := ""
var stage := "spawn"
var sequence := 0
var removed := [0,0,0]
var outgoing := {}
var held: Array[Resource] = []
var flora_exits := 0
var previous_resets := 0
var peak_held := 0
var cap := 60

func on_removed(node: Node) -> void:
	if node is MultiMeshInstance3D and node.name.begins_with("Vegetation_"):
		flora_exits += 1
		if mode == "flora": held.append(node.multimesh)

func on_exit(node: Node, group: int) -> void:
	if node is MeshInstance3D and node.mesh:
		removed[group] += 1
		# Reparenting into fallback emits exit too. Keep only deleted nodes.
		if mode == "paced": outgoing[node.get_instance_id()] = node.mesh

func frame() -> void:
	sequence += 1
	if sequence % 15 == 1 or (world._gi_pending and world.terrain_pending.size() <= 2):
		trace.flush()
	for i in mini(4,held.size()): held.pop_front()
	await super.frame()
	for id in outgoing:
		if not is_instance_id_valid(id): held.append(outgoing[id])
	outgoing.clear()
	peak_held = maxi(peak_held,held.size())
	check(peak_held <= 2048,"unbounded hold")
	var dead := 0
	for id in world.watched.keys():
		if not is_instance_id_valid(id):
			world.watched.erase(id)
			dead += 1
	var reset := world.resets - previous_resets
	previous_resets = world.resets
	trace.store_csv_line(PackedStringArray([sequence,Time.get_ticks_msec(),stage,
		world.terrain_nodes.size(),world.distant.nodes.size(),world.distant.fallback.size(),
		world.vegetation.batches.size(),world.terrain_pending.size(),
		removed[0],removed[1],removed[2],dead,held.size(),world.watched.size(),
		reset,int(world._gi_pending),world._gi_frame,samples.frame.back(),
		samples.viewport_gpu.back(),world.terrain_usec,
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_VIDEO_MEM_USED),
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_BUFFER_MEM_USED),
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TEXTURE_MEM_USED),
		flora_exits,int(world.environment.sdfgi_enabled)]))
	flora_exits = 0
	if reset or dead > 8 or removed[0]+removed[1]+removed[2] > 8: trace.flush()
	removed.fill(0)

func route() -> void:
	if not await settle("spawn"): return
	world.bridge.send_chat("/fly on")
	stage = "warmup"
	for i in 150: await frame()
	check(world.state.flying,"flight")
	world.pitch = -0.2
	world.yaw = 0
	stage = "guard"
	if not await settle(stage,Vector3(64.5,110,32.5),true): return
	stage = "vista"
	trace.flush()
	for i in 480: await frame()
	check(world.resets == (0 if mode in ["off","continuous"] else 2),"unexpected GI resets")
	check(world.environment.sdfgi_enabled == (mode != "off"),"unexpected GI state")
	check(held.is_empty(),"mesh hold did not drain at vista")

func run() -> void:
	mode = OS.get_environment("EXA_PROBE_MODE")
	if mode not in ["off","continuous","normal","paced","flora","delayed","legacy"] or RenderingServer.get_current_rendering_method() != "forward_plus":
		push_error("Set EXA_PROBE_MODE and use Forward+")
		quit(2)
		return
	if Engine.max_fps == 120: cap = 120
	folder = ProjectSettings.globalize_path("res://../target/terrain-gi/%s-%d-%d-%d" % [mode,cap,Time.get_unix_time_from_system(),OS.get_process_id()])
	DirAccess.make_dir_recursive_absolute(folder)
	for key in ["SAVE","IDENTITY","CERT","SETTINGS"]:
		OS.set_environment("EXA_"+key+"_PATH",folder.path_join({"SAVE":"world3d.bin","IDENTITY":"client.uuid","CERT":"cert.der","SETTINGS":"settings.cfg"}[key]))
	trace = FileAccess.open(folder.path_join("frames.csv"),FileAccess.WRITE)
	trace.store_line("frame,time_ms,stage,near,far,fallback,batches,pending,near_exit,far_exit,fallback_exit,dead,held,live,reset,waiting,fill,interval_ms,gpu_ms,terrain_us,video,buffer,texture,flora_exit,gi")
	print("PROBE ",folder," ",RenderingServer.get_video_adapter_name()," cap=",cap)
	root.size = Vector2i(1280,800)
	Engine.max_fps = cap
	world = ProbeWorld.new()
	scene = world
	root.add_child(world)
	current_scene = world
	world.set_process(false)
	world.set_process_input(false)
	world.set_process_unhandled_input(false)
	world.hud.menu.loading_settings = true
	if mode in ["legacy","continuous"]: world.baseline = mode
	if mode == "off": world.hud.gi_toggle.button_pressed = false
	check(root.msaa_3d == Viewport.MSAA_4X and world.sun.directional_shadow_max_distance == 100 and world.v7_enabled,"unexpected quality")
	RenderingServer.viewport_set_measure_render_time(root.get_viewport_rid(),true)
	world.terrain_root.child_exiting_tree.connect(on_exit.bind(0))
	world.distant.child_exiting_tree.connect(on_exit.bind(1))
	world.distant.fallback_root.child_exiting_tree.connect(on_exit.bind(2))
	node_removed.connect(on_removed)
	world.tracking = true
	world._singleplayer()
	await route()
	stage = "disconnect"
	await leave("clean")
	stage = "drain"
	for i in 560:
		await frame()
		if i >= 30 and held.is_empty() and world.watched.is_empty(): break
	check(held.is_empty() and world.watched.is_empty(),"mesh references retained")
	trace.close()
	node_removed.disconnect(on_removed)
	print("PROBE_END mode=",mode," resets=",world.resets," held_peak=",peak_held," live=",world.watched.size()," errors=",report.errors)
	world.queue_free()
	await process_frame
	quit(0 if report.errors.is_empty() else 1)
