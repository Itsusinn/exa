extends CanvasLayer
signal connect_requested(address: String, player_name: String, certificate: String)
signal demo_requested
signal disconnect_requested
signal chat_requested(text: String)
signal fov_changed(value: float)
signal lighting_changed(enabled: bool)
signal singleplayer_requested(survival: bool)
signal resume_requested
signal home_requested
signal quit_requested
signal container_transfer_requested(request: Dictionary)
signal inventory_move_requested(revision: int, source: int, target: int, quantity: int)
signal inventory_quick_move_requested(revision: int, slot: int)
signal container_close_requested
signal successor_requested
var death_screen: ColorRect
var death_title: Label
var death_details: Label
var death_health: Label
var death_status: Label
var successor: Button
var successor_error := ""

const MenuScript = preload("res://src/menu.gd")
const Palette = preload("res://src/interface_theme.gd")
const ContainerPanel = preload("res://src/container_panel.gd")
const ItemSlot = preload("res://src/item_slot.gd")
const InteractionHint = preload("res://src/interaction_hint.gd")
const Kind = preload("res://src/industry_models.gd").Kind
var feedback := preload("res://src/interface_feedback.gd").new()
var hotbar: VBoxContainer
var hotbar_slots: Array = []
var last_inventory_slots: Array = []
var last_selected_slot := -1
var last_journal: Array = []
var held_name: Label
var container_panel: ContainerPanel
# These views share the inventory layer. A closed or superseded request
# must never reopen a chest from an unrelated snapshot.
var body_button: Button
var body_page := preload("res://src/body_panel.gd").new()
var craft_page := preload("res://src/crafting_panel.gd").new()
var craft_button: Button
var craft_notice: Label
var bag_notice: Label
var last_feedback := ""
enum Overlay { NONE, INVENTORY, BODY, JOURNAL, REQUESTING_CHEST, CHEST, CRAFT }
var overlay := Overlay.NONE:
	set(value):
		if overlay == Overlay.CRAFT and value != Overlay.CRAFT: craft_page.close()
		overlay = value
var _requested_chest := Vector3i.ZERO
var _requested_at := 0
var container_open: bool:
	get: return overlay == Overlay.CHEST
	set(value):
		if value: overlay = Overlay.CHEST
		elif overlay == Overlay.CHEST: overlay = Overlay.NONE
var container_wanted: bool:
	get: return overlay == Overlay.REQUESTING_CHEST
	set(value):
		if value: overlay = Overlay.REQUESTING_CHEST
		elif overlay == Overlay.REQUESTING_CHEST: overlay = Overlay.NONE
var inventory_open: bool:
	get: return overlay in [Overlay.INVENTORY, Overlay.BODY, Overlay.JOURNAL, Overlay.CRAFT]
	set(value):
		if value and overlay != Overlay.JOURNAL: overlay = Overlay.INVENTORY
		elif not value and overlay in [Overlay.INVENTORY, Overlay.BODY, Overlay.JOURNAL, Overlay.CRAFT]: overlay = Overlay.NONE
var log_open: bool:
	get: return overlay == Overlay.JOURNAL
	set(value):
		if value and inventory_open: overlay = Overlay.JOURNAL
		elif not value and overlay == Overlay.JOURNAL: overlay = Overlay.INVENTORY
var container_target: Dictionary = {}
var interaction_hint: InteractionHint
var supporting_pipe := false
var block_target: Dictionary = {}
var equipment_target: Dictionary = {}
var equipment_placement: Dictionary = {}
var _utility_preview_key: Array = []
var equipment_open := false
var pipe_route: Dictionary = {}
var menu: Control
var top: PanelContainer
var vitals: PanelContainer
var health_fill: StyleBoxFlat
var nutrition: Label
var fatigue: Label
var thermal: Label
var needs_request := 0
var feedback_until := 0
var health_warning: Label
var world_mode: Label
var survival_notice: Label
var previous_hp := -1
var previous_generation := -1
var previous_life := -1
var previous_player := -1
var hurt_until := 0
var worn_tool := false
var held_until := 0
var communications: VBoxContainer
var log_button: Button
var inventory_layer: PanelContainer
var inventory_title: Label
var inventory_close: Button

const NORMAL := Palette.GOOD
const DANGER := Palette.DANGER
const GRAPHITE := Palette.INK

var panel: ContainerPanel
var address: LineEdit
var player_name: LineEdit
var certificate: LineEdit
var chat: LineEdit
var send_chat: Button
var world_clock: Label
var health: Label
var coordinates: Label
var journal: RichTextLabel
var reticle: Label
var mouse_hint: Label
var fov_slider: HSlider
var gi_toggle: CheckButton
var health_bar: ProgressBar
var distant_loading: Label
var distant_coverage_ratio := 1.0

