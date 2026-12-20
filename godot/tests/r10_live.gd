extends SceneTree
## Live R6 only. Observe the ordinary SceneTree between _process and draw.
const PROFILE := "r10-live-r6-v1"
var tour
var scene: Node3D
var out := ""
var capture := false
var steps: Array
var cells: Array[Vector3i] = []
var origins: Array[Vector3i] = []
var eye: Vector3
var phase := "boot"
var frames: FileAccess
var row := {}
var count := 0
var action := {}
var report := {"profile":PROFILE,"passed":false,"events":[],"views":[],"startup":_anchor()}
var failed := false

func _anchor() -> Dictionary:
	var start := Time.get_ticks_usec()
	var unix := Time.get_unix_time_from_system()
	return {"before_us":start,"unix_us":roundi(unix*1000000.0),"after_us":Time.get_ticks_usec()}

func _initialize() -> void:
	auto_accept_quit = false
	DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS,true)
	call_deferred("_run")

func _isolated() -> bool:
	return DisplayServer.window_get_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS) \
		and scene._scripted_input and not scene._owns_pointer and Input.mouse_mode == Input.MOUSE_MODE_VISIBLE

func _virtual() -> bool:
	return _isolated() and scene.focused and scene._pointer == scene.Pointer.VIRTUAL

func _fail(reason: String) -> bool:
	if failed: return false
	failed = true
	report.error = phase + " " + reason
	if is_instance_valid(scene): report.status = scene.state.get("status","")
	push_error(report.error)
	_finish(false)
	return false

func _finish(ok: bool) -> void:
	if tour: tour.close()
	if frames:
		RenderingServer.frame_pre_draw.disconnect(_pre)
		RenderingServer.frame_post_draw.disconnect(_post)
		frames.close()
	report.finished = _anchor()
	report.frames = count
	report.passed = ok
	if not out.is_empty():
		var file := FileAccess.open(out+"/result.json",FileAccess.WRITE)
		file.store_string(JSON.stringify(report,"\t",true,true))
		file.close()
	if ok: print("R10_LIVE PASS")
	quit(0 if ok else 1)

func _event(label: String) -> void:
	report.events.append({"label":label,"time":_anchor(),"frame":count,"generation":scene.state.generation})
	print("LIVE ",label," ",count," ",phase)

func _run() -> void:
	var args := OS.get_cmdline_user_args()
	var desktop := OS.get_environment("EXA_R10_DESKTOP")
	if args.size()!=3 or args[2] not in ["live-capture","live-no-readback","live-long-capture","live-long-no-readback"] or not desktop.begins_with("exa-r10-"):
		_fail("isolated launcher required")
		return
	var dir := args[0].replace("\\","/").simplify_path()
	var target := ProjectSettings.globalize_path("res://../target").simplify_path().trim_suffix("/")
	var tag := dir.get_file().trim_prefix("r10-live-")
	if dir.get_base_dir()!=target or dir.get_file()!="r10-live-"+tag or tag.length()!=32 or not tag.is_valid_hex_number(false):
		_fail("run path")
		return
	var paths := {"SAVE":"world3d.bin","CERT":"cert.der","SETTINGS":"settings.cfg","IDENTITY":"client.uuid"}
	for key in paths:
		var path := OS.get_environment("EXA_"+key+"_PATH").replace("\\","/")
		if path!=dir+"/user/"+paths[key] or FileAccess.file_exists(path)!=(key=="SAVE"):
			_fail("unexpected "+key)
			return
	var route := dir+"/route.json"
	if FileAccess.get_sha256(route)!=args[1] or DirAccess.make_dir_absolute(dir+"/out")!=OK:
		_fail("route or reused output")
		return
	out = dir+"/out"
	var data: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(route))
	steps = data.steps
	if args[2].begins_with("live-long-"):
		tour = load("res://tests/r10_live_tour.gd").new(self,data)
		report.profile = "r10-live-r6-long-v1"
	if data.profile!=report.profile or steps.size()!=3:
		_fail("wrong route")
		return
	eye = Vector3(steps[0].eye[0],steps[0].eye[1],steps[0].eye[2])
	for i in [1,2]:
		var voxel: Array = steps[i].edit.voxel
		var p := Vector3i(voxel[0],voxel[1],voxel[2])
		cells.append(p)
		origins.append((p/16)*16)
	report.merge({"desktop":desktop,"pid":OS.get_process_id(),"fingerprint":data.fingerprint,"route_sha256":args[1],"mode":args[2]})
	capture = args[2].ends_with("-capture")
	scene = load("res://scenes/main.tscn").instantiate()
	if not _isolated():
		_fail("pointer before ready")
		return
	root.add_child(scene)
	current_scene = scene
	if not _isolated() or not scene.hud.gi_toggle.button_pressed:
		_fail("unexpected initial GI or pointer")
		return
	scene.hud.menu.set_quality("high")
	scene.hud.fov_slider.value = steps[0].fov
	report.graphics = _graphics()
	if not _isolated() or not _quality():
		_fail("presentation "+str(report.graphics))
		return
	frames = FileAccess.open(out+"/frames.jsonl",FileAccess.WRITE)
	RenderingServer.frame_pre_draw.connect(_pre)
	RenderingServer.frame_post_draw.connect(_post)
	create_timer(2400 if tour else 210).timeout.connect(func(): _fail("watchdog"))
	if not await _enter(false): return
	var first: int = scene.state.generation
	if not await _view("before",0): return
	for i in 2:
		if not await _mine(i): return
		if not await _view(["left","right"][i],i+1): return
	if not await _close(): return
	if not await _enter(true): return
	if scene.state.generation<=first:
		_fail("stale generation")
		return
	if not await _view("reopen",2): return
	if not await _close(): return
	_finish(true)

