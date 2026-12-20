extends SceneTree
## Isolated display fixture, no world, player, input or server.
const Visual = preload("res://src/vehicle_visual.gd")
const FULL := [100,100,100,100,100]
const PATHS := ["FrontAxle/Left", "FrontAxle/Right", "RearAxle/Left", "RearAxle/Right"]
const FRONT := Vector3(2.55,2.02,-3.25)
const BACK := Vector3(-2.55,2.02,3.25)
const LOOK := Vector3(0,0.49,0)
var failed := false
var checks := 0
var camera: Camera3D
var sun: DirectionalLight3D
var environment: Environment
var folder: String
var dimensions: Vector2i

func check(ok: bool, label: String) -> void:
	checks += 1
	if not ok:
		failed = true
		push_error(label)

func _initialize() -> void:
	if DisplayServer.get_name() != "headless":
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
	call_deferred("run")

func run() -> void:
	var graphics := DisplayServer.get_name() != "headless"
	if graphics:
		for i in 5: await process_frame
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		dimensions = Vector2i(800,500) if OS.get_environment("EXA_AUDIT_SIZE") == "800x500" else Vector2i(1280,800)
		check(passive(), "hidden parent, no focus, requested size and Forward+ required")
		print("WINDOW ", root.size, " no_focus=", root.unfocusable, " focused=", root.has_focus(),
			" renderer=", RenderingServer.get_current_rendering_method())
	var car := Visual.new()
	root.add_child(car)
	check(not car.visible and not car.is_processing(), "inert before first pose")
	assemblies(car)
	damage(car)
	motion(car)
	var at_rest := car.transform
	var wheel_pose: Transform3D = car.get_node(PATHS[0]).transform
	for i in 4: await process_frame
	check(car.transform == at_rest and car.get_node(PATHS[0]).transform == wheel_pose, "no clock drift")
	if graphics and not failed:
		await gallery(car)
	var wheel: WeakRef = weakref(car.get_node(PATHS[0]))
	var mesh: WeakRef = weakref(car.get_node("Frame").mesh)
	var library: WeakRef = weakref(car._models)
	car.free()
	for i in 3: await process_frame
	check(wheel.get_ref() == null and mesh.get_ref() == null and library.get_ref() == null, "last owner releases fleet")
	print("CHECKS=", checks)
	print("VEHICLE_VISUAL_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func assemblies(car: Visual) -> void:
	var nodes := car.find_children("*", "MeshInstance3D", true, false)
	var mounts := [Vector3(0,0.25,-0.76), Vector3(0,0.25,0.76), Vector3(0,0.3,0),
		Vector3(0,0.3,-0.74), Vector3(0,0.3,0.74)]
	var labels := ["FrontAxle", "RearAxle", "Seat", "Engine", "CargoBox"]
	for mask in 32:
		var parts := PackedInt32Array()
		for slot in 5:
			parts.append(100 if mask & (1 << slot) else -1)
		check(car.sync_vehicle(7, Vector3.ZERO, 0, parts), "assembly %d" % mask)
		check(car.visible and car.get_node("Frame").mesh != null, "permanent frame")
		for i in 5:
			var part: MeshInstance3D = car.get_node(labels[i])
			check(part.position == mounts[i], "mount " + labels[i])
			if i < 2:
				var installed := parts[i] >= 0
				check(part.mesh.resource_name.begins_with("BEAM") == installed, "beam or stands")
				if not installed:
					check(is_zero_approx(part.position.y + part.get_aabb().position.y), "stands on floor")
				for side in 2:
					var wheel: MeshInstance3D = car.get_node(PATHS[2*i+side])
					check((wheel.mesh != null) == installed, "independent wheel pair")
					var offset := Vector3(-0.58 if side == 0 else 0.58, 0, 0)
					check(wheel.global_position == mounts[i] + offset, "wheel centre")
					if installed:
						var box := wheel.get_aabb()
						check(absf(box.position.y + 0.25) < 0.002 and absf(box.end.y - 0.25) < 0.002, "tyre contact")
			else:
				check((part.mesh != null) == (parts[i] >= 0), "independent " + labels[i])
				if part.mesh:
					check(is_zero_approx(part.get_aabb().position.y), "base rests on deck")
		bounds(car)
	check(nodes.size() == 10 and nodes == car.find_children("*", "MeshInstance3D", true, false), "fixed node set")
	print("ASSEMBLIES=32 nodes=", nodes.size(), " mounts=", mounts)

func bounds(car: Visual) -> void:
	var triangles := 0
	for part: MeshInstance3D in car.find_children("*", "MeshInstance3D", true, false):
		if not part.mesh: continue
		var mesh := part.mesh as ArrayMesh
		check(mesh.get_surface_count() == 1, "batched piece")
		@warning_ignore("integer_division")
		triangles += mesh.surface_get_array_index_len(0) / 3
		var local := car.global_transform.affine_inverse() * part.global_transform
		var inside := true
		for vertex: Vector3 in mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]:
			var p := local * vertex
			if absf(p.x) > 0.70001 or absf(p.z) > 1.10001 or p.y < -0.00001 or p.y > 1.25001:
				inside = false
				break
		check(inside, "all vertices within body " + mesh.resource_name)
	check(triangles < 9500, "bounded triangles")
	if car._durability == PackedInt32Array(FULL):
		print("FULL_TRIANGLES=", triangles)