func _ready() -> void:
	var theme := Palette.create()
	var root := Control.new()
	root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.theme = theme
	add_child(root)
	root.add_child(feedback)
	top = _backplate(root, Control.PRESET_TOP_RIGHT)
	top.offset_right = -16
	top.offset_left = -16
	top.offset_top = 16
	top.grow_horizontal = Control.GROW_DIRECTION_BEGIN
	var clock_row := HBoxContainer.new()
	clock_row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	clock_row.add_theme_constant_override("separation", Palette.INSET)
	top.add_child(clock_row)
	world_mode = label(clock_row, "", Palette.CAPTION)
	world_mode.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	world_mode.add_theme_color_override("font_color", Palette.MUTED)
	world_clock = label(clock_row, "", Palette.BODY)
	world_clock.add_theme_font_override("font", Palette.technical_font())
	world_clock.add_theme_color_override("font_color", Palette.ACCENT)
	vitals = _backplate(root, Control.PRESET_BOTTOM_LEFT)
	vitals.offset_left = 16
	vitals.offset_bottom = -16
	vitals.grow_vertical = Control.GROW_DIRECTION_BEGIN
	var meters := VBoxContainer.new()
	meters.add_theme_constant_override("separation", 4)
	vitals.add_child(meters)
	meters.mouse_filter = Control.MOUSE_FILTER_IGNORE
	health_warning = label(meters, "", Palette.BODY)
	health_warning.add_theme_font_override("font", Palette.display_font())
	health_warning.add_theme_color_override("font_color", DANGER)
	health = label(meters, "", Palette.EMPHASIS)
	health.add_theme_font_override("font", Palette.technical_font())
	health_bar = ProgressBar.new()
	health_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	health_bar.custom_minimum_size = Vector2(184, 7)
	health_bar.show_percentage = false
	health_fill = Palette.box(NORMAL, 0)
	health_bar.add_theme_stylebox_override("background", Palette.box(Palette.BORDER, 0))
	health_bar.add_theme_stylebox_override("fill", health_fill)
	meters.add_child(health_bar)
	nutrition = label(meters, "", Palette.BODY)
	nutrition.hide()
	fatigue = label(meters, "", Palette.BODY)
	fatigue.hide()
	thermal = label(meters, "", Palette.BODY)
	thermal.hide()
	# The design workspace has its own CanvasLayer at 6. This readout must
	# stay above it without receiving any GUI input or changing focus.
	var warnings := CanvasLayer.new()
	warnings.layer = 7
	add_child(warnings)
	survival_notice = label(warnings, "", Palette.BODY)
	survival_notice.theme = theme
	survival_notice.add_theme_font_override("font", Palette.display_font())
	survival_notice.add_theme_stylebox_override("normal", Palette.box(Color(GRAPHITE, 0.96), 5))
	survival_notice.set_anchors_and_offsets_preset(Control.PRESET_CENTER_TOP)
	survival_notice.grow_horizontal = Control.GROW_DIRECTION_BOTH
	survival_notice.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	survival_notice.hide()
	_build_inventory(root)
	reticle = label(root, "·", Palette.BODY)
	# Keep the symbol available to HUD readers. Font baselines vary, so draw
	# the sight itself around the exact centre of the aiming ray.
	reticle.visible_characters = 0
	reticle.draw.connect(_draw_reticle)
	reticle.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	reticle.offset_left = -20
	reticle.offset_top = -20
	reticle.offset_right = 20
	reticle.offset_bottom = 20
	reticle.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	reticle.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	reticle.grow_horizontal = Control.GROW_DIRECTION_BOTH
	reticle.grow_vertical = Control.GROW_DIRECTION_BOTH
	reticle.mouse_filter = Control.MOUSE_FILTER_IGNORE
	mouse_hint = label(root, "左键开始控制视角    ·    Tab 背包", Palette.BODY)
	mouse_hint.add_theme_stylebox_override("normal", Palette.caption_plate())
	mouse_hint.add_theme_color_override("font_color", Palette.PAPER)
	mouse_hint.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	mouse_hint.offset_top = 48
	mouse_hint.offset_bottom = 48
	mouse_hint.grow_horizontal = Control.GROW_DIRECTION_BOTH
	mouse_hint.grow_vertical = Control.GROW_DIRECTION_BOTH
	mouse_hint.hide()
	interaction_hint = InteractionHint.new()
	root.add_child(interaction_hint)
	container_panel.transfer_requested.connect(func(request: Dictionary): container_transfer_requested.emit(request))
	container_panel.move_requested.connect(func(r: int, f: int, t: int, q: int): inventory_move_requested.emit(r,f,t,q))
	container_panel.quick_move_requested.connect(func(r: int, s: int): inventory_quick_move_requested.emit(r,s))
	hotbar = VBoxContainer.new()
	hotbar.set_anchors_and_offsets_preset(Control.PRESET_CENTER_BOTTOM)
	hotbar.offset_bottom = -16
	hotbar.offset_top = -16
	hotbar.grow_horizontal = Control.GROW_DIRECTION_BOTH
	hotbar.grow_vertical = Control.GROW_DIRECTION_BEGIN
	hotbar.add_theme_constant_override("separation", 8)
	hotbar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(hotbar)
	held_name = label(hotbar, "", Palette.EMPHASIS)
	held_name.add_theme_font_override("font", Palette.display_font())
	held_name.clip_text = true
	held_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	held_name.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	held_name.mouse_filter = Control.MOUSE_FILTER_IGNORE
	held_name.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	held_name.add_theme_stylebox_override("normal", Palette.caption_plate())
	var rail := PanelContainer.new()
	rail.mouse_filter = Control.MOUSE_FILTER_IGNORE
	rail.add_theme_stylebox_override("panel", Palette.box(Color(GRAPHITE, 0.9), 4))
	hotbar.add_child(rail)
	var bar := HBoxContainer.new()
	bar.add_theme_constant_override("separation", 2)
	bar.alignment = BoxContainer.ALIGNMENT_CENTER
	bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	rail.add_child(bar)
	for i in range(9):
		var slot := ItemSlot.new()
		slot.on_hud = true
		slot.index = i
		slot.number = str(i+1)
		slot.mouse_filter = Control.MOUSE_FILTER_IGNORE
		bar.add_child(slot)
		hotbar_slots.append(slot)
	_build_death_screen(root)
	menu = MenuScript.new()
	root.add_child(menu)
	address = menu.address
	player_name = menu.player_name
	certificate = menu.certificate
	fov_slider = menu.fov_slider
	gi_toggle = menu.gi_toggle
	menu.connect_requested.connect(func(a: String, n: String, c: String): connect_requested.emit(a,n,c))
	menu.singleplayer_requested.connect(singleplayer_requested.emit)
	menu.resume_requested.connect(func(): resume_requested.emit())
	menu.home_requested.connect(func(): home_requested.emit())
	menu.quit_requested.connect(func(): quit_requested.emit())
	menu.fov_changed.connect(func(value: float): fov_changed.emit(value))
	menu.lighting_changed.connect(func(enabled: bool): lighting_changed.emit(enabled))
	feedback.set_motion(menu.ui_motion.button_pressed)
	feedback.set_sound(menu.ui_sound.button_pressed)
	menu.ui_motion.toggled.connect(feedback.set_motion)
	menu.ui_sound.toggled.connect(feedback.set_sound)
	menu.page_opened.connect(func(navigation: bool):
		if navigation: feedback.open_panel(menu.scroll)
		else: feedback.reveal(menu.scroll))
	for control in menu.pages.settings.get_children():
		if control is CheckButton or control is OptionButton:
			feedback.watch_button(control)
	feedback.watch_panel(inventory_layer)
	panel.stack_selected.connect(feedback.select_item)

