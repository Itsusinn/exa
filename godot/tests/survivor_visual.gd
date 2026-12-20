extends SceneTree
## Isolated pose fixture. The capture host must also audit Windows focus.
const Resident := preload("res://src/survivor_visual.gd")
const ActorModel := preload("res://src/actor_model.gd")
const DT := 1.0 / 30.0
var checks := 0
var failed := false
var camera: Camera3D
var dimensions: Vector2i

func check(ok: bool, label: String) -> void:
	checks += 1
	if not ok:
		failed = true
		push_error(label)

func row(faction: int, feet := Vector3.ZERO, yaw := 0.0, greeting := false) -> Dictionary:
	return {"id": 0xfffffffd + faction, "faction": faction, "position": feet,
		"yaw": yaw, "greeting": greeting}

func _initialize() -> void:
	if DisplayServer.get_name() != "headless":
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
	call_deferred("run")

func run() -> void:
	var graphics := DisplayServer.get_name() != "headless"
	if graphics:
		for i in 5:
			await process_frame
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		dimensions = Vector2i(800,500) if OS.get_environment("EXA_AUDIT_SIZE") == "800x500" else Vector2i(1280,800)
		check(passive(), "hidden parent, no focus, requested size and Forward+")
		print("WINDOW ", root.size, " no_focus=", root.unfocusable, " focused=", root.has_focus(),
			" renderer=", RenderingServer.get_current_rendering_method())
	var a := Resident.new()
	var b := Resident.new()
	root.add_child(a)
	root.add_child(b)
	check(not a.visible and not a.is_processing(), "inert until first sample")
	wardrobe(a,b)
	for faction in [1,2]:
		patrol(a,faction)
	invalid(a)
	a.reset()
	check(not a.visible and not a.is_processing() and a._id == -1, "pool reset")
	check(a.sync_survivor(row(1)) and a.visible and a.is_processing(), "reuse")
	var anchor := a.transform
	var torso := a._torso.transform
	for i in 6:
		await process_frame
	check(anchor == a.transform and torso != a._torso.transform, "automatic breathing, no drift")
	if graphics and not failed:
		await gallery([a,b])
	var library: WeakRef = weakref(a._models)
	var mesh: WeakRef = weakref(a._head.mesh)
	var joint: WeakRef = weakref(a._head)
	a.free()
	check(joint.get_ref() == null and mesh.get_ref() != null, "second resident retains library")
	b.free()
	for i in 3:
		await process_frame
	check(library.get_ref() == null and mesh.get_ref() == null, "last resident releases meshes")
	print("CHECKS=", checks)
	print("SURVIVOR_VISUAL_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func wardrobe(a: Resident, b: Resident) -> void:
	var player := ActorModel.parts(false)
	var enemy := ActorModel.parts(true)
	check(a.sync_survivor(row(1)) and b.sync_survivor(row(2)), "equip both")
	check(a._id == 0xfffffffe and b._id == 0xffffffff, "u32 preserved")
	check(a._head.mesh.get_aabb().end.z > 0.36 and b._head.mesh.get_aabb().position.z < -0.29,
		"tied hair and projecting goggles")
	check(a._torso.mesh.get_aabb().end.z > 0.37 and b._torso.mesh.get_aabb().end.z < 0.32,
		"satchel vs tool belt")
	for part in ["Torso","Head","LeftArm","RightForearm","Distant"]:
		var aid: Mesh = a._models.outfit(1)[part]
		var crew: Mesh = b._models.outfit(2)[part]
		check(aid != crew and aid != player[part] and crew != enemy[part], "isolated " + part)
		check(aid.get_surface_count() == 1 and crew.get_surface_count() == 1, "one surface " + part)
	for actor in [a,b]:
		check(actor._head.position == Vector3(0,0.68,0) and absf(actor._head.mesh.get_aabb().end.y - 0.47) < 0.02,
			"head mount and crown")
		check(actor.find_children("*","MeshInstance3D",true,false).size() == 11, "bounded rig")
	var joint := b._head
	var peer := row(1)
	peer.id = 17
	for i in 30:
		peer.faction = 2 - i%2
		check(b.sync_survivor(peer) and b._head == joint, "re-equip existing joints")
	check(a._head.mesh == b._head.mesh and a._distant.mesh == b._distant.mesh, "shared by outfit")
	check(player.Head == ActorModel.parts(false).Head and enemy.Head == ActorModel.parts(true).Head,
		"actor caches unchanged")

func ground(a: Resident) -> void:
	var planted := 0
	for i in 2:
		var boot := a._boots[i]
		var foot := a._legs[i].transform * boot.transform
		var lowest := INF
		for point in boot.mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]:
			lowest = minf(lowest,(foot * point).y)
		check(lowest >= -0.0001, "sole above ground")
		if absf(lowest) < 0.0001:
			planted += 1
	check(planted >= 1, "support foot")

