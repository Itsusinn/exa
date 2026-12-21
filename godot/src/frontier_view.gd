extends Node3D
## Presentation only. The bridge binds each button to a displayed Rust intent.
const Driver = preload("res://src/driver_visual.gd")
const Resident = preload("res://src/survivor_visual.gd")
const Palette = preload("res://src/interface_theme.gd")
var vehicles := {}
var residents := {}
var panel := PanelContainer.new()
var description := Label.new()
var feedback := Label.new()
var failure := Label.new()
var tracking := Label.new()
var buttons := HFlowContainer.new()
var pages := HFlowContainer.new()
var version := -1
var _bridge: GameBridge
var _life := 0

func setup(bridge: GameBridge) -> void:
	_bridge = bridge
	var layer := CanvasLayer.new()
	layer.layer = 6
	add_child(layer)
	var margin := MarginContainer.new()
	layer.add_child(margin)
	margin.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	margin.mouse_filter = Control.MOUSE_FILTER_IGNORE
	margin.add_theme_constant_override("margin_right",24)
	margin.add_child(panel)
	panel.hide()
	panel.theme = Palette.create()
	panel.size_flags_horizontal = Control.SIZE_SHRINK_END
	panel.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var column := VBoxContainer.new()
	panel.add_child(column)
	var header := HBoxContainer.new()
	column.add_child(header)
	var title := Label.new()
	title.theme_type_variation = Palette.HEADING
	title.text = "车辆与居民"
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(title)
	var back := Button.new()
	back.text = "返回  Esc"
	back.theme_type_variation = Palette.QUIET
	back.pressed.connect(close)
	header.add_child(back)
	column.add_child(description)
	column.add_child(buttons)
	feedback.add_theme_color_override("font_color",Palette.GOOD)
	column.add_child(feedback)
	failure.add_theme_color_override("font_color",Palette.DANGER)
	failure.hide()
	column.add_child(failure)
	column.add_child(HSeparator.new())
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	column.add_child(scroll)
	scroll.add_child(tracking)
	column.add_child(pages)
	for label in [description, feedback, tracking]:
		label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	get_viewport().size_changed.connect(_resize)
	_resize()

func _resize() -> void:
	var extent := get_viewport().get_visible_rect().size
	panel.custom_minimum_size.x = minf(clampf(extent.x * 0.39, 360.0, 510.0),extent.x - 48.0)
	tracking.get_parent().custom_minimum_size.y = clampf(extent.y * 0.12, 55.0, 120.0)

func close() -> void:
	if not panel.visible: return
	panel.hide()
	_bridge.frontier_close()
	version = -1
	feedback.text = ""
	failure.hide()
	description.text = ""
	tracking.text = ""
	_clear_buttons()

func _clear_buttons() -> void:
	for node in buttons.get_children() + pages.get_children():
		node.get_parent().remove_child(node)
		node.queue_free()

func show_panel(yaw: float, pitch: float) -> void:
	panel.show()
	refresh(yaw,pitch)

func refresh(yaw: float, pitch: float) -> void:
	if not panel.visible: return
	var view := _bridge.frontier_panel(yaw,pitch)
	if view.is_empty():
		close()
		return
	description.text = view.description
	tracking.text = view.tracking
	feedback.text = view.feedback
	feedback.visible = not feedback.text.is_empty()
	if view.version == version: return
	version = view.version
	_clear_buttons()
	for i in view.buttons.size():
		var button := Button.new()
		button.text = view.buttons[i]
		button.action_mode = BaseButton.ACTION_MODE_BUTTON_PRESS
		button.pressed.connect(_press.bind(version,i))
		if i < view.action_count:
			buttons.add_child(button)
		else:
			pages.add_child(button)
	buttons.visible = buttons.get_child_count() > 0

func _press(displayed: int, index: int) -> void:
	if not panel.visible or displayed != version: return
	failure.visible = not _bridge.frontier_press(displayed,index)
	if failure.visible:
		failure.text = "请求未发送，请检查当前目标后重试。"

func clear() -> void:
	close()
	_prune(vehicles,{})
	_prune(residents,{})
	_life = 0

func _prune(nodes: Dictionary, live: Dictionary) -> void:
	for id in nodes.keys():
		if not live.has(id):
			nodes[id].reset()
			nodes[id].queue_free()
			nodes.erase(id)

func sync(state: Dictionary, yaw: float, pitch: float) -> void:
	if _life != state.life_generation or state.dead: close()
	_life = state.life_generation
	var live := {}
	for row in state.frontier.get("vehicles",[]):
		live[row.id] = true
		if not vehicles.has(row.id):
			vehicles[row.id] = Driver.new()
			add_child(vehicles[row.id])
		vehicles[row.id].sync_driver(row,state.player_id)
	_prune(vehicles,live)
	live.clear()
	for row in state.frontier.get("residents",[]):
		live[row.id] = true
		if not residents.has(row.id):
			residents[row.id] = Resident.new()
			add_child(residents[row.id])
		residents[row.id].sync_survivor(row)
	_prune(residents,live)
	refresh(yaw,pitch)