func _build_death_screen(root: Control) -> void:
	death_screen = ColorRect.new()
	death_screen.color = Color(GRAPHITE, 0.76)
	death_screen.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	death_screen.hide()
	root.add_child(death_screen)
	var center := CenterContainer.new()
	center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	death_screen.add_child(center)
	var card := PanelContainer.new()
	card.custom_minimum_size.x = 470
	center.add_child(card)
	var content := VBoxContainer.new()
	content.add_theme_constant_override("separation",16)
	card.add_child(content)
	death_details = label(content,"",15)
	death_details.modulate = DANGER
	death_title = label(content,"",Palette.HEADLINE)
	death_title.add_theme_font_override("font",Palette.display_font())
	death_health = label(content,"",16)
	label(content,"遗物包对所有人开放，靠近后按 G 拾取。\n创建下一代后，你将从出生区重新出发。",16).modulate = Palette.MUTED
	death_status = label(content,"",15)
	death_status.modulate = DANGER
	var actions := HBoxContainer.new()
	actions.add_theme_constant_override("separation",12)
	content.add_child(actions)
	successor = button(actions,"创建下一代角色",func(): successor_requested.emit())
	successor.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	successor.custom_minimum_size.y = 48
	successor.theme_type_variation = Palette.PRIMARY
	button(actions,"返回主菜单",func(): home_requested.emit())

func label(parent: Node, text: String, size: int) -> Label:
	var result := Label.new()
	result.mouse_filter = Control.MOUSE_FILTER_IGNORE
	result.text = text
	result.add_theme_font_size_override("font_size", size)
	parent.add_child(result)
	return result

