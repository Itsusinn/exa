extends Node
## Offline synthesized PCM. Four loops, bird, local foot and spatial NPC steps.
const ZombieAudio = preload("res://src/zombie_audio.gd")
const BANK := [
	preload("res://audio/wind.wav"),
	preload("res://audio/brook.wav"),
	preload("res://audio/canopy.wav"),
	preload("res://audio/rain.wav"),
	[preload("res://audio/bird0.wav"), preload("res://audio/bird1.wav"), preload("res://audio/bird2.wav")],
	[preload("res://audio/grass0.wav"), preload("res://audio/grass1.wav"), preload("res://audio/grass2.wav")],
	[preload("res://audio/stone0.wav"), preload("res://audio/stone1.wav"), preload("res://audio/stone2.wav")],
	[preload("res://audio/wood0.wav"), preload("res://audio/wood1.wav"), preload("res://audio/wood2.wav")],
	[preload("res://audio/snow0.wav"), preload("res://audio/snow1.wav"), preload("res://audio/snow2.wav")],
	[preload("res://audio/sand0.wav"), preload("res://audio/sand1.wav"), preload("res://audio/sand2.wav")],
]
const BIRD := 4
const FOOT := 5
const STEP_METRES := 1.05
var host
var bus_name: StringName
var voices: Array[AudioStreamPlayer] = []
var zombies := ZombieAudio.new()
var rng := RandomNumberGenerator.new()
var next_call := 0.0
enum Playback { MUTED, AMBIENT, TRACKING_STEPS, DEAD }
var _playback := Playback.MUTED
var active: bool:
	get: return _playback != Playback.MUTED
var walking: bool:
	get: return _playback == Playback.TRACKING_STEPS
var last_position := Vector3.ZERO
var distance := 0.0
var generation := -1
var life := -1
var player := -1

func setup(owner_node: Node3D) -> void:
	host = owner_node
	bus_name = StringName("ExaWorld_%d" % get_instance_id())
	AudioServer.add_bus()
	AudioServer.set_bus_name(AudioServer.get_bus_count() - 1, bus_name)
	for i in range(6):
		var voice := AudioStreamPlayer.new()
		voice.bus = bus_name
		voice.max_polyphony = 1
		if i < BIRD:
			voice.stream = BANK[i]
			voice.volume_linear = 0.0
		add_child(voice)
		voices.append(voice)
	zombies.setup(self, bus_name)
	get_window().focus_exited.connect(reset_view)
	reset_view()

func reset_view() -> void:
	zombies.reset()
	_playback = Playback.MUTED
	distance = 0.0
	next_call = rng.randf_range(4.0, 10.0)
	for voice in voices:
		voice.stop()
		voice.volume_linear = 0.0
	var index := AudioServer.get_bus_index(bus_name)
	if index > 0:
		AudioServer.set_bus_mute(index, true)

func _exit_tree() -> void:
	reset_view()
	var index := AudioServer.get_bus_index(bus_name)
	if index > 0:
		AudioServer.remove_bus(index)

func present(frame: Dictionary, delta: float) -> void:
	var state: Dictionary = host.state
	var gain: float = host.hud.menu.world_gain()
	if not host.focused or not state.get("ready", false) or gain <= 0.0:
		if active:
			reset_view()
		return
	var index := AudioServer.get_bus_index(bus_name)
	if index <= 0:
		return
	if generation != state.generation or life != state.life_generation or player != state.player_id:
		reset_view()
		generation = state.generation
		life = state.life_generation
		player = state.player_id
	AudioServer.set_bus_volume_db(index, linear_to_db(gain))
	if not active:
		_playback = Playback.AMBIENT
		AudioServer.set_bus_mute(index, false)
	var dt := clampf(delta, 0.0, 0.25)
	var day := smoothstep(-0.14, 0.22, sin(TAU * (frame.seconds / 86400.0 - 0.25)))
	var outside := lerpf(0.09, 1.0, frame.exposure)
	var blend := 1.0 - exp(-dt * 1.5)
	# Original layers <= 1.345 plus 3 spatial steps <= 0.54, source peaks <= 0.452.
	_layer(0, outside * (0.045 + 0.19 * frame.wind) * (1.0 - 0.17 * day), blend)
	_layer(1, outside * frame.water * 0.23, blend)
	_layer(2, outside * frame.forest * (0.05 + 0.11 * frame.wind) * (0.72 + 0.28 * day), blend)
	_layer(3, outside * frame.rain * 0.25, blend)
	var habitat: float = day * frame.forest * frame.exposure * (1.0 - maxf(frame.rain, frame.snow))
	next_call -= dt
	if next_call <= 0.0:
		next_call = rng.randf_range(12.0, 34.0)
		if habitat > 0.18:
			_trigger(BIRD, BIRD, 0.1 * habitat)
	if voices[BIRD].playing:
		voices[BIRD].volume_linear = minf(voices[BIRD].volume_linear, 0.1 * habitat)
	# Keep the ambient mix running. Discard both stride baselines once on death.
	if state.dead:
		if _playback != Playback.DEAD:
			_playback = Playback.DEAD
			distance = 0.0
			voices[FOOT].stop()
			zombies.reset()
		return
	_walk(state, frame.floor_id, delta)
	zombies.present(state, get_viewport().get_camera_3d(), delta)

func _layer(i: int, target: float, blend: float) -> void:
	var voice := voices[i]
	var level := lerpf(voice.volume_linear, target, blend)
	if level < 0.0001 and target == 0.0:
		if voice.playing:
			voice.stop()
		voice.volume_linear = 0.0
		return
	voice.volume_linear = level
	if not voice.playing:
		voice.play(rng.randf() * voice.stream.get_length())

func _trigger(slot: int, bank: int, level: float) -> void:
	var voice := voices[slot]
	var pick := rng.randi_range(0, 2)
	if voice.stream == BANK[bank][pick]:
		pick = (pick + 1) % 3
	voice.stream = BANK[bank][pick]
	voice.pitch_scale = rng.randf_range(0.94, 1.06)
	voice.volume_linear = level
	voice.play()

func _walk(state: Dictionary, floor_id: String, delta: float) -> void:
	var pos: Vector3 = state.body_position
	var travel := pos - last_position
	last_position = pos
	var valid: bool = state.grounded and not state.flying and not floor_id.is_empty()
	var metres := Vector2(travel.x, travel.z).length()
	# Allow one extra 30 Hz tick at 4.2 m/s for uneven render timing.
	if not valid or not walking or delta <= 0 or delta > 0.25 or absf(travel.y) > 0.1 or metres > 4.2 * delta + 0.15:
		_playback = Playback.TRACKING_STEPS if valid else Playback.AMBIENT
		distance = 0.0
		return
	distance += metres
	if distance < STEP_METRES:
		return
	distance -= STEP_METRES
	var bank := 6
	match floor_id:
		"exa:grass", "exa:dirt", "exa:leaves", "exa:birch_leaves", "exa:pine_leaves": bank = 5
		"exa:wood", "exa:pine_wood", "exa:birch_wood", "exa:plank", "exa:chest": bank = 7
		"exa:snow": bank = 8
		"exa:sand", "exa:gravel", "exa:clay": bank = 9
	_trigger(FOOT, bank, rng.randf_range(0.31, 0.37))
