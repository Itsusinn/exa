extends SceneTree
## Source checkout only. Read the same IDs as the server without loading a world.
const Visual = preload("res://src/item_visual.gd")
const Models = preload("res://src/item_models.gd")
const Icons = preload("res://src/item_icons.gd")
const View = preload("res://src/first_person_view.gd")
const Glove = preload("res://src/first_person_glove.gd")
const TOOLS := ["exa:craft/stone_knife", "exa:craft/stone_hammer"]
const GOODS := ["exa:craft/cloth", "exa:craft/scrap", "exa:road/step", "exa:road/landing"]
const UTILITIES := ["exa:utility/generator", "exa:utility/cable", "exa:utility/intake", "exa:utility/purifier"]
const PARTS := ["exa:vehicle/frame", "exa:vehicle/axle", "exa:vehicle/seat", "exa:vehicle/engine", "exa:vehicle/cargo_box"]
var failed := false

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func _initialize() -> void:
	if DisplayServer.get_name() != "headless":
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
	call_deferred("run")

func run() -> void:
	if DisplayServer.get_name() != "headless":
		for i in 5: await process_frame
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		var dimensions := Vector2i(800,500) if OS.get_environment("EXA_AUDIT_SIZE") == "800x500" else Vector2i(1280,800)
		print("VISUAL_WINDOW ", root.size, " passive=", root.unfocusable, " renderer=", RenderingServer.get_current_rendering_method())
		check(root.size == dimensions, "requested passive window dimensions")
	var visual := Visual.new()
	root.add_child(visual)
	var model: MeshInstance3D = visual.get_child(0)
	var pose := Transform3D(Basis(Vector3.UP, 0.7), Vector3(-42, 16, 23))
	visual.transform = pose
	var seen := {}
	var ids := {}
	var materials := {}
	var designs := {}
	var folder := ProjectSettings.globalize_path("res://").path_join("../server/assets/items")
	var counts := {"blocks.json":31, "equipment.json":16, "supplies.json":7, "crafting.json":9}
	for file in counts:
		var definitions: Array = JSON.parse_string(FileAccess.get_file_as_string(folder.path_join(file)))
		check(definitions.size() == counts[file], "definition count " + file)
		for definition in definitions:
			var id: String = definition.id
			check(not ids.has(id), "duplicate ID " + id)
			ids[id] = true
			visual.set_item(id, true)
			var mesh := model.mesh as ArrayMesh
			check(mesh != null and mesh.resource_name == id, id + " has its own model")
			if mesh == null: continue
			check(not seen.has(mesh), id + " distinct mesh")
			seen[mesh] = true
			check(mesh.get_surface_count() == 1 and mesh.surface_get_array_index_len(0) in range(3, 2401), id + " bounded geometry")
			var arrays := mesh.surface_get_arrays(0)
			var design := [arrays[Mesh.ARRAY_VERTEX], arrays[Mesh.ARRAY_COLOR], arrays[Mesh.ARRAY_INDEX]]
			check(not designs.has(design), id + " distinct geometry or paint")
			designs[design] = id
			if file == "equipment.json":
				check(id in Models.EQUIPMENT and mesh.surface_get_material(0) == Models.for_item("exa:pump").surface_get_material(0),
					id + " shared equipment finish")
			if id in UTILITIES:
				print("UTILITY_MODEL ", id, " vertices=", mesh.surface_get_array_len(0), " indices=", mesh.surface_get_array_index_len(0))
			materials[mesh.surface_get_material(0)] = true
			var bounds := mesh.get_aabb()
			check(is_equal_approx(bounds.get_longest_axis_size(), 1.0), id + " normalized")
			if id == "exa:crowbar":
				check(bounds.has_point(Vector3.ZERO) and bounds.end.y > 0.7 and bounds.position.z < -0.14, "grip and long end")
				var claw := false
				for point: Vector3 in mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]:
					if point.y > 0.5 and point.z < -0.15: claw = true
				check(claw and bounds.end.z < 0.05, "hook points toward -Z")
			elif id in TOOLS:
				check(bounds.has_point(Vector3.ZERO) and bounds.end.y > 0.7, id + " grip inside handle")
				check(bounds.size.x > 0.45 if id == TOOLS[1] else bounds.size.x < 0.25, id + " tool profile")
			else:
				check(bounds.get_center().is_zero_approx(), id + " centered")
			if id in ["exa:road/step", "exa:road/landing"]:
				var depth := 0.5 if id == "exa:road/step" else 1.0
				check(bounds.size.is_equal_approx(Vector3(1,0.5,depth)), id + " gravel dimensions")
			check(model.transform == Transform3D.IDENTITY and not visual.is_processing(), id + " held")
			visual.set_item(id, false)
			var before := model.transform
			visual._process(0.5)
			check(model.position.y != before.origin.y and model.basis != before.basis, id + " bob and spin")
			check((model.transform * bounds).position.y > 0 and visual.transform == pose, id + " above unchanged root")
			var after := model.transform
			visual.set_item(id, false)
			check(model.transform == after and model.mesh == mesh, id + " repeated snapshot")
			visual.set_item("", true)
			check(model.mesh == null and not visual.is_processing(), "empty hand")
			visual.set_item(id, true)
			check(model.mesh == mesh and visual.get_child_count() == 1, id + " reuse")
	check(ids.size() == 63 and seen.size() == 63 and designs.size() == 63 and materials.size() == 2,
		"catalogue coverage and shared materials")
	for id in TOOLS + GOODS:
		check(ids.has(id), "missing " + id)
		var paint := Models.for_item(id).surface_get_material(0) as StandardMaterial3D
		check((paint.metallic > 0) == (id == "exa:craft/scrap"), id + " finish")
	check_poses()
	var fallback := Models.for_item("missing")
	for id in PARTS:
		var mesh := Models.for_item(id)
		var size := mesh.get_aabb().size
		var paint := mesh.surface_get_material(0) as StandardMaterial3D
		check(ids.has(id) and id not in Models.EQUIPMENT and size[size.min_axis_index()] > 0.15
			and (paint.metallic > 0) == (id in ["exa:vehicle/axle", "exa:vehicle/engine"]), id + " solid part and finish")
		# Compare positions alone, so repainting another miniature cannot pass.
		var vertices: PackedVector3Array = mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
		for other in seen.keys() + [fallback]:
			if other != mesh:
				check(vertices != other.surface_get_arrays(0)[Mesh.ARRAY_VERTEX], id + " duplicates " + other.resource_name)
		print("VEHICLE_MODEL ", id, " bounds=", size, " indices=", mesh.surface_get_array_index_len(0))
	for i in 256:
		visual.set_item("future:%d" % i, false)
		check(model.mesh == fallback and not seen.has(fallback), "single unknown mesh")
	check(Models._cache.size() == seen.size() + 1, "bounded cache")
	visual.free()
	if DisplayServer.get_name() != "headless":
		await graphical_samples(ids.keys())
	print("ITEM_VISUAL_V6 models=", seen.size(), " failed=", failed)
	print("GODOT_ITEM_VISUAL_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)

# Inspect actual alpha coverage, independent of paint. Dummy rendering cannot read pixels.
func graphical_samples(ids: Array) -> void:
	if OS.get_environment("EXA_AUDIT_PARENT").to_int() <= 0 or not root.unfocusable \
			or RenderingServer.get_current_rendering_method() != "forward_plus":
		check(false, "expected passive Forward+ child")
		return
	var folder := ProjectSettings.globalize_path("res://../target/r7-e1a-validation/visual-%d-%d" % [
		OS.get_process_id(), Time.get_ticks_usec()])
	if DirAccess.make_dir_recursive_absolute(folder) != OK:
		check(false, "cannot create sample folder")
		return
	print("ITEM_VISUAL_SHOTS=", folder)
	ids.append("missing")
	for side in [28,40]:
		var view := SubViewport.new()
		view.disable_3d = true
		view.transparent_bg = true
		view.size = Vector2i.ONE * side * 8
		view.render_target_update_mode = SubViewport.UPDATE_ALWAYS
		root.add_child(view)
		var canvas := Control.new()
		canvas.size = view.size
		canvas.draw.connect(func():
			for i in ids.size():
				var rect := Rect2((i%8)*side, floori(i/8.0)*side, side, side)
				Icons.draw_icon(canvas, {"item_id":ids[i]}, rect))
		view.add_child(canvas)
		await process_frame
		await RenderingServer.frame_post_draw
		var image := view.get_texture().get_image()
		check(image.save_png(folder.path_join("icons-%d.png" % side)) == OK, "save icon sheet")
		var masks := {}
		for i in ids.size():
			var mask := PackedByteArray()
			for y in side:
				for x in side:
					mask.append(int(image.get_pixel((i%8)*side+x, floori(i/8.0)*side+y).a > 0.5))
			masks[ids[i]] = mask
		for id in PARTS:
			check(masks[id].count(1) > side*side*0.12, "visible icon " + id)
			for other in ids:
				if other != id:
					check(masks[id] != masks[other], "same silhouette " + id + " and " + other)
		view.free()
	# Isolated drop fixture, same mesh, scale and motion as the in-world item.
	var stage := SubViewport.new()
	stage.size = Vector2i(1200,240)
	stage.own_world_3d = true
	stage.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(stage)
	var camera := Camera3D.new()
	stage.add_child(camera)
	camera.set_orthogonal(0.6,0.05,10)
	camera.position = Vector3(0,1.4,2)
	camera.look_at(Vector3(0,0.28,0))
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-48,-32,0)
	stage.add_child(sun)
	for i in PARTS.size():
		var drop := Visual.new()
		stage.add_child(drop)
		drop.position.x = (i-2)*0.6
		drop.set_item(PARTS[i],false)
		drop.set_process(false)
		drop._process(0.7)
	for energy in [1.2,0.35]:
		sun.light_energy = energy
		await process_frame
		await RenderingServer.frame_post_draw
		var image := stage.get_texture().get_image()
		check(image.save_png(folder.path_join("drops-%.2f.png" % energy)) == OK, "save drop fixture")
	stage.free()

