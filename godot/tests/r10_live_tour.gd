extends RefCounted
## The normal scene keeps control of its own clock, movement, streaming and GI.
const Cut = preload("res://tests/r10_live_cut.gd")
var host: SceneTree
var route: Dictionary
var cuts: FileAccess
var previous_write := 0
var previous_probe := 0
var previous_cost := 0

func _init(tree: SceneTree, input: Dictionary) -> void:
	host = tree
	route = input
	cuts = FileAccess.open(host.out+"/cuts.jsonl",FileAccess.WRITE)

func close() -> void:
	Input.action_release("left")
	Input.action_release("sprint")
	if cuts: cuts.close()

func _xyz(p: Vector3) -> Array:
	return [p.x,p.y,p.z]

func observe(row: Dictionary) -> void:
	var s: Node = host.scene
	var d: Node = s.distant
	var plan: Dictionary = d.snapshot
	var c: Vector2i = plan.get("center",Vector2i.ZERO)
	var timings := []
	if s.state.ready:
		for t: Vector3i in s.near_timings: timings.append([t.x,t.y,t.z])
	row.merge({"body":_xyz(s.state.body_position),"position":_xyz(s.state.position),"eye":_xyz(s.camera.position),
		"rotation":_xyz(s.camera.rotation),"unacked":s.state.pending,"flying":s.state.flying,"online":host._online(),
		"near":s.near_stats,"jobs":timings,"upload_us":s.terrain_upload_usec_last_frame,
		"dirty_us":s.terrain_dirty_usec_last_frame,"geometry_us":s.terrain_geometry_usec_last_frame,
		"mesh_us":s.terrain_mesh_usec_last_frame,"select_us":s.terrain_select_usec_last_frame,
		"nodes_us":s.terrain_nodes_usec_last_frame,"equipment_us":s.terrain_equipment_usec_last_frame,
		"sync_us":s.terrain_distant_sync_usec_last_frame,"far_us":s.terrain_distant_upload_usec_last_frame,
		"far_uploads":d.uploads_last_frame,"far_inner_us":d.upload_usec_last_frame,
		"epoch":plan.get("epoch",0),"bridge_epoch":s.bridge.distant_epoch(),"center":[c.x,c.y],
		"plan_generation":plan.get("generation",-1),"polled_ms":d.polled_at,"stamp":d.last_stamp,
		"roots":d.roots_covered,"columns":d.covered_columns,"active":d.active.size(),"cached":d.raw_tiles.size(),
		"wanted":d.wanted.size(),"fallback":d.fallback.size(),"expired":d.fallback_expired,
		"stale":d.stale_results,"discarded":plan.get("discarded",0),"todo":plan.get("pending",0),
		"in_flight":plan.get("in_flight",0),"queued":plan.get("ready",0),
		"vegetation":s.vegetation.batches.size(),"actors":s.entities.size(),"items":s.item_nodes.size(),
		"weather":s.weather_frame.size(),"hud":s.hud.visible,"left":Input.is_action_pressed("left"),
		"sprint":Input.is_action_pressed("sprint"),"prev_write_us":previous_write,"probe_us":previous_probe,"probe_cost_us":previous_cost})
	previous_cost = 0
	previous_probe = 0
	row.observe_us = Time.get_ticks_usec()-row.pre_us

func post(row: Dictionary) -> void:
	var v: Window = host.root
	row.calls = v.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE,Viewport.RENDER_INFO_DRAW_CALLS_IN_FRAME)
	row.primitives = v.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE,Viewport.RENDER_INFO_PRIMITIVES_IN_FRAME)

func written(row: Dictionary) -> void:
	previous_write = Time.get_ticks_usec()-row.post_us

func _proof(label: String) -> Dictionary:
	var start := Time.get_ticks_usec()
	var cut := Cut.snapshot(host.scene)
	cut.merge({"label":label,"frame":host.count,"begin_us":start,"checked_us":Time.get_ticks_usec()})
	cuts.store_line(JSON.stringify(cut))
	cuts.flush()
	previous_cost += Time.get_ticks_usec()-start
	if not cut.error.is_empty(): host._fail(cut.error)
	return cut

func _pose(site: Dictionary) -> void:
	host.scene.yaw = site.yaw
	host.scene.pitch = site.pitch

func _teleport(name: String) -> bool:
	var site: Dictionary = route.sites[name]
	var feet := Vector3(site.eye[0],site.eye[1],site.eye[2])-Vector3.UP*1.58
	_pose(site)
	host._event(name+"_tp")
	host.scene.bridge.send_chat("/tp %s %s %s"%[feet.x,feet.y,feet.z])
	if not await host._wait(name+"_arrived",func(): return host.scene.state.body_position.distance_to(feet)<0.01): return false
	return await _settle(name,name=="forest")

