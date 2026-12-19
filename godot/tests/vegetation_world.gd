extends "res://tests/industry.gd"
## Forward+ comparison on real seed-12345 terrain. Run just test first.
var folder: String
var review_v4 := "--v4" in OS.get_cmdline_user_args()
var tags := {}
var probe_meshes := {}
var distant_checked := false

func settle(until: Callable) -> bool:
	var deadline := Time.get_ticks_msec()+30000
	while Time.get_ticks_msec() < deadline:
		scene._process(0.0)
		await process_frame
		if until.call(): return true
	print("Timeout ",scene.state.status," ",scene.state.body_position," ",scene.state.loaded_sections," ",scene.state.journal)
	return false

func run() -> void:
	folder = ProjectSettings.globalize_path("res://../target/vegetation-%d" % Time.get_ticks_usec())
	DirAccess.make_dir_recursive_absolute(folder)
	print("V4_OUTPUT=" if review_v4 else "V3_OUTPUT=",folder)
	OS.set_environment("EXA_V4","0")
	OS.set_environment("EXA_SAVE_PATH",folder.path_join("world.bin"))
	OS.set_environment("EXA_IDENTITY_PATH",folder.path_join("client.uuid"))
	var sites = JSON.parse_string(FileAccess.get_file_as_string("res://../target/ecology-sites.json"))
	if not sites is Array or RenderingServer.get_current_rendering_method() != "forward_plus":
		push_error("Requires ecology-sites.json and graphics")
		quit(1)
		return
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	check(not scene.vegetation.v4_enabled and not scene.material.get_shader_parameter("v4_enabled"),"V3 startup")
	scene.hud.menu.loading_settings = true
	scene.hud.menu.set_antialiasing("msaa4")
	scene.hud.fov_slider.value = 72.0
	root.size = Vector2i(1280,800)
	scene.hud.gi_toggle.button_pressed = true
	RenderingServer.viewport_set_measure_render_time(root.get_viewport_rid(),true)
	print("V4_DEVICE " if review_v4 else "V3_DEVICE ",RenderingServer.get_video_adapter_name()," ",root.size)
	scene._singleplayer()
	if not await settle(func(): return scene.state.ready):
		check(false,"startup")
		await finish()
		return
	scene._focus_gained()
	scene.bridge.send_chat("/fly on")
	if not await settle(func(): return scene.state.flying):
		check(false,"flight")
		await finish()
		return
	await create_timer(0.8).timeout
	scene.hud.hide()
	sites.append({"biome":"Bank","x":-63.5,"y":29,"z":151.5})
	if "--tank-only" in OS.get_cmdline_user_args(): sites.clear()
	for site in sites:
		if site.biome == "Cave" or (site.biome == "FrozenLake" and not review_v4): continue
		var destination := Vector3(site.x,site.y,site.z)
		scene.bridge.send_chat("/tp %s %s %s" % [site.x,site.y,site.z])
		check(await settle(func(): return scene.state.body_position.distance_to(destination)<0.1 and scene.state.loaded_sections==392 and scene.terrain_pending.is_empty()),site.biome)
		for i in 36:
			scene._process(0.0)
			await process_frame
		for origin in scene.vegetation.sections:
			if not scene.bridge.has_chunk(origin): check(false,"stale anchors after teleport")
		var eye: Vector3 = destination-Vector3.UP*14
		scene.camera.rotation = Vector3(-0.36,-0.4,0)
		if site.biome in ["Grassland","Forest","Taiga"]:
			eye += Vector3.UP*7
			scene.camera.rotation = Vector3(-0.64,0.65,0)
		if site.biome == "Bank":
			eye = Vector3(-69,27,155)
			scene.camera.position = eye
			scene.camera.look_at(Vector3(-61,25,144))
		scene.camera.position = eye
		if review_v4:
			audit_meshes(site.biome)
			if site.biome == "Grassland":
				eye = destination-Vector3.UP*15.4
				scene.camera.position = eye
			if site.biome == "Forest":
				eye = Vector3(-191.5,38.6,11.5)
				scene.camera.position = eye
				scene.camera.rotation = Vector3(-0.24,0,0)
		for enabled in [false,true]:
			var label: String = site.biome+("-V3" if enabled else "-V2")
			if review_v4:
				scene.set_v4_enabled(enabled)
				label = site.biome+("-V4" if enabled else "-V3")
			else:
				scene.set_vegetation_enabled(enabled)
			await sample(label,eye,false,site.biome in ["Desert","Forest"])
			var stats: Dictionary = scene.vegetation.stats()
			print(label," ",stats)
			check(stats.pending == 0 and stats.instances <= stats.max_instances and (review_v4 or enabled or stats.instances == 0),"settled "+label)
			await capture(label)
			if site.biome in ["Desert","Forest"]:
				if enabled:
					await create_timer(0.68).timeout
					await capture(label+"-wind")
				await sample(label,eye,true,true)
				scene.camera.position = eye
				if review_v4 and site.biome == "Forest":
					for step in [0,1,2,3,2,1,0]:
						scene.camera.position = eye + Vector3.RIGHT*0.08*step
						await process_frame
						await capture(label+"-motion-%d" % Engine.get_frames_drawn())
	if review_v4 and not sites.is_empty():
		print("V4_TAGS ",tags)
		for id in [1,2,9,14,15,20]:
			check(tags.keys().any(func(tag): return (tag & 31) == id),"real block %d" % id)
		for bit in [32,64,128]:
			check(tags.keys().any(func(tag): return (tag & bit) != 0),"real neighbour bit %d" % bit)
		check(distant_checked,"real distant mesh")
		await probe_tags()
	await exercise_tank()
	scene._leave_game(false)
	check(await settle(func(): return scene.pending_action.is_empty()),"save")
	check(scene.vegetation.sections.is_empty() and scene.vegetation.stats().instances == 0,"session cleared")
	scene._singleplayer()
	check(await settle(func(): return scene.state.ready and scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty() and scene.vegetation.stats().instances > 0),"reconnect with fresh batches")
	print("V4_RESULT=" if review_v4 else "V3_RESULT=", "FAIL" if failed else "PASS")
	await finish()

