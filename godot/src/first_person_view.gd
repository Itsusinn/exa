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
enum Motion { GROUNDED, AIRBORNE, FLYING }
var _motion_phase := Motion.GROUNDED
var _previous := Vector3.ZERO
var _session := Vector2i(-1,-1)
var _detailed: bool
var _player := -1
var _gesture := Vector3.ZERO
var _twist := Vector3.ZERO
var _from_gesture := Vector3.ZERO
var _from_twist := Vector3.ZERO

func _init(detailed := true) -> void:
	_detailed = detailed
	visible = false
	add_child(_sleeve)
	_sleeve.mesh = Glove.model(Glove.Pose.SLEEVE, _detailed)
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
	_motion_phase = Motion.GROUNDED
	_gesture = Vector3.ZERO
	_twist = Vector3.ZERO
	_from_gesture = Vector3.ZERO
	_from_twist = Vector3.ZERO
	_sleeve.transform = Transform3D.IDENTITY
	_wrist.transform = Transform3D.IDENTITY

func play_action(action: String) -> void:
	if visible and DURATIONS.has(action):
		_from_gesture = _gesture
		_from_twist = _twist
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
	var player: int = state.get("player_id",-1)
	if session != _session or player != _player or travel.length_squared() > 4.0:
		reset_view()
	_player = player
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
		_glove.mesh = Glove.model(Glove.Pose.RELAXED, _detailed)
		return
	_item.set_item(id,true)
	if id in ["exa:crowbar","exa:craft/stone_knife","exa:craft/stone_hammer"]:
		_glove.mesh = Glove.model(Glove.Pose.GRIP, _detailed)
		_item.position = Vector3(-0.055,0.03,0.015) if _detailed else Vector3.ZERO
		if id == "exa:crowbar":
			_item.rotation_degrees = Vector3(-11,42,2) if _detailed else Vector3(-17,34,5)
			_item.scale = Vector3.ONE * 3.65
		else:
			var hammer := id == "exa:craft/stone_hammer"
			_item.rotation_degrees = Vector3(-10,-36 if hammer else -12,12 if _detailed else 3)
			var hammer_length := 2.65 if _detailed else 2.35
			_item.scale = Vector3.ONE * (hammer_length if hammer else 2.24)
	else:
		_glove.mesh = Glove.model(Glove.Pose.SUPPORT, _detailed)
		var supply := id in ["exa:supplies","exa:field_supplies","exa:ration","exa:berries","exa:drinking_water"]
		var length := 1.32 if supply else (1.12 if Icons.BLOCKS.has(id) else 1.25)
		_item.scale = Vector3.ONE * length
		_item.rotation_degrees = Vector3(0,-12 if supply else -21,0)
		# The miniature is centered, but its longest axis may be horizontal.
		var base := _held_mesh.mesh.get_aabb().position.y
		_item.position = Vector3(0.03,0.02 - base * length,-0.12)
		if _detailed:
			_item.position += Vector3(0.035,0.015,0.09)

func _frame(fov: float, aspect: float) -> void:
	# The host uses KEEP_HEIGHT and a 5 cm near plane. Keep depth independent
	# of FOV so the wrist stays between that plane and nearby world geometry.
	var half_height := DEPTH * tan(deg_to_rad(fov * 0.5))
	var width := minf(aspect,1.70)
	position = Vector3(half_height * width * (0.66 if _detailed else 0.61),-half_height * 0.54,-DEPTH)
	var unit := half_height * 0.225 * minf(width,1.0)
	if _detailed:
		unit *= lerpf(0.87,1.0,smoothstep(1.0,1.45,width))
	scale = Vector3(unit,unit,0.012)

func _motion(travel: Vector3, grounded: bool, flying: bool, dt: float) -> void:
	var distance := Vector2(travel.x,travel.z).length()
	var previous := _motion_phase
	_motion_phase = Motion.GROUNDED if grounded else Motion.AIRBORNE
	if flying: _motion_phase = Motion.FLYING
	var walking := _motion_phase == Motion.GROUNDED
	var speed := minf(1.0,distance / maxf(dt * 3.0,0.001)) if walking else 0.0
	_stride = move_toward(_stride,speed,dt * 7.0)
	if walking:
		_phase = fmod(_phase + distance * 2.9,TAU)
	if previous == Motion.AIRBORNE and walking:
		_landing = 1.0
	var target := clampf(-travel.y / maxf(dt,0.001) * 0.025,-0.16,0.12) if _motion_phase == Motion.AIRBORNE else 0.0
	_lift = lerpf(_lift,target,1.0 - exp(-14.0 * dt))
	_landing = move_toward(_landing,0.0,dt * 4.2)
	_switch = move_toward(_switch,0.0,dt * 5.0)

func _pose(dt: float) -> void:
	if _detailed:
		_animate(dt)
		return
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

# Translate and rotate around the same socket as the item. Retriggering starts
# at the last rendered gesture, independent of authoritative item changes.
func _animate(dt: float) -> void:
	if not _action.is_empty():
		_elapsed += dt
		var t := minf(1.0, _elapsed / float(DURATIONS[_action]))
		match _action:
			"melee":
				_arc(t, 0.24, 0.54, Vector3(0.34,0.32,0.29), Vector3(18,-14,-14),
					Vector3(-0.84,0.49,-1.15), Vector3(-43,8,16))
			"mine":
				_arc(t, 0.27, 0.55, Vector3(0.09,0.54,0.13), Vector3(16,-5,-6),
					Vector3(-0.36,-0.06,-1.11), Vector3(-36,3,4))
			"place":
				_arc(t, 0.12, 0.46, Vector3(0.04,-0.13,0.07), Vector3(4,0,4),
					Vector3(-0.46,0.34,-1.38), Vector3(-11,-8,-3))
			"pickup":
				_arc(t, 0.16, 0.48, Vector3(0.04,-0.15,0.05), Vector3(-6,3,4),
					Vector3(-0.53,-0.32,-1.06), Vector3(-15,14,25))
				var gather := sin(PI * smoothstep(0.48,1.0,t))
				_gesture += Vector3(-0.10,0.34,0.16) * gather
				_twist.z -= 13.0 * gather
		if t >= 1.0:
			_action = ""
	var sway := sin(_phase) * _stride
	var bob := sin(2.0 * _phase) * _stride
	var lower := sin(PI * pow(_switch, 1.6))
	var offset := Vector3(0.105 * sway + 0.14 * lower, _lift + 0.066 * bob, 0.04 * bob)
	offset.y -= 0.20 * sin(PI * _landing) + 0.43 * lower
	var angles := Vector3(-10 * lower + 2 * bob, -3 * sway, 4 * sway - 9 * lower) + _twist
	_wrist.position = offset + _gesture
	_wrist.rotation_degrees = angles
	# The cuff follows the heel of the palm, with less roll than the glove.
	var heel := Vector3(0.21,-0.12,0.32)
	_sleeve.rotation_degrees = angles * 0.32
	_sleeve.position = _wrist.transform * heel - _sleeve.basis * heel

func _arc(t: float, ready: float, extend: float, windup: Vector3, windup_angles: Vector3,
		reach: Vector3, reach_angles: Vector3) -> void:
	var prepare := smoothstep(0.0,ready,t)
	var push := smoothstep(ready,extend,t)
	var return_weight := 1.0 - smoothstep(extend,1.0,t)
	_gesture = _from_gesture.lerp(windup,prepare).lerp(reach,push) * return_weight
	_twist = _from_twist.lerp(windup_angles,prepare).lerp(reach_angles,push) * return_weight
