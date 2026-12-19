extends RefCounted
## Distance-driven sound only. The actor projection carries no intent or ground flag.
const HEAVY := preload("res://audio/stone0.wav")
const SCUFF := preload("res://audio/sand1.wav")
const RANGE := 15.0
const MAX_VOICES := 3
const MAX_TRACKS := 16
const SCAN_ROWS := 512
const IDLE := 0.35

class Track:
	var row: int
	var position: Vector3
	var moved_at: float
	var distance := 0.0
	var dragging := false

var voices: Array[AudioStreamPlayer3D] = []
var _owners := PackedInt64Array()
var _tracks: Dictionary[int, Track] = {}
var _next: Dictionary[int, Track] = {}
var _rows := PackedInt32Array()
var _ranges := PackedFloat32Array()
var _count := 0
var _cursor := 0
var _previous: Array
var _clock := 0.0
var _ear := Vector3.ZERO

func setup(parent: Node, bus: StringName) -> void:
	_rows.resize(MAX_TRACKS)
	_ranges.resize(MAX_TRACKS)
	for i in MAX_VOICES:
		var voice := AudioStreamPlayer3D.new()
		voice.bus = bus
		# max_distance supplies linear rolloff. No near-field amplification.
		voice.attenuation_model = AudioStreamPlayer3D.ATTENUATION_DISABLED
		voice.max_distance = RANGE
		voice.max_polyphony = 1
		parent.add_child(voice)
		voices.append(voice)
		_owners.append(-1)

func reset() -> void:
	for voice in voices:
		voice.stop()
	_owners.fill(-1)
	_tracks.clear()
	_previous = []
	_cursor = 0
	_clock = 0.0

func present(state: Dictionary, camera: Camera3D, delta: float) -> void:
	if camera == null or not state.has("actors") or delta <= 0.0 or delta > 0.25:
		if _clock > 0.0:
			reset()
		return
	var ear := camera.global_position
	if _clock > 0.0 and ear.distance_squared_to(_ear) > 4.0:
		reset()
	_ear = ear
	_clock += delta
	var actors: Array = state.actors
	# The bridge replaces immutable arrays only on changes. Even when reused,
	# expire stopped actors and voices the listener has moved away from.
	for id in _tracks:
		var track := _tracks[id]
		if _clock - track.moved_at > IDLE or _ear.distance_squared_to(track.position) >= RANGE * RANGE:
			_stop(id)
			track.distance = 0.0
	if is_same(_previous, actors):
		return
	_previous = actors
	_select(actors)
	for n in _count:
		var row: Dictionary = actors[_rows[n]]
		var id: int = row.id
		var track := _tracks.get(id) as Track
		if track == null:
			track = Track.new()
			track.position = row.position
			track.moved_at = _clock
		track.row = _rows[n]
		_next[id] = track
	for id in _tracks:
		if not _next.has(id):
			_stop(id)
	_tracks.clear()
	var empty := _tracks
	_tracks = _next
	_next = empty
	# Nearest first. Drop excess strikes instead of queuing delayed sounds.
	for id in _tracks:
		var track := _tracks[id]
		_move(id, track, actors[track.row].position)

func _select(actors: Array) -> void:
	_count = 0
	# Page through unusually dense snapshots. Recheck tracked rows outside
	# this page by index AND identity so late IDs can accumulate a stride.
	if _cursor >= actors.size() or actors.size() <= SCAN_ROWS:
		_cursor = 0
	var end := mini(_cursor + SCAN_ROWS, actors.size())
	for id in _tracks:
		var i := _tracks[id].row
		if (i < _cursor or i >= end) and i < actors.size() and actors[i].id == id:
			_consider(i, actors[i])
	for i in range(_cursor, end):
		_consider(i, actors[i])
	_cursor = end

func _consider(index: int, actor: Dictionary) -> void:
	if actor.kind != 1 or actor.hp <= 0:
		return
	var d := _ear.distance_squared_to(actor.position)
	if d >= RANGE * RANGE or (_count == MAX_TRACKS and d >= _ranges[MAX_TRACKS - 1]):
		return
	var n := mini(_count, MAX_TRACKS - 1)
	while n > 0 and d < _ranges[n - 1]:
		_ranges[n] = _ranges[n - 1]
		_rows[n] = _rows[n - 1]
		n -= 1
	_ranges[n] = d
	_rows[n] = index
	_count = mini(MAX_TRACKS, _count + 1)

func _move(id: int, track: Track, pos: Vector3) -> void:
	var travel := pos - track.position
	if travel == Vector3.ZERO:
		return
	track.position = pos
	var elapsed := _clock - track.moved_at
	track.moved_at = _clock
	var metres := Vector2(travel.x, travel.z).length()
	# Allow uneven delivery at 1.344 m/s, but never replay a gap or a fall.
	if elapsed > IDLE or absf(travel.y) > 0.001 or metres > 1.344 * elapsed + 0.10:
		_stop(id)
		track.distance = 0.0
		return
	track.distance += metres
	# Uneven heel and drag add up to actor_visual's 1.65 m cycle.
	var stride := 0.71 if track.dragging else 0.94
	if track.distance < stride:
		return
	track.distance -= stride
	_strike(id, pos, track.dragging)
	track.dragging = not track.dragging

func _stop(id: int) -> void:
	var slot := _owners.find(id)
	if slot >= 0:
		voices[slot].stop()
		_owners[slot] = -1

func _strike(id: int, pos: Vector3, dragging: bool) -> void:
	_stop(id)
	for i in MAX_VOICES:
		var voice := voices[i]
		if voice.playing:
			continue
		_owners[i] = id
		voice.global_position = pos
		voice.stream = SCUFF if dragging else HEAVY
		voice.pitch_scale = 0.71 if dragging else 0.60
		voice.volume_linear = 0.14 if dragging else 0.18
		voice.play()
		return
