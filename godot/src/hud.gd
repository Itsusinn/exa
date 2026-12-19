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
var death_status: Label
var successor: Button
var successor_error := ""

const MenuScript = preload("res://src/menu.gd")
const Palette = preload("res://src/interface_theme.gd")
const ContainerPanel = preload("res://src/container_panel.gd")
const ItemSlot = preload("res://src/item_slot.gd")
const IndustryModels = preload("res://src/industry_models.gd")
var hotbar: VBoxContainer
var hotbar_slots: Array = []
var last_inventory_slots: Array = []
var last_selected_slot := -1
var last_journal: Array = []
var held_name: Label
var container_panel: PanelContainer
var container_open := false
var container_wanted := false
var container_target: Dictionary = {}
var interaction_hint: Label
var block_target: Dictionary = {}
var equipment_target: Dictionary = {}
var equipment_placement: Dictionary = {}
var equipment_open := false
var pipe_route: Dictionary = {}
var menu: Control
var top: PanelContainer
var vitals: PanelContainer
var health_fill: StyleBoxFlat
var held_until := 0
var communications: VBoxContainer
var log_panel: PanelContainer
var log_button: Button
var log_open := false
var inventory_layer: Control

const NORMAL := Palette.GOOD
const DANGER := Palette.DANGER
const GRAPHITE := Palette.INK

var panel: PanelContainer
var address: LineEdit
var player_name: LineEdit
var certificate: LineEdit
var chat: LineEdit
var world_clock: Label
var health: Label
var coordinates: Label
var journal: RichTextLabel
var reticle: Label
var fov_slider: HSlider
var gi_toggle: CheckButton
var inventory_open := false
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
	top = _backplate(root, Control.PRESET_TOP_RIGHT)
	top.offset_right = -16
	top.offset_left = -16
	top.offset_top = 16
	top.grow_horizontal = Control.GROW_DIRECTION_BEGIN
	world_clock = label(top, "", 15)
	world_clock.add_theme_font_override("font", Palette.technical_font())
	world_clock.add_theme_color_override("font_color", Palette.ACCENT)
	vitals = _backplate(root, Control.PRESET_BOTTOM_LEFT)
	vitals.offset_left = 16
	vitals.offset_bottom = -16
	vitals.grow_vertical = Control.GROW_DIRECTION_BEGIN
	var meters := VBoxContainer.new()
	meters.add_theme_constant_override("separation", 4)
	vitals.add_child(meters)
	health = label(meters, "", 16)
	health.add_theme_font_override("font", Palette.technical_font())
	health_bar = ProgressBar.new()
	health_bar.custom_minimum_size = Vector2(160, 8)
	health_bar.show_percentage = false
	health_fill = Palette.box(NORMAL, 0)
	health_bar.add_theme_stylebox_override("background", Palette.box(Color("39434A"), 0))
	health_bar.add_theme_stylebox_override("fill", health_fill)
	meters.add_child(health_bar)
	inventory_layer = Control.new()
	root.add_child(inventory_layer)
	inventory_layer.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	inventory_layer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	panel = ContainerPanel.new()
	inventory_layer.add_child(panel)
	container_panel = panel
	_build_communications(root)
	reticle = label(root, "·", 24)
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
	interaction_hint = label(root, "", 15)
	interaction_hint.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	interaction_hint.offset_top = 32
	interaction_hint.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	interaction_hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	interaction_hint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	container_panel.transfer_requested.connect(func(request: Dictionary): container_transfer_requested.emit(request))
	container_panel.move_requested.connect(func(r: int, f: int, t: int, q: int): inventory_move_requested.emit(r,f,t,q))
	container_panel.quick_move_requested.connect(func(r: int, s: int): inventory_quick_move_requested.emit(r,s))
	container_panel.close_requested.connect(func(): container_close_requested.emit())
	hotbar = VBoxContainer.new()
	hotbar.set_anchors_and_offsets_preset(Control.PRESET_CENTER_BOTTOM)
	hotbar.offset_bottom = -16
	hotbar.offset_top = -16
	hotbar.grow_horizontal = Control.GROW_DIRECTION_BOTH
	hotbar.grow_vertical = Control.GROW_DIRECTION_BEGIN
	hotbar.add_theme_constant_override("separation", 8)
	hotbar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(hotbar)
	held_name = label(hotbar,"空手",15)
	held_name.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	held_name.mouse_filter = Control.MOUSE_FILTER_IGNORE
	for caption: Label in [held_name, interaction_hint, reticle]:
		caption.add_theme_color_override("font_outline_color", Color(GRAPHITE, 0.9))
		caption.add_theme_constant_override("outline_size", 4)
	var bar := HBoxContainer.new()
	bar.add_theme_constant_override("separation", 4)
	bar.alignment = BoxContainer.ALIGNMENT_CENTER
	bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	hotbar.add_child(bar)
	for i in range(9):
		var slot := ItemSlot.new()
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
	label(content,"随身物品留在死亡地点，任何人都能按 G 拾取。\n下一代将带着一把撬棍，从出生区重新出发。",16).modulate = Palette.MUTED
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