func _backplate(root: Control, preset: Control.LayoutPreset) -> PanelContainer:
	var plate := PanelContainer.new()
	root.add_child(plate)
	plate.set_anchors_and_offsets_preset(preset)
	plate.mouse_filter = Control.MOUSE_FILTER_IGNORE
	plate.add_theme_stylebox_override("panel", Palette.box(Color(GRAPHITE, 0.84), 8))
	return plate

func _build_inventory(root: Control) -> void:
	craft_notice = label(root, "", Palette.BODY)
	craft_notice.add_theme_stylebox_override("normal", Palette.caption_plate())
	craft_notice.position = Vector2(16, 16)
	craft_notice.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	craft_notice.hide()
	inventory_layer = PanelContainer.new()
	inventory_layer.custom_minimum_size.x = 832
	root.add_child(inventory_layer)
	var content := VBoxContainer.new()
	inventory_layer.add_child(content)
	var header := HBoxContainer.new()
	header.add_theme_constant_override("separation", Palette.INSET)
	content.add_child(header)
	inventory_title = Label.new()
	inventory_title.theme_type_variation = Palette.HEADING
	header.add_child(inventory_title)
	panel = ContainerPanel.new()
	container_panel = panel
	panel.carry.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(panel.carry)
	craft_button = button(header, "制作  C", toggle_craft)
	body_button = button(header, "身体  B", toggle_body)
	log_button = button(header, "行动记录与聊天", _toggle_journal)
	inventory_close = button(header, "关闭  Esc", container_close_requested.emit)
	inventory_close.theme_type_variation = Palette.QUIET
	inventory_close.custom_minimum_size.x = 96
	bag_notice = label(content, "", Palette.BODY)
	bag_notice.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	bag_notice.hide()
	content.add_child(panel)
	content.add_child(craft_page)
	content.add_child(body_page)
	body_page.hide()

	communications = VBoxContainer.new()
	content.add_child(communications)
	var status := HBoxContainer.new()
	communications.add_child(status)
	coordinates = label(status, "", Palette.CAPTION)
	coordinates.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	label(status,"PgUp / PgDn 翻页", Palette.CAPTION).add_theme_color_override("font_color",Palette.MUTED)
	distant_loading = label(status, "", Palette.CAPTION)
	for value: Label in [coordinates, distant_loading]:
		value.add_theme_font_override("font", Palette.technical_font())
		value.add_theme_color_override("font_color", Palette.MUTED)
	journal = RichTextLabel.new()
	journal.add_theme_font_size_override("normal_font_size", Palette.BODY)
	journal.add_theme_constant_override("line_separation", Palette.GAP)
	journal.add_theme_stylebox_override("normal", Palette.box(Palette.SURFACE))
	journal.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	journal.scroll_following = true
	journal.selection_enabled = true
	journal.custom_minimum_size.y = 320
	communications.add_child(journal)
	var entry := HBoxContainer.new()
	communications.add_child(entry)
	chat = LineEdit.new()
	chat.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	entry.add_child(chat)
	chat.text_submitted.connect(_submit_chat)
	send_chat = button(entry, "发送  Enter", func(): _submit_chat(chat.text))
	send_chat.theme_type_variation = Palette.PRIMARY
	close_communications()

func _submit_chat(text: String) -> void:
	if not chat.is_visible_in_tree() or not chat.editable or text.strip_edges().is_empty(): return
	chat_requested.emit(text)
	chat.clear()
	chat.grab_focus()

func request_chest(position: Vector3i, now: int) -> void:
	_requested_chest = position
	_requested_at = now
	overlay = Overlay.REQUESTING_CHEST

func chest_should_close(snapshot: Dictionary, now: int) -> bool:
	match overlay:
		Overlay.REQUESTING_CHEST:
			if snapshot.get("position") == _requested_chest:
				overlay = Overlay.CHEST
			else:
				return now - _requested_at > 3000
		Overlay.CHEST:
			return snapshot.get("position") != _requested_chest
	return false

func toggle_craft() -> void:
	if not craft_button.is_visible_in_tree() or not craft_page.accepts_input.is_valid() or not craft_page.accepts_input.call(): return
	if overlay == Overlay.CRAFT:
		overlay = Overlay.INVENTORY
	elif overlay == Overlay.INVENTORY:
		panel.clear_selection()
		overlay = Overlay.CRAFT
	feedback.reveal(inventory_layer)

func toggle_body() -> void:
	if overlay == Overlay.BODY:
		overlay = Overlay.INVENTORY
	elif overlay == Overlay.INVENTORY and body_button.is_visible_in_tree():
		overlay = Overlay.BODY
		panel.clear_selection()
	feedback.reveal(inventory_layer)

func _toggle_journal() -> void:
	log_open = not log_open
	feedback.reveal(inventory_layer)
	if not log_open: chat.release_focus()

func close_communications() -> void:
	log_open = false
	communications.hide()
	inventory_layer.hide()

