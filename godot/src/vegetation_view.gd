extends Node
## Only resident near meshes own batches. A section keeps its source anchors
## across display toggles, never across voxel invalidation or fallback handoff.
const Assets = preload("res://src/vegetation_assets.gd")
const KINDS := ["broadleaf","birch","pine","grass","flower","shrub","pebble","litter",
	"straw","rush","frost_rock"]
const MAX_PER_BATCH := 256
const MAX_BATCHES := 512
const MAX_INSTANCES := 16384
const UPLOADS_PER_FRAME := 6
const BUDGET_USEC := 750
# Rounding the eye moves it by at most sqrt(3)/2 m. The resulting boundary
# stays beyond the shader fade at 46 m and inside the 48 m residency limit.
const RADIUS := 47.0
const HALF_DIAGONAL := 14.0
const INNER_SQUARED := (RADIUS-HALF_DIAGONAL) ** 2
const OUTER_SQUARED := (RADIUS+HALF_DIAGONAL) ** 2
var camera: Camera3D
var enabled := true
var v4_enabled := true
var sections := {}
var meshes := {}
var batches := {}
var pending := {}
var _upload_keys: Array[Vector4i] = []
var instances := 0
var uploads_last_frame := 0
var upload_usec_last_frame := 0
var peak_instances := 0
var capped := false
var _eye := Vector3.INF
var _dirty := {}
var _equipment_revision := -1
var _footprints := {}
var refresh_pending := {}

# Geometry changes reuse IndustryView's latest snapshot. Telemetry never
# requires a new footprint scan.
func sync_equipment(revision: int, records: Dictionary, terrain: Dictionary) -> void:
	if revision == _equipment_revision: return
	_equipment_revision = revision
	var current := {}
	for id in records:
		var device: Dictionary = records[id]
		# diameter exposes size.x. Only the 2x1x3 exchanger is non-square.
		var depth: int = 3 if device.kind == preload("res://src/industry_models.gd").Kind.HEAT_EXCHANGER else device.diameter
		var bounds := AABB(Vector3(device.origin),Vector3(device.diameter,device.height,depth))
		current[id] = bounds
		if _footprints.get(id) != bounds: _invalidate_bounds(bounds,terrain)
	for id in _footprints:
		if current.get(id) != _footprints[id]: _invalidate_bounds(_footprints[id],terrain)
	_footprints = current

func _invalidate_bounds(bounds: AABB, terrain: Dictionary) -> void:
	# Include face neighbours. Floor before converting to support negative cells.
	var low := Vector3i(((bounds.position-Vector3.ONE)/16.0).floor())*16
	var high := Vector3i((bounds.end/16.0).floor())*16
	for x in range(low.x,high.x+1,16):
		for y in range(low.y,high.y+1,16):
			for z in range(low.z,high.z+1,16):
				var origin := Vector3i(x,y,z)
				if not terrain.has(origin): continue
				remove_section(origin)
				refresh_pending[origin] = true

func replace_section(origin: Vector3i, parent: MeshInstance3D, anchors: Dictionary) -> void:
	remove_section(origin)
	if anchors.is_empty(): return
	sections[origin] = {"parent":parent,"anchors":anchors}
	if enabled: _dirty[origin] = true

func remove_section(origin: Vector3i) -> void:
	refresh_pending.erase(origin)
	if not sections.erase(origin): return
	_dirty.erase(origin)
	for index in KINDS.size():
		var key := Vector4i(origin.x,origin.y,origin.z,index)
		pending.erase(key)
		_drop(key)
	if capped:
		for other in sections: _dirty[other] = true
		capped = false

func _drop(key: Vector4i) -> void:
	if not batches.has(key): return
	var node: MultiMeshInstance3D = batches[key].node
	instances -= node.multimesh.instance_count
	node.free()
	batches.erase(key)

func set_v4_enabled(value: bool) -> void:
	v4_enabled = value
	if not value:
		for key in pending: _drop(key)
	for mesh: ArrayMesh in meshes.values():
		var material: ShaderMaterial = mesh.surface_get_material(0)
		material.set_shader_parameter("v4_enabled",value)

func set_enabled(value: bool) -> void:
	if enabled == value: return
	enabled = value
	_reset_display()
	if enabled:
		for origin in sections: _dirty[origin] = true

func _reset_display() -> void:
	_upload_keys.clear()
	for key in batches.keys(): _drop(key)
	pending.clear()
	_dirty.clear()
	_eye = Vector3.INF
	capped = false
	uploads_last_frame = 0
	upload_usec_last_frame = 0

func clear() -> void:
	_reset_display()
	_equipment_revision = -1
	_footprints.clear()
	refresh_pending.clear()
	sections.clear()
	peak_instances = 0

