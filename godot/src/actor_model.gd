extends RefCounted
## Dimensions in centimetres, relative to each joint. One indexed surface per part.
const CANVAS := Color("507f83")
const SEAM := Color("35575e")
const LEATHER := Color("503526")
const EDGE := Color("79533a")
const BRASS := Color("c39b58")
const AMBER := Color("eea43e")
const SOLE := Color("292323")
const TROUSERS := Color("394953")
const RAG := Color("79594b")
const TORN := Color("513e35")
const MOSS := Color("657f49")
const SKIN := Color("c9926a")

static var _sets := {}
var _unit := BoxMesh.new().get_mesh_arrays()
var _surface := SurfaceTool.new()
var _paint := StandardMaterial3D.new()

static func parts(enemy: bool, articulated := true) -> Dictionary:
	var key := int(enemy) + 2 * int(articulated)
	if not _sets.has(key):
		var builder = new()
		_sets[key] = builder._build(enemy, articulated)
	return _sets[key]

func _build(enemy: bool, articulated: bool) -> Dictionary:
	_paint.vertex_color_use_as_albedo = true
	_paint.vertex_color_is_srgb = true
	_paint.roughness = 0.85
	_surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	_torso(enemy)
	if articulated:
		_outerwear(enemy)
	var result := {"Torso": _finish()}
	if articulated:
		_portrait(enemy)
	else:
		_head(enemy)
	result.Head = _finish()
	if articulated:
		for side: int in [-1, 1]:
			var label := "Left" if side < 0 else "Right"
			_shoulder(enemy, side)
			result[label+"Arm"] = _finish()
			_forearm(enemy, side)
			result[label+"Forearm"] = _finish()
		_thigh(enemy)
		result.Leg = _finish()
		_boot(enemy)
		result.Boot = _finish()
	else:
		_arm(enemy, -1)
		result.LeftArm = _finish()
		_arm(enemy, 1)
		result.RightArm = _finish()
		_leg(enemy)
		result.Leg = _finish()
	_distant(enemy)
	result.Distant = _finish()
	return result

func _box(x: float, y: float, z: float, w: float, h: float, d: float, tint: Color) -> void:
	var points: PackedVector3Array = _unit[Mesh.ARRAY_VERTEX]
	var normals: PackedVector3Array = _unit[Mesh.ARRAY_NORMAL]
	var center := Vector3(x, y, z)
	var size := Vector3(w, h, d)
	_surface.set_color(tint)
	for i in _unit[Mesh.ARRAY_INDEX]:
		_surface.set_normal(normals[i])
		_surface.add_vertex((center + points[i] * size) * 0.01)

func _finish() -> ArrayMesh:
	_surface.index()
	_surface.set_material(_paint)
	var mesh := _surface.commit()
	_surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	return mesh

func _torso(enemy: bool) -> void:
	_box(0, 34, 0, 46, 68, 32, RAG if enemy else CANVAS)
	_box(0, 66, 0, 36, 6, 34, TORN if enemy else SEAM)
	_box(0, 6, 0, 47, 9, 34, LEATHER)
	_box(0, 6, -18, 10, 7, 3, EDGE if enemy else BRASS)
	_box(0, 6, -20, 6, 3, 1, LEATHER)
	if enemy:
		# A split neckline, exposed ribs of undershirt and an uneven hem.
		_box(-4, 61, -17, 16, 12, 4, MOSS)
		_box(-2, 54, -17, 9, 5, 3, MOSS)
		for i in 3:
			_box(9 - 4*i, 41 - 5*i, -16.5, 15 - 2*i, 4, 2, TORN)
			_box(-18 + 13*i, 0, 0, 8, 8 - 2*i, 33, TORN)
		_box(-14, 39, 16, 11, 17, 2, TORN)
		_box(-12, 42, 17, 8, 8, 2, MOSS)
	else:
		_box(0, 38, -16, 2, 54, 2, SEAM)
		for side in [-1, 1]:
			_box(side*15, 44, 0, 5, 47, 35, LEATHER)
			_box(side*15, 52, -18, 6, 4, 2, BRASS)
			_box(side*11, 35, -18, 15, 14, 4, SEAM)
			_box(side*11, 40, -20, 16, 5, 2, CANVAS)
			_box(side*11, 39, -21, 2, 2, 1, BRASS)
		_box(12, 46, -18, 12, 3, 2, AMBER)
		_box(-14, 9, -18, 14, 14, 8, EDGE)
		_box(-14, 13, -22, 15, 6, 2, LEATHER)
		_box(0, 38, 19, 35, 32, 7, SEAM)
		_box(0, 48, 23, 36, 10, 2, CANVAS)
		_box(0, 47, 25, 16, 3, 2, AMBER)

