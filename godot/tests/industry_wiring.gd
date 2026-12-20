extends SceneTree
## Display fixture only. Positions, revisions and preview validity are supplied
## here. Layouts and span ownership use the production Rust bridge. No world,
## inventory, power simulation, player input or placement command is involved.
const View = preload("res://src/industry_view.gd")
const Kind = View.Kind
const Models = preload("res://src/industry_models.gd")
const MID := Vector3i(-1,0,0)

class Host extends Node3D:
	var bridge := GameBridge.new()

var host := Host.new()
var view := View.new()
var camera := Camera3D.new()
var failed := false
var checks := 0
var revision := 0

func _initialize() -> void:
	call_deferred("run")

func check(ok: bool, description: String) -> void:
	checks += 1
	if ok: return
	failed = true
	push_error(description)

func device(id: int, kind: int, origin: Vector3i, axis := 0) -> Dictionary:
	var layout := host.bridge.equipment_model_layout({"kind":kind,"axis":axis})
	check(not layout.is_empty() and layout.kind == kind,"real bridge layout %d" % kind)
	layout.merge({"origin":origin,"id":id,"revision":1},true)
	return layout

func sync(devices: Array) -> void:
	revision += 1
	view._sync_equipment(host,devices,revision)
	check(view.nodes.size() == devices.size(),"current subscription only")
	for d in devices:
		var node: MeshInstance3D = view.nodes[d.id]
		check(node.position == Vector3(d.origin) and node.mesh.get_surface_count() > 0,"placed body %d" % d.id)

func faces(parent: MeshInstance3D) -> int:
	var wire := parent.get_node_or_null("CableSleeves") as MeshInstance3D
	if not wire: return 0
	check(wire.gi_mode == GeometryInstance3D.GI_MODE_DISABLED and wire.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF,"decorative only")
	check(wire.mesh.get_surface_count() == 2 and wire.transparency == parent.transparency,"batched insulation and copper")
	return wire.get_meta("shape").x

func verify_spans() -> void:
	# Span geometry has a separate budget and never enlarges device hitboxes.
	for i in 6:
		var axis: Vector3 = Models.WIRE_DIRECTIONS[i]
		var mesh := view.model_library.wire_mesh(1 << i)
		var near := INF
		var far := -INF
		var width := 0.0
		for surface in mesh.get_surface_count():
			var arrays := mesh.surface_get_arrays(surface)
			for vertex: Vector3 in arrays[Mesh.ARRAY_VERTEX]:
				var delta := vertex-Vector3.ONE*0.5
				near = minf(near,delta.dot(axis))
				far = maxf(far,delta.dot(axis))
				width = maxf(width,delta.cross(axis).length())
		check(near > 0.0 and near < 0.2 and far > 0.8 and far < 1.0 and width < 0.064,"thin connected axial span %d" % i)
	var center := Vector3i(-16,2,-17)
	var cable := device(1,Kind.CABLE,center)
	var devices := [cable]
	for i in 6:
		devices.append(device(i+2,Kind.GENERATOR,center+Vector3i(Models.WIRE_DIRECTIONS[i])))
	sync(devices)
	check(faces(view.nodes[1]) == 63,"all six orthogonal contacts across negative coordinates")
	for i in 6: check(faces(view.nodes[i+2]) == 0,"no endpoint owns a second span")
	devices = [cable,device(2,Kind.CABLE,center+Vector3i.UP),device(3,Kind.CABLE,center+Vector3i.UP+Vector3i.RIGHT),
		device(4,Kind.PIPE,center+Vector3i.LEFT),device(5,Kind.VALVE,center+Vector3i.BACK),
		device(6,Kind.WATER_INTAKE,center+Vector3i.DOWN*2)]
	sync(devices)
	check(faces(view.nodes[1]) == 8 and faces(view.nodes[2]) == 2 and faces(view.nodes[3]) == 0,"vertical elbow, no diagonal, gap, pipe or valve connections")
	devices[1] = device(2,Kind.PUMP,center+Vector3i.UP,1)
	sync(devices)
	check(faces(view.nodes[1]) == 8 and faces(view.nodes[2]) == 0 and faces(view.nodes[3]) == 1,"two separate cables touch a pump without bridging")
	devices[1] = device(2,Kind.VALVE,center+Vector3i.UP)
	sync(devices)
	check(faces(view.nodes[1]) == 0 and faces(view.nodes[3]) == 0,"replacement clears neighboring spans")
	for axis in [0,1,2]:
		var outward := Vector3i.FORWARD if axis == 0 else Vector3i.LEFT
		var mask := 32 if axis == 0 else 2
		sync([cable,device(2,Kind.PUMP,center-outward,axis)])
		var lead := view.nodes[1].get_node("CableSleeves") as MeshInstance3D
		check(lead.get_meta("shape") == Vector2i(mask,mask if view.v5 else 0),"only bend for an installed display")
		if view.v5:
			var panel := view.nodes[2].get_node("Instruments") as Node3D
			var high := -INF
			for surface in lead.mesh.get_surface_count():
				for point: Vector3 in lead.mesh.surface_get_arrays(surface)[Mesh.ARRAY_VERTEX]:
					var local := panel.to_local(lead.to_global(point))
					if absf(local.z) < 0.1: high = maxf(high,local.y)
			check(high > -0.25 and high < -0.11,"sleeve clears the entire pump display")
	sync([])
	check(view.wire_origins.is_empty(),"unloaded subscriptions leave no preview neighbors")

