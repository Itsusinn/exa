extends SceneTree
## Source checkout only. Exercise the real canvas callbacks without GPU readback.
const Icons = preload("res://src/item_icons.gd")
const Slot = preload("res://src/item_slot.gd")
const Palette = preload("res://src/interface_theme.gd")
var failed := false
var drawn := 0
var slot_draws := 0
var hud
var state: Dictionary

func _initialize() -> void:
	call_deferred("run")

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func draw_catalogue(canvas: Control, ids: Array) -> void:
	drawn = 0
	for id in ids:
		var rect := Rect2((drawn % 8) * 48, floori(drawn / 8.0) * 48, 40, 40)
		check(Icons.draw_icon(canvas, {"item_id":id, "name":"重命名"}, rect), "missing icon " + id)
		drawn += 1
	check(not Icons.draw_icon(canvas, {"item_id":"future:unknown","name":"储罐"}, Rect2(0,260,36,36)), "name cannot choose icon")
	check(not Icons.draw_icon(canvas, {}, Rect2(0,300,36,36)), "empty slot")

func layout() -> void:
	for i in 4:
		hud.update_state(state, true)
		await process_frame

func check_scale() -> void:
	await layout()
	var bounds := root.get_visible_rect()
	for control in [hud.hotbar, hud.top, hud.vitals, hud.held_name, hud.reticle, hud.interaction_hint]:
		check(control.is_visible_in_tree() and bounds.encloses(control.get_global_rect()), "visible and inside canvas " + control.name)
	check(not hud.vitals.get_global_rect().intersects(hud.hotbar.get_global_rect()), "flight and critical HP clear rail")
	check(hud.reticle.get_global_rect().get_center().distance_to(bounds.get_center()) < 1, "sight centred")
	check(hud.reticle.text == "+" and hud.reticle.get_theme_color("font_color") == Palette.ACCENT, "actionable sight")
	check(hud.world_clock.text.ends_with("23:59") and hud.world_mode.text.contains("第 9 代"), "calendar and mode")
	check(hud.held_name.text.contains("耐久 1/60") and hud.held_name.get_theme_color("font_color") == Palette.DANGER, "persistent worn tool")
	check(hud.health_warning.text.contains("生命垂危") and hud.health_fill.bg_color == Palette.DANGER, "critical health")
	for slot in hud.hotbar_slots:
		check(slot.mouse_filter == Control.MOUSE_FILTER_IGNORE and hud.hotbar.get_global_rect().encloses(slot.get_global_rect()), "passive slot")
	hud.inventory_open = true
	await layout()
	var notice: Label = hud.survival_notice
	check(not hud.reticle.visible and not hud.hotbar.visible and notice.visible, "inventory retains survival warning")
	check(notice.text.contains("30/100") and notice.mouse_filter == Control.MOUSE_FILTER_IGNORE, "HP without focus")
	check(bounds.encloses(notice.get_global_rect()) and not notice.get_global_rect().intersects(hud.panel.get_global_rect()), "warning clears backpack")
	check(not hud.panel.get_global_rect().intersects(hud.communications.get_global_rect()), "backpack clears chat")
	hud.log_open = true
	await layout()
	check(notice.visible and not notice.get_global_rect().intersects(hud.communications.get_global_rect()), "warning clears journal")
	hud.inventory_open = false
	hud.container_wanted = true
	await layout()
	check(notice.visible and not hud.panel.visible and not hud.hotbar.visible, "warning while awaiting chest")
	hud.container_wanted = false
	hud.container_open = true
	await layout()
	check(notice.visible and not notice.get_global_rect().intersects(hud.panel.get_global_rect()), "warning clears chest")
	hud.container_open = false

