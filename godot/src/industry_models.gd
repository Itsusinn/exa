extends RefCounted
## Blender-authored components, assembled only when a device shape changes.
## Port positions, dimensions and collision envelopes come from the Rust bridge.
const Library = preload("res://assets/industry/chemical_equipment.glb")
const PumpDirection = preload("res://src/pump_direction.gd")
const SurfaceMaterials = preload("res://src/industry_materials.gd")
# Stable presentation IDs from godot-extension/src/equipment.rs, not protocol ordinals.
enum Kind {
	TANK = 0, PIPE = 1, PUMP = 2, VALVE = 3, VESSEL = 4, HEAT_EXCHANGER = 5,
	PIPE_RACK = 6, COLUMN = 7, REFLUX_COLUMN = 8, CONDENSER = 9, REBOILER = 10, TEE = 11,
	GENERATOR = 12, CABLE = 13, WATER_INTAKE = 14, WATER_PURIFIER = 15,
}
var components: Dictionary = {}
var surfaces: Dictionary = {}
var accents: Array[StandardMaterial3D] = []
var materials = SurfaceMaterials.new()
var v5_enabled := preload("res://src/app_config.gd").environment("V5") != "0"
var cylinders: Dictionary = {}
var block := BoxMesh.new()
var steel: Material
var graphite: Material
var porcelain: Material
var copper: StandardMaterial3D

func _init() -> void:
	var library := Library.instantiate()
	_read_components(library,Transform3D.IDENTITY)
	library.free()
	steel = components.pipe_shaft.mesh.surface_get_material(0)
	graphite = components.plinth.mesh.surface_get_material(0)
	var gauge: Mesh = components.gauge.mesh
	for i in gauge.get_surface_count():
		var finish := gauge.surface_get_material(i)
		if finish.resource_name.replace(" ","_") == "Gauge_porcelain": porcelain = finish
	for colour in [Color(0.68,0.245,0.055),Color(0.045,0.29,0.57),Color(0.7,0.49,0.13),Color(0.055,0.23,0.24)]:
		var material := StandardMaterial3D.new()
		material.resource_name = ["Warm_process","Cool_process","Safety_brass","Marine_enamel"][accents.size()]
		# Blender/glTF base colors are linear; Godot's color property is sRGB.
		material.albedo_color = colour.linear_to_srgb()
		var brass := accents.size() == 2
		material.metallic = 1.0 if brass else 0.0
		material.roughness = 0.30 if brass else 0.38
		material.clearcoat_enabled = not brass
		material.clearcoat = 0.28
		material.clearcoat_roughness = 0.24
		accents.append(material)
	copper = accents[2].duplicate()
	copper.albedo_color = Color("e18c54")

func set_surface_detail(enabled: bool) -> void:
	materials.set_surface_detail(enabled)

func _read_components(node: Node, parent_transform: Transform3D) -> void:
	var transform := parent_transform
	if node is Node3D: transform *= node.transform
	if node is MeshInstance3D:
		components[str(node.name)] = {"mesh":node.mesh,"transform":transform}
	for child in node.get_children(): _read_components(child,transform)

func _part(name: String, position := Vector3.ZERO, scale := Vector3.ONE, basis := Basis.IDENTITY, material: Material = null) -> void:
	assert(components.has(name),"Missing Blender component: "+name)
	var source: Dictionary = components[name]
	var mesh: Mesh = source.mesh
	var transform: Transform3D = Transform3D(basis.scaled_local(scale),position)*source.transform
	_append(mesh,transform,material)

func _append(mesh: Mesh, transform: Transform3D, material: Material) -> void:
	for index in range(mesh.get_surface_count()):
		var paint: Material = materials.resolve(material if material != null else mesh.surface_get_material(index))
		if not surfaces.has(paint):
			var tool := SurfaceTool.new()
			tool.begin(Mesh.PRIMITIVE_TRIANGLES)
			tool.set_material(paint)
			surfaces[paint] = tool
		surfaces[paint].append_from(mesh,index,transform)

# Unit primitives share the Blender batches. Only shape_mesh cache misses build them.
func _disc(at: Vector3, axis: Vector3, radius: float, depth: float, sides: int, paint: Material) -> void:
	if not cylinders.has(sides):
		var cylinder := CylinderMesh.new()
		cylinder.radial_segments = sides
		cylinder.rings = 0
		cylinder.height = 1.0
		cylinder.top_radius = 1.0
		cylinder.bottom_radius = 1.0
		cylinders[sides] = cylinder
	var frame := _along(axis)
	var basis := Basis(frame.z * radius,axis * depth,frame.y * radius)
	_append(cylinders[sides],Transform3D(basis,at),paint)

