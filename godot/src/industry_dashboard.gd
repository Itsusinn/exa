extends VBoxContainer
## A read-only projection of one bridge snapshot. No local flow inference.
const Palette = preload("res://src/interface_theme.gd")
const Kind = preload("res://src/industry_models.gd").Kind
const ORANGE := Color("eea065")
const COOL := Color("80bdeb")
const STATES := {"disconnected":"未连通","closed":"已隔离","flowing":"输送中","idle":"静止"}
var heading: Label
var status: Label
var schematic: Control
var primary: Label
var metrics: Label
var level: ProgressBar
var passages: Array[Label] = []
var ports: Label
var snapshot: Dictionary
var fraction := -1.0

func _label(parent: Container, colour: Color, pixels: int) -> Label:
	var label := Label.new()
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.add_theme_color_override("font_color",colour)
	label.add_theme_font_size_override("font_size",pixels)
	parent.add_child(label)
	return label

func _init() -> void:
	add_theme_constant_override("separation",8)
	heading = Label.new()
	heading.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	heading.theme_type_variation = Palette.HEADING
	add_child(heading)
	status = _label(self,Palette.ACCENT,16)
	var card := PanelContainer.new()
	card.add_theme_stylebox_override("panel",Palette.box(Palette.SURFACE,12))
	add_child(card)
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation",14)
	card.add_child(row)
	schematic = Control.new()
	schematic.custom_minimum_size = Vector2(128,126)
	schematic.mouse_filter = Control.MOUSE_FILTER_IGNORE
	schematic.draw.connect(_draw_device)
	row.add_child(schematic)
	var data := VBoxContainer.new()
	data.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	data.alignment = BoxContainer.ALIGNMENT_CENTER
	data.add_theme_constant_override("separation",7)
	row.add_child(data)
	primary = _label(data,Palette.ACCENT,Palette.EMPHASIS)
	primary.add_theme_font_override("font",Palette.display_font())
	level = ProgressBar.new()
	level.custom_minimum_size.y = 9
	level.show_percentage = false
	level.max_value = 1.0
	level.step = 0.0001
	level.add_theme_stylebox_override("background",Palette.box(Palette.INK,0))
	level.add_theme_stylebox_override("fill",Palette.box(COOL,0))
	data.add_child(level)
	metrics = _label(data,Palette.PAPER,16)
	for i in 2:
		passages.append(_label(data,Palette.PAPER,15))
	ports = _label(self,Palette.MUTED,15)

func _temp(value: Variant) -> String:
	return "未计算" if value == null else "%.2f K" % value

func _face(normal: Vector3i) -> String:
	if normal.x: return "−X" if normal.x < 0 else "+X"
	if normal.y: return "−Y" if normal.y < 0 else "+Y"
	return "−Z" if normal.z < 0 else "+Z"

