extends "res://tests/distant_handoff.gd"
## Run separately with --headless --script res://tests/distant_incremental.gd.

class CompactBridge:
	extends "res://tests/distant_handoff.gd".FakeBridge
	var polls := 0
	var sent_rows := 0
	var priority: Array[Vector3i] = []
	func distant_fallback_priority(_generation: int, columns: Array[Vector3i]) -> void:
		priority = columns
	func distant_epoch() -> int: return snapshot.epoch
	func distant_poll(generation: int, epoch: int, since: int) -> Dictionary:
		polls += 1
		var rows := PackedInt64Array()
		for tile in snapshot.tiles:
			if generation!=snapshot.generation or tile.mesh_revision>since:
				rows.append_array(PackedInt64Array([tile.key.x,tile.key.y,tile.key.z,tile.revision,tile.mesh_revision]))
				sent_rows += 1
		var data := {"generation":snapshot.generation,"epoch":snapshot.epoch,"center":snapshot.center,
			"rows":rows,"cached_count":snapshot.tiles.size()}
		if generation!=snapshot.generation or epoch!=snapshot.epoch:
			for field in ["roots","wanted","leaves","split"]: data[field] = snapshot[field]
		return data

func run() -> void:
	_compact()
	_lod()
	_sections()
	_pool()
	print("GODOT_DISTANT_INCREMENTAL_RESULT=","FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func _compact() -> void:
	var host := FakeWorld.new()
	var bridge := CompactBridge.new()
	host.bridge = bridge
	root.add_child(host)
	var fine := Vector3i(-16,1,-16)
	var next := Vector3i(-32,1,-16)
	var stamp := 4294967297
	bridge.snapshot = {"generation":1,"epoch":1,"center":Vector2i.ZERO,"roots":[Vector3i(-512,32,-512)],
		"wanted":[fine,next],"leaves":[fine,next],"split":[],"tiles":[_entry(fine,stamp)]}
	var view = View.new()
	host.add_child(view)
	view.configure(host)
	view.horizon_applied = true
	view.sync()
	check(view.compact_poll and view.snapshot.tiles[0].mesh_revision==stamp,"compact signed coordinates and 64-bit stamps survive")
	var first: Dictionary = view.snapshot
	view.fallback = {Vector3i(-16,16,-16):{},Vector3i(-32,0,-16):{},Vector3i(-16,0,-16):{}}
	view._publish_fallback_priority()
	check(bridge.priority==[fine,next],"oldest column goes first regardless of vertical section count")
	view.fallback.clear()
	host.state.body_position = Vector3(33,0,0)
	view.polled_at = Time.get_ticks_msec()+1000
	for i in range(8): view.sync()
	check(bridge.polls==1,"prediction mismatch does not repeatedly pull the roster")
	view._refresh_state()
	check(is_same(first.tiles,view.snapshot.tiles) and bridge.sent_rows==1,"unchanged poll reuses rows")
	bridge.snapshot.tiles = [_entry(fine,stamp+1)]
	view._refresh_state()
	check(view.known_mesh_revisions[fine]==stamp+1 and first.tiles[0].mesh_revision==stamp,"same-key edit replaces only current metadata")
	_add(view,fine,stamp)
	bridge.snapshot.tiles = [_entry(next,stamp+2)]
	view._refresh_state()
	check(view.raw_tiles.size()==1 and view.raw_tiles.has(next) and view.known_mesh_revisions[fine]==stamp+1,"equal-sized eviction keeps resident watermark")
	host.state.body_position = Vector3.ZERO
	bridge.snapshot.epoch = 2
	bridge.snapshot.wanted = [fine]
	bridge.snapshot.leaves = [fine]
	view.sync()
	check(view.snapshot.epoch==2 and not view.snapshot.tiles[0].desired and not view.active.has(fine),"rapid reversal updates plan flags without reviving old geometry")
	view.horizon_applied = false
	view.clear()
	host.state.generation = 2
	bridge.snapshot.generation = 2
	bridge.snapshot.tiles = [_entry(fine,1)]
	view.horizon_applied = true
	view.sync()
	check(view.last_stamp==1 and view.raw_tiles.has(fine) and not view.raw_tiles.has(next),"reconnect accepts a new low stamp")
	host.free()

func _lod() -> void:
	var parent := Vector3i(-1024,32,-1024)
	var children := Cut.children(parent)
	var host := _fixture({"epoch":1,"center":Vector2i.ZERO,"wanted":[parent]+children,"split":[parent],"roots":[parent],"tiles":[]})
	var view: Node3D = host.get_node("DistantTerrain")
	view.sync()
	host.bridge.ready_key = parent
	check(view.upload_one(),"parent uploads first")
	for i in range(4):
		host.bridge.ready_key = children[i]
		check(view.upload_one(),"upload one child per cut")
		check(view.coverage_ratio==1.0 and view.roots_covered==1,"replacement never loses or double counts a root")
		check(view.active.has(parent)==(i<3) and view.active.size()==(1 if i<3 else 4),"switch on the fourth child only")
		var selected: Dictionary = view.active.duplicate()
		view._update_visibility()
		check(view.active==selected and view.covered_columns==1024,"incremental and full cuts match")
	host.free()

func _sections() -> void:
	var fine := Vector3i(-16,1,-16)
	var other := Vector3i(1024,32,1024)
	var host := _fixture({"epoch":1,"center":Vector2i.ZERO,"wanted":[fine,other],"split":[],"roots":[Vector3i(-512,32,-512),other],"tiles":[_entry(fine),_entry(other)]})
	var view: Node3D = host.get_node("DistantTerrain")
	view.sync()
	for key in [other,fine]:
		host.bridge.ready_key = key
		check(view.upload_one(),"empty far result must be selectable")
	check(view.roots_covered==1 and view.coverage_ratio==1025.0/2048.0,"two disjoint roots have exact area")
	var origin := Vector3i(-16,0,-16)
	for y in range(0,112,16):
		var section := origin+Vector3i(0,y,0)
		host.terrain_uploaded[section] = true
		view.section_uploaded(section)
	view.sync()
	# A formerly empty section becomes visible geometry after the callback.
	view.section_uploaded(origin)
	var node := MeshInstance3D.new()
	host.add_child(node)
	host.terrain_nodes[origin] = node
	view.sync()
	check(not node.visible and view.near_counts[Vector2i(-1,-1)]==7,"duplicate edit cannot complete a column or expose a new node")
	var last := origin+Vector3i(0,112,0)
	host.terrain_uploaded[last] = true
	view.section_uploaded(last)
	view.sync()
	check(node.visible and not view.active.has(fine) and view.coverage_ratio==1025.0/2048.0,"eighth empty upload replaces fine coverage exactly once")
	host.terrain_uploaded.erase(last)
	host.terrain_uploaded[Vector3i.ZERO] = true
	view.section_uploaded(Vector3i.ZERO)
	view.sync()
	check(not node.visible and view.active.has(fine),"same-size swap detects an unreported empty unload")
	host.terrain_uploaded.erase(Vector3i.ZERO)
	host.terrain_uploaded[last] = true
	view.section_uploaded(last)
	view.sync()
	host.bridge.snapshot.tiles = [_entry(fine,2)]
	host.terrain_uploaded.erase(last)
	view.sync()
	check(node.visible and not view.active.has(fine) and view.coverage_ratio==0.5,"edited inactive tile stays absent on reversal")
	view.horizon_applied = false
	view.clear()
	check(view.uploaded_sections.is_empty() and view.tiles_by_root.is_empty() and view.covered_columns==0,"session reset drops cached coverage")
	host.free()

func _pool() -> void:
	var parent := Vector3i(0,2,0)
	var host := _fixture({"epoch":1,"center":Vector2i.ZERO,"wanted":[parent],"roots":[Vector3i(0,32,0)],"tiles":[]})
	var view: Node3D = host.get_node("DistantTerrain")
	var mesh := ArrayMesh.new()
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3.ZERO,Vector3.RIGHT,Vector3.UP])
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES,arrays)
	for i in range(96):
		var node := MeshInstance3D.new()
		node.mesh = mesh
		host.add_child(node)
		check(view.retain_unloaded(Vector3i((i/8%4)*16,(i%8)*16,(i/32)*16),node),"admit all 96 distinct sections")
	var extra := MeshInstance3D.new()
	extra.mesh = mesh
	host.add_child(extra)
	check(not view.retain_unloaded(Vector3i(64,0,0),extra) and extra.get_parent()==host,"97th section stays with caller")
	check(view.retain_unloaded(Vector3i.ZERO,extra) and view.fallback.size()==96 and view.fallback_vertices==288,"replace an existing slot at capacity")
	_add(view,parent)
	view.sync()
	check(view.fallback.size()==96 and not view.active.has(parent),"forbidden coarse mesh cannot retire fallback")
	host.state.body_position = Vector3(160,0,160)
	host.bridge.snapshot.epoch = 2
	host.bridge.snapshot.center = Vector2i(10,10)
	view.sync()
	check(view.active.has(parent) and view.fallback.size()==64 and view.fallback_vertices==192 and view.fallback_expired==0,"selected ancestor replaces exactly four columns outside the guard")
	for entry in view.fallback.values(): entry.created = Time.get_ticks_msec()-3001
	view.fallback_check_at = 0
	view.sync()
	check(view.fallback.is_empty() and view.fallback_expired==64 and view.fallback_vertices==0,"all uncovered slots expire at original deadline")
	host.free()
