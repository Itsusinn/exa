extends Node3D
## One outstanding observation. There is no command receipt, so overlapping
## edits are ambiguous. Never retarget a pending edit from the live crosshair.
const LIMIT := 48
const TIMEOUT_MS := 850
const MAX_DROPS := 16
const FACES := [Vector3i.UP, Vector3i.DOWN, Vector3i.LEFT, Vector3i.RIGHT, Vector3i.FORWARD, Vector3i.BACK]
enum Observation { IDLE, WAITING, AMBIGUOUS }
var _observation := Observation.IDLE
var _deadline := 0
var _target: Dictionary = {}
var pending: Dictionary:
	get: return _target
var blocked_until: int:
	get: return _deadline if _observation == Observation.AMBIGUOUS else 0
var pieces: Array[MeshInstance3D] = []
var motions: Array[Dictionary] = []
var materials := {}
var cube := BoxMesh.new()
var rng := RandomNumberGenerator.new()
var _detailed: bool

func _init(detailed := true) -> void:
	_detailed = detailed

func _stop_observing() -> void:
	_observation = Observation.IDLE
	_target = {}

func reset_effects() -> void:
	_stop_observing()
	for piece in pieces: piece.hide()
	motions.clear()

func observe(action: String, state: Dictionary, target: Dictionary, read_cell: Callable, now: int) -> void:
	if _observation != Observation.IDLE and now < _deadline:
		_target = {}
		_observation = Observation.AMBIGUOUS
		_deadline = now + TIMEOUT_MS
		return
	_stop_observing()
	var cells := []
	var drops := []
	var item_id := ""
	if action == "pickup":
		for item in target.get("drops",state.items):
			if item.position.distance_to(state.body_position) < 2.0:
				if drops.size() >= MAX_DROPS: return
				drops.append(item)
		if drops.is_empty(): return
	else:
		if target.is_empty(): return
		if action == "mine":
			item_id = target.item_id
			cells.append(target.position)
		else:
			item_id = state.inventory_slots[state.selected_slot].get("item_id","")
			for face in FACES:
				var cell: Vector3i = target.position + face
				if read_cell.call(cell) == "air": cells.append(cell)
		if item_id.is_empty() or cells.is_empty(): return
	_observation = Observation.WAITING
	_deadline = now + TIMEOUT_MS
	_target = {"action":action, "cells":cells, "drops":drops,
		"id":item_id, "before":state.inventory, "revision":state.inventory_revision,
		"log":state.journal, "generation":state.generation, "life":state.life_generation,
		"player":state.player_id, "status":state.status}

func _quantity(rows: Array, id: String) -> int:
	var total := 0
	for row in rows:
		if row.item_id == id: total += row.quantity
	return total

func confirm(state: Dictionary, read_cell: Callable, now: int) -> void:
	if now >= _deadline and _observation != Observation.IDLE: _stop_observing()
	if _observation != Observation.WAITING: return
	var p := _target
	if (not state.ready or not state.connected or state.dead
			or state.generation != p.generation or state.life_generation != p.life
			or state.player_id != p.player or state.status != p.status
			or not state.container_error.is_empty()):
		_stop_observing()
		return
	if state.inventory_revision == p.revision:
		# Losing coverage breaks continuity even if the cell reloads before inventory.
		for cell in p.cells:
			if read_cell.call(cell) == "":
				_stop_observing()
				break
		return
	if state.inventory_revision != p.revision + 1:
		_stop_observing()
		return
	if p.action == "pickup":
		var removed := []
		for drop in p.drops:
			var message := "Player %d picked up %s." % [p.player, drop.name]
			if state.journal.count(message) <= p.log.count(message): continue
			if _quantity(state.inventory,drop.item_id) != _quantity(p.before,drop.item_id) + 1: continue
			if state.items.any(func(row): return row.id == drop.id): continue
			if state.get("ground_batches",[]).any(func(batch): return batch.ids.has(drop.id)): continue
			removed.append(drop)
		if removed.size() == 1:
			_burst(removed[0].position + Vector3.UP * 0.25, Color("e5b562"), 5, 0.032, "pickup")
		_stop_observing()
		return
	var placing: bool = p.action == "place"
	var change := _quantity(state.inventory,p.id) - _quantity(p.before,p.id)
	if change != (-1 if placing else 1):
		_stop_observing()
		return
	# Chunk and inventory snapshots can arrive in either order.
	var matches := []
	for cell in p.cells:
		var actual: String = read_cell.call(cell)
		if actual.is_empty():
			_stop_observing()
			return
		if actual == (p.id if placing else "air"): matches.append(cell)
	if matches.is_empty(): return
	_stop_observing()
	if matches.size() != 1: return
	var center := Vector3(matches[0]) + Vector3.ONE * 0.5
	if placing:
		_burst(center + Vector3.UP * 0.52, _tint(p.id).lightened(0.2), 5, 0.041, "place")
	else:
		_burst(center, _tint(p.id), 9, 0.079)

