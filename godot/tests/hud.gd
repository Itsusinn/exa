extends SceneTree
## Source checkout only. Exercise the real canvas callbacks without GPU readback.
const Icons = preload("res://src/item_icons.gd")
const Slot = preload("res://src/item_slot.gd")
const Display = preload("res://src/item_display.gd")
const Palette = preload("res://src/interface_theme.gd")
const PARTS := {
	"exa:vehicle/frame":"车架", "exa:vehicle/axle":"轮轴", "exa:vehicle/seat":"驾驶座",
	"exa:vehicle/engine":"动力机", "exa:vehicle/cargo_box":"货箱",
}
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
	check(not Icons.draw_icon(canvas, {"item_id":"future:unknown","name":"储罐"}, Rect2(336,336,40,40)), "name cannot choose icon")
	check(not Icons.draw_icon(canvas, {}, Rect2(288,336,40,40)), "empty slot")
	check(not Icons.draw_icon(canvas, {"item_id":"exa:vehicle/unknown","name":"轮轴"}, Rect2(0,384,28,28)),
		"unknown part cannot borrow an icon")

func check_parts(parts: Array) -> void:
	# Synthetic snapshot. Include a second stack in storage to exercise both slot paths.
	var original := state
	state = state.duplicate()
	state.inventory_slots = state.inventory_slots.duplicate()
	state.container = {"items":[]}
	for i in parts.size():
		var entry: Dictionary = parts[i]
		var stack := {"item_id":entry.id, "name":"renamed", "quantity":2, "stack_limit":entry.stack_limit,
			"mass_g":entry.mass_g*2, "volume_ml":entry.volume_ml*2}
		state.inventory_slots[i+1] = stack
		state.inventory_slots[i+9] = stack.duplicate()
		state.container.items.append(stack.duplicate())
	hud.inventory_open = false
	for i in parts.size():
		state = state.duplicate()
		state.selected_slot = i+1
		await layout()
		var slot: Slot = hud.hotbar_slots[i+1]
		var label: String = PARTS[parts[i].id]
		check(hud.hotbar.visible and slot.selected and slot.item == state.inventory_slots[i+1]
			and slot.tooltip_text.begins_with(label + " × 2") and hud.held_name.text == label, "hotbar " + label)
	hud.container_open = true
	await layout()
	check(hud.panel.filters[4].text == "补给" and hud.panel.filters[5].text == "可堆叠"
		and not hud.panel.consume.visible and not hud.panel.condition.visible, "selected part has no use or wear")
	for i in parts.size():
		var label: String = PARTS[parts[i].id]
		var bag: Slot = hud.panel.player_slots[i+9]
		var chest: Slot = hud.panel.chest_slots[i]
		for filter_id in [1,2,3,4,5]:
			hud.panel.filters[filter_id].pressed.emit()
			var matches: bool = filter_id in [4,5]
			check(bag.matches == matches and chest.matches == matches, "supply and stack filters " + label)
		for slot in [bag,chest]:
			slot.mouse_entered.emit()
			check(slot.payload.quantity == 2 and hud.panel.item_name.text == label
				and hud.panel.preview_item.item_id == parts[i].id and hud.panel.origin.text.ends_with("补给")
				and hud.panel.amount.text == ("2 / 64" if slot == bag else "2 / 2")
				and not hud.panel.condition.visible and not hud.panel.consume.visible, "stack details " + label)
			slot.mouse_exited.emit()
	hud.panel.filters[0].pressed.emit()
	hud.container_open = false
	hud.inventory_open = true
	state = original
	await layout()

func check_equipment(items: Array) -> void:
	var original := state
	state = state.duplicate()
	state.inventory_slots = state.inventory_slots.duplicate()
	for i in items.size():
		var entry: Dictionary = items[i]
		state.inventory_slots[i+1] = {"item_id":entry.id, "name":"renamed", "quantity":1,
			"mass_g":entry.mass_g, "volume_ml":entry.volume_ml, "stack_limit":entry.stack_limit}
	await layout()
	hud.panel.filters[2].pressed.emit()
	check(hud.panel.filters[2].text == "设备" and not hud.panel.player_slots[0].matches, "equipment excludes tool")
	for i in items.size():
		state = state.duplicate()
		state.selected_slot = i+1
		await layout()
		var expected: String = items[i].name
		check(hud.held_name.text == expected and hud.panel.item_name.text == expected
			and hud.panel.origin.text.ends_with("设备") and hud.panel.player_slots[i+1].matches,
			"equipment filter, hotbar and bag " + expected)
	hud.panel.filters[0].pressed.emit()
	state = original
	await layout()

