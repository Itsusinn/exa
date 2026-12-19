extends SceneTree

const Driver = preload("res://src/weather_driver.gd")
var failed := false
var calls := 0
var roof := 12

func check(ok: bool, label: String) -> void:
	if not ok:
		failed = true
		push_error(label)

func weather_sample(feet: Vector3i) -> Dictionary:
	calls += 1
	var heights := PackedInt32Array()
	heights.resize(1089)
	heights[544] = roof
	return {"origin": Vector2i(feet.x - 16, feet.z - 16), "heights": heights,
		"water": 0.25, "forest": 0.5, "cold": 0.0, "floor_id": "exa:grass"}

func _initialize() -> void:
	var driver := Driver.new()
	check(driver.world_seconds({}, 99.0) == 28800.0, "no clock")
	var sync := {"elapsed_seconds": 57600}
	check(driver.world_seconds(sync, 0.1) == 86400.0, "midnight")
	check(driver.world_seconds(sync, 90.0) == 86401.0, "bounded smoothing")
	driver.reset_view()
	check(driver.world_seconds(sync, 0.1) == 86400.0, "reconnect")
	var clear := Driver.weather_at(28800.0, 0.0)
	check(clear.cloud == 0.0 and clear.wetness == 0.0, "clear spawn")
	var storm := Driver.weather_at(41760.0, 0.0)
	var snow := Driver.weather_at(41760.0, 0.5)
	check(storm.rain > 0 and snow.snow == storm.rain and snow.rain == 0, "cold coverage")
	var tail := Driver.weather_at(47160.0, 0.0)
	check(tail.rain == 0 and tail.wetness > 0 and tail.wetness < storm.wetness, "drying")
	check(storm == Driver.weather_at(41760.0, 0.0), "history independent")
	var state := {"revision": 1, "body_position": Vector3(-0.1, 7, -2.2)}
	var eye := Vector3(-0.1, 8.58, -2.2)
	var sample := driver.frame(self, state, eye, 41760, 0.01)
	check(sample.origin == Vector2i(-17, -19) and sample.exposure == 0, "signed roof")
	roof = 0
	state.revision += 1
	driver.frame(self, state, eye, 41760, 0.01)
	check(calls == 1, "coalesced edits")
	sample = driver.frame(self, state, eye, 41760, 0.13)
	check(calls == 2 and sample.exposure == 1, "removed roof")
	roof = -1
	sample = driver.frame(self, state, eye + Vector3(100, 0, 0), 41760, 0.01)
	check(calls == 3 and sample.exposure == 0, "teleport into unknown")
	driver.reset_view()
	driver.frame(self, state, eye + Vector3(100, 0, 0), 41760, 0.01)
	check(calls == 4, "session invalidation")
	if not failed: print("PASS V7 weather driver")
	quit(1 if failed else 0)
