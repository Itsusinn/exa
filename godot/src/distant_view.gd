extends Node3D
## Main-thread GPU ownership; coverage is independent of mesh arrival order.
const WorldLighting = preload("res://src/world_lighting.gd")
const Coverage = preload("res://src/distant_coverage.gd")
const MAX_NODES := 1536
const MAX_VERTICES := MAX_NODES*24576
const MAX_FALLBACK_SECTIONS := 96
const MAX_FALLBACK_VERTICES := 300000
const FALLBACK_MSEC := 3000
var world: Node3D
var nodes: Dictionary = {}
var versions: Dictionary = {}
var fallback: Dictionary = {}
var fallback_root: Node3D
var near_counts: Dictionary = {}
var uploaded_sections: Dictionary = {}
var pending_sections: Dictionary = {}
var tiles_by_root: Dictionary = {}
var ready_by_root: Dictionary = {}
var changed_roots: Dictionary = {}
var complete_roots: Dictionary = {}
var covered_columns := 0
var fallback_check_at := 0
var fallback_priority_dirty := false
var wanted: Dictionary = {}
var split: Dictionary = {}
var root_keys: Dictionary = {}
var active: Dictionary = {}
var coverage = Coverage.new()
var enabled := true
var snapshot: Dictionary = {}
var known_mesh_revisions: Dictionary = {}
var uploads_last_frame := 0
var upload_usec_last_frame := 0
var vertices := 0
var fallback_vertices := 0
var fallback_expired := 0
var peak_vertices := 0
var peak_fallback_sections := 0
var stale_results := 0
var horizon_applied := false
var coverage_ratio := 0.0
var roots_covered := 0
var visibility_dirty := true
var polled_at := -1000
var compact_poll := false
var raw_tiles: Dictionary = {}
var last_stamp := -1

func configure(host: Node3D) -> void:
	world = host
	compact_poll = host.bridge.has_method(&"distant_poll") and host.bridge.has_method(&"distant_epoch")
	name = "DistantTerrain"
	fallback_root = Node3D.new()
	fallback_root.name = "PendingNearReplacement"
	add_child(fallback_root)

func set_enabled(value: bool) -> void:
	enabled = value
	visibility_dirty = true
	_update_visibility()

func clear() -> void:
	for node in nodes.values():
		remove_child(node)
		node.queue_free()
	for entry in fallback.values():
		fallback_root.remove_child(entry.node)
		entry.node.queue_free()
	for data in [uploaded_sections,pending_sections,tiles_by_root,complete_roots,nodes,versions,fallback,near_counts,wanted,split,root_keys,active,snapshot,known_mesh_revisions]: data.clear()
	coverage = Coverage.new()
	raw_tiles.clear()
	last_stamp = -1
	fallback_priority_dirty = false
	ready_by_root.clear()
	changed_roots.clear()
	fallback_check_at = 0
	covered_columns = 0
	vertices = 0
	fallback_vertices = 0
	uploads_last_frame = 0
	upload_usec_last_frame = 0
	fallback_expired = 0
	peak_vertices = 0
	peak_fallback_sections = 0
	stale_results = 0
	roots_covered = 0
	coverage_ratio = 0.0
	visibility_dirty = true
	polled_at = -1000
	if horizon_applied:
		WorldLighting.apply_atmosphere(world.environment,true)
		world.camera.far = 150.0
	horizon_applied = false

# The legacy DLL remains usable while a running editor holds the library open.
func _legacy_revisions() -> void:
	var next_revisions: Dictionary = {}
	# Raw cache eviction must not erase a newer fact already known about a GPU
	# mesh. Keep watermarks only for resident GPU nodes or current raw entries.
	for key: Vector3i in nodes:
		if known_mesh_revisions.has(key): next_revisions[key] = known_mesh_revisions[key]
	for entry in snapshot.get("tiles",[]):
		var key: Vector3i = entry.key
		var stamp := int(entry.mesh_revision)
		if stamp <= int(next_revisions.get(key,-1)): continue
		next_revisions[key] = stamp
		# New raw data without a resident mesh cannot change the visible cut.
		if nodes.has(key) and stamp > int(versions[key].mesh_revision):
			visibility_dirty = true
	known_mesh_revisions = next_revisions