func damage(car: Visual) -> void:
	var other := Visual.new()
	root.add_child(other)
	other.sync_vehicle(8, Vector3.ZERO, 0, FULL)
	for slot in 5:
		for hp in [0, 1, 50, 99, 100]:
			var parts := PackedInt32Array(FULL)
			parts[slot] = hp
			car.sync_vehicle(7, Vector3.ZERO, 0, parts)
			for i in 5:
				var path: String = PATHS[2*i] if i < 2 else Visual.NAMES[i]
				var current: Mesh = car.get_node(path).mesh
				var sound: Mesh = other.get_node(path).mesh
				check((current == sound) == (slot != i or hp == 100), "damage confined to one slot")
				if slot == i and hp == 0:
					check(current.surface_get_array_len(0) != sound.surface_get_array_len(0), "broken geometry")
			bounds(car)
	check(car._models == other._models and car._models._cache.size() == 17, "bounded shared collection")
	print("DAMAGE=25 cache=", car._models._cache.size())
	other.free()

func angles(car: Visual, expected: float) -> void:
	for path in PATHS:
		var wheel: MeshInstance3D = car.get_node(path)
		check(wheel.basis.is_equal_approx(Basis(Vector3.RIGHT, expected)), "signed rotation " + path)

func motion(car: Visual) -> void:
	car.sync_vehicle(7, Vector3.FORWARD * 0.25, 0, FULL)
	angles(car, -1)
	car.sync_vehicle(7, Vector3.FORWARD * 0.25, 0, FULL)
	angles(car, -1)
	car.sync_vehicle(7, Vector3(0.3,0.5,-0.25), 0, FULL)
	angles(car, -1)
	car.sync_vehicle(7, Vector3(0.3,0.5,0), 0, FULL)
	angles(car, 0)
	car.sync_vehicle(7, Vector3.ZERO, PI/2, FULL, true)
	check((-car.basis.z).is_equal_approx(Vector3.RIGHT), "positive Rust yaw")
	check(car.get_node("Engine").global_position.is_equal_approx(Vector3(0.74,0.30,0)), "front engine")
	check(car.get_node("CargoBox").global_position.is_equal_approx(Vector3(-0.74,0.30,0)), "rear box")
	car.sync_vehicle(7, Vector3.RIGHT*0.25, PI/2, FULL)
	angles(car, -1)
	car.sync_vehicle(9, Vector3.ZERO, 0, FULL)
	angles(car, 0)
	car.sync_vehicle(9, Vector3.FORWARD*0.25, 0, FULL)
	car.sync_vehicle(9, Vector3.FORWARD*0.25, 0, [-1,100,100,100,100])
	car.sync_vehicle(9, Vector3.FORWARD*0.25, 0, FULL)
	check(car.get_node(PATHS[0]).rotation == Vector3.ZERO, "new tyre starts fresh")
	check(is_equal_approx(car.get_node(PATHS[2]).rotation.x, -1), "other axle unaffected")
	car.sync_vehicle(9, Vector3(0,0,20), 0, FULL)
	angles(car, 0)
	car.sync_vehicle(9, Vector3(0,0,19.75), 0, FULL)
	angles(car, -1)
	car.sync_vehicle(9, Vector3(0,0,19.5), 0, FULL, true)
	angles(car, 0)
	check(not car.sync_vehicle(9, Vector3.ZERO, 0, [0,0,0,101,0]), "invalid durability")
	check(not car.sync_vehicle(0, Vector3.ZERO, 0, FULL), "invalid id")
	check(not car.sync_vehicle(9, Vector3.ZERO, NAN, FULL), "invalid yaw")
	check(not car.sync_vehicle(9, Vector3.ZERO, 0, []), "incomplete slots")
	check(car.position.z == 19.5, "invalid samples atomic")
	car.reset()
	check(not car.visible and car.transform == Transform3D.IDENTITY, "disconnect clears pose")
	car.sync_vehicle(9, Vector3(0,0,19.25), 0, FULL)
	angles(car, 0)
	# Cross Rust's yaw wrap and roll through several complete revolutions.
	car.sync_vehicle(9, Vector3.ZERO, TAU-0.02, FULL, true)
	car.sync_vehicle(9, Vector3.FORWARD*0.25, 0.02, FULL)
	angles(car, -1)
	car.sync_vehicle(9, Vector3.ZERO, 0, FULL, true)
	for step in range(1, 25):
		car.sync_vehicle(9, Vector3.FORWARD*step*0.25, 0, FULL)
		angles(car, -step)
		for path in PATHS:
			var wheel: MeshInstance3D = car.get_node(path)
			var bottom := 1.0
			for point: Vector3 in wheel.mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]:
				bottom = minf(bottom, (wheel.global_transform * point).y)
			check(bottom >= -0.00001 and bottom < 0.002, "rotated tread touches floor")
	# Mid-turn lateral correction and yaw alone never add rolling distance.
	car.sync_vehicle(9, car.position + Vector3(cos(0.1),0,sin(0.1)), 0.2, FULL)
	angles(car, -24)
	car.sync_vehicle(9, car.position, -0.3, FULL)
	angles(car, -24)
	print("MOTION forward reverse lateral vertical stop yaw replace teleport reconnect PASS")