func _layout_inventory(viewport_size: Vector2) -> void:
	var warning_space := survival_notice.size.y if survival_notice.visible else 0.0
	var available := viewport_size - Vector2(32, warning_space + 32)
	inventory_layer.custom_minimum_size.x = clampf(available.x, 700, 872) if craft_page.visible else 832
	if craft_page.visible:
		craft_page.columns.custom_minimum_size.y = clampf(available.y - 216, 196, 368)
	inventory_layer.reset_size()
	var extent := inventory_layer.size
	var factor := minf(1.0, minf(available.x / extent.x, available.y / extent.y))
	inventory_layer.scale = Vector2.ONE * factor
	inventory_layer.position = ((viewport_size - extent * factor + Vector2(0, warning_space)) * 0.5).round()

func button(parent: Node, text: String, callback: Callable) -> Button:
	var result := Button.new()
	result.text = text
	result.custom_minimum_size.y = 34
	parent.add_child(result)
	result.pressed.connect(callback)
	return result

func _draw_reticle() -> void:
	var center := reticle.size * 0.5
	var ink := Color(GRAPHITE, 0.92)
	var tint := reticle.get_theme_color("font_color")
	if reticle.text != "×":
		reticle.draw_circle(center, 3, ink, true, -1, true)
		reticle.draw_circle(center, 1.6, tint, true, -1, true)
	if reticle.text == "·": return
	var diagonal := reticle.text == "×"
	for i in 4:
		var axis := Vector2.RIGHT.rotated(i * PI / 2 + (PI / 4 if diagonal else 0.0))
		var start := center + axis * (0 if diagonal else 5)
		var end := center + axis * 10
		reticle.draw_line(start - axis, end + axis, ink, 4, true)
		reticle.draw_line(start, end, tint, 2, true)

# The same two priorities follow the player into every live overlay.
func _warnings(state: Dictionary, hurt: bool) -> PackedStringArray:
	var alerts := PackedStringArray()
	var bleeding: bool = state.wounds.any(func(w): return w.bleeding > 0)
	var depletion := ""
	if state.damage_in > 0:
		depletion = ("脱水" if state.water == 0 else "饥饿") + " · %d 秒后扣血" % state.damage_in
	var cold := ""
	if state.cold_damage_in > 0: cold = "失温 · %d 秒后扣血" % state.cold_damage_in
	if state.hp <= 2:
		if not cold.is_empty() and (depletion.is_empty() or state.cold_damage_in < state.damage_in):
			alerts.append(cold)
			cold = ""
		elif not depletion.is_empty():
			alerts.append(depletion)
			depletion = ""
	if bleeding:
		alerts.append("流血 · 包扎 %.1f 秒" % (state.dressing_remaining / 30.0) if state.dressing_id else "流血 · Tab → 身体")
	if state.hp <= 30: alerts.append("生命垂危")
	if not cold.is_empty(): alerts.append(cold)
	if not depletion.is_empty(): alerts.append(depletion)
	if state.water > 0 and state.water <= 2000: alerts.append("水分 %.2f%%" % (state.water / 100.0))
	if state.cold_blocks_heal and state.cold_damage_in == 0: alerts.append("失温 · 寻找庇护")
	if state.wounds.any(func(w): return w.damage > 0) and not bleeding: alerts.append("伤势 · Z 短休")
	elif hurt and not bleeding: alerts.append("受伤")
	if state.water > 2000 and state.water <= 6000: alerts.append("口渴")
	if state.food > 0 and state.food <= 6000: alerts.append("饥饿")
	if state.fatigue >= 6000: alerts.append("疲劳")
	return alerts.slice(0,2)