func _build_communications(root: Control) -> void:
	communications = VBoxContainer.new()
	root.add_child(communications)
	communications.set_anchors_and_offsets_preset(Control.PRESET_CENTER_BOTTOM)
	communications.offset_top = -16
	communications.offset_bottom = -16
	communications.grow_vertical = Control.GROW_DIRECTION_BEGIN
	communications.add_theme_constant_override("separation", 8)
	communications.mouse_filter = Control.MOUSE_FILTER_IGNORE
	log_panel = PanelContainer.new()
	communications.add_child(log_panel)
	var content := VBoxContainer.new()
	log_panel.add_child(content)
	var header := HBoxContainer.new()
	content.add_child(header)
	label(header, "行动记录", 17).size_flags_horizontal = Control.SIZE_EXPAND_FILL
	distant_loading = label(header, "", 14)
	distant_loading.add_theme_color_override("font_color", Palette.MUTED)
	journal = RichTextLabel.new()
	journal.add_theme_font_size_override("normal_font_size", 15)
	journal.scroll_following = true
	journal.selection_enabled = true
	content.add_child(journal)
	coordinates = label(content, "", 14)
	for value: Label in [coordinates, distant_loading]:
		value.add_theme_font_override("font", Palette.technical_font())
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 8)
	communications.add_child(row)
	log_button = button(row, "行动记录", func(): log_open = not log_open)
	chat = LineEdit.new()
	chat.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(chat)
	chat.text_submitted.connect(func(text: String):
		if not text.strip_edges().is_empty():
			log_open = true
			chat_requested.emit(text)
			chat.clear())
	button(row, "关闭  Esc", func(): container_close_requested.emit())
	communications.hide()

func close_communications() -> void:
	log_open = false
	communications.hide()

func _layout_inventory(viewport_size: Vector2) -> void:
	# The inventory centers itself in the full viewport. Reserve the chat row
	# only for the backpack, leaving the chest's own fitting logic intact.
	var reserved := communications.size.y + 8.0 if communications.visible else 0.0
	var height := maxf(1.0, viewport_size.y - reserved - 32.0)
	var panel_height := maxf(1.0, panel.size.y * panel.scale.y)
	inventory_layer.pivot_offset = viewport_size * 0.5
	inventory_layer.scale = Vector2.ONE * minf(1.0, height / panel_height)
	inventory_layer.position.y = -reserved * 0.5

func button(parent: Node, text: String, callback: Callable) -> Button:
	var result := Button.new()
	result.text = text
	result.custom_minimum_size.y = 34
	parent.add_child(result)
	result.pressed.connect(callback)
	return result

