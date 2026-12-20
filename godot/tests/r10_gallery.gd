extends SceneTree
## Offline visual fixture only. Never join or edit the recorded sandbox.
const Gallery = preload("res://tests/industry_models.gd")
const Models = preload("res://src/industry_models.gd")
const KINDS := [0, 4, 5, 9, 10, 2]

func _initialize() -> void:
	call_deferred("_run")

func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 2 or not _export(args[0], args[1]):
		push_error("Expected an A2 directory and a fresh A3 output directory")
		quit(1)
		return
	quit()

func _export(source: String, destination: String) -> bool:
	var path := destination.path_join("gallery.json")
	if not destination.is_absolute_path() or DirAccess.dir_exists_absolute(destination):
		return false
	var track: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(source.path_join("capture.json")))
	var index: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(source.path_join("index.json")))
	var samples: Array = index.samples.filter(func(s): return s.name == "gallery")
	if samples.size() != 1:
		return false
	var sample: Dictionary = samples[0]
	# Godot parses JSON numbers as floats. Keep the replay tick an integer.
	var key: Dictionary = sample.key
	if key.tick != int(key.tick) or key != track.camera[int(key.tick)]:
		return false
	key.tick = int(key.tick)
	var feet: Array = sample.state.feet
	var site := Vector3(feet[0], feet[1], feet[2])
	if site != Vector3(64.5, 110, 32.5):
		return false

	var bridge := GameBridge.new()
	root.add_child(bridge)
	var library := Models.new()
	var meshes := []
	for kind in KINDS:
		var layout := bridge.equipment_model_layout(Gallery.input(kind))
		if layout.get("kind") != kind:
			return false
		var mesh := library.build(layout)
		var surfaces := []
		for i in mesh.get_surface_count():
			var surface := _surface(mesh, i)
			if surface.is_empty():
				return false
			surfaces.append(surface)
		if surfaces.is_empty():
			return false
		meshes.append({"kind": kind, "surfaces": surfaces})
	bridge.queue_free()

	# scene_performance.gd uses identity bases and four rows of the same six meshes.
	var instances := []
	for i in 24:
		var row := floorf(i / 6.0)
		var p := site + Vector3((i % 6) * 3 - 8.5, -1 + row * 1.5, -8 - row * 4)
		instances.append({"mesh": i % 6, "translation": [p.x, p.y, p.z]})
	var data := {
		"version": 1, "capture_id": track.snapshot.id, "key": key, "feet": feet,
		"v5_enabled": library.v5_enabled, "surface_detail": library.materials.surface_detail_enabled,
		"front_face": "cw", "meshes": meshes, "instances": instances,
	}
	var json := JSON.stringify(data, "", true, true)
	if DirAccess.make_dir_recursive_absolute(destination) != OK:
		return false
	var file := FileAccess.open(path, FileAccess.WRITE)
	if not file or not file.store_string(json):
		return false
	file.close()
	var digest := json.sha256_text()
	file = FileAccess.open(path + ".sha256", FileAccess.WRITE)
	if not file or not file.store_string(digest):
		return false
	file.close()
	print("gallery ", track.snapshot.id, " tick=", sample.key.tick, " sha256=", digest)
	return true

func _surface(mesh: ArrayMesh, i: int) -> Dictionary:
	var paint := mesh.surface_get_material(i) as StandardMaterial3D
	if not paint or mesh.surface_get_primitive_type(i) != Mesh.PRIMITIVE_TRIANGLES:
		return {}
	var color := paint.albedo_color.srgb_to_linear()
	var arrays := mesh.surface_get_arrays(i)
	var uv := []
	if arrays[Mesh.ARRAY_TEX_UV] != null:
		for v: Vector2 in arrays[Mesh.ARRAY_TEX_UV]:
			uv.append([v.x, v.y])
	var indices: Variant = arrays[Mesh.ARRAY_INDEX]
	return {
		"material": {"name": paint.resource_name, "albedo_linear": [color.r, color.g, color.b, color.a],
			"metallic": paint.metallic, "roughness": paint.roughness},
		"positions": _xyz(arrays[Mesh.ARRAY_VERTEX]), "normals": _xyz(arrays[Mesh.ARRAY_NORMAL]),
		"uv": uv, "indices": [] if indices == null else Array(indices),
	}

func _xyz(vectors: PackedVector3Array) -> Array:
	var result := []
	for v in vectors:
		result.append([v.x, v.y, v.z])
	return result
