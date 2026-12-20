extends Node3D
## Presentation only. Anchor is the ground centre in parent coordinates.
## Feed ordered display poses, not inputs, velocity or simulation time.
const Model = preload("res://src/vehicle_model.gd")
const Piece = Model.Piece
const Finish = Model.Finish
const RADIUS := 0.25
const HALF_TRACK := 0.58
const MOUNTS := [
	Vector3(0,RADIUS,-0.76), Vector3(0,RADIUS,0.76),
	Vector3(0,0.30,0), Vector3(0,0.30,-0.74), Vector3(0,0.30,0.74),
]
const PARTS := [Piece.BEAM, Piece.BEAM, Piece.SEAT, Piece.ENGINE, Piece.CARGO]
const NAMES := ["FrontAxle", "RearAxle", "Seat", "Engine", "CargoBox"]
static var _shared: WeakRef
var _models: Model
var _slots: Array[MeshInstance3D] = []
var _wheels: Array[MeshInstance3D] = []
var _durability := PackedInt32Array([-1, -1, -1, -1, -1])
var _vehicle_id := 0
var _yaw := 0.0
var _restarted := true
var _travel := 0.0

func _init() -> void:
	if _shared != null:
		_models = _shared.get_ref()
	if _models == null:
		_models = Model.new()
		_shared = weakref(_models)
	_mesh_node(self, "Frame", Vector3.ZERO).mesh = _models.piece(Piece.FRAME)
	for i in MOUNTS.size():
		var part := _mesh_node(self, NAMES[i], MOUNTS[i])
		_slots.append(part)
		if i < 2:
			part.mesh = _models.piece(Piece.STANDS)
			for side in [-1, 1]:
				var label := "Left" if side < 0 else "Right"
				_wheels.append(_mesh_node(part, label, Vector3(side*HALF_TRACK,0,0)))
	hide()

func _mesh_node(parent: Node3D, label: String, pivot: Vector3) -> MeshInstance3D:
	var node := MeshInstance3D.new()
	node.name = label
	node.position = pivot
	parent.add_child(node)
	return node

## Call on disconnect, despawn or before returning this node to a pool.
func reset() -> void:
	hide()
	_vehicle_id = 0
	_yaw = 0.0
	_restarted = true
	_travel = 0.0
	transform = Transform3D.IDENTITY
	for i in _slots.size():
		_install(i, -1)
	for wheel in _wheels:
		wheel.rotation = Vector3.ZERO

## Positive i64 ID. Durability in VehicleSlot::ALL order, -1 absent, 0 broken,
## 1..99 worn, 100 sound. Mark discontinuous corrections and teleports as snap.
## Invalid display data leaves the previous sample intact.
func sync_vehicle(id: int, anchor: Vector3, yaw: float, durability: PackedInt32Array,
		snap := false) -> bool:
	if id <= 0 or not anchor.is_finite() or not is_finite(yaw) or durability.size() != 5:
		return false
	for hp in durability:
		if hp < -1 or hp > 100:
			return false
	var delta := anchor - position
	_restarted = snap or id != _vehicle_id or delta.length_squared() > 4.0
	var heading := lerp_angle(_yaw, yaw, 0.5)
	_travel = 0.0 if _restarted else delta.dot(Vector3(sin(heading), 0, -cos(heading)))
	if is_zero_approx(_travel): _travel = 0.0
	for i in _slots.size():
		var replaced := _restarted or _durability[i] < 0 or durability[i] < 0
		_install(i, durability[i])
		if i >= 2: continue
		for j in range(i*2, i*2+2):
			var wheel := _wheels[j]
			if replaced:
				wheel.rotation.x = 0.0
			elif _travel != 0.0:
				# For -Z motion the bottom of the tyre moves towards +Z.
				wheel.rotation.x = wrapf(wheel.rotation.x - _travel / RADIUS, -PI, PI)
	_vehicle_id = id
	_yaw = yaw
	position = anchor
	rotation.y = -yaw
	show()
	return true

func _install(slot: int, hp: int, force := false) -> void:
	if not force and hp == _durability[slot]: return
	_durability[slot] = hp
	var finish := Finish.SOUND if hp == 100 else Finish.WORN
	if hp == 0: finish = Finish.BROKEN
	var part := _slots[slot]
	if slot < 2:
		part.mesh = _models.piece(Piece.STANDS) if hp < 0 else _models.piece(Piece.BEAM, finish)
		for j in range(slot*2, slot*2+2):
			_wheels[j].mesh = null if hp < 0 else _models.piece(Piece.WHEEL, finish)
	else:
		part.mesh = null if hp < 0 else _models.piece(PARTS[slot], finish)
