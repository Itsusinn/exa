extends Node
## One shadow caster follows the brighter body. At the horizon both direct
## contributions reach zero, so switching hemispheres cannot flip lit shadows.
const CycleShader = preload("res://src/sky_cycle.gdshader")
const DAY := 86400.0
const STEP := 2.0

var _environment: Environment
var _water: ShaderMaterial
var _daylight := 1.0
var dusk_weight := 0.0
var storm_weight := 0.0
var daylight: float:
	get: return _daylight
var active: bool:
	get: return _active and _environment.sky == _sky
var _water_light := -1.0
var _sun: DirectionalLight3D
var _baseline: Sky
var _sky := Sky.new()
var _material := ShaderMaterial.new()
var _rotation: Vector3
var _color: Color
var _energy: float
var _fog: Color
var _active := false
var _tick := -1
var _weather := Vector3.ZERO
var _cooldown := 0.0

func setup(host: Node3D) -> void:
	_environment = host.get("environment")
	_water = host.get("water_material")
	_sun = host.get("sun")
	_baseline = _environment.sky
	_rotation = _sun.rotation
	_color = _sun.light_color
	_energy = _sun.light_energy
	_fog = _environment.fog_light_color
	_material.shader = CycleShader
	_sky.process_mode = Sky.PROCESS_MODE_INCREMENTAL
	_sky.radiance_size = Sky.RADIANCE_SIZE_256
	_sky.sky_material = _material

func reset_view() -> void:
	_daylight = 1.0
	_set_water_daylight(1.0)
	# An explicit WorldLighting.apply() installs a different sky and owns
	# the whole profile from then on, including across a session reset.
	if _active and _environment.sky == _sky:
		_environment.sky = _baseline
		_sun.rotation = _rotation
		_sun.light_color = _color
		_sun.light_energy = _energy
		_environment.fog_light_color = _fog
	_active = false
	_tick = -1
	_cooldown = 0.0

func present(frame: Dictionary, delta: float) -> void:
	if _environment.sky != (_sky if _active else _baseline):
		if _active: _set_water_daylight(1.0)
		return
	# A GI toggle must take effect even during the sky update cooldown.
	_set_water_daylight(_daylight)
	var tick := floori(fposmod(float(frame.seconds), DAY) / STEP)
	_cooldown = maxf(0.0, _cooldown - delta)
	if tick == _tick and _cooldown > 0.0:
		return
	var weather := Vector3(frame.cloud, maxf(frame.rain, frame.snow), frame.wind)
	if tick == _tick and _weather.is_equal_approx(weather):
		return
	# Coalesce interpolated weather. Large clock corrections take effect
	# immediately, while normal progression follows the server's two-second bins.
	if _cooldown > 0.0 and absi(tick - _tick) <= 1:
		return
	_tick = tick
	_weather = weather
	_cooldown = 1.0
	_update_sky(tick * STEP, weather.x, weather.y, weather.z)
	if not _active:
		_environment.sky = _sky
		_active = true

func _set_water_daylight(value: float) -> void:
	if not _water or _water.shader != preload("res://materials/water.gdshader"):
		_water_light = -1.0
		return
	if not _environment.sdfgi_enabled: value = 1.0
	if _water_light != value:
		_water_light = value
		_water.set_shader_parameter("water_daylight", value)

func _update_sky(seconds: float, cloud: float, precipitation: float, wind: float) -> void:
	# Artistic orbit pinned to the V6 08:00 elevation and bearing.
	var phase := TAU * (seconds - 28800.0) / DAY
	var altitude := atan(2.0 * tan(deg_to_rad(38.0)) * sin(phase + PI / 6.0))
	var bearing := deg_to_rad(-35.0) + phase
	var moon := altitude < 0.0
	_sun.rotation = Vector3(-absf(altitude), bearing + (PI if moon else 0.0), 0.0)
	var toward := _sun.global_basis.z.normalized()
	var solar := -toward if moon else toward
	var day := smoothstep(-0.16, 0.32, solar.y)
	_daylight = day
	_set_water_daylight(day)
	var dusk := 1.0 - smoothstep(0.0, 0.30, absf(solar.y))
	var storm := maxf(cloud * cloud, precipitation)
	dusk_weight = dusk
	storm_weight = storm
	var warm := Color("ff995c").lerp(_color, smoothstep(0.0, 0.49, solar.y))
	_sun.light_color = Color("aecaff") if moon else warm
	var direct := 0.16 if moon else _energy * (1.0 + 0.10 * smoothstep(0.62, 0.84, solar.y))
	_sun.light_energy = direct * smoothstep(0.0, 0.24, absf(solar.y)) * (1.0 - 0.83 * storm)
	_environment.fog_light_color = Color("455575").lerp(_fog, day).lerp(Color("d09076"), dusk * 0.48)
	# Closed drift path keeps cloud coordinates continuous through midnight.
	# Wind perturbs the path locally, never multiplies total elapsed time.
	var drift := Vector2(sin(phase), 1.0 - cos(phase)) * 18.0
	drift += Vector2(sin(phase * 9.0), sin(phase * 6.0)) * wind * 1.4
	_material.set_shader_parameter("solar", solar)
	_material.set_shader_parameter("drift", drift)
	_material.set_shader_parameter("coverage", maxf(cloud, precipitation))
	_material.set_shader_parameter("storm", storm)
	_material.set_shader_parameter("day", day)
	_material.set_shader_parameter("dusk", dusk)