func _head(enemy: bool) -> void:
	var skin := MOSS if enemy else SKIN
	var shade := Color("465934") if enemy else Color("995f44")
	_box(0, 23, 0, 44, 42, 44, skin)
	_box(0, 6, -7, 35, 12, 32, skin)
	_box(0, 20, -23, 5, 9, 5, shade)
	for side in [-1, 1]:
		_box(side*22, 20, 0, 4, 9, 7, shade)
		_box(side*11, 22, -22, 10, 7, 2, shade)
		_box(side*10, 22, -23, 7, 4, 2, Color("dbd1af"))
		_box(side*9, 22, -24, 4, 5, 1, SOLE)
		_box(side*10, 27, -23, 13, 3, 3, SOLE)
	if enemy:
		_box(-3, 10, -23, 21, 6, 2, SOLE)
		_box(-6, 12, -24, 7, 3, 2, Color("a89e7b"))
		_box(12, 16, -23, 8, 3, 2, shade)
		_box(0, 39, 6, 45, 9, 33, TORN)
		_box(-13, 42, -9, 17, 9, 17, SOLE)
		_box(-19, 33, -15, 5, 10, 9, SOLE)
	else:
		_box(0, 9, -23, 13, 2, 2, LEATHER)
		_box(0, 26, 17, 45, 25, 12, LEATHER)
		_box(0, 40, 0, 46, 14, 46, SEAM)
		_box(0, 39, -23, 40, 4, 12, CANVAS)
		_box(0, 43, -24, 9, 4, 2, AMBER)

func _arm(enemy: bool, side: int) -> void:
	if enemy:
		_box(0, -30, 0, 14, 60, 23, MOSS)
		var length := 26 if side < 0 else 39
		_box(0, length * -0.5, 0, 16, length, 28, RAG)
		_box(side*5, -length, 0, 5, 12, 26, TORN)
		_box(0, -62, 0, 15, 16, 23, MOSS)
		_box(-side*7, -60, -7, 5, 10, 8, Color("526939"))
	else:
		_box(0, -27, 0, 16, 54, 27, CANVAS)
		_box(0, -14, 0, 17, 5, 28, AMBER)
		_box(0, -31, 11, 14, 16, 7, SEAM)
		_box(0, -51, 0, 17, 9, 28, EDGE)
		_box(0, -62, 0, 15, 16, 24, LEATHER)
		_box(-side*7, -60, -9, 5, 10, 7, EDGE)
		_box(0, -62, -12, 13, 5, 2, EDGE)

func _leg(enemy: bool) -> void:
	_box(0, -23, 0, 19, 46, 27, TROUSERS)
	if enemy:
		_box(2, -30, -14, 12, 9, 2, TORN)
		_box(3, -31, -15, 8, 5, 2, MOSS)
	else:
		_box(0, -29, -13, 16, 14, 5, SEAM)
		_box(0, -30, -16, 13, 9, 2, TROUSERS)
	_box(0, -47, 0, 20, 18, 28, LEATHER)
	_box(0, -40, 0, 21, 5, 29, EDGE)
	_box(0, -55, -2, 20, 10, 32, LEATHER)
	_box(0, -60, -2, 21, 4, 33, SOLE)
	_box(0, -53, -16, 19, 6, 6, EDGE)

const HOOD := Color("803932")
const LINING := Color("47282c")
const FLAX := Color("c7a477")
const STEEL := Color("354555")

func _outerwear(enemy: bool) -> void:
	if enemy:
		_box(0, 62, 2, 53, 15, 42, LINING)
		_box(0, 66, 2, 55, 11, 44, HOOD)
		_box(-10, 55, -20, 26, 12, 6, HOOD)
		_box(-15, 46, -20, 12, 8, 5, LINING)
		_box(0, 43, 20, 47, 36, 5, HOOD)
		for i in 4:
			_box(-18+12*i, 25, 20, 10, 13+6*(i%3), 5, LINING)
		_box(14, 60, -22, 7, 8, 4, EDGE)
		_box(14, 60, -25, 4, 5, 2, FLAX)
	else:
		_box(0, 65, -1, 44, 10, 38, Color("a34c2d"))
		_box(0, 67, -2, 45, 6, 39, AMBER)
		_box(-6, 58, -18, 10, 10, 6, AMBER)
		_box(0, 39, 25, 38, 46, 13, EDGE)
		_box(0, 56, 26, 49, 13, 16, CANVAS)
		for side: int in [-1,1]:
			_box(side*15, 42, 27, 5, 44, 16, LEATHER)
			_box(side*15, 35, 36, 6, 6, 3, BRASS)

