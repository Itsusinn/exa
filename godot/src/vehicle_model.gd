extends RefCounted
## One library per live fleet. Each rigid piece is one indexed surface.
## Workshop dimensions below are centimetres relative to its own mount.
enum Piece { FRAME, STANDS, BEAM, WHEEL, SEAT, ENGINE, CARGO, RIDING_SEAT, CRANK, PEDAL }
const SPINDLE := Vector3(0,0.12,-0.31)
const THROW := Vector3(0.17,0.06,0)
const GRIP := Vector3(0.26,0.83,-0.42)
enum Finish { SOUND, WORN, BROKEN }
const STEEL := Color("aabcc2")
const IRON := Color("394951")
const RUBBER := Color("24292d")
const BRASS := Color("d6a354")
const OAK := Color("b47c4c")
const EDGE := Color("e5b783")
const HIDE := Color("88482f")
const RUST := Color("b34323")
const X_AXIS := Basis(Vector3.DOWN, Vector3.RIGHT, Vector3.BACK)
const Z_AXIS := Basis(Vector3.RIGHT, Vector3.BACK, Vector3.DOWN)

var _cache := {}
var _paint := StandardMaterial3D.new()
var _cube := BoxMesh.new()
var _drum := CylinderMesh.new()
var _vertices := PackedVector3Array()
var _normals := PackedVector3Array()
var _colors := PackedColorArray()
var _indices := PackedInt32Array()
var _finish: Finish

func _init() -> void:
	_paint.vertex_color_use_as_albedo = true
	_paint.vertex_color_is_srgb = true
	_paint.roughness = 0.68
	_paint.metallic = 0.14
	_drum.radial_segments = 16
	_drum.rings = 0
	_drum.height = 1.0
	_drum.top_radius = 0.5
	_drum.bottom_radius = 0.5

func piece(kind: Piece, finish := Finish.SOUND) -> ArrayMesh:
	var key := Vector2i(kind, finish)
	if _cache.has(key):
		return _cache[key]
	_finish = finish
	match kind:
		Piece.FRAME: _frame()
		Piece.STANDS: _stands()
		Piece.BEAM: _beam()
		Piece.WHEEL: _wheel()
		Piece.SEAT: _seat()
		Piece.RIDING_SEAT: _seat(true)
		Piece.CRANK: _crank()
		Piece.PEDAL:
			_box(Vector3.ZERO, Vector3(12,4,10), RUBBER)
			_box(Vector3(0,0,-5.2), Vector3(9,2,0.5), BRASS)
		Piece.ENGINE: _engine()
		Piece.CARGO: _cargo()
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = _vertices
	arrays[Mesh.ARRAY_NORMAL] = _normals
	arrays[Mesh.ARRAY_COLOR] = _colors
	arrays[Mesh.ARRAY_INDEX] = _indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	mesh.surface_set_material(0, _paint)
	mesh.resource_name = "%s/%s" % [Piece.keys()[kind], Finish.keys()[finish]]
	_cache[key] = mesh
	_vertices = PackedVector3Array()
	_normals = PackedVector3Array()
	_colors = PackedColorArray()
	_indices = PackedInt32Array()
	return mesh

func _part(shape: PrimitiveMesh, at: Vector3, size: Vector3, color: Color, axes: Basis) -> void:
	var data := shape.get_mesh_arrays()
	var points: PackedVector3Array = data[Mesh.ARRAY_VERTEX]
	var normals: PackedVector3Array = data[Mesh.ARRAY_NORMAL]
	var first := _vertices.size()
	if _finish == Finish.BROKEN:
		color = color.lerp(Color("662d23"), 0.52)
	elif _finish == Finish.WORN:
		color = color.lerp(Color("94512d"), 0.24)
	for i in points.size():
		_vertices.append((at + axes * (size * points[i])) * 0.01)
		_normals.append(axes * (normals[i] / size).normalized())
		_colors.append(color)
	for index in data[Mesh.ARRAY_INDEX]:
		_indices.append(first + index)

func _box(at: Vector3, size: Vector3, color: Color, axes := Basis.IDENTITY) -> void:
	_part(_cube, at, size, color, axes)

func _tube(at: Vector3, diameter: float, length: float, color: Color, axes := Basis.IDENTITY) -> void:
	_part(_drum, at, Vector3(diameter, length, diameter), color, axes)

