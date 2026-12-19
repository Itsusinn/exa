extends SubViewport
## A fixed river bend composed for the 16:10 canvas. No session, terrain
## streaming or camera tick. The shared water and foliage shaders supply motion.
const Models = preload("res://src/industry_models.gd")
const Vegetation = preload("res://src/vegetation_assets.gd")
var _batches := {}
var _random := RandomNumberGenerator.new()

func _ready() -> void:
	name = "RiverWorks"
	own_world_3d = true
	gui_disable_input = true
	size = Vector2i(1280, 800)
	render_target_update_mode = SubViewport.UPDATE_WHEN_VISIBLE
	screen_space_aa = Viewport.SCREEN_SPACE_AA_FXAA
	_random.seed = 1288
	var camera := Camera3D.new()
	camera.position = Vector3(0, 6.5, 16)
	camera.rotation_degrees.x = -6
	camera.fov = 50
	camera.far = 135
	add_child(camera)
	var sun := DirectionalLight3D.new()
	add_child(sun)
	var sky := Environment.new()
	preload("res://src/world_lighting.gd").apply(sky, sun)
	# Keep the metal highlights and sky, with two shadow splits near the bank.
	sky.ssr_enabled = false
	sky.ssao_enabled = false
	sky.fog_depth_begin = 12
	sky.fog_depth_end = 108
	sky.fog_density = 0.94
	sky.fog_depth_curve = 0.88
	sun.rotation_degrees = Vector3(-26, -64, 0)
	sun.light_color = Color("ffdfad")
	sun.light_energy = 1.55
	sun.directional_shadow_max_distance = 36
	sun.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
	sun.directional_shadow_split_1 = 0.45
	# Use the viewport environment for lighting as well as the background.
	var world := WorldEnvironment.new()
	world.environment = sky
	add_child(world)
	_valley()
	_works()
	_plant_bank()
	_commit_batches()

func _place(mesh: Mesh, at: Vector3, yaw := 0.0) -> MeshInstance3D:
	var instance := MeshInstance3D.new()
	instance.mesh = mesh
	instance.position = at
	instance.rotation.y = yaw
	add_child(instance)
	return instance

func _batch(kind: String, at: Vector3, dimensions: Vector3, yaw := 0.0) -> void:
	if not _batches.has(kind): _batches[kind] = []
	_batches[kind].append(Transform3D(Basis(Vector3.UP, yaw).scaled_local(dimensions), at))

func _valley() -> void:
	# Three overlapping ridges. The low saddle leaves sky around the tower.
	for layer in 3:
		var depth := 25 + layer * 26
		for x in range(-depth - 12, depth + 14, 2):
			var rise := absf(sin(x * 0.061 + 1.4 * layer)) * (6 + layer * 3)
			var top := roundf(3 + layer * 5 + rise + 2 * cos(x * 0.18) + _random.randf_range(-1, 1))
			var z := -depth + roundi(4 * sin(x * 0.15))
			_batch("ridge", Vector3(x, top / 2 - 1, z), Vector3(2, top + 2, 14))
			if top > 21:
				_batch("snow", Vector3(x, top + 0.5, z), Vector3(2, 1, 14))
			elif layer == 0:
				_pine(Vector3(x, top, z + 5), _random.randf_range(2.5, 5.0))
	var water := PlaneMesh.new()
	water.size = Vector2(52, 36)
	var ripples := ShaderMaterial.new()
	ripples.shader = preload("res://materials/water.gdshader")
	water.material = ripples
	_place(water, Vector3.ZERO)
	_batch("ridge", Vector3(0, -3, 0), Vector3(52, 1, 36))
	for x in range(-25, 26):
		var edge := roundf(1.6 * sin(0.32 * x) + 0.20 * x - 1)
		_batch("rock", Vector3(x, -1, edge - 10), Vector3(1, 3, 20))
		_batch("turf", Vector3(x, 0.75, edge - 10), Vector3(1, 0.5, 20))
		if x < 1 or x > 11:
			_pine(Vector3(x, 1, edge - _random.randf_range(2, 9)), _random.randf_range(3.0, 7.0))
		if x % 2 == 0:
			_pine(Vector3(x, 1, -13), _random.randf_range(4, 9))

func _pine(base: Vector3, height: float) -> void:
	_batch("bark", base + Vector3.UP * height * 0.43, Vector3(0.42, height * 0.86, 0.42))
	for tier in 5:
		var span := height * (0.43 - 0.068 * tier)
		var at := base + Vector3.UP * height * (0.35 + 0.14 * tier)
		var kind := "needles" if tier < 3 else "spruce"
		_batch(kind, at, Vector3(span, height * 0.18, span * 0.64))
		_batch(kind, at, Vector3(span * 0.64, height * 0.17, span))

