extends "res://tests/vehicle_visual.gd"
## Production vehicle and joints in an isolated display fixture.
const Driver = preload("res://src/driver_visual.gd")
const BIG := 0x7fffffffffffffff
const PLAYER := 0x7fffffff
const CENTRE := Vector3(0,0.96,0)
const EYE := Vector3(0,1.88,0)

func row(player := PLAYER, at := Vector3.ZERO, yaw := 0.0, hp := FULL) -> Dictionary:
	return {"id":BIG, "anchor":at, "yaw":yaw, "driver":player,
		"view":Vector2(yaw,0), "durability":PackedInt32Array(hp)}

func run() -> void:
	var graphics := DisplayServer.get_name() != "headless"
	if graphics:
		for i in 5: await process_frame
		root.unfocusable = true
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
		dimensions = Vector2i(800,500) if OS.get_environment("EXA_AUDIT_SIZE") == "800x500" else Vector2i(1280,800)
		check(passive(), "embedded no-focus Forward+")
		print("WINDOW ", root.size, " no_focus=", root.unfocusable, " focused=", root.has_focus(),
			" renderer=", RenderingServer.get_current_rendering_method())
	var car := Driver.new()
	root.add_child(car)
	bindings(car)
	travel(car)
	look_around(car)
	cycle(car)
	var foot: Transform3D = car._shoes[0].global_transform
	for i in 8: await process_frame
	check(foot == car._shoes[0].global_transform and not car._rider.is_processing(), "no walk clock")
	if graphics and not failed:
		await captures(car)
	car.sync_driver(row(), 0)
	var mesh: WeakRef = weakref(car._crank.mesh)
	var jacket: WeakRef = weakref(car._clothes.jacket)
	var library: WeakRef = weakref(car._models)
	car.free()
	for i in 3: await process_frame
	check(mesh.get_ref() == null and jacket.get_ref() == null and library.get_ref() == null, "last owner frees")
	print("CHECKS=", checks)
	print("DRIVER_VISUAL_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)

func bindings(car: Driver) -> void:
	check(car.sync_driver(row(0), 0) and car._crank == null, "empty")
	var parked: Mesh = car.get_node("Seat").mesh
	check(car.sync_driver(row(), 0) and car.driver_id() == PLAYER and car._vehicle_id == BIG, "max IDs")
	var other := Driver.new()
	root.add_child(other)
	var peer := row(1)
	peer.id = 1
	other.sync_driver(peer, 2)
	check(car._clothes == other._clothes and car._shoes[0].mesh == other._shoes[1].mesh \
		and car._crank.mesh == other._crank.mesh and car._rider._head.mesh == other._rider._head.mesh, "shared")
	other.free()
	var old: WeakRef = weakref(car._rider)
	var old_shoe: WeakRef = weakref(car._shoes[0].mesh)
	car.sync_driver(row(PLAYER, Vector3.FORWARD), 0)
	var phase := car._phase
	check(car.sync_driver(row(PLAYER, car.position), PLAYER) and old.get_ref() == null \
		and old_shoe.get_ref() == null and car._crank.is_visible_in_tree(), "first person controls only")
	check(car._phase == phase and car.find_children("*","MeshInstance3D",true,false).size() == 13, "local phase")
	car.sync_driver(row(PLAYER, car.position), 0)
	check(car._phase == phase and car._rider.visible, "spectator")
	old = weakref(car._rider)
	for pair in [["id",0],["id",-1],["id",1.5],["driver",-1],["driver",1<<31],["driver","1"],
			["yaw",NAN],["yaw",7.0],["anchor",Vector3(INF,0,0)],["anchor",Vector3(0,-1,0)],
			["view",Vector2(0,NAN)],["view",Vector2(0,1.6)],["view",Vector2(-7,0)],
			["durability",FULL],["durability",PackedInt32Array([100])],
			["durability",PackedInt32Array([-1,100,100,100,100])],
			["durability",PackedInt32Array([100,100,0,100,100])],
			["durability",PackedInt32Array([100,100,100,101,100])]]:
		var bad := row(1)
		bad[pair[0]] = pair[1]
		check(not car.sync_driver(bad, 1), "reject " + pair[0])
	check(not car.sync_driver({}, 0) and not car.sync_driver(row(), 1<<31), "missing or invalid viewer")
	check(car._rider == old.get_ref() and car._phase == phase and car.position == Vector3.FORWARD \
		and car.driver_id() == PLAYER and car._vehicle_id == BIG, "atomic rejection")
	check(car.sync_driver(row(1), 0) and old.get_ref() == null and car._phase == 0, "new driver")
	car.sync_driver(row(1, Vector3.FORWARD), 0)
	old = weakref(car._rider)
	check(car.sync_driver(peer, 0) and old.get_ref() == null and car._phase == 0, "same driver new car")
	for hp in [[100,100,90,-1,-1],[100,100,90,100,-1],[100,100,90,-1,100],[0,99,90,100,0]]:
		check(car.sync_driver(row(1,Vector3.ZERO,0,hp), 0) and car._rider.visible, "occupied variants")
		check((car.get_node("Engine").mesh == null) == (hp[3] < 0) \
			and (car.get_node("CargoBox").mesh == null) == (hp[4] < 0), "modules")
	check(car.get_node(PATHS[0]).mesh.resource_name.ends_with("BROKEN") and car.driver_id() == 1, "impact")
	check(car.sync_driver(row(0), 0) and car._rider == null and car._crank == null \
		and car.get_node("Seat").mesh == parked, "leave restores empty seat")
	car.sync_driver(row(), 0)
	check(car.sync_vehicle(3,Vector3.ZERO,0,[100,100,-1,-1,-1]) and car.get_node("Seat").mesh == null \
		and car.driver_id() == 0, "legacy disassembly")
	car.sync_driver(row(), 0)
	old = weakref(car._rider)
	car.reset()
	check(old.get_ref() == null and car.driver_id() == 0 and not car.visible and car._crank == null, "disconnect")
	car.sync_driver(row(PLAYER, Vector3.FORWARD), 0)
	check(car._phase == 0 and car._rider != null, "reconnect")
	car.reset()
	print("BINDINGS empty max IDs viewer change invalid swap modules impact leave pool PASS")

func travel(car: Driver) -> void:
	car.sync_driver(row(1,Vector3.ZERO,TAU-0.1), 0)
	var turn := row(1,Vector3(0,0.5,-0.25),0.1)
	turn.view = Vector2(TAU-0.1,1.5)
	car.sync_driver(turn, 0)
	angles(car, -1)
	var body := car._rider
	var face := car.global_basis.transposed() * body._head.global_basis
	check(face.is_equal_approx(Basis(Vector3.UP,0.2)*Basis(Vector3.RIGHT,0.24)), "wrap and pitch")
	check(car._rider.global_position == car.position + Vector3.UP*0.30 and car._rider.global_basis == car.global_basis, "mount")
	var p := car._phase
	check(is_equal_approx(p,-0.25*TAU/5), "signed chord")
	car.sync_driver(turn, 0)
	check(car._phase == p, "repeat")
	turn.view = Vector2(PI+0.1,0)
	turn.anchor.y = 0
	car.sync_driver(turn, 0)
	check(car._phase == p and body._head.global_basis.is_equal_approx(car.global_basis), "rear wrap and vertical")
	car.sync_driver(row(1,Vector3.ZERO,-0.1), 0)
	angles(car, 0)
	check(is_zero_approx(car._phase), "reverse")
	car.sync_driver(row(1,Vector3.FORWARD,0.1), 0)
	var lateral := car.position + Vector3(cos(0.1),0,sin(0.1))*0.3
	p = car._phase
	car.sync_driver(row(1,lateral,0.1), 0)
	check(car._phase == p, "lateral correction")
	car.sync_driver(row(1,Vector3.FORWARD*1.1), 0, true)
	angles(car, 0)
	check(car._phase == 0, "snap")
	car.sync_driver(row(1,Vector3.FORWARD*1.4), 0)
	car.sync_driver(row(1,Vector3.FORWARD*5), 0)
	angles(car, 0)
	check(car._phase == 0, "jump")
	print("TRAVEL wrapped turn lift duplicate stop reverse snap jump PASS")

func look_around(car: Driver) -> void:
	var sample := row()
	car.sync_driver(sample, 0, true)
	var rider := car._rider
	var head := rider._head
	var vertices: PackedVector3Array = head.mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
	var peak := 0.0
	var rear := 0.0
	var eyes := head.global_transform * Vector3(0,0.21,-0.20)
	for pitch in [-1.5,0.0,1.5]:
		var previous := Vector3.ZERO
		for i in 73:
			sample.view = Vector2(i*TAU/72,pitch)
			car.sync_driver(sample, 0)
			var facing := -head.global_basis.z
			check(i == 0 or previous.angle_to(facing) < 0.1, "continuous rear sweep")
			previous = facing
			var bottom := INF
			for point in vertices:
				var v := head.global_transform * point
				peak = maxf(peak, v.y)
				bottom = minf(bottom,v.y)
				rear = maxf(rear,v.z)
			check(bottom > 1.25 and peak < 2.05 and rear < 0.4, "head above cargo and below clearance")
	for arm in rider._forearms:
		var bounds := arm.global_transform * arm.get_aabb()
		check(bounds.end.z < 0.18 and bounds.position.y > 0.98, "hands clear backrest and knees")
	print("LOOK eyes=", eyes, " crown_max=", peak, " head_rear_max=", rear)

func cycle(car: Driver) -> void:
	car.sync_driver(row(), 0, true)
	var nodes := car.find_children("*","MeshInstance3D",true,false)
	var cache := car._models._cache.size()
	var seat := car._slots[2]
	var hips: MeshInstance3D = car._rider.get_node("Hips")
	var ground := INF
	var engine_gap := INF
	var crank_gap := INF
	var pin_gap := INF
	var crank: PackedVector3Array = car._crank.mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
	var frame_top: float = car.get_node("Frame").get_aabb().end.y
	var front: float = car.get_node("Engine").position.z + car.get_node("Engine").get_aabb().end.z
	var cushion := false
	var grips := [false,false]
	for v: Vector3 in seat.mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]:
		if is_equal_approx(v.y,0.395) and is_equal_approx(absf(v.x),0.225): cushion = true
		for i in 2:
			var grip := Vector3(-0.26 if i == 0 else 0.26,0.83,-0.42)
			if is_equal_approx(absf(v.x - grip.x),0.07) and is_equal_approx(Vector2(v.y,v.z).distance_to(Vector2(0.83,-0.42)),0.0275):
				grips[i] = true
	check(cushion and grips.all(func(x): return x), "real seat and grip vertices")
	check(is_equal_approx(hips.get_aabb().position.y + seat.position.y, 0.695), "seated contact")
	for step in 121:
		var yaw := step*0.02
		var heading := yaw-0.01
		var at := car.position
		if step > 0: at += Vector3(sin(heading),0,-cos(heading))*5.0/120
		at.y = 0.5 if step in range(40,80) else 0.0
		check(car.sync_driver(row(PLAYER,at,yaw), 0), "cycle")
		var local := car.global_transform.affine_inverse()
		var rider := car._rider
		var sum := Vector3.ZERO
		for i in 2:
			var side := -1 if i == 0 else 1
			var hand := local * (rider._forearms[i].global_transform * Vector3(0,-0.29,0))
			check(hand.distance_to(Vector3(side*0.26,1.13,-0.42)) < 0.00001, "glove on grip")
			var pedal := car._pedals[i]
			var contact := local * pedal.global_position
			sum += contact
			var angle := -TAU*step/120.0
			var expected := Vector3(side*0.17,0.42+side*0.06*cos(angle),-0.31+side*0.06*sin(angle))
			check(contact.distance_to(expected) < 0.00001, "signed phase")
			var shoe := car._shoes[i]
			var sole := local * shoe.global_transform * shoe.get_aabb()
			var plate := local * pedal.global_transform * pedal.get_aabb()
			check(absf(sole.position.y - plate.end.y) < 0.00001 and sole.position.x < plate.position.x \
				and sole.end.x > plate.end.x and sole.position.z < plate.position.z and sole.end.z > plate.end.z, "flat shoe contact")
			ground = minf(ground,sole.position.y)
			engine_gap = minf(engine_gap,sole.position.z-front)
			for vertex in crank:
				if side*vertex.x < 0: continue
				var v := local * (car._crank.global_transform * vertex)
				if side*v.x < 0.07:
					crank_gap = minf(crank_gap,minf(absf(sole.position.x),absf(sole.end.x))-absf(v.x))
				else:
					pin_gap = minf(pin_gap,sole.position.y-v.y)
			check(sole.position.y > frame_top and sole.position.z > front and crank_gap > 0 and pin_gap > 0, "deck engine and crank")
			check(rider._legs[i].rotation.x > 1.0 and rider._boots[i].rotation.x < -0.7, "folded joints")
		check(sum.distance_to(Vector3(0,0.84,-0.62)) < 0.00001, "opposed pedals")
		for j in 4:
			var wheel := car._wheels[j]
			var centre := Vector3(-0.58 if j%2 == 0 else 0.58,0.25,-0.76 if j < 2 else 0.76)
			check((local*wheel.global_position).distance_to(centre) < 0.00001, "wheel mount")
	check(nodes == car.find_children("*","MeshInstance3D",true,false) and car._models._cache.size() == cache, "no growth")
	print("CYCLE samples=121 nodes=", nodes.size(), " cache=", cache, " min_ground=", ground,
		" frame_top=", frame_top, " engine_gap=", engine_gap, " crank_arm_gap=", crank_gap, " pin_gap=", pin_gap)