func _frame() -> void:
	for side in [-1, 1]:
		var x: int = side * 31
		_box(Vector3(x,19,0), Vector3(10,12,204), OAK)
		_box(Vector3(x + side * 4,25.5,0), Vector3(2,1,201), EDGE)
		_box(Vector3(x,13,0), Vector3(11,2,202), IRON)
		# End bumpers, crossmembers and mounting collars.
		_box(Vector3(0,21,side*105), Vector3(92,10,7), IRON)
		_box(Vector3(0,26.5,side*106), Vector3(93,1,7), STEEL)
		for rail in [-31, 31]:
			_box(Vector3(rail,20,side*76), Vector3(13,16,15), IRON)
			_box(Vector3(rail,21,side*97), Vector3(12,14,7), STEEL)
			_tube(Vector3(rail,21,side*109), 4, 2, BRASS, Z_AXIS)
		for z in [32, 58, 92]:
			_box(Vector3(0,21,z*side), Vector3(53,10,8), IRON)
		# Open bays expose the crossmembers when a module is removed.
		_box(Vector3(0,28,side*44), Vector3(73,4,4), STEEL)
		for bolt in [-31, 31]:
			_box(Vector3(bolt*0.88,28,side*74), Vector3(18,4,50), STEEL.darkened(0.24))
			for z in [54, 94]:
				_tube(Vector3(bolt,30.6,side*z), 3.5, 1.2, BRASS)
		_box(Vector3(side*40,18,0), Vector3(8,6,62), IRON)
		_box(Vector3(side*41,22,0), Vector3(10,2,60), STEEL)
		for z in [-24, -12, 0, 12, 24]:
			_box(Vector3(side*41,23.5,z), Vector3(9,1,4), RUBBER)
	for x in [-30, -20, -10, 0, 10, 20, 30]:
		_box(Vector3(x,28,0), Vector3(9.7,4,84), OAK.darkened(0.10 if x % 20 else 0.0))
		_box(Vector3(x+3,30.1,27), Vector3(1,0.2,21), EDGE)

func _stands() -> void:
	for x in [-31, 31]:
		_box(Vector3(x,-17,0), Vector3(8,10,9), STEEL)
		_box(Vector3(x,-23,0), Vector3(16,4,20), IRON)
		_box(Vector3(x,-14,0), Vector3(12,3,13), BRASS)

func _beam() -> void:
	_tube(Vector3.ZERO, 6, 116, IRON, X_AXIS)
	for side in [-1, 1]:
		_tube(Vector3(side*41,0,0), 9, 6, STEEL, X_AXIS)
		_tube(Vector3(side*45,0,0), 10, 2, BRASS, X_AXIS)

func _wheel() -> void:
	# Both faces are finished. All four wheels share the same local X axis.
	_tube(Vector3.ZERO, 46, 15, RUBBER, X_AXIS)
	for i in 32:
		var turn := Basis(Vector3.RIGHT, i * TAU / 32.0)
		var color := Color("343a3d") if i % 2 else Color("2c3135")
		_box(turn * Vector3(0,23.81,0), Vector3(16,2.2,4.2), color, turn)
	_tube(Vector3.ZERO, 35, 16, STEEL, X_AXIS)
	_tube(Vector3.ZERO, 30, 17, IRON, X_AXIS)
	for i in 8:
		if _finish == Finish.BROKEN and i in [1, 2, 6]:
			continue
		var turn := Basis(Vector3.RIGHT, i * TAU / 8.0)
		_box(turn * Vector3(0,10,0), Vector3(18,11,3), STEEL, turn)
	_tube(Vector3.ZERO, 14, 19, BRASS if _finish != Finish.BROKEN else RUST, X_AXIS)
	_tube(Vector3.ZERO, 9, 21, IRON, X_AXIS)
	_tube(Vector3.ZERO, 5, 23, STEEL, X_AXIS)
	for side in [-1, 1]:
		_box(Vector3(side*8.5,17,0), Vector3(1.5,5,3), BRASS)
		if _finish == Finish.BROKEN:
			_box(Vector3(side*9.5,9,9), Vector3(1,18,4), RUST, Basis(Vector3.RIGHT,0.78))

func _crank() -> void:
	for side in [-1, 1]:
		_box(Vector3(side*5,side*3,0), Vector3(2,8,2), STEEL)
		_tube(Vector3(side*9,side*6,0), 2, 8, BRASS, X_AXIS)

func _seat(riding := false) -> void:
	var broken := _finish == Finish.BROKEN
	_box(Vector3(0,3,7), Vector3(40,6,32), IRON)
	_tube(Vector3(0,17,7), 13, 22, STEEL)
	_tube(Vector3(0,26,7), 16, 4, BRASS)
	_box(Vector3(0,30,6), Vector3(46,5,40), OAK)
	_box(Vector3(0,36,5), Vector3(45,7,39), HIDE)
	for side in [-1, 1]:
		_box(Vector3(side*16,53,27), Vector3(4,49,4), IRON)
		_box(Vector3(side*19,37,5), Vector3(5,8,38), Color("af6744"))
	for i in 3:
		if broken and i == 1: continue
		_box(Vector3(0,46+i*12,23), Vector3(44,11,5), HIDE)
	_box(Vector3(0,79,24), Vector3(47,6,11), EDGE if not broken else RUST)
	# Crankset and raised grips, leaving the centre open for legs and torso.
	_tube(Vector3(0,4,-31), 7 if riding else 11, 8, IRON)
	if riding:
		# Raise the telescoping bar and inset the crank arms for boot clearance.
		_tube(Vector3(0,36,-31), 5, 72, STEEL)
		_box(Vector3(0,72,-36.5), Vector3(5,5,16), IRON)
		_tube(Vector3(0,77,-42), 4, 12, STEEL)
		_tube(Vector3(0,12,-31), 5, 10, IRON, X_AXIS)
		_tube(Vector3(0,83,-42), 4, 64, BRASS, X_AXIS)
		for side in [-1, 1]:
			_tube(Vector3(side*27,83,-42), 5.5, 16, RUBBER, X_AXIS)
			_tube(Vector3(side*35,83,-42), 6, 1, BRASS, X_AXIS)
			_tube(Vector3(side*18,83,-42), 6, 2, STEEL, X_AXIS)
		return
	_tube(Vector3(0,34,-31), 5, 68, STEEL)
	_tube(Vector3(0,12,-31), 6, 23, IRON, X_AXIS)
	_tube(Vector3(0,68,-31), 4, 64, BRASS, X_AXIS)
	for side in [-1, 1]:
		_box(Vector3(side*11,12+side*4,-31), Vector3(3,11,3), STEEL)
		_box(Vector3(side*17,12+side*8,-31), Vector3(12,4,10), RUBBER)
		_box(Vector3(side*17,12+side*8,-36.2), Vector3(9,2,0.5), BRASS)
		_tube(Vector3(side*26,68,-31), 5.5, 14, RUBBER, X_AXIS)
		_tube(Vector3(side*18,68,-31), 6, 2, STEEL, X_AXIS)