func check_poses() -> void:
	var camera := Camera3D.new()
	camera.near = 0.05
	root.add_child(camera)
	var state := {"ready":true,"grounded":true,"flying":false,"position":Vector3.ZERO,
		"selected_slot":0,"inventory_slots":[{}]}
	var margin := INF
	for detailed in [true,false]:
		var view := View.new(detailed)
		camera.add_child(view)
		for id in TOOLS + GOODS + UTILITIES + PARTS:
			var item_margin := INF
			state.inventory_slots[0] = {"item_id":id,"quantity":1}
			view.present(state,true,0.5)
			var part := view._held_mesh
			var pose := Glove.Pose.GRIP if id in TOOLS else Glove.Pose.SUPPORT
			check(view._glove.mesh == Glove.model(pose,detailed) and part.mesh == Models.for_item(id), id + " pose")
			if id in GOODS or id in UTILITIES or id in PARTS:
				var bottom := (view._item.transform * part.mesh.get_aabb()).position.y
				check(bottom > 0 and bottom <= 0.04, id + " resting on palm")
			else:
				check(view._item.position.length() < 0.08, id + " anchored to fist")
			for action in View.DURATIONS:
				view.play_action(action)
				for frame in 25:
					state.position.x += 0.05
					view.present(state,true,1.0/60.0)
					for aspect in [0.75,1.0,1.6,2.4]:
						for fov in [55.0,100.0]:
							view._frame(fov,aspect)
							var bounds: AABB = part.global_transform * part.mesh.get_aabb()
							check(bounds.end.z < -camera.near and bounds.position.z > -0.18, id + " depth " + action)
							var radius: float = -bounds.position.z * aspect * tan(deg_to_rad(fov * 0.5))
							item_margin = minf(item_margin,bounds.position.x / radius)
				check(view._action.is_empty(), id + " recovered from " + action)
			print("ITEM_FRAMING ", id, " detailed=",detailed," margin=",item_margin)
			margin = minf(margin,item_margin)
		view.free()
	print("ITEM_POSE margin_half_width=",margin)
	check(margin > 0.05, "crosshair clear during walking and actions")
	camera.free()
