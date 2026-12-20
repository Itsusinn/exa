extends SceneTree
## Authored geometry must fit Rust collision, including every tank/column size,
## every feed level, and all pipe/tee/pump orientations. No world save is opened.
const Models = preload("res://src/industry_models.gd")
const NAMES := ["储罐","管道","泵","阀门","密闭罐","双流换热器","管架","蒸馏塔","回流蒸馏塔","冷凝器","再沸器","回流三通","燃料发电机","电缆","取水机","净水器"]
const LEGACY_LAYOUTS := 908
const UTILITIES := [Models.Kind.GENERATOR,Models.Kind.CABLE,Models.Kind.WATER_INTAKE,Models.Kind.WATER_PURIFIER]
var failed := false
var checked := 0
var library = Models.new()
var bridge: GameBridge

func _initialize() -> void:
	call_deferred("run")

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

static func specification(diameter: int, trays: int, feed: int) -> Dictionary:
	return {"diameter":diameter,"thermo_revision":"butane-pentane-pr78-cp298-r1","spec":{
		"trays":trays,"feed_tray":feed,"feed_mol_s":1.0,"butane_fraction":0.5,
		"feed_temperature_k":330.0,"pressure_pa":300000.0,"reflux_ratio":2.0,"distillate_fraction":0.5}}

static func input(kind: int, axis := 0, diameter := 2, height := 3, ends: Array = [], design: Dictionary = {}) -> Dictionary:
	return {"kind":kind,"axis":axis,"diameter":diameter,"height":height,"pipe_ends":ends,"column_design":design}

func verify(request: Dictionary) -> ArrayMesh:
	var layout := bridge.equipment_model_layout(request)
	check(not layout.is_empty(),"valid model layout: "+str(request))
	var mesh: ArrayMesh = library.build(layout)
	check(mesh.get_surface_count() > 0,"model has surfaces: "+str(request))
	var bounds: Array[AABB] = []
	var tolerance := 0.00001 if request.kind in UTILITIES else 0.001
	for box in layout.get("collision_boxes",[]): bounds.append(AABB(box.min,box.max-box.min).grow(tolerance))
	var outside := 0
	var first := Vector3.ZERO
	var finishes := []
	for surface in range(mesh.get_surface_count()):
		check(mesh.surface_get_material(surface) != null,"authored material retained")
		if request.kind in UTILITIES:
			var finish := mesh.surface_get_material(surface) as StandardMaterial3D
			check(finish != null and finish.albedo_color.a == 1.0,"opaque industrial finish")
			finishes.append(finish.resource_name.replace(" ","_"))
		var arrays := mesh.surface_get_arrays(surface)
		var normals: PackedVector3Array = arrays[Mesh.ARRAY_NORMAL]
		for index in range(arrays[Mesh.ARRAY_VERTEX].size()):
			var vertex: Vector3 = arrays[Mesh.ARRAY_VERTEX][index]
			check(vertex.is_finite() and normals[index].is_finite(),"finite authored vertex/normal")
			var inside := false
			for box in bounds:
				if box.has_point(vertex):
					inside = true
					break
			if not inside:
				if outside == 0: first = vertex
				outside += 1
	check(outside == 0,"%d vertices outside shared collision at %s: %s" % [outside,first,request])
	if request.kind in UTILITIES:
		check(layout.kind == request.kind and layout.axis == 0 and layout.ports.is_empty(),"single orientation without pipe nozzles")
		check(layout.diameter == 1 and layout.height == 1 and not bounds.is_empty(),"one occupied cell with positive collision")
		var signature := [
			["Warm_process","Cast_graphite","Brushed_stainless"],["Safety_brass","Cast_graphite"],
			["Cool_process","Brushed_stainless"],["Gauge_porcelain","Cool_process","Marine_enamel"]]
		for name in signature[request.kind-12]:
			check(name in finishes,"recognition finish %s on kind %d" % [name,request.kind])
	# Every flange begins at its Rust port and points into the occupied footprint.
	for port in layout.get("ports",[]):
		check(mesh.get_aabb().grow(0.001).has_point(port.position),"port endpoint retained")
	checked += 1
	return mesh