func layout() -> void:
	for i in 4:
		hud.update_state(state, true)
		await process_frame

func check_workspace(page: String) -> void:
	var shell: Rect2 = hud.inventory_layer.get_global_rect()
	check(root.get_visible_rect().encloses(shell), page + " fits")
	check(not shell.intersects(hud.survival_notice.get_global_rect()), page + " clears warning")
	var closes := 0
	for button in hud.inventory_layer.find_children("*","Button",true,false):
		if button.is_visible_in_tree() and button.text.contains("关闭"): closes += 1
	check(closes == 1, page + " has one close action")
	if page == "log":
		check(hud.chat.is_visible_in_tree() and not hud.panel.visible, "journal owns chat")
		check(not hud.chat.get_global_rect().intersects(hud.journal.get_global_rect()), "chat clears log")
		return
	check(not hud.chat.is_visible_in_tree() and not hud.chat.has_focus(), "inventory clears chat")
	for slot in hud.panel.player_slots + hud.panel.chest_slots:
		if not slot.is_visible_in_tree(): continue
		check(shell.encloses(slot.get_global_rect()), "slot fits")
		check(not slot.get_global_rect().intersects(hud.panel.details.get_global_rect()), "details clear slots")
	check(shell.encloses(hud.panel.feedback.get_global_rect()), "feedback fits")
	check(not hud.panel.feedback.get_global_rect().intersects(hud.panel.details.get_global_rect()), "feedback clears details")