func captures(car: Driver) -> void:
	setup_gallery()
	camera.fov = 35
	var front := Vector3(2.8,2.10,-3.75)
	car.sync_driver(row(0), 0, true)
	await shot("00-empty", front, CENTRE)
	car.sync_driver(row(), 0)
	await shot("01-full", front, CENTRE)
	await shot("02-back", Vector3(-2.4,2.25,3.45), CENTRE)
	await shot("03-face", Vector3(-0.94,1.59,-2.02), Vector3(0,1.43,-0.15))
	for i in 4:
		var at := Vector3.FORWARD * i * 1.25
		car.sync_driver(row(PLAYER,at), 0)
		await shot("04-right-%d" % i, at+Vector3(3.8,1,-0.2), at+CENTRE)
		await shot("05-left-%d" % i, at+Vector3(-1.58,0.64,-0.55), at+Vector3(0,0.74,-0.25))
	car.sync_driver(row(PLAYER,Vector3.ZERO,0,[100,100,100,-1,-1]), 0, true)
	await shot("06-pedal", Vector3(0.65,0.67,-1.73), Vector3(0,0.72,-0.21))
	var bend := row(PLAYER,Vector3(0.5,0,-0.8),1.0)
	bend.view = Vector2(0.22,-0.1)
	car.sync_driver(bend, 0)
	await shot("07-turn", front+car.position, car.position+CENTRE)
	camera.fov = 7
	await shot("08-far", Vector3(30,6,-10), car.position+CENTRE)
	check(car._rider._legs[0].is_visible_in_tree() and not car._rider._distant.visible, "far seated")
	camera.fov = 35
	bend.anchor -= Vector3(sin(0.8),0,-cos(0.8))*0.65
	bend.yaw = 0.6
	car.sync_driver(bend, 0)
	await shot("08-return", car.position+Vector3(-3.8,1.55,1.9), car.position+CENTRE)
	check(car._rider._legs[0].is_visible_in_tree() and not car._rider._distant.visible, "near seated")
	car.sync_driver(row(PLAYER,Vector3.ZERO,0,[0,100,100,100,100]), 0, true)
	await shot("09-impact", front, CENTRE)
	var next := row(123)
	next.view = Vector2(0.78,0)
	car.sync_driver(next, 0)
	await shot("10-swap", front, CENTRE)
	camera.fov = 72
	car.sync_driver(next, 123)
	await shot("11-forward", EYE, EYE+Vector3.FORWARD)
	await shot("12-down", EYE, Vector3(0,0.48,-0.4))
	car.sync_driver(row(123,Vector3.BACK*1.25), 123)
	await shot("13-reverse", car.position+EYE, car.position+Vector3(0,0.48,-0.4))
	await shot("14-road", car.position+EYE, car.position+Vector3(0,0.48,-4))
