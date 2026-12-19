extends SceneTree
var failed := false

func _initialize() -> void: call_deferred("run")

func check(ok: bool, label: String) -> void:
	if ok: print("PASS: ",label)
	else:
		failed = true
		push_error(label)

func run() -> void:
	var original := OS.get_environment("EXA_V6")
	var existed := OS.has_environment("EXA_V6")
	for enabled in [false,true]:
		OS.set_environment("EXA_V6","1" if enabled else "0")
		var scene = load("res://scenes/main.tscn").instantiate()
		root.add_child(scene)
		scene.set_process(false)
		scene.hud.menu.loading_settings = true
		scene._focus_gained()
		scene._demo()
		OS.set_environment("EXA_V6","0" if enabled else "1")
		scene._process(0.0)
		check(scene.v6_enabled == enabled,"startup switch stays fixed")
		var actor: Dictionary = scene.state.actors[0]
		var item: Dictionary = scene.state.items[0]
		var actor_node: Node3D = scene.entities[actor.id]
		var drop: Node3D = scene.item_nodes[item.id]
		if enabled:
			check(scene.first_person.get_parent() == scene.camera and scene.action_effects != null,"camera child and effects installed")
			check(actor_node.has_method("sync_actor") and drop.has_method("set_item"),"V6 visuals selected")
			scene.action_effects.hurt(scene.camera.transform)
			var previous: Dictionary = scene.state.duplicate()
			previous.body_position += Vector3.RIGHT * 64.0
			scene._present_feedback(previous,0.0)
			check(scene.action_effects.motions.is_empty(),"teleport clears transient effects")
		else:
			check(scene.first_person == null and scene.action_effects == null,"V5 creates no feedback nodes")
			check(actor_node.mesh == scene.actor_meshes[actor.kind] and drop.mesh == scene.item_mesh,"V5 meshes retained")
		scene.last_actors = [actor.duplicate()]
		scene.last_items = [item.duplicate()]
		scene._sync_actors()
		scene._sync_items()
		check(scene.entities[actor.id] == actor_node and scene.item_nodes[item.id] == drop,"same IDs reuse nodes")
		scene.last_actors = []
		scene.last_items = []
		scene._sync_actors()
		scene._sync_items()
		check(actor_node.is_queued_for_deletion() and drop.is_queued_for_deletion() and scene.entities.is_empty() and scene.item_nodes.is_empty(),"absent IDs removed")
		scene.free()
	if existed: OS.set_environment("EXA_V6",original)
	else: OS.unset_environment("EXA_V6")
	quit(1 if failed else 0)