func display(device: Dictionary, supported_pipe: bool) -> void:
	snapshot = device
	var kind: int = device.kind
	var reading: Dictionary = device.get("reading",{})
	var state: String = reading.get("status","等待运行读数")
	var paused := state.begins_with("暂停：")
	var valid: bool = STATES.has(state) and not device.planning
	var storage: bool = device.tank or kind == Kind.REBOILER
	heading.text = "%s   #%d" % [device.name,device.id]
	status.text = STATES.get(state,state)
	if device.planning:
		status.text = "规划设备 · 未运行 · 未绑定数值审计" + ("   " + state if paused else "")
	elif kind == Kind.PIPE_RACK:
		status.text = "结构件 · 不参与输送"
	elif device.process_unit:
		status.text = ("已允许运行" if device.unit_enabled else "运行许可关闭") + "   /   " + status.text
	status.add_theme_color_override("font_color",Palette.DANGER if paused else (Palette.GOOD if state == "flowing" and valid else Palette.ACCENT))
	primary.text = ""
	metrics.text = ""
	fraction = -1.0
	var ends := PackedStringArray()
	var roles := PackedStringArray()
	for port in device.ports:
		ends.append(_face(port.normal))
		if not port.role.is_empty():
			roles.append("%d  %s  %s" % [port.id,port.role,_face(port.normal)])
	ports.visible = not roles.is_empty()
	ports.text = "端口定义 · 不表示已接通\n" + "     /     ".join(roles)
	if storage:
		primary.text = "液量未计算"
		metrics.text = "设计容量  %.1f L" % (device.design_capacity_m3*1000.0)
		if valid and reading.capacity_m3 > 0 and reading.volume_m3 >= 0 and reading.volume_m3 <= reading.capacity_m3:
			var volume := absf(reading.volume_m3) # Normalize signed zero on empty tanks.
			fraction = volume/reading.capacity_m3
			primary.text = "液量  %.1f%%" % (fraction*100.0)
			metrics.text = "%.1f / %.1f L" % [volume*1000.0,reading.capacity_m3*1000.0]
	elif kind in [Kind.COLUMN,Kind.REFLUX_COLUMN]:
		var spec: Dictionary = device.column_design.spec
		primary.text = "%d 板   /   第 %d 板进料" % [spec.trays,spec.feed_tray]
		metrics.text = "塔径 %d m   高 %d m\n设计压力 %.1f kPa\n设计进料 %.3f mol/s" % [device.diameter,device.height,spec.pressure_pa/1000.0,spec.feed_mol_s]
	elif kind == Kind.PUMP:
		primary.text = "%s   /   设定方向 %s%s" % ["泵已开启" if device.enabled else "泵已关闭","−" if device.pump_reversed else "+",["X","Y","Z"][device.axis]]
	elif kind == Kind.VALVE:
		primary.text = "开度 %.0f%%   /   %s" % [device.opening*100.0," ↔ ".join(ends)]
		fraction = device.opening
	elif kind == Kind.PIPE:
		primary.text = "接头   " + " ↔ ".join(ends)
	elif kind == Kind.PIPE_RACK:
		primary.text = "正在承托管道" if supported_pipe else "管架空闲"
		metrics.text = "先拆管后拆架" if supported_pipe else "可承托一根水平管"
	elif kind == Kind.TEE:
		primary.text = "液体分流   /   姿态 %d" % (device.axis+1)
		metrics.text = "仅支持单入口、双出口"
	if valid and kind not in [Kind.HEAT_EXCHANGER,Kind.CONDENSER,Kind.PIPE_RACK,Kind.TEE]:
		if not metrics.text.is_empty(): metrics.text += "\n"
		var pressure := "未计算" if reading.pressure_pa == null else "%.2f kPa" % (reading.pressure_pa/1000.0)
		metrics.text += "%s  %+.3f L/s\n绝压  %s\n温度  %s" % [
			"净流入" if storage else "流量",reading.flow_m3_s*1000.0,pressure,_temp(reading.temperature_k)]
	level.visible = fraction >= 0
	_show_passages(kind,reading.get("thermal",{}) if valid else {},device.thermal_control)
	if level.visible: level.value = fraction
	metrics.visible = not metrics.text.is_empty()
	schematic.queue_redraw()

func _show_passages(kind: int, thermal: Dictionary, enabled: bool) -> void:
	for label in passages: label.visible = enabled
	if not enabled: return
	var available: bool = thermal.get("quality","unavailable") != "unavailable"
	var exchanger := kind == Kind.HEAT_EXCHANGER
	var boiler := kind == Kind.REBOILER
	var names := ["A 侧","B 侧"] if exchanger else ["工艺侧","热水" if boiler else "冷却水"]
	if not boiler: primary.text = "传入%s  " % names[0] + ("%+.3f kW" % (thermal.heat_w/1000.0) if available else "未计算")
	for i in 2:
		var label := passages[i]
		label.add_theme_color_override("font_color",_channel_colour(kind,i))
		label.text = names[i] + "   "
		if not available:
			label.text += "未计算"
		elif boiler and i == 0:
			label.text += "持液 %s   /   传热 %+.3f kW" % [_temp(thermal.outlet_temperature_k[0]),thermal.heat_w/1000.0]
		else:
			label.text += "%s → %s\n%+.3f L/s" % [_temp(thermal.inlet_temperature_k[i]),_temp(thermal.outlet_temperature_k[i]),thermal.flow_m3_s[i]*1000.0]

func _channel_colour(kind: int, index: int) -> Color:
	if index == 1: return ORANGE if kind == Kind.REBOILER else COOL
	return ORANGE if kind == Kind.HEAT_EXCHANGER else Palette.GOOD

