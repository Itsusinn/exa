extends SceneTree
## Synthetic sections. MultiMesh transform readback needs a graphics driver.
const View = preload("res://src/vegetation_view.gd")
var scene: Node3D
var view: View
var failed := false

func _initialize() -> void:
	call_deferred("_run")

func _check(ok: bool, message: String) -> void:
	if not ok:
		push_error(message)
		failed = true

func _section(origin: Vector3i) -> MeshInstance3D:
	var node := MeshInstance3D.new()
	node.mesh = ArrayMesh.new()
	scene.terrain_root.add_child(node)
	scene.terrain_nodes[origin] = node
	return node

func _drain() -> void:
	for frame in 128:
		view._process(0.0)
		_check(view.uploads_last_frame <= View.UPLOADS_PER_FRAME,"Frame upload cap")
		_check(view.instances <= View.MAX_INSTANCES and view.batches.size() <= View.MAX_BATCHES,"Resident caps")
		if view.pending.is_empty(): return
	_check(false,"Vegetation uploads did not settle")

func _check_ground_meshes() -> void:
	var triangles := {"pebble":12,"litter":10,"straw":16,"rush":20,"frost_rock":15}
	for kind in triangles:
		var mesh: ArrayMesh = view.meshes[kind]
		var material: ShaderMaterial = mesh.surface_get_material(0)
		var wind: float = material.get_shader_parameter("bend")
		var positions: PackedVector3Array = mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
		_check(positions.size()==triangles[kind]*3,"Ground triangle count "+kind)
		# Worst-case yaw, instance scale, anchor jitter and wind. Equipment
		# exclusions consider only the air cell directly above this face.
		var rooted := false
		for p in positions:
			rooted = rooted or p.y <= 0.0
			_check(Vector2(p.x,p.z).length()*1.2 + 0.08 + wind < 0.5 and p.y*1.2 < 1.0,
				"Single-cell clearance "+kind)
		_check(rooted,"Touches the supporting face "+kind)

