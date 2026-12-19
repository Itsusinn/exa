extends SceneTree
## godot --headless --path godot --script res://tests/actor_visual.gd
const Actor := preload("res://src/actor_visual.gd")
var _failed := false

func _check(ok: bool, label: String) -> void:
	if not ok:
		push_error(label)
		_failed = true

func _initialize() -> void:
	var a := Actor.new()
	var b := Actor.new()
	var row := {"id": 3, "kind": 0, "position": Vector3(8, 2, 3), "yaw": PI/2, "hp": 8}
	a.sync_actor(row)
	b.sync_actor(row)
	_check(a.position == row.position and a.basis.z.is_equal_approx(Vector3.LEFT), "root and -yaw")
	_check(a._torso.mesh == b._torso.mesh and a._head.mesh == b._head.mesh, "shared geometry")
	_check(a._torso.get_child_count() == 3 and a.get_child_count() == 4, "bounded joints")
	var bounds: AABB = a._boots[0].transform * a._boots[0].mesh.get_aabb()
	_check(is_zero_approx(bounds.position.y + a._legs[0].position.y), "sole at origin")
	_check(is_equal_approx(a._head.mesh.get_aabb().end.y + 1.30, 1.77), "player height")
	var initial := a._torso.transform
	a._advance(0.5)
	_check(initial != a._torso.transform and a.position == row.position, "local breathing")
	row.position.y += 0.2
	a.sync_actor(row)
	a._advance(0.05)
	_check(a._stride == 0.0, "vertical displacement")
	row.position.x += 0.4
	a.sync_actor(row)
	a.sync_actor(row)
	a._advance(0.06)
	_check(a.position == row.position and a._legs[0].rotation.x > 0, "travel and immediate root")
	_check(a._arms[0].rotation.x < 0 and a._legs[1].rotation.x < 0, "opposed gait")
	for i in 30:
		a._advance(0.02)
	_check(a._legs[0].rotation == Vector3.ZERO and a._arms[0].rotation == Vector3.ZERO, "settle")
	row.hp = 10
	a.sync_actor(row)
	_check(a._hurt == 0, "healing")
	row.hp = 9
	a.sync_actor(row)
	_check(a._torso.rotation.z < 0 and b._torso.rotation.z == 0, "isolated recoil")
	a._advance(0.1)
	var decay := a._hurt
	a.sync_actor(row)
	_check(a._hurt == decay and decay < 1, "unchanged HP")
	a._advance(0.2)
	_check(a._hurt == 0 and a._torso.rotation.z == 0, "recovery")
	row.position.z += 10
	row.hp = 2
	a.sync_actor(row)
	_check(a.position == row.position and a._hurt == 0 and a._phase == 0, "teleport")
	row.kind = 1
	row.hp = 1
	a.sync_actor(row)
	_check(a._hurt == 0 and a._head.mesh != b._head.mesh, "kind rebuild")
	_check(a._torso.rotation.x < -0.08 and a._arms[0].rotation.x > 0.3, "enemy posture")
	a._update_distance(900)
	_check(a._distant.visible and not a._torso.visible and not a._legs[0].visible, "far mesh")
	row.position.z += 0.2
	a.sync_actor(row)
	a._update_distance(625)
	_check(a._far and a.position == row.position, "distance hysteresis and far root")
	a._update_distance(400)
	_check(not a._far and a._stride == 0 and a._travel == 0, "near reset")
	_check(a._forearms.size() == 2 and a._boots.size() == 2, "no duplicate joints on rebuild")
	row.id += 1
	row.kind = 0
	row.yaw = PI - 0.06
	a.sync_actor(row)
	_check(a._forearms[0].mesh == b._forearms[0].mesh and a._boots[1].mesh == b._boots[1].mesh,"shared distal parts")
	row.yaw = -PI + 0.06
	a.sync_actor(row)
	a._advance(0.02)
	_check(a._turn > 0.08 and a._turn < 0.12 and a._head.rotation.y < 0,"shortest turn and head leads")
	_check(a.basis.is_equal_approx(Basis(Vector3.UP,-row.yaw)), "turn never delays root")
	row.position.z += 0.06
	a.sync_actor(row)
	a._advance(0.02)
	var stride := a._stride
	var phase := a._phase
	a._advance(0.02)
	_check(a._stride == stride and a._phase == phase,"snapshot gap holds pose without extra travel")
	var vertices: PackedVector3Array = a._boots[0].mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
	for frame in 60:
		row.position.z += 0.055
		a.sync_actor(row)
		a._advance(1.0/60)
		var planted := 0
		for i in 2:
			var boot := a._boots[i]
			var foot := a._legs[i].transform * boot.transform
			var lowest := INF
			for v in vertices:
				lowest = minf(lowest,(foot * v).y)
			_check(lowest >= -0.0001,"boot stays above local ground")
			if absf(lowest) < 0.0001: planted += 1
			_check(boot.rotation.x <= 0.0 and a._forearms[i].rotation.x > 0.0,"joint direction")
		_check(planted in [1,2],"one foot planted")
	_check(a._turn == 0.0 and a._stride == 1.0,"turn settles during walk")
	row.id += 1
	row.hp -= 1
	a.sync_actor(row)
	_check(a._stride == 0 and a._hurt == 0 and a._coast == 0 and not a._pose(),"identity clears all motion")
	var old := Actor.new(false)
	old.sync_actor(row)
	_check(old._boots.is_empty() and old._forearms.is_empty() and old._head.mesh != a._head.mesh,"legacy model has no added joints")
	old.free()
	a.free()
	b.free()
	quit(1 if _failed else 0)
