extends RefCounted
## One mesh surface per miniature, shared between inventory changes and drops.
const Icons = preload("res://src/item_icons.gd")
const Display = preload("res://src/item_display.gd")
const EQUIPMENT := [
	"exa:column", "exa:reflux_column", "exa:condenser", "exa:reboiler", "exa:tee",
	"exa:tank", "exa:pipe", "exa:pump", "exa:valve", "exa:vessel",
	"exa:heat_exchanger", "exa:pipe_rack",
	"exa:utility/generator", "exa:utility/cable", "exa:utility/intake", "exa:utility/purifier",
]
const STEEL := Color("aabcc2")
const DARK := Color("394951")
const BRASS := Color("d6a354")
const RED := Color("bb3929")
const COOL := Color("64bfdc")
const HOT := Color("f19944")
const MARINE := Color("337d79")
const OAK := Color("b47c4c")
const WORN_EDGE := Color("e5b783")
const X_AXIS := Basis(Vector3.DOWN, Vector3.RIGHT, Vector3.BACK)
const Z_AXIS := Basis(Vector3.RIGHT, Vector3.BACK, Vector3.DOWN)
static var _cache := {}
static var _paints := {}
var _vertices := PackedVector3Array()
var _normals := PackedVector3Array()
var _colors := PackedColorArray()
var _indices := PackedInt32Array()
var _cube := BoxMesh.new()
var _drum := CylinderMesh.new()

static func for_item(id: String) -> ArrayMesh:
	if id.is_empty():
		return null
	if not (Icons.BLOCKS.has(id) or Icons.FURNITURE.has(id) or Icons.ROAD_DEPTH.has(id)
			or id in EQUIPMENT or Display.TOOL_NAMES.has(id) or Display.SUPPLY_NAMES.has(id)):
		id = "unknown"
	if not _cache.has(id):
		_cache[id] = new()._build(id)
	return _cache[id]

func _build(id: String) -> ArrayMesh:
	_cube.size = Vector3.ONE
	_drum.radial_segments = 10
	_drum.rings = 0
	_drum.height = 1.0
	_drum.top_radius = 0.5
	_drum.bottom_radius = 0.5
	if Icons.BLOCKS.has(id):
		_block(id)
	elif Icons.ROAD_DEPTH.has(id):
		_block("exa:gravel", Vector3(1,0.5,Icons.ROAD_DEPTH[id]))
	elif id == "exa:craft/cloth":
		_cloth()
	elif id == "exa:craft/scrap":
		_scrap()
	elif id == "exa:vehicle/frame":
		_frame()
		_tilt(0.62)
	elif id == "exa:vehicle/axle":
		_axle()
	elif id == "exa:vehicle/seat":
		_seat()
	elif id == "exa:vehicle/engine":
		_engine()
	elif id == "exa:vehicle/cargo_box":
		_cargo_box()
		_tilt(0.22)
	elif id == "exa:craft/stone_knife":
		_knife()
	elif id == "exa:craft/stone_hammer":
		_hammer()
	elif Icons.FURNITURE.has(id):
		var layer := 0.0
		for r in Icons.FURNITURE[id]:
			_box(Vector3(r[0]+r[2]*0.5,-r[1]-r[3]*0.5,layer),Vector3(r[2],r[3],9),r[4])
			layer += 0.2
	elif id == "exa:bandage":
		_box(Vector3.ZERO,Vector3(30,20,14),Color.IVORY)
		_box(Vector3.ZERO,Vector3(9,21,15),MARINE)
		for y in [-6,0,6]:
			_box(Vector3(10,y,7),Vector3(9,1,1),Color("c8baa1"))
	elif id == "exa:ration":
		_box(Vector3.ZERO,Vector3(30,22,12),BRASS)
		_box(Vector3.ZERO,Vector3(12,23,13),MARINE)
		for y in [-5,0,5]:
			_box(Vector3(0,y,6.7),Vector3(7,2,1),Color.IVORY,Basis(Vector3.BACK,0.2))
	elif id == "exa:drinking_water":
		_tube(Vector3.ZERO,18,25,COOL)
		_tube(Vector3.ZERO,18.5,9,Color.IVORY)
		_tube(Vector3(0,14,0),14,3,STEEL)
		_tube(Vector3(0,18,0),10,5,MARINE)
	elif id == "exa:berries":
		for center: Vector3 in [Vector3(-6,0,-4),Vector3(6,0,-4),Vector3(0,-4,5)]:
			_tube(center,14,10,Color("922747"))
			_tube(center+Vector3.UP*6,10,3,Color("de5362"))
		for side in [-1,1]:
			_box(Vector3(5*side,10,0),Vector3(15,3,7),Color("77a442"),Basis(Vector3.BACK,side*0.48))
	elif id == "exa:crowbar":
		_crowbar()
	elif id in ["exa:supplies", "exa:field_supplies"]:
		_pack(id == "exa:field_supplies")
	elif id in EQUIPMENT:
		_device(id)
	else:
		_box(Vector3.ZERO, Vector3.ONE, DARK)
		_box(Vector3.ZERO, Vector3(1.03, 0.2, 1.03), BRASS)
		_box(Vector3.ZERO, Vector3(0.2, 1.03, 1.04), BRASS)
	var bounds := AABB(_vertices[0], Vector3.ZERO)
	for point in _vertices:
		bounds = bounds.expand(point)
	var origin := Vector3.ZERO if Display.TOOL_NAMES.has(id) else bounds.get_center()
	for i in _vertices.size():
		_vertices[i] = (_vertices[i] - origin) / bounds.get_longest_axis_size()
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = _vertices
	arrays[Mesh.ARRAY_NORMAL] = _normals
	arrays[Mesh.ARRAY_COLOR] = _colors
	arrays[Mesh.ARRAY_INDEX] = _indices
	var mesh := ArrayMesh.new()
	mesh.resource_name = id
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	var metal := id in EQUIPMENT or id in ["exa:crowbar", "exa:craft/scrap", "exa:vehicle/axle", "exa:vehicle/engine"]
	if not _paints.has(metal):
		var paint := StandardMaterial3D.new()
		paint.vertex_color_use_as_albedo = true
		paint.vertex_color_is_srgb = true
		paint.metallic = 0.46 if metal else 0.0
		paint.roughness = 0.36 if metal else 0.84
		_paints[metal] = paint
	mesh.surface_set_material(0, _paints[metal])
	return mesh