# Packed rows are (x, stride, z, source revision, mesh revision), all i64.
# Within a generation mesh revisions are strictly increasing on every insert.
func _merge_rows(rows: PackedInt64Array) -> void:
	# A new watermark alone cannot change the cut. An active old tile
	# can stay, and an inactive one is checked before every re-selection.
	for i in range(0,rows.size(),5):
		var key := Vector3i(rows[i],rows[i+1],rows[i+2])
		var stamp := rows[i+4]
		last_stamp = maxi(last_stamp,stamp)
		known_mesh_revisions[key] = maxi(stamp,int(known_mesh_revisions.get(key,-1)))
		raw_tiles[key] = {"key":key,"stride":key.y,"revision":rows[i+3],"mesh_revision":stamp,
			"desired":wanted.has(key),"leaf":wanted.has(key) and not split.has(key)}

func _poll_tiles(previous: Dictionary, plan_changed: bool) -> void:
	var rows: PackedInt64Array = snapshot.rows
	snapshot.erase("rows")
	_merge_rows(rows)
	# All retained entries are in the union of previous keys and inserted
	# keys. A smaller authoritative count therefore detects even a same-size
	# eviction + insertion. Reconcile immediately before selecting coverage.
	if raw_tiles.size()!=snapshot.cached_count:
		var full: Dictionary = world.bridge.call(&"distant_poll",snapshot.generation,snapshot.epoch,-1)
		raw_tiles.clear()
		_merge_rows(full.rows)
		for key: Vector3i in known_mesh_revisions.keys():
			if not raw_tiles.has(key) and not nodes.has(key): known_mesh_revisions.erase(key)
	elif plan_changed:
		for key: Vector3i in raw_tiles:
			var entry: Dictionary = raw_tiles[key]
			var desired := wanted.has(key)
			var leaf := desired and not split.has(key)
			if entry.desired!=desired or entry.leaf!=leaf:
				entry = entry.duplicate()
				entry.desired = desired
				entry.leaf = leaf
				raw_tiles[key] = entry
	elif rows.is_empty():
		snapshot.tiles = previous.tiles
		return
	snapshot.tiles = raw_tiles.values()

func _refresh_state() -> void:
	var previous := snapshot
	if compact_poll:
		snapshot = world.bridge.call(&"distant_poll",previous.get("generation",-1),previous.get("epoch",-1),last_stamp)
	else:
		snapshot = world.bridge.distant_state()
	polled_at = Time.get_ticks_msec()
	var plan_changed: bool = previous.is_empty() or snapshot.get("epoch",0)!=previous.get("epoch",0) or snapshot.get("generation",0)!=previous.get("generation",0)
	if plan_changed:
		wanted.clear()
		split.clear()
		root_keys.clear()
		for key: Vector3i in snapshot.get("wanted",[]): wanted[key] = true
		for key: Vector3i in snapshot.get("split",[]): split[key] = true
		for key: Vector3i in snapshot.get("roots",[]): root_keys[key] = true
		for key: Vector3i in nodes.keys():
			if not root_keys.has(_root(key)): _remove_tile(key)
		visibility_dirty = true
	elif compact_poll:
		for field in ["roots","wanted","leaves","split"]: snapshot[field] = previous[field]
	if compact_poll: _poll_tiles(previous,plan_changed)
	else: _legacy_revisions()
	if snapshot.get("epoch",0)>0 and not horizon_applied:
		WorldLighting.apply_distance_horizon(world.environment,world.v9_enabled)
		world.camera.far = 2048.0
		horizon_applied = true

static func _root(key: Vector3i) -> Vector3i:
	return Vector3i(floori(float(key.x)/512.0)*512,32,floori(float(key.z)/512.0)*512)