func _graphics() -> Dictionary:
	return {"version":Engine.get_version_info().string,"display":DisplayServer.get_name(),
		"adapter":RenderingServer.get_video_adapter_name(),"driver":RenderingServer.get_current_rendering_driver_name(),
		"method":RenderingServer.get_current_rendering_method(),"api":RenderingServer.get_video_adapter_api_version(),
		"viewport":[root.size.x,root.size.y],"max_fps":Engine.max_fps,"audio":AudioServer.get_driver_name(),
		"msaa":root.msaa_3d,"taa":root.use_taa,"aa":root.screen_space_aa,"scale":root.scaling_3d_scale,
		"vsync":DisplayServer.window_get_vsync_mode(),"fov":scene.camera.fov,"gi":scene.hud.gi_toggle.button_pressed,
		"quality":scene.hud.menu.quality.selected,"shadows":scene.hud.menu.shadows.selected,"particles":scene.hud.menu.particles.selected}

func _quality() -> bool:
	var g := _graphics()
	return g.display=="Windows" and g.adapter==OS.get_environment("EXA_R10_ADAPTER") \
		and g.driver=="vulkan" and g.method=="forward_plus" and g.viewport==[1280,800] \
		and g.max_fps==120 and g.audio=="Dummy" and g.vsync==DisplayServer.VSYNC_DISABLED \
		and g.msaa==Viewport.MSAA_4X and not g.taa and g.aa==0 and g.scale==1.0 and g.fov==72 \
		and scene.camera.keep_aspect==Camera3D.KEEP_HEIGHT and g.gi and g.quality==2 and g.shadows==2 and g.particles==2 \
		and scene.v7_enabled and scene.v9_enabled and scene.v11_enabled and scene.vegetation.enabled \
		and scene.distant.enabled and scene.distant.compact_poll and scene.is_processing() and scene.hud.visible

func _wait(label: String, predicate: Callable, seconds := 25) -> bool:
	phase = label
	var end := Time.get_ticks_msec()+seconds*1000
	while not failed:
		await RenderingServer.frame_post_draw
		if failed: return false
		if predicate.call():
			_event(label)
			return true
		if Time.get_ticks_msec()>end: return _fail("timeout "+str(row))
	return false

func _enter(reopen: bool) -> bool:
	_event("restart" if reopen else "start")
	scene._singleplayer()
	if not await _wait("connected",_online): return false
	scene._focus_gained() # Application flag only. OS window remains NO_FOCUS.
	if not _virtual() or scene.state.flying: return _fail("flight or virtual input")
	scene.bridge.send_chat("/fly on")
	if not await _wait("flight",func(): return scene.state.flying): return false
	await create_timer(0.6).timeout
	if tour and not reopen:
		if not await tour.run(): return false
	var feet := eye-Vector3.UP*1.58
	scene.bridge.send_chat("/tp %s %s %s"%[feet.x,feet.y,feet.z])
	if not await _wait("destination",func(): return scene.state.body_position.distance_to(feet)<0.01): return false
	_aim(0)
	return await _wait("resident",_resident,65)

func _online() -> bool:
	var s: Dictionary = scene.state
	return s.ready and s.connected and s.local_running and not s.demo and s.game_mode=="sandbox" and not s.dead

func _aim(index: int) -> void:
	scene.yaw = steps[index].yaw
	scene.pitch = steps[index].pitch