func _part(shape: PrimitiveMesh, pos: Vector3, size: Vector3, color: Color, axes: Basis) -> void:
	var arrays := shape.get_mesh_arrays()
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var normals: PackedVector3Array = arrays[Mesh.ARRAY_NORMAL]
	var start := _vertices.size()
	for i in points.size():
		_vertices.append(pos + axes * (points[i] * size))
		_normals.append(axes * (normals[i] / size).normalized())
		_colors.append(color)
	for index in arrays[Mesh.ARRAY_INDEX]:
		_indices.append(start + index)

func _box(pos: Vector3, size: Vector3, color: Color, axes := Basis.IDENTITY) -> void:
	_part(_cube, pos, size, color, axes)

func _tube(pos: Vector3, diameter: float, length: float, color: Color, axes := Basis.IDENTITY) -> void:
	_part(_drum, pos, Vector3(diameter, length, diameter), color, axes)

# Expose the crossbars and open rim above the supporting glove. Bake the
# angle before centering so the lowest edge still rests on the hand.
func _tilt(angle: float) -> void:
	var rotation := Basis(Vector3.RIGHT, angle)
	for i in _vertices.size():
		_vertices[i] = rotation * _vertices[i]
		_normals[i] = rotation * _normals[i]

func _frame() -> void:
	for z in [-9, 9]:
		_box(Vector3(0,0,z), Vector3(34,4,3), DARK)
		_box(Vector3(0,2,z), Vector3(34,1,4), STEEL)
		for x in [-12, 12]:
			_box(Vector3(x,0,z), Vector3(5,5.5,4.5), STEEL.darkened(0.2))
			_tube(Vector3(x,0,z), 2, 5, BRASS, Z_AXIS)
	for x in [-12, 0, 12]:
		_box(Vector3(x,0,0), Vector3(4,3,16), OAK)
		_box(Vector3(x-1.5,1.5,0), Vector3(1,0.3,13), WORN_EDGE)

