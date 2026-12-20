extends Node3D
## Presentation only. Geometry, targeting and placement validation come from Rust.
const Palette = preload("res://src/interface_theme.gd")
const Guides = preload("res://src/placement_guides.gd")
const PumpDirection = preload("res://src/pump_direction.gd")
const IndustryModels = preload("res://src/industry_models.gd")
const Instruments = preload("res://src/industry_instruments.gd")
const Dashboard = preload("res://src/industry_dashboard.gd")
const UtilityPanel = preload("res://src/utility_panel.gd")
var utility := UtilityPanel.new()
var v5 := preload("res://src/app_config.gd").environment("V5") != "0"
var dashboard: Dashboard
var detail_switch: Button
var displayed_revision := -1
var displayed_pending := -1
const Kind = IndustryModels.Kind
const VALVE_PRESETS := ["全关","25%","50%","75%","全开"]
const ASSEMBLY_ACTIONS = {
	Kind.HEAT_EXCHANGER:"检查换热单元结构",
	Kind.COLUMN:"检查三罐外部接管",
	Kind.REFLUX_COLUMN:"检查冷凝、回流与再沸工艺接管",
}
const THERMAL_TARGETS = {
	Kind.HEAT_EXCHANGER:"A 侧出口温度",
	Kind.CONDENSER:"工艺出口温度",
	Kind.REBOILER:"持液温度",
}
var model_library = IndustryModels.new()
var nodes: Dictionary = {}
var arrows: Dictionary = {}
var arrow_mesh: ArrayMesh
var preview_arrow: MeshInstance3D
var meshes: Dictionary = {}
var wire_meshes: Dictionary = {}
var wire_origins: Dictionary = {}
var wire_clearance: Dictionary = {}
var wire_revision := -1
var preview_wire_revision := -1
var records: Dictionary = {}
var last_revision := -1
var preview: MeshInstance3D
var guides: Dictionary = {}
var panel: PanelContainer
var panel_close: Button
var details: Label
var selected_id := 0
enum PanelMode { CLOSED, INSPECT, BUILD }
var _mode := PanelMode.CLOSED
var opened: bool:
	get: return _mode == PanelMode.INSPECT
var build_opened: bool:
	get: return _mode == PanelMode.BUILD
var placement: Dictionary = {}
var pump_controls: HBoxContainer
var unit_controls: HBoxContainer
var unit_switch: Button
var valve_controls: HBoxContainer
var pump_switch: Button
var pump_direction: Button
var valve_buttons: Array[Button] = []
var feedback: Label
var host_view: Node3D
# One outstanding edit per inspector. Its revision and comparison data
# are discarded together on acknowledgement, timeout or close.
class PendingChange:
	enum Kind { CONTROL, THERMAL, UNIT }
	var kind: Kind
	var revision: int
	var started := Time.get_ticks_msec()
	var expected: Dictionary
	var previous_thermal: Dictionary

	func _init(type: Kind, device: Dictionary, values: Dictionary) -> void:
		kind = type
		revision = device.revision
		expected = values
		if kind == Kind.UNIT:
			previous_thermal = device.get("thermal",{}).duplicate(true)

var _pending: PendingChange
var pending_revision: int:
	get: return _pending.revision if _pending else -1
var thermal_controls: VBoxContainer
var thermal_mode: OptionButton
var thermal_fraction: SpinBox
var thermal_target: SpinBox
var thermal_target_label: Label
var thermal_apply: Button
var thermal_reload: Button
var thermal_facts: Label
var draft_revision := -1
var scroll_area: ScrollContainer
var route_state: Dictionary = {}
var route_nodes: Array[MeshInstance3D] = []
var route_revision := -1
var _route_visible := false
var route_start: MeshInstance3D
var route_target: MeshInstance3D
var build_panel: PanelContainer
var build_diameter: SpinBox
var build_height: SpinBox
var build_title: Label
var build_capacity: Label
var build_apply: Button
var build_import: Button
var build_note: Label
var assembly_button: Button
var assembly_facts: Label
var assembly_started := 0
var assembly_display_key := ""
signal close_requested

