extends SceneTree
## No renderer readback. Real bridge layouts, deliberately conflicting HUD states.
const Models = preload("res://src/industry_models.gd")
const Kind = Models.Kind
const Palette = preload("res://src/interface_theme.gd")
var failed := false
var scene
var hud
var hint
var state: Dictionary

func _initialize() -> void:
	call_deferred("run")

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func geometry() -> void:
	var view = scene.industry
	var ghost: MeshInstance3D = view.preview
	check(ghost.gi_mode == GeometryInstance3D.GI_MODE_DISABLED and ghost.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF, "preview cannot bake or cast shadows")
	for kind in [Kind.TANK, Kind.HEAT_EXCHANGER, Kind.TEE, Kind.PIPE, Kind.PUMP, Kind.PIPE_RACK,
			Kind.GENERATOR, Kind.CABLE, Kind.WATER_INTAKE, Kind.WATER_PURIFIER]:
		var axes := 12 if kind == Kind.TEE else (3 if kind in [Kind.PIPE, Kind.PUMP] else 1)
		for axis in axes:
			var mesh: Mesh = view.shape_mesh(scene, kind, axis, [], 6, 12)
			var guides = view.guides[mesh]
			if kind >= Kind.GENERATOR:
				check(guides.size == Vector3.ONE and guides.ports.is_empty(),"single-cell utility footprint")
				check(mesh == view.shape_mesh(scene, kind, axis, [], 6, 12) and mesh.get_surface_count() > 0,"cached utility ghost")
			if kind == Kind.TANK: check(guides.size == Vector3(6,12,6), "tank footprint")
			if kind == Kind.HEAT_EXCHANGER: check(guides.size == Vector3(2,1,3), "rectangular footprint")
			var materials := []
			for surface in mesh.get_surface_count():
				var source: StandardMaterial3D = mesh.surface_get_material(surface)
				materials.append([source, source.albedo_color, source.transparency, source.normal_enabled])
			var valid: Mesh = guides.overlay(true, false)
			var blocked: Mesh = guides.overlay(false, false)
			check(valid == guides.overlay(true, false) and valid != blocked, "validity caches independent shapes")
			check(valid.surface_get_array_len(0) != blocked.surface_get_array_len(0), "shape changes without relying on colour")
			check(valid.surface_get_material(0).albedo_color == Palette.GOOD and blocked.surface_get_material(0).albedo_color == Palette.DANGER, "guide palette")
			var points: PackedVector3Array = valid.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
			for port in guides.ports:
				var tip: Vector3 = port.position + Vector3(port.normal) * 0.16
				var found := false
				for point in points:
					if point.distance_to(tip) < 0.014: found = true
				check(found, "outward guide for each bridge port")
			for surface in mesh.get_surface_count():
				var finish: StandardMaterial3D = mesh.surface_get_material(surface)
				check(materials[surface] == [finish, finish.albedo_color, finish.transparency, finish.normal_enabled], "original finish unchanged")
	view.model_library.set_surface_detail(false)
	var pipe: Mesh = view.shape_mesh(scene, Kind.PIPE, 0, [0,3])
	var bend: Mesh = view.guides[pipe].overlay(true, true)
	check(bend != view.guides[pipe].overlay(false, true) and bend != view.guides[pipe].overlay(true, false), "bend, invalid and single overlays independent")
	check(not view.model_library.materials.surface_detail_enabled, "debug material switch retained")

func layout() -> void:
	for i in 4:
		hud.update_state(state, true)
		await process_frame
	check(root.get_visible_rect().encloses(hint.get_global_rect()), "hint fits viewport")
	for neighbor in [hud.hotbar, hud.vitals, hud.reticle, hud.top]:
		check(not hint.get_global_rect().intersects(neighbor.get_global_rect()), "hint clears " + neighbor.name)
	for line in hint.get_children():
		if not line.visible: continue
		check(line.mouse_filter == Control.MOUSE_FILTER_IGNORE and line.focus_mode == Control.FOCUS_NONE, "passive line")
		check(line.get_theme_font("font").get_string_size(line.text, HORIZONTAL_ALIGNMENT_LEFT, -1, line.get_theme_font_size("font_size")).x <= line.size.x, "line fits " + line.text)