func capture(label: String) -> void:
	await RenderingServer.frame_post_draw
	check(root.get_texture().get_image().save_png(folder.path_join(label+".png")) == OK,label)

func sample(label: String, eye: Vector3, moving: bool, measure: bool) -> void:
	var rid := root.get_viewport_rid()
	var times := [[],[],[]]
	var previous := 0
	for i in range(192 if measure else 96):
		if moving: scene.camera.position = eye + Vector3.RIGHT*2.0*sin(TAU*i/96.0)
		await process_frame
		await RenderingServer.frame_post_draw
		var now := Time.get_ticks_usec()
		if i >= 96:
			times[0].append(RenderingServer.viewport_get_measured_render_time_gpu(rid))
			times[1].append(RenderingServer.viewport_get_measured_render_time_cpu(rid))
			times[2].append((now-previous)/1000.0)
		previous = now
	if measure:
		var summary := []
		for series in times:
			series.sort()
			summary.append([series[47],series[91]])
		print("V4_TIMES " if review_v4 else "V3_TIMES ",label," moving=",moving," ",summary)

func untagged(mesh: ArrayMesh) -> bool:
	for surface in mesh.get_surface_count():
		for color: Color in mesh.surface_get_arrays(surface)[Mesh.ARRAY_COLOR]:
			if color.a != 1.0: return false
	return true

# Draw the original ArrayMesh with a diagnostic material. Project each
# triangle over the same pixel so occlusion and camera angle do not matter.
func probe_tags() -> void:
	var viewport := SubViewport.new()
	viewport.own_world_3d = true
	viewport.transparent_bg = true
	viewport.size = Vector2i(8,8)
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	viewport.add_child(Camera3D.new())
	var node := MeshInstance3D.new()
	node.ignore_occlusion_culling = true
	node.custom_aabb = AABB(Vector3(-1,-1,-3),Vector3(2,2,2))
	viewport.add_child(node)
	var material := ShaderMaterial.new()
	material.shader = Shader.new()
	material.shader.code = """
shader_type spatial;
render_mode unshaded, cull_disabled;
uniform int expected;
void vertex() {
	vec2 p = VERTEX_ID % 3 == 0 ? vec2(-1,-1) : (VERTEX_ID % 3 == 1 ? vec2(3,-1) : vec2(-1,3));
	POSITION = vec4(p,0.5,1.0);
}
void fragment() {
	if (int(round(COLOR.a*255.0)) != expected) discard;
	ALBEDO = vec3(1.0);
}
"""
	node.material_override = material
	probe_meshes[255] = scene.item_mesh
	probe_meshes[0] = scene.item_mesh
	for tag in probe_meshes:
		node.mesh = probe_meshes[tag]
		material.set_shader_parameter("expected",tag)
		await process_frame
		await RenderingServer.frame_post_draw
		var hit := viewport.get_texture().get_image().get_pixel(4,4).a > 0.5
		check(hit == (tag != 0),"GPU tag "+str(tag))
	viewport.free()
	probe_meshes.clear()