static func check_registry(source: GameBridge, registered: bool, verify_mapping: Callable) -> void:
	# Before joining a world the bridge has no server item registry.
	var ids := ["tank","pipe","pump","valve","vessel","heat_exchanger","pipe_rack","column","reflux_column","condenser","reboiler","tee","utility/generator","utility/cable","utility/intake","utility/purifier"]
	for id in NAMES.size():
		var layout := source.equipment_model_layout(input(id,0,2,3,[],specification(2,6,3)))
		var expected: String = NAMES[id] if registered else "exa:"+ids[id]
		verify_mapping.call(layout.get("kind") == id and layout.get("name") == expected,"stable bridge mapping: "+expected)

func run() -> void:
	bridge = GameBridge.new()
	root.add_child(bridge)
	check_registry(bridge,false,check)
	var old_ids := [Models.Kind.TANK,Models.Kind.PIPE,Models.Kind.PUMP,Models.Kind.VALVE,Models.Kind.VESSEL,
		Models.Kind.HEAT_EXCHANGER,Models.Kind.PIPE_RACK,Models.Kind.COLUMN,Models.Kind.REFLUX_COLUMN,
		Models.Kind.CONDENSER,Models.Kind.REBOILER,Models.Kind.TEE]
	check(old_ids == range(12),"stable original IDs")
	check(Models.Kind.size() == 16 and UTILITIES == [12,13,14,15],"stable utility IDs")
	for id in NAMES.size():
		var layout := bridge.equipment_model_layout(input(id,0,2,3,[],specification(2,6,3)))
		check(layout.get("axis_count") == [1,3,3,3,1,1,3,1,1,1,1,12,1,1,1,1][id],"rotation count: "+NAMES[id])
		check(layout.get("tank") == (id in [0,4]) and layout.get("planning") == (id in [7,8]),"construction capabilities: "+NAMES[id])
		check(layout.get("assembly_check") == (id in [5,7,8]) and layout.get("thermal_control") == (id in [5,9,10]) and layout.get("process_unit") == (id in [9,10,11]),"process capabilities: "+NAMES[id])
	verify_finishes()
	if "--gallery" in OS.get_cmdline_user_args():
		await gallery()
		bridge.queue_free()
		await process_frame
		print("GODOT_INDUSTRY_GALLERY_RESULT=","FAIL" if failed else "PASS")
		quit(1 if failed else 0)
		return
	check(library.components.size() == 15,"all Blender components imported")
	for invalid in [{},input(99),input(2,3),input(0,0,1),input(1,0,2,3,[1,1]),input(7)]:
		check(bridge.equipment_model_layout(invalid).is_empty(),"invalid layout rejected")
	for kind in [0,4]:
		for diameter in range(2,7):
			for height in range(3,13): verify(input(kind,0,diameter,height))
	for kind in [7,8]:
		for diameter in range(2,7):
			for trays in range(2,13):
				for feed in range(1,trays+1): verify(input(kind,0,diameter,trays+2,[],specification(diameter,trays,feed)))
	for a in range(6):
		for b in range(a+1,6): verify(input(1,0,2,3,[a,b]))
	for axis in range(12): verify(input(11,axis))
	for kind in [2,3]:
		for axis in range(3): verify(input(kind,axis))
	for axis in [0,2]: verify(input(6,axis))
	for kind in [5,9,10]: verify(input(kind))
	check(checked == LEGACY_LAYOUTS,"all original layouts")
	for kind in UTILITIES:
		verify(input(kind))
		check(bridge.equipment_model_layout(input(kind,1)).is_empty(),"reject utility rotation")
	check(bridge.equipment_model_layout(input(16)).is_empty(),"reject unknown kind")
	check(checked == LEGACY_LAYOUTS+UTILITIES.size(),"all original and utility layouts")
	print("BLENDER_MODELS_CHECKED=",checked)
	bridge.queue_free()
	await process_frame
	print("GODOT_INDUSTRY_MODELS_RESULT=","FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func verify_finishes() -> void:
	# Check the actual imported glTF, not only the Blender source parameters.
	var materials := {}
	for component in library.components.values():
		var mesh: Mesh = component.mesh
		for i in range(mesh.get_surface_count()):
			var finish := mesh.surface_get_material(i) as BaseMaterial3D
			check(finish != null,"imported PBR finish exists")
			if finish != null: materials[finish.resource_name.replace(" ","_")] = finish
	for name in ["Brushed_stainless","Safety_brass"]:
		check(materials.has(name),"imported metal exists: "+name)
		if materials.has(name): check(is_equal_approx(materials[name].metallic,1.0),"bare metal survives glTF: "+name)
	for name in ["Cool_process","Warm_process","Marine_enamel","Gauge_porcelain","Cast_graphite"]:
		check(materials.has(name),"imported dielectric exists: "+name)
		if not materials.has(name): continue
		var finish: BaseMaterial3D = materials[name]
		check(is_zero_approx(finish.metallic),"coating is dielectric: "+name)
		if name != "Cast_graphite": check(finish.clearcoat_enabled and finish.clearcoat > 0.0,"coat survives glTF: "+name)
	# Runtime port bands must match the corresponding authored finish/color space.
	for i in range(4):
		var name: String = ["Warm_process","Cool_process","Safety_brass","Marine_enamel"][i]
		if not materials.has(name): continue
		var authored: BaseMaterial3D = materials[name]
		var accent: StandardMaterial3D = library.accents[i]
		check(accent.albedo_color.is_equal_approx(authored.albedo_color),"accent color matches imported linear base color: "+name)
		check(is_equal_approx(accent.metallic,authored.metallic),"accent metalness matches: "+name)

func gallery() -> void:
	var world := Node3D.new()
	root.add_child(world)
	var environment := WorldEnvironment.new()
	var settings := Environment.new()
	settings.background_mode = Environment.BG_COLOR
	settings.background_color = Color(0.15,0.20,0.23)
	settings.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	settings.ambient_light_color = Color(0.77,0.86,1.0)
	settings.ambient_light_energy = 0.65
	var sky := Sky.new()
	sky.sky_material = ProceduralSkyMaterial.new()
	settings.sky = sky
	settings.tonemap_mode = Environment.TONE_MAPPER_ACES
	settings.ssao_enabled = true
	settings.sdfgi_enabled = true
	environment.environment = settings
	world.add_child(environment)
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-52,-35,0)
	sun.light_energy = 1.8
	sun.shadow_enabled = true
	world.add_child(sun)
	var floor := MeshInstance3D.new()
	var slab := BoxMesh.new()
	slab.size = Vector3(23,0.12,16)
	floor.mesh = slab
	floor.position = Vector3(6,-0.08,3)
	var concrete := StandardMaterial3D.new()
	concrete.albedo_color = Color(0.22,0.25,0.25)
	concrete.roughness = 0.9
	floor.material_override = concrete
	world.add_child(floor)
	var items := [input(0),input(4),input(7,0,2,8,[],specification(2,6,3)),input(8,0,3,10,[],specification(3,8,4)),input(9),input(10),input(5),input(2),input(3),input(6),input(1,0,2,3,[1,5]),input(11,2)]
	var locations := [Vector3(0,0,0),Vector3(3,0,0),Vector3(6,0,0),Vector3(9,0,0),Vector3(0,0,4),Vector3(4,0,4),Vector3(8,0,4),Vector3(0,0,8),Vector3(2,0,8),Vector3(4,0,8),Vector3(6,0,8),Vector3(8,0,8)]
	var profile := "--profile" in OS.get_cmdline_user_args()
	var models: Array[MeshInstance3D] = []
	for i in range(items.size()):
		var model := MeshInstance3D.new()
		var device := bridge.equipment_model_layout(items[i])
		model.mesh = library.build(device)
		models.append(model)
		if profile:
			device.merge({"id":i+1,"opening":0.25,"enabled":true,"reading":{"status":"flowing",
				"volume_m3":1.0,"capacity_m3":4.0,"pressure_pa":150000.0,"flow_m3_s":0.002}},true)
			preload("res://src/industry_instruments.gd").sync_device(model,device)
		model.position = locations[i]
		if profile: model.position.z = 7.0-model.position.z
		model.gi_mode = GeometryInstance3D.GI_MODE_STATIC
		world.add_child(model)
	var camera := Camera3D.new()
	world.add_child(camera)
	camera.position = Vector3(17,12,22)
	camera.look_at(Vector3(5.5,3.5,3.5))
	camera.projection = Camera3D.PROJECTION_ORTHOGONAL
	camera.size = 16
	camera.current = true
	root.size = Vector2i(1600,1000)
	root.msaa_3d = Viewport.MSAA_4X
	if profile:
		await profile_gallery(camera,models)
		world.queue_free()
		return
	for frame in range(90): await process_frame
	await RenderingServer.frame_post_draw
	var path := ProjectSettings.globalize_path("res://../target/blender-models-gallery.png")
	check(root.get_texture().get_image().save_png(path) == OK,"gallery screenshot saved")
	world.queue_free()