func _resident() -> bool:
	var s: Node = host.scene
	return s._gi_phase==s.GiPhase.RESIDENT and s.environment.sdfgi_enabled and s._gi_destination_ready(s.state.body_position)

func _settle(name: String, full: bool) -> bool:
	var s: Node = host.scene
	if not await host._wait(name+"_near",func(): return s._gi_destination_ready(s.state.body_position),90): return false
	var deadline := Time.get_ticks_usec()+(1800 if full else 100)*1000000
	var guarded := false
	var covered := false
	var next := 0
	host.phase = name+"_guard"
	while not host.failed:
		await RenderingServer.frame_post_draw
		var now := Time.get_ticks_usec()
		if now>deadline: return host._fail("horizon timeout")
		if now<next: continue
		next = now+100000
		previous_probe = now
		if not Cut.at_plan(s) or not s._gi_destination_ready(s.state.body_position) or not Cut.guard(s): continue
		if not guarded:
			_proof(name+"_guard")
			host._event(name+"_guard")
			guarded = true
			host.phase = name+("_coverage" if full else "_gi")
		if not full:
			if _resident(): break
			continue
		if s.distant.roots_covered!=81: continue
		if not covered:
			var first := _proof(name+"_coverage")
			if first.covered!=81: return host._fail("false root coverage")
			host._event(name+"_coverage")
			covered = true
			host.phase = name+"_full"
		var stats: Dictionary = s.distant.stats()
		if stats.outdated>0 or stats.wanted_received!=stats.wanted_nodes or not _resident(): continue
		if _proof(name+"_candidate").full:
			host._event(name+"_full")
			break
	if host.failed: return false
	return await _hold(name,full)

func _hold(name: String, full: bool) -> bool:
	var s: Node = host.scene
	var site: Dictionary = route.sites[name]
	host.phase = name+"_hold"
	var start := Time.get_ticks_usec()
	var duration := 12000000 if name=="forest" else (3000000 if full else 1000000)
	var stamp: int = s.distant.last_stamp
	var epoch: int = s.distant.snapshot.epoch
	while Time.get_ticks_usec()-start<duration:
		await RenderingServer.frame_post_draw
		if host.failed: return false
		if not _resident() or not Cut.at_plan(s) or not host._online() or not host._virtual() or s.distant.snapshot.epoch!=epoch:
			return host._fail("unstable site")
		if full and (s.distant.last_stamp!=stamp or s.distant.roots_covered!=81 or not s.distant.fallback.is_empty() or s.distant.uploads_last_frame>0):
			return host._fail("lost full horizon")
	if not host._quality() or s.weather_frame.is_empty() or not s.camera.current or not s.camera.rotation.is_equal_approx(Vector3(site.pitch,-site.yaw,0)):
		return host._fail("presentation")
	if name!="landing" and s.camera.position.distance_to(Vector3(site.eye[0],site.eye[1],site.eye[2]))>0.01:
		return host._fail("camera")
	if name=="forest" and s.vegetation.batches.is_empty(): return host._fail("forest vegetation")
	var cut := _proof(name)
	if host.failed or (full and not cut.full): return host._fail("incomplete hold")
	if host.capture:
		var image: Image = host.root.get_texture().get_image()
		if image==null or image.save_png(host.out+"/"+name+".png")!=OK: return host._fail("PNG")
	host._event(name)
	return true

func run() -> bool:
	if not await _teleport("forest"): return false
	_pose(route.sites.takeoff)
	await RenderingServer.frame_post_draw
	host._event("takeoff")
	Input.action_press("left")
	Input.action_press("sprint")
	var last: int = host.scene.distant.snapshot.center.x
	var destination: int = route.sites.landing.center[0]
	host.phase = "strafe"
	var end := Time.get_ticks_usec()+30000000
	while last>destination:
		await RenderingServer.frame_post_draw
		if host.failed: return false
		if Time.get_ticks_usec()>end or not host._virtual(): return host._fail("flight timeout")
		var plan: Dictionary = host.scene.distant.snapshot
		if plan.center.x==last: continue
		if plan.center.x!=last-1: return host._fail("skipped boundary")
		last = plan.center.x
		_proof("cross")
		host._event("cross")
	Input.action_release("left")
	Input.action_release("sprint")
	host._event("release")
	_pose(route.sites.landing)
	if not await _settle("landing",true): return false
	for name in ["mountain","cave","castle","gallery"]:
		if not await _teleport(name): return false
	return true