func _engine() -> void:
	var broken := _finish == Finish.BROKEN
	_box(Vector3(0,4,0), Vector3(58,8,49), IRON)
	_box(Vector3(0,20,0), Vector3(52,25,46), Color("40736e"))
	_box(Vector3(0,32,0), Vector3(55,4,49), BRASS)
	_box(Vector3(0,38,0), Vector3(51,8,44), IRON)
	for x in [-16, 0, 16]:
		if broken and x == 0: continue
		_box(Vector3(x,49,0), Vector3(12,14,28), STEEL)
		for h in [45, 49, 53]:
			_box(Vector3(x,h,0), Vector3(14,2,32), IRON)
		_box(Vector3(x,57,0), Vector3(14,4,31), STEEL.lightened(0.15))
		_tube(Vector3(x,60,0), 6, 2, BRASS)
	# Front flywheel, radiator slats, paired lamps and a capped exhaust stack.
	_tube(Vector3(11,19,-25), 24, 5, STEEL, Z_AXIS)
	_tube(Vector3(11,19,-28), 19, 2, IRON, Z_AXIS)
	_tube(Vector3(11,19,-30), 8, 4, BRASS, Z_AXIS)
	for x in [-22, -17, -12, -7]:
		_box(Vector3(x,19,-24), Vector3(3,19,3), RUBBER)
	for side in [-1, 1]:
		_tube(Vector3(side*20,37,-24), 11, 6, IRON, Z_AXIS)
		_tube(Vector3(side*20,37,-28), 9, 2, Color("ffe4a7"), Z_AXIS)
		for h in [13, 20, 27]:
			_box(Vector3(side*26,h,0), Vector3(4,3,35), STEEL.darkened(0.24))
	_tube(Vector3(29,35,6), 8, 12, IRON, X_AXIS)
	var height := 17 if broken else 44
	_tube(Vector3(32,35+height*0.5,6), 6, height, STEEL)
	_tube(Vector3(32,35+height,6), 9, 4, RUST if broken else IRON)
	_tube(Vector3(32,37+height,6), 6, 1, RUBBER)

func _cargo() -> void:
	var broken := _finish == Finish.BROKEN
	_box(Vector3(0,4,0), Vector3(54,8,46), IRON)
	_box(Vector3(0,15,0), Vector3(80,14,52), OAK.darkened(0.3))
	_box(Vector3(0,25,0), Vector3(112,6,62), IRON)
	for x in range(-50, 51, 10):
		_box(Vector3(x,29,0), Vector3(9.7,2,58), OAK)
	for side in [-1, 1]:
		for i in 3:
			var wood := OAK if i != 1 else OAK.darkened(0.16)
			if broken and i == 1: continue
			_box(Vector3(0,36+i*12,side*29), Vector3(108,11.5,4), wood)
			_box(Vector3(side*52,36+i*12,0), Vector3(4,11.5,54), wood)
		_box(Vector3(0,67,side*29), Vector3(109,3,5), EDGE)
		_box(Vector3(side*52,67,0), Vector3(5,3,53), EDGE)
		_box(Vector3(side*54.2,62,-6), Vector3(0.5,1,26), EDGE)
		_box(Vector3(side*54.2,34,9), Vector3(0.5,0.7,19), OAK.darkened(0.35))
		_box(Vector3(side*54.5,48,0), Vector3(1.5,5,45), EDGE, Basis(Vector3.RIGHT,-0.65))
		_box(Vector3(0,48,side*32), Vector3(90,5,2), EDGE, Basis(Vector3.BACK,0.35))
		for x in [-51, 51]:
			_box(Vector3(x,48,side*29), Vector3(9,43,9), STEEL.darkened(0.26))
			for h in [33, 62]:
				_tube(Vector3(x,h,side*34), 4, 2, BRASS, Z_AXIS)
			_box(Vector3(x,70,side*29), Vector3(10,2,10), STEEL)
		_box(Vector3(side*44,25,31), Vector3(12,4,2), Color("c23c25"))