func _plant_bank() -> void:
	# Offset near shore and a pine just beyond the right edge frame the river.
	for x in range(-9, 10):
		var edge := roundf(9 - absf(x) * 0.72)
		_batch("rock", Vector3(x, -0.5, edge + 3), Vector3(1, 4, 6))
		_batch("turf", Vector3(x, 1.75, edge + 3), Vector3(1, 0.5, 6))
		for i in 34:
			var at := Vector3(x + _random.randf_range(-0.5, 0.5), 2, edge + _random.randf_range(0, 3))
			var plant := "grass"
			if i % 13 == 0: plant = "flower"
			elif i % 8 == 0: plant = "shrub"
			_batch(plant, at, Vector3.ONE * _random.randf_range(0.75, 1.45), _random.randf() * TAU)
	_pine(Vector3(7, 2, 6.5), 8.5)
	_pine(Vector3(-6, 2, 6), 9)
	for i in 160:
		var at := Vector3(7, 6, 6.5) + Vector3(_random.randf_range(-1.6, 1.6),
			_random.randf_range(-1.2, 1.8), _random.randf_range(-1.4, 1.4))
		_batch("pine", at, Vector3.ONE * 1.4, _random.randf() * TAU)

func _works() -> void:
	# Presentation geometry only. Rotate the service ladders towards the camera.
	var models := Models.new()
	var tower := models.build({"kind":Models.Kind.COLUMN, "axis":1, "tank":false,
		"diameter":3, "height":10, "nozzle_length":0.3, "ports":[
			{"id":0, "normal":Vector3.RIGHT, "position":Vector3(3, 4.5, 1.5), "circuit":0}]})
	var tank := models.build({"kind":Models.Kind.VESSEL, "axis":1, "tank":true,
		"diameter":3, "height":5, "ports":[]})
	_batch("stone", Vector3(6, 1.25, -3.5), Vector3(10, 0.5, 7))
	_place(tower, Vector3(7, 1.5, -2), PI).name = "Column"
	_place(tank, Vector3(10.5, 1.5, -0.5), PI)
	_place(tank, Vector3(4, 1.5, -0.5), PI)
	for y in [2.2, 2.62]:
		_batch("pipe", Vector3(5.75, y, -1.5), Vector3(4.2, 0.20, 0.20))
		for x in [4.2, 7.3]:
			_batch("brass", Vector3(x, y, -1.5), Vector3(0.12, 0.32, 0.32))
	_batch("pipe", Vector3(3.25, 6, -3.5), Vector3(1.5, 0.2, 0.2))
	_batch("pipe", Vector3(2.5, 6, -3.25), Vector3(0.2, 0.2, 0.7))

func _commit_batches() -> void:
	var colors := {"ridge":"455a53", "snow":"e8e4d7", "rock":"797361", "turf":"a5b163",
		"bark":"917058", "needles":"27463a", "spruce":"406248", "stone":"b5afa4",
		"pipe":"547272", "brass":"e5a557"}
	var textures := {"stone":"stone_brick_wall_001", "turf":"leafy_grass", "bark":"bark_brown_02"}
	for kind: String in _batches:
		var batch := MultiMesh.new()
		batch.transform_format = MultiMesh.TRANSFORM_3D
		batch.use_custom_data = not colors.has(kind)
		batch.use_colors = colors.has(kind)
		if colors.has(kind):
			var surface := StandardMaterial3D.new()
			surface.albedo_color = Color(colors[kind])
			surface.vertex_color_use_as_albedo = true
			if kind in ["pipe", "brass"]:
				surface.metallic = 0.55
				surface.roughness = 0.35
			if textures.has(kind):
				surface.albedo_texture = load("res://materials/textures/%s_diff_1k.jpg" % textures[kind])
				surface.uv1_triplanar = true
				surface.uv1_world_triplanar = true
				surface.uv1_scale = Vector3.ONE * 0.4
			batch.mesh = BoxMesh.new()
			batch.mesh.material = surface
		else:
			batch.mesh = Vegetation.make_mesh(kind)
		batch.instance_count = _batches[kind].size()
		for i in batch.instance_count:
			batch.set_instance_transform(i, _batches[kind][i])
			if batch.use_custom_data:
				batch.set_instance_custom_data(i, Color(_random.randf(), _random.randf(), 0))
			else:
				batch.set_instance_color(i, Color.WHITE.darkened(_random.randf_range(0, 0.16)))
		var group := MultiMeshInstance3D.new()
		group.name = kind
		group.multimesh = batch
		add_child(group)
	_batches.clear()