func sync() -> void:
	uploads_last_frame = 0
	upload_usec_last_frame = 0
	var body: Vector3 = world.state.get("body_position",Vector3.ZERO)
	var center := Vector2i(floori(body.x/16.0),floori(body.z/16.0))
	# Cache metadata between polls. Worker results still upload each frame.
	var refresh := Time.get_ticks_msec()-polled_at>=100
	if not refresh:
		if compact_poll:
			# Probe the authoritative epoch even after a rapid out-and-back.
			refresh = world.bridge.call(&"distant_epoch")!=snapshot.get("epoch",0)
		else:
			refresh = center!=snapshot.get("center",Vector2i.ZERO)
	# Every insertion (including air) is notified before node creation. Deletions
	# have no callback for empty sections. Count additions first so simultaneous
	# arrivals cannot mask an unload, even when the final size stays constant.
	for origin: Vector3i in pending_sections:
		if not uploaded_sections.has(origin) and world.terrain_uploaded.has(origin):
			uploaded_sections[origin] = true
			_change_near(origin,1)
	if uploaded_sections.size()!=world.terrain_uploaded.size():
		# An unload can reveal a hidden fine mesh before the periodic poll.
		# Read current revision watermarks before allowing it back into the cut.
		refresh = true
		for origin: Vector3i in uploaded_sections.keys():
			if not world.terrain_uploaded.has(origin):
				uploaded_sections.erase(origin)
				_change_near(origin,-1)
	if refresh: _refresh_state()
	if visibility_dirty:
		_update_visibility()
	else:
		for region: Vector3i in changed_roots: _select_root(region,false)
		if not changed_roots.is_empty(): _measure_coverage()
		for origin: Vector3i in pending_sections: _sync_section(origin)
	changed_roots.clear()
	pending_sections.clear()
	_expire_fallback()
	if fallback_priority_dirty:
		_publish_fallback_priority()

func _publish_fallback_priority() -> void:
	fallback_priority_dirty = false
	if not world.bridge.has_method(&"distant_fallback_priority"): return
	# Dictionary insertion order preserves the oldest outstanding section
	# per column. One fine mesh replaces all its sections.
	var seen := {}
	var columns: Array[Vector3i] = []
	for origin: Vector3i in fallback:
		var key := Vector3i(origin.x,1,origin.z)
		if seen.has(key): continue
		seen[key] = true
		columns.append(key)
	world.bridge.call(&"distant_fallback_priority",world.state.generation,columns)

func _change_near(origin: Vector3i, delta: int) -> void:
	var column := Vector2i(origin.x/16,origin.z/16)
	var count := int(near_counts.get(column,0))+delta
	if count==0: near_counts.erase(column)
	else: near_counts[column] = count
	if visibility_dirty or (count!=8 and count-delta!=8): return
	var region := _root(origin)
	if not root_keys.has(region): return
	if count==8:
		if not ready_by_root.has(region): ready_by_root[region] = {}
		ready_by_root[region][column] = 8
	else:
		ready_by_root[region].erase(column)
	covered_columns += delta
	changed_roots[region] = true

func _sync_section(origin: Vector3i) -> void:
	var node: MeshInstance3D = world.terrain_nodes.get(origin)
	if node==null: return
	var show_section := not enabled or not active.has(Vector3i(origin.x,1,origin.z))
	if node.visible!=show_section: node.visible = show_section

func _eligible(key: Vector3i) -> bool:
	# An obsolete mesh may hold its existing coverage but never regain it.
	return active.has(key) or int(known_mesh_revisions.get(key,-1))<=int(versions[key].mesh_revision)

func _update_visibility() -> void:
	tiles_by_root.clear()
	ready_by_root.clear()
	complete_roots.clear()
	covered_columns = 0
	for key: Vector3i in nodes:
		var region := _root(key)
		if not tiles_by_root.has(region): tiles_by_root[region] = {}
		tiles_by_root[region][key] = true
	for column: Vector2i in near_counts:
		if int(near_counts[column])!=8: continue
		var region := _root(Vector3i(column.x*16,1,column.y*16))
		if not root_keys.has(region): continue
		if not ready_by_root.has(region): ready_by_root[region] = {}
		ready_by_root[region][column] = 8
		covered_columns += 1
	for region: Vector3i in root_keys: _select_root(region,true)
	_measure_coverage()
	for origin: Vector3i in world.terrain_nodes: _sync_section(origin)
	if fallback_root!=null and fallback_root.visible!=enabled: fallback_root.visible = enabled
	visibility_dirty = false