func _tint(id: String) -> Color:
	if "wood" in id or id in ["exa:plank","exa:chest"]: return Color("a47750")
	if "leaves" in id or id == "exa:grass": return Color("728554")
	if "sand" in id: return Color("cebb89")
	if id in ["exa:dirt","exa:clay"]: return Color("926e53")
	if id in ["exa:snow","exa:ice"]: return Color("c7dce4")
	if id in ["exa:basalt","exa:coal_ore"]: return Color("464548")
	return Color("90918d")

func hurt(eye: Transform3D) -> void:
	_burst(eye * Vector3(0.19,-0.12,-0.46),Color("a44735"),5,0.018)

func _burst(origin: Vector3, tint: Color, count: int, size: float, action := "") -> void:
	if not materials.has(tint):
		var mat := StandardMaterial3D.new()
		mat.albedo_color = tint
		mat.roughness = 0.92
		materials[tint] = mat
	for i in count:
		var index := motions.size()
		if index >= LIMIT: return
		if index == pieces.size():
			var piece := MeshInstance3D.new()
			piece.mesh = cube
			piece.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			piece.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
			add_child(piece)
			pieces.append(piece)
		var node := pieces[index]
		node.material_override = materials[tint]
		node.position = origin
		node.rotation = Vector3(rng.randf(),rng.randf(),rng.randf()) * TAU
		node.scale = Vector3(1.0,0.68,0.86) * size * rng.randf_range(0.65,1.15)
		node.transparency = 0.0
		node.show()
		var velocity := Vector3(rng.randf_range(-1.25,1.25),rng.randf_range(0.65,2.0),rng.randf_range(-1.25,1.25))
		if _detailed and not action.is_empty():
			var radial := Vector3.RIGHT.rotated(Vector3.UP, TAU * i / count)
			if action == "pickup":
				node.position += radial * 0.15
				velocity = Vector3.UP * (2.2 + i * 0.13) - radial * 0.48
			elif action == "place":
				node.position += radial * 0.32
				velocity = Vector3.UP * 0.67 + radial * 1.46
		motions.append({"velocity":velocity, "age":0.0, "life":rng.randf_range(0.25,0.46)})

func step(delta: float) -> void:
	for i in range(motions.size()-1,-1,-1):
		var motion := motions[i]
		var node := pieces[i]
		motion.age += delta
		if motion.age >= motion.life:
			node.hide()
			var last := motions.size()-1
			pieces[i] = pieces[last]
			pieces[last] = node
			motions[i] = motions[last]
			motions.pop_back()
			continue
		node.position += motion.velocity * delta + Vector3.DOWN * (4.9 * delta * delta)
		motion.velocity.y -= 9.8 * delta
		node.rotate_y(delta * 7.5)
		node.transparency = smoothstep(0.48,1.0,motion.age / motion.life)
