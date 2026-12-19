extends SceneTree
## Source checkout only. Read the same IDs as the server without loading a world.
const Visual = preload("res://src/item_visual.gd")
const Models = preload("res://src/item_models.gd")
var failed := false

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func _initialize() -> void:
	call_deferred("run")

func run() -> void:
	var visual := Visual.new()
	root.add_child(visual)
	var model: MeshInstance3D = visual.get_child(0)
	var pose := Transform3D(Basis(Vector3.UP, 0.7), Vector3(-42, 16, 23))
	visual.transform = pose
	var seen := {}
	var materials := {}
	var folder := ProjectSettings.globalize_path("res://").path_join("../server/assets/items")
	for file in ["blocks.json", "equipment.json", "supplies.json"]:
		var definitions: Array = JSON.parse_string(FileAccess.get_file_as_string(folder.path_join(file)))
		for definition in definitions:
			var id: String = definition.id
			visual.set_item(id, true)
			var mesh := model.mesh as ArrayMesh
			check(mesh != null and mesh.resource_name == id, id + " has its own model")
			if mesh == null: continue
			check(not seen.has(mesh), id + " distinct mesh")
			seen[mesh] = true
			check(mesh.get_surface_count() == 1 and mesh.surface_get_array_index_len(0) in range(3, 2401), id + " bounded geometry")
			materials[mesh.surface_get_material(0)] = true
			var bounds := mesh.get_aabb()
			check(is_equal_approx(bounds.get_longest_axis_size(), 1.0), id + " normalized")
			if id == "exa:crowbar":
				check(bounds.has_point(Vector3.ZERO) and bounds.end.y > 0.7 and bounds.position.z < -0.14, "grip and long end")
				var claw := false
				for point: Vector3 in mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]:
					if point.y > 0.5 and point.z < -0.15: claw = true
				check(claw and bounds.end.z < 0.05, "hook points toward -Z")
			else:
				check(bounds.get_center().is_zero_approx(), id + " centered")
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
	check(seen.size() == 41 and materials.size() == 2, "catalogue coverage and shared materials")
	var fallback := Models.for_item("missing")
	for i in 256:
		visual.set_item("future:%d" % i, false)
		check(model.mesh == fallback and not seen.has(fallback), "single unknown mesh")
	check(Models._cache.size() == seen.size() + 1, "bounded cache")
	visual.free()
	print("ITEM_VISUAL_V6 models=", seen.size(), " failed=", failed)
	quit(1 if failed else 0)