func _box(at: Vector3, size: Vector3, paint: Material, basis := Basis.IDENTITY) -> void:
	_append(block,Transform3D(basis.scaled_local(size),at),paint)

func _along(direction: Vector3) -> Basis:
	var reference := Vector3.UP if absf(direction.y) < 0.9 else Vector3.BACK
	var radial := reference - direction*reference.dot(direction)
	radial = radial.normalized()
	return Basis(direction,radial,direction.cross(radial))

func build(layout: Dictionary) -> ArrayMesh:
	surfaces.clear()
	if layout.is_empty(): return ArrayMesh.new()
	var kind: int = layout.kind
	var axis: int = layout.axis
	var tank: bool = layout.tank
	var column := kind in [Kind.COLUMN,Kind.REFLUX_COLUMN]
	var joint := kind in [Kind.PIPE,Kind.TEE]
	if tank or column:
		_vessel(layout)
	elif kind in [Kind.PUMP,Kind.VALVE]:
		var basis := PumpDirection.direction_basis(axis,false)
		_part("pump" if kind == Kind.PUMP else "valve",Vector3.ONE*0.5-basis*(Vector3.ONE*0.5),Vector3.ONE,basis)
	elif kind == Kind.HEAT_EXCHANGER:
		_part("heat_exchanger")
	elif kind == Kind.PIPE_RACK:
		var basis := Basis(Vector3.UP,PI*0.5) if axis == 2 else Basis.IDENTITY
		_part("pipe_rack",Vector3.ONE*0.5-basis*(Vector3.ONE*0.5),Vector3.ONE,basis)
		if v5_enabled:
			for side in [-0.4,0.4]:
				var foot := Vector3.ONE*0.5+basis*Vector3(side,-0.475,0)
				_box(foot,Vector3(0.099,0.046,0.198),steel,basis)
	elif kind in [Kind.CONDENSER,Kind.REBOILER]:
		_part("condenser" if kind == Kind.CONDENSER else "reboiler")
		_part("gauge",Vector3(1.5,1.25,0.87))
	elif joint:
		_part("pipe_joint",Vector3.ONE*0.5)
	elif kind == Kind.GENERATOR:
		_generator()
	elif kind == Kind.CABLE:
		_junction()
	elif kind == Kind.WATER_INTAKE:
		_intake()
	elif kind == Kind.WATER_PURIFIER:
		_purifier()
	if v5_enabled:
		_service_details(kind)
	for port in layout.ports:
		var direction := -Vector3(port.normal)
		var basis := _along(direction)
		var length := 0.5 if joint else 0.3
		if tank or column: length = layout.nozzle_length
		var position: Vector3 = port.position
		_part("pipe_shaft",position,Vector3(length,1,1),basis)
		_part("port_flange",position,Vector3.ONE,basis)
		if v5_enabled:
			# The imported flange already has eight hex heads. A narrow weld
			# and a socket shoulder sit behind them, clear of the circuit paint.
			_disc(position+direction*0.121,direction,0.096,0.012,20,graphite)
			if joint:
				_disc(position+direction*0.354,direction,0.102,0.052,16,steel)
				_disc(position+direction*0.387,direction,0.097,0.014,16,graphite)
			elif kind in [Kind.PUMP,Kind.VALVE]:
				# Spanner flats between the painted neck and the rotating body.
				_disc(position+direction*0.164,direction,0.116,0.053,6,steel)
		if not joint and kind != Kind.PIPE_RACK:
			var colour := 1 if port.circuit == 1 else 0
			if tank: colour = 3
			if column: colour = [2,3,0,1,0][port.id]
			if kind in [Kind.CONDENSER,Kind.REBOILER]: colour = (1 if kind == Kind.CONDENSER else 0) if port.circuit == 1 else 3
			_part("pipe_shaft",position+direction*0.05,Vector3(0.065,1.12,1.12),basis,accents[colour])
	return _commit()

func _commit() -> ArrayMesh:
	var result := ArrayMesh.new()
	for tool: SurfaceTool in surfaces.values():
		tool.commit(result)
	surfaces.clear()
	return result

# Separate decorative mesh. Rust assigns a single owner to each visible span.
# Sleeves end inside the neighboring bodies, never at or across their centers.
const WIRE_DIRECTIONS := [Vector3.LEFT, Vector3.RIGHT, Vector3.DOWN, Vector3.UP, Vector3.FORWARD, Vector3.BACK]