func _axle() -> void:
	_tube(Vector3.ZERO, 3, 29, STEEL, X_AXIS)
	_tube(Vector3.ZERO, 8, 6, DARK, X_AXIS)
	_tube(Vector3.ZERO, 8.5, 2, BRASS, X_AXIS)
	for side in [-1, 1]:
		_tube(Vector3(side*12,0,0), 16, 5, DARK, X_AXIS)
		_tube(Vector3(side*12,0,0), 12, 5.6, STEEL, X_AXIS)
		_tube(Vector3(side*12,0,0), 7, 6, OAK, X_AXIS)
		_tube(Vector3(side*12,0,0), 4, 8, BRASS, X_AXIS)

func _seat() -> void:
	for x in [-7, 7]:
		_box(Vector3(x,-3,0), Vector3(3,2,19), STEEL)
		_box(Vector3(x,-1,0), Vector3(2,3,14), DARK)
		_box(Vector3(x,10,-10), Vector3(2,23,2), STEEL, Basis(Vector3.RIGHT,-0.18))
	_box(Vector3(0,1,0), Vector3(20,4,19), OAK.darkened(0.2))
	for x in [-6, 0, 6]:
		_box(Vector3(x,3,1), Vector3(5.6,1.5,18), OAK)
		_box(Vector3(x,10,-7), Vector3(5.6,16,4), OAK, Basis(Vector3.RIGHT,-0.18))
	_box(Vector3(0,21,-11), Vector3(17,5,6), WORN_EDGE)
	_tube(Vector3(0,2,-7), 5, 21, STEEL, X_AXIS)
	_tube(Vector3(0,2,-7), 2.5, 22, DARK, X_AXIS)

func _engine() -> void:
	_box(Vector3(0,-6,0), Vector3(26,12,15), Color("966041"))
	_box(Vector3(0,0,0), Vector3(28,3,17), BRASS)
	_box(Vector3(-3,4,0), Vector3(21,6,14), DARK)
	for x in [-10,-3,4]:
		_box(Vector3(x,8,0), Vector3(5,7,12), STEEL)
		_box(Vector3(x,12,0), Vector3(6,1.5,13), STEEL.lightened(0.25))
	_tube(Vector3(11,7,-3), 4, 14, STEEL)
	_tube(Vector3(11,14,-3), 5, 2, DARK)
	for y in [-8,-4]:
		_tube(Vector3(-7,y,8), 1.8, 10, STEEL, X_AXIS)
	_tube(Vector3(7,-6,9), 15, 4, STEEL, Z_AXIS)
	_tube(Vector3(7,-6,11), 11, 1, DARK, Z_AXIS)
	_tube(Vector3(7,-6,12), 5, 3, BRASS, Z_AXIS)

func _cargo_box() -> void:
	_box(Vector3(0,-8,0), Vector3(32,2,20), OAK.darkened(0.35))
	for side in [-1, 1]:
		for y in [-5, 0, 5]:
			var wood := OAK if y != 0 else OAK.darkened(0.14)
			_box(Vector3(0,y,side*9), Vector3(32,4.6,2), wood)
			_box(Vector3(side*15,y,0), Vector3(2,4.6,16), wood)
		_box(Vector3(0,7.5,side*9), Vector3(32,1,2.2), WORN_EDGE)
		_box(Vector3(0,0,side*10.5), Vector3(24,2.5,1.5), WORN_EDGE, Basis(Vector3.BACK,0.52))
		for x in [-14,14]:
			_box(Vector3(x,0,side*9), Vector3(3,17,4), STEEL)
			_tube(Vector3(x,5,side*11), 1.6, 1, DARK, Z_AXIS)

func _cloth() -> void:
	# Alternating rounded folds with a woven stripe and a stitched selvedge.
	for i in 3:
		var y := i * 4
		var tint := Color("97b7c8").darkened(0.12 * (2-i))
		_box(Vector3(0,y,0),Vector3(26,3.8,17),tint)
		_tube(Vector3(13 if i % 2 else -13,y,0),4,17,tint,Z_AXIS)
		_box(Vector3(0,y-1.4,8.5),Vector3(26,0.75,0.25),Color("415c71"))
	_box(Vector3(-7,8,0),Vector3(3,4,17.3),Color("476b83"))
	for x in range(-4,13,3):
		_box(Vector3(x,8.5,8.5),Vector3(1.7,0.6,0.4),Color("e4dbc0"))