func profile_gallery(camera: Camera3D, models: Array[MeshInstance3D]) -> void:
	var path := ProjectSettings.globalize_path("res://../target/v5e/")
	DirAccess.make_dir_recursive_absolute(path)
	var version := "V5" if library.v5_enabled else "V4"
	camera.position = Vector3(9,8,-4)
	camera.look_at(Vector3(5,3,3))
	camera.size = 16
	var rid := root.get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(rid,true)
	for i in 120: await RenderingServer.frame_post_draw
	var samples := [[],[],[]]
	var previous := Time.get_ticks_usec()
	for i in 180:
		await RenderingServer.frame_post_draw
		var now := Time.get_ticks_usec()
		samples[0].append(RenderingServer.viewport_get_measured_render_time_gpu(rid))
		samples[1].append(RenderingServer.viewport_get_measured_render_time_cpu(rid))
		samples[2].append((now-previous)/1000.0)
		previous = now
	for series in samples:
		series.sort()
		print(version," ms p50/p95 ",series[89]," / ",series[170])
	RenderingServer.viewport_set_measure_render_time(rid,false)
	check(root.get_texture().get_image().save_png(path+version+"-gallery.png") == OK,"gallery")
	if not library.v5_enabled: return
	var sheet := Image.create_empty(1440,900,false,Image.FORMAT_RGBA8)
	var index := 0
	for model in models:
		var panel := model.get_node_or_null("Instruments") as Node3D
		if not panel: continue
		camera.position = panel.global_position+panel.basis.z*0.8
		camera.look_at(panel.global_position)
		camera.size = 0.94
		for i in 8: await RenderingServer.frame_post_draw
		var crop := root.get_texture().get_image().get_region(Rect2(300,187,1000,625))
		crop.convert(Image.FORMAT_RGBA8)
		crop.resize(480,300,Image.INTERPOLATE_LANCZOS)
		sheet.blit_rect(crop,Rect2(0,0,480,300),Vector2i(index%3,floori(index/3.0))*Vector2i(480,300))
		index += 1
	check(index == 9 and sheet.save_png(path+"instruments.png") == OK,"instrument closeups")
	# Orthographic projection keeps the tag at the same pixel scale at both distances.
	var tag := models[0].get_node("Instruments") as Node3D
	for model in models: model.visible = model == models[0]
	var counts := []
	for distance in [12,16,12]:
		camera.position = tag.global_position+tag.basis.z*distance
		camera.look_at(tag.global_position)
		for i in 12: await RenderingServer.frame_post_draw
		var frame := root.get_texture().get_image()
		var gold := 0
		for y in range(180,820,3):
			for x in range(610,990,3):
				var pixel := frame.get_pixel(x,y)
				if pixel.r > 0.65 and pixel.r > pixel.b+0.15: gold += 1
		counts.append(gold)
	print("Instrument pixels at 12/16/12 m: ",counts)
	check(counts[0] > 100 and counts[1] < 10 and counts[2] > 100,"range culling and return")
	models[0].hide()
	var inline_sheet := Image.create_empty(1440,600,false,Image.FORMAT_RGBA8)
	for row in 2:
		var model := models[7+row]
		model.show()
		for axis in 3:
			var device := bridge.equipment_model_layout(input(2+row,axis))
			device.merge({"id":8+row,"opening":0.25,"enabled":true,
				"reading":{"status":"flowing","flow_m3_s":0.002}},true)
			model.mesh = library.build(device)
			preload("res://src/industry_instruments.gd").sync_device(model,device)
			var panel := model.get_node("Instruments") as Node3D
			for part in panel.get_children():
				if not part is MeshInstance3D: continue
				for corner in 8:
					var point: Vector3 = panel.transform*part.transform*part.get_aabb().get_endpoint(corner)
					check(device.collision_boxes.any(func(box): return AABB(box.min,box.max-box.min).grow(0.0001).has_point(point)),"instrument inside collision")
			camera.position = panel.global_position+panel.basis.z*0.8
			camera.look_at(panel.global_position)
			for i in 8: await RenderingServer.frame_post_draw
			var crop := root.get_texture().get_image().get_region(Rect2(300,187,1000,625))
			crop.convert(Image.FORMAT_RGBA8)
			crop.resize(480,300,Image.INTERPOLATE_LANCZOS)
			inline_sheet.blit_rect(crop,Rect2(0,0,480,300),Vector2i(axis*480,row*300))
		model.hide()
	check(inline_sheet.save_png(path+"inline.png") == OK,"inline closeups")
