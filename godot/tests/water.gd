extends SceneTree
## Forward+ fixture for the water pass. Rust tests cover actual voxel selection.
var scene: Node3D
var output: String
var failed := false

func _initialize() -> void: call_deferred("_run")

func _check(ok: bool, message: String) -> void:
	if not ok:
		push_error(message)
		failed = true

func _run() -> void:
	if DisplayServer.get_name() == "headless" or RenderingServer.get_current_rendering_method() != "forward_plus":
		push_error("Water review requires graphical Forward+")
		quit(1)
		return
	output = preload("res://src/app_config.gd").environment("VISUAL_PATH")
	if output.is_empty(): output = ProjectSettings.globalize_path("res://../target/water-review")
	if DirAccess.make_dir_recursive_absolute(output) != OK:
		quit(1)
		return
	root.size = Vector2i(1280,800)
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	scene.hud.menu.loading_settings = true
	scene.hud.menu.set_antialiasing("msaa4")
	scene.hud.gi_toggle.button_pressed = true
	scene.hud.hide()
	scene.camera.fov = 72
	# A mixed section occupies one fallback slot but both surfaces count
	# against the vertex budget until its replacement arrives.
	var mixed := MeshInstance3D.new()
	var data := _surface(0)
	data.water = _surface(-16)
	mixed.mesh = scene._mesh(data)
	scene.add_child(mixed)
	_check(scene.distant.retain_unloaded(Vector3i.ZERO,mixed),"Cannot retain mixed section")
	_check(scene.distant.fallback.size()==1 and scene.distant.fallback_vertices==12,"Fallback missed a surface")
	scene.distant.section_uploaded(Vector3i.ZERO)
	_check(scene.distant.fallback.is_empty() and scene.distant.fallback_vertices==0,"Replacement left stale water")
	# Independent water-only sections meet at x=0. A high-contrast shallow
	# bed and a deeper shelf share a level surface without UV continuity.
	for x in [-16,0]:
		var water := MeshInstance3D.new()
		water.mesh = scene._mesh({"vertices":PackedVector3Array(),"water":_surface(x)})
		scene.add_child(water)
		_check(water.mesh.get_surface_count()==1 and water.mesh.surface_get_material(0)==scene.water_material,"Water-only section missing")
	_box(Vector3(0,-5.5,-8),Vector3(32,1,16),Color("83786a"))
	var shelf := _box(Vector3(0,-1.5,-3),Vector3(32,1,6),Color("d2bb8d"))
	_box(Vector3(0,0,-16.5),Vector3(32,3,1),Color("6b724c"))
	scene.camera.position = Vector3(0,4,1)
	scene.camera.look_at(Vector3(0,0,-4))
	scene.set_water_enabled(false)
	await _capture("legacy")
	scene.set_water_enabled(true)
	var shallow := await _capture("water")
	shelf.hide()
	var deep := await _capture("without-shelf")
	# Average a patch away from the seam. A single animated glint should
	# not count as seeing the brighter shelf through the water.
	var contrast := 0.0
	for y in range(400,480,4):
		for x in range(680,760,4):
			contrast += shallow.get_pixel(x,y).get_luminance()-deep.get_pixel(x,y).get_luminance()
	_check(contrast/400.0 > 0.03,"Shallow bed did not visibly brighten the water")
	shelf.show()
	scene.camera.position = Vector3(-1,0.65,0.5)
	scene.camera.look_at(Vector3(0,0,-9))
	await _capture("grazing")
	await _capture("grazing-later")
	# Compare a broad, grazing water patch with no GI or screen-space
	# reflections. Animated wave phases differ between these frames.
	scene.hud.gi_toggle.button_pressed = false
	scene.environment.ssr_enabled = false
	var sky := await _capture("sky-only")
	scene.environment.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED
	var dark := await _capture("sky-off")
	var delta := 0.0
	for y in range(450,550,2):
		for x in range(320,960,2):
			delta += sky.get_pixel(x,y).get_luminance()-dark.get_pixel(x,y).get_luminance()
	print("WATER_SKY_DELTA=",delta/16000.0)
	_check(delta/16000.0>0.01,"Sky reflection missing on transparent water")
	scene.environment.reflected_light_source = Environment.REFLECTION_SOURCE_SKY
	scene.environment.ssr_enabled = true
	scene.hud.gi_toggle.button_pressed = true
	# Expose a vertical face at z=0, backed by the same shallow shelf.
	var wall := _surface(-8)
	for i in range(wall.vertices.size()):
		var p: Vector3 = wall.vertices[i]
		wall.vertices[i] = Vector3(p.x,-1.0-p.z/16.0,0)
		wall.normals[i] = Vector3.BACK
	var side := MeshInstance3D.new()
	side.mesh = scene._mesh({"vertices":PackedVector3Array(),"water":wall})
	scene.add_child(side)
	scene.camera.position = Vector3(0,0.35,2)
	scene.camera.look_at(Vector3(0,-0.3,0))
	var exposed := await _capture("side")
	side.hide()
	var absent := await _capture("without-side")
	_check(absf(exposed.get_pixel(640,400).get_luminance()-absent.get_pixel(640,400).get_luminance())>0.02,"Water wall missing")
	quit(1 if failed else 0)

func _surface(x: int) -> Dictionary:
	var data := {"vertices":PackedVector3Array(),"normals":PackedVector3Array(),"colors":PackedColorArray(),"uv":PackedVector2Array(),"uv2":PackedVector2Array()}
	for uv in [Vector2.ZERO,Vector2.RIGHT,Vector2.ONE,Vector2.ZERO,Vector2.ONE,Vector2.DOWN]:
		data.vertices.append(Vector3(x+16*uv.x,0,-16+16*uv.y))
		data.normals.append(Vector3.UP)
		data.colors.append(Color(0.29,0.49,0.58))
		data.uv.append(uv)
		data.uv2.append(Vector2.ZERO)
	return data

func _box(center: Vector3, size: Vector3, color: Color) -> MeshInstance3D:
	var node := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = size
	var surface := StandardMaterial3D.new()
	surface.albedo_color = color
	box.material = surface
	node.mesh = box
	node.position = center
	scene.add_child(node)
	return node

func _capture(label: String) -> Image:
	for i in range(24): await process_frame
	await RenderingServer.frame_post_draw
	var frame := root.get_texture().get_image()
	_check(frame.save_png(output.path_join(label+".png"))==OK,"Cannot save "+label)
	return frame
