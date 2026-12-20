extends VBoxContainer
## A read-only projection of one bridge snapshot. No local flow inference.
const Palette = preload("res://src/interface_theme.gd")
const Kind = preload("res://src/industry_models.gd").Kind
const Instruments = preload("res://src/industry_instruments.gd")
const ORANGE := Color("eea065")
const COOL := Color("80bdeb")
const UTILITY_KINDS := [Kind.GENERATOR,Kind.CABLE,Kind.WATER_INTAKE,Kind.WATER_PURIFIER]
var header := VBoxContainer.new()
var heading: Label
var setting: Label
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
	add_theme_constant_override("separation",Palette.GAP)
	add_child(header)
	header.add_theme_constant_override("separation",2)
	var title := HBoxContainer.new()
	header.add_child(title)
	heading = _label(title,Palette.ACCENT,Palette.TITLE)
	heading.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var navigation := _label(title,Palette.MUTED,Palette.CAPTION)
	navigation.autowrap_mode = TextServer.AUTOWRAP_OFF
	navigation.text = "Tab 切换    PgUp / PgDn 翻页"
	navigation.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	heading.theme_type_variation = Palette.HEADING
	status = _label(header,Palette.PAPER,Palette.BODY)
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
	primary = _label(data,Palette.PAPER,Palette.TITLE)
	primary.add_theme_font_override("font",Palette.technical_font())
	primary.resized.connect(_fit_reading)
	level = ProgressBar.new()
	level.custom_minimum_size.y = 9
	level.show_percentage = false
	level.max_value = 1.0
	level.step = 0.0001
	level.add_theme_stylebox_override("background",Palette.box(Palette.INK,0))
	level.add_theme_stylebox_override("fill",Palette.box(Palette.GOOD,0))
	data.add_child(level)
	metrics = _label(data,Palette.PAPER,Palette.BODY)
	metrics.add_theme_constant_override("line_spacing",4)
	metrics.add_theme_font_override("font",Palette.technical_font())
	for i in 2:
		passages.append(_label(data,Palette.PAPER,Palette.BODY))
	setting = _label(data,Palette.ACCENT,Palette.BODY)
	ports = _label(self,Palette.MUTED,Palette.CAPTION)

func _temp(value: Variant) -> String:
	return "未计算" if value == null else "%.2f K" % value

func _face(normal: Vector3i) -> String:
	if normal.x: return "−X" if normal.x < 0 else "+X"
	if normal.y: return "−Y" if normal.y < 0 else "+Y"
	return "−Z" if normal.z < 0 else "+Z"

# Keep the instrument face, expanded inventory and the fallback panel on
# one validity policy. A sample with no heat transfer may still have one live side.
static func live_reading(device: Dictionary) -> Dictionary:
	# Utility samples only report status. Zeroes in the hydraulic fields are placeholders.
	if device.kind in UTILITY_KINDS: return {}
	var sample: Dictionary = device.get("reading",{})
	if device.planning or device.kind == Kind.PIPE_RACK or Instruments.sample_state(sample.get("status","")) != Instruments.Sample.LIVE:
		return {}
	return sample

# Both callers validate the live sample with Instruments.liquid_ratio first.
static func liquid_text(kind: int, reading: Dictionary) -> String:
	var litres := absf(reading.volume_m3)*1000.0
	var amount := Instruments.tank_amount(litres) if kind == Kind.TANK else "%.1f" % litres
	return "%s / %.1f L" % [amount,reading.capacity_m3*1000.0]

static func heat_reading(reading: Dictionary) -> Dictionary:
	var heat: Dictionary = reading.get("thermal",{})
	return heat if heat.get("quality") in ["available","no_flow"] else {}

static func status_text(kind: int, state: String) -> String:
	if kind in UTILITY_KINDS:
		if state: return state
		return "电力线路" if kind == Kind.CABLE else "暂无运行读数"
	# Signed passage rates can cancel out in the aggregate device status.
	if state in ["idle","flowing"] and kind in [Kind.HEAT_EXCHANGER,Kind.CONDENSER]:
		return "双流道独立计量"
	return Instruments.STATUS_LABELS.get(state,state if state else "等待运行读数")

static func utility_setting(device: Dictionary) -> String:
	if device.kind == Kind.CABLE: return ""
	return "开关  " + ("开启" if device.enabled else "关闭")

static func utility_summary(device: Dictionary) -> String:
	var stock: Dictionary = device.get("utility",{})
	match device.kind:
		Kind.GENERATOR:
			var mj: int = stock.get("fuel_mj",-1)
			if mj < 0: return "燃料余量  未知"
			if mj == 0: return "燃料余量  0 J"
			if mj < 1000: return "燃料余量  %d mJ" % mj
			if mj < 1_000_000: return "燃料余量  %s J" % String.num(mj/1000.0,3).trim_suffix(".0")
			return "燃料余量  %s kJ" % String.num(mj/1_000_000.0,3).trim_suffix(".0")
		Kind.WATER_PURIFIER:
			var count: int = stock.get("drinking_water",-1)
			return "饮用水  可取 %d 份" % count if count >= 0 else "饮用水  份数未知"
		Kind.WATER_INTAKE:
			return "原水采集"
		Kind.CABLE:
			return "传输电力"
	return ""

