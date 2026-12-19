extends SceneTree
## Orthographic projection keeps the apparent scale independent of distance.
func _initialize() -> void:
	call_deferred("_run")

func _coverage(viewport: SubViewport, camera: Camera3D, depth: float) -> int:
	camera.position = Vector3(0,0.16,depth)
	for i in 8: await process_frame
	await RenderingServer.frame_post_draw
	var frame := viewport.get_texture().get_image()
	var area := 0
	for x in 320:
		for y in 320:
			if frame.get_pixel(x,y).a > 0.5: area += 1
	return area

func _run() -> void:
	if RenderingServer.get_current_rendering_method() != "forward_plus":
		quit(1)
		return
	var viewport := SubViewport.new()
	viewport.own_world_3d = true
	viewport.size = Vector2i(320,320)
	viewport.transparent_bg = true
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	var camera := Camera3D.new()
	camera.set_orthogonal(0.65,0.1,60)
	viewport.add_child(camera)
	viewport.add_child(DirectionalLight3D.new())
	var view := preload("res://src/vegetation_view.gd").new()
	view.camera = camera
	view.set_v4_enabled(false)
	viewport.add_child(view)
	var parent := MeshInstance3D.new()
	viewport.add_child(parent)
	view.replace_section(Vector3i.ZERO,parent,{"grass":PackedVector3Array([Vector3.ZERO])})
	var areas := []
	var first: Image
	var changed := 0
	for depth in [30,30,39,46]:
		camera.position = Vector3(0,0.16,depth)
		for i in 8: await process_frame
		await RenderingServer.frame_post_draw
		var frame := viewport.get_texture().get_image()
		var area := 0
		for x in 320:
			for y in 320:
				var occupied := frame.get_pixel(x,y).a > 0.5
				if occupied: area += 1
				if areas.size() == 1 and occupied != (first.get_pixel(x,y).a > 0.5): changed += 1
		if areas.is_empty():
			first = frame
			await create_timer(0.7).timeout
		areas.append(area)
	print("V3_GRASS_PIXELS ",areas," wind=",changed," resident=",view.instances)
	var passed: bool = view.instances == 1 and changed > 0 and areas[1] > areas[2] and areas[2] > 0 and areas[3] == 0
	view.set_v4_enabled(true)
	# Pin both extremes of the anchor phase without changing geometry.
	for kind in ["grass","pine"]:
		view.replace_section(Vector3i.ZERO,parent,{kind:PackedVector3Array([Vector3.ZERO])})
		await process_frame
		await process_frame
		var multi: MultiMesh = parent.get_child(0).multimesh
		var cutoff := 42.0 if kind == "pine" else 40.0
		multi.set_instance_custom_data(0,Color(0,0.5,0,1))
		var near_area := await _coverage(viewport,camera,20)
		var middle := await _coverage(viewport,camera,cutoff-9)
		var early := await _coverage(viewport,camera,cutoff)
		multi.set_instance_custom_data(0,Color(1,0.5,0,1))
		var late := await _coverage(viewport,camera,cutoff)
		var end_area := await _coverage(viewport,camera,cutoff+4)
		print("V4_PIXELS ",kind," ",[near_area,middle,early,late,end_area])
		passed = passed and view.instances == 1 and near_area > middle and middle > late and late > 0 and early == 0 and end_area == 0
	viewport.free()
	quit(0 if passed else 1)