func _ready() -> void:
	preview = Guides.ghost()
	add_child(preview)
	arrow_mesh = PumpDirection.create_mesh()
	preview_arrow = _new_arrow(preview)
	preview_arrow.hide()
	route_start = _route_marker(true)
	route_target = _route_marker(false)
	var canvas := CanvasLayer.new()
	add_child(canvas)
	panel = PanelContainer.new()
	panel.theme = Palette.create()
	panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	canvas.add_child(panel)
	get_viewport().size_changed.connect(_fit_panel)
	_fit_panel()
	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation",Palette.GAP)
	panel.add_child(column)
	var scroll := ScrollContainer.new()
	scroll_area = scroll
	scroll.custom_minimum_size = Vector2(0,100)
	scroll.follow_focus = true
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	column.add_child(scroll)
	var content := VBoxContainer.new()
	content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	content.add_theme_constant_override("separation",12)
	scroll.add_child(content)
	if v5:
		dashboard = Dashboard.new()
		content.add_child(dashboard)
		dashboard.header.reparent(column,false)
		column.move_child(dashboard.header,0)
	details = Label.new()
	details.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	content.add_child(details)
	thermal_facts = Label.new()
	thermal_facts.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	content.add_child(thermal_facts)
	assembly_button = Button.new()
	assembly_button.text = "检查换热单元结构"
	assembly_button.pressed.connect(_check_assembly)
	content.add_child(assembly_button)
	assembly_facts = Label.new()
	assembly_facts.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	content.add_child(assembly_facts)
	thermal_controls = VBoxContainer.new()
	thermal_controls.add_theme_constant_override("separation",8)
	content.add_child(thermal_controls)
	thermal_mode = OptionButton.new()
	for label in ["换热关闭","手动换热","A 侧出口温度控制"]: thermal_mode.add_item(label)
	thermal_controls.add_child(thermal_mode)
	thermal_mode.item_selected.connect(_show_thermal_fields)
	thermal_fraction = _thermal_number("手动换热比例 (%)",0,100,1,100)
	thermal_target = _thermal_number("A 侧出口温度目标 (K)",250,600,0.1,330)
	thermal_target_label = thermal_target.get_parent().get_child(0) as Label
	var thermal_buttons := HBoxContainer.new()
	thermal_controls.add_child(thermal_buttons)
	thermal_apply = Button.new()
	thermal_apply.theme_type_variation = Palette.PRIMARY
	thermal_apply.text = "应用热控设定"
	thermal_apply.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	thermal_apply.pressed.connect(_apply_thermal)
	thermal_buttons.add_child(thermal_apply)
	thermal_reload = Button.new()
	thermal_reload.text = "读取当前设置"
	thermal_reload.theme_type_variation = Palette.QUIET
	thermal_reload.pressed.connect(func():
		if pending_revision < 0 and records.has(selected_id):
			_load_thermal_draft(records[selected_id])
			_feedback("")
			_describe(records[selected_id]))
	thermal_buttons.add_child(thermal_reload)
	feedback = Label.new()
	feedback.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	feedback.add_theme_stylebox_override("normal",Palette.box(Palette.SURFACE,6))
	column.add_child(feedback)
	var actions_bar := HBoxContainer.new()
	column.add_child(actions_bar)
	unit_controls = HBoxContainer.new()
	unit_controls.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	actions_bar.add_child(unit_controls)
	unit_switch = Button.new()
	unit_switch.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	unit_switch.pressed.connect(_toggle_unit)
	unit_controls.add_child(unit_switch)
	pump_controls = HBoxContainer.new()
	pump_controls.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	actions_bar.add_child(pump_controls)
	pump_switch = Button.new()
	pump_switch.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pump_switch.pressed.connect(func(): _configure("enabled",not records[selected_id].enabled))
	pump_controls.add_child(pump_switch)
	pump_direction = Button.new()
	pump_direction.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pump_direction.pressed.connect(func(): _configure("pump_reversed",not records[selected_id].pump_reversed))
	pump_controls.add_child(pump_direction)
	valve_controls = HBoxContainer.new()
	valve_controls.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	actions_bar.add_child(valve_controls)
	var opening_label := Label.new()
	opening_label.text = "开度"
	valve_controls.add_child(opening_label)
	for index in VALVE_PRESETS.size():
		var button := Button.new()
		button.text = VALVE_PRESETS[index]
		if index == 0: button.theme_type_variation = Palette.STOP
		button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		button.pressed.connect(func(): _configure("opening",index*0.25))
		valve_controls.add_child(button)
		valve_buttons.append(button)
	var close := Button.new()
	panel_close = close
	close.text = "返回游戏  ·  Esc"
	close.theme_type_variation = Palette.QUIET
	close.pressed.connect(func(): close_requested.emit())
	actions_bar.alignment = BoxContainer.ALIGNMENT_END
	actions_bar.add_child(close)
	if v5:
		# Keep controls and diagnostics above the optional raw inventory.
		detail_switch = Button.new()
		detail_switch.toggle_mode = true
		detail_switch.theme_type_variation = Palette.QUIET
		detail_switch.text = "展开设备明细"
		detail_switch.toggled.connect(func(expanded: bool):
			details.visible = expanded
			detail_switch.text = "收起设备明细" if expanded else "展开设备明细")
		content.add_child(detail_switch)
		content.move_child(details,-1)
		details.hide()
		content.move_child(thermal_controls,2)
		assembly_facts.theme_type_variation = Palette.NOTE
		thermal_facts.theme_type_variation = Palette.NOTE
		details.theme_type_variation = Palette.NOTE
	content.add_child(utility)
	content.move_child(utility,0)
	utility.feedback.connect(_feedback)
	panel.hide()
	var build_center := CenterContainer.new()
	build_center.mouse_filter = Control.MOUSE_FILTER_IGNORE
	build_center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	canvas.add_child(build_center)
	build_panel = PanelContainer.new()
	build_panel.theme = Palette.create()
	build_panel.custom_minimum_size.x = 480
	build_center.add_child(build_panel)
	var build_column := VBoxContainer.new()
	build_column.add_theme_constant_override("separation",12)
	build_panel.add_child(build_column)
	build_title = Label.new()
	build_title.theme_type_variation = Palette.HEADING
	build_column.add_child(build_title)
	build_diameter = _build_number(build_column,"直径",2,6)
	build_height = _build_number(build_column,"高度",3,12)
	build_capacity = Label.new()
	build_capacity.theme_type_variation = Palette.VALUE
	build_column.add_child(build_capacity)
	build_diameter.value_changed.connect(func(_value): _update_build_capacity())
	build_height.value_changed.connect(func(_value): _update_build_capacity())
	build_note = Label.new()
	build_note.theme_type_variation = Palette.NOTE
	build_column.add_child(build_note)
	var actions := HBoxContainer.new()
	build_column.add_child(actions)
	build_apply = Button.new()
	build_apply.theme_type_variation = Palette.PRIMARY
	build_apply.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	build_apply.text = "应用并预览"
	build_apply.pressed.connect(func():
		if host_view.bridge.column_selected():
			if not host_view.bridge.column_build_design().is_empty(): close_requested.emit()
			return
		if host_view.bridge.set_tank_build_spec(int(build_diameter.value),int(build_height.value)):
			close_requested.emit())
	actions.add_child(build_apply)
	build_import = Button.new()
	build_import.text = "导入塔体设计"
	build_import.pressed.connect(func():
		host_view.distillation.host_view = host_view
		var design: Dictionary = host_view.distillation.read_saved_design()
		if not design.is_empty() and host_view.bridge.use_column_design(design): _update_build_capacity()
		else: build_capacity.text = "导入失败，现有建造设计保留。")
	actions.add_child(build_import)
	var build_cancel := Button.new()
	build_cancel.theme_type_variation = Palette.QUIET
	build_cancel.text = "取消 · Esc"
	build_cancel.pressed.connect(func(): close_requested.emit())
	actions.add_child(build_cancel)
	build_panel.hide()

