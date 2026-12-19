extends Node3D
## Presentation only. Geometry, targeting and placement validation come from Rust.
const Palette = preload("res://src/interface_theme.gd")
const PumpDirection = preload("res://src/pump_direction.gd")
const IndustryModels = preload("res://src/industry_models.gd")
const Instruments = preload("res://src/industry_instruments.gd")
const Dashboard = preload("res://src/industry_dashboard.gd")
var v5 := preload("res://src/app_config.gd").environment("V5") != "0"
var dashboard: Dashboard
var detail_switch: Button
var displayed_revision := -1
var displayed_pending := -1
const Kind = IndustryModels.Kind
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
var records: Dictionary = {}
var last_revision := -1
var preview: MeshInstance3D
var preview_material: StandardMaterial3D
var panel: PanelContainer
var panel_close: Button
var details: Label
var selected_id := 0
var opened := false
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
var pending_revision := -1
var pending_since := 0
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
var pending_thermal: Dictionary = {}
var pending_unit: Variant = null
var pending_unit_settings: Dictionary = {}
var route_state: Dictionary = {}
var route_nodes: Array[MeshInstance3D] = []
var route_revision := -1
var _route_visible := false
var route_start: MeshInstance3D
var route_target: MeshInstance3D
var build_opened := false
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
	preview_material = StandardMaterial3D.new()
	preview_material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	preview_material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	preview_material.cull_mode = BaseMaterial3D.CULL_DISABLED
	preview = MeshInstance3D.new()
	preview.material_override = preview_material
	preview.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	preview.hide()
	add_child(preview)
	arrow_mesh = PumpDirection.create_mesh()
	preview_arrow = _new_arrow(preview)
	preview_arrow.hide()
	route_start = _route_marker(Color(0.98,0.72,0.18))
	route_target = _route_marker(Color(0.2,0.8,1.0))
	var canvas := CanvasLayer.new()
	add_child(canvas)
	panel = PanelContainer.new()
	panel.theme = Palette.create()
	panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	panel.offset_left = -285
	panel.offset_top = -250
	panel.offset_right = 285
	panel.offset_bottom = 250
	canvas.add_child(panel)
	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation",16)
	panel.add_child(column)
	var scroll := ScrollContainer.new()
	scroll_area = scroll
	scroll.custom_minimum_size = Vector2(530,355)
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	column.add_child(scroll)
	var content := VBoxContainer.new()
	content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	content.add_theme_constant_override("separation",12)
	scroll.add_child(content)
	if v5:
		panel.offset_left = -315
		panel.offset_right = 315
		panel.offset_top = -235
		panel.offset_bottom = 235
		column.add_theme_constant_override("separation",8)
		scroll.custom_minimum_size = Vector2(530,200)
		scroll.follow_focus = true
		dashboard = Dashboard.new()
		content.add_child(dashboard)
	details = Label.new()
	details.custom_minimum_size = Vector2(500,0)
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
	thermal_fraction = _thermal_number("手动换热比例 (%)",0,100,1,100)
	thermal_target = _thermal_number("A 侧出口温度目标 (K)",250,600,0.1,330)
	thermal_target_label = thermal_target.get_parent().get_child(0) as Label
	var thermal_buttons := HBoxContainer.new()
	thermal_controls.add_child(thermal_buttons)
	thermal_apply = Button.new()
	thermal_apply.theme_type_variation = Palette.PRIMARY
	thermal_apply.text = "应用热控制"
	thermal_apply.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	thermal_apply.pressed.connect(_apply_thermal)
	thermal_buttons.add_child(thermal_apply)
	thermal_reload = Button.new()
	thermal_reload.text = "读取当前设置"
	thermal_reload.pressed.connect(func():
		if records.has(selected_id): _load_thermal_draft(records[selected_id]))
	thermal_buttons.add_child(thermal_reload)
	unit_controls = HBoxContainer.new()
	column.add_child(unit_controls)
	unit_switch = Button.new()
	unit_switch.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	unit_switch.pressed.connect(_toggle_unit)
	unit_controls.add_child(unit_switch)
	pump_controls = HBoxContainer.new()
	column.add_child(pump_controls)
	pump_switch = Button.new()
	pump_switch.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pump_switch.pressed.connect(func(): _configure("enabled",not records[selected_id].enabled))
	pump_controls.add_child(pump_switch)
	pump_direction = Button.new()
	pump_direction.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pump_direction.pressed.connect(func(): _configure("pump_reversed",not records[selected_id].pump_reversed))
	pump_controls.add_child(pump_direction)
	valve_controls = HBoxContainer.new()
	column.add_child(valve_controls)
	for percent in [0,25,50,75,100]:
		var button := Button.new()
		button.text = "%d%%" % percent
		button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		button.pressed.connect(func(): _configure("opening",percent/100.0))
		valve_controls.add_child(button)
		valve_buttons.append(button)
	feedback = Label.new()
	feedback.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	column.add_child(feedback)
	var close := Button.new()
	panel_close = close
	close.text = "返回游戏  ·  Esc"
	close.theme_type_variation = Palette.QUIET
	close.pressed.connect(func(): close_requested.emit())
	column.add_child(close)
	if v5:
		# Keep controls and diagnostics above the optional raw inventory.
		detail_switch = Button.new()
		detail_switch.toggle_mode = true
		detail_switch.text = "展开设备明细"
		detail_switch.toggled.connect(func(expanded: bool):
			details.visible = expanded
			detail_switch.text = "收起设备明细" if expanded else "展开设备明细")
		content.add_child(detail_switch)
		content.move_child(details,-1)
		details.hide()
		content.move_child(thermal_controls,1)
		assembly_facts.add_theme_stylebox_override("normal",Palette.box(Palette.SURFACE,10))
		thermal_facts.add_theme_color_override("font_color",Palette.MUTED)
		feedback.add_theme_color_override("font_color",Palette.ACCENT)
	panel.hide()
	build_panel = PanelContainer.new()
	build_panel.theme = Palette.create()
	build_panel.set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	build_panel.grow_vertical = Control.GROW_DIRECTION_BOTH
	build_panel.offset_left = -240
	build_panel.offset_right = 240
	build_panel.offset_top = -150
	build_panel.offset_bottom = 150
	canvas.add_child(build_panel)
	var build_column := VBoxContainer.new()
	build_column.add_theme_constant_override("separation",16)
	build_panel.add_child(build_column)
	build_title = Label.new()
	build_title.theme_type_variation = Palette.HEADING
	build_column.add_child(build_title)
	build_diameter = _build_number(build_column,"直径 (m)",2,6)
	build_height = _build_number(build_column,"高度 (m)",3,12)
	build_capacity = Label.new()
	build_capacity.theme_type_variation = Palette.VALUE
	build_capacity.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	build_column.add_child(build_capacity)
	build_diameter.value_changed.connect(func(_value): _update_build_capacity())
	build_height.value_changed.connect(func(_value): _update_build_capacity())
	build_note = Label.new()
	build_note.text = "每台消耗 1 件测试设备\n建成后尺寸固定；喷嘴位于底部两侧。"
	build_column.add_child(build_note)
	build_apply = Button.new()
	build_apply.theme_type_variation = Palette.PRIMARY
	build_apply.text = "应用并预览"
	build_apply.pressed.connect(func():
		if host_view.bridge.column_selected():
			if not host_view.bridge.column_build_design().is_empty(): close_requested.emit()
			return
		if host_view.bridge.set_tank_build_spec(int(build_diameter.value),int(build_height.value)):
			close_requested.emit())
	build_column.add_child(build_apply)
	build_import = Button.new()
	build_import.text = "导入已保存塔体设计"
	build_import.pressed.connect(func():
		host_view.distillation.host_view = host_view
		var design: Dictionary = host_view.distillation.read_saved_design()
		if not design.is_empty() and host_view.bridge.use_column_design(design): _update_build_capacity()
		else: build_capacity.text = "导入失败，现有建造设计保留。")
	build_column.add_child(build_import)
	var build_cancel := Button.new()
	build_cancel.theme_type_variation = Palette.QUIET
	build_cancel.text = "取消 · Esc"
	build_cancel.pressed.connect(func(): close_requested.emit())
	build_column.add_child(build_cancel)
	build_panel.hide()