func check_scale() -> void:
	await layout()
	var bounds := root.get_visible_rect()
	hud.update_state(state,false)
	await process_frame
	var cue: Label = hud.mouse_hint
	check(cue.visible and cue.mouse_filter == Control.MOUSE_FILTER_IGNORE and not hud.interaction_hint.visible,"free mouse cue replaces targeting")
	check(bounds.encloses(cue.get_global_rect()) and not cue.get_global_rect().has_point(bounds.get_center()) and not cue.get_global_rect().intersects(hud.hotbar.get_global_rect()),"free mouse cue clears sight and rail")
	await layout()
	for control in [hud.hotbar, hud.top, hud.vitals, hud.held_name, hud.reticle, hud.interaction_hint]:
		check(control.is_visible_in_tree() and bounds.encloses(control.get_global_rect()), "visible and inside canvas " + control.name)
	check(not hud.vitals.get_global_rect().intersects(hud.hotbar.get_global_rect()), "flight and critical HP clear rail")
	check(hud.reticle.get_global_rect().get_center().distance_to(bounds.get_center()) < 1, "sight centred")
	check(hud.reticle.text == "+" and hud.reticle.get_theme_color("font_color") == Palette.ACCENT, "actionable sight")
	check(hud.world_clock.text.ends_with("23:59") and hud.world_mode.text.contains("第 9 代"), "calendar and mode")
	check(hud.held_name.text.contains("耐久 1/60") and hud.held_name.get_theme_color("font_color") == Palette.DANGER, "persistent worn tool")
	check(hud.health_warning.text.contains("生命垂危") and hud.health_fill.bg_color == Palette.DANGER, "critical health")
	state.food = 0
	state.water = 0
	state.damage_in = 60
	state.merge({"temperature":3299,"temperature_change":-4,"cold":"严重失温","cold_blocks_heal":true,"cold_damage_in":5,"shelter":"露天","snow_ground":true,"high_ground":true,"night":true,"active_motion":true}, true)
	state.fatigue = 10000
	state.melee_ticks = 24
	state.rest_id = 7
	state.rest_remaining = 158
	state.healing_blocked = true
	await layout()
	check(hud.thermal.text.contains("32.99°C ↓ 严重失温") and hud.health_warning.text.contains("5 秒") and hud.fatigue.text.contains("暂停回血"), "cold trend and blocked healing")
	check(bounds.encloses(hud.vitals.get_global_rect()) and not hud.vitals.get_global_rect().intersects(hud.hotbar.get_global_rect()), "severe cold clears hotbar")
	state.merge({"temperature":3550,"temperature_change":5,"cold":"寒冷","cold_blocks_heal":false,"cold_damage_in":0,"shelter":"庇护"}, true)
	await layout()
	check(hud.thermal.text.contains("↑ 寒冷") and hud.thermal.text.contains("庇护") and not hud.health_warning.text.contains("寒冷"), "shelter and slower recovery")
	check(hud.fatigue.text.contains("158 秒") and hud.fatigue.text.contains("暂停回血"), "rest, melee penalty and healing gate")
	check(not hud.vitals.get_global_rect().intersects(hud.hotbar.get_global_rect()), "rest clears hotbar")
	check(bounds.encloses(hud.vitals.get_global_rect()) and hud.health_warning.text.contains("60 秒后扣血"), "empty meters show rescue deadline")
	for slot in hud.hotbar_slots:
		check(slot.mouse_filter == Control.MOUSE_FILTER_IGNORE and hud.hotbar.get_global_rect().encloses(slot.get_global_rect()), "passive slot")
	hud.inventory_open = true
	await layout()
	var notice: Label = hud.survival_notice
	check(not hud.reticle.visible and not hud.hotbar.visible and notice.visible, "inventory retains survival warning")
	check(notice.text.contains("30/100") and notice.mouse_filter == Control.MOUSE_FILTER_IGNORE, "HP without focus")
	check(bounds.encloses(notice.get_global_rect()) and not notice.get_global_rect().intersects(hud.panel.get_global_rect()), "warning clears backpack")
	check_workspace("bag")
	state.wounds = []
	for i in 6: state.wounds.append({"damage":100,"bleeding":3,"bandaged":false})
	await layout()
	hud.toggle_body()
	await layout()
	var shell: Rect2 = hud.inventory_layer.get_global_rect()
	check(hud.body_page.is_visible_in_tree() and not hud.panel.visible and not hud.chat.has_focus(), "body replaces backpack without chat")
	check(bounds.encloses(shell) and bounds.encloses(notice.get_global_rect()) and not shell.intersects(notice.get_global_rect()), "body and critical bleeding warning fit")
	check(notice.text.contains("流血") and hud.body_page.action.disabled, "urgent bleeding and empty bandage slot")
	for target in hud.body_page.targets:
		check(shell.encloses(target.get_global_rect()) and target.text.contains("流血 3 级"),"body location fits")
	check(hud.body_page.summary.text.contains("近战间隔 0.80") and hud.body_page.summary.text.contains("寒冷减慢回血"),"full recovery and injury details on body page")
	state.hp = 1
	state.cold_damage_in = 1
	await layout()
	check(notice.text.contains("失温") and notice.text.contains("流血") and not notice.text.contains("脱水") and hud.health_warning.text.count("\n") == 1,"fatal deadline and bleeding take priority")
	state.cold_damage_in = 0
	state.hp = 30
	state.wounds = []
	hud.log_open = true
	await layout()
	check(notice.visible and not notice.get_global_rect().intersects(hud.communications.get_global_rect()), "warning clears journal")
	check_workspace("log")
	hud.inventory_open = false
	hud.container_wanted = true
	await layout()
	check(notice.visible and not hud.panel.visible and not hud.hotbar.visible, "warning while awaiting chest")
	hud.container_wanted = false
	hud.container_open = true
	await layout()
	check(notice.visible and not notice.get_global_rect().intersects(hud.panel.get_global_rect()), "warning clears chest")
	check_workspace("chest")
	state.rest_id = 0
	state.healing_blocked = false
	state.fatigue = 0
	state.melee_ticks = 12
	state.food = 10000
	state.water = 9900
	state.damage_in = 0
	hud.container_open = false
	state.dead = true
	state.death_cause = "死因未知"
	state.body_position = Vector3(-65535.5,127,65535.5)
	await layout()
	check(hud.death_title.text.contains("死因未知") and hud.death_health.text.contains("体温") and bounds.encloses(hud.successor.get_parent().get_parent().get_parent().get_global_rect()),"legacy death and buttons fit")
	state.dead = false
	state.death_cause = ""
	state.body_position = Vector3.ZERO
	await layout()

