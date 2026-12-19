extends "res://tests/distant.gd"
## Same resident meshes, HUD, exposure and camera for both visual profiles.
## The local authority still runs. Stop pumping uploads while sampling.

func _review_sites() -> void:
	report.full_horizon_required = false
	report.warmup_frames = WARMUP_FRAMES
	var point := Vector3(-63.5,29,151.5)
	scene.bridge.send_chat("/tp -63.5 29 151.5")
	var ready := await _settle(func(): return scene.state.body_position.distance_to(point)<0.1 and _guard_ready(),90.0)
	check(ready,"river and fine guard loaded")
	if not ready:
		await _finish()
		return
	_validate_coverage()
	var water_vertices := 0
	var mixed := 0
	for node: MeshInstance3D in scene.terrain_nodes.values():
		var mesh: ArrayMesh = node.mesh
		if mesh.get_surface_count()==2:
			mixed += 1
			check(mesh.surface_get_material(0)==scene.material and mesh.surface_get_material(1)==scene.water_material,"solid and water share a section")
		for surface in range(mesh.get_surface_count()):
			if mesh.surface_get_material(surface)==scene.water_material:
				water_vertices += mesh.surface_get_array_len(surface)
	check(mixed>0 and water_vertices>0 and scene.terrain_uploaded.size()==392,"real water sections uploaded")
	report.river = {"mixed":mixed,"water_vertices":water_vertices,"loaded":_stats()}
	scene.hud.show()
	for view in [
		["bank",Vector3(-69,27,155),Vector3(-61,25,144)],
		["bed",Vector3(-66,28,151),Vector3(-64,25,149)],
		["reach",Vector3(-63,39,158),Vector3(-49,25,100)]]:
		scene.camera.position = view[1]
		scene.camera.look_at(view[2])
		for current in [false,true]:
			scene.set_water_enabled(current)
			if current: Lighting.apply(scene.environment,scene.sun)
			else: Lighting.apply(scene.environment,scene.sun,true)
			Lighting.apply_distance_horizon(scene.environment)
			var label: String = view[0]+("-v2" if current else "-v1")
			await _warmup()
			report.views[label] = await _measure()
			await _capture(label)
		report.differences[view[0]] = _difference(view[0]+"-v1",view[0]+"-v2")
	for frame in range(8):
		scene.camera.position.x += 0.12
		await process_frame
		await _capture("reach-motion-%02d" % frame)
	scene.hud.hide()
	await _cross_boundary_sequence()
	await _finish()