func _build_number(column: VBoxContainer, title: String, minimum: int, maximum: int) -> SpinBox:
	var row := HBoxContainer.new()
	column.add_child(row)
	var label := Label.new()
	label.text = title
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
	build_opened = true
	var reflux: bool = host.bridge.column_build_kind() == Kind.REFLUX_COLUMN
	build_title.text = ("回流蒸馏塔 · 已冻结设计" if reflux else "蒸馏塔 · 已冻结设计") if column else "%s · 建造规格" % spec.name
	build_diameter.get_parent().visible = not column
	build_height.get_parent().visible = not column
	build_import.visible = column
	build_note.text = "每台消耗 1 件测试设备；建成后固定。\n塔体暂不运行；三口只作外部接管检查。" if column else "每台消耗 1 件测试设备\n建成后尺寸固定；喷嘴位于底部两侧。"
	if reflux: build_note.text = "每台消耗 1 件测试设备；建成后固定。\n五口连接冷凝、回流和再沸装置。\n本阶段只检查工艺接管，尚未运行。"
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
			build_capacity.text = "请按 J 准备并用于建造，或导入保存设计。" if design.is_empty() else "直径 %d m · 高度 %d m\n%d 板 · 进料板 %d\n仅结构参数，非热工认证。" % [design.diameter,design.spec.trays+2,design.spec.trays,design.spec.feed_tray]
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
	return meshes[key]

