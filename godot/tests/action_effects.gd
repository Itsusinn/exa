extends SceneTree
const Effects = preload("res://src/action_effects.gd")
const CELL := Vector3i(-3,8,6)
const STONE := {"item_id":"exa:stone","quantity":1}
const TARGET := {"item_id":"exa:stone","position":CELL}
var failed := false
var cells := {}
var fx := Effects.new()

func _initialize() -> void: call_deferred("run")

func check(ok: bool, label: String) -> void:
	if ok: print("PASS: ",label)
	else:
		failed = true
		push_error(label)

func read_cell(pos: Vector3i) -> String:
	return cells.get(pos,"air")

func snapshot() -> Dictionary:
	return {"ready":true,"connected":true,"dead":false,"generation":2,"life_generation":1,
		"player_id":7,"inventory_revision":10,"inventory":[],"selected_slot":0,
		"inventory_slots":[{}],"container_error":"","journal":[],"items":[],
		"status":"connected","body_position":Vector3.ZERO}

func run() -> void:
	root.add_child(fx)
	var s := snapshot()
	cells[CELL] = "exa:stone"
	fx.observe("mine",s,TARGET,read_cell,100)
	fx.confirm(s.duplicate(true),read_cell,110)
	check(fx.motions.is_empty(),"snapshot replacement alone is silent")
	s.inventory_revision += 1
	s.inventory = [STONE]
	fx.confirm(s,read_cell,120)
	check(fx.motions.is_empty(),"inventory alone does not confirm mining")
	cells[CELL] = "air"
	fx.confirm(s,read_cell,130)
	fx.confirm(s,read_cell,140)
	check(fx.motions.size() == 9 and fx.pieces[0].position == Vector3(CELL)+Vector3.ONE*0.5,"one burst at original negative-coordinate target")
	fx.step(1.0)
	s.inventory_slots = [STONE]
	cells[CELL] = "exa:stone"
	fx.observe("place",s,TARGET,read_cell,150)
	cells[CELL + Vector3i.UP] = "exa:stone"
	fx.confirm(s,read_cell,160)
	check(fx.motions.is_empty(),"neighbor change without consumption is silent")
	s.inventory = []
	s.inventory_revision += 1
	fx.confirm(s,read_cell,170)
	check(fx.motions.size() == 5,"dust follows consumption and exact air to block change")
	check(fx.motions.all(func(motion): return motion.velocity.y < 0.8),"placement dust stays low")
	for scenario in ["reject","timeout","rapid","reconnect","life","dead","unknown","revision","send","disconnect"]:
		fx.reset_effects()
		s = snapshot()
		cells[CELL] = "exa:stone"
		fx.observe("mine",s,TARGET,read_cell,200)
		var now := 220
		if scenario == "rapid": fx.observe("mine",s,TARGET,read_cell,201)
		cells[CELL] = "air"
		s.inventory_revision += 1
		s.inventory = [STONE]
		match scenario:
			"reject": s.container_error = "操作过快"
			"timeout": now += Effects.TIMEOUT_MS
			"reconnect": s.generation += 1
			"life": s.life_generation += 1
			"dead": s.dead = true
			"unknown": cells[CELL] = ""
			"revision": s.inventory_revision += 1
			"send": s.status = "queue full"
			"disconnect": s.connected = false
		fx.confirm(s,read_cell,now)
		check(fx.motions.is_empty() and fx.pending.is_empty(),scenario + " invalidates observation")
	fx.reset_effects()
	s = snapshot()
	cells[CELL] = "exa:stone"
	fx.observe("mine",s,TARGET,read_cell,300)
	cells[CELL] = ""
	fx.confirm(s,read_cell,310)
	cells[CELL] = "air"
	s.inventory_revision += 1
	s.inventory = [STONE]
	fx.confirm(s,read_cell,320)
	check(fx.pending.is_empty() and fx.motions.is_empty(),"reload before inventory cannot confirm a lost target")
	fx.observe("mine",s,TARGET,read_cell,400)
	fx.observe("mine",s,TARGET,read_cell,401)
	fx.observe("mine",s,TARGET,read_cell,402)
	check(fx.pending.is_empty() and fx.blocked_until == 402 + Effects.TIMEOUT_MS, "ambiguity extends on every overlapping edit")
	fx.observe("mine",s,TARGET,read_cell,402 + Effects.TIMEOUT_MS)
	check(not fx.pending.is_empty() and fx.blocked_until == 0, "observation resumes at the deadline")
	fx.reset_effects()
	for removed in [false,true]:
		s = snapshot()
		var drop := {"id":4294967295,"item_id":"exa:stone","name":"石块","position":Vector3.RIGHT}
		fx.observe("pickup",s,{"drops":[drop]},read_cell,450)
		s.ground_batches = [{"ids":PackedInt64Array([1] if removed else [1,drop.id])}]
		s.inventory = [STONE]
		s.inventory_revision += 1
		s.journal = ["Player 7 picked up 石块."]
		fx.confirm(s,read_cell,460)
		check(fx.motions.size() == (5 if removed else 0),"pickup checks the exact ID in packed batches")
		fx.reset_effects()
	for success in [false,true]:
		s = snapshot()
		s.items = [{"id":9,"item_id":"exa:stone","name":"石块","position":Vector3.RIGHT}]
		fx.observe("pickup",s,{},read_cell,500)
		s.items = []
		s.inventory = [STONE]
		s.inventory_revision += 1
		s.journal = ["Player %d picked up 石块." % (7 if success else 8)]
		fx.confirm(s,read_cell,520)
		check(fx.motions.size() == (5 if success else 0),"pickup needs matching local log, removal and gain")
	check(fx.motions.all(func(motion): return motion.velocity.y > 2.0),"confirmed pickup rises")
	for i in 100: fx.hurt(Transform3D.IDENTITY)
	check(fx.motions.size() == Effects.LIMIT and fx.get_child_count() == Effects.LIMIT,"bounded particle pool")
	fx.step(1.0)
	fx.hurt(Transform3D.IDENTITY)
	check(fx.motions.size() == 5 and fx.get_child_count() == Effects.LIMIT,"expired nodes reused")
	fx.reset_effects()
	check(fx.motions.is_empty() and fx.pieces.all(func(piece): return not piece.visible),"reset hides every particle")
	fx.free()
	quit(1 if failed else 0)