func display(device: Dictionary, supported_pipe: bool) -> void:
	snapshot = device
	var kind: int = device.kind
	var reading := live_reading(device)
	var thermal := heat_reading(reading)
	var state: String = device.get("reading",{}).get("status","")
	var paused := Instruments.sample_state(state) == Instruments.Sample.PAUSED
	var storage: bool = device.tank or kind == Kind.REBOILER
	var tag: String = Instruments.TAGS.get(kind,"").get_slice(" ",0)
	heading.text = "%s  #%d" % [(tag + "  " if tag else "") + device.name,device.id]
	status.text = status_text(kind,state)
	var colour := Palette.GOOD if state == "flowing" and not reading.is_empty() else Palette.MUTED
	if device.planning:
		status.text = "规划塔 · 未运行 · 工艺未经验证" + ("   " + state if paused else "")
	elif kind == Kind.PIPE_RACK:
		status.text = "结构件 · 不参与输送"
	elif device.process_unit:
		status.text = ("单元已启用" if device.unit_enabled else "单元已停用") + "   /   " + status.text
	if device.thermal_control and not reading.is_empty():
		if thermal.is_empty():
			status.text += "   /   无热过程读数"
			colour = Palette.ACCENT
		elif thermal.control_state == "limited":
			status.text += "   /   热控受限，未达目标"
			colour = Palette.DANGER
		elif thermal.quality == "no_flow":
			status.text += "   /   换热流量不足"
			colour = Palette.ACCENT
		elif thermal.control_state == "regulating":
			status.text += "   /   温度调节中"
	status.add_theme_color_override("font_color",Palette.DANGER if paused else colour)
	primary.text = ""
	setting.text = ""
	var values := PackedStringArray()
	fraction = -1.0
	var ends := PackedStringArray()
	var roles := PackedStringArray()
	for port in device.ports:
		ends.append(_face(port.normal))
		if not port.role.is_empty():
			roles.append("%d  %s  %s" % [port.id,port.role,_face(port.normal)])
	ports.visible = not roles.is_empty()
	ports.text = "端口定义 · 不表示已接通\n" + "     /     ".join(roles)
	var flow := Instruments.flow_text(reading.get("flow_m3_s"),"未测")
	if kind in UTILITY_KINDS:
		primary.text = utility_summary(device)
		setting.text = utility_setting(device)
	elif storage:
		fraction = Instruments.liquid_ratio(reading)
		primary.text = "液量  未测"
		if fraction >= 0:
			primary.text = "液量  " + Instruments.liquid_percent(kind,fraction)
			values.append(liquid_text(kind,reading))
		else:
			values.append("设计容量  %.1f L" % (device.design_capacity_m3*1000.0))
		if not reading.is_empty(): values.append("净流入  " + flow)
	elif device.planning:
		var spec: Dictionary = device.column_design.spec
		primary.text = "%d 板   /   第 %d 板进料" % [spec.trays,spec.feed_tray]
		values.append("塔径 %d m   高 %d m\n设计压力 %.1f kPa\n设计进料 %.3f mol/s" % [device.diameter,device.height,spec.pressure_pa/1000.0,spec.feed_mol_s])
	elif kind in [Kind.PUMP,Kind.VALVE,Kind.PIPE]:
		primary.text = "实测流量  " + flow
		if kind == Kind.PUMP:
			setting.text = "设定   %s    泵向 %s%s" % ["开启" if device.enabled else "停机","−" if device.pump_reversed else "+",["X","Y","Z"][device.axis]]
		elif kind == Kind.VALVE:
			setting.text = "设定开度  %.1f%%" % (device.opening*100.0)
		else:
			setting.text = "接头   " + " ↔ ".join(ends)
	elif kind == Kind.PIPE_RACK:
		primary.text = "正在承托管道" if supported_pipe else "管架空闲"
		values.append("先拆管后拆架" if supported_pipe else "可承托一根水平管")
	elif kind == Kind.TEE:
		primary.text = "液体分流   /   姿态 %d" % (device.axis+1)
		values.append("仅支持单入口、双出口")
	if storage or kind in [Kind.PUMP,Kind.VALVE,Kind.PIPE]:
		if reading.get("pressure_pa") != null: values.append("绝压    %.2f kPa" % (reading.pressure_pa/1000.0))
		if reading.get("temperature_k") != null: values.append("温度    " + _temp(reading.temperature_k))
	level.visible = fraction >= 0
	level.value = maxf(fraction,0.0)
	metrics.text = "\n".join(values)
	metrics.visible = not values.is_empty()
	setting.visible = not setting.text.is_empty()
	_show_passages(kind,thermal,device.thermal_control)
	_fit_reading()
	schematic.queue_redraw()