func _update_vitals(state: Dictionary, viewport_size: Vector2) -> void:
	var now := Time.get_ticks_msec()
	var damaged: bool = state.ready and previous_hp >= 0 and state.hp < previous_hp
	if damaged: hurt_until = now + 1800
	previous_hp = state.hp if state.ready else -1
	var critical: bool = state.hp <= 30
	if state.ready and not menu.visible:
		feedback.vitals(damaged, critical)
	elif feedback.critical or feedback.damage:
		feedback.clear_damage()
	var hurt := now < hurt_until
	var status := "生命垂危" if critical else ("受伤" if hurt else "")
	nutrition.visible = state.get("game_mode","") == "survival" and state.has("food")
	fatigue.visible = nutrition.visible
	thermal.visible = nutrition.visible and state.has("temperature")
	if thermal.visible:
		var trend := "↑" if state.temperature_change > 0 else ("↓" if state.temperature_change < 0 else "·")
		thermal.text = "%.2f°C %s %s  %s" % [state.temperature / 100.0, trend, state.cold, state.shelter]
	var urgent := false
	if nutrition.visible:
		nutrition.text = "饱食 %.1f%%    水分 %.1f%%" % [state.food / 100.0, state.water / 100.0]
		fatigue.text = "疲劳 %.1f%%    Z 短休" % (state.fatigue / 100.0)
		if state.rest_id > 0:
			fatigue.text = "短休 %d 秒   Z 结束" % state.rest_remaining
			if state.healing_blocked: fatigue.text += " · 暂停回血"
			elif state.hp < 100: fatigue.text += " · %d 秒后回血" % state.heal_in
		status = "\n".join(_warnings(state,hurt))
		urgent = not status.is_empty()
	var tone := DANGER if critical or hurt or urgent else Palette.PAPER
	vitals.visible = hotbar.visible
	health_bar.value = state.hp
	health_fill.bg_color = DANGER if critical else NORMAL
	var reading := "HP %d/100" % state.hp
	if state.get("flying", false): reading += "  飞行"
	# Keep the bar length and reading position stable as warnings come and go.
	health.text = reading
	health_warning.text = status
	health_warning.visible = not status.is_empty()
	if health.get_theme_color("font_color") != tone:
		health.add_theme_color_override("font_color", tone)
	vitals.reset_size()
	# Allow for platform font substitution at maximum UI scale.
	var bottom := viewport_size.y - Palette.INSET
	if vitals.position.x + vitals.size.x + Palette.GAP > hotbar.position.x:
		bottom = hotbar.position.y - Palette.GAP
	vitals.position.y = bottom - vitals.size.y

	survival_notice.visible = state.ready and state.game_mode == "survival" and not menu.visible and not hotbar.visible
	if survival_notice.visible:
		survival_notice.text = "HP %d/100" % state.hp
		if state.rest_id > 0: survival_notice.text += "   短休 %d 秒" % state.rest_remaining
		if not status.is_empty(): survival_notice.text += "    " + status.replace("\n","    ")
		if survival_notice.get_theme_color("font_color") != tone:
			survival_notice.add_theme_color_override("font_color", tone)
		survival_notice.reset_size()
		survival_notice.position = Vector2((viewport_size.x - survival_notice.size.x) * 0.5, 4)

func _update_hotbar(state: Dictionary, viewport_size: Vector2) -> void:
	# The bridge reuses read-only arrays until their contents or the session changes.
	if not is_same(last_inventory_slots, state.inventory_slots) or last_selected_slot != state.selected_slot:
		var switched: bool = last_selected_slot != state.selected_slot
		if last_selected_slot >= 0 and state.ready:
			if hotbar.visible and switched:
				feedback.select_item(hotbar_slots[state.selected_slot])
			elif not is_same(last_inventory_slots, state.inventory_slots):
				_changed_stack(state.inventory_slots)
		last_inventory_slots = state.inventory_slots
		last_selected_slot = state.selected_slot
		for i in hotbar_slots.size():
			hotbar_slots[i].update_slot(last_inventory_slots[i], i == last_selected_slot, false, {})
		var held: Dictionary = last_inventory_slots[last_selected_slot]
		var caption := "空手" if held.is_empty() else ItemSlot.Display.item_name(held)
		worn_tool = ItemSlot.is_worn(held)
		if held.has("durability"):
			caption += "  ·  耐久 %d/%d" % [held.durability, held.durability_max]
		if switched or caption != held_name.text:
			held_until = Time.get_ticks_msec() + 1800
			held_name.text = caption
			var width := Palette.display_font().get_string_size(caption,HORIZONTAL_ALIGNMENT_LEFT,-1,Palette.EMPHASIS).x
			held_name.custom_minimum_size.x = minf(500,ceilf(width)+26)
			held_name.add_theme_color_override("font_color", DANGER if worn_tool else Palette.PAPER)
	var remaining := held_until - Time.get_ticks_msec()
	# The live placement already names the device. Keep durability warnings independent.
	held_name.visible = worn_tool or (remaining > 0 and (not reticle.visible or equipment_placement.is_empty()))
	held_name.modulate.a = 1.0 if worn_tool or not feedback.motion else clampf(remaining / 300.0, 0.0, 1.0)
	hotbar.reset_size()
	hotbar.position = Vector2((viewport_size.x - hotbar.size.x) * 0.5, viewport_size.y - hotbar.size.y - Palette.INSET)

func _changed_stack(slots: Array) -> void:
	# One cue per snapshot, even if a transfer changes both source and destination.
	if not hotbar.visible and not panel.is_visible_in_tree(): return
	for i in mini(slots.size(), last_inventory_slots.size()):
		if slots[i] == last_inventory_slots[i]: continue
		if hotbar.visible:
			if i < hotbar_slots.size(): feedback.select_item(hotbar_slots[i])
		else:
			feedback.select_item(panel.player_slots[i])
		return

func clear_utility_preview() -> void:
	if _utility_preview_key.is_empty(): return
	_utility_preview_key.clear()
	interaction_hint.set_utility({})

