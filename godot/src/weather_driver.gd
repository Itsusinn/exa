extends RefCounted

const START := 28800.0
const PERIOD := 21600.0
const SEED := 71347
const SIDE := 33
const INTERVAL := 0.125

var _sample: Dictionary = {}
var _feet := Vector3i.ZERO
var _revision := -1
var _serial := 0
var _age := 0.0
var _sync := -1
var _fraction := 0.0

func world_seconds(state: Dictionary, delta: float) -> float:
	# Demo and sessions awaiting their first ClockSync stay at 08:00.
	# Interpolate only until the next expected sync, never catch up offline.
	var elapsed := int(state.get("elapsed_seconds", -1))
	if elapsed != _sync or elapsed < 0:
		_fraction = 0.0
		_sync = elapsed
	else:
		_fraction = minf(1.0, _fraction + delta)
	return START + maxi(0, elapsed) + _fraction

static func weather_at(seconds: float, cold: float) -> Dictionary:
	# Each six-hour front starts and ends clear. Its amplitude is indexed
	# directly so a late join reproduces even the drying tail without replay.
	var elapsed := seconds - START
	var cycle := floori(elapsed / PERIOD)
	var phase := fposmod(elapsed, PERIOD) / PERIOD
	var roll := float(posmod((cycle + SEED) * 48271, 65521)) / 65521.0
	var cloud := smoothstep(0.10, 0.48, phase) * (1.0 - smoothstep(0.70, 0.97, phase))
	var power := 0.55 + 0.45 * roll
	var precipitation := power * smoothstep(0.49, 0.56, phase) * (1.0 - smoothstep(0.65, 0.72, phase))
	var wetness := power * smoothstep(0.49, 0.61, phase) * (1.0 - smoothstep(0.72, 0.98, phase))
	var wind := 0.13 + cloud * (0.28 + 0.30 * roll) + 0.07 * sin(elapsed * TAU / 900.0)
	var snowy := cold >= 0.18
	return {
		"seconds": seconds, "cloud": cloud, "wind": wind, "wetness": wetness,
		"rain": 0.0 if snowy else precipitation, "snow": precipitation if snowy else 0.0,
	}

func reset_view() -> void:
	_sync = -1
	_fraction = 0.0
	_sample = {}
	_revision = -1
	_age = 0.0

func frame(bridge, state: Dictionary, eye: Vector3, seconds: float, delta: float) -> Dictionary:
	var body: Vector3 = state.body_position
	var feet := Vector3i(floori(eye.x), floori(body.y - 0.05), floori(eye.z))
	_age += delta
	var moved := feet != _feet
	var jump := absi(feet.x - _feet.x) > 1 or absi(feet.z - _feet.z) > 1 or absi(feet.y - _feet.y) > 3
	if _sample.is_empty() or jump or (_age >= INTERVAL and (moved or _revision != state.revision)):
		_sample = bridge.weather_sample(feet)
		_feet = feet
		_revision = state.revision
		_serial += 1
		_age = 0.0
		if _sample.is_empty():
			var missing := PackedInt32Array()
			missing.resize(SIDE * SIDE)
			missing.fill(-1)
			_sample = {"origin": Vector2i(feet.x - 16, feet.z - 16), "heights": missing,
				"forest": 0.0, "water": 0.0, "cold": 0.0, "floor_id": ""}
	var result := weather_at(seconds, _sample.cold)
	result.merge(_sample)
	result.sample_revision = _serial
	var local := Vector2i(feet.x, feet.z) - Vector2i(_sample.origin)
	var height: int = _sample.heights[local.y * SIDE + local.x]
	result.exposure = 1.0 if height >= 0 and eye.y >= height else 0.0
	return result