func focus_inspection(backwards: bool) -> void:
	var first := scroll_area.find_next_valid_focus()
	if backwards or first == null or not panel.is_ancestor_of(first):
		panel_close.grab_focus()
	else:
		first.grab_focus()

func page_inspection(direction: int) -> void:
	var page := maxi(1,int(scroll_area.size.y) - 24)
	scroll_area.scroll_vertical += direction * page

func _fit_panel() -> void:
	var extent := get_viewport().get_visible_rect().size
	var compact: bool = v5 and records.get(selected_id,{}).get("kind",-1) in [Kind.PIPE,Kind.PUMP,Kind.VALVE,Kind.PIPE_RACK]
	# Leave room for two lines of feedback without moving controls during a request.
	var half := (extent * 0.5 - Vector2(12,12)).min(Vector2(332,216 if compact else 248)).floor()
	panel.offset_left = -half.x
	panel.offset_right = half.x
	panel.offset_top = -half.y
	panel.offset_bottom = half.y

func _feedback(message: String, warning := false) -> void:
	feedback.visible = not message.is_empty()
	feedback.text = message
	feedback.add_theme_color_override("font_color",Palette.DANGER if warning else Palette.ACCENT)

func _build_number(column: VBoxContainer, title: String, minimum: int, maximum: int) -> SpinBox:
	var row := HBoxContainer.new()
	column.add_child(row)
	var label := Label.new()
	label.text = "%s    %d–%d m" % [title,minimum,maximum]
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(label)
	var input := SpinBox.new()
	input.min_value = minimum
	input.max_value = maximum
	input.step = 1
	input.custom_minimum_size.x = 140
	row.add_child(input)
	return input

func show_build(host: Node3D) -> bool:
	var spec: Dictionary = host.bridge.tank_build_spec()
	var column: bool = host.bridge.column_selected()
	if spec.is_empty() and not column: return false
	close()
	host_view = host
	_mode = PanelMode.BUILD
	var reflux: bool = host.bridge.column_build_kind() == Kind.REFLUX_COLUMN
	var equipment_name: String = ("回流蒸馏塔" if reflux else "蒸馏塔") if column else spec.name
	build_title.text = "%s · 建造规格" % equipment_name
	build_diameter.get_parent().visible = not column
	build_height.get_parent().visible = not column
	build_import.visible = column
	var connection := "喷嘴位于底部两侧。"
	if column:
		connection = "五口检查冷凝、回流与再沸接管，塔体暂不运行。" if reflux else "三口仅检查外部接管，塔体暂不运行。"
	build_note.text = "每台消耗 1 件对应设备，建成后规格固定。\n" + connection + "\nF6 切换控件    Shift + F6 返回上一项"
	if not column:
		build_diameter.value = spec.diameter
		build_height.value = spec.height
	_update_build_capacity()
	build_panel.show()
	return true

func _update_build_capacity() -> void:
	if is_instance_valid(host_view):
		if host_view.bridge.column_selected():
			var design: Dictionary = host_view.bridge.column_build_design()
			build_apply.disabled = design.is_empty()
			build_capacity.text = "导入设计，或返回游戏按 J 准备设计。" if design.is_empty() else "直径 %d m · 高度 %d m\n%d 板 · 进料板 %d\n仅保存结构参数，工艺未经验证。" % [design.diameter,design.spec.trays+2,design.spec.trays,design.spec.feed_tray]
			return
		build_apply.disabled = false
		build_capacity.text = "有效容量  %.1f L" % (host_view.bridge.tank_build_capacity(int(build_diameter.value),int(build_height.value))*1000)

func column_shape_key(design: Dictionary) -> String:
	return "" if design.is_empty() else "%d:%d:%d" % [design.diameter,design.spec.trays,design.spec.feed_tray]

func shape_mesh(host: Node3D, kind: int, axis: int, pipe_ends: Array = [], diameter: int = 2, height: int = 3, column_design: Dictionary = {}) -> ArrayMesh:
	var key := "%d:%d:%s:%d:%d:%s" % [kind,axis,str(pipe_ends),diameter,height,column_shape_key(column_design)]
	if not meshes.has(key):
		var layout: Dictionary = host.bridge.equipment_model_layout({"kind":kind,"axis":axis,"pipe_ends":pipe_ends,"diameter":diameter,"height":height,"column_design":column_design})
		meshes[key] = model_library.build(layout)
		guides[meshes[key]] = Guides.new(layout)
	return meshes[key]