func update_utility_preview(state: Dictionary, active: bool, read_hints: Callable, yaw: float, pitch: float) -> void:
	var build := equipment_placement
	if not active or not state.ready or not state.connected or state.demo or state.dead \
			or state.game_mode != "survival" or state.life_generation <= 0 \
			or menu.visible or overlay != Overlay.NONE or equipment_open or pipe_route.get("active", false) \
			or not build.get("valid", false) or build.kind not in [
				Kind.PUMP, Kind.GENERATOR, Kind.CABLE, Kind.WATER_INTAKE, Kind.WATER_PURIFIER]:
		clear_utility_preview()
		return
	# Reuse the current ghost without writing to IndustryView's placement.
	# Fuel changes affect the readout even when the geometry stays the same.
	var key := [state.generation, state.player_id, state.life_generation, state.revision,
		state.equipment_revision, build.kind, build.origin, build.axis]
	if key == _utility_preview_key: return
	_utility_preview_key = key
	interaction_hint.set_utility(read_hints.call(yaw, pitch))

func reset_feedback() -> void:
	feedback.reset()
	if overlay == Overlay.CRAFT: overlay = Overlay.NONE
	craft_page.reset()
	craft_notice.hide()
	bag_notice.hide()
	needs_request = 0
	last_feedback = ""
	body_page.selected = 0
	feedback_until = 0
	previous_hp = -1
	hurt_until = 0
	held_until = 0
	last_selected_slot = -1

func _update_craft(state: Dictionary, playing: bool, viewport_size: Vector2) -> void:
	var crafting: Dictionary = {}
	if state.ready and state.get("connected", false) and state.game_mode == "survival" and not state.demo and is_instance_valid(craft_page.bridge):
		crafting = craft_page.bridge.craft_state()
	var allowed: bool = crafting.get("available", false) and crafting.life_generation == state.life_generation
	if overlay == Overlay.CRAFT and (not allowed or not playing): overlay = Overlay.NONE
	if allowed: craft_page.update_view(crafting, overlay == Overlay.CRAFT)
	elif not craft_page.view.is_empty(): craft_page.reset()
	craft_button.visible = allowed and playing and overlay in [Overlay.INVENTORY, Overlay.CRAFT]
	craft_button.text = "返回背包  C" if overlay == Overlay.CRAFT else "制作  C"
	craft_button.theme_type_variation = Palette.QUIET if overlay == Overlay.CRAFT else Palette.PRIMARY
	var notify := allowed and playing and not craft_page.visible and craft_page.status.visible
	craft_notice.visible = notify and hotbar.visible
	bag_notice.visible = notify and (inventory_open or container_open)
	if craft_notice.visible or bag_notice.visible:
		var notice := craft_notice if craft_notice.visible else bag_notice
		var suffix := "    Tab → C 取消" if craft_notice.visible and crafting.cancel_ticket > 0 else ""
		notice.text = craft_page.status.text + suffix
		var tint := craft_page.status.get_theme_color("font_color")
		if notice.get_theme_color("font_color") != tint: notice.add_theme_color_override("font_color", tint)
		if craft_notice.visible:
			craft_notice.size = Vector2(minf(464, viewport_size.x - 288), 0)