func update_view(host: Node3D) -> void:
	host_view = host
	var current: int = host.state.get("equipment_revision",0)
	if current != last_revision:
		last_revision = current
		records.clear()
		for device in host.bridge.equipment_state():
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
				nodes[id].queue_free()
				nodes.erase(id)
				arrows.erase(id)
	if opened:
		if not records.has(selected_id) or host.bridge.equipment_target(host.yaw,host.pitch).get("id",0) != selected_id:
			close_requested.emit()
		else:
			if pending_revision >= 0 and records[selected_id].revision != pending_revision:
				pending_revision = -1
				if pending_unit != null and records[selected_id].get("unit_enabled",false) != pending_unit:
					feedback.text = "单元状态已被其他操作更新，请核对后重试。"
				elif not pending_thermal.is_empty() and records[selected_id].get("thermal",{}) != pending_thermal:
					feedback.text = "设备设置已被其他操作更新，请读取当前设置。"
				else:
					feedback.text = "设置已同步"
					if not pending_thermal.is_empty(): draft_revision = records[selected_id].revision
					if pending_unit != null and records[selected_id].get("thermal",{}) == pending_unit_settings:
						draft_revision = records[selected_id].revision
				pending_thermal.clear()
				pending_unit = null
				pending_unit_settings.clear()
			elif pending_revision >= 0 and Time.get_ticks_msec()-pending_since > 2000:
				pending_revision = -1
				pending_thermal.clear()
				pending_unit = null
				pending_unit_settings.clear()
				feedback.text = "未确认更改，请查看状态后重试"
			if not host.state.container_error.is_empty(): feedback.text = host.state.container_error
			if not v5 or displayed_revision != current or displayed_pending != pending_revision:
				_describe(records[selected_id])
			elif records[selected_id].assembly_check:
				_describe_assembly()
	if build_opened and (not host.state.get("ready",false) or host.state.get("hp",0) <= 0 or (host.bridge.tank_build_spec().is_empty() and not host.bridge.column_selected())): close_requested.emit()
	_update_route(host)
	var next_placement: Dictionary = host.bridge.equipment_preview(host.yaw,host.pitch) if host.captured and not opened and not route_state.get("active",false) else {}
	if placement == next_placement and preview.visible == (not next_placement.is_empty()): return
	placement = next_placement
	preview.visible = not placement.is_empty()
	preview_arrow.visible = preview.visible and placement.get("kind",-1) == Kind.PUMP
	if preview.visible:
		preview.mesh = shape_mesh(host,placement.kind,placement.axis,[],placement.get("diameter",2),placement.get("height",3),placement.get("column_design",{}))
		preview.position = Vector3(placement.origin)
		preview_material.albedo_color = Color(0.4,0.85,0.55,0.32) if placement.valid else Color(0.95,0.3,0.25,0.32)
		if preview_arrow.visible: _set_arrow(preview_arrow,placement.axis,placement.get("pump_reversed",false))

func _route_marker(colour: Color) -> MeshInstance3D:
	var marker := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(0.16,0.16,0.16)
	marker.mesh = box
	var paint := StandardMaterial3D.new()
	paint.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	paint.albedo_color = colour
	marker.material_override = paint
	marker.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	marker.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
	marker.hide()
	add_child(marker)
	return marker