# Roots are disjoint. Mesh arrivals and column handoffs affect one cut each.
# Rebuild all buckets on epoch, eviction or stale resident revision changes.
func _select_root(region: Vector3i, rebuilding: bool) -> void:
	var bucket: Dictionary = tiles_by_root.get(region,{})
	var eligible := {}
	for key: Vector3i in bucket:
		if _eligible(key): eligible[key] = true
	coverage.configure(eligible,ready_by_root.get(region,{}),split,snapshot.get("center",Vector2i.ZERO))
	coverage.visit(region)
	if coverage.covered(region): complete_roots[region] = true
	else: complete_roots.erase(region)
	var now := Time.get_ticks_msec()
	for key: Vector3i in bucket:
		var was_active := active.has(key)
		var selected: bool = coverage.active.has(key)
		var node: MeshInstance3D = nodes[key]
		if node.visible!=(enabled and selected): node.visible = enabled and selected
		if rebuilding:
			if selected: covered_columns += key.y*key.y
		elif was_active!=selected:
			covered_columns += key.y*key.y*(1 if selected else -1)
		if was_active!=selected:
			if selected: active[key] = true
			else: active.erase(key)
			versions[key].used = now
			if not rebuilding and key.y==1:
				for y in range(0,128,16): _sync_section(Vector3i(key.x,y,key.z))

func _measure_coverage() -> void:
	fallback_check_at = 0
	roots_covered = complete_roots.size()
	coverage_ratio = clampf(float(covered_columns)/(root_keys.size()*1024.0),0.0,1.0) if not root_keys.is_empty() else 0.0

func _far_replaced(origin: Vector3i) -> bool:
	var key := Vector3i(origin.x,1,origin.z)
	while true:
		if active.has(key): return true
		if key.y==32: return false
		key = Coverage.parent_key(key)
	return false

func _expire_fallback() -> void:
	if fallback.is_empty(): return
	var now := Time.get_ticks_msec()
	if now<fallback_check_at: return
	fallback_check_at = now+FALLBACK_MSEC+1
	for origin: Vector3i in fallback.keys():
		var replaced: bool = _far_replaced(origin) or int(near_counts.get(Vector2i(origin.x/16,origin.z/16),0))==8
		var deadline := int(fallback[origin].created)+FALLBACK_MSEC+1
		var expired := now>=deadline
		if replaced or expired:
			if expired and not replaced: fallback_expired += 1
			_remove_fallback(origin)
		else:
			fallback_check_at = mini(fallback_check_at,deadline)

func section_uploaded(origin: Vector3i) -> void:
	if fallback.has(origin): _remove_fallback(origin)
	pending_sections[origin] = true

func retain_unloaded(origin: Vector3i, node: MeshInstance3D) -> bool:
	var column := Vector2i(origin.x/16,origin.z/16)
	var body: Vector3 = world.state.get("body_position",Vector3.ZERO)
	var center := Vector2i(floori(body.x/16.0),floori(body.z/16.0))
	var fine := Vector3i(origin.x,1,origin.z)
	if (nodes.has(fine) and _eligible(fine)) or maxi(absi(column.x-center.x),absi(column.y-center.y))>4: return false
	var count := 0
	for surface in range(node.mesh.get_surface_count()): count += node.mesh.surface_get_array_len(surface)
	if fallback.has(origin): _remove_fallback(origin)
	if fallback.size()>=MAX_FALLBACK_SECTIONS or fallback_vertices+count>MAX_FALLBACK_VERTICES: return false
	node.visible = true
	node.get_parent().remove_child(node)
	fallback_root.add_child(node)
	fallback[origin] = {"node":node,"vertices":count,"created":Time.get_ticks_msec()}
	fallback_priority_dirty = true
	fallback_check_at = 0
	fallback_vertices += count
	peak_fallback_sections = maxi(peak_fallback_sections,fallback.size())
	return true