func wire_mesh(faces: int, clearance := 0) -> ArrayMesh:
	surfaces.clear()
	for i in 6:
		if not (faces & (1 << i)): continue
		var axis: Vector3 = WIRE_DIRECTIONS[i]
		if clearance & (1 << i):
			_instrument_lead(axis)
			continue
		var middle := Vector3.ONE * 0.5 + axis * 0.5
		_disc(middle,axis,0.043,0.76,12,graphite)
		for side in [-1,1]:
			_disc(middle+axis*(0.217*side),axis,0.059,0.09,12,graphite)
			_disc(middle+axis*(0.184*side),axis,0.061,0.018,12,copper)
	return _commit()

func _instrument_lead(axis: Vector3) -> void:
	# Leave the junction on center, then drop below the 22 cm pump display.
	var center := Vector3.ONE*0.5
	var start := center+axis*0.29
	var elbow := center+axis*0.51+Vector3.DOWN*0.19
	var slope := (elbow-start).normalized()
	_disc(center+axis*0.257,axis,0.059,0.106,12,graphite)
	_disc(center+axis*0.27,axis,0.061,0.018,12,copper)
	_disc((start+elbow)*0.5,slope,0.043,elbow.distance_to(start)+0.036,12,graphite)
	_disc(elbow+axis*0.163,axis,0.043,0.374,12,graphite)
	_disc(elbow+axis*0.18,axis,0.052,0.066,12,graphite)
	_disc(elbow+axis*0.16,axis,0.054,0.016,12,copper)

func _junction() -> void:
	var center := Vector3.ONE * 0.5
	_box(center,Vector3.ONE*0.35,graphite)
	for axis: Vector3 in WIRE_DIRECTIONS:
		_disc(center+axis*0.182,axis,0.15,0.034,8,steel)
		_disc(center+axis*0.207,axis,0.122,0.038,16,copper)
		_disc(center+axis*0.226,axis,0.082,0.024,16,graphite)
		if v5_enabled:
			_disc(center+axis*0.238,axis,0.045,0.003,12,copper)
			_disc(center+axis*0.202,axis,0.127,0.009,8,graphite)

func _generator() -> void:
	_box(Vector3(0.5,0.077,0.5),Vector3(0.87,0.144,0.79),graphite)
	_box(Vector3(0.5,0.388,0.5),Vector3(0.738,0.5,0.688),accents[0])
	_box(Vector3(0.5,0.652,0.5),Vector3(0.692,0.05,0.64),accents[0])
	for x in [0.102,0.898]:
		for z in [0.15,0.85]:
			_disc(Vector3(x,0.404,z),Vector3.UP,0.033,0.576,12,steel)
			if v5_enabled: _disc(Vector3(x,0.163,z),Vector3.UP,0.041,0.065,8,graphite)
		_disc(Vector3(x,0.683,0.5),Vector3.BACK,0.033,0.758,12,steel)
		_disc(Vector3(x,0.683,0.5),Vector3.BACK,0.036,0.31,12,graphite)
	_disc(Vector3(0.3,0.692,0.34),Vector3.UP,0.097,0.045,12,graphite)
	_disc(Vector3(0.76,0.788,0.28),Vector3.UP,0.059,0.232,16,steel)
	_disc(Vector3(0.76,0.93,0.28),Vector3.UP,0.094,0.082,16,graphite)
	for sign_z in [-1,1]:
		var outward := Vector3.BACK * float(sign_z)
		var panel := Vector3(0.5,0.4,0.5)+outward*0.353
		_box(panel,Vector3(0.65,0.36,0.026),graphite)
		for i in 5:
			_box(panel+Vector3(-0.119,0.056*(i-2),0)+outward*0.022,Vector3(0.339,0.026,0.036),steel,Basis(Vector3.RIGHT,0.3*sign_z))
		var socket := panel+Vector3(0.19,0.043,0)+outward*0.018
		_disc(socket,outward,0.083,0.031,8,copper)
		_disc(socket+outward*0.016,outward,0.059,0.012,12,graphite)
		_box(panel+Vector3(0.19,-0.096,0)+outward*0.021,Vector3(0.128,0.044,0.023),accents[0])
		if v5_enabled:
			for dx in [-0.024,0.024]:
				_disc(socket+Vector3.RIGHT*dx+outward*0.023,outward,0.009,0.006,8,copper)
			for x in [0.194,0.806]:
				for y in [0.242,0.558]:
					_disc(Vector3(x,y,0.5)+outward*0.368,outward,0.011,0.008,6,steel)

