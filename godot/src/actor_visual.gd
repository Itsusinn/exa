extends Node3D
## Only the root consumes authoritative transforms. All motion is local to joints.
const Model := preload("res://src/actor_model.gd")
const TELEPORT_METRES := 2.0

var _id := -1
var _kind := -1
var _hp := 0
var _yaw := INF
var _last_swing := INF
var _last_hurt := INF
var _breath := 0.0
var _phase := 0.0
var _travel := 0.0
var _stride := 0.0
var _hurt := 0.0
var _far := false
var _lod_timer := 0.0
var _torso: MeshInstance3D
var _head: MeshInstance3D
var _arms: Array[MeshInstance3D] = []
var _legs: Array[MeshInstance3D] = []
var _distant: MeshInstance3D

func sync_actor(actor: Dictionary) -> void:
	var next: Vector3 = actor.position
	var offset := next - position
	var rebuild: bool = _kind != actor.kind
	var reset: bool = rebuild or _id != actor.id or offset.length_squared() >= TELEPORT_METRES ** 2
	if position != next:
		position = next
	if _yaw != actor.yaw:
		_yaw = actor.yaw
		rotation.y = -_yaw
	_id = actor.id
	_kind = actor.kind
	if rebuild:
		_equip(Model.parts(_kind == 1))
	if reset:
		_reset_motion()
	elif not _far:
		# A changed actor array may contain unchanged peers. Never use array
		# update frequency as speed, or turn vertical motion into footsteps.
		if offset.x != 0.0 or offset.z != 0.0:
			_travel = minf(0.65, _travel + Vector2(offset.x, offset.z).length())
		if actor.hp < _hp:
			_hurt = 1.0
			_pose()
	_hp = actor.hp

func _joint(parent: Node3D, label: String, pivot: Vector3) -> MeshInstance3D:
	var joint := MeshInstance3D.new()
	joint.name = label
	joint.position = pivot
	joint.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
	parent.add_child(joint)
	return joint

func _equip(parts: Dictionary) -> void:
	if _torso == null:
		_torso = _joint(self, "Torso", Vector3(0, 0.62, 0))
		_head = _joint(_torso, "Head", Vector3(0, 0.68, 0))
		for side in [-1, 1]:
			var label := "Left" if side < 0 else "Right"
			_arms.append(_joint(_torso, label + "Arm", Vector3(side*0.32, 0.64, 0)))
			_legs.append(_joint(self, label + "Leg", Vector3(side*0.135, 0.62, 0)))
		_distant = _joint(self, "Distant", Vector3.ZERO)
		_distant.hide()
	_torso.mesh = parts.Torso
	_head.mesh = parts.Head
	_arms[0].mesh = parts.LeftArm
	_arms[1].mesh = parts.RightArm
	for leg in _legs:
		leg.mesh = parts.Leg
	_distant.mesh = parts.Distant

func _reset_motion() -> void:
	_last_swing = INF
	_phase = 0.0
	_travel = 0.0
	_stride = 0.0
	_hurt = 0.0
	_breath = float(_id % 17) * TAU / 17.0
	if not _far:
		_pose()

func _update_distance(distance_squared: float) -> void:
	var far_now := distance_squared > (24.0 ** 2 if _far else 28.0 ** 2)
	if far_now == _far:
		return
	_far = far_now
	_torso.visible = not _far
	for leg in _legs:
		leg.visible = not _far
	_distant.visible = _far
	_reset_motion()

func _process(delta: float) -> void:
	if _torso == null:
		return
	_lod_timer -= delta
	if _lod_timer <= 0.0:
		_lod_timer = 0.18
		var camera := get_viewport().get_camera_3d()
		if camera != null:
			_update_distance(global_position.distance_squared_to(camera.global_position))
	if not _far:
		_advance(delta)

func _advance(delta: float) -> void:
	var step := minf(_travel, 6.0 * delta)
	_travel -= step
	_phase = fmod(_phase + step * TAU / 1.65, TAU)
	_stride = move_toward(_stride, 1.0 if step > 0.0001 else 0.0, delta * 6.0)
	_hurt = move_toward(_hurt, 0.0, delta * 4.5)
	_breath = fmod(_breath + delta * 2.3, TAU)
	_pose()

## Returns whether the local head and limb pose changed. Breathing is continuous.
func _pose() -> bool:
	var enemy := _kind == 1
	var swing := sin(_phase) * _stride
	var inhale := sin(_breath)
	var lean := -0.105 if enemy else 0.0
	_torso.position.y = 0.62 + 0.005 * inhale + 0.014 * absf(swing)
	_torso.rotation = Vector3(lean + 0.009 * inhale + 0.16 * _hurt, swing * 0.055, -0.08 * _hurt)
	if swing == _last_swing and _hurt == _last_hurt:
		return false
	var move_legs := swing != _last_swing
	_last_swing = swing
	_last_hurt = _hurt
	_head.rotation = Vector3(-lean * 0.6 + 0.08 * _hurt, -swing * 0.04, 0.065 if enemy else 0.0)
	for i in 2:
		var opposite := swing if i == 0 else -swing
		var rest := (0.41 if i == 0 else 0.27) if enemy else 0.0
		_arms[i].rotation.x = rest - opposite * 0.34 - _hurt * 0.13
		if move_legs:
			# Combine the boot lift and rotation in one local transform.
			var pivot := Vector3(-0.135 if i == 0 else 0.135, 0.62 + 0.058 * absf(opposite), 0)
			_legs[i].transform = Transform3D(Basis(Vector3.RIGHT, opposite * 0.42), pivot)
	return true