func passive() -> bool:
	# Embedded root.has_focus() is a Godot flag. The host independently
	# samples the OS foreground and focused process throughout capture.
	return root.unfocusable and DisplayServer.window_get_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS) \
		and root.size == dimensions \
		and OS.get_environment("EXA_AUDIT_PARENT").to_int() > 0 \
		and RenderingServer.get_current_rendering_method() == "forward_plus"

func prop(at: Vector3, size: Vector3, color: Color) -> void:
	var node := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = size
	var material := StandardMaterial3D.new()
	material.albedo_color = color
	box.material = material
	node.mesh = box
	node.position = at
	root.add_child(node)

func setup_gallery() -> void:
	folder = OS.get_environment("APPDATA")
	environment = Environment.new()
	environment.background_mode = Environment.BG_COLOR
	environment.background_color = Color("9cb5c1")
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	environment.ambient_light_color = Color("e1edff")
	environment.ambient_light_energy = 0.58
	var world := WorldEnvironment.new()
	world.environment = environment
	root.add_child(world)
	sun = DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-50,32,0)
	sun.light_energy = 1.45
	sun.shadow_enabled = true
	root.add_child(sun)
	prop(Vector3(0,-0.05,0), Vector3(64,0.1,64), Color("807e71"))
	for x in [-1.6, 1.6]:
		for z in [-5, -10, -15]:
			prop(Vector3(x,0.55,z), Vector3(0.16,1.1,0.16), Color("f1b154"))
			prop(Vector3(x,1,z), Vector3(0.17,0.13,0.17), Color("463e37"))
	camera = Camera3D.new()
	camera.fov = 30
	root.add_child(camera)

func gallery(car: Visual) -> void:
	setup_gallery()
	for count in 6:
		var slots := PackedInt32Array()
		for i in 5: slots.append(100 if i < count else -1)
		car.sync_vehicle(1, Vector3.ZERO, 0, slots, true)
		await shot(["00-frame","01-front","02-axles","03-seat","04-engine","05-full"][count], FRONT)
	await shot("06-back", BACK)
	car.sync_vehicle(1, Vector3.ZERO, 0, [0,0,0,0,0])
	await shot("07-broken", FRONT)
	await shot("08-broken-back", BACK)
	car.sync_vehicle(1, Vector3.ZERO, 0, FULL)
	environment.ambient_light_energy = 0.18
	sun.light_energy = 0.35
	await shot("09-dim", FRONT)
	environment.ambient_light_energy = 0.58
	sun.light_energy = 1.45
	var side := Vector3(3.4,0.85,-0.5)
	await shot("10-before", side)
	car.sync_vehicle(1, Vector3.FORWARD*0.25, 0, FULL)
	angles(car, -1)
	await shot("11-after", side + car.position, LOOK + car.position)
	car.sync_vehicle(1, Vector3.ZERO, 0, FULL, true)
	camera.fov = 72
	await shot("12-eye", Vector3(0,1.88,0), Vector3(0,0.48,-4))

func shot(label: String, at: Vector3, target := LOOK) -> void:
	camera.look_at_from_position(at, target)
	for i in 5: await process_frame
	await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(passive() and image.get_size() == dimensions, "passive capture " + label)
	check(image.save_png(folder.path_join(label + ".png")) == OK, "save " + label)
	print("CAPTURE ", label, " ", image.get_size(), " focused=", root.has_focus())