func update_view(host: Node3D) -> void:
	host_view = host
	utility.poll(host)
	var current: int = host.state.get("equipment_revision",0)
	if current != last_revision:
		last_revision = current
		_sync_equipment(host,host.bridge.equipment_state(),host.state.get("equipment_geometry_revision",current))
	if opened:
		if not records.has(selected_id) or host.bridge.equipment_target(host.yaw,host.pitch).get("id",0) != selected_id:
			close_requested.emit()
		else:
			_resolve_change(records[selected_id],Time.get_ticks_msec())
			utility.refresh()
			if not utility.operating and not host.state.container_error.is_empty():
				_feedback(host.state.container_error,true)
			if not v5 or displayed_revision != current or displayed_pending != pending_revision:
				_describe(records[selected_id])
			elif records[selected_id].assembly_check:
				_describe_assembly()
	if build_opened and (not host.state.get("ready",false) or host.state.get("hp",0) <= 0 or (host.bridge.tank_build_spec().is_empty() and not host.bridge.column_selected())): close_requested.emit()
	_update_route(host)
	var next_placement: Dictionary = host.bridge.equipment_preview(host.yaw,host.pitch) if host.captured and not opened and not build_opened and not route_state.get("active",false) else {}
	_sync_preview(host,next_placement)

func _sync_equipment(host: Node3D, devices: Array, geometry_revision: int) -> void:
	records.clear()
	for device in devices:
		records[device.id] = device
		var node: MeshInstance3D = nodes.get(device.id)
		if not is_instance_valid(node):
			node = MeshInstance3D.new()
			node.name = "Equipment_%d" % device.id
			node.gi_mode = GeometryInstance3D.GI_MODE_STATIC
			add_child(node)
			nodes[device.id] = node
		var shape_key := "%d:%d:%s:%d:%d:%s" % [device.kind,device.axis,str(device.get("pipe_ends",[])),device.get("diameter",2),device.get("height",3),column_shape_key(device.get("column_design",{}))]
		if node.get_meta("shape","") != shape_key:
			node.mesh = shape_mesh(host,device.kind,device.axis,device.get("pipe_ends",[]),device.get("diameter",2),device.get("height",3),device.get("column_design",{}))
			node.set_meta("shape",shape_key)
		if node.position != Vector3(device.origin): node.position = Vector3(device.origin)
		if v5: Instruments.sync_device(node,device)
		if device.kind == Kind.PUMP:
			if not arrows.has(device.id): arrows[device.id] = _new_arrow(node)
			_set_arrow(arrows[device.id],device.axis,device.pump_reversed)
		elif arrows.has(device.id):
			arrows[device.id].queue_free()
			arrows.erase(device.id)
	for id in nodes.keys():
		if not records.has(id):
			nodes[id].hide()
			nodes[id].queue_free()
			nodes.erase(id)
			arrows.erase(id)
	if wire_revision == geometry_revision: return
	wire_revision = geometry_revision
	wire_origins.clear()
	wire_clearance.clear()
	for device in devices:
		wire_origins[device.origin] = device.kind
		if v5 and device.kind == Kind.PUMP:
			# Use the existing instrument's actual outward normal. This only
			# shapes spans already authorized by the bridge, never adds one.
			var panel := nodes[device.id].get_node_or_null("Instruments") as Node3D
			if panel:
				var outward := panel.basis.z
				var face := IndustryModels.WIRE_DIRECTIONS.find(-outward)
				if face >= 0:
					var cell := Vector3i(device.origin)+Vector3i(outward)
					wire_clearance[cell] = wire_clearance.get(cell,0) | (1 << face)
	var masks: Dictionary = host.bridge.equipment_wire_faces(wire_origins,{})
	for device in devices:
		_sync_wire(nodes[device.id],masks.get(device.origin,0),wire_clearance.get(device.origin,0))

func _sync_wire(parent: MeshInstance3D, faces: int, clearance := 0) -> void:
	var wire := parent.get_node_or_null("CableSleeves") as MeshInstance3D
	if not faces:
		if wire: wire.free()
		return
	var shape := Vector2i(faces,faces & clearance)
	if wire and wire.get_meta("shape") == shape: return
	if not wire:
		wire = Guides.instance()
		wire.name = "CableSleeves"
		wire.transparency = parent.transparency
		parent.add_child(wire)
	# Only +X and +Z can face instrument panels. At most 3² × 2⁴ - 1 shapes.
	if not wire_meshes.has(shape):
		wire_meshes[shape] = model_library.wire_mesh(faces,shape.y)
	wire.mesh = wire_meshes[shape]
	wire.set_meta("shape",shape)

func _sync_preview(host: Node3D, next_placement: Dictionary) -> void:
	if placement == next_placement and preview.visible == (not next_placement.is_empty()) and preview_wire_revision == wire_revision: return
	preview_wire_revision = wire_revision
	placement = next_placement
	preview.visible = not placement.is_empty()
	var faces := 0
	if preview.visible and placement.valid:
		var masks: Dictionary = host.bridge.equipment_wire_faces(wire_origins,placement)
		faces = masks.get(placement.origin,0)
	_sync_wire(preview,faces,wire_clearance.get(placement.get("origin"),0))
	preview_arrow.visible = preview.visible and placement.get("kind",-1) == Kind.PUMP
	if preview.visible:
		preview.mesh = shape_mesh(host,placement.kind,placement.axis,[],placement.get("diameter",2),placement.get("height",3),placement.get("column_design",{}))
		preview.position = Vector3(placement.origin)
		preview.get_node("Guides").mesh = guides[preview.mesh].overlay(placement.valid, false)
		if preview_arrow.visible: _set_arrow(preview_arrow,placement.axis,placement.get("pump_reversed",false))

func _route_marker(start: bool) -> MeshInstance3D:
	var marker := Guides.instance()
	marker.mesh = Guides.new({}).anchor(start)
	marker.hide()
	add_child(marker)
	return marker

func _mark_anchor(marker: MeshInstance3D, anchor: Dictionary) -> void:
	if not anchor.is_empty():
		for port in records.get(anchor.id, {}).get("ports", []):
			if port.id == anchor.port:
				marker.position = anchor.position
				marker.basis = Basis(Quaternion(Vector3.BACK, Vector3(port.normal)))
				marker.show()
				return
	marker.hide()