func _process(_delta: float) -> void:
	uploads_last_frame = 0
	upload_usec_last_frame = 0
	if not enabled or sections.is_empty(): return
	var eye := camera.position.round()
	if eye != _eye:
		var previous := _eye
		_eye = eye
		for origin: Vector3i in sections:
			var center := Vector3(origin) + Vector3(8,8,8)
			var before := center.distance_squared_to(previous)
			var after := center.distance_squared_to(eye)
			# Interior batches cannot change while entirely inside both spheres.
			if not capped and maxf(before,after) < INNER_SQUARED: continue
			if minf(before,after) > OUTER_SQUARED: continue
			_dirty[origin] = true
		capped = false
	for origin in _dirty:
		_select(origin)
	_dirty.clear()
	if pending.is_empty(): return
	var started := Time.get_ticks_usec()
	var attempts := 0
	# Snapshot only the FIFO prefix before erasing entries during upload.
	_upload_keys.clear()
	for key: Vector4i in pending:
		_upload_keys.append(key)
		if _upload_keys.size() == UPLOADS_PER_FRAME: break
	for key: Vector4i in _upload_keys:
		if attempts > 0 and Time.get_ticks_usec()-started >= BUDGET_USEC: break
		attempts += 1
		var points: PackedVector3Array = pending[key]
		pending.erase(key)
		# Retire the previous selection only when its replacement is ready.
		_drop(key)
		if batches.size() >= MAX_BATCHES or instances+points.size() > MAX_INSTANCES:
			capped = true
			if not v4_enabled and (batches.size() >= MAX_BATCHES or instances == MAX_INSTANCES):
				pending.clear()
				break
			continue
		_upload(key,points)
		uploads_last_frame += 1
	upload_usec_last_frame = Time.get_ticks_usec()-started

func _select(origin: Vector3i) -> void:
	var anchors: Dictionary = sections[origin].anchors
	var distance_sq := (Vector3(origin)+Vector3(8,8,8)).distance_squared_to(_eye)
	for index in KINDS.size():
		var kind: String = KINDS[index]
		if not anchors.has(kind): continue
		var key := Vector4i(origin.x,origin.y,origin.z,index)
		var points := PackedVector3Array()
		if distance_sq <= OUTER_SQUARED:
			var source: PackedVector3Array = anchors[kind]
			if distance_sq < INNER_SQUARED and source.size() <= MAX_PER_BATCH:
				points = source
			else:
				for point in source:
					if point.distance_squared_to(_eye) <= RADIUS*RADIUS:
						points.append(point)
						if points.size() == MAX_PER_BATCH: break
		if batches.has(key) and batches[key].points == points:
			pending.erase(key)
			continue
		# A radius change can alter one outer anchor while the rest of
		# the batch is still visible. Edits always invalidate immediately.
		if points.is_empty() or not v4_enabled: _drop(key)
		if points.is_empty(): pending.erase(key)
		else: pending[key] = points

func _upload(key: Vector4i, points: PackedVector3Array) -> void:
	var kind: String = KINDS[key.w]
	if not meshes.has(kind):
		var mesh := Assets.make_mesh(kind)
		var material: ShaderMaterial = mesh.surface_get_material(0)
		material.set_shader_parameter("v4_enabled",v4_enabled)
		meshes[kind] = mesh
	var origin := Vector3i(key.x,key.y,key.z)
	var multi := MultiMesh.new()
	multi.transform_format = MultiMesh.TRANSFORM_3D
	multi.use_custom_data = true
	multi.mesh = meshes[kind]
	multi.instance_count = points.size()
	var mesh_bounds := multi.mesh.get_aabb()
	var local_origin := Vector3(origin)
	var bounds := AABB()
	for i in points.size():
		var point := points[i]
		# Stable per anchor, independent of array order and distance filtering.
		var seed_bits := hash(point)
		var angle := (seed_bits & 255) * (TAU/256.0)
		var scale_factor := 0.8 + ((seed_bits >> 8) & 255) * (0.4/255.0)
		var basis := Basis(Vector3.UP,angle).scaled(Vector3.ONE*scale_factor)
		var transform := Transform3D(basis,point-local_origin)
		multi.set_instance_transform(i,transform)
		multi.set_instance_custom_data(i,Color(((seed_bits >> 16) & 255)/255.0,((seed_bits >> 24) & 255)/255.0,0,1))
		var box := transform * mesh_bounds
		bounds = box if i == 0 else bounds.merge(box)
	multi.custom_aabb = bounds.grow(0.5) # Include wind displacement.
	var node := MultiMeshInstance3D.new()
	node.name = "Vegetation_" + kind
	node.position = local_origin
	node.multimesh = multi
	node.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
	sections[origin].parent.add_child(node)
	batches[key] = {"node":node,"points":points}
	instances += points.size()
	peak_instances = maxi(peak_instances,instances)

func stats() -> Dictionary:
	var counts := {}
	var visible_instances := 0
	for key: Vector4i in batches:
		var kind: String = KINDS[key.w]
		var node: MultiMeshInstance3D = batches[key].node
		var count := node.multimesh.instance_count
		counts[kind] = int(counts.get(kind,0))+count
		if node.is_visible_in_tree(): visible_instances += count
	return {
		"enabled":enabled,"sections":sections.size(),"batches":batches.size(),
		"instances":instances,"visible_instances":visible_instances,"by_kind":counts,
		"max_instances":MAX_INSTANCES,"peak_instances":peak_instances,
		"max_batches":MAX_BATCHES,"capped":capped,"cached_meshes":meshes.size(),
		"pending":pending.size()+_dirty.size()+refresh_pending.size(),
		"refresh_pending":refresh_pending.size(),"uploads_last_frame":uploads_last_frame,
		"upload_usec_last_frame":upload_usec_last_frame,
	}
