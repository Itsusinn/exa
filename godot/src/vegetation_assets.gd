extends RefCounted

const FOLIAGE := preload("res://materials/vegetation.gdshader")
const UP := Vector3.UP
const ORIGIN := Vector3.ZERO
const STEP := 2.39996323 # Golden angle, in radians.

# Local metres before instance scaling. Horizontal radius / y range / triangles:
# broadleaf .45 / -.30.. .30 / 20    birch .38 / -.37.. .25 / 24
# pine      .49 / -.32.. .22 / 24    grass .27 / -.02.. .36 / 24
# flower    .19 / -.02.. .46 / 25    shrub .36 / -.02.. .63 / 36
# pebble    .20 / -.02.. .09 / 10    litter .22 / -.01.. .04 / 6
static func make_mesh(kind: String) -> ArrayMesh:
	var surface := SurfaceTool.new()
	surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	var bend := 0.032
	match kind:
		"broadleaf", "birch", "pine":
			_crown(surface, kind)
		"grass":
			_grass(surface)
			bend = 0.055
		"flower":
			_flower(surface)
			bend = 0.043
		"shrub":
			_shrub(surface)
		"pebble":
			_pebble(surface)
			bend = 0.0
		"litter":
			_litter(surface)
			bend = 0.0
		_:
			push_error("Unknown vegetation mesh: " + kind)
			return ArrayMesh.new()
	var material := ShaderMaterial.new()
	material.shader = FOLIAGE
	material.set_shader_parameter("bend", bend)
	material.set_shader_parameter("crown", kind in ["broadleaf", "birch", "pine"])
	surface.set_material(material)
	return surface.commit()


static func _radial(angle: float) -> Vector3:
	return Vector3(cos(angle), 0.0, sin(angle))


# Vertex RGB is linear reflectance. The fourth channel stores flexibility only.
static func _point(s: SurfaceTool, p: Vector3, n: Vector3, tint: Color, flex: float) -> void:
	s.set_normal(n)
	s.set_color(Color(tint.r, tint.g, tint.b, flex))
	s.add_vertex(p)


static func _face(s: SurfaceTool, a: Vector3, b: Vector3, c: Vector3, tint: Color, flex: Vector3) -> void:
	var normal := (c - a).cross(b - a).normalized()
	_point(s, a, normal, tint * 0.66, flex.x)
	_point(s, b, normal, tint, flex.y)
	_point(s, c, normal, tint * 1.15, flex.z)


# An asymmetric folded blade. Both halves share the midrib and wind weights.
static func _leaf(s: SurfaceTool, base: Vector3, tip: Vector3, half_width: float,
		tint: Color, root_flex := 0.0, tip_flex := 1.0) -> void:
	var side := (tip - base).cross(UP).normalized() * half_width
	var middle := base.lerp(tip, 0.43) - UP * half_width * 0.36
	var flex := Vector3(root_flex, lerpf(root_flex, tip_flex, 0.43), tip_flex)
	_face(s, base, middle + side, tip, tint, flex)
	_face(s, base, middle - side * 0.86, tip, tint * 0.86, flex)


static func _crown(s: SurfaceTool, kind: String) -> void:
	# No face normal in the anchor stream. Radiate above and below the origin
	# so the same cluster grows out of top, side and underside faces.
	for i in range(10 if kind == "broadleaf" else 12):
		var d := _radial(i * STEP)
		var tier := float(i % 3) - 1.0
		var reach := 0.89 + 0.11 * sin(i * 4.1)
		if kind == "pine":
			# Four drooping sprays, each with three narrow, staggered tips.
			var branch := _radial(floorf(i / 3.0) * STEP)
			var end := branch * (0.47 - absf(tier) * 0.15) * reach
			end += branch.cross(UP) * tier * 0.13
			end.y = -0.31 + absf(tier) * 0.15 if i < 9 else 0.21 - absf(tier) * 0.12
			_leaf(s, ORIGIN, end, 0.054, Color("42694b").srgb_to_linear() * reach)
		elif kind == "birch":
			var end := d * (0.36 - absf(tier) * 0.14) * reach
			end.y = tier * 0.30 - 0.06
			_leaf(s, ORIGIN, end, 0.087, Color("91ae46").srgb_to_linear() * reach)
		else:
			var end := d * (0.44 - absf(tier) * 0.13) * reach
			end.y = tier * 0.28 + 0.018 * sin(i)
			_leaf(s, ORIGIN, end, 0.145, Color("638e3d").srgb_to_linear() * reach)