func _portrait(enemy: bool) -> void:
	if enemy:
		# Recessed face, staggered hood hem and broken lower jaw.
		_box(0, 24, 3, 47, 39, 42, LINING)
		_box(0, 37, 1, 49, 14, 51, HOOD)
		_box(-3, 45, 6, 37, 5, 34, HOOD)
		_box(0, 18, -15, 36, 28, 15, Color("43533e"))
		_box(-3, 8, -21, 29, 11, 8, MOSS)
		_box(0, 13, -24, 23, 5, 3, SOLE)
		_box(-6, 14, -26, 5, 4, 2, FLAX)
		_box(8, 11, -26, 4, 4, 2, FLAX)
		for side: int in [-1,1]:
			_box(side*21, 18, -7, 8, 29+side*6, 36, HOOD)
			_box(side*10, 23, -23, 14, 9, 4, SOLE)
			_box(side*9, 23+side, -25, 8, 4, 2, Color("ffc857"))
			_box(side*6, 27, -25, 10, 4, 4, LINING)
		return
	_box(0, 21, 0, 39, 39, 37, SKIN)
	_box(0, 22, 13, 42, 33, 15, LEATHER)
	_box(0, 17, -20, 6, 7, 5, Color("b37650"))
	_box(0, 9, -19, 11, 2, 2, LEATHER)
	for side: int in [-1,1]:
		_box(side*9, 21, -19, 9, 6, 2, Color("fff3da"))
		_box(side*8, 21, -20, 5, 6, 2, SOLE)
		_box(side*10, 26, -19, 12, 3, 3, LEATHER)
		_box(side*19, 22, -9, 4, 16, 13, LEATHER)
		_box(side*22, 20, -3, 6, 16, 17, STEEL)
		_box(side*25, 20, -3, 3, 10, 12, BRASS)
	# Ridged hard hat and unlit caged lamp.
	_box(0, 38, 0, 45, 13, 44, AMBER)
	_box(0, 45, 0, 31, 3, 35, BRASS)
	_box(0, 45, 0, 9, 4, 41, AMBER)
	_box(0, 32, -3, 49, 4, 51, Color("cd722d"))
	_box(0, 37, 0, 46, 5, 45, STEEL)
	_box(0, 38, -24, 15, 12, 5, SOLE)
	_box(0, 38, -27, 11, 9, 3, BRASS)
	_box(0, 38, -29, 8, 6, 2, Color("fff1c6"))

func _shoulder(enemy: bool, side: int) -> void:
	_box(0, -15, 0, 15, 34, 21, RAG if enemy else CANVAS)
	if enemy:
		_box(0, -4, 0, 19, 15 if side < 0 else 22, 27, HOOD)
		_box(side*6, -18, 0, 6, 14, 23, LINING)
	else:
		_box(0, -4, 0, 18, 14, 26, SEAM)
		_box(0, -14, 0, 16, 5, 23, AMBER)
		_box(side*8, -4, 0, 3, 7, 12, BRASS)
	_box(0, -30, 3, 15, 10, 16, TORN if enemy else SEAM)

func _forearm(enemy: bool, side: int) -> void:
	_box(0, -10, 0, 14, 25, 18, MOSS if enemy else CANVAS)
	_box(0, -20, 0, 16, 8, 21, TORN if enemy else EDGE)
	_box(0, -18, 0, 17, 3, 22, FLAX if enemy else AMBER)
	_box(0, -29, 0, 14, 15, 19, MOSS if enemy else LEATHER)
	_box(-side*7, -28, -7, 6, 11, 8, Color("526939") if enemy else EDGE)
	for i in 3:
		_box(0, -25-5*i, -10, 13, 4, 4, Color("899860") if enemy else EDGE)

func _thigh(enemy: bool) -> void:
	_box(0, -14, 0, 19, 33, 24, TROUSERS)
	_box(0, -20, 0, 20, 6, 25, TORN if enemy else LEATHER)
	_box(0, -30, -9, 17, 13, 9, TORN if enemy else SEAM)
	_box(0, -31, -14, 12, 8, 3, MOSS if enemy else STEEL)

func _boot(enemy: bool) -> void:
	_box(0, -7, 0, 17, 19, 21, TROUSERS)
	_box(0, -17, 0, 19, 19, 23, LEATHER)
	_box(0, -11, 0, 20, 5, 25, TORN if enemy else EDGE)
	_box(0, -23, -4, 20, 10, 30, LEATHER)
	_box(0, -29, -4, 21, 4, 31, SOLE)
	_box(0, -23, -18, 19, 7, 5, EDGE if enemy else STEEL)

func _distant(enemy: bool) -> void:
	var cloth := RAG if enemy else CANVAS
	_box(0, 96, 0, 46, 68, 32, cloth)
	_box(0, 152, -5 if enemy else 0, 44, 44, 44, MOSS if enemy else SKIN)
	_box(0, 171, 0, 46, 12, 46, TORN if enemy else SEAM)
	for side in [-1, 1]:
		_box(side*13.5, 36, 0, 19, 52, 28, TROUSERS)
		_box(side*13.5, 10, -2, 20, 20, 32, LEATHER)
		_box(side*32, 100, 0, 16, 52, 28, cloth)
		_box(side*32, 65, -4, 16, 18, 24, MOSS if enemy else LEATHER)