func _make_room() -> bool:
	if nodes.size()<MAX_NODES: return true
	var candidate := Vector3i.ZERO
	var oldest := 9223372036854775807
	for key: Vector3i in nodes:
		if not wanted.has(key) and not active.has(key) and int(versions[key].used)<oldest:
			candidate = key
			oldest = int(versions[key].used)
	if candidate.y==0: return false
	# An inactive, unwanted node contributes no coverage. Forget its bucket
	# entry without rebuilding the other 80 roots at every full-cache upload.
	var region := _root(candidate)
	if tiles_by_root.has(region): tiles_by_root[region].erase(candidate)
	_remove_tile(candidate, false)
	return true

func upload_one() -> bool:
	# Keep the worker result queued if all slots are needed for current coverage.
	# Replacing an existing tile needs no new node, even at the hard limit.
	var coarsen: Array[Vector3i] = []
	if nodes.size()>=MAX_NODES:
		var ready_key: Vector3i = world.bridge.distant_ready_key()
		if ready_key.y==0: return false
		_refresh_state()
		if visibility_dirty: _update_visibility()
		if not nodes.has(ready_key) and not _make_room():
			coarsen = _coarsen_candidates(ready_key)
			if coarsen.is_empty():
				_prioritize_coarsening()
				return false
	var began := Time.get_ticks_usec()
	var result: Dictionary = world.bridge.take_distant_mesh()
	if result.is_empty(): return false
	if result.epoch!=snapshot.get("epoch",0): _refresh_state()
	var key: Vector3i = result.key
	if (result.generation!=world.state.generation or result.generation!=snapshot.get("generation",world.state.generation)
			or result.epoch!=snapshot.get("epoch",0) or not wanted.has(key)
			or result.mesh_revision<int(known_mesh_revisions.get(key,-1))):
		stale_results += 1
		return false
	var count: int = result.vertices_count
	var cap := 24576 if key.y==1 else 4096
	var old_count: int = versions.get(key,{}).get("vertices",0)
	var released := 0
	for old_key in coarsen: released += int(versions[old_key].vertices)
	if count<0 or count>cap or vertices-old_count-released+count>MAX_VERTICES:
		push_error("Distant worker exceeded the bounded geometry contract")
		return false
	var mesh: ArrayMesh = world._mesh(result.geometry)
	# A completed desired coarse leaf can replace its obsolete children in this
	# same frame. Prepare its mesh first; never remove coverage just to await work.
	for old_key in coarsen: _remove_tile(old_key)
	var node: MeshInstance3D = nodes.get(key)
	if not is_instance_valid(node):
		node = MeshInstance3D.new()
		node.visible = false
		node.name = "Distant_%d_%d_%d" % [key.x,key.y,key.z]
		add_child(node)
		nodes[key] = node
	node.mesh = mesh
	node.gi_mode = GeometryInstance3D.GI_MODE_STATIC if key.y==1 else GeometryInstance3D.GI_MODE_DISABLED
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_ON if key.y==1 else GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	vertices += count-old_count
	peak_vertices = maxi(peak_vertices,vertices)
	versions[key] = {"vertices":count,"stride":key.y,"revision":result.revision,"mesh_revision":result.mesh_revision,"effective_stride":result.effective_stride,"degraded":result.degraded,"used":Time.get_ticks_msec()}
	uploads_last_frame += 1
	upload_usec_last_frame += Time.get_ticks_usec()-began
	if visibility_dirty:
		_update_visibility()
	else:
		var region := _root(key)
		if not tiles_by_root.has(region): tiles_by_root[region] = {}
		tiles_by_root[region][key] = true
		_select_root(region,false)
		_measure_coverage()
	_expire_fallback()
	return true