func run() -> void:
	var folder := ProjectSettings.globalize_path("res://../target/hud-%d-%d" % [OS.get_process_id(),Time.get_ticks_usec()])
	DirAccess.make_dir_recursive_absolute(folder)
	for key in ["SETTINGS","IDENTITY","CERT","SAVE","COLUMN_DESIGN"]:
		OS.set_environment("EXA_"+key+"_PATH",folder.path_join(key+".cfg"))
	var ids := []
	for file in ["blocks", "equipment", "supplies"]:
		var definitions: Array = JSON.parse_string(FileAccess.get_file_as_string("res://../server/assets/items/%s.json" % file))
		for entry in definitions: ids.append(entry.id)
	var canvas := Control.new()
	canvas.draw.connect(draw_catalogue.bind(canvas, ids))
	root.add_child(canvas)
	await process_frame
	await process_frame
	check(drawn == 37 and canvas.get_child_count() == 0, "complete catalogue without per-icon scenes")
	for pair in [[12,Palette.DANGER],[13,Palette.ACCENT],[30,Palette.ACCENT],[31,Palette.GOOD]]:
		check(Slot.condition_color({"durability":pair[0], "durability_max":60}) == pair[1], "tool condition at %d" % pair[0])
	canvas.queue_free()

	var scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	scene._demo()
	hud = scene.hud
	hud.menu.loading_settings = true
	state = scene.bridge.snapshot().duplicate()
	state.merge({"demo":false, "game_mode":"survival", "world_day":21, "world_hour":23, "world_minute":59,
		"life_generation":9, "hp":30, "flying":true, "selected_slot":0}, true)
	state.inventory_slots = state.inventory_slots.duplicate()
	state.inventory_slots[0] = {"item_id":"exa:crowbar", "name":"撬棍", "quantity":1, "instance_id":"abcdef",
		"durability":1, "durability_max":60, "stack_limit":1}
	hud.block_target = {"name":"箱子"}
	hud.container_target = {"position":Vector3i.ZERO}
	hud.update_state(state, true)
	hud.held_until = 0
	for size in [Vector2i(800,500), Vector2i(1280,720), Vector2i(1280,800)]:
		root.size = size
		for index in 4:
			hud.menu.ui_scale.select(index)
			hud.menu.ui_scale.item_selected.emit(index)
			await check_scale()
			var factor: float = [clampf(800.0 / size.y, 1, 1.25), 1.0, 1.1, 1.25][index]
			check(is_equal_approx(root.content_scale_factor, factor), "active canvas scale")
	hud.block_target = {}
	hud.container_target = {}
	hud.equipment_placement = {"valid":false,"name":"储罐","tank":false,"reason":"有障碍物","axis_count":1,"kind":-1}
	await layout()
	check(hud.reticle.text == "×" and hud.reticle.get_theme_color("font_color") == Palette.DANGER, "blocked placement")
	check(hud.interaction_hint.text.contains("有障碍物") and not hud.interaction_hint.text.contains("右键建造"), "blocked placement gives reason")
	hud.equipment_placement.valid = true
	await layout()
	check(hud.reticle.text == "+" and hud.interaction_hint.text.contains("右键建造"), "valid placement gives action")
	hud.equipment_placement = {}
	state.selected_slot = 1
	await layout()
	hud.held_until = 0
	hud.hotbar_slots[1].draw.connect(func(): slot_draws += 1)
	await layout()
	check(not hud.held_name.visible and hud.reticle.text == "·", "ordinary caption fades and sight resets")
	check(slot_draws == 0, "unchanged snapshot does not repaint slot")
	var bar: Rect2 = hud.health_bar.get_global_rect()
	state.hp = 90
	await layout()
	check(not hud.health_warning.visible and hud.health_bar.get_global_rect().is_equal_approx(bar), "steady health scale on recovery")
	hud.equipment_open = true
	state.hp = 80
	await layout()
	check(hud.survival_notice.visible and hud.survival_notice.text.contains("受伤"), "recent hit above critical threshold")
	hud.menu.show_page("pause")
	await layout()
	check(not hud.survival_notice.visible, "pause page clears survival readout")
	hud.menu.hide()
	state.generation += 1
	await layout()
	check(not hud.survival_notice.text.contains("受伤"), "new session clears damage")
	state.game_mode = "sandbox"
	await layout()
	check(not hud.survival_notice.visible, "no survival alert in sandbox")
	scene.queue_free()
	await process_frame
	print("HUD_TEST ", "FAIL" if failed else "PASS", " icons=", drawn)
	quit(1 if failed else 0)