func _scrap() -> void:
	var rust := Color("bc623b")
	_box(Vector3.ZERO,Vector3(26,2,14),rust,Basis(Vector3.UP,0.19))
	_box(Vector3(-9,6,0),Vector3(14,2,11),STEEL,Basis(Vector3.BACK,0.83))
	_box(Vector3(-1,6,0),Vector3(13,2,11),Color("697f89"),Basis(Vector3.BACK,-1.04))
	var tilt := Basis(Vector3.BACK,0.48)
	_box(Vector3(8,4,0),Vector3(16,2,11),STEEL,tilt)
	_box(Vector3(8,4,5.5),Vector3(16,1,0.3),Color("e0e6dd"),tilt)
	_tube(Vector3(12,6.9,1),4,0.6,rust,tilt)
	_tube(Vector3(12,7.3,1),2.5,1.2,DARK,tilt)

# The points follow the outward normal. Godot draws clockwise faces.
func _facet(a: Vector3, b: Vector3, c: Vector3, tint: Color) -> void:
	var normal := (b-a).cross(c-a).normalized()
	var start := _vertices.size()
	for point: Vector3 in [a,c,b]:
		_vertices.append(point)
		_normals.append(normal)
		_colors.append(tint)
		_indices.append(start)
		start += 1

func _knife() -> void:
	_tube(Vector3(0,2,0),4.6,26,Color("995831"))
	_tube(Vector3(0,-10,0),4.9,2,Color("71442a"))
	# The chipped edge closes around two raised faces of the flint.
	var edge := [Vector3(-2,13,0),Vector3(3,14,0),Vector3(5,19,0),Vector3(4,24,0),
		Vector3(4.4,25,0),Vector3(1,34,0),Vector3(-3,27,0),Vector3(-4,19,0)]
	for side: int in [-1,1]:
		var ridge := Vector3(-1,21,2.2*side)
		for i in edge.size():
			var a: Vector3 = edge[i]
			var b: Vector3 = edge[(i+1)%edge.size()]
			var tint := Color("9ba7b1") if i in [1,2,4] else Color("495361")
			_facet(ridge,a if side > 0 else b,b if side > 0 else a,tint)
	for i in 3:
		_tube(Vector3(0,13+i*1.2,0),6+i*0.5,1.3,Color("c89759") if i%2 else Color("98663c"),Basis(Vector3.BACK,0.12))

func _hammer() -> void:
	_tube(Vector3(0,12,0),4.4,46,Color("97582e"))
	_tube(Vector3(0,-10,0),5,2.4,Color("73442a"))
	var center := Vector3(0,30,0)
	var rim := [Vector3(0,5,-3),Vector3(0,5,3),Vector3(0,2,5.7),Vector3(0,-3,5),
		Vector3(0,-5.7,2),Vector3(0,-5,-3),Vector3(0,-2,-5.6),Vector3(0,3,-5)]
	# Uneven, chipped striking faces and a broad waist under the lashings.
	for side: int in [-1,1]:
		var end := center + Vector3.RIGHT * (12 * side)
		for i in rim.size():
			var a: Vector3 = rim[i]
			var b: Vector3 = rim[(i+side)%rim.size()]
			var outer_a := end + a * (0.68 if i == 2 else 0.82)
			var outer_b := end + b * (0.68 if (i+side)%rim.size() == 2 else 0.82)
			_facet(center+a,center+b,outer_a,Color("515969"))
			_facet(outer_a,center+b,outer_b,Color("606977") if i%2 else Color("434954"))
			_facet(end,outer_a,outer_b,Color("77818c"))
		_tube(Vector3(side*2.8,30,0),12.3,1.8,Color("bd8a51"),Basis(Vector3.BACK,side*0.18)*X_AXIS)
	for y in [21,23,25]:
		_tube(Vector3(0,y,0),5.3,1.7,Color("bd8e54"))