func patrol(a: Resident, faction: int) -> void:
	a.reset()
	var s := row(faction)
	check(a.sync_survivor(s) and -a.basis.z == Vector3.FORWARD, "forward")
	for leg in 2:
		s.yaw = PI if leg else 0.0
		for tick in range(1,26):
			s.position.z = -1.0 + 0.04*tick if leg else -0.04*tick
			check(a.sync_survivor(s) and a.sync_survivor(s), "ordered and repeated")
			a._advance(DT)
			check(a.position == s.position and (-a.basis.z).is_equal_approx(Vector3.BACK if leg else Vector3.FORWARD),
				"authoritative feet and yaw")
			check(is_equal_approx(a._phase, tick*0.04*TAU/1.12), "phase by distance")
			if tick in [7,21]:
				var sign_forward := 1 if tick == 7 else -1
				check(a._legs[0].rotation.x * sign_forward > 0.3 and a._arms[0].rotation.x * sign_forward < -0.3,
					"opposed limbs")
			ground(a)
		var phase := a._phase
		for i in 20:
			a.sync_survivor(s)
			a._advance(DT)
		check(a._phase == phase and a._stride == 0 and a._turn == 0, "rest and settle")
		ground(a)
	s.position += Vector3(0.02,0.01,0)
	s.yaw = -PI
	a.sync_survivor(s)
	a._advance(DT)
	check(a._stride == 0 and a._turn == 0, "lateral adjustment and wrapped yaw")
	s.yaw = PI/2
	s.greeting = true
	for i in 60:
		a.sync_survivor(s)
		a._advance(DT)
		check(a.position == s.position and (-a.basis.z).is_equal_approx(Vector3.RIGHT), "greet in place")
		if i == 14:
			check(a._wave > 0.95 and a._forearms[1].rotation.x > 1.5 and a._head.rotation.x < -0.1,
				"raise and nod")
	check(a._wave == 0 and is_equal_approx(a._forearms[1].rotation.x,0.18), "held state does not loop")
	s.greeting = false
	a.sync_survivor(s)
	s.greeting = true
	a.sync_survivor(s)
	for i in 10:
		a._advance(DT)
	check(a._wave > 0.9, "second greeting edge")
	s.greeting = false
	a.sync_survivor(s)
	a._advance(DT)
	check(a._wave > 0.5 and a._wave < 0.9, "lower smoothly on interruption")
	a.reset()
	check(a._wave == 0 and a._phase == 0 and not a.visible, "reset during wave")
	s.greeting = true
	a.sync_survivor(s)
	a._advance(0.12)
	check(a._wave > 0 and a._wave < 0.5 and a.visible, "same ID reconnect")
	a._update_distance(29**2)
	check(a._far and a._distant.visible and not a._torso.visible and not a._legs[0].visible, "far")
	a._update_distance(26**2)
	check(a._far, "far hysteresis")
	s.position.x += 0.15
	a.sync_survivor(s)
	a._update_distance(24**2)
	a._advance(DT)
	check(not a._far and a._wave == 0 and a._phase == 0 and a._torso.visible, "near, no replay")
	s.greeting = false
	for jump in [0.1,3.0,0.1]:
		s.position.x += 0.04
		a.sync_survivor(s)
		a._advance(DT)
		check(a._stride > 0, "resumed")
		s.position.x += jump
		if jump < 1 and s.id != 9:
			s.id = 9
		a.sync_survivor(s, jump < 1 and a._id == 9)
		check(a.position == s.position and a._phase == 0 and a._stride == 0, "identity, teleport, correction")

func invalid(a: Resident) -> void:
	var good := row(1,Vector3(2,3,4),0.5,true)
	a.sync_survivor(good)
	a._advance(0.2)
	var pose := a.transform
	var hand := a._forearms[1].transform
	var bad := {"id":[0,-1,4294967296,1.5], "position":[Vector3(NAN,1,1),Vector3(1,INF,2),Vector3(1,-1,2),0],
		"faction":[0,3,"1"], "yaw":[INF,NAN,4.0,"0"], "greeting":[1,null]}
	for key in bad:
		var sample := good.duplicate()
		sample.erase(key)
		check(not a.sync_survivor(sample), "missing " + key)
		for value in bad[key]:
			sample[key] = value
			check(not a.sync_survivor(sample,true), "reject " + key)
			check(a.transform == pose and a._forearms[1].transform == hand and a._id == good.id
				and a._faction == 1 and a._elapsed == 0.2, "invalid is atomic")

func passive() -> bool:
	return root.unfocusable and DisplayServer.window_get_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS) \
		and root.size == dimensions and OS.get_environment("EXA_AUDIT_PARENT").to_int() > 0 \
		and RenderingServer.get_current_rendering_method() == "forward_plus"