func _update_route(host: Node3D) -> void:
	route_state = host.bridge.pipe_route_state(host.yaw,host.pitch)
	var active: bool = route_state.get("active",false) and host.captured and not opened
	route_revision = route_state.get("revision",-1)
	# Input handling can clear route_state before this frame. Track what was
	# actually drawn so cancellation still hides the last markers exactly once.
	if not active and not _route_visible: return
	_route_visible = active
	for pair in [[route_start,"start"],[route_target,"target"]]:
		var anchor: Dictionary = route_state.get(pair[1],{})
		pair[0].visible = active and not anchor.is_empty()
		if pair[0].visible: pair[0].position = anchor.position
	var cells: Array = route_state.get("cells",[]) if active else []
	for i in range(cells.size()):
		if i >= route_nodes.size():
			var node := MeshInstance3D.new()
			node.material_override = preview_material
			node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			node.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
			add_child(node)
			route_nodes.append(node)
		var cell: Dictionary = cells[i]
		var shape := Vector2i(cell.first,cell.second)
		if route_nodes[i].get_meta("route_shape",Vector2i(-1,-1)) != shape:
			route_nodes[i].mesh = shape_mesh(host,Kind.PIPE,0,[cell.first,cell.second])
			route_nodes[i].set_meta("route_shape",shape)
		if route_nodes[i].position != Vector3(cell.origin): route_nodes[i].position = Vector3(cell.origin)
		if not route_nodes[i].visible: route_nodes[i].show()
	for i in range(cells.size(),route_nodes.size()): route_nodes[i].hide()
	if active: preview_material.albedo_color = Color(0.4,0.85,0.55,0.32) if route_state.get("valid",false) else Color(0.95,0.3,0.25,0.32)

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
	opened = true
	pending_revision = -1
	pending_thermal.clear()
	pending_unit = null
	pending_unit_settings.clear()
	feedback.text = ""
	assembly_display_key = ""
	if v5: detail_switch.button_pressed = false
	scroll_area.scroll_vertical = 0
	_load_thermal_draft(device)
	_describe(device)
	panel.show()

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
	if device.kind == Kind.PIPE and device.get("pipe_ends",[]).size() == 2:
		var faces := ["−X","+X","−Y","+Y","−Z","+Z"]
		lines.append("接头  %s ↔ %s" % [faces[device.pipe_ends[0]],faces[device.pipe_ends[1]]])
	elif device.kind == Kind.TEE: lines.append("三通朝向 %d / %d · R 切换建造朝向" % [device.axis+1,device.axis_count])
	elif not tank: lines.append("方向  %s 轴 · %d 个端口" % [["X","Y","Z"][device.axis],device.ports.size()])
	var supporting: bool = device.kind == Kind.PIPE_RACK and records.values().any(func(other): return other.kind == Kind.PIPE and other.origin == device.origin)
	if v5: dashboard.display(device,supporting)
	if supporting:
		lines.append("正在承托管道 · 先拆管后拆架")
	elif device.empty: lines.append("库存为空 · 可拆除回收")
	else:
		lines.append("含有物料 · 禁止拆除")
		var names := {"icheme:water":"水","icheme:n_butane":"正丁烷","icheme:n_pentane":"正戊烷"}
		for item in device.contents: lines.append("%s  %.3f mol" % [names.get(item.material,item.material),item.moles])
	var reading: Dictionary = device.get("reading",{})
	if reading.is_empty(): lines.append("等待运行读数")
	else:
		var statuses := {"disconnected":"未连通","closed":"已隔离","flowing":"输送中","idle":"静止"}
		lines.append("状态  %s" % statuses.get(reading.status,reading.status))
		if not str(reading.status).begins_with("暂停："):
			if stores_liquid:
				var volume: float = 0.0 if reading.volume_m3 == 0 else reading.volume_m3
				lines.append("液量  %.1f / %.1f L" % [volume*1000,reading.capacity_m3*1000])
			# A heat exchanger has two independent passages, not one aggregate stream.
			# Its temperatures and signed flows are presented per side below.
			if not planning and device.kind not in [Kind.HEAT_EXCHANGER,Kind.CONDENSER,Kind.TEE]:
				lines.append("绝对压力  %s · %s %+.3f L/s" % ["未计算" if reading.pressure_pa == null else "%.2f kPa" % (reading.pressure_pa/1000),"净流入" if stores_liquid else "流量",reading.flow_m3_s*1000])
				if reading.temperature_k != null: lines.append("温度  %.2f K / %.1f °C" % [reading.temperature_k,reading.temperature_k-273.15])
				else: lines.append("温度  未计算")
	if device.kind == Kind.PUMP:
		lines.append("测试动力 · 关闭时隔离流路")
		lines.append("输送方向  %s%s" % ["−" if device.pump_reversed else "+",["X","Y","Z"][device.axis]])
	elif device.kind == Kind.VALVE: lines.append("阀门开度  %.0f%%" % (device.opening*100))
	if device.kind == Kind.TANK: lines.append("开口水罐 · 单液态水模型")
	elif device.kind == Kind.VESSEL: lines.append("密闭罐 · PR78 正丁烷 / 正戊烷")
	elif device.kind == Kind.HEAT_EXCHANGER: lines.append("橙色 A 侧 / 蓝色 B 侧 · 两流道只交换热量")
	elif device.kind == Kind.CONDENSER: lines.append("工艺侧 / 冷却水侧 · 不持液；出口可能部分冷凝")
	elif device.kind == Kind.REBOILER: lines.append("液体口只出液，顶部口只出气；热水与烃不串料")
	elif device.kind == Kind.TEE: lines.append("单入口、双出口液体分流 · 不支持多入口、气体或串联三通")
	var paused := str(reading.get("status","")).begins_with("暂停：")
	_describe_thermal(device,{} if v5 and paused else reading.get("thermal",{}))
	details.text = "\n".join(lines)
	pump_controls.visible = device.kind == Kind.PUMP
	unit_controls.visible = process_unit
	unit_switch.text = "停止单元" if device.get("unit_enabled",false) else "启用单元"
	unit_switch.theme_type_variation = Palette.STOP if device.get("unit_enabled",false) else Palette.PRIMARY
	unit_switch.disabled = pending_revision >= 0
	valve_controls.visible = device.kind == Kind.VALVE
	pump_switch.text = "停止泵" if device.enabled else "启动泵"
	pump_switch.theme_type_variation = Palette.STOP if device.enabled else Palette.PRIMARY
	pump_direction.text = "反转方向"
	pump_switch.disabled = pending_revision >= 0
	pump_direction.disabled = pending_revision >= 0
	for index in range(valve_buttons.size()):
		valve_buttons[index].disabled = pending_revision >= 0 or is_equal_approx(device.opening,index*0.25)
	thermal_apply.disabled = pending_revision >= 0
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
		if v5: assembly_facts.add_theme_color_override("font_color",Palette.PAPER)
		if records[selected_id].kind == Kind.REFLUX_COLUMN:
			assembly_facts.text = "进料罐、回流罐和两产品罐须独立。\n塔顶经冷凝器进入回流罐，经泵和三通分成回流与馏出；塔底经再沸器分成返汽与产品。\n仅检查九条工艺线路，不检查公用工程；完整蒸馏塔仍未运行。"
			return
		if records[selected_id].kind == Kind.COLUMN:
			assembly_facts.text = "三个独立密闭罐：进料线一泵一阀，两产品线各一阀。\n仅检查外部连接；塔体暂不运行。"
			return
		assembly_facts.text = "模板：两侧各有独立进出罐；每条进料线有一泵一阀。\n仅检查连接与部件，设备运行不受此检查限制。"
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
	thermal_fraction.value = settings.duty_fraction*100.0
	thermal_target.value = settings.target_temperature_k