func _intake() -> void:
	var center := Vector3(0.5,0,0.49)
	_box(Vector3(0.5,0.053,0.5),Vector3(0.786,0.098,0.78),graphite)
	_disc(center+Vector3.UP*0.144,Vector3.UP,0.343,0.104,24,accents[1])
	_disc(center+Vector3.UP*0.305,Vector3.UP,0.228,0.226,20,graphite)
	for i in 16:
		var frame := Basis(Vector3.UP,TAU*i/16.0)
		_box(center+frame.z*0.282+Vector3.UP*0.309,Vector3(0.042,0.228,0.049),steel,frame)
	_disc(center+Vector3.UP*0.422,Vector3.UP,0.316,0.052,24,steel)
	_disc(center+Vector3.UP*0.565,Vector3.UP,0.322,0.246,32,accents[1])
	_disc(center+Vector3.UP*0.711,Vector3.UP,0.264,0.06,24,accents[1])
	for x in [0.351,0.649]:
		_box(Vector3(x,0.785,0.49),Vector3(0.041,0.114,0.047),steel)
	_box(Vector3(0.5,0.831,0.49),Vector3(0.339,0.054,0.047),graphite)
	_disc(Vector3(0.801,0.562,0.49),Vector3.RIGHT,0.116,0.093,16,steel)
	_disc(Vector3(0.844,0.562,0.49),Vector3.RIGHT,0.081,0.012,16,graphite)
	if v5_enabled:
		_disc(center+Vector3.UP*0.303,Vector3.UP,0.314,0.028,24,accents[1])
		_bolts(center+Vector3.UP*0.69,Vector3.UP,0.292,8,0.015)

func _purifier() -> void:
	_box(Vector3(0.5,0.461,0.308),Vector3(0.788,0.894,0.36),accents[3])
	_box(Vector3(0.5,0.486,0.512),Vector3(0.082,0.702,0.096),graphite)
	_disc(Vector3(0.5,0.5,0.596),Vector3.BACK,0.061,0.132,12,graphite)
	_box(Vector3(0.5,0.776,0.568),Vector3(0.742,0.152,0.274),porcelain)
	for x in [0.308,0.692]:
		var axis := Vector3(x,0,0.672)
		_disc(axis+Vector3.UP*0.425,Vector3.UP,0.152,0.54,24,porcelain)
		_disc(axis+Vector3.UP*0.148,Vector3.UP,0.118,0.053,20,steel)
		_disc(axis+Vector3.UP*0.205,Vector3.UP,0.162,0.046,24,accents[1])
		_disc(axis+Vector3.UP*0.691,Vector3.UP,0.18,0.102,24,accents[1])
		_box(axis+Vector3(0,0.443,0.152),Vector3(0.078,0.212,0.012),accents[1 if x < 0.5 else 3])
		if v5_enabled:
			for i in 12:
				var frame := Basis(Vector3.UP,TAU*i/12)
				_box(axis+frame.z*0.18+Vector3.UP*0.69,Vector3(0.016,0.082,0.014),accents[1],frame)
	var dial := Vector3(0.5,0.746,0.787)
	_disc(dial,Vector3.BACK,0.109,0.168,24,graphite)
	_disc(dial+Vector3.BACK*0.084,Vector3.BACK,0.085,0.008,24,porcelain)
	_box(dial+Vector3(0.021,0.021,0.09),Vector3(0.012,0.091,0.004),accents[0],Basis(Vector3.BACK,-PI/4))
	if v5_enabled:
		for i in 9:
			var frame := Basis(Vector3.BACK,(i-4)*PI/6)
			_box(dial+Vector3.BACK*0.089+frame.y*0.071,Vector3(0.006,0.014,0.003),graphite,frame)

func _vessel(layout: Dictionary) -> void:
	var kind: int = layout.kind
	var diameter: float = layout.diameter
	var height: float = layout.height
	var centre := diameter*0.5
	var radius := centre-0.13
	var origin := Vector3(centre,0,centre)
	_part("plinth",origin+Vector3(0,0.015,0),Vector3(radius,0.14,radius))
	var top := height-0.17
	var head := 0.0 if kind == Kind.TANK else 0.28
	_part("open_shell",origin+Vector3(0,0.15,0),Vector3(radius,top-head-0.15,radius))
	if head > 0:
		_part("dished_head",origin+Vector3(0,top-head,0),Vector3(radius,head,radius))
	if kind == Kind.VESSEL:
		_part("plinth",origin+Vector3(0,height-0.20,0),Vector3(0.20,0.19,0.20))
	for y in [0.18,top-head-0.08]:
		_part("shell_band",origin+Vector3(0,y,0),Vector3(radius+0.02,0.065,radius+0.02))
	if kind in [Kind.COLUMN,Kind.REFLUX_COLUMN]:
		# Tray spacing is cosmetic; feed band follows the authoritative feed port.
		for y in range(1,int(height)-1):
			_part("shell_band",origin+Vector3(0,y+0.46,0),Vector3(radius+0.025,0.055,radius+0.025))
		var feed: Dictionary = layout.ports[0]
		_part("shell_band",origin+Vector3(0,feed.position.y-0.035,0),Vector3(radius+0.035,0.07,radius+0.035),Basis.IDENTITY,accents[2])
	# The access ladder is recessed into the visual shell to retain shared collision.
	for step in range(int(height)-1):
		_part("ladder_metre",Vector3(centre,0.20+step,centre-radius+0.015))
	_part("gauge",Vector3(centre+0.28,1.1,centre-radius+0.089),Vector3.ONE*0.75)
	if v5_enabled:
		_shell_details(origin,radius,top-head,kind)