func _camera(index: int) -> bool:
	return scene.camera.current and scene.camera.position.distance_to(eye)<0.001 \
		and scene.camera.rotation.is_equal_approx(Vector3(steps[index].pitch,-steps[index].yaw,0))

func _resident() -> bool:
	return _online() and _virtual() and scene._gi_destination_ready(scene.state.body_position) \
		and scene._gi_phase==scene.GiPhase.RESIDENT and scene.environment.sdfgi_enabled \
		and _selected(0) and _selected(1) and _far(0)[0]>=0 and _far(1)[0]>=0

func _selected(i: int) -> bool:
	var p := origins[i]
	var node: MeshInstance3D = scene.terrain_nodes.get(p)
	return scene.bridge.has_chunk(p) and scene.terrain_uploaded.has(p) and not scene.terrain_pending.has(p) \
		and not scene.distant.active.has(Vector3i(p.x,1,p.z)) and is_instance_valid(node) \
		and node.is_visible_in_tree() and node.mesh!=null and node.mesh.get_surface_count()>0 \
		and node.mesh.surface_get_material(0)==scene.material and node.gi_mode==GeometryInstance3D.GI_MODE_STATIC \
		and scene.camera.is_position_in_frustum(Vector3(cells[i])+Vector3(0.5,-0.5,0.5))

func _far(i: int) -> Array:
	var p := origins[i]
	var tile: Dictionary = scene.distant.raw_tiles.get(Vector3i(p.x,1,p.z),{})
	return [tile.get("revision",-1),tile.get("mesh_revision",-1)]

func _mesh(i: int) -> int:
	var node: MeshInstance3D = scene.terrain_nodes.get(origins[i])
	return node.mesh.get_instance_id() if is_instance_valid(node) and node.mesh else 0

func _facts(n: int) -> bool:
	var items := 0
	for slot in scene.state.inventory_slots:
		if slot.is_empty(): continue
		if slot.item_id!="exa:plank": return false
		items += slot.quantity
	for i in 2:
		if scene.bridge.visual_cell(cells[i])!=("air" if i<n else "exa:plank") \
				or scene.bridge.visual_cell(cells[i]+Vector3i.DOWN)!="exa:stone": return false
	return items==n

func _mine(i: int) -> bool:
	_aim(i+1)
	await RenderingServer.frame_post_draw
	var hit: Dictionary = scene.bridge.block_target(scene.yaw,scene.pitch)
	if not _resident() or not _camera(i+1) or not _facts(i) or hit.get("position")!=cells[i] or hit.item_id!="exa:plank":
		return _fail("crosshair "+str(hit))
	var event := InputEventMouseButton.new()
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = true
	action = {"index":i,"revision":scene.state.revision,"inventory":scene.state.inventory_revision,
		"meshes":[str(_mesh(0)),str(_mesh(1))],"far":_far(i),"submitted_frame":count,"b2_tick":int(steps[i+1].tick),
		"hit":[cells[i].x,cells[i].y,cells[i].z],"item":hit.item_id,"pointer":"virtual"}
	action.begin_us = Time.get_ticks_usec()
	scene._unhandled_input(event)
	action.end_us = Time.get_ticks_usec()
	if not await _wait("edited",func(): return action.has("post_us") and action.has("far_us") and _resident()): return false
	if not report.has("edits"): report.edits = []
	report.edits.append(action)
	action = {}
	return true

func _pre() -> void:
	if failed: return
	count += 1
	var stamp := Time.get_ticks_usec()
	var s: Dictionary = scene.state
	if not _isolated() or s.local_error or not scene.near_stats.get("error","").is_empty():
		_fail("pointer or session failure")
		return
	row = {"frame":count,"pre_us":stamp,"phase":phase,"generation":s.generation,"ready":s.ready,
		"elapsed_seconds":s.elapsed_seconds,"revision":s.revision,"inventory":s.inventory_revision,
		"loaded":s.loaded_sections,"uploaded":scene.terrain_uploaded.size(),"pending":scene.terrain_pending.size(),
		"updates":scene.terrain_updates_last_frame,"gi_phase":scene._gi_phase,"gi":scene.environment.sdfgi_enabled,
		"fill":scene._gi_frame,"virtual":_virtual(),"meshes":[str(_mesh(0)),str(_mesh(1))],"far":[_far(0),_far(1)]}
	if tour: tour.observe(row)
	if action.is_empty(): return
	var i: int = action.index
	row.cells = [scene.bridge.visual_cell(cells[0]),scene.bridge.visual_cell(cells[1])]
	row.selected = [_selected(0),_selected(1)]
	row.credited = _facts(i+1)
	if not _online() or not _virtual() or not _camera(i+1):
		_fail("lost session or aim")
		return
	if not action.has("authority_us") and s.revision>action.revision and row.cells[i]=="air":
		action.authority_us = stamp
		action.authority_frame = count
	if not action.has("inventory_us") and s.inventory_revision>action.inventory and row.credited:
		action.inventory_us = stamp
		action.inventory_frame = count
	for j in 2:
		var key := "mesh%d"%j
		if not action.has(key) and row.meshes[j]!=action.meshes[j] and row.selected[j]:
			action[key] = {"us":stamp,"frame":count,"id":row.meshes[j]}
		if action.has(key) and action[key].id!=row.meshes[j]:
			_fail("unstable replacement")
			return
	if not action.has("far_us") and row.far[i][0]>action.far[0] and row.far[i][1]>action.far[1]:
		action.far_us = stamp
		action.far_frame = count
		action.next_far = row.far[i]
	if not action.has("post_us") and action.has("authority_us") and action.has("inventory_us") \
			and action.has("mesh0") and action.has("mesh1") and row.selected==[true,true] and row.credited:
		action.post_frame = count

