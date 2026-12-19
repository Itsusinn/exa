extends SceneTree
## godot --headless --path godot --script res://tests/first_person_view.gd
const View = preload("res://src/first_person_view.gd")
var failed := false

func _initialize() -> void:
	_run.call_deferred()

func check(ok: bool, message: String) -> void:
	if not ok:
		push_error(message)
		failed = true

func _run() -> void:
	var camera := Camera3D.new()
	camera.near = 0.05
	root.add_child(camera)
	var view := View.new()
	camera.add_child(view)
	var state := {"ready":true, "dead":false, "grounded":true, "flying":false,
		"position":Vector3.ZERO, "selected_slot":1, "inventory_slots":[{},{}]}
	view.present(state,true,0.0)
	var relaxed := view._glove.mesh
	check(view.visible and not view._item.visible,"empty hand")
	for id in ["exa:crowbar","exa:stone","exa:supplies","exa:field_supplies","exa:tank"]:
		state.inventory_slots[1] = {"item_id":id,"quantity":1}
		view.present(state,true,0.01)
		check(view._switch > 0.0 and view._item.visible,"switch to " + id)
		var part := view._item.get_child(0) as MeshInstance3D
		check(part.mesh.resource_name == id and view._glove.mesh != relaxed,"grip and model " + id)
		view.present(state,true,0.5)
		for action in View.DURATIONS:
			view.play_action(action)
			for step in 10:
				view.present(state,true,float(View.DURATIONS[action]) / 10.0)
				if step == 4:
					check(view._wrist.position.z < -0.5,"reach " + action)
				for mesh in [view._glove,view._sleeve,part]:
					var bounds: AABB = mesh.global_transform * mesh.mesh.get_aabb()
					check(bounds.end.z < -camera.near and bounds.position.z > -0.18,"depth " + id + action)
			view.present(state,true,0.01)
			check(view._action == "" and view._wrist.transform.is_equal_approx(Transform3D.IDENTITY),"recover " + action)
	for part in view.find_children("*","MeshInstance3D",true,false):
		check(part.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF,"shadow")
		check(part.gi_mode == GeometryInstance3D.GI_MODE_DISABLED,"GI")
	for fov: float in [55.0,72.0,100.0]:
		for aspect: float in [0.75,1.0,1.6,2.4]:
			view._frame(fov,aspect)
			var half_height := -view.position.z * tan(deg_to_rad(fov * 0.5))
			var x: float = view.position.x / (aspect * half_height)
			check(x > 0.4 and x < 0.7 and is_equal_approx(view.position.y / half_height,-0.54),"framing")
	state.selected_slot = 0
	view.present(state,true,0.5)
	check(view._glove.mesh == relaxed and not view._item.visible,"reuse empty hand")
	state.position.x = 0.2
	view.present(state,true,0.05)
	check(view._stride > 0.0,"walk")
	state.grounded = false
	state.position.y = 0.2
	view.present(state,true,0.05)
	check(view._lift < 0.0,"jump")
	state.grounded = true
	view.present(state,true,0.05)
	check(view._landing > 0.0,"land")
	view.play_action("mine")
	state.position.x = 64
	view.present(state,true,0.01)
	check(view._action == "" and view._stride == 0 and view._landing == 0,"teleport")
	for reason in ["inactive","dead","disconnect"]:
		view.play_action("pickup")
		state.dead = reason == "dead"
		state.ready = reason != "disconnect"
		view.present(state,reason != "inactive",0.01)
		view.play_action("melee")
		check(not view.visible and view._action == "",reason)
		state.dead = false
		state.ready = true
		view.present(state,true,0.01)
		check(view.visible and view._action == "","fresh session")
	camera.free()
	quit(1 if failed else 0)