func prompts() -> void:
	hud.equipment_target = {"name":"双流换热器","empty":false}
	hud.equipment_placement = {"name":"回流三通","axis_count":12,"axis":11,"tank":false,"kind":Kind.TEE,
		"valid":false,"reason":"位置被占用或尚未加载"}
	state.container_error = "服务端已拒绝上次请求"
	state.remains = [{"reachable":true,"stacks":3}]
	for dimensions in [Vector2i(2560,1600),Vector2i(800,500), Vector2i(1280,720), Vector2i(1280,800)]:
		root.size = dimensions
		for index in 4:
			hud.menu.ui_scale.select(index)
			hud.menu._apply_ui_scale()
			await layout()
			check(hint.target.text.contains("无法建造") and hud.reticle.text == "×", "blocked status")
			check(hint.actions.text.begins_with("G ") and hint.actions.text.contains("E 查看") and hint.actions.text.contains("R 旋转"), "executable actions survive server error")
			check(not hint.actions.text.contains("右键") and not hint.actions.text.contains("拆除"), "no invalid build or nonempty removal")
			check(hint.detail.text.contains("12/12") and hint.error.text.contains("尚未加载") and hint.error.text.contains(state.container_error), "orientation and errors")
	state.container_error = "服务端已拒绝上次请求".repeat(9)
	for i in 4:
		hud.update_state(state,true)
		await process_frame
	check(hint.error.get_line_count() > 1 and hint.error.max_lines_visible == 2,"bounded long diagnostic wraps")
	check(hint.get_global_rect().end.y < hud.reticle.get_global_rect().position.y,"long plate clears hand and sight")
	state.remains = []
	state.container_error = ""
	hud.equipment_target = {"name":"管架","empty":true}
	hud.equipment_placement = {}
	hud.supporting_pipe = true
	await layout()
	check(not hint.actions.text.contains("拆除") and hint.detail.text.contains("先拆管"), "occupied rack")
	hud.supporting_pipe = false
	await layout()
	check(hint.actions.text.contains("左键拆除"), "empty rack")
	hud.pipe_route = {"active":true,"start":{},"target":{},"pending":false,"held":4,"valid":false,"message":""}
	await layout()
	check(not hint.actions.text.contains("右键") and not hint.actions.text.contains("拆除"), "no free anchor")
	hud.pipe_route.target = {"port":1}
	await layout()
	check(hint.actions.text.contains("选定起点"), "free anchor")
	hud.pipe_route.merge({"start":{"port":0},"length":7,"elbows":2,"materials":7}, true)
	await layout()
	check(hint.error.text == "管道不足" and hint.detail.text.contains("需管道 7 件") and hint.detail.text.contains("持有 4 件") and not hint.actions.text.contains("提交"), "shortage")
	hud.pipe_route.merge({"held":7,"valid":true,"pending":true}, true)
	await layout()
	check(hint.target.text.contains("等待") and not hint.actions.text.contains("提交") and not hint.error.visible, "pending confirmation")
	hud.pipe_route.merge({"length":0,"pending":false,"valid":false,"message":"pipe route endpoint is blocked or unknown"}, true)
	await layout()
	check(hint.error.text.contains("尚未加载") and not hint.detail.text.contains("弯头"), "unknown endpoint clears stale route")
	hud.update_state(state, false)
	check(not hint.visible, "no world focus")

func run() -> void:
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	scene._demo()
	hud = scene.hud
	hud.menu.loading_settings = true
	hint = hud.interaction_hint
	state = scene.bridge.snapshot().duplicate()
	state.merge({"demo":false,"game_mode":"survival","world_day":1,"hp":20,"flying":true}, true)
	geometry()
	await prompts()
	scene.queue_free()
	await process_frame
	print("GODOT_INDUSTRY_PREVIEW_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
