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
	top = PanelContainer.new()
	top.set_anchors_and_offsets_preset(Control.PRESET_TOP_RIGHT)
	top.offset_left = -338
	top.offset_right = -18
	top.offset_top = 16
	top.offset_bottom = 80
	var bar_style := Palette.box(Color(0.045,0.055,0.045,0.72), 14)
	bar_style.border_width_bottom = 1
	bar_style.border_color = Color(0.8,0.82,0.72,0.16)
	top.add_theme_stylebox_override("panel",bar_style)
	root.add_child(top)
	distant_loading = Label.new()
	distant_loading.set_anchors_and_offsets_preset(Control.PRESET_TOP_RIGHT)
	distant_loading.offset_left = -300
	distant_loading.offset_right = -22
	distant_loading.offset_top = 112
	distant_loading.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	distant_loading.add_theme_font_size_override("font_size",14)
	distant_loading.modulate = Color(0.9,0.93,0.9,0.75)
	distant_loading.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(distant_loading)
	var summary := VBoxContainer.new()
	top.add_child(summary)
	world_clock = label(summary, "", 15)
	world_clock.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	world_clock.modulate = Palette.ACCENT
	var vitals := HBoxContainer.new()
	vitals.add_theme_constant_override("separation", 30)
	summary.add_child(vitals)
	health = label(vitals, "", 17)
	health.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	health.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	health.add_theme_font_override("font",Palette.technical_font())
	health_bar = ProgressBar.new()
	health_bar.custom_minimum_size = Vector2(120,6)
	health_bar.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	health_bar.show_percentage = false
	health_bar.add_theme_stylebox_override("background",Palette.box(Color("515b64"),0))
	health_bar.add_theme_stylebox_override("fill",Palette.box(Palette.ACCENT,0))
	vitals.add_child(health_bar)
	panel = ContainerPanel.new()
	root.add_child(panel)
	container_panel = panel
	var column: VBoxContainer = panel.details
	label(column, "行动记录  /  LOG", 21).add_theme_font_override("font",Palette.display_font())
	journal = RichTextLabel.new()
	journal.add_theme_font_size_override("normal_font_size",14)
	journal.custom_minimum_size = Vector2(225,120)
	journal.scroll_following = true
	column.add_child(journal)
	chat = field(column, "通讯  /  CHAT", "")
	chat.placeholder_text = "输入消息或 /help，按 Enter 发送"
	chat.text_submitted.connect(func(text: String):
		if not text.strip_edges().is_empty():
			chat_requested.emit(text)
			chat.clear())
	coordinates = label(column, "", 14)
	reticle = label(root, "+", 25)
	reticle.add_theme_color_override("font_color",Color.WHITE)
	reticle.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	reticle.mouse_filter = Control.MOUSE_FILTER_IGNORE
	interaction_hint = label(root, "E  打开箱子", 17)
	interaction_hint.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	interaction_hint.position += Vector2(-55, 38)
	interaction_hint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	container_panel.transfer_requested.connect(func(request: Dictionary): container_transfer_requested.emit(request))
	container_panel.move_requested.connect(func(r: int, f: int, t: int, q: int): inventory_move_requested.emit(r,f,t,q))
	container_panel.quick_move_requested.connect(func(r: int, s: int): inventory_quick_move_requested.emit(r,s))
	container_panel.close_requested.connect(func(): container_close_requested.emit())
	hotbar = VBoxContainer.new()
	hotbar.set_anchors_and_offsets_preset(Control.PRESET_CENTER_BOTTOM)
	hotbar.offset_left = -250
	hotbar.offset_right = 250
	hotbar.offset_top = -94
	hotbar.offset_bottom = -16
	hotbar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(hotbar)
	held_name = label(hotbar,"空手",15)
	held_name.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	held_name.mouse_filter = Control.MOUSE_FILTER_IGNORE
	for caption: Label in [held_name, interaction_hint]:
		caption.add_theme_color_override("font_outline_color", Color(0.04,0.06,0.05,0.82))
		caption.add_theme_constant_override("outline_size", 4)
	var bar := HBoxContainer.new()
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
	death_screen.color = Color(0.035,0.045,0.04,0.69)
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
	death_details.modulate = Color("e5b18d")
	death_title = label(content,"",29)
	death_title.add_theme_font_override("font",Palette.display_font())
	label(content,"随身物品留在死亡地点，任何人都能按 G 拾取。\n下一代将带着一把撬棍，从出生区重新出发。",16).modulate = Palette.MUTED
	death_status = label(content,"",15)
	death_status.modulate = Color("e5b18d")
	var actions := HBoxContainer.new()
	actions.add_theme_constant_override("separation",12)
	content.add_child(actions)
	successor = button(actions,"创建下一代角色",func(): successor_requested.emit())
	successor.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	successor.add_theme_stylebox_override("normal",Palette.box(Color("49634e"),16))
	button(actions,"返回主菜单",func(): home_requested.emit())