func _update_route(host: Node3D) -> void:
	route_state = host.bridge.pipe_route_state(host.yaw,host.pitch)
	var active: bool = route_state.get("active",false) and host.captured and not opened and not build_opened
	route_revision = route_state.get("revision",-1)
	# Input handling can clear route_state before this frame. Track what was
	# actually drawn so cancellation still hides the last markers exactly once.
	if not active and not _route_visible: return
	_route_visible = active
	_mark_anchor(route_start, route_state.get("start", {}) if active else {})
	_mark_anchor(route_target, route_state.get("target", {}) if active else {})
	var cells: Array = route_state.get("cells",[]) if active else []
	for i in range(cells.size()):
		if i >= route_nodes.size():
			var node := Guides.ghost()
			add_child(node)
			route_nodes.append(node)
		var cell: Dictionary = cells[i]
		var shape := Vector3i(cell.first,cell.second,int(route_state.valid))
		if route_nodes[i].get_meta("route_shape",Vector3i(-1,-1,-1)) != shape:
			route_nodes[i].mesh = shape_mesh(host,Kind.PIPE,0,[cell.first,cell.second])
			route_nodes[i].get_node("Guides").mesh = guides[route_nodes[i].mesh].overlay(route_state.valid, true)
			route_nodes[i].set_meta("route_shape",shape)
		if route_nodes[i].position != Vector3(cell.origin): route_nodes[i].position = Vector3(cell.origin)
		if not route_nodes[i].visible: route_nodes[i].show()
	for i in range(cells.size(),route_nodes.size()): route_nodes[i].hide()

func _new_arrow(parent: Node3D) -> MeshInstance3D:
	var marker := MeshInstance3D.new()
	marker.name = "PumpDirection"
	marker.mesh = arrow_mesh
	marker.position = Vector3(0.5,0.5,0.5)
	marker.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	marker.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
	parent.add_child(marker)
	return marker

func _set_arrow(marker: MeshInstance3D, axis: int, reversed: bool) -> void:
	var direction_key := Vector2i(axis,1 if reversed else 0)
	if marker.get_meta("direction",Vector2i(-1,-1)) != direction_key:
		marker.basis = PumpDirection.direction_basis(axis,reversed)
		marker.set_meta("direction",direction_key)

func show_device(device: Dictionary) -> void:
	if device.is_empty(): return
	close()
	selected_id = device.id
	_mode = PanelMode.INSPECT
	_feedback("")
	assembly_display_key = ""
	if v5: detail_switch.button_pressed = false
	scroll_area.scroll_vertical = 0
	_load_thermal_draft(device)
	_fit_panel()
	_describe(device)
	panel.show()
	if is_instance_valid(host_view):
		utility.inspect(host_view,device,v5)

func supports_pipe(device: Dictionary) -> bool:
	return device.get("kind",-1) == Kind.PIPE_RACK and records.values().any(func(other): return other.kind == Kind.PIPE and other.origin == device.origin)