func _fit_reading() -> void:
	# Preserve the sign, precision and unit. Only step down for wide readings.
	if primary.size.x <= 0: return
	var font := Palette.technical_font()
	var pixels := Palette.TITLE
	while pixels > Palette.BODY and font.get_string_size(primary.text,HORIZONTAL_ALIGNMENT_LEFT,-1,pixels).x > primary.size.x:
		pixels -= 4
	if primary.get_theme_font_size("font_size") != pixels:
		primary.add_theme_font_size_override("font_size",pixels)

func _show_passages(kind: int, thermal: Dictionary, enabled: bool) -> void:
	for label in passages:
		label.visible = enabled and not thermal.is_empty()
		label.text = ""
	if not enabled: return
	var boiler := kind == Kind.REBOILER
	var names := ["A 侧","B 侧"] if kind == Kind.HEAT_EXCHANGER else ["工艺侧","热水" if boiler else "冷却水"]
	if not boiler:
		primary.text = "传入%s  " % names[0] + ("未测" if thermal.is_empty() else "%+.3f kW" % (thermal.heat_w/1000.0))
	if thermal.is_empty(): return
	for i in 2:
		var label := passages[i]
		label.add_theme_color_override("font_color",_channel_colour(kind,i))
		if boiler and i == 0:
			label.text = "传入持液   %+.3f kW" % (thermal.heat_w/1000.0)
		else:
			label.text = "%s   %s    %s → %s" % [names[i],Instruments.flow_text(thermal.flow_m3_s[i],"未测"),
				_temp(thermal.inlet_temperature_k[i]),_temp(thermal.outlet_temperature_k[i])]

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
	if kind in UTILITY_KINDS:
		_draw_utility(kind)
	elif snapshot.tank or kind == Kind.REBOILER or snapshot.planning:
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
			g.draw_rect(Rect2(shell.position.x+3,114-102*fraction,shell.size.x-6,102*fraction),Palette.GOOD)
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
			var stem: float = 45.0 - 30.0 * snapshot.opening
			g.draw_line(centre,Vector2(64,stem),steel,3)
			g.draw_line(Vector2(48,stem),Vector2(80,stem),Palette.ACCENT,5)
			for tick in 5:
				var y := 45.0 - 7.5 * tick
				g.draw_line(Vector2(92,y),Vector2(99,y),steel,1)
			g.draw_line(Vector2(84,stem),Vector2(91,stem),Palette.ACCENT,3)

# Static symbols only. Colour identifies the medium, never an inferred operating state.
func _draw_utility(kind: int) -> void:
	var g := schematic
	var steel := Palette.MUTED
	match kind:
		Kind.GENERATOR:
			g.draw_rect(Rect2(15,32,98,65),Palette.INK)
			g.draw_rect(Rect2(15,32,98,65),steel,false,3,true)
			g.draw_rect(Rect2(27,19,25,13),steel)
			g.draw_line(Vector2(9,103),Vector2(119,103),steel,5)
			for y in [47,58,69,80]:
				g.draw_line(Vector2(27,y),Vector2(48,y),steel,4)
			g.draw_colored_polygon(PackedVector2Array([
				Vector2(83,40),Vector2(61,68),Vector2(77,68),
				Vector2(70,90),Vector2(99,57),Vector2(82,57)
			]),Palette.ACCENT)
		Kind.CABLE:
			var hub := Vector2(58,58)
			for radius in [19,30,41]:
				g.draw_arc(hub,radius,0,TAU,64,steel,8,true)
			g.draw_line(Vector2(58,99),Vector2(104,99),steel,8)
			g.draw_line(Vector2(104,99),Vector2(119,99),ORANGE,5)
			for y in [12,72]:
				g.draw_rect(Rect2(51,y,14,32),Palette.ACCENT)
		Kind.WATER_INTAKE:
			for y in [88,102]:
				var wave := PackedVector2Array()
				for x in range(10,119,3):
					wave.append(Vector2(x,y+4*sin((x-10)*PI/18)))
				g.draw_polyline(wave,COOL,4,true)
			g.draw_line(Vector2(64,77),Vector2(64,25),steel,8)
			g.draw_polyline(PackedVector2Array([
				Vector2(40,46),Vector2(64,22),Vector2(88,46)
			]),COOL,7,true)
		Kind.WATER_PURIFIER:
			g.draw_rect(Rect2(30,17,68,47),Palette.INK)
			g.draw_rect(Rect2(30,17,68,47),steel,false,3)
			for y in [29,40,51]:
				g.draw_line(Vector2(40,y),Vector2(88,y),steel,4)
			g.draw_colored_polygon(PackedVector2Array([
				Vector2(64,72),Vector2(51,94),Vector2(77,94)
			]),COOL)
			g.draw_circle(Vector2(64,98),13.5,COOL)
