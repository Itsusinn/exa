extends RefCounted
## Immutable, single-surface poses. Local origin is the grip, +Z runs
## back towards the elbow. Cut corners leave broad planar cloth/leather panels.
enum Pose { RELAXED, GRIP, SUPPORT, SLEEVE }

const CANVAS := Color("486469")
const FOLD := Color("31484e")
const PIPING := Color("759091")
const LEATHER := Color("54382b")
const HIDE := Color("795540")
const SEAM := Color("342622")
const BRASS := Color("c49350")
const AMBER := Color("e5a441")

static var _poses := {}
static var _paints := {}
var _surface := SurfaceTool.new()

static func model(pose: int, detailed := true) -> ArrayMesh:
	var key := pose + 4 * int(detailed)
	if not _poses.has(key):
		if not _paints.has(detailed):
			var paint := StandardMaterial3D.new()
			paint.vertex_color_use_as_albedo = true
			paint.vertex_color_is_srgb = detailed
			paint.roughness = 0.82
			_paints[detailed] = paint
		_poses[key] = new()._build(pose, detailed)
	return _poses[key]

func _build(pose: int, detailed: bool) -> ArrayMesh:
	_surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	_surface.set_material(_paints[detailed])
	if pose == Pose.SLEEVE:
		_sleeve()
		if detailed:
			_piece(Vector3(0.28,-0.24,0.44), Vector3(0.86,0.78,0.50), LEATHER, Vector3(48,36,-9))
			_piece(Vector3(0.43,-0.23,1.42), Vector3(0.68,0.12,0.48), FOLD, Vector3(48,36,-9))
			_piece(Vector3(0.40,-0.17,1.45), Vector3(0.42,0.10,0.32), BRASS, Vector3(48,36,-9))
	elif pose == Pose.SUPPORT:
		_support()
		if detailed:
			_piece(Vector3(-0.51,0.26,0.59), Vector3(0.20,0.16,0.06), BRASS, Vector3(-16,0,17))
	else:
		_fist(pose == Pose.GRIP)
		if detailed:
			_piece(Vector3(0.32,0.015,0.49), Vector3(0.45,0.64,0.11), SEAM, Vector3(-8,15,-6))
			for i in 3:
				_piece(Vector3(0.32,0.22-i*0.19,0.56), Vector3(0.40,0.14,0.09), HIDE, Vector3(-8,15,-6))
			_piece(Vector3(-0.06,0.24,0.46), Vector3(0.29,0.19,0.06), BRASS, Vector3(9,0,-24))
	_surface.index()
	return _surface.commit()

func _sleeve() -> void:
	# Tapered sleeve, raised seams, rolled cuff and a riveted wrist strap.
	_piece(Vector3(1.14,-1.59,1.53), Vector3(1.15,1.12,3.65), CANVAS, Vector3(48,36,-9), 1.26)
	_piece(Vector3(0.91,-1.10,1.94), Vector3(0.09,0.09,2.87), PIPING, Vector3(48,36,-9))
	_band(0.94, 1.19, 0.18, FOLD)
	_band(0.82, 1.20, 0.085, AMBER)
	_band(0.68, 1.16, 0.21, CANVAS)
	_band(0.54, 1.12, 0.08, PIPING)
	_band(0.41, 1.02, 0.22, SEAM)
	_piece(Vector3(0.07,0.19,0.82), Vector3(0.48,0.16,0.12), LEATHER, Vector3(35,24,-12))
	_piece(Vector3(-0.05,0.23,0.89), Vector3(0.12,0.13,0.06), BRASS, Vector3(35,24,-12))

func _band(distance: float, width: float, length: float, color: Color) -> void:
	var angles := Vector3(48,36,-9)
	var axis := Basis.from_euler(angles * (PI / 180.0)).z
	_piece(Vector3(0.21,-0.12,0.32) + axis * distance, Vector3(width,width * 0.94,length), color, angles)

func _fist(closed: bool) -> void:
	_piece(Vector3(0.28,0,0.03), Vector3(0.55,1.01,0.81), LEATHER, Vector3(0,-9,-6))
	_piece(Vector3(0.26,0.04,0.39), Vector3(0.51,0.76,0.15), HIDE, Vector3(-8,15,-6))
	for i in range(4):
		var y := 0.36 - i * 0.235
		var reach := 0.02 * absf(i - 1.0)
		var bend := 0.0 if closed else 0.12 + 0.025 * i
		_piece(Vector3(0.11,y,-0.31), Vector3(0.59,0.222,0.32), LEATHER, Vector3(0,-9,0))
		_piece(Vector3(-0.20 - bend,y,-0.21 + reach), Vector3(0.31 + bend,0.213,0.31), HIDE, Vector3(0,34,0))
		_piece(Vector3(-0.25 - bend,y,0.035 - bend), Vector3(0.22,0.20,0.29), LEATHER, Vector3(0,-12,0))
	_piece(Vector3(0.01,0.22,0.30), Vector3(0.61,0.34,0.32), LEATHER, Vector3(9,0,-24))
	_piece(Vector3(-0.25,0.32,0.21), Vector3(0.29,0.29,0.35), HIDE, Vector3(-15,31,0))

func _support() -> void:
	_piece(Vector3(0.12,-0.17,0.06), Vector3(0.95,0.42,0.92), LEATHER, Vector3(0,7,0))
	_piece(Vector3(0.13,-0.19,0.46), Vector3(0.72,0.32,0.17), HIDE)
	for i in range(4):
		var x := -0.30 + 0.23 * i
		var tip := -0.69 + absf(i - 1.0) * 0.036
		_piece(Vector3(x,-0.10,-0.44), Vector3(0.217,0.24,0.54), LEATHER, Vector3(9,0,0))
		_piece(Vector3(x,0.08,tip), Vector3(0.21,0.37,0.23), HIDE, Vector3(-12,0,0))
	_piece(Vector3(-0.37,0.04,0.38), Vector3(0.32,0.52,0.35), LEATHER, Vector3(20,0,36))
	_piece(Vector3(-0.51,0.27,0.42), Vector3(0.28,0.33,0.32), HIDE, Vector3(-16,0,17))

func _piece(center: Vector3, size: Vector3, tint: Color, angles := Vector3.ZERO, flare := 1.0) -> void:
	var basis := Basis.from_euler(angles * (PI / 180.0))
	var ring := PackedVector3Array()
	var half := size * 0.5
	var cut := minf(half.x,half.y) * 0.36
	var x := half.x
	var y := half.y
	for p in [Vector2(x-cut,y),Vector2(-x+cut,y),Vector2(-x,y-cut),Vector2(-x,-y+cut),
			Vector2(-x+cut,-y),Vector2(x-cut,-y),Vector2(x,-y+cut),Vector2(x,y-cut)]:
		ring.append(center + basis * Vector3(p.x,p.y,-half.z))
		ring.append(center + basis * Vector3(p.x * flare,p.y * flare,half.z))
	_surface.set_color(tint)
	for i in range(0,16,2):
		var j := (i + 2) % 16
		_triangle(ring[i],ring[j],ring[j+1])
		_triangle(ring[i],ring[j+1],ring[i+1])
		if i > 0 and j > 0:
			_triangle(ring[0],ring[j],ring[i])
			_triangle(ring[1],ring[i+1],ring[j+1])

func _triangle(a: Vector3, b: Vector3, c: Vector3) -> void:
	_surface.set_normal((b-a).cross(c-a).normalized())
	# Godot considers clockwise triangles front-facing.
	_surface.add_vertex(a)
	_surface.add_vertex(c)
	_surface.add_vertex(b)