func _apply_thermal() -> void:
	if not opened or not records.has(selected_id) or pending_revision >= 0: return
	if not records[selected_id].thermal_control: return
	pending_revision = records[selected_id].revision
	pending_since = Time.get_ticks_msec()
	feedback.text = "等待服务端确认…"
	pending_thermal = {"mode":thermal_mode.selected,"duty_fraction":thermal_fraction.value/100.0,"target_temperature_k":thermal_target.value}
	host_view.bridge.configure_thermal(selected_id,draft_revision,thermal_mode.selected,thermal_fraction.value/100.0,thermal_target.value,host_view.yaw,host_view.pitch)

func _temperature(value: Variant) -> String:
	return "无有效读数" if value == null else "%.2f K" % value

func _describe_thermal(device: Dictionary, reading: Dictionary) -> void:
	var exchanges: bool = device.thermal_control
	thermal_controls.visible = exchanges
	thermal_facts.visible = not reading.is_empty() or exchanges or device.kind == Kind.VESSEL
	var target_name: String = THERMAL_TARGETS.get(device.kind,"出口温度")
	thermal_mode.set_item_text(2,target_name+"控制")
	thermal_target_label.text = target_name+"目标 (K)"
	if reading.is_empty() and not v5:
		thermal_facts.text = "等待热过程读数"
		return
	var qualities := {"available":"有效","no_flow":"无流动","unavailable":"不可用"}
	var lines := PackedStringArray()
	if reading.is_empty():
		var paused := str(device.get("reading",{}).get("status","")).begins_with("暂停：")
		lines.append("运行暂停 · 无当前热过程读数" if paused else "等待热过程读数")
	else:
		lines.append("仪表  %s · 接受步 %d" % [qualities.get(reading.quality,reading.quality),reading.sampled_at_tick])
	if reading.get("quality","unavailable") != "unavailable":
		if reading.vapor_fraction != null:
			lines.append("%s  %.2f%%" % ["工艺出口气相摩尔分率" if device.kind == Kind.CONDENSER else "气相摩尔分率",reading.vapor_fraction*100.0])
			if device.kind in [Kind.VESSEL,Kind.REBOILER]:
				lines.append("相库存 (mol)         液相         气相")
				for i in range(2): lines.append("%s     %.3f     %.3f" % [["正丁烷","正戊烷"][i],reading.liquid_moles[i],reading.vapor_moles[i]])
		if exchanges:
			lines.append("传入 %s热功率  %+.3f kW" % ["A 侧" if device.kind == Kind.HEAT_EXCHANGER else "工艺侧",reading.heat_w/1000.0])
			var sides: Array = ["A 橙","B 蓝"] if device.kind == Kind.HEAT_EXCHANGER else ["工艺","冷却水" if device.kind == Kind.CONDENSER else "热水"]
			for i in range(2):
				if device.kind == Kind.REBOILER and i == 0:
					lines.append("持液温度  %s · 工艺净流入 %+.3f L/s" % [_temperature(reading.outlet_temperature_k[i]),reading.flow_m3_s[i]*1000.0])
				else: lines.append("%s  %s → %s · %+.3f L/s" % [sides[i],_temperature(reading.inlet_temperature_k[i]),_temperature(reading.outlet_temperature_k[i]),reading.flow_m3_s[i]*1000.0])
	if exchanges:
		var states := {"off":"关闭","manual":"手动","regulating":"调节中","limited":"受限，未达到目标"}
		if not reading.is_empty(): lines.append("热控制  %s" % states.get(reading.control_state,reading.control_state))
		var applied: Dictionary = device.get("thermal",{})
		if not applied.is_empty(): lines.append("已应用：模式 %s · 比例 %.0f%% · 目标 %.1f K" % [["关闭","手动",target_name][applied.mode],applied.duty_fraction*100.0,applied.target_temperature_k])
		if draft_revision != device.revision: lines.append("设置版本已变化；读取当前设置后再编辑。")
	thermal_facts.text = "\n".join(lines)

