extends RefCounted

const FOLIAGE := preload("res://materials/vegetation.gdshader")
const UP := Vector3.UP
const ORIGIN := Vector3.ZERO
const STEP := 2.39996323 # Golden angle, in radians.

# Local metres before instance scaling. Horizontal radius / y range / triangles:
# broadleaf .45 / -.30.. .30 / 20    birch .38 / -.37.. .25 / 24
# pine      .49 / -.32.. .22 / 24    grass .27 / -.02.. .36 / 24
# flower    .19 / -.02.. .46 / 25    shrub .36 / -.02.. .63 / 36
# pebble    .28 / -.02.. .10 / 12    litter .30 / -.01.. .06 / 10
# straw     .27 / -.02.. .36 / 16    rush   .21 / -.02.. .74 / 20
# frost_rock .24 / -.02.. .17 / 15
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
		"straw", "rush":
			_tuft(surface, kind == "rush")
			bend = 0.040 if kind == "rush" else 0.021
		"frost_rock":
			_frost_rock(surface)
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


static func _tuft(s: SurfaceTool, wet: bool) -> void:
	var tint := Color("528544" if wet else "bc883b").srgb_to_linear()
	for i in 8:
		var d := _radial(i * STEP)
		var t := i / 7.0
		var spread := 0.04 + t * (0.16 if wet else 0.22)
		var height := (0.70 if wet else 0.35) * (1.0 - t * 0.72)
		var tip := d * spread + UP * height
		_leaf(s, d * 0.05 - UP * 0.014, tip,
			0.024 if wet else 0.018, tint * (1.28 - t * 0.55))
		# Two seed heads share their blade's tip and wind weight.
		if wet and i < 2:
			_leaf(s,tip - UP * 0.09,tip + UP * 0.036 + d * 0.008,0.022,
				Color("81462a").srgb_to_linear(),1.0)


static func _pebble(s: SurfaceTool) -> void:
	for j in 3:
		var center := _radial(j * STEP) * (j * 0.10)
		var size := 1.0 - j * 0.29
		var stone := Color("998e80").srgb_to_linear() * (1.0 - j * 0.22)
		var top := center + Vector3(0.038, 0.094, -0.011) * size
		var radii := Vector3(0.17, 0, 0.12) * size
		center.y = -0.015
		for i in (5 - j):
			var step := TAU / (5 - j)
			_face(s,center + _radial(i * step) * radii,
				center + _radial((i + 1) * step) * radii,top,stone,ORIGIN)


static func _frost_rock(s: SurfaceTool) -> void:
	var rock := Color("586475").srgb_to_linear()
	var frost := Color("c6dcdf").srgb_to_linear()
	var peak := Vector3(-0.04,0.165,0.013)
	for i in 5:
		var a := _radial(i * TAU / 5.0) * Vector3(0.23,0,0.15) - UP * 0.016
		var b := _radial((i + 1) * TAU / 5.0) * Vector3(0.23,0,0.15) - UP * 0.016
		var rim_a := a.lerp(peak,0.60) + UP * a.x * 0.10
		var rim_b := b.lerp(peak,0.60) + UP * b.x * 0.10
		_face(s,a,b,rim_a,rock,ORIGIN)
		_face(s,b,rim_b,rim_a,rock,ORIGIN)
		_face(s,rim_a,rim_b,peak,frost,ORIGIN)


static func _litter(s: SurfaceTool) -> void:
	var palette := [Color("cc873b"), Color("93673c"), Color("ad512b"), Color("b3a046"), Color("79502b")]
	for i in 5:
		var d := _radial(i * STEP)
		var base := d * (0.028 + i * 0.028) - UP * 0.004
		var tip := d * (0.29 - (i % 3) * 0.033) + UP * (0.05 - i * 0.008)
		var edge := base.lerp(tip, 0.45) + UP * 0.014
		var side := d.cross(UP) * (0.062 - i * 0.004)
		var tint: Color = palette[i].srgb_to_linear()
		_face(s, base, edge + side, tip, tint, ORIGIN)
		_face(s, base, edge - side, tip, tint * 0.78, ORIGIN)