func _run() -> void:
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	view = scene.vegetation
	view.set_process(false)
	var configured := preload("res://src/app_config.gd").environment("VEGETATION") != "0"
	_check(view.enabled == configured,"Environment switch")
	_check(view.v4_enabled == (preload("res://src/app_config.gd").environment("V4") != "0"),"V4 environment")
	scene.set_v4_enabled(false)
	scene.camera.position = Vector3.ZERO
	var water: Shader = scene.water_material.shader
	var origin := Vector3i(-16,0,0)
	var parent := _section(origin)
	var point := Vector3(-1,1,2)
	var anchors := {"grass":PackedVector3Array([point,point+Vector3.UP])}
	scene.set_vegetation_enabled(false)
	view.replace_section(origin,parent,anchors)
	_drain()
	_check(parent.get_child_count() == 0 and view.instances == 0,"Disabled before arrival")
	scene.set_vegetation_enabled(true)
	_drain()
	_check(view.instances == 2 and parent.get_child_count() == 1,"One batch per section and kind")
	var batch: MultiMeshInstance3D = parent.get_child(0)
	var multi := batch.multimesh
	var grass: ShaderMaterial = multi.mesh.surface_get_material(0)
	_check(grass.get_shader_parameter("v4_enabled") == false,"V3 before mesh creation")
	scene.set_v4_enabled(true)
	_check(grass.get_shader_parameter("v4_enabled") == true and batch.multimesh == multi,"Live V4 switch")
	var first := multi.get_instance_transform(0)
	_check((batch.position+first.origin).is_equal_approx(point),"World anchor with negative origin")
	_check(multi.use_custom_data and multi.custom_aabb.has_point(first.origin),"Custom data and wind bounds")
	_check(first.basis.x.length() >= 0.799 and first.basis.x.length() <= 1.201,"Instance scale")
	parent.hide()
	_check(view.stats().visible_instances == 0,"Near handoff visibility")
	parent.show()
	_drain()
	_check(view.uploads_last_frame == 0 and batch.multimesh == multi,"Stationary reuse")
	scene.set_vegetation_enabled(false)
	_check(parent.get_child_count() == 0 and view.instances == 0,"Immediate toggle cleanup")
	_check(scene.water_material.shader == water,"Water shader preserved")
	_check(scene.material.get_shader_parameter("vegetation_enabled") == false,"Voxel switch off")
	scene.set_v4_enabled(false)
	scene.set_vegetation_enabled(true)
	_drain()
	_check(scene.material.get_shader_parameter("vegetation_enabled") == true,"Voxel switch on")
	var restored: MultiMesh = parent.get_child(0).multimesh
	_check(grass.get_shader_parameter("v4_enabled") == false,"Cached material follows switch while hidden")
	scene.set_v4_enabled(true)
	_check(restored.mesh == multi.mesh and restored.get_instance_transform(0) == first,"Stable placement and cached mesh")
	scene.camera.position = Vector3(1000,0,0)
	_drain()
	_check(view.instances == 0,"Teleport drops old batches")
	scene.camera.position = Vector3.ZERO
	_drain()
	view.replace_section(origin,parent,{})
	_check(parent.get_child_count() == 0,"Edit to bare section")
	view.replace_section(origin,parent,anchors)
	_drain()
	scene._remove_terrain(origin,true)
	_check(scene.distant.fallback.has(origin) and parent.get_child_count() == 0,"Fallback retains terrain alone")
	_check(view.sections.is_empty() and view.instances == 0,"Unload releases anchors")
	var edge := Vector3i(32,0,0)
	view.replace_section(edge,_section(edge),{"grass":PackedVector3Array([Vector3(46,0,0),Vector3(48,0,0)])})
	_drain()
	_check(view.instances == 1,"Cull individual anchors at the outer edge")
	var boundary := {}
	for kind in View.KINDS:
		boundary[kind] = PackedVector3Array([Vector3(33,0,0),Vector3(47,0,0)])
	view.replace_section(edge,scene.terrain_nodes[edge],boundary)
	_drain()
	var pine: ShaderMaterial = view.meshes.pine.surface_get_material(0)
	_check(pine.get_shader_parameter("crown") == true and grass.get_shader_parameter("crown") == false,"Crown fade group")
	scene.camera.position = Vector3.LEFT
	view._process(0.0)
	_check(not view.pending.is_empty() and view.batches.size() == View.KINDS.size(),"Visible boundary batches survive upload queue")
	scene.camera.position = Vector3.ZERO
	_drain()
	_check(view.instances == 2*View.KINDS.size(),"Reversal cancels obsolete replacements")
	scene._remove_terrain(edge)

	var nearby := {Vector3i(-32,0,-16):true,Vector3i(-16,0,-16):true,
		Vector3i(-16,16,0):true,Vector3i(0,0,0):true,Vector3i(64,0,0):true}
	var device := {"kind":0,"origin":Vector3i(-16,15,-1),"diameter":2,"height":3}
	view.sync_equipment(1,{42:device},nearby)
	_check(view.refresh_pending.size() == 3 and view.refresh_pending.has(Vector3i(-32,0,-16)),
		"Cross-section placement includes negative face neighbour")
	view.refresh_pending.clear()
	device["revision"] = 2
	view.sync_equipment(2,{42:device},nearby)
	_check(view.refresh_pending.is_empty(),"Telemetry changes do not refresh anchors")
	device.origin = Vector3i(4,2,4)
	view.sync_equipment(3,{42:device},nearby)
	_check(view.refresh_pending.size() == 4 and not view.refresh_pending.has(Vector3i(64,0,0)),
		"Only old and new footprints invalidate")
	view.refresh_pending.clear()
	view.sync_equipment(4,{},nearby)
	_check(view.refresh_pending.keys() == [Vector3i.ZERO],"Removal restores ground anchors locally")
	view.remove_section(Vector3i.ZERO)
	_check(view.refresh_pending.is_empty(),"Unload cancels equipment refresh")

	for x in range(-1,2):
		for z in range(-1,2):
			var cell := Vector3i(x*16,0,z*16)
			var points := PackedVector3Array()
			for i in View.MAX_PER_BATCH+1:
				points.append(Vector3(cell)+Vector3(i%16,1,i/16.0))
			var dense := {}
			for kind in View.KINDS: dense[kind] = points
			view.replace_section(cell,_section(cell),dense)
	view._process(0.0)
	_check(not view.pending.is_empty(),"Burst spreads over frames")
	scene.set_vegetation_enabled(false)
	_check(view.pending.is_empty() and view.instances == 0,"Toggle cancels queued work")
	scene.set_vegetation_enabled(true)
	_drain()
	_check(view.capped and view.instances == View.MAX_INSTANCES,"Dense fixture hits total cap")
	_check(view.meshes.size() == View.KINDS.size(),"Shared mesh per kind")
	_check_ground_meshes()
	print("Vegetation ",view.stats())
	scene.state = {"generation":1}
	scene._clear_world()
	_drain()
	_check(view.sections.is_empty() and view.instances == 0 and view.pending.is_empty(),"Session reset")
	# Sparse sections hit the independent batch limit well below the instance cap.
	for x in range(-2,2):
		for y in range(-2,2):
			for z in range(-2,2):
				var cell := Vector3i(x,y,z)*16
				var sparse := {}
				for kind in View.KINDS:
					sparse[kind] = PackedVector3Array([Vector3(cell)+Vector3(8,8,8)])
				view.replace_section(cell,_section(cell),sparse)
	view.replace_section(edge,_section(edge),{"grass":PackedVector3Array([Vector3(40,1,2)])})
	_drain()
	_check(view.capped and view.batches.size() == View.MAX_BATCHES,"Sparse fixture hits batch cap")
	scene._clear_world()
	view.replace_section(origin,_section(origin),anchors)
	_drain()
	_check(view.instances == 2,"New session accepts only fresh anchors")
	scene._disconnect_game()
	_check(view.sections.is_empty() and view.instances == 0,"Disconnect")
	scene.free()
	quit(1 if failed else 0)