func _crowbar() -> void:
	_tube(Vector3(0, 25, 0), 5, 82, RED)
	_tube(Vector3.ZERO, 5.7, 22, Color("392c25"))
	for y in [-10, -6, -2, 2, 6, 10]:
		_tube(Vector3(0, y, 0), 6, 1, DARK)
	_tube(Vector3(0, 12, 0), 5.4, 1.8, HOT)
	_box(Vector3(0, -19, 0), Vector3(5, 7, 4), STEEL)
	_box(Vector3(0, -24, -1), Vector3(6, 5, 2), STEEL, Basis(Vector3.RIGHT, 0.35))
	# Swept elbow and two bare steel claws. The origin stays inside the grip.
	var path := [Vector3(0, 65, 0), Vector3(0, 70, -3), Vector3(0, 71, -9), Vector3(0, 67, -14)]
	for i in range(1, path.size()):
		var segment: Vector3 = path[i] - path[i - 1]
		_tube((path[i] + path[i - 1]) * 0.5, 5, segment.length() + 2, RED if i < 3 else STEEL, Basis(Vector3.RIGHT, atan2(segment.z, segment.y)))
	for x in [-1.8, 1.8]:
		_box(Vector3(x, 64, -15), Vector3(2.5, 8, 2.4), STEEL, Basis(Vector3.RIGHT, 0.32))

func _pack(field: bool) -> void:
	var fabric := Color("638275") if field else Color("b78550")
	_box(Vector3.ZERO, Vector3(30, 18, 14), fabric.darkened(0.21))
	_box(Vector3(0, 6, 0), Vector3(31, 8, 15), fabric)
	_box(Vector3(0, 13, 0), Vector3(12, 2, 3), DARK)
	for side in [-1, 1]:
		_box(Vector3(side * 5, 11, 0), Vector3(2, 4, 3), DARK)
		_box(Vector3(side * 10, 0, 0), Vector3(3, 21, 16), Color("48352a"))
		_box(Vector3(side * 10, 1, 8), Vector3(4, 4, 1), BRASS)
	_box(Vector3(0, 0, 7.6), Vector3(10, 3, 1), Color.IVORY)
	if field:
		_box(Vector3(0, 0, 7.6), Vector3(3, 10, 1.1), Color.IVORY)

# Eight by eight flat-colour texels per face. Keep grain and grass vertical
# on all four sides, and cut across the rings on both ends of a log.
func _block(id: String, size := Vector3.ONE) -> void:
	for normal: Vector3 in [Vector3.UP, Vector3.DOWN, Vector3.RIGHT, Vector3.LEFT, Vector3.FORWARD, Vector3.BACK]:
		var up := Vector3.UP if normal.y == 0 else Vector3.BACK
		var right := up.cross(normal)
		for y in 8:
			for x in 8:
				var tint := _texel(id, x, y, normal.y)
				var start := _vertices.size()
				var corner := normal * 0.5 + (right * (x - 4) + up * (y - 4)) / 8
				for offset: Vector3 in [Vector3.ZERO, up, up + right, right]:
					_vertices.append((corner + offset / 8) * size)
					_normals.append(normal)
					_colors.append(tint)
				for index in [0, 1, 2, 0, 2, 3]:
					_indices.append(start + index)

func _texel(id: String, x: int, y: int, vertical: float) -> Color:
	var base: Color = Icons.BLOCKS[id]
	var noise := (x * 37 + y * 13 + x * y * 7 + y * y * 3) % 23
	if id.ends_with("wood"):
		if vertical != 0:
			var ring := maxi(absi(2*x - 7), absi(2*y - 7))
			base = Color("e3ba7f") if ring % 4 == 1 else Color("b08352")
		elif id == "exa:birch_wood":
			if noise < 4: base = DARK
		elif (x + int(noise == 0)) % 3 == 1:
			base = base.darkened(0.24)
	elif id in ["exa:grass", "exa:moss_stone"]:
		if vertical > 0 or (vertical == 0 and y >= 6 + x % 2):
			base = Color("8ab95a") if id == "exa:grass" else Color("809555")
	elif Icons.ORES.has(id) and (noise < 4 or (x == 3 and y in [2, 3])):
		base = Icons.ORES[id]
	elif id in ["exa:plank", "exa:chest", "exa:clay", "exa:sandstone"]:
		if y in [2, 5]: base = base.darkened(0.32)
		if id == "exa:chest":
			if x in [1, 6] or y == 5: base = DARK
			if x in [3, 4] and y in [4, 5]: base = BRASS
	elif id == "exa:ice" and (x - y) in [-3, 2]:
		base = Color("dbf7ff")
	var contrast := 0.36 if id.ends_with("leaves") or id == "exa:gravel" else 0.16
	return base.lerp(Color.WHITE if noise > 11 else Color.BLACK, contrast * absf(noise - 11) / 11.0)

