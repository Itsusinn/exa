extends "res://src/actor_visual.gd"
## Main-thread view only. Keep residents in their own pool. Feed ordered samples
## via sync_survivor, never sync_actor. Call reset on disconnect or despawn.
const Wardrobe := preload("res://src/survivor_model.gd")
const WAVE_SECONDS := 1.15
static var _shared: WeakRef
var _models: Wardrobe
var _faction := 0
var _greeting := false
var _elapsed := WAVE_SECONDS
var _wave := 0.0

func _init() -> void:
	super(true)
	if _shared != null:
		_models = _shared.get_ref()
	if _models == null:
		_models = Wardrobe.new()
		_shared = weakref(_models)
	reset()

func _ready() -> void:
	set_process(_id != -1)

func reset() -> void:
	hide()
	set_process(false)
	_id = -1
	_yaw = INF
	_greeting = false
	_lod_timer = 0.0
	transform = Transform3D.IDENTITY
	if _torso != null:
		_update_distance(0.0)
		_reset_motion()

func _reset_motion() -> void:
	_elapsed = WAVE_SECONDS
	_wave = 0.0
	super._reset_motion()

## position is the foot centre in metres. yaw is Rust radians, zero faces -Z.
## Set discontinuity for a same-ID correction even within one step.
## greeting is a public state, never a target ID or private standing.
func sync_survivor(sample: Dictionary, discontinuity := false) -> bool:
	if typeof(sample.get("id")) != TYPE_INT or sample.id <= 0 or sample.id > 0xffffffff \
			or typeof(sample.get("faction")) != TYPE_INT or sample.faction not in [Wardrobe.AID, Wardrobe.CREW] \
			or typeof(sample.get("position")) != TYPE_VECTOR3 or typeof(sample.get("yaw")) != TYPE_FLOAT \
			or typeof(sample.get("greeting")) != TYPE_BOOL:
		return false
	var feet: Vector3 = sample.position
	var yaw: float = sample.yaw
	if not feet.is_finite() or not is_finite(yaw) or absf(yaw) > PI + 0.000001 \
			or absf(feet.x) > 32768 or absf(feet.z) > 32768 or feet.y < 0 or feet.y > 128:
		return false
	var offset := feet - position
	var fresh: bool = _id != sample.id or _faction != sample.faction
	var snap: bool = fresh or discontinuity or offset.length_squared() > 0.4 ** 2
	var start_wave: bool = sample.greeting and (fresh or not _greeting)
	if _faction != sample.faction:
		_faction = sample.faction
		_equip(_models.outfit(_faction))
	_id = sample.id
	_greeting = sample.greeting
	if position != feet:
		position = feet
	if _yaw != yaw:
		rotation.y = -yaw
	if snap:
		_lod_timer = 0.0
		_update_distance(0.0)
		_reset_motion()
	elif not _far:
		var turn := angle_difference(_yaw, yaw)
		_turn = clampf(_turn + turn, -0.42, 0.42)
		if absf(turn) > PI / 2:
			_travel = 0.0
			_stride = 0.0
			_phase = 0.0
		var forward := Vector3(sin(yaw), 0, -cos(yaw))
		var distance := offset.dot(forward)
		if distance > 0.001 and not _greeting:
			_travel = minf(_travel + distance, 0.4)
			_coast = 0.10
	_yaw = yaw
	if start_wave and not _far:
		_elapsed = 0.0
		_travel = 0.0
		_coast = 0.0
	if fresh:
		show()
		set_process(true)
	return true

func _advance(delta: float) -> void:
	# Spend only sampled travel, smoothing short bursts between snapshots.
	var step := minf(_travel, 1.8 * delta)
	_travel -= step
	_phase = fmod(_phase + step * TAU / 1.12, TAU)
	_coast = maxf(0.0, _coast - delta)
	if step > 0.0:
		_stride = move_toward(_stride, 1.0, delta * 8.0)
	elif _coast == 0.0:
		_stride = move_toward(_stride, 0.0, delta * 6.0)
	_turn *= exp(-10.0 * delta)
	if absf(_turn) < 0.001:
		_turn = 0.0
	_breath = fmod(_breath + delta * 2.3, TAU)
	_elapsed = minf(WAVE_SECONDS, _elapsed + delta) if _greeting else WAVE_SECONDS
	var envelope := smoothstep(0.0, 0.34, _elapsed) * (1.0 - smoothstep(0.72, WAVE_SECONDS, _elapsed))
	if _wave > 0.0 or envelope > 0.0:
		# Re-establish the underlying cached joint pose before layering the nod.
		_last_turn = INF
	_wave = move_toward(_wave, envelope, delta * 5.0)
	_pose()

func _pose() -> bool:
	var changed := super._pose()
	if _wave > 0.0:
		_head.rotation.x -= 0.13 * _wave
		_arms[1].rotation = _arms[1].rotation.lerp(Vector3(1.3,0,1.16), _wave)
		_forearms[1].rotation.x = lerpf(_forearms[1].rotation.x, 1.67, _wave)
		_forearms[1].rotation.z = 0.34 * sin(_elapsed * TAU * 1.8) * _wave
	else:
		_forearms[1].rotation.z = 0.0
	return changed
