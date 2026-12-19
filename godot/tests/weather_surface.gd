extends SceneTree
## godot --path godot --script res://tests/weather_surface.gd
## Headless covers state only. Forward+ also checks actual precipitation pixels.
const Weather = preload("res://src/weather_surface.gd")
class Fixture extends Node3D:
	var material := ShaderMaterial.new()
	var water_material := ShaderMaterial.new()
	var camera := Camera3D.new()

var failed := false

func _initialize() -> void:
	call_deferred("_run")

func _check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func _capture() -> Image:
	await RenderingServer.frame_post_draw
	await RenderingServer.frame_post_draw
	return root.get_texture().get_image()

func _run() -> void:
	var host := Fixture.new()
	root.add_child(host)
	host.add_child(host.camera)
	host.camera.position = Vector3(-0.25, 5.5, -16.25)
	host.material.shader = preload("res://materials/voxel.gdshader")
	host.water_material.shader = preload("res://materials/water.gdshader")
	host.material.set_shader_parameter("v4_enabled", false)
	var weather := Weather.new()
	host.add_child(weather)
	weather.setup(host)
	var grid := PackedInt32Array()
	grid.resize(33 * 33)
	grid.fill(-1)
	var frame := {
		"origin": Vector2i(-17, -33), "sample_revision": 1, "heights": grid,
		"seconds": 28801.25, "rain": 1.0, "snow": 0.0, "wind": 0.8,
		"wetness": 0.75, "exposure": 0.0
	}
	var graphical := DisplayServer.get_name() != "headless"
	var dry: Image
	if graphical:
		dry = await _capture()
	weather.present(frame, 0.0)
	var texture := weather._map
	var rain := weather._batches[0].multimesh
	_check(weather.get_child_count() == 3 and rain.visible_instance_count == 8192, "Rain pool")
	_check(weather._image.get_pixel(0, 0).r == -1.0, "Unknown must stay signed")
	_check(host.water_material.get_shader_parameter("rain_rate") == 1.0, "Rain on water")
	_check(host.material.get_shader_parameter("surface_wetness") == 0.75, "Wetness")
	host.water_material.shader = null
	weather.present(frame, 0.0)
	_check(weather._binding == Weather.GridBinding.PRECIPITATION, "Weather without water shader")
	host.water_material.shader = preload("res://materials/water.gdshader")
	weather.present(frame, 0.0)
	_check(weather._binding == Weather.GridBinding.PRECIPITATION_AND_WATER, "Rebind water without new terrain")
	_check(host.water_material.get_shader_parameter("rain_rate") == 1.0, "Rain resumes on water")
	var unknown: Image
	if graphical:
		unknown = await _capture()
		_check(unknown.get_data() == dry.get_data(), "Rain leaked into unknown columns")
	grid.fill(32)
	frame.sample_revision += 1
	weather.present(frame, 0.0)
	if graphical:
		var sheltered := await _capture()
		_check(unknown.get_data() == sheltered.get_data(), "Rain leaked below roof")
	for z in 15:
		for x in 33:
			grid[z * 33 + x] = 4
	grid[1] = 0
	frame.sample_revision += 1
	weather.present(frame, 0.0)
	_check(weather._image.get_pixel(1, 0).r == 0.0 and weather._image.get_pixel(0, 1).r == 4.0, "Row order")
	_check(weather._image.get_pixel(16, 16).r == 32.0, "Camera remains sheltered")
	if graphical:
		var outdoors := await _capture()
		_check(unknown.get_data() != outdoors.get_data(), "No rain outside shelter")
	frame.rain = 0.0
	frame.snow = 0.5
	weather.present(frame, 0.0)
	_check(rain.visible_instance_count == 0 and weather._batches[1].multimesh.visible_instance_count == 2048, "Snow switch")
	_check(host.water_material.get_shader_parameter("rain_rate") == 0.0, "Residual ripples")
	_check(host.material.get_shader_parameter("surface_wetness") == 0.75, "After rain")
	host.camera.position.x += 512.0
	weather.present(frame, 0.0)
	_check(not weather._valid and not weather._batches[1].visible, "Stale teleport grid")
	frame.origin.x += 512
	weather.present(frame, 0.0)
	_check(weather._valid and weather._map == texture and weather._batches[0].multimesh == rain, "Resource reuse")
	frame.wetness = 0.0
	frame.snow = 0.0
	weather.present(frame, 0.0)
	weather.reset_view()
	_check(host.material.get_shader_parameter("surface_wetness") == 0.0, "Dry reset")
	_check(host.material.get_shader_parameter("v4_enabled") == false, "V4 setting changed")
	for batch in weather._batches:
		_check(not batch.visible and batch.multimesh.visible_instance_count == 0, "Stale batch")
	host.free()
	quit(1 if failed else 0)