func _generator() -> void:
	var orange := Color("ec762a")
	_box(Vector3(0,-9,0), Vector3(34,3,19), DARK)
	_box(Vector3(0,0,0), Vector3(28,16,15), orange)
	# Raised fuel tank, filler neck, and protective rails at each end.
	_box(Vector3(-3,9,0), Vector3(22,4,13), HOT)
	_tube(Vector3(-9,12,0), 6, 2, DARK)
	for x in [-15,15]:
		for z in [-7,7]:
			_box(Vector3(x,0,z), Vector3(2,18,2), DARK)
		_box(Vector3(x,10,0), Vector3(2,2,16), STEEL)
	_box(Vector3(-5,0,7.7), Vector3(14,12,1), Color("202830"))
	for y in [-4,-1,2,5]:
		_box(Vector3(-5,y,8.5), Vector3(12,1,1), STEEL)
	_box(Vector3(8,0,7.7), Vector3(9,12,1), DARK)
	_tube(Vector3(8,2,8.5), 6, 1.5, BRASS, Z_AXIS)
	_tube(Vector3(8,2,9.4), 3.4, 0.6, Color("202830"), Z_AXIS)
	_box(Vector3(8,-3,8.5), Vector3(4,2,1), RED)

func _cable() -> void:
	var jacket := Color("303944")
	var coil := TorusMesh.new()
	coil.rings = 16
	coil.ring_segments = 6
	coil.outer_radius = 12
	coil.inner_radius = 7
	for z in [-4,0,4]:
		_part(coil, Vector3(0,0,z), Vector3.ONE, jacket, Z_AXIS)
	for side in [-1,1]:
		_box(Vector3(9.5*side,0,0), Vector3(6,3,13), HOT)
		# Tangential tails leave opposite faces of the coil.
		_tube(Vector3(6*side,9.5*side,4*side), 4.8, 12, jacket, X_AXIS)
		_tube(Vector3(15*side,9.5*side,4*side), 2.9, 6, Color("ef9258"), X_AXIS)

func _intake() -> void:
	var blue := Color("227dc5")
	_tube(Vector3(0,5,0), 19, 10, blue)
	_tube(Vector3(0,11,0), 15, 3, COOL)
	_tube(Vector3(9,6,0), 7, 12, STEEL, X_AXIS)
	_tube(Vector3(15,6,0), 10, 2, DARK, X_AXIS)
	_tube(Vector3(15.9,6,0), 6, 1, Color("172538"), X_AXIS)
	# Slotted strainer and circumferential reinforcing bands.
	_tube(Vector3(0,-7,0), 14, 14, Color("172538"))
	for i in 12:
		var turn := Basis(Vector3.UP, TAU*i/12.0)
		_box(turn * Vector3(0,-7,7.6), Vector3(1.5,14,1.6), STEEL, turn)
	for y in [0,-7,-14]:
		_tube(Vector3(0,y,0), 18, 2, blue if y != -7 else COOL)
	for x in [-5,5]:
		_box(Vector3(x,14,0), Vector3(2,5,3), DARK)
	_box(Vector3(0,17,0), Vector3(12,2,3), DARK)

func _purifier() -> void:
	var blue := Color("246eb7")
	var enamel := Color("e9f2f2")
	_box(Vector3(0,10,0), Vector3(26,6,10), enamel)
	_tube(Vector3(0,10,0), 4, 34, BRASS, X_AXIS)
	for x in [-7,7]:
		_tube(Vector3(x,-3,0), 11, 20, enamel)
		_tube(Vector3(x,6,0), 13, 4, blue)
		_tube(Vector3(x,-12,0), 11.5, 2, COOL)
		_tube(Vector3(x,-14,0), 8, 2, STEEL)
		_box(Vector3(x,-3,5.4), Vector3(4,9,0.8), COOL if x < 0 else MARINE)
	_tube(Vector3(0,11,5), 7, 3, DARK, Z_AXIS)
	_tube(Vector3(0,11,6.6), 5, 0.6, Color.IVORY, Z_AXIS)
	_box(Vector3(0.5,11.5,7), Vector3(0.75,2.8,0.5), RED, Basis(Vector3.BACK,-0.65))