func run() -> void:
	var folder := ProjectSettings.globalize_path("res://../target/r7-e1a-validation/hud-%d-%d" % [OS.get_process_id(),Time.get_ticks_usec()])
	DirAccess.make_dir_recursive_absolute(folder)
	for key in ["SETTINGS","IDENTITY","CERT","SAVE","COLUMN_DESIGN"]:
		OS.set_environment("EXA_"+key+"_PATH",folder.path_join(key+".cfg"))
	var ids := []
	var equipment := []
	var parts := []
	var counts := {"blocks":31, "equipment":16, "supplies":7, "crafting":9}
	for file in counts:
		var definitions: Array = JSON.parse_string(FileAccess.get_file_as_string("res://../server/assets/items/%s.json" % file))
		check(definitions.size() == counts[file], "catalogue size " + file)
		for entry in definitions:
			check(not ids.has(entry.id), "duplicate ID " + entry.id)
			ids.append(entry.id)
			if entry.id in PARTS:
				check(file == "crafting" and entry.name == PARTS[entry.id] and entry.kind == "supply"
					and entry.stack_limit == 64 and not entry.has("durability_max"), "ordinary stack " + entry.id)
				parts.append(entry)
			if entry.id == "exa:pump" or entry.id.begins_with("exa:utility/"): equipment.append(entry)
			var expected: String = {"exa:field_supplies":"野外补给", "exa:supplies":"补给品"}.get(entry.id,entry.name)
			check(Display.item_name({"item_id":entry.id,"name":"renamed"}) == expected,"localized " + entry.id)
			var group: String = {"blocks":"方块","equipment":"设备"}.get(file,"")
			if group.is_empty(): group = "工具" if entry.kind == "tool" else "补给"
			check(Display.category({"item_id":entry.id,"name":"石刀"}) == group,"category " + entry.id)
	for group in Display.GROUPS:
		for id in Display.GROUPS[group]:
			check(ids.has(id) and Display.category({"item_id":id}) == group, "unexpected display entry " + id)
	check(Display.category({"item_id":"future:unknown","name":"布料"}) == "其他","unknown category by ID")
	check(Display.item_name({"item_id":"future:unknown","name":"Field supplies"}) == "Field supplies","no translation by name")
	check(Display.item_name({"item_id":"future:unknown"}) == "future:unknown","unknown ID fallback")
	check(Display.measure(1, "kg") == "0.001 kg" and Display.measure(2000, "L") == "2 L","exact measurements")
	var canvas := Control.new()
	canvas.draw.connect(draw_catalogue.bind(canvas, ids))
	root.add_child(canvas)
	await process_frame
	await process_frame
	check(drawn == 63 and parts.size() == 5 and equipment.size() == 5 and canvas.get_child_count() == 0,
		"complete catalogue without per-icon scenes")
	for pair in [[12,Palette.DANGER],[13,Palette.ACCENT],[30,Palette.ACCENT],[31,Palette.GOOD]]:
		check(Slot.condition_color({"durability":pair[0], "durability_max":60}) == pair[1], "tool condition at %d" % pair[0])
	canvas.queue_free()

	var scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	scene._demo()
	hud = scene.hud
	hud.inventory_open = true
	hud.log_open = true
	hud.request_chest(Vector3i.ONE,100)
	check(not hud.inventory_open and not hud.log_open and hud.container_wanted, "request replaces journal")
	check(not hud.chest_should_close({"position":Vector3i.ZERO},200) and not hud.container_open, "late snapshot cannot open another chest")
	check(hud.chest_should_close({},3101), "unanswered chest times out")
	scene._close_container()
	check(not hud.chest_should_close({"position":Vector3i.ONE},3200) and not hud.container_open, "late reply after close is ignored")
	hud.request_chest(Vector3i.ONE,3300)
	check(not hud.chest_should_close({"position":Vector3i.ONE},3400) and hud.container_open and not hud.container_wanted, "matched chest replaces waiting state")
	check(hud.chest_should_close({},3500), "server close ends the open chest")
	scene._close_container()
	hud.menu.loading_settings = true
	state = scene.bridge.snapshot().duplicate()
	hud.update_state(state,true)
	check(not hud.thermal.visible, "demo hides temperature")
	state.merge({"demo":false, "game_mode":"survival", "world_day":21, "world_hour":23, "world_minute":59,
		"life_generation":9, "food":10000, "water":9900, "hp":30, "flying":true, "selected_slot":0}, true)
	state.inventory_slots = state.inventory_slots.duplicate()
	state.inventory_slots[0] = {"item_id":"exa:crowbar", "name":"renamed", "quantity":1, "instance_id":"abcdef",
		"durability":1, "durability_max":60, "stack_limit":1, "mass_g":1250, "volume_ml":500}
	hud.block_target = {"name":"箱子"}
	hud.container_target = {"position":Vector3i.ZERO}
	hud.update_state(state, true)
	hud.held_until = 0
	for size in [Vector2i(2560,1600), Vector2i(800,500), Vector2i(1280,720), Vector2i(1280,800)]:
		root.size = size
		for index in 4:
			hud.menu.ui_scale.select(index)
			hud.menu.ui_scale.item_selected.emit(index)
			await check_scale()
			var factor: float = [clampf(800.0 / size.y, 1, 1.25), 1.0, 1.1, 1.25][index]
			check(is_equal_approx(root.content_scale_factor, factor), "active canvas scale")
	hud.inventory_open = true
	await layout()
	check(hud.held_name.text.contains("撬棍") and hud.panel.item_name.text == "撬棍", "same translated tool name")
	check(not hud.panel.filters.back().visible and not hud.panel.carry.text.contains("不全"), "complete catalogue hides missing-data notice")
	await check_equipment(equipment)
	await check_parts(parts)
	var slot_rect: Rect2 = hud.panel.player_slots[9].get_global_rect()
	state = state.duplicate()
	state.inventory_slots = state.inventory_slots.duplicate()
	state.inventory_slots[9] = {"item_id":"future:old","name":"Field supplies","quantity":1,"volume_ml":1234}
	state.carry_unmeasured = 1
	await layout()
	hud.panel.player_slots[9].mouse_entered.emit()
	await layout()
	check(slot_rect.is_equal_approx(hud.panel.player_slots[9].get_global_rect()), "hover and extra filters leave pointer targets fixed")
	check(hud.panel.filters.back().visible and hud.panel.carry.text.contains("1 件数据不全"), "legacy measurement notice")
	check(hud.panel.item_name.text == "Field supplies" and hud.panel.mass.text == "未知" and hud.panel.volume.text == "1.234 L", "unknown stack preserves name and known volume")
	hud.panel.filters.back().pressed.emit()
	check(hud.panel.player_slots[9].matches and not hud.panel.player_slots[0].matches, "missing measurement highlight")
	state = state.duplicate()
	state.inventory_slots = state.inventory_slots.duplicate()
	state.inventory_slots[9] = {}
	state.carry_unmeasured = 0
	hud.inventory_open = false
	hud.container_open = true
	state.container = {"items":[{"item_id":"exa:stone","name":"renamed","quantity":999,"mass_g":2597400,"volume_ml":999000,"stack_limit":64}]}
	await layout()
	hud.panel.chest_slots[0].mouse_entered.emit()
	check(hud.panel.filter_index == 0 and hud.panel.amount.text == "999 / 64" and hud.panel.mass.text == "2597.4 kg", "large chest stack and stale filter reset")
	hud.container_open = false
	hud.block_target = {}
	hud.container_target = {}
	hud.equipment_placement = {"valid":false,"name":"储罐","tank":false,"reason":"有障碍物","axis_count":1,"kind":-1}
	await layout()
	check(hud.reticle.text == "×" and hud.reticle.get_theme_color("font_color") == Palette.DANGER, "blocked placement")
	check(hud.interaction_hint.error.text.contains("有障碍物") and not hud.interaction_hint.actions.text.contains("右键建造"), "blocked placement gives reason")
	hud.equipment_placement.valid = true
	await layout()
	check(hud.reticle.text == "+" and hud.interaction_hint.actions.text.contains("右键建造"), "valid placement gives action")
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
	state.food = 0
	state.water = 900
	state.damage_in = 17
	await layout()
	check(hud.survival_notice.text.contains("17 秒后扣血") and hud.survival_notice.text.contains("水分 9.00%"), "rescue countdown while in a panel")
	state.food = 9000
	state.water = 9200
	state.damage_in = 0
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
	check(not hud.thermal.visible and not hud.fatigue.visible, "sandbox hides fatigue and rest")
	check(not hud.survival_notice.visible, "no survival alert in sandbox")
	scene.queue_free()
	await process_frame
	print("HUD_TEST ", "FAIL" if failed else "PASS", " icons=", drawn)
	quit(1 if failed else 0)