func lighting() -> void:
	var world := WorldEnvironment.new()
	var env := Environment.new()
	env.background_mode = Environment.BG_SKY
	env.sky = Sky.new()
	env.sky.sky_material = ProceduralSkyMaterial.new()
	env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	env.ambient_light_color = Color(0.90,0.94,1.0)
	env.ambient_light_energy = 0.83
	env.tonemap_mode = Environment.TONE_MAPPER_ACES
	env.tonemap_exposure = 0.56
	env.ssao_enabled = true
	env.sdfgi_enabled = true
	world.environment = env
	host.add_child(world)
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-49,32,0)
	sun.light_energy = 1.85
	sun.shadow_enabled = true
	host.add_child(sun)
	var floor_mesh := MeshInstance3D.new()
	var slab := BoxMesh.new()
	slab.size = Vector3(80,0.1,80)
	floor_mesh.mesh = slab
	floor_mesh.position.y = -0.052
	var paint := StandardMaterial3D.new()
	paint.albedo_color = Color("555962")
	paint.roughness = 0.91
	floor_mesh.material_override = paint
	host.add_child(floor_mesh)
	host.add_child(camera)
	camera.current = true
	camera.fov = 35
	root.msaa_3d = Viewport.MSAA_4X

func shot(label: String, eye := Vector3(1.65,4.78,5.65), target := Vector3(0,0.32,0)) -> void:
	if DisplayServer.get_name() == "headless": return
	camera.position = eye
	camera.look_at(target)
	for i in 35: await RenderingServer.frame_post_draw
	var path := OS.get_environment("EXA_WIRING_SHOTS").path_join(label+".png")
	check(root.get_texture().get_image().save_png(path) == OK,"saved "+label)
	print("WIRING_SHOT=",path)