func _post() -> void:
	if failed: return
	row.post_us = Time.get_ticks_usec()
	row.draw = Engine.get_frames_drawn()
	if action.get("post_frame")==count: action.post_us = row.post_us
	if tour: tour.post(row)
	frames.store_line(JSON.stringify(row))
	if count%60==0: frames.flush()
	if tour: tour.written(row)

func _view(label: String,n: int) -> bool:
	phase = label
	_aim(0)
	await create_timer(0.55).timeout
	await RenderingServer.frame_post_draw
	if not _camera(0) or not _resident() or not _facts(n) or not _quality() or scene.weather_frame.is_empty():
		return _fail("invalid view")
	var view := {"name":label,"frame":count,"generation":scene.state.generation,"eye":str(scene.camera.position),
		"rotation":str(scene.camera.rotation),"nodes":scene.terrain_nodes.size(),"actors":scene.entities.size(),
		"items":scene.item_nodes.size(),"vegetation":scene.vegetation.batches.size(),"weather":scene.weather_frame.size(),
		"meshes":row.meshes,"inventory":scene.state.inventory_revision,"planks":n,"far":row.far,
		"sun_shadow":scene.sun.shadow_enabled,"shadow_distance":scene.sun.directional_shadow_max_distance,
		"v7":scene.v7_enabled,"vegetation_enabled":scene.vegetation.enabled,"sdfgi":scene.environment.sdfgi_enabled,
		"selected":[_selected(0),_selected(1)],"virtual":_virtual(),"online":_online()}
	report.views.append(view)
	if capture:
		view.faces = []
		for i in 2:
			var faces := _faces(i)
			view.faces.append(faces)
			if faces!=[int(i>=n)*2,int(i<n)*2,int(i==1 and n==1)*2]:
				return _fail("face mismatch "+str(view))
		var image := root.get_texture().get_image()
		if image==null or image.save_png(out+"/"+label+".png")!=OK: return _fail("PNG")
	_event(label)
	return true

# Capture-only triangle counts on plank top, stone top and shared plank plane.
func _faces(i: int) -> Array:
	var arrays: Array = scene.terrain_nodes[origins[i]].mesh.surface_get_arrays(0)
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var faces := [0,0,0]
	var p := Vector3(cells[i])
	for j in range(0,vertices.size(),3):
		var a := vertices[j]-p
		var b := vertices[j+1]-p
		var c := vertices[j+2]-p
		var center := (a+b+c)/3.0
		if center.z<=0 or center.z>=1: continue
		if center.x>0 and center.x<1 and a.y==b.y and b.y==c.y:
			if a.y==1: faces[0]+=1
			if a.y==0: faces[1]+=1
		if center.y>0 and center.y<1 and a.x==b.x and b.x==c.x and a.x==1-i: faces[2]+=1
	return faces

func _close() -> bool:
	_event("leave")
	scene._leave_game(false)
	if not await _wait("saved",func(): return scene.pending_action.is_empty() and not scene.state.local_running and not scene.state.shutdown_pending): return false
	return await _wait("clean",_empty)

func _empty() -> bool:
	var s: Dictionary = scene.bridge.distant_state()
	return not scene.state.connected and not scene.state.ready and not scene.captured \
		and scene.terrain_nodes.is_empty() and scene.terrain_pending.is_empty() and scene.terrain_uploaded.is_empty() \
		and scene.distant.nodes.is_empty() and scene.distant.fallback.is_empty() and scene.distant.raw_tiles.is_empty() \
		and s.tiles.is_empty() and s.pending==0 and not s.in_flight and not s.ready