func audit_meshes(biome: String) -> void:
	const PATTERNS := {1:3,2:3,3:2,9:7,14:11,15:8,20:13}
	var valid := untagged(scene.item_mesh)
	for mesh in scene.actor_meshes: valid = valid and untagged(mesh)
	for node in scene.distant.nodes.values():
		if node.mesh.get_surface_count() == 0: continue
		valid = valid and untagged(node.mesh)
		distant_checked = true
		break
	var water := 0
	for origin in scene.terrain_nodes:
		var mesh: ArrayMesh = scene.terrain_nodes[origin].mesh
		var source: Dictionary = scene.bridge.chunk_geometry(origin)
		for surface in mesh.get_surface_count():
			var liquid: bool = mesh.surface_get_material(surface) == scene.water_material
			var raw: PackedColorArray = source.water.colors if liquid else source.colors
			var arrays := mesh.surface_get_arrays(surface)
			var colors: PackedColorArray = arrays[Mesh.ARRAY_COLOR]
			var patterns: PackedVector2Array = arrays[Mesh.ARRAY_TEX_UV2]
			if colors.size() != raw.size() or colors.size()%6 != 0:
				check(false,"invalid section "+str(origin))
				return
			for i in range(0,colors.size(),6):
				var tag := roundi(raw[i].a*255.0)
				for j in 6:
					if colors[i+j].a8 != tag: valid = false
				if liquid:
					water += 1
					if tag != 255: valid = false
				else:
					var id := tag & 31
					if id in [0,6] or id > 23: valid = false
					if PATTERNS.has(id) and patterns[i].x != PATTERNS[id]: valid = false
					if not tags.has(tag): probe_meshes[tag] = mesh
					tags[tag] = tags.get(tag,0)+1
	check(valid and (biome != "Bank" or water > 0),"COLOR.a "+biome+" water faces="+str(water))

func ground_points() -> Array[Vector3]:
	var result: Array[Vector3] = []
	for key in scene.vegetation.batches:
		if key.w < 3: continue
		var batch: Dictionary = scene.vegetation.batches[key]
		for p: Vector3 in batch.points:
			if p.y == floorf(p.y) and p.distance_to(scene.state.body_position) < 6: result.append(p)
	return result

func revisions() -> Vector2i:
	return Vector2i(scene.state.equipment_revision,scene.state.equipment_geometry_revision)

func exercise_tank() -> void:
	scene.bridge.send_chat("/tp -191.5 37 11.5")
	check(await settle(func(): return scene.state.body_position.distance_to(Vector3(-191.5,37,11.5)) < 0.1 and scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty() and scene.vegetation.stats().pending == 0),"tank site")
	await create_timer(0.8).timeout
	scene.bridge.send_chat("/industry kit")
	if not await settle(func(): return slot("储罐") >= 0):
		check(false,"kit")
		return
	key(KEY_1+slot("储罐"))
	check(await settle(func(): return scene.state.selected_slot == slot("储罐")),"tank selected")
	var points := ground_points()
	points.sort_custom(func(a,b): return a.z < b.z)
	for point in points:
		aim(point-Vector3.UP*0.1)
		var preview: Dictionary = scene.bridge.equipment_preview(scene.yaw,scene.pitch)
		if not preview.get("valid",false): continue
		var origin := Vector3(preview.origin)
		if point.floor() != origin or posmod(int(origin.x),16) != 15: continue
		var before := revisions()
		click(MOUSE_BUTTON_RIGHT)
		check(await settle(func(): return scene.state.equipment_count == 1 and scene.vegetation.stats().pending == 0),"tank built")
		var built := revisions()
		check(not ground_points().has(point) and built.x > before.x and built.y > before.y,"occupied point removed")
		aim(origin+Vector3(1,1.4,1))
		if scene.industry.records.is_empty(): return
		var id: int = scene.industry.records.keys()[0]
		scene._process(1.0/30.0)
		await create_timer(0.8).timeout
		scene.bridge.send_chat("/industry fill %d 10 293.15" % id)
		check(await settle(func(): return revisions().x > built.x and not scene.industry.records[id].contents.is_empty()),"fill changes device state")
		var filled := revisions()
		await create_timer(0.8).timeout
		scene.bridge.send_chat("/industry drain %d" % id)
		check(await settle(func(): return revisions().x > filled.x and scene.industry.records[id].contents.is_empty()),"drain changes device state")
		var drained := revisions()
		check(built.y == filled.y and filled.y == drained.y,"inventory leaves geometry unchanged")
		await create_timer(0.3).timeout
		click(MOUSE_BUTTON_LEFT)
		check(await settle(func(): return scene.state.equipment_count == 0 and scene.vegetation.stats().pending == 0),"tank removed")
		var removed := revisions()
		print("V3_TANK ",origin," ",point," ",before,built,filled,drained,removed)
		check(ground_points().has(point) and removed.x > built.x and removed.y > built.y,"same anchor restored")
		await create_timer(0.3).timeout
		aim(point-Vector3.UP*0.1)
		var inventory: int = scene.state.inventory_revision
		click(MOUSE_BUTTON_LEFT)
		check(await settle(func(): return scene.state.inventory_revision > inventory and scene.terrain_pending.is_empty() and scene.vegetation.stats().pending == 0 and not ground_points().has(point)),"mining removes restored anchor")
		return
	check(false,"no reachable tank covering vegetation")