func run() -> void:
	root.add_child(host)
	host.add_child(host.bridge)
	host.add_child(view)
	if DisplayServer.get_name() != "headless":
		var renderer := RenderingServer.get_current_rendering_method()
		print("WIRING_RENDERER=",renderer)
		if renderer != "forward_plus" or OS.get_environment("EXA_WIRING_SHOTS").is_empty():
			push_error("Forward+ and isolated EXA_WIRING_SHOTS required")
			quit(1)
			return
		lighting()
	else:
		camera.free()
	verify_spans()
	var devices := [
		device(10,Kind.GENERATOR,Vector3i(-3,0,0)),device(11,Kind.CABLE,Vector3i(-2,0,0)),
		device(12,Kind.CABLE,MID),device(13,Kind.CABLE,Vector3i.ZERO),
		device(14,Kind.CABLE,Vector3i.RIGHT),device(15,Kind.PUMP,Vector3i.RIGHT*2,2),
		device(16,Kind.WATER_INTAKE,Vector3i(-2,0,-1)),device(17,Kind.WATER_PURIFIER,Vector3i(1,0,-1))]
	sync(devices)
	check(faces(view.nodes[11]) == 19 and faces(view.nodes[14]) == 18,"two branches to machines and pump")
	check(faces(view.nodes[12]) == 2 and faces(view.nodes[13]) == 2,"one span per cable pair")
	var body: Mesh = view.nodes[11].mesh
	var wire := view.nodes[12].get_node("CableSleeves") as MeshInstance3D
	check(body == view.nodes[12].mesh and wire.mesh == view.nodes[13].get_node("CableSleeves").mesh,"shared bodies and sleeves")
	devices[0].utility.fuel_mj = 2500
	devices[0].revision += 1
	view._sync_equipment(host,devices,revision)
	check(view.nodes[12].get_node("CableSleeves") == wire and view.nodes[11].mesh == body,"inventory-only update leaves geometry in place")
	await shot("connected")
	await shot("generator",Vector3(-3.63,1.39,2.46),Vector3(-2.39,0.43,0.5))
	await shot("junction",Vector3(0.45,1.45,2.03),Vector3(1.72,0.49,0.54))
	await shot("intake",Vector3(-0.55,1.23,1.22),Vector3(-1.5,0.45,-0.44))
	await shot("purifier",Vector3(2.2,1.21,1.32),Vector3(1.5,0.48,-0.46))
	devices.remove_at(2)
	sync(devices)
	check(faces(view.nodes[11]) == 17 and view.nodes[11].mesh == body and not view.nodes.has(12),"middle span removed without replacing body")
	await shot("removed")
	for kind in [Kind.GENERATOR,Kind.WATER_INTAKE,Kind.WATER_PURIFIER,Kind.PUMP,Kind.CABLE]:
		var placement := device(99,kind,MID)
		placement.valid = true
		view._sync_preview(host,placement)
		check(view.preview.visible and faces(view.preview) == 3 and faces(view.nodes[11]) == 17,"ghost-only two-sided connections")
		check(view.preview.mesh == view.shape_mesh(host,kind,0,[],1,1),"preview uses production body cache")
	await shot("preview")
	var moved := device(99,Kind.CABLE,MID+Vector3i.BACK*2)
	moved.valid = true
	view._sync_preview(host,moved)
	check(faces(view.preview) == 0,"moving the ghost clears stale spans")
	moved = device(99,Kind.CABLE,MID)
	moved.valid = false
	view._sync_preview(host,moved)
	check(faces(view.preview) == 0 and view.preview.visible,"invalid ghost has no misleading spans")
	moved = moved.duplicate()
	moved.valid = true
	view._sync_preview(host,moved)
	sync([])
	view._sync_preview(host,moved)
	check(faces(view.preview) == 0 and view.preview.visible,"stationary ghost follows neighbor unload")
	view._sync_preview(host,{})
	check(not view.preview.visible,"cancelling placement hides the ghost")
	sync(devices)
	view._sync_preview(host,moved)
	check(faces(view.preview) == 3 and view.wire_meshes.size() <= 143,"reloaded connections and bounded masks")
	view.clear()
	check(view.wire_meshes.is_empty() and view.wire_origins.is_empty() and view.nodes.is_empty() and faces(view.preview) == 0,"disconnect clears world and preview")
	host.queue_free()
	await process_frame
	print("WIRING_CHECKS=",checks," GEOMETRY_REVISIONS=",revision)
	print("GODOT_INDUSTRY_WIRING_RESULT=","FAIL" if failed else "PASS")
	quit(1 if failed else 0)