func prop(parent: Node, at: Vector3, size: Vector3, color: Color) -> void:
	var node := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = size
	var material := StandardMaterial3D.new()
	material.albedo_color = color
	box.material = material
	node.mesh = box
	node.position = at
	parent.add_child(node)

func gallery(pair: Array[Resident]) -> void:
	var world := WorldEnvironment.new()
	var env := Environment.new()
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color("9cb5c1")
	env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	env.ambient_light_color = Color("e1edff")
	env.ambient_light_energy = 0.65
	world.environment = env
	root.add_child(world)
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-46,146,0)
	sun.light_energy = 1.5
	sun.shadow_enabled = true
	root.add_child(sun)
	prop(root,Vector3(0,-0.05,0),Vector3(80,0.1,80),Color("807e71"))
	var posts := Node3D.new()
	root.add_child(posts)
	for side in [-1,1]:
		for i in 4:
			prop(posts,Vector3(side*1.55,0.25+0.5*i,0.8),Vector3(0.14,0.5,0.14),
				Color("463e37") if i%2 else Color("efe1bc"))
	camera = Camera3D.new()
	camera.fov = 32
	root.add_child(camera)
	for i in 2:
		pair[i].sync_survivor(row(i+1,Vector3(0.75-i*1.5,0,0)),true)
		pair[i].set_process(false)
	await shot("01-front",Vector3(0,1.32,-4.1))
	await shot("02-rear",Vector3(0,1.42,4.3))
	posts.hide()
	await shot("03-aid",Vector3(1.55,1.5,-1.83),Vector3(0.75,1.29,0))
	await shot("04-crew",Vector3(-1.55,1.5,-1.83),Vector3(-0.75,1.29,0))
	await shot("04-kit",Vector3(0,1.75,2.75),Vector3(0,1.12,0))
	for i in 2:
		pair[i].sync_survivor(row(i+1,pair[i].position,PI/2),true)
		pair[i].set_process(false)
	await shot("04-profile",Vector3(0,1.18,-4.2))
	for i in 2:
		pair[i].sync_survivor(row(i+1,pair[i].position),true)
		pair[i].set_process(false)
	for tick in range(1,26):
		for i in 2:
			pair[i].sync_survivor(row(i+1,Vector3(0.75-i*1.5,0,-0.04*tick)))
			pair[i].set_process(false)
			pair[i]._advance(DT)
		if tick in [7,14,21]:
			await shot("05-step-%02d" % tick,Vector3(2.85,1.22,-3.86),Vector3(0,0.88,-0.04*tick))
	for actor in pair:
		for i in 20:
			actor._advance(DT)
	await shot("06-stop",Vector3(-2.65,1.33,2.75),Vector3(0,0.89,-1))
	for i in 2:
		pair[i].sync_survivor(row(i+1,pair[i].position,0.0,true))
		pair[i].set_process(false)
		for tick in 15:
			pair[i]._advance(DT)
	await shot("07-greet",Vector3(0,1.22,-5.1),Vector3(0,0.9,-1))
	env.ambient_light_energy = 0.22
	sun.light_energy = 0.31
	await shot("08-dusk",Vector3(-1.8,1.45,-5.1),Vector3(0,0.9,-1))
	env.ambient_light_energy = 0.65
	sun.light_energy = 1.5
	for actor in pair:
		for i in 30:
			actor._advance(DT)
	await shot("09-middle",Vector3(0,1.51,-10),Vector3(0,0.9,-1))
	camera.fov = 9
	await shot("10-far",Vector3(0,1.51,-32),Vector3(0,0.9,-1))
	check(pair[0]._far and pair[1]._far, "distant capture uses LOD")
	camera.fov = 32
	await shot("11-return",Vector3(0,1.51,-5),Vector3(0,0.9,-1))
	check(not pair[0]._far and not pair[1]._far, "near restored")
	for tick in range(1,9):
		for i in 2:
			pair[i].sync_survivor(row(i+1,Vector3(0.75-i*1.5,0,-1+0.04*tick),PI))
			pair[i]._advance(DT)
	await shot("12-inbound",Vector3(-2,1.28,-4.8),Vector3(0,0.9,-0.68))

func shot(label: String, at: Vector3, target := Vector3(0,0.9,0)) -> void:
	camera.look_at_from_position(at,target)
	for child in root.get_children():
		if child is Resident:
			child._update_distance(at.distance_squared_to(child.position))
	for i in 5:
		await process_frame
	await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(passive() and image.get_size() == dimensions, "capture " + label)
	check(image.save_png(OS.get_environment("APPDATA").path_join(label + ".png")) == OK, "save " + label)
	print("CAPTURE ", label, " ", image.get_size(), " focused=", root.has_focus())
