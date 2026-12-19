extends SceneTree
## Run with --path godot --script res://tests/surface_v4.gd (Forward+).
## Same material and camera for every frame. The fixture bypasses generation
## so the neighbour flags, edge mask and AO can be varied independently.
const TILE := 192
var viewport := SubViewport.new()
var scene: Node3D
var output := ""
var failed := false

func _initialize() -> void:
	call_deferred("_run")

func _check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func _run() -> void:
	if DisplayServer.get_name() == "headless" or RenderingServer.get_current_rendering_method() != "forward_plus":
		push_error("Surface review requires a graphical Forward+ viewport")
		quit(1)
		return
	output = ProjectSettings.globalize_path("res://../target/surface-v4-%d" % Time.get_ticks_usec())
	_check(DirAccess.make_dir_recursive_absolute(output) == OK,"Cannot create output directory")
	OS.set_environment("EXA_IDENTITY_PATH",output.path_join("client.uuid"))
	OS.set_environment("EXA_V4","0")
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	_check(scene.material.get_shader_parameter("v4_enabled") == false and not scene.vegetation.v4_enabled,"EXA_V4=0 restores both V3 paths")
	viewport.own_world_3d = true
	viewport.size = Vector2i(4,3)*TILE
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	var camera := Camera3D.new()
	camera.set_orthogonal(3.0,0.1,100.0)
	camera.position = Vector3(0,1.5,4)
	camera.environment = Environment.new()
	camera.environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	camera.environment.ambient_light_color = Color.WHITE
	camera.environment.ambient_light_energy = 0.55
	viewport.add_child(camera)
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-28,35,0)
	viewport.add_child(sun)
	var soil := Color(0.48,0.36,0.24)
	var sand := Color(0.78,0.70,0.49)
	var rock := Color(0.56,0.58,0.53)
	_face(0,0,3,1,soil)
	_face(1,0,3,2 | 64,soil)
	_face(2,0,7,9 | 32,sand)
	_face(3,0,7,9,sand)
	_face(0,1,2,3 | 128,rock)
	_face(1,1,8,15,Color(0.36,0.45,0.28))
	_face(2,1,13,20,Color(0.19,0.34,0.26))
	_face(3,1,3,255,soil,4095)
	# The two left faces meet at an unmasked coplanar seam.
	_face(0,2,2,3,rock,8 << 8)
	_face(1,2,2,3,rock,2 << 8)
	_face(2,2,2,3,rock,170)
	_face(3,2,3,2,soil)
	var before := await _frame("V3",false)
	var after := await _frame("V4",true)
	_check(scene.vegetation.v4_enabled,"V4 reaches the vegetation view")
	_compare(before,after,3,1,"untagged",false)
	_compare(before,after,3,2,"organic",true)
	var restored := await _frame("restored",false)
	_check(before.get_data() == restored.get_data(),"Restored V3 pixels differ")
	scene.material.set_shader_parameter("organic_detiling",false)
	before = await _frame("isolated-V3",false)
	after = await _frame("isolated-V4",true)
	_compare(before,after,0,0,"grass rim",true,Rect2i(4,4,184,36))
	_compare(before,after,0,0,"lower soil",false,Rect2i(4,150,184,32))
	_compare(before,after,1,0,"grass above",true,Rect2i(4,3,184,15))
	_compare(before,after,2,0,"wet sand",true)
	_compare(before,after,3,0,"dry sand",false)
	_compare(before,after,0,1,"moss neighbour",true)
	_compare(before,after,1,1,"moss stone",true)
	_compare(before,after,2,1,"needles",true)
	_compare(before,after,0,2,"exposed",true,Rect2i(1,8,7,176))
	_compare(before,after,0,2,"internal",false,Rect2i(182,8,20,176))
	_compare(before,after,2,2,"contact",true)
	_compare(before,after,3,2,"bare dirt",false)
	# Even when touching water, ice must not receive a damp band.
	viewport.get_child(-1).free()
	_face(3,2,11,14 | 32,Color(0.53,0.75,0.84),4095)
	before = await _frame("ice-V3",false)
	after = await _frame("ice-V4",true)
	_compare(before,after,3,2,"ice beside water",false)
	# Keep the projected size fixed to isolate distance from pixel footprint.
	camera.position.z = 42.0
	before = await _frame("far-V3",false)
	after = await _frame("far-V4",true)
	_compare(before,after,0,2,"distant bevel",false)
	_compare(before,after,2,2,"distant contact",false)
	camera.position.z = 4.0
	scene.material.set_shader_parameter("bevel_width",0.0)
	scene.material.set_shader_parameter("contact_ao_strength",0.0)
	before = await _frame("controls-V3",false)
	after = await _frame("controls-V4",true)
	_compare(before,after,0,2,"bevel disabled",false)
	_compare(before,after,2,2,"contact disabled",false)
	print("SURFACE_V4_OUTPUT=",output)
	print("GODOT_SURFACE_V4_RESULT=","FAIL" if failed else "PASS")
	viewport.free()
	scene.queue_free()
	await process_frame
	quit(1 if failed else 0)

func _face(column: int, row: int, pattern: int, tag: int, tint: Color, packed := 0) -> void:
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	tool.set_material(scene.material)
	tint.a = float(tag)/255.0
	for uv in [Vector2.ZERO,Vector2.ONE,Vector2.RIGHT,Vector2.ZERO,Vector2.DOWN,Vector2.ONE]:
		tool.set_normal(Vector3.BACK)
		tool.set_color(tint)
		tool.set_uv(uv)
		tool.set_uv2(Vector2(pattern,packed))
		tool.add_vertex(Vector3(column-2+uv.x,2-row+uv.y,0))
	var face := MeshInstance3D.new()
	face.mesh = tool.commit()
	viewport.add_child(face)

func _frame(label: String, enabled: bool) -> Image:
	scene.set_v4_enabled(enabled)
	for i in 8: await process_frame
	await RenderingServer.frame_post_draw
	var frame := viewport.get_texture().get_image()
	_check(frame.save_png(output.path_join(label+".png")) == OK,"Cannot save "+label)
	return frame

func _compare(a: Image, b: Image, column: int, row: int, label: String, changed: bool, region := Rect2i(2,2,188,188)) -> void:
	region.position += Vector2i(column,row)*TILE
	var difference := 0.0
	for y in range(region.position.y,region.end.y):
		for x in range(region.position.x,region.end.x):
			var delta := a.get_pixel(x,y)-b.get_pixel(x,y)
			difference += absf(delta.r)+absf(delta.g)+absf(delta.b)
	difference /= region.get_area()
	print("SURFACE_V4_DIFF ",label," ",difference)
	_check(difference > 0.001 if changed else difference < 0.0001,"Unexpected pixel difference for "+label)