func update_state(state: Dictionary, captured: bool) -> void:
	death_screen.visible = state.ready and state.get("dead",false) and not menu.visible
	if death_screen.visible:
		var pos: Vector3 = state.body_position
		death_details.text = "第 %d 天  %02d:%02d     ·     X %.1f   Y %.1f   Z %.1f" % [state.death_day,state.death_hour,state.death_minute,pos.x,pos.y,pos.z]
		death_title.text = "第 %d 代角色已死亡" % state.life_generation
		death_status.text = state.container_error if successor_error.is_empty() else successor_error
		death_status.visible = not death_status.text.is_empty()
		for control in [panel,hotbar,top,vitals,communications,reticle,interaction_hint]: control.hide()
		log_open = false
		chat.clear()
		return
	successor_error = ""
	var playing: bool = state.ready and not menu.visible and not equipment_open
	var viewport_size := get_viewport().get_visible_rect().size
	communications.visible = playing and inventory_open and not container_open and not container_wanted
	if not communications.visible:
		log_open = false
		if not state.ready: chat.clear()
	else:
		var half_width := minf(352, viewport_size.x * 0.5 - 16)
		communications.offset_left = -half_width
		communications.offset_right = half_width
		log_panel.visible = log_open
		log_button.text = "返回背包" if log_open else "行动记录"
		journal.custom_minimum_size.y = clampf(viewport_size.y - 256, 80, 320)
		communications.size.y = communications.get_combined_minimum_size().y
		communications.position.y = viewport_size.y - communications.size.y - 16
	panel.visible = playing and (inventory_open or container_open) and not log_open
	if panel.visible:
		panel.update_view(state,container_open)
		_layout_inventory(viewport_size)
	else: panel.clear_selection()
	hotbar.visible = playing and not inventory_open and not container_open and not container_wanted
	# The bridge reuses read-only arrays until their contents or the session changes.
	if not is_same(last_inventory_slots,state.inventory_slots) or last_selected_slot != state.selected_slot:
		var switched: bool = last_selected_slot != state.selected_slot
		last_inventory_slots = state.inventory_slots
		last_selected_slot = state.selected_slot
		for i in range(9): hotbar_slots[i].update_slot(last_inventory_slots[i],i == last_selected_slot,false,{})
		var held: Dictionary = last_inventory_slots[last_selected_slot]
		var caption: String = "空手" if held.is_empty() else held.name
		if held.has("durability"):
			caption += "  ·  耐久 %d/%d" % [held.durability, held.durability_max]
		if switched or caption != held_name.text:
			held_until = Time.get_ticks_msec() + 1800
			held_name.text = caption
	var remaining := held_until - Time.get_ticks_msec()
	held_name.visible = remaining > 0
	held_name.modulate.a = clampf(remaining / 300.0, 0.0, 1.0)
	hotbar.reset_size()
	hotbar.position = Vector2((viewport_size.x - hotbar.size.x) * 0.5, viewport_size.y - hotbar.size.y - 16)
	vitals.visible = hotbar.visible
	distant_loading.visible = log_open and not state.demo
	distant_loading.text = "远景覆盖  %d%%" % floori(distant_coverage_ratio * 100.0)
	health.text = "HP   %03d / 100" % state.hp if state.ready else ""
	if state.get("flying", false): health.text += "  ·  飞行"
	vitals.reset_size()
	vitals.position.y = viewport_size.y - vitals.size.y - (88 if viewport_size.x < 928 else 16)
	health_fill.bg_color = DANGER if state.hp <= 30 else NORMAL
	world_clock.visible = state.ready and not state.demo and state.get("world_day", 0) > 0
	top.visible = hotbar.visible and world_clock.visible
	if world_clock.visible:
		var mode := "生存 · 第 %d 代" % state.life_generation if state.game_mode == "survival" else "沙盒"
		world_clock.text = "%s    ·    第 %d 天    %02d:%02d" % [mode, state.world_day, state.world_hour, state.world_minute]
		top.reset_size()
		top.position.x = viewport_size.x - top.size.x - 16
	health_bar.value = state.hp
	var p: Vector3 = state.body_position
	coordinates.text = "X %.1f   Y %.1f   Z %.1f" % [p.x, p.y, p.z]
	if not is_same(last_journal,state.journal):
		last_journal = state.journal
		var log_text := "\n".join(PackedStringArray(last_journal))
		if journal.text != log_text: journal.text = log_text
	chat.editable = state.ready and not state.demo
	chat.placeholder_text = "离线漫游不可发送消息" if state.demo else "输入消息或 /help，按 Enter 发送"
	reticle.visible = captured and hotbar.visible
	var hint := ""
	if pipe_route.get("active",false):
		hint = pipe_route.get("message","")
		if pipe_route.get("length",0) > 0: hint += " · %d 弯头 · %d 件管道" % [pipe_route.get("elbows",0),pipe_route.get("materials",0)]
	elif not state.container_error.is_empty(): hint = state.container_error
	elif not equipment_placement.is_empty():
		hint = "%s · %s · 右键建造" % [equipment_placement.name,"可放置" if equipment_placement.valid else equipment_placement.reason]
		if equipment_placement.tank: hint += " · Ø%d × %d m / %.0f L · B 规格" % [equipment_placement.diameter,equipment_placement.height,equipment_placement.design_capacity_m3*1000]
		var axis_count: int = equipment_placement.axis_count
		if axis_count == 3: hint += " · %s 轴 / R 旋转" % ["X","Y","Z"][equipment_placement.axis]
		elif axis_count > 1: hint += " · 朝向 %d/%d / R 旋转" % [equipment_placement.axis+1,axis_count]
		if equipment_placement.kind == IndustryModels.Kind.PIPE: hint += " · P 铺管模式"
		if not equipment_target.is_empty(): hint += " · E 查看 / 左键拆除"
	elif not equipment_target.is_empty(): hint = "%s · E 查看 / 左键拆除" % equipment_target.name
	elif not block_target.is_empty():
		hint = block_target.name
		if not container_target.is_empty(): hint += "  ·  E 打开"
	for bag in state.get("remains",[]):
		if bag.reachable:
			hint = "G  拾取公共遗物包  ·  %d 格物品" % bag.stacks
			if not state.container_error.is_empty(): hint += "  ·  " + state.container_error
			break
	interaction_hint.text = hint
	var hint_width := minf(768, viewport_size.x - 32)
	interaction_hint.offset_left = -hint_width * 0.5
	interaction_hint.offset_right = hint_width * 0.5
	var invalid: bool = not equipment_placement.is_empty() and not equipment_placement.valid
	var actionable := not equipment_target.is_empty() or not container_target.is_empty() or not equipment_placement.is_empty()
	reticle.text = "×" if invalid else ("+" if not hint.is_empty() else "·")
	var tint := DANGER if invalid else (Palette.ACCENT if actionable else Palette.PAPER)
	if reticle.get_theme_color("font_color") != tint:
		reticle.add_theme_color_override("font_color", tint)
	interaction_hint.visible = captured and reticle.visible and not hint.is_empty()
