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

func _init() -> void:
	var library := Library.instantiate()
	_read_components(library,Transform3D.IDENTITY)
	library.free()
	steel = components.pipe_shaft.mesh.surface_get_material(0)
	graphite = components.plinth.mesh.surface_get_material(0)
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
	var result := ArrayMesh.new()
	for tool: SurfaceTool in surfaces.values():
		tool.commit(result)
	surfaces.clear()
	return result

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