func _device(id: String) -> void:
	match id:
		"exa:utility/generator":
			_generator()
		"exa:utility/cable":
			_cable()
		"exa:utility/intake":
			_intake()
		"exa:utility/purifier":
			_purifier()
		"exa:pipe_rack":
			for x in [-10, 10]:
				_box(Vector3(x, 0, 0), Vector3(3, 17, 4), STEEL)
				_box(Vector3(x, -9, 0), Vector3(7, 2, 9), DARK)
				_box(Vector3(x * 0.4, 10, 0), Vector3(2, 5, 4), DARK)
			_box(Vector3(0, 7, 0), Vector3(28, 3, 5), BRASS)
		"exa:column", "exa:reflux_column":
			_tube(Vector3.ZERO, 10, 34, STEEL)
			_tube(Vector3(0, -17, 0), 14, 3, DARK)
			for y in [-10, 0, 10]:
				_tube(Vector3(0, y, 0), 11, 1.6, BRASS)
			if id == "exa:reflux_column":
				_tube(Vector3(10, 10, 0), 3, 16, MARINE)
				for y in [3, 17]:
					_tube(Vector3(6, y, 0), 3, 10, MARINE, X_AXIS)
		"exa:tank", "exa:vessel":
			_tube(Vector3.ZERO, 20, 22, STEEL)
			if id == "exa:tank":
				_tube(Vector3(0, 11, 0), 22, 2, DARK)
				_box(Vector3(0, 0, 10), Vector3(4, 16, 2), DARK)
				_box(Vector3(0, -3, 11), Vector3(2, 9, 1), MARINE)
				_tube(Vector3(12, -7, 0), 4, 8, STEEL, X_AXIS)
			else:
				for side in [-1, 1]:
					_tube(Vector3(0, side * 12, 0), 16, 3, STEEL)
					_tube(Vector3(0, side * 14, 0), 10, 2, STEEL)
				_tube(Vector3.ZERO, 21, 2, BRASS)
				_tube(Vector3(0, 5, 10), 6, 3, DARK, Z_AXIS)
				_tube(Vector3(0, 5, 12), 4, 1.2, Color.IVORY, Z_AXIS)
		"exa:heat_exchanger":
			_box(Vector3.ZERO, Vector3(19, 14, 10), DARK)
			for x in [-9, -6, -3, 0, 3, 6, 9]:
				_box(Vector3(x, 0, 0), Vector3(2, 16, 12), STEEL)
			for y in [-4, 4]:
				_tube(Vector3(0, y, 6), 3, 30, COOL if y < 0 else HOT, X_AXIS)
		"exa:reboiler", "exa:condenser":
			var tint := HOT if id == "exa:reboiler" else COOL
			_tube(Vector3.ZERO, 13, 26, STEEL, X_AXIS)
			_tube(Vector3.ZERO, 5, 34, DARK, X_AXIS)
			for x in [-9, 9]:
				_tube(Vector3(x, 0, 0), 15, 2, tint, X_AXIS)
				_box(Vector3(x, -8, 0), Vector3(3, 6, 10), DARK)
			if id == "exa:reboiler":
				_tube(Vector3(3, 7, 0), 9, 8, BRASS)
				_tube(Vector3(3, 12, 0), 4, 4, STEEL)
			else:
				for x in [-6, 6]:
					_tube(Vector3(x, 7, 0), 3, 6, COOL)
		_:
			_tube(Vector3.ZERO, 7, 28, STEEL, X_AXIS)
			for x in [-12, 12]:
				_tube(Vector3(x, 0, 0), 11, 2, DARK, X_AXIS)
			match id:
				"exa:tee":
					_tube(Vector3(0, 7, 0), 7, 14, MARINE)
					_tube(Vector3(0, 13, 0), 11, 2, DARK)
				"exa:valve":
					_tube(Vector3.ZERO, 12, 9, BRASS, X_AXIS)
					_tube(Vector3(0, 8, 0), 3, 10, STEEL)
					_tube(Vector3(0, 13, 0), 16, 2, RED)
					_tube(Vector3(0, 14, 0), 6, 2, DARK)
				"exa:pump":
					_tube(Vector3.ZERO, 18, 15, MARINE, Z_AXIS)
					_tube(Vector3(0, 0, 8), 12, 2, DARK, Z_AXIS)
					_tube(Vector3(0, 0, 9), 5, 2, BRASS, Z_AXIS)
					_box(Vector3(0, -9, 0), Vector3(22, 3, 18), DARK)
