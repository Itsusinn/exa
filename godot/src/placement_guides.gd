extends RefCounted
## Local geometry only. Never write to the equipment mesh or its shared materials.
const Palette = preload("res://src/interface_theme.gd")
var ports: Array
var size: Vector3
var cache: Dictionary = {}
var strokes: SurfaceTool

func _init(layout: Dictionary) -> void:
	ports = layout.get("ports", [])
	# The bridge supplies X and Y. Recover the far Z face of non-square
	# equipment from the same local bounds that enclose its authored model.
	var depth := 0.0
	for box in layout.get("collision_boxes", []):
		depth = maxf(depth, box.max.z)
	size = Vector3(layout.get("diameter", 1), layout.get("height", 1), maxf(1, ceilf(depth)))

static func instance() -> MeshInstance3D:
	var node := MeshInstance3D.new()
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	node.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
	return node

static func ghost() -> MeshInstance3D:
	var node := instance()
	# Forward+ applies transparency per instance, including the V5 fallback.
	node.transparency = 0.38
	var guide := instance()
	guide.name = "Guides"
	node.add_child(guide)
	node.hide()
	return node

static func paint(color: Color) -> StandardMaterial3D:
	var material := StandardMaterial3D.new()
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.albedo_color = color
	return material

func overlay(valid: bool, route: bool) -> ArrayMesh:
	var key := Vector2i(int(valid), int(route))
	if cache.has(key): return cache[key]
	strokes = SurfaceTool.new()
	strokes.begin(Mesh.PRIMITIVE_TRIANGLES)
	strokes.set_material(paint(Palette.GOOD if valid else Palette.DANGER))
	if not route: _footprint(valid)
	for port in ports:
		var normal := Vector3(port.normal)
		var center: Vector3 = port.position
		var radial := _radial(normal)
		if route:
			# Follow both half-segments at bends, without drawing a box per cell.
			for i in 4:
				var offset := radial.rotated(normal, i * PI / 2) * 0.135
				_stroke(center + offset, Vector3.ONE * 0.5 + offset, 0.008)
		else:
			_stroke(center, center + normal * 0.16, 0.012)
		_ring(center + normal * (0.013 if not route else -0.02), normal, 0.16, 16 if valid else 4)
	var result := strokes.commit()
	strokes = null
	cache[key] = result
	return result

func _footprint(valid: bool) -> void:
	var base := Vector3.UP * 0.022
	var x := Vector3.RIGHT * size.x
	var z := Vector3.BACK * size.z
	var rise := Vector3.UP * (size.y - 0.022)
	var corners := [base, base + x, base + x + z, base + z]
	for i in 4:
		var corner: Vector3 = corners[i]
		var next: Vector3 = corners[(i + 1) % 4]
		_stroke(corner, next, 0.015)
		_stroke(corner, corner + rise, 0.008)
		var tick := (next - corner).normalized() * 0.2
		_stroke(corner + rise, corner + rise + tick)
		_stroke(next + rise, next + rise - tick)
	if not valid:
		_stroke(base, base + x + z)
		_stroke(base + x, base + z)

func anchor(start: bool) -> ArrayMesh:
	strokes = SurfaceTool.new()
	strokes.begin(Mesh.PRIMITIVE_TRIANGLES)
	strokes.set_material(paint(Palette.ACCENT if start else Palette.PAPER))
	_ring(Vector3.ZERO, Vector3.BACK, 0.245, 4 if start else 24)
	return strokes.commit()

func _ring(center: Vector3, normal: Vector3, radius: float, sides: int) -> void:
	var radial := _radial(normal) * radius
	var previous := center + radial
	for i in range(1, sides + 1):
		var point := center + radial.rotated(normal, TAU * i / sides)
		_stroke(previous, point)
		previous = point

func _radial(direction: Vector3) -> Vector3:
	return direction.cross(Vector3.RIGHT if absf(direction.y) > 0.95 else Vector3.UP).normalized()

# Crossed ribbons keep a visible width when viewed edge-on.
func _stroke(a: Vector3, b: Vector3, half_width := 0.011) -> void:
	var axis := (b - a).normalized()
	var side := _radial(axis) * half_width
	for offset: Vector3 in [side, axis.cross(side)]:
		for point: Vector3 in [a - offset, a + offset, b + offset, a - offset, b + offset, b - offset]:
			strokes.add_vertex(point)
