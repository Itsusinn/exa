extends SceneTree
## Run with --headless --path godot --script res://tests/render_update_cache.gd
const Actor := preload("res://src/actor_visual.gd")
const Instruments := preload("res://src/industry_instruments.gd")
const Vegetation := preload("res://src/vegetation_view.gd")
var failed := false

func _check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func _initialize() -> void:
	_actor()
	_instruments()
	_vegetation()
	quit(int(failed))

func _actor() -> void:
	var actor := Actor.new()
	var row := {"id":1, "kind":0, "hp":10, "position":Vector3.ZERO, "yaw":PI}
	actor.sync_actor(row)
	var torso := actor._torso.transform
	for i in 32:
		actor.sync_actor(row)
		actor._breath += 0.01
		_check(not actor._pose(), "Idle breathing must skip head and limbs")
	_check(actor._torso.transform != torso, "Breathing continues")
	row.position.x += 0.25
	actor.sync_actor(row)
	actor._advance(0.04)
	var leg := actor._legs[0].transform
	_check(leg.origin.y > 0.62 and leg.basis != Basis.IDENTITY, "Moving boot")
	row.hp -= 1
	actor.sync_actor(row)
	_check(actor._torso.rotation.z < 0 and actor._legs[0].transform == leg, "Recoil preserves gait")
	actor._update_distance(900)
	row.position.x += 20
	row.kind = 1
	actor.sync_actor(row)
	actor._update_distance(400)
	_check(actor._arms[0].rotation.x > 0.3 and actor._legs[0].basis == Basis.IDENTITY, "Near reset")
	actor.free()

func _instruments() -> void:
	var node := MeshInstance3D.new()
	var reading := {"status":"idle", "volume_m3":1.0, "capacity_m3":4.0, "pressure_pa":120000.0}
	var device := {"kind":Instruments.KIND.TANK, "id":1, "diameter":2, "height":3, "axis":0, "reading":reading}
	var first := Instruments.sync_device(node, device)
	if not Instruments._enabled:
		_check(not first and node.get_child_count() == 0, "V5 fallback")
		node.free()
		return
	_check(first, "First tank display")
	for i in 24:
		device.revision = i
		_check(not Instruments.sync_device(node, device.duplicate(true)), "Unchanged display inputs")
	reading.volume_m3 = 2.0
	_check(Instruments.sync_device(node, device), "In-place change at same revision")
	_check(node.get_node("Instruments/Quantity").text.contains("50.0%"), "Live quantity")
	device.height = 4
	_check(Instruments.sync_device(node, device), "Shape rebuild invalidates readings")
	reading.status = "暂停：测试"
	_check(Instruments.sync_device(node, device) and not node.get_node("Instruments/Liquid").visible, "Pause")
	device.kind = Instruments.KIND.PUMP
	device.enabled = false
	reading.status = "flowing"
	reading.flow_m3_s = 0.001
	_check(Instruments.sync_device(node, device), "Pump replaces tank")
	device.enabled = true
	_check(Instruments.sync_device(node, device), "Control update without flow change")
	reading.flow_m3_s = -0.001
	_check(Instruments.sync_device(node, device) and node.get_node("Instruments/Flow").text.contains("-1.000"), "Flow reversal")
	node.free()

func _vegetation() -> void:
	var view := Vegetation.new()
	view.camera = Camera3D.new()
	var parent := MeshInstance3D.new()
	var anchors := {}
	for kind in Vegetation.KINDS:
		anchors[kind] = PackedVector3Array([Vector3(33,0,0), Vector3(47,0,0)])
	view.replace_section(Vector3i(32,0,0), parent, anchors)
	view._process(0.0)
	_check(view._upload_keys.size() == Vegetation.UPLOADS_PER_FRAME, "Snapshot only upload prefix")
	_check(view.pending.size() + view.uploads_last_frame == anchors.size(), "No skipped work")
	for i in anchors.size(): view._process(0.0)
	view.camera.position = Vector3.LEFT
	view._process(0.0)
	_check(not view.pending.is_empty() and view.batches.size() == anchors.size(), "Retain old boundary")
	view.camera.position = Vector3.ZERO
	for i in anchors.size(): view._process(0.0)
	_check(view.instances == 2 * anchors.size() and view.pending.is_empty(), "Reversal")
	view.clear()
	_check(view._upload_keys.is_empty() and parent.get_child_count() == 0, "Session cleanup")
	parent.free()
	view.camera.free()
	view.free()
