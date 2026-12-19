extends Node3D
## Camera child driven exclusively by the host. No input, world queries or
## action outcomes. A pose is an intent even if the server rejects the move.
const Glove = preload("res://src/first_person_glove.gd")
const Item = preload("res://src/item_visual.gd")
const Icons = preload("res://src/item_slot.gd")
const DURATIONS := {"melee": 0.40, "mine": 0.31, "place": 0.26, "pickup": 0.38}
const DEPTH := 0.099

var _sleeve := MeshInstance3D.new()
var _wrist := Node3D.new()
var _glove := MeshInstance3D.new()
var _item := Item.new()
var _held_mesh: MeshInstance3D
var _held := ""
var _action := ""
var _elapsed := 0.0
var _switch := 0.0
var _phase := 0.0
var _stride := 0.0
var _lift := 0.0
var _landing := 0.0
var _airborne := false
var _previous := Vector3.ZERO
var _session := Vector2i(-1,-1)

func _init() -> void:
	visible = false
	add_child(_sleeve)
	_sleeve.mesh = Glove.model(Glove.Pose.SLEEVE)
	_sleeve.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_sleeve.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
	add_child(_wrist)
	_wrist.add_child(_glove)
	_wrist.add_child(_item)
	_glove.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_glove.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
	for part in _item.find_children("*","MeshInstance3D",true,false):
		_held_mesh = part as MeshInstance3D
		part.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
		part.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF

func reset_view() -> void:
	visible = false
	_item.visible = false
	_held = ""
	_action = ""
	_elapsed = 0.0
	_switch = 0.0
	_phase = 0.0
	_stride = 0.0
	_lift = 0.0
	_landing = 0.0
	_airborne = false
	_sleeve.position = Vector3.ZERO
	_wrist.transform = Transform3D.IDENTITY

func play_action(action: String) -> void:
	if visible and DURATIONS.has(action):
		_action = action
		_elapsed = 0.0

func present(state: Dictionary, active: bool, delta: float) -> void:
	if not active or not state.get("ready",false) or state.get("dead",false):
		if visible:
			reset_view()
		return
	var camera := get_parent() as Camera3D
	var size := get_viewport().get_visible_rect().size
	if not camera or size.x <= 0 or size.y <= 0:
		reset_view()
		return
	var dt := maxf(delta,0.0)
	var session := Vector2i(state.get("generation",0),state.get("life_generation",0))
	var current: Vector3 = state.position
	var travel := current - _previous
	if session != _session or travel.length_squared() > 4.0:
		reset_view()
	_session = session
	_previous = current
	if not visible:
		travel = Vector3.ZERO
		_equip(_selected(state))
		visible = true
	else:
		var selected := _selected(state)
		if selected != _held:
			_equip(selected)
			_switch = 1.0
	_motion(travel, bool(state.grounded), bool(state.flying), dt)
	_frame(camera.fov,size.x / size.y)
	_pose(dt)

func _selected(state: Dictionary) -> String:
	var slot: int = state.selected_slot
	var slots: Array = state.inventory_slots
	if slot < 0 or slot >= mini(9,slots.size()):
		return ""
	var stack: Dictionary = slots[slot]
	return str(stack.get("item_id","")) if stack.get("quantity",0) > 0 else ""

func _equip(id: String) -> void:
	_held = id
	_item.visible = not id.is_empty()
	if id.is_empty():
		_glove.mesh = Glove.model(Glove.Pose.RELAXED)
		return
	_item.set_item(id,true)
	if id == "exa:crowbar":
		_glove.mesh = Glove.model(Glove.Pose.GRIP)
		_item.position = Vector3.ZERO
		_item.rotation_degrees = Vector3(-17,34,5)
		_item.scale = Vector3.ONE * 3.65
	else:
		_glove.mesh = Glove.model(Glove.Pose.SUPPORT)
		var supply := id in ["exa:supplies","exa:field_supplies"]
		var length := 1.32 if supply else (1.12 if Icons.BLOCKS.has(id) else 1.25)
		_item.scale = Vector3.ONE * length
		_item.rotation_degrees = Vector3(0,-12 if supply else -21,0)
		# The miniature is centered, but its longest axis may be horizontal.
		var base := _held_mesh.mesh.get_aabb().position.y
		_item.position = Vector3(0.03,0.02 - base * length,-0.12)

func _frame(fov: float, aspect: float) -> void:
	# The host uses KEEP_HEIGHT and a 5 cm near plane. Keep depth independent
	# of FOV so the wrist stays between that plane and nearby world geometry.
	var half_height := DEPTH * tan(deg_to_rad(fov * 0.5))
	var width := minf(aspect,1.70)
	position = Vector3(half_height * width * 0.61,-half_height * 0.54,-DEPTH)
	var unit := half_height * 0.225 * minf(width,1.0)
	scale = Vector3(unit,unit,0.012)

func _motion(travel: Vector3, grounded: bool, flying: bool, dt: float) -> void:
	var distance := Vector2(travel.x,travel.z).length()
	var walking := grounded and not flying
	var speed := minf(1.0,distance / maxf(dt * 3.0,0.001)) if walking else 0.0
	_stride = move_toward(_stride,speed,dt * 7.0)
	if walking:
		_phase = fmod(_phase + distance * 2.9,TAU)
	if _airborne and walking:
		_landing = 1.0
	_airborne = not grounded and not flying
	var target := clampf(-travel.y / maxf(dt,0.001) * 0.025,-0.16,0.12) if _airborne else 0.0
	_lift = lerpf(_lift,target,1.0 - exp(-14.0 * dt))
	_landing = move_toward(_landing,0.0,dt * 4.2)
	_switch = move_toward(_switch,0.0,dt * 5.0)

func _pose(dt: float) -> void:
	var offset := Vector3(sin(_phase)*0.085,cos(_phase*2.0)*0.07,0) * _stride
	offset.y += _lift - 0.22 * sin(PI * _landing) - 0.46 * _switch * _switch
	var angles := Vector3(-9 * _switch,0,3.0 * _stride * sin(_phase))
	if not _action.is_empty():
		_elapsed += dt
		var t := minf(1.0,_elapsed / float(DURATIONS[_action]))
		var reach := sin(PI * t)
		var swing := sin(TAU * t) * reach
		match _action:
			"melee":
				offset += Vector3(-0.57,0.37,-0.94) * reach + Vector3(0.41,0.25,0.32) * swing
				angles += Vector3(-28,7,12) * reach + Vector3(29,-9,-15) * swing
			"mine":
				offset += Vector3(-0.26,0.13,-0.72) * reach
				offset.y += 0.51 * swing
				angles.x += 28 * swing - 21 * reach
			"place":
				offset += Vector3(-0.35,0.26,-1.20) * reach
				angles.x -= 13 * reach
			"pickup":
				offset += Vector3(-0.33,-0.17,-0.81) * reach
				offset.y -= 0.36 * swing
				angles.z += 19 * reach
		if t >= 1.0:
			_action = ""
	_sleeve.position = offset
	_wrist.position = offset
	_wrist.rotation_degrees = angles