func label(parent: Node, text: String, size: int) -> Label:
	var result := Label.new()
	result.text = text
	result.add_theme_font_size_override("font_size", size)
	parent.add_child(result)
	return result

func field(parent: Node, caption: String, text: String) -> LineEdit:
	label(parent, caption, 14)
	var result := LineEdit.new()
	result.text = text
	parent.add_child(result)
	return result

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
		for control in [panel,hotbar,top,distant_loading,reticle,interaction_hint]: control.hide()
		return
	successor_error = ""
	panel.visible = (inventory_open or container_open) and state.ready and not menu.visible
	if panel.visible: panel.update_view(state,container_open)
	else: panel.clear_selection()
	hotbar.visible = state.ready and not menu.visible and not panel.visible and not equipment_open
	# The bridge reuses read-only arrays until their contents or the session changes.
	if not is_same(last_inventory_slots,state.inventory_slots) or last_selected_slot != state.selected_slot:
		last_inventory_slots = state.inventory_slots
		last_selected_slot = state.selected_slot
		for i in range(9): hotbar_slots[i].update_slot(last_inventory_slots[i],i == last_selected_slot,false,{})
		var held: Dictionary = last_inventory_slots[last_selected_slot]
		held_name.text = "空手" if held.is_empty() else held.name
		if held.has("durability"):
			held_name.text += "  ·  耐久 %d/%d" % [held.durability, held.durability_max]
	top.visible = state.ready and not menu.visible
	distant_loading.visible = state.ready and not state.demo and not menu.visible and distant_coverage_ratio<0.999999
	distant_loading.text = "远景逐步加载 · %d%%" % floori(distant_coverage_ratio*100.0)
	top.offset_left = -440 if state.get("flying", false) else -338
	health.text = "HP   %03d / 100" % state.hp if state.ready else ""
	if state.get("flying", false): health.text += "  ·  飞行"
	world_clock.visible = state.ready and not state.demo and state.get("world_day", 0) > 0
	if world_clock.visible:
		var mode := "生存 · 第 %d 代" % state.life_generation if state.game_mode == "survival" else "沙盒"
		world_clock.text = "%s    ·    第 %d 天    %02d:%02d" % [mode, state.world_day, state.world_hour, state.world_minute]
	health_bar.value = state.hp
	var p: Vector3 = state.body_position
	coordinates.text = "X %.1f   Y %.1f   Z %.1f" % [p.x, p.y, p.z]
	if not is_same(last_journal,state.journal):
		last_journal = state.journal
		var log_text := "\n".join(PackedStringArray(last_journal))
		if journal.text != log_text: journal.text = log_text
	chat.editable = state.ready and not state.demo
	reticle.visible = state.ready and not panel.visible and not menu.visible and not container_open and not equipment_open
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
		hint = "%s  ·  左键破坏 / 右键放置" % block_target.name
		if not container_target.is_empty(): hint += "  ·  E 打开"
	for bag in state.get("remains",[]):
		if bag.reachable:
			hint = "G  拾取公共遗物包  ·  %d 格物品" % bag.stacks
			if not state.container_error.is_empty(): hint += "  ·  " + state.container_error
			break
	interaction_hint.text = hint
	interaction_hint.position.x = (get_viewport().get_visible_rect().size.x - interaction_hint.size.x) * 0.5
	interaction_hint.visible = captured and reticle.visible and not hint.is_empty()
