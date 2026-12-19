extends Node
## Three fixed GPU batches. Positions are evaluated from the current frame,
## never integrated across sessions, teleports or changes to the roof map.
const WeatherShader = preload("res://materials/precipitation.gdshader")
const WaterShader = preload("res://materials/water.gdshader")
const SIDE := 33
const LIMITS := [8192, 4096, 768] # rain, snow, splash crowns
var _host
var _image := Image.create_empty(SIDE, SIDE, false, Image.FORMAT_RF)
var _map: ImageTexture
var _origin: Vector2i
var _revision := -1
enum GridBinding { EMPTY, PRECIPITATION, PRECIPITATION_AND_WATER }
var _binding := GridBinding.EMPTY
var _valid: bool:
	get: return _binding != GridBinding.EMPTY
var _batches: Array[MultiMeshInstance3D] = []
var _surfaces: Array[ShaderMaterial] = []
var _density := 1.0

func set_particle_density(value: float) -> void:
	_density = clampf(value, 0.0, 1.0)

func setup(host: Node3D) -> void:
	_host = host
	_image.fill(Color(-1, 0, 0))
	_map = ImageTexture.create_from_image(_image)
	var quad := QuadMesh.new()
	for kind in LIMITS.size():
		var batch := MultiMeshInstance3D.new()
		batch.name = ["Rain", "Snow", "Splashes"][kind]
		batch.visible = false
		batch.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		batch.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
		var pool := MultiMesh.new()
		pool.transform_format = MultiMesh.TRANSFORM_3D
		pool.mesh = quad
		pool.instance_count = LIMITS[kind]
		pool.visible_instance_count = 0
		for i in pool.instance_count:
			pool.set_instance_transform(i, Transform3D.IDENTITY)
		pool.custom_aabb = AABB(Vector3(-17, -17, -17), Vector3.ONE * 34)
		batch.multimesh = pool
		var surface := ShaderMaterial.new()
		surface.shader = WeatherShader
		surface.set_shader_parameter("kind", kind)
		surface.render_priority = 1
		batch.material_override = surface
		add_child(batch)
		_batches.append(batch)
		_surfaces.append(surface)
	_surfaces.append(host.get("material"))
	reset_view()

func reset_view() -> void:
	_binding = GridBinding.EMPTY
	for batch in _batches:
		batch.hide()
		batch.multimesh.visible_instance_count = 0
	_host.material.set_shader_parameter("surface_wetness", 0.0)
	if _host.water_material.shader == WaterShader:
		_host.water_material.set_shader_parameter("rain_rate", 0.0)

func present(frame: Dictionary, _delta: float) -> void:
	var origin: Vector2i = frame.origin
	var heights: PackedInt32Array = frame.heights
	var eye: Vector3 = _host.camera.global_position
	var center := Vector2(origin) + Vector2(16.5, 16.5)
	var offset := (Vector2(eye.x, eye.z) - center).abs()
	if heights.size() != SIDE * SIDE or maxf(offset.x, offset.y) > 2.0:
		reset_view()
		return
	var rain := clampf(frame.rain, 0.0, 1.0)
	var snow := clampf(frame.snow, 0.0, 1.0)
	var wet := clampf(frame.wetness, 0.0, 1.0)
	if rain + snow + wet == 0.0:
		if _valid: reset_view()
		return
	var water: ShaderMaterial = _host.water_material
	var water_enabled := water.shader == WaterShader
	var refresh: bool = not _valid or _revision != frame.sample_revision or _origin != origin
	if refresh:
		_revision = frame.sample_revision
		_origin = origin
		_image.set_data(SIDE, SIDE, false, Image.FORMAT_RF, PackedFloat32Array(Array(heights)).to_byte_array())
		_map.update(_image)
		for surface in _surfaces:
			_bind_grid(surface)
	if water_enabled and (refresh or _binding != GridBinding.PRECIPITATION_AND_WATER):
		_bind_grid(water)
	_binding = GridBinding.PRECIPITATION_AND_WATER if water_enabled else GridBinding.PRECIPITATION
	var phase := fposmod(frame.seconds, 64.0)
	if water_enabled:
		water.set_shader_parameter("rain_rate", rain)
		water.set_shader_parameter("weather_time", phase)
	_host.material.set_shader_parameter("surface_wetness", wet)
	for kind in _batches.size():
		var batch := _batches[kind]
		var strength := snow if kind == 1 else rain
		var count := ceili(LIMITS[kind] * strength * _density)
		if batch.multimesh.visible_instance_count != count:
			batch.multimesh.visible_instance_count = count
		batch.visible = count > 0
		if batch.visible:
			batch.global_position = eye
			_surfaces[kind].set_shader_parameter("weather_time", phase)
			_surfaces[kind].set_shader_parameter("wind", frame.wind)

func _bind_grid(surface: ShaderMaterial) -> void:
	surface.set_shader_parameter("roof_map", _map)
	surface.set_shader_parameter("roof_origin", Vector2(_origin))