func _describe(device: Dictionary) -> void:
	displayed_revision = last_revision
	displayed_pending = pending_revision
	var tank: bool = device.tank
	var stores_liquid: bool = tank or device.kind == Kind.REBOILER
	var planning: bool = device.planning
	var process_unit: bool = device.process_unit
	var lines := PackedStringArray(["%s  #%d" % [device.name,device.id], "位置  %s" % device.origin])
	if device.kind in [Kind.COLUMN,Kind.REFLUX_COLUMN]:
		var design: Dictionary = device.column_design
		var spec: Dictionary = design.spec
		lines.append("直径 %d m · 高度 %d m · %d 板 · 进料板 %d" % [design.diameter,spec.trays+2,spec.trays,spec.feed_tray])
		lines.append("设计进料 %.3f mol/s · 丁烷 %.3f · %.2f K · %.1f kPa\n回流比 %.3f · 馏出比例 %.3f" % [spec.feed_mol_s,spec.butane_fraction,spec.feed_temperature_k,spec.pressure_pa/1000.0,spec.reflux_ratio,spec.distillate_fraction])
		lines.append("未运行 · 仅保存结构参数，未绑定数值审计")
		lines.append("工艺接管检查不包含冷却水/热媒系统，也不代表热工合格。" if device.kind == Kind.REFLUX_COLUMN else "三罐接管检查不代表完整冷凝、回流、再沸装置或热工合格。")
	if planning or process_unit:
		for port in device.ports:
			lines.append("%d %s · %s" % [port.id,port.role,_port_direction(port.normal)])
		if process_unit:
			lines.append("单元已启用" if device.unit_enabled else "单元已停止 · 连通组保留现有物料")
			lines.append("连接蒸馏塔时整组暂停；当前支持独立单元试验。")
		if device.thermal_control: lines.append("换热使用实际冷热水流；温差或流量不足时能力受限。")
	if tank: lines.append("直径 %d m · 高度 %d m · 有效容量 %.1f L" % [device.diameter,device.height,device.design_capacity_m3*1000])
	elif device.kind == Kind.REBOILER: lines.append("有效工艺容积 %.1f L · 真实持液与气液平衡" % (device.design_capacity_m3*1000))
	if device.kind in Dashboard.UTILITY_KINDS:
		lines.append(Dashboard.utility_summary(device))
		var setting := Dashboard.utility_setting(device)
		if not setting.is_empty(): lines.append(setting)
	elif device.kind == Kind.PIPE and device.get("pipe_ends",[]).size() == 2:
		var faces := ["−X","+X","−Y","+Y","−Z","+Z"]
		lines.append("接头  %s ↔ %s" % [faces[device.pipe_ends[0]],faces[device.pipe_ends[1]]])
	elif device.kind == Kind.TEE: lines.append("三通朝向 %d / %d · R 切换建造朝向" % [device.axis+1,device.axis_count])
	elif not tank: lines.append("方向  %s 轴 · %d 个端口" % [["X","Y","Z"][device.axis],device.ports.size()])
	var supporting := supports_pipe(device)
	if v5: dashboard.display(device,supporting)
	if supporting:
		lines.append("正在承托管道 · 先拆管后拆架")
	elif device.empty: lines.append("库存为空 · 可拆除回收")
	else:
		lines.append("含有物料 · 禁止拆除")
		var names := {"icheme:water":"水","icheme:n_butane":"正丁烷","icheme:n_pentane":"正戊烷"}
		for item in device.contents: lines.append("%s  %.3f mol" % [names.get(item.material,item.material),item.moles])
	var reading := Dashboard.live_reading(device)
	var state: String = device.get("reading",{}).get("status","")
	if device.kind != Kind.PIPE_RACK and (not planning or Instruments.sample_state(state) == Instruments.Sample.PAUSED):
		lines.append("状态  " + Dashboard.status_text(device.kind,state))
	if not reading.is_empty():
		if stores_liquid and Instruments.liquid_ratio(reading) >= 0:
			lines.append("液量  %.1f / %.1f L" % [absf(reading.volume_m3)*1000,reading.capacity_m3*1000])
		if stores_liquid or device.kind in [Kind.PIPE,Kind.VALVE,Kind.PUMP]:
			var flow := Instruments.flow_text(reading.get("flow_m3_s"),"未测")
			lines.append(("净流入  " if stores_liquid else "实测流量  ") + flow)
			if reading.get("pressure_pa") != null: lines.append("绝对压力  %.2f kPa" % (reading.pressure_pa/1000))
			if reading.get("temperature_k") != null: lines.append("温度  %.2f K / %.1f °C" % [reading.temperature_k,reading.temperature_k-273.15])
	if device.kind == Kind.PUMP:
		lines.append("生存需供电 · 沙盒使用测试动力 · 关闭时隔离流路")
		lines.append("设定  %s · 泵向 %s%s" % ["开启" if device.enabled else "停机","−" if device.pump_reversed else "+",["X","Y","Z"][device.axis]])
	elif device.kind == Kind.VALVE: lines.append("阀门开度  %.1f%%" % (device.opening*100))
	if device.kind == Kind.TANK: lines.append("开口水罐 · 单液态水模型")
	elif device.kind == Kind.VESSEL: lines.append("密闭罐 · PR78 正丁烷 / 正戊烷")
	elif device.kind == Kind.HEAT_EXCHANGER: lines.append("橙色 A 侧 / 蓝色 B 侧 · 两流道只交换热量")
	elif device.kind == Kind.CONDENSER: lines.append("工艺侧 / 冷却水侧 · 不持液；出口可能部分冷凝")
	elif device.kind == Kind.REBOILER: lines.append("液体口只出液，顶部口只出气；热水与烃不串料")
	elif device.kind == Kind.TEE: lines.append("单入口、双出口液体分流 · 不支持多入口、气体或串联三通")
	var heat := Dashboard.heat_reading(reading)
	if v5 and not heat.is_empty():
		lines.append("热过程采样步  %d" % heat.sampled_at_tick)
	_describe_thermal(device,heat)
	details.text = "\n".join(lines)
	pump_controls.visible = device.kind == Kind.PUMP
	unit_controls.visible = process_unit
	unit_switch.text = "停止单元" if device.get("unit_enabled",false) else "启用单元"
	unit_switch.theme_type_variation = Palette.STOP if device.get("unit_enabled",false) else Palette.PRIMARY
	unit_switch.disabled = pending_revision >= 0
	valve_controls.visible = device.kind == Kind.VALVE
	pump_switch.text = "停止泵" if device.enabled else "启动泵"
	pump_switch.theme_type_variation = Palette.STOP if device.enabled else Palette.PRIMARY
	if device.kind == Kind.PUMP:
		pump_direction.text = "反向至 %s%s" % ["+" if device.pump_reversed else "−",["X","Y","Z"][device.axis]]
	pump_switch.disabled = pending_revision >= 0
	pump_direction.disabled = pending_revision >= 0
	for index in range(valve_buttons.size()):
		var current := is_equal_approx(device.opening,index*0.25)
		var preset: Button = valve_buttons[index]
		preset.disabled = pending_revision >= 0 or current
		preset.text = ("✓ " if current else "") + VALVE_PRESETS[index]
		preset.add_theme_color_override("font_disabled_color",Palette.GOOD if current else Palette.MUTED)
	thermal_apply.disabled = pending_revision >= 0 or draft_revision != device.revision
	thermal_reload.theme_type_variation = Palette.PRIMARY if draft_revision != device.revision and pending_revision < 0 else Palette.QUIET
	thermal_reload.disabled = pending_revision >= 0
	var assembly: bool = device.assembly_check
	assembly_button.visible = assembly
	assembly_button.text = ASSEMBLY_ACTIONS.get(device.kind,"检查设备结构")
	assembly_facts.visible = assembly
	if assembly: _describe_assembly()

func _port_direction(normal: Vector3i) -> String:
	if normal.x != 0: return "−X" if normal.x < 0 else "+X"
	if normal.y != 0: return "−Y" if normal.y < 0 else "+Y"
	return "−Z" if normal.z < 0 else "+Z"

func _check_assembly() -> void:
	if not opened or not records.has(selected_id): return
	var device: Dictionary = records[selected_id]
	if not device.assembly_check: return
	if assembly_button.disabled: return
	assembly_started = Time.get_ticks_msec()
	host_view.bridge.check_assembly(selected_id,device.revision,host_view.yaw,host_view.pitch)
	_describe_assembly()

