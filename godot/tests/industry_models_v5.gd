extends "res://tests/industry_models.gd"
## Reuse the full Rust layout matrix, including its per-vertex collision checks.
## This script is for headless comparison. Use the original gallery for graphics.
var max_added := {}
var totals := Vector2i.ZERO
var surface_counts := Vector2i.ZERO

func run() -> void:
	var expected := preload("res://src/app_config.gd").environment("V5") != "0"
	check(library.v5_enabled == expected,"V5 geometry follows startup configuration")
	await super.run()

func triangles(mesh: ArrayMesh) -> int:
	var count := 0
	var paints := {}
	for surface in range(mesh.get_surface_count()):
		var paint := mesh.surface_get_material(surface)
		check(not paints.has(paint),"one surface per material resource")
		paints[paint] = true
		var indices := mesh.surface_get_array_index_len(surface)
		count += indices if indices > 0 else mesh.surface_get_array_len(surface)
	check(count%3 == 0,"complete triangle lists")
	@warning_ignore("integer_division")
	return count/3

func verify(request: Dictionary) -> ArrayMesh:
	library.v5_enabled = false
	var baseline := super.verify(request)
	library.v5_enabled = true
	var detailed := super.verify(request)
	checked -= 1 # Report shape pairs, not the number of generated meshes.
	var before := triangles(baseline)
	var after := triangles(detailed)
	var kind: int = request.kind
	var added := after-before
	var budget := 3200 if kind in [0,4,7,8] else 900
	check(added > 0 and added <= budget,"triangle delta %d for %s" % [added,request])
	check(detailed.get_surface_count() <= baseline.get_surface_count()+1,"at most one extra finish")
	max_added[kind] = maxi(max_added.get(kind,0),added)
	totals += Vector2i(before,after)
	surface_counts += Vector2i(baseline.get_surface_count(),detailed.get_surface_count())
	if checked == LEGACY_LAYOUTS:
		check(max_added.size() == 12,"compared all twelve original equipment kinds")
		print("LEGACY_MODEL_TRIANGLES v4=",totals.x," v5=",totals.y," surfaces=",surface_counts)
	if checked == LEGACY_LAYOUTS+UTILITIES.size():
		print("V4/V5 surfaces ",surface_counts)
		check(max_added.size() == 16,"compared all sixteen equipment kinds")
		print("V5_MODEL_TRIANGLES v4=",totals.x," v5=",totals.y," max_added_by_kind=",max_added)
	return detailed
