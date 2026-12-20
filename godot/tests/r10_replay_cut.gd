extends RefCounted
## Recount the published cut from host receipts (including empty results).
## This is logical coverage before frustum culling. Freshness is a B2 fact.
const Tiles = preload("res://src/distant_coverage.gd")

var sections := {}
var tiles := {}
var columns := {}
var edits := []
var guard := 0
var roots := 0
var area := 0


func add(id: int, key: Dictionary, triangles: int) -> bool:
	var o: Array = key.origin
	if key.kind == "far":
		var tile := Vector3i(o[0], key.stride, o[1])
		if tiles.has(tile):
			return false
		tiles[tile] = id
		return true
	var section := Vector3i(o[0], o[1], o[2])
	if sections.has(section):
		return false
	sections[section] = id
	var column := Vector3i(section.x, 1, section.z)
	columns[column] = columns.get(column, 0) + 1
	if section.y == 96 and section.z == 0 and section.x in [0, 16]:
		edits.append({"x": section.x, "id": id, "triangles": triangles})
	return true


func check(center: Array, coverage: Dictionary) -> bool:
	for column: Vector3i in columns:
		if tiles.has(column) or absf((column.x >> 4) - center[0]) > 3 \
				or absf((column.z >> 4) - center[1]) > 3:
			return false
		if columns[column] == 8:
			tiles[column] = -1
	var root_center := Vector2i(int(center[0]) >> 5, int(center[1]) >> 5)
	var by_root := {}
	for tile: Vector3i in tiles:
		var parent := tile
		while parent.y < 32:
			parent = Tiles.parent_key(parent)
			if tiles.has(parent):
				return false
		var delta := Vector2i(parent.x >> 9, parent.z >> 9) - root_center
		if maxi(absi(delta.x), absi(delta.y)) > 4:
			return false
		if tile.y == 1 and absf((tile.x >> 4) - center[0]) <= 4 \
				and absf((tile.z >> 4) - center[1]) <= 4:
			guard += 1
		by_root[parent] = by_root.get(parent, 0) + tile.y * tile.y
		area += tile.y * tile.y
		if by_root[parent] == 1024:
			roots += 1
	return area == coverage.covered_columns and roots == coverage.roots_covered \
			and guard >= coverage.guard_current