func _describe_assembly() -> void:
	var report: Dictionary = host_view.bridge.assembly_report()
	assembly_button.disabled = report.get("pending",false) and Time.get_ticks_msec()-assembly_started < 2000
	if report.get("pending",false):
		if v5:
			assembly_display_key = ""
			assembly_facts.add_theme_color_override("font_color",Palette.ACCENT)
		assembly_facts.text = "等待结构检查…" if assembly_button.disabled else "尚未收到检查结果，可重新检查。"
		return
	if report.get("master_id",0) != selected_id:
		assembly_display_key = ""
		if v5: assembly_facts.add_theme_color_override("font_color",Palette.MUTED)
		if records[selected_id].kind == Kind.REFLUX_COLUMN:
			assembly_facts.text = "进料、回流与两路产品各用一罐。塔顶经冷凝器、回流罐、泵和三通分流，塔底经再沸器返汽并出料。\n仅检查九条工艺线路，不含公用工程。塔体未运行。"
			return
		if records[selected_id].kind == Kind.COLUMN:
			assembly_facts.text = "三个密闭罐相互独立。进料线一泵一阀，两条产品线各一阀。\n仅检查外部接管，塔体未运行。"
			return
		assembly_facts.text = "两侧各用独立进出罐，每条进料线一泵一阀。检查结果不影响运行。"
		return
	var display_key := "%s:%s" % [report.request_id,report.status]
	if v5 and display_key == assembly_display_key: return
	if display_key != assembly_display_key:
		assembly_display_key = display_key
		scroll_area.set_deferred("scroll_vertical",int(assembly_button.position.y))
	var statuses := {"complete":"结构完整","incomplete":"结构不完整","stale":"结构已变化，请重新检查","rejected":"检查未执行"}
	if v5:
		assembly_facts.add_theme_color_override("font_color",Palette.GOOD if report.status == "complete" else Palette.ACCENT)
	var lines := PackedStringArray([statuses.get(report.status,report.status),report.message])
	var labels: Array = {
		Kind.HEAT_EXCHANGER:["A 进料","A 出料","B 进料","B 出料"],
		Kind.COLUMN:["进料","塔顶产品","塔底产品"],
		Kind.REFLUX_COLUMN:["进料","塔顶蒸气","冷凝液","回流泵至三通","回流返回","馏出产品","塔底至再沸器","再沸蒸气返回","塔底产品"],
	}.get(records[selected_id].kind,[])
	for line in report.get("lines",[]):
		var label: String = labels[line.port] if line.port >= 0 and line.port < labels.size() else "线路 %d" % line.port
		var message: String = line.message if records[selected_id].kind == Kind.REFLUX_COLUMN else "%s：%s" % [label,line.message]
		if v5 and report.status in ["complete","incomplete"]:
			message = ("通过   " if line.valid else "待处理   ") + message
		lines.append(message)
		var parts := PackedStringArray()
		for part in [["tank_id","罐"],["pump_id","泵"],["valve_id","阀"]]:
			if line.get(part[0],0) > 0: parts.append("%s #%d" % [part[1],line[part[0]]])
		if not parts.is_empty(): lines.append("  " + " · ".join(parts))
	assembly_facts.text = "\n".join(lines)

func _thermal_number(title: String, minimum: float, maximum: float, step: float, initial: float) -> SpinBox:
	var row := HBoxContainer.new()
	thermal_controls.add_child(row)
	var label := Label.new()
	label.text = title
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(label)
	var input := SpinBox.new()
	input.min_value = minimum
	input.max_value = maximum
	input.step = step
	input.value = initial
	input.custom_minimum_size.x = 130
	row.add_child(input)
	return input

func _load_thermal_draft(device: Dictionary) -> void:
	displayed_revision = -1
	var settings: Dictionary = device.get("thermal",{})
	draft_revision = device.revision
	if settings.is_empty(): return
	thermal_mode.select(settings.mode)
	_show_thermal_fields(settings.mode)
	thermal_fraction.value = settings.duty_fraction*100.0
	thermal_target.value = settings.target_temperature_k

func _show_thermal_fields(mode: int) -> void:
	thermal_fraction.get_parent().visible = mode == 1
	thermal_target.get_parent().visible = mode == 2

func _apply_thermal() -> void:
	if not opened or not records.has(selected_id) or pending_revision >= 0: return
	if not records[selected_id].thermal_control or draft_revision != records[selected_id].revision: return
	var settings := {"mode":thermal_mode.selected,"duty_fraction":thermal_fraction.value/100.0,"target_temperature_k":thermal_target.value}
	var sent: bool = host_view.bridge.configure_thermal(selected_id,draft_revision,settings.mode,settings.duty_fraction,settings.target_temperature_k,host_view.yaw,host_view.pitch)
	_begin_change(sent,PendingChange.Kind.THERMAL,{"thermal":settings})

func _temperature(value: Variant) -> String:
	return "无有效读数" if value == null else "%.2f K" % value

