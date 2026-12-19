extends Node3D
## The caller owns the world pose or hand socket. Only the child animates.
const Models = preload("res://src/item_models.gd")
var _model := MeshInstance3D.new()
var _held := false
var _phase := 0.0
var _center := Vector3.ZERO

func _init() -> void:
	add_child(_model)
	set_process(false)

func _ready() -> void:
	set_process(not _held and _model.mesh != null)

func set_item(item_id: String, held: bool) -> void:
	var mesh := Models.for_item(item_id)
	if _held == held and _model.mesh == mesh:
		return
	_held = held
	_model.mesh = mesh
	_model.transform = Transform3D.IDENTITY
	_model.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF if held else GeometryInstance3D.SHADOW_CASTING_SETTING_ON
	set_process(not held and mesh != null)
	if not held and mesh != null:
		_center = mesh.get_aabb().get_center()
		_phase = 0.0
		_process(0.0)

func _process(delta: float) -> void:
	_phase = fmod(_phase + delta * 0.65, TAU)
	var spin := Basis(Vector3.UP, _phase).scaled(Vector3.ONE * 0.38)
	_model.transform = Transform3D(spin, Vector3.UP * (0.28 + 0.028 * sin(3.0 * _phase)) - spin * _center)