func _coarsen_candidates(key: Vector3i) -> Array[Vector3i]:
	var result: Array[Vector3i] = []
	if not wanted.has(key) or split.has(key) or coverage.guard_intersection(key): return result
	var high := Vector2i(key.x,key.z)+Vector2i.ONE*(key.y*16)
	for child: Vector3i in nodes:
		if not wanted.has(child) and child.y<key.y and child.x>=key.x and child.z>=key.z and child.x+child.y*16<=high.x and child.z+child.y*16<=high.y:
			result.append(child)
	return result

func _prioritize_coarsening() -> bool:
	# A new fine result may fill the single ready slot while every GPU slot holds
	# useful old coverage. Let a received coarse leaf replace obsolete children
	# first; the worker keeps the deferred fine tile dirty for a later retry.
	var candidates: Dictionary = {}
	for entry in snapshot.get("tiles",[]):
		var key: Vector3i = entry.key
		if entry.get("desired",false) and entry.get("leaf",false) and wanted.has(key) and not split.has(key) and not nodes.has(key) and not coverage.guard_intersection(key): candidates[key] = true
	# Walk at most five ancestors per obsolete node, rather than scanning every
	# GPU node separately for every possible coarse payload at the hard limit.
	for child: Vector3i in nodes:
		if wanted.has(child): continue
		var stride := child.y*2
		while stride<=32:
			var size := stride*16
			var parent := Vector3i(floori(float(child.x)/size)*size,stride,floori(float(child.z)/size)*size)
			if candidates.has(parent):
				candidates.erase(parent)
				if world.bridge.prioritize_distant_mesh(parent): return true
			stride *= 2
	return false

func _remove_tile(key: Vector3i, rebuild := true) -> void:
	vertices -= int(versions.get(key,{}).get("vertices",0))
	var node: MeshInstance3D = nodes[key]
	remove_child(node)
	node.queue_free()
	nodes.erase(key)
	active.erase(key)
	versions.erase(key)
	if compact_poll and not raw_tiles.has(key): known_mesh_revisions.erase(key)
	if rebuild: visibility_dirty = true

func _remove_fallback(origin: Vector3i) -> void:
	var entry: Dictionary = fallback[origin]
	fallback_vertices -= int(entry.vertices)
	fallback_root.remove_child(entry.node)
	entry.node.queue_free()
	fallback.erase(origin)
	fallback_priority_dirty = true

func stats() -> Dictionary:
	var outdated := 0
	var desired_received := 0
	for entry in snapshot.get("tiles",[]):
		if not entry.get("desired",false): continue
		desired_received += 1
		var saved: Dictionary = versions.get(entry.key,{})
		if saved.get("mesh_revision",-1)!=entry.mesh_revision: outdated += 1
	var degraded := 0
	var desired_uploaded := 0
	for key in nodes:
		if versions[key].degraded: degraded += 1
		if wanted.has(key): desired_uploaded += 1
	var guard_ready := true
	var center: Vector2i = snapshot.get("center",Vector2i.ZERO)
	for z in range(center.y-4,center.y+5):
		for x in range(center.x-4,center.x+5):
			if x< -2048 or x>=2048 or z< -2048 or z>=2048: continue
			if int(near_counts.get(Vector2i(x,z),0))!=8 and not active.has(Vector3i(x*16,1,z*16)): guard_ready = false
	return {"nodes":nodes.size(),"max_nodes":MAX_NODES,"visible_nodes":active.size(),"active_keys":active.keys(),"vertices":vertices,"triangles":vertices/3,"peak_vertices":peak_vertices,"max_vertices":MAX_VERTICES,"degraded_tiles":degraded,"fallback_nodes":fallback.size(),"fallback_vertices":fallback_vertices,"peak_fallback_sections":peak_fallback_sections,"fallback_expired":fallback_expired,"uploads_last_frame":uploads_last_frame,"upload_usec_last_frame":upload_usec_last_frame,"stale_results":stale_results,"outdated":outdated,"wanted_nodes":wanted.size(),"wanted_received":desired_received,"wanted_uploaded":desired_uploaded,"roots_total":root_keys.size(),"roots_covered":roots_covered,"coverage_ratio":coverage_ratio,"finest_guard_ready":guard_ready,"stream":snapshot}