func _describe_thermal(device: Dictionary, reading: Dictionary) -> void:
	var exchanges: bool = device.thermal_control
	thermal_controls.visible = exchanges
	var target_name: String = THERMAL_TARGETS.get(device.kind,"出口温度")
	thermal_mode.set_item_text(2,target_name+"控制")
	thermal_target_label.text = target_name+"目标 (K)"
	var qualities := {"available":"有效","no_flow":"无流动","unavailable":"不可用"}
	var lines := PackedStringArray()
	if reading.is_empty():
		var paused := Instruments.sample_state(device.get("reading",{}).get("status","")) == Instruments.Sample.PAUSED
		if not v5: lines.append("运行暂停 · 无当前热过程读数" if paused else "等待热过程读数")
	else:
		if not v5: lines.append("仪表  %s · 接受步 %d" % [qualities.get(reading.quality,reading.quality),reading.sampled_at_tick])
		if reading.vapor_fraction != null:
			lines.append("%s  %.2f%%" % ["工艺出口气相摩尔分率" if device.kind == Kind.CONDENSER else "气相摩尔分率",reading.vapor_fraction*100.0])
			if device.kind in [Kind.VESSEL,Kind.REBOILER]:
				lines.append("相库存 (mol)")
				for i in range(2): lines.append("%s    液相 %.3f    气相 %.3f" % [["正丁烷","正戊烷"][i],reading.liquid_moles[i],reading.vapor_moles[i]])
		if exchanges and not v5:
			lines.append("传入 %s热功率  %+.3f kW" % ["A 侧" if device.kind == Kind.HEAT_EXCHANGER else "工艺侧",reading.heat_w/1000.0])
			var sides: Array = ["A 橙","B 蓝"] if device.kind == Kind.HEAT_EXCHANGER else ["工艺","冷却水" if device.kind == Kind.CONDENSER else "热水"]
			for i in range(2):
				if device.kind == Kind.REBOILER and i == 0:
					lines.append("持液温度  %s · 工艺净流入 %+.3f L/s" % [_temperature(reading.outlet_temperature_k[i]),reading.flow_m3_s[i]*1000.0])
				else: lines.append("%s  %s → %s · %+.3f L/s" % [sides[i],_temperature(reading.inlet_temperature_k[i]),_temperature(reading.outlet_temperature_k[i]),reading.flow_m3_s[i]*1000.0])
	if exchanges:
		var states := {"off":"关闭","manual":"手动","regulating":"调节中","limited":"受限，未达到目标"}
		if not v5 and not reading.is_empty(): lines.append("热控制  %s" % states.get(reading.control_state,reading.control_state))
		var applied: Dictionary = device.get("thermal",{})
		if not applied.is_empty():
			var current := "关闭"
			if applied.mode == 1: current = "手动 %.0f%%" % (applied.duty_fraction*100.0)
			if applied.mode == 2: current = "%s目标 %.1f K" % [target_name,applied.target_temperature_k]
			lines.append("当前热控   " + current)
		if draft_revision != device.revision: lines.append("设置版本已变化，请读取当前设置后再编辑。")
	thermal_facts.text = "\n".join(lines)
	thermal_facts.visible = not lines.is_empty() and (exchanges or device.kind == Kind.VESSEL)
	thermal_facts.add_theme_color_override("font_color",Palette.DANGER if exchanges and draft_revision != device.revision else Palette.PAPER)

func _toggle_unit() -> void:
	if not opened or not records.has(selected_id) or pending_revision >= 0: return
	var device: Dictionary = records[selected_id]
	if not device.process_unit: return
	var enabled: bool = not device.get("unit_enabled",false)
	var sent: bool = host_view.bridge.set_unit_enabled(selected_id,device.revision,enabled,host_view.yaw,host_view.pitch)
	_begin_change(sent,PendingChange.Kind.UNIT,{"unit_enabled":enabled})

func _configure(field: String, value: Variant) -> void:
	if not opened or not records.has(selected_id) or pending_revision >= 0: return
	var device: Dictionary = records[selected_id].duplicate(true)
	device[field] = value
	var sent: bool = host_view.bridge.configure_equipment(selected_id,device.revision,device.enabled,device.opening,device.pump_reversed,host_view.yaw,host_view.pitch)
	_begin_change(sent,PendingChange.Kind.CONTROL,{field:value})

func _begin_change(sent: bool, kind: PendingChange.Kind, expected: Dictionary) -> void:
	if not sent:
		_feedback("控制未发送，请检查连接后重试。",true)
		return
	_pending = PendingChange.new(kind,records[selected_id],expected)
	_feedback("等待服务端确认…")
	_describe(records[selected_id])

func _resolve_change(device: Dictionary, now: int) -> void:
	if not _pending: return
	var change := _pending
	if device.revision == change.revision:
		if now - change.started <= 2000: return
		_pending = null
		_feedback("未确认更改，请查看状态后重试",true)
		return
	_pending = null
	for field in change.expected:
		if device.get(field) != change.expected[field]:
			if change.kind == PendingChange.Kind.UNIT:
				_feedback("单元状态已被其他操作更新，请核对后重试。",true)
			else:
				_feedback("设备设置已被其他操作更新，请读取当前设置。",true)
			return
	_feedback("")
	match change.kind:
		PendingChange.Kind.THERMAL:
			draft_revision = device.revision
		PendingChange.Kind.UNIT:
			if draft_revision == change.revision and device.get("thermal",{}) == change.previous_thermal:
				draft_revision = device.revision

func close() -> void:
	utility.close()
	_mode = PanelMode.CLOSED
	if is_instance_valid(build_panel): build_panel.hide()
	if is_instance_valid(host_view): host_view.bridge.clear_assembly()
	selected_id = 0
	_pending = null
	panel.hide()

func clear() -> void:
	close()
	utility.reset_session()
	for node in nodes.values():
		node.hide()
		node.queue_free()
	nodes.clear()
	_sync_wire(preview,0)
	wire_meshes.clear()
	wire_origins.clear()
	wire_clearance.clear()
	wire_revision = -1
	preview_wire_revision = -1
	meshes.clear()
	guides.clear()
	preview.mesh = null
	preview.get_node("Guides").mesh = null
	arrows.clear()
	records.clear()
	last_revision = -1
	preview.hide()
	preview_arrow.hide()
	placement.clear()
	route_state.clear()
	for node in route_nodes:
		node.hide()
		node.queue_free()
	route_nodes.clear()
	route_start.hide()
	route_target.hide()
	route_revision = -1
	_route_visible = false