func _toggle_unit() -> void:
	if not opened or not records.has(selected_id) or pending_revision >= 0: return
	var device: Dictionary = records[selected_id]
	if not device.process_unit: return
	var enabled: bool = not device.get("unit_enabled",false)
	if not host_view.bridge.set_unit_enabled(selected_id,device.revision,enabled,host_view.yaw,host_view.pitch):
		feedback.text = "控制未发送，请检查连接后重试。"
		return
	pending_revision = device.revision
	pending_since = Time.get_ticks_msec()
	pending_unit = enabled
	pending_unit_settings = device.get("thermal",{}).duplicate(true)
	feedback.text = "等待服务端确认…"
	_describe(device)

func _configure(field: String, value: Variant) -> void:
	if not opened or not records.has(selected_id) or pending_revision >= 0: return
	var device: Dictionary = records[selected_id].duplicate(true)
	device[field] = value
	pending_revision = device.revision
	pending_since = Time.get_ticks_msec()
	feedback.text = "等待服务端确认…"
	host_view.bridge.configure_equipment(selected_id,device.revision,device.enabled,device.opening,device.pump_reversed,host_view.yaw,host_view.pitch)
	_describe(records[selected_id])

func close() -> void:
	build_opened = false
	if is_instance_valid(build_panel): build_panel.hide()
	if is_instance_valid(host_view): host_view.bridge.clear_assembly()
	opened = false
	selected_id = 0
	pending_revision = -1
	pending_thermal.clear()
	pending_unit = null
	pending_unit_settings.clear()
	panel.hide()

func clear() -> void:
	close()
	for node in nodes.values(): node.queue_free()
	nodes.clear()
	meshes.clear()
	arrows.clear()
	records.clear()
	last_revision = -1
	preview.hide()
	preview_arrow.hide()
	placement.clear()
	route_state.clear()
	for node in route_nodes: node.queue_free()
	route_nodes.clear()
	route_start.hide()
	route_target.hide()
	route_revision = -1
	_route_visible = false
