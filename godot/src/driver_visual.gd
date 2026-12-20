extends "res://src/vehicle_visual.gd"
## One node replaces VehicleVisual for both parked and occupied vehicles.
## Feed complete, ordered display samples. Reset on despawn or disconnect.
const Actor = preload("res://src/actor_visual.gd")
const Outfit = preload("res://src/driver_model.gd")
const METRES_PER_TURN := 5.0
const THIGH := 0.29
const SHIN := 0.25
const ANKLE := Vector3(0,0.10,0.025)
static var _wardrobe: WeakRef
var _clothes: Outfit
var _rider: Actor
var _shoes: Array[MeshInstance3D] = []
var _crank: MeshInstance3D
var _pedals: Array[MeshInstance3D] = []
var _phase := 0.0
var _driver := 0

func driver_id() -> int:
	return _driver

func reset() -> void:
	_clear_seat()
	super.reset()

## The original vehicle-only API always presents an empty seat.
func sync_vehicle(id: int, anchor: Vector3, yaw: float, durability: PackedInt32Array,
		snap := false) -> bool:
	if not super.sync_vehicle(id, anchor, yaw, durability, snap):
		return false
	_clear_seat()
	return true

## driver=0 means unoccupied. view is the player's absolute Rust yaw/pitch.
## local_id=0 for a spectator. Neither the camera nor actor roots are moved.
func sync_driver(sample: Dictionary, local_id: int, snap := false) -> bool:
	if typeof(sample.get("id")) != TYPE_INT or typeof(sample.get("driver")) != TYPE_INT \
			or typeof(sample.get("anchor")) != TYPE_VECTOR3 or typeof(sample.get("yaw")) != TYPE_FLOAT \
			or typeof(sample.get("durability")) != TYPE_PACKED_INT32_ARRAY \
			or typeof(sample.get("view")) != TYPE_VECTOR2:
		return false
	var player: int = sample.driver
	var hp: PackedInt32Array = sample.durability
	var anchor: Vector3 = sample.anchor
	var view: Vector2 = sample.view
	if player < 0 or player > 0x7fffffff or local_id < 0 or local_id > 0x7fffffff \
			or hp.size() != 5 or (player != 0 and (hp[0] < 0 or hp[1] < 0 or hp[2] <= 0)) \
			or not view.is_finite() or absf(view.x) > TAU + 0.000001 or absf(view.y) > 1.5 \
			or absf(sample.yaw) > TAU + 0.000001 or absf(anchor.x) > 32768 \
			or absf(anchor.z) > 32768 or anchor.y < 0 or anchor.y > 128:
		return false
	var changed: bool = player != _driver or sample.id != _vehicle_id
	var refit := hp[2] != _durability[2]
	if not super.sync_vehicle(sample.id, anchor, sample.yaw, hp, snap):
		return false
	if changed:
		_clear_seat()
	if player == 0:
		return true
	_driver = player
	if _crank == null or refit:
		_fit_controls()
	if _restarted or changed:
		_phase = 0.0
	else:
		_phase = wrapf(_phase - _travel * TAU / METRES_PER_TURN, -PI, PI)
	_crank.rotation.x = _phase
	if player == local_id:
		_remove_body()
	else:
		if _rider == null: _seat_body()
		# Fade the turn through the rear blind spot instead of flipping at PI.
		var turn := angle_difference(_yaw, view.x)
		var relative := clampf(turn, -0.85, 0.85) * (1.0 - smoothstep(1.8, PI, absf(turn)))
		var look := Basis(Vector3.UP, -relative) * Basis(Vector3.RIGHT, clampf(view.y, -0.26, 0.24))
		_rider._head.basis = _rider._torso.basis.transposed() * look
	for i in 2:
		_pedals[i].rotation.x = -_phase
		if _rider != null:
			_bend_leg(i, _crank.transform * _pedals[i].position + ANKLE)
	return true

func _remove_body() -> void:
	if _rider != null:
		_rider.free()
		_rider = null
		_shoes.clear()
		_clothes = null

func _clear_seat() -> void:
	_remove_body()
	if _crank != null:
		_crank.free()
		_crank = null
		_pedals.clear()
		# Restore the current empty finish even when durability didn't change.
		_install(2, _durability[2], true)
	_phase = 0.0
	_driver = 0

func _fit_controls() -> void:
	var seat := _slots[2]
	if _crank == null:
		_crank = _mesh_node(seat, "Crank", Model.SPINDLE)
		_pedals.append(_mesh_node(_crank, "Left", -Model.THROW))
		_pedals.append(_mesh_node(_crank, "Right", Model.THROW))
	var finish := Finish.SOUND if _durability[2] == 100 else Finish.WORN
	seat.mesh = _models.piece(Piece.RIDING_SEAT, finish)
	_crank.mesh = _models.piece(Piece.CRANK, finish)
	for pedal in _pedals:
		pedal.mesh = _models.piece(Piece.PEDAL, finish)

func _seat_body() -> void:
	if _wardrobe != null:
		_clothes = _wardrobe.get_ref()
	if _clothes == null:
		_clothes = Outfit.new()
		_wardrobe = weakref(_clothes)
	_rider = Actor.new()
	_rider.name = "Rider"
	_rider.process_mode = Node.PROCESS_MODE_DISABLED
	_slots[2].add_child(_rider)
	_rider.set_process(false)
	_rider._equip(Actor.Model.parts(false))
	_rider._torso.mesh = _clothes.jacket
	_rider._torso.position = Vector3(0,0.52,-0.045)
	_rider._torso.rotation.x = -0.17
	_rider._joint(_rider, "Hips", Vector3.ZERO).mesh = _clothes.hips
	for i in 2:
		var side := -1 if i == 0 else 1
		var arm := _rider._arms[i]
		var wrist := _rider._forearms[i]
		var shoulder := _rider._torso.transform * arm.position
		var grip := Model.GRIP * Vector3(side,1,1)
		var elbow := _bend(shoulder, grip, 0.32, 0.29, Vector3(side*0.5,0,1))
		var upper := _along(elbow - shoulder)
		arm.basis = _rider._torso.basis.transposed() * upper
		wrist.basis = upper.transposed() * _along(grip - elbow)
		_rider._legs[i].position = Vector3(side*Model.THROW.x,0.54,-0.045)
		var calf := _rider._boots[i]
		calf.mesh = _clothes.shin
		calf.position = Vector3.DOWN * THIGH
		var shoe := _rider._joint(calf, "Shoe", Vector3.DOWN * SHIN)
		shoe.mesh = _clothes.shoe
		_shoes.append(shoe)

func _bend_leg(i: int, ankle: Vector3) -> void:
	var leg := _rider._legs[i]
	var knee := _bend(leg.position, ankle, THIGH, SHIN, Vector3.FORWARD)
	leg.basis = _along(knee - leg.position)
	var lower := _along(ankle - knee)
	_rider._boots[i].basis = leg.basis.transposed() * lower
	_shoes[i].basis = lower.transposed()

## Two rigid links. Project the preferred bend direction into the joint plane.
func _bend(start: Vector3, end: Vector3, a: float, b: float, pole: Vector3) -> Vector3:
	var axis := (end - start).normalized()
	var d := start.distance_to(end)
	var along := (a*a - b*b + d*d) / (2.0*d)
	return start + axis*along + pole.slide(axis).normalized()*sqrt(a*a - along*along)

func _along(direction: Vector3) -> Basis:
	var y := -direction.normalized()
	var x := Vector3.RIGHT.slide(y).normalized()
	return Basis(x, y, x.cross(y))