func _draw_device() -> void:
	if snapshot.is_empty(): return
	var kind: int = snapshot.kind
	var g := schematic
	g.draw_set_transform(Vector2(0,(g.size.y-126)/2))
	var steel := Palette.MUTED
	var centre := Vector2(64,63)
	if snapshot.tank or kind == Kind.REBOILER or snapshot.planning:
		var tower: bool = snapshot.planning
		var half := 20 if tower else 36
		var shell := Rect2(64-half,9,2*half,108)
		g.draw_rect(shell,Palette.INK)
		if tower:
			var spec: Dictionary = snapshot.column_design.spec
			for tray in range(1,spec.trays+1):
				var y: float = 9.0+108.0*(tray+0.5)/snapshot.height
				g.draw_line(Vector2(45,y),Vector2(83,y),Palette.ACCENT if tray == spec.feed_tray else Palette.BORDER,2)
			for port in snapshot.ports:
				var y: float = 117.0-108.0*(port.position.y-snapshot.origin.y)/snapshot.height
				var sign_x := -1 if port.normal.x < 0 or port.normal.z < 0 else 1
				var tip := Vector2(64+sign_x*39,y)
				g.draw_line(Vector2(64+sign_x*20,y),tip,Palette.ACCENT,2)
				g.draw_string(Palette.technical_font(),tip+Vector2(3 if sign_x > 0 else -12,5),str(port.id),HORIZONTAL_ALIGNMENT_LEFT,-1,13,Palette.PAPER)
		elif fraction >= 0:
			g.draw_rect(Rect2(shell.position.x+3,114-102*fraction,shell.size.x-6,102*fraction),COOL)
			for tick in 9:
				g.draw_line(Vector2(31,22+10*tick),Vector2(41,22+10*tick),Palette.SURFACE,2)
		else:
			g.draw_string(Palette.display_font(),Vector2(57,70),"?",HORIZONTAL_ALIGNMENT_LEFT,-1,22,steel)
		g.draw_rect(shell,steel,false,2)
		if kind == Kind.REBOILER:
			g.draw_polyline(PackedVector2Array([Vector2(12,83),Vector2(81,83),Vector2(47,94),Vector2(116,94)]),ORANGE,4)
	elif kind in [Kind.HEAT_EXCHANGER,Kind.CONDENSER]:
		g.draw_rect(Rect2(19,20,90,86),Palette.INK)
		g.draw_rect(Rect2(19,20,90,86),steel,false,2)
		for i in 2:
			var y := 42+i*42
			var colour := _channel_colour(kind,i)
			g.draw_line(Vector2(6,y),Vector2(122,y),colour,6)
			g.draw_string(Palette.display_font(),Vector2(26,y-6),["A","B"][i] if kind == Kind.HEAT_EXCHANGER else ["工艺","水"][i],HORIZONTAL_ALIGNMENT_LEFT,-1,13,colour)
	elif kind == Kind.PIPE_RACK:
		g.draw_line(Vector2(13,49),Vector2(115,49),steel,9)
		for x in [30,98]: g.draw_line(Vector2(x,49),Vector2(x,111),steel,7)
	else:
		var elbow: bool = kind == Kind.PIPE and snapshot.ports.size() == 2 and snapshot.ports[0].normal != -snapshot.ports[1].normal
		g.draw_line(Vector2(9,63),centre if elbow else Vector2(119,63),steel,8)
		if elbow: g.draw_line(centre,Vector2(64,16),steel,8)
		if kind == Kind.TEE: g.draw_line(centre,Vector2(64,16),steel,8)
		if kind == Kind.PUMP:
			g.draw_circle(centre,30,Palette.INK)
			g.draw_circle(centre,30,steel,false,3)
			var direction := -1 if snapshot.pump_reversed else 1
			g.draw_colored_polygon(PackedVector2Array([centre+Vector2(20*direction,0),centre+Vector2(-13*direction,-17),centre+Vector2(-13*direction,17)]),Palette.ACCENT if snapshot.enabled else steel)
		if kind == Kind.VALVE:
			for x in [36,92]:
				g.draw_colored_polygon(PackedVector2Array([centre,Vector2(x,42),Vector2(x,84)]),Palette.ACCENT if snapshot.opening > 0 else steel)
			g.draw_line(centre,Vector2(64,25),steel,3)
			g.draw_line(Vector2(48,25),Vector2(80,25),steel,5)
