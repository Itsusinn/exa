extends Node3D
## V9 shares the sampled sky clock and roof grid. No additional world queries,
## exposure changes or GI feedback. Local bounce is a visibility approximation.
const Cycle = preload("res://src/sky_cycle.gd")
const Water = preload("res://materials/water.gdshader")
var _sky: Cycle
var _env: Environment
var _water: ShaderMaterial
var _eye: Camera3D
var _bounce: Array[OmniLight3D] = []
var _shadows := GradientTexture1D.new()
var _quality := 2
var _open := 0.0
var _previous := Vector3.INF
var _active := false
var _profile := Vector4.INF
var _water_bound := false

func setup(host: Node3D, sky: Cycle) -> void:
	_sky = sky
	_env = host.get("environment")
	_water = host.get("water_material")
	_eye = host.get("camera")
	# A fixed toe for low display values. Keep true black and midtones
	# through white anchored; never adapt the exposure to the camera.
	var curve := Gradient.new()
	curve.add_point(0.035,Color(0.080,0.080,0.080))
	curve.add_point(0.11,Color(0.15,0.15,0.15))
	curve.add_point(0.32,Color(0.32,0.32,0.32))
	_shadows.gradient = curve
	for offset in [Vector3(5,10,-3),Vector3(-0.5,-0.3,0.5)]:
		var light := OmniLight3D.new()
		light.light_bake_mode = Light3D.BAKE_DISABLED
		light.light_specular = 0.0
		light.light_volumetric_fog_energy = 0.0
		light.omni_range = 32.0 if offset.y>0 else 14.0
		light.omni_attenuation = 0.0
		light.position = offset
		add_child(light)
		_bounce.append(light)
	hide()

func set_quality(level: int) -> void:
	_quality = level
	if not _active: return
	_env.volumetric_fog_enabled = level >= 2
	if level >= 2:
		_env.volumetric_fog_length = 38.0 if level == 2 else 58.0
		_env.volumetric_fog_anisotropy = 0.48
		_env.volumetric_fog_sky_affect = 0.0
		_env.volumetric_fog_ambient_inject = 0.12
		_env.volumetric_fog_gi_inject = 0.0
		_env.volumetric_fog_temporal_reprojection_enabled = false

func reset_view() -> void:
	hide()
	_env.volumetric_fog_enabled = false
	if _env.adjustment_color_correction == _shadows:
		_env.adjustment_enabled = false
		_env.adjustment_color_correction = null
	if _water_bound and _water.shader == Water:
		_water.set_shader_parameter("sky_reflection",false)
	_water_bound = false
	_previous = Vector3.INF
	_profile = Vector4.INF
	_active = false

# Average a small neighbourhood so a single overhanging leaf cannot black
# out the view. Missing columns supply no sky. Fade over the first 9 m.
func _openness(frame: Dictionary, eye: Vector3) -> float:
	var grid: PackedInt32Array = frame.heights
	var cell := Vector2i(floori(eye.x),floori(eye.z)) - Vector2i(frame.origin)
	var sum := 0.0
	for z in range(cell.y-4,cell.y+5,2):
		for x in range(cell.x-4,cell.x+5,2):
			if x<0 or z<0 or x>=33 or z>=33: continue
			var roof := grid[z*33+x]
			if roof>=0: sum += 1.0-smoothstep(0.0,9.0,roof-eye.y)
	return sum/25.0

func fill_scale() -> float:
	return lerpf(0.04,0.82,_open) if _active else 1.0

# The water fit already supplies sky diffuse during probe warmup. Suppress
# double counting from the temporary unshadowed lights, never the sun glint.
func set_fill(weight: float) -> void:
	if _water.shader == Water:
		_water.set_shader_parameter("probe_fill",clampf(weight,0.0,1.0))

func present(frame: Dictionary, delta: float) -> void:
	if not _sky.active:
		if _active: reset_view()
		return
	var eye := _eye.global_position
	var openness := _openness(frame,eye)
	if not _active or eye.distance_squared_to(_previous)>=256.0:
		_open = openness
	else:
		_open = lerpf(_open,openness,1.0-exp(-6.0*delta))
	_previous = eye
	global_position = eye
	var day := _sky.daylight
	var storm := _sky.storm_weight
	var profile := Vector4(day,storm,_sky.dusk_weight,smoothstep(0.02,0.55,_open))
	if not _active:
		_active = true
		_env.adjustment_color_correction = _shadows
		_env.adjustment_enabled = true
		set_quality(_quality)
	# Preserve direct-only shading during loading and for the low preset.
	visible = _env.sdfgi_enabled
	var diffuse := lerpf(0.055,0.105,day) + _open*lerpf(0.035,0.11,day)*(1.0-0.36*storm)
	_bounce[0].light_energy = diffuse
	_bounce[1].light_energy = lerpf(0.11,0.155,day)
	_env.volumetric_fog_density = (0.00085+0.00065*storm)*_open*lerpf(0.2,1.0,day)
	if _water.shader != Water:
		_water_bound = false
	elif not _water_bound or profile != _profile:
		_water.set_shader_parameter("sky_reflection",true)
		_water.set_shader_parameter("sky_weather",profile)
		_water_bound = true
	if profile != _profile:
		_profile = profile
		_bounce[0].light_color = Color("96b3ee").lerp(Color("c0d6ff"),day)
		_bounce[1].light_color = Color("b2c7ee").lerp(Color("d3dbe5"),day)