func update_state(state: Dictionary, captured: bool) -> void:
	if (previous_generation != state.generation or previous_life != state.life_generation
			or previous_player != state.player_id or (previous_hp >= 0 and (not state.ready or state.get("dead", false)))):
		reset_feedback()
		previous_generation = state.generation
		previous_life = state.life_generation
		previous_player = state.player_id
	death_screen.visible = state.ready and state.get("dead",false) and not menu.visible
	if death_screen.visible:
		craft_notice.hide()
		bag_notice.hide()
		mouse_hint.hide()
		var pos: Vector3 = state.body_position
		death_details.text = "第 %d 天  %02d:%02d     ·     X %.1f   Y %.1f   Z %.1f" % [state.death_day,state.death_hour,state.death_minute,pos.x,pos.y,pos.z]
		death_title.text = "第 %d 代结束   ·   %s" % [state.life_generation,state.death_cause]
		var cuts := 0
		for wound in state.wounds:
			if wound.bleeding > 0: cuts += 1
		death_health.text = "饱食 %.1f%%    水分 %.1f%%    疲劳 %.1f%%\n体温 %.2f°C    流血 %d 处" % [state.food / 100.0,state.water / 100.0,state.fatigue / 100.0,state.temperature / 100.0,cuts]
		death_status.text = state.container_error if successor_error.is_empty() else successor_error
		death_status.visible = not death_status.text.is_empty()
		for control in [inventory_layer,panel,hotbar,top,vitals,communications,reticle,interaction_hint,survival_notice]: control.hide()
		log_open = false
		chat.clear()
		return
	if state.get("needs_request",0) != needs_request or state.get("needs_feedback","") != last_feedback:
		last_feedback = state.get("needs_feedback","")
		needs_request = state.needs_request
		feedback_until = Time.get_ticks_msec() + 3000
	if Time.get_ticks_msec() < feedback_until: state.use_feedback = state.needs_feedback
	successor_error = ""
	var playing: bool = state.ready and not menu.visible and not equipment_open
	var viewport_size := get_viewport().get_visible_rect().size
	hotbar.visible = playing and overlay == Overlay.NONE
	mouse_hint.visible = hotbar.visible and not captured
	if mouse_hint.visible:
		var frontier: Dictionary = state.get("frontier",{})
		mouse_hint.text = "左键开始控制视角    ·    Tab 背包"
		if frontier.get("seat_pending",false):
			mouse_hint.text = "等待服务器确认座位…"
		elif frontier.get("available",false):
			mouse_hint.text += "    ·    V 车辆与居民"
	reticle.visible = captured and hotbar.visible
	if state.ready: _update_hotbar(state, viewport_size)
	_update_vitals(state, viewport_size)
	_update_craft(state, playing, viewport_size)
	var can_read := playing and inventory_open
	if not can_read:
		log_open = false
		if not state.ready: chat.clear()
	var opening_log := log_open and not communications.visible
	communications.visible = log_open
	panel.visible = playing and overlay in [Overlay.INVENTORY, Overlay.CHEST]
	body_button.visible = can_read and not log_open and not craft_page.visible and state.get("wounds",[]).size() == 6 and state.game_mode == "survival" and not state.demo
	body_page.visible = body_button.visible and overlay == Overlay.BODY
	body_button.text = "返回背包  B" if body_page.visible else "身体  B"
	inventory_layer.visible = panel.visible or log_open or body_page.visible or craft_page.visible
	panel.carry.visible = panel.visible
	log_button.visible = can_read
	inventory_title.size_flags_horizontal = Control.SIZE_FILL if panel.visible else Control.SIZE_EXPAND_FILL
	log_button.text = "返回背包" if log_open else ("行动记录" if state.demo else "行动记录与聊天")
	if body_page.visible:
		inventory_title.text = "身体状况"
		body_page.update_view(state)
	elif craft_page.visible:
		var job: String = craft_page.view.profession
		inventory_title.text = "随身制作" if job.is_empty() else "随身制作   ·   " + job
	else:
		inventory_title.text = "行动记录" if log_open else (state.container.get("name","箱子") if container_open else "随身物品")
	if panel.visible: panel.update_view(state,container_open)
	else: panel.clear_selection()
	if inventory_layer.visible:
		inventory_close.text = "关闭  Esc" if panel.selected.is_empty() else "关闭"
		_layout_inventory(viewport_size)
	distant_loading.visible = log_open and not state.demo
	distant_loading.text = "远景覆盖  %d%%" % floori(distant_coverage_ratio * 100.0)
	world_clock.visible = state.ready and not state.demo and state.get("world_day", 0) > 0
	top.visible = hotbar.visible and world_clock.visible
	if world_clock.visible:
		world_mode.text = "生存 · 第 %d 代" % state.life_generation if state.game_mode == "survival" else "沙盒"
		world_clock.text = "第 %d 天  %02d:%02d" % [state.world_day, state.world_hour, state.world_minute]
		top.reset_size()
		top.position.x = viewport_size.x - top.size.x - 16
	var p: Vector3 = state.body_position
	coordinates.text = "X %.1f   Y %.1f   Z %.1f" % [p.x, p.y, p.z]
	if not is_same(last_journal,state.journal):
		last_journal = state.journal
		var log_text := "\n".join(PackedStringArray(last_journal))
		if journal.text != log_text: journal.text = log_text
	chat.editable = state.ready and not state.demo
	chat.placeholder_text = "离线漫游不可发送消息" if state.demo else "输入消息或 /help"
	send_chat.visible = chat.editable
	if log_open: send_chat.disabled = chat.text.strip_edges().is_empty()
	if opening_log and chat.editable: chat.grab_focus()
	var was_hinting := interaction_hint.visible
	if reticle.visible: interaction_hint.present(self, state, viewport_size)
	else: interaction_hint.hide()
	if interaction_hint.visible and not was_hinting: feedback.reveal(interaction_hint)
	var invalid := interaction_hint.visible and interaction_hint.invalid
	var actionable := interaction_hint.visible and interaction_hint.actions.visible
	reticle.text = "×" if invalid else ("+" if interaction_hint.visible else "·")
	var tint := DANGER if invalid else (Palette.ACCENT if actionable else Palette.PAPER)
	if reticle.get_theme_color("font_color") != tint:
		reticle.add_theme_color_override("font_color", tint)