static func _grass(s: SurfaceTool) -> void:
	for i in range(8):
		var d := _radial(i * STEP)
		var side := d.cross(UP) * 0.021
		var height := 0.35 - (i % 4) * 0.048
		var base := d * 0.049 - UP * 0.015
		var elbow := d * 0.09 + UP * height * 0.62
		var tip := d * (0.46 - height) + UP * height
		var green := Color("859746").srgb_to_linear() * (1.0 - i * 0.04)
		_face(s, base - side, base + side, elbow + side * 0.62, green, Vector3(0, 0, 0.35))
		_face(s, base - side, elbow - side * 0.62, elbow + side * 0.62, green, Vector3(0, 0.35, 0.35))
		_face(s, elbow - side * 0.62, elbow + side * 0.62, tip, green * 1.3, Vector3(0.35, 0.35, 1))


static func _stem(s: SurfaceTool, end: Vector3, width: float, tint: Color) -> void:
	for axis in [Vector3.RIGHT, Vector3.BACK]:
		var side: Vector3 = axis * width
		var base := -UP * 0.015
		_face(s, base - side, base + side, end + side, tint, Vector3(0, 0, 1))
		_face(s, base - side, end - side, end + side, tint, Vector3(0, 1, 1))


static func _flower(s: SurfaceTool) -> void:
	var head := Vector3(0.052, 0.42, 0.0)
	var green := Color("597532").srgb_to_linear()
	_stem(s, head, 0.006, green)
	for i in range(3):
		var t := 0.16 + i * 0.18
		var base := (-UP * 0.015).lerp(head, t)
		_leaf(s, base, base + _radial(i * STEP) * 0.14 + UP * 0.08, 0.034, green, t)
	for i in range(5):
		var d := _radial(i * TAU / 5.0)
		var rim := head + d * 0.022
		var next := head + _radial((i + 1) * TAU / 5.0) * 0.022
		_face(s, head + UP * 0.018, rim, next, Color(0.96, 0.47, 0.04), Vector3.ONE)
		_leaf(s, head + d * 0.012, head + d * 0.095 + UP * 0.035, 0.036,
				Color(0.82, 0.76, 0.57), 1.0)


static func _shrub(s: SurfaceTool) -> void:
	var end := UP * 0.51
	_stem(s, end, 0.014, Color("65452c").srgb_to_linear())
	for i in range(16):
		var t := 0.14 + i * 0.056
		var base := (-UP * 0.015).lerp(end, t)
		var tip := base + _radial(i * STEP) * (0.35 - t * t * 0.22)
		tip.y += 0.10 + 0.02 * sin(i)
		_leaf(s, base, tip, 0.093, Color("6a8c42").srgb_to_linear() * (0.64 + t * 0.55), t)


static func _pebble(s: SurfaceTool) -> void:
	var stone := Color("90877b").srgb_to_linear()
	var ring := PackedVector3Array()
	for i in range(5):
		ring.append(_radial(i * TAU / 5.0) * Vector3(0.19, 0, 0.13) - UP * 0.018)
	var top := Vector3(0.038, 0.085, -0.011)
	for i in range(5):
		var a := ring[i]
		var b := ring[(i + 1) % 5]
		var shoulder := (a + b) * 0.49 + UP * (0.058 + sin(i) * 0.012)
		_face(s, a, shoulder, top, stone, ORIGIN)
		_face(s, b, shoulder, top, stone, ORIGIN)


static func _litter(s: SurfaceTool) -> void:
	for i in range(3):
		var d := _radial(i * STEP)
		var base := d * 0.024 - UP * 0.004
		var tip := d * (0.21 - i * 0.028) + UP * 0.035
		var edge := base.lerp(tip, 0.45) + UP * 0.009
		var side := d.cross(UP) * 0.047
		var tint := Color("b67431").srgb_to_linear() * (1.0 - i * 0.19)
		_face(s, base, edge + side, tip, tint, ORIGIN)
		_face(s, base, edge - side, tip, tint * 0.78, ORIGIN)