func _shell_details(origin: Vector3, radius: float, shoulder: float, kind: int) -> void:
	var column := kind in [Kind.COLUMN,Kind.REFLUX_COLUMN]
	# Stagger vertical welds between rolled courses. Towers already have tray rings.
	var courses := ceili((shoulder-0.3)/2.0)
	var pitch := (shoulder-0.3)/courses
	for course in range(courses):
		var y := 0.15+course*pitch
		if course > 0 and not column:
			_part("shell_band",origin+Vector3.UP*y,Vector3(radius+0.008,0.018,radius+0.008))
		var frame := Basis(Vector3.UP,0.58 if course%2 == 0 else 1.02)
		_box(origin+frame.z*radius+Vector3.UP*(y+pitch*0.5),Vector3(0.022,pitch,0.019),graphite,frame)
	# Clamp shoes against the existing circular plinth, inside even the 2 m shell.
	for i in range(6):
		var frame := Basis(Vector3.UP,(i+0.5)*TAU/6)
		var base := origin+frame.z*(radius-0.028)
		_box(base+Vector3.UP*0.035,Vector3(0.19,0.066,0.1),steel,frame)
		_box(base+Vector3.UP*0.106,Vector3(0.065,0.088,0.096),steel,frame)
	# Inspection covers stay left of the ladder. The -Z right side is instrument space.
	var outward := Vector3(-1,0,-1).normalized()
	if column:
		# Two continuous stiffeners tie the rear edges of the tray rings together.
		for angle in [-0.33,0.33]:
			var frame := Basis(Vector3.UP,angle)
			var mid := origin+frame.z*(radius+0.012)+Vector3.UP*(shoulder+0.15)*0.5
			_box(mid,Vector3(0.055,shoulder-0.23,0.034),steel,frame)
	for level in range(1,int(shoulder) if column else 2,3):
		var face := origin+outward*radius+Vector3.UP*level
		_disc(face,outward,0.15,0.026,20,graphite)
		_disc(face+outward*0.013,outward,0.085,0.016,16,steel)
		_bolts(face+outward*0.015,outward,0.103,6,0.013)
	if kind == Kind.VESSEL:
		_bolts(origin+Vector3.UP*(shoulder+0.441),Vector3.UP,0.155,8,0.022)

func _bolts(at: Vector3, axis: Vector3, pitch_radius: float, count: int, radius: float) -> void:
	var frame := _along(axis)
	for i in range(count):
		var angle := TAU*i/count
		var offset := frame.y*cos(angle)+frame.z*sin(angle)
		_disc(at+offset*pitch_radius,axis,radius,0.01,6,accents[2])

func _service_details(kind: int) -> void:
	if kind == Kind.HEAT_EXCHANGER:
		# Sole plates below both compression frames, with exposed anchor heads.
		for x in [0.26,1.74]:
			for z in [0.36,2.64]:
				_box(Vector3(x,0.172,z),Vector3(0.118,0.042,0.29),steel)
				_disc(Vector3(x+(0.041 if x < 1 else -0.041),0.198,z),Vector3.UP,0.016,0.012,6,graphite)
	elif kind in [Kind.CONDENSER,Kind.REBOILER]:
		# Removable side covers between saddles, on the back opposite the gauge.
		var skin := 2.15 if kind == Kind.CONDENSER else 2.2
		var face := Vector3(1.5,1.0,skin)
		_disc(face,Vector3.BACK,0.235,0.105,24,graphite)
		_disc(face+Vector3.BACK*0.055,Vector3.BACK,0.165,0.032,20,steel)
		_bolts(face+Vector3.BACK*0.055,Vector3.BACK,0.2,8,0.023)
