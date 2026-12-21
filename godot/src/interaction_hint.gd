extends VBoxContainer
## Passive, centred readout. The bridge remains the only source of validity.
const Palette = preload("res://src/interface_theme.gd")
const Kind = preload("res://src/industry_models.gd").Kind
const MAX_WIDTH := 720
# Keep the two-line wiring summary below the ghost on the smallest canvas.
const POWER_WIDTH := 480
const ROUTE_ERRORS := {
	"pipe anchor is no longer loaded":"接口所在区块尚未加载",
	"pipe anchor revision changed":"接口已变化，请重新选取",
	"pipe anchor has no such port":"接口不存在",
	"pipe anchor is already connected":"接口已连接",
	"no loaded pipe anchor in sight":"视线内没有已加载的接口",
	"aim at an equipment port or an open pipe end":"请瞄准设备接口或开放管端",
	"no visible free port within reach":"附近没有可见的空闲接口",
	"pipe anchor faces outside build bounds":"接口朝向世界边界外",
	"choose ports on two different devices":"请选择另一台设备上的接口",
	"pipe route exceeds 32 new cells":"线路超过 32 段",
	"pipe route endpoint is blocked or unknown":"端点被占用或尚未加载",
	"no pipe route through known free cells":"已加载区域内没有可用路线",
	"pipe route is blocked, unknown, or crosses a rack vertically":"管路受阻、尚未加载或竖穿管架",
	"pipe route search reached its 8192 expansion limit":"已达搜索上限，请缩短路线",
}
var target: Label
var actions: Label
var detail: Label
var error: Label
var water: Label
var power: Label
var invalid := false
var _widths := {}
var _width := 0.0
var _plate := Palette.caption_plate()

func _init() -> void:
	mouse_filter = MOUSE_FILTER_IGNORE
	add_theme_constant_override("separation", 2)
	target = _line(Palette.EMPHASIS, Palette.PAPER)
	target.add_theme_font_override("font", Palette.display_font())
	actions = _line(Palette.BODY, Palette.ACCENT)
	detail = _line(Palette.BODY, Palette.MUTED)
	error = _line(Palette.BODY, Palette.DANGER)
	error.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	error.max_lines_visible = 2
	water = _line(Palette.BODY, Palette.PAPER)
	power = _line(Palette.BODY, Palette.MUTED)
	power.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	power.max_lines_visible = 2
	set_utility({})
	hide()

func _line(pixels: int, color: Color) -> Label:
	var line := Label.new()
	line.mouse_filter = MOUSE_FILTER_IGNORE
	line.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	line.clip_text = true
	line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	line.add_theme_font_size_override("font_size", pixels)
	line.add_theme_color_override("font_color", color)
	add_child(line)
	return line

func set_utility(hints: Dictionary) -> void:
	# Keep the bridge's near-field caveat and summary first. Only the trailing
	# examples may be elided. These observations never decide validity.
	_show_line(water, hints.get("water", ""))
	_show_line(power, hints.get("power", ""))

func present(hud: CanvasLayer, state: Dictionary, viewport: Vector2) -> void:
	invalid = false
	var keys := PackedStringArray()
	var facts := PackedStringArray()
	var errors := PackedStringArray()
	var title := ""
	if hud.pipe_route.get("active", false):
		title = _route(hud.pipe_route, keys, facts, errors)
	elif state.get("frontier",{}).get("driving",false):
		title = "驾驶中"
		keys.append("W / S 前进或倒车    A / D 转向    V 停稳后下车")
	elif not state.get("frontier_hint","").is_empty():
		title = state.frontier_hint
		keys.append("V 检查车辆" if title == "车辆" else "V 与居民交谈")
	else:
		var device: Dictionary = hud.equipment_target
		var build: Dictionary = hud.equipment_placement
		if not build.is_empty():
			title = _build(build, keys, facts, errors)
		if not device.is_empty():
			title = device.name if title.is_empty() else title + "  ·  目标 " + device.name
			keys.insert(0 if build.is_empty() or invalid else 1, "E 查看")
			if hud.supporting_pipe: facts.append("先拆管后拆架")
			elif device.get("empty", false): keys.append("左键拆除")
			else: facts.append("含物料，无法拆除")
		elif not hud.container_target.is_empty():
			if title.is_empty(): title = hud.block_target.get("name", "箱子")
			keys.insert(0 if build.is_empty() or invalid else 1, "E 打开" + str(hud.block_target.get("name", "箱子")))
		elif title.is_empty():
			title = hud.block_target.get("name", "")
		if build.is_empty() and not state.demo:
			var held: Dictionary = state.inventory_slots[state.selected_slot]
			match held.get("item_id", ""):
				"exa:column", "exa:reflux_column":
					keys.append("B 塔体规格")
					keys.append("J 设计")
				"exa:tank", "exa:vessel": keys.append("B 储罐规格")
				"exa:pipe": keys.append("P 两点铺管")
			if title.is_empty() and not keys.is_empty(): title = held.get("name", "")
	if state.get("life_generation",0) > 0 and not state.get("frontier",{}).get("driving",false):
		var verb: String = state.inventory_slots[state.selected_slot].get("use_verb","")
		if not verb.is_empty(): keys.append("U " + verb)
		if state.get("near_spawn",false) and state.claim_in == 0: keys.append("K 领食水与绷带")
		var action: String = state.get("gather_hint","")
		if not action.is_empty():
			# Building rays pass through water. Label the closer drinking surface.
			if action == "饮水" and state.get("frontier_hint","").is_empty() and hud.container_target.is_empty() and hud.equipment_target.is_empty() and hud.equipment_placement.is_empty():
				title = "水面"
			if action == "采野果" and state.forage_in > 0:
				facts.append("采果还需 %d 秒" % state.forage_in)
			else: keys.append("H " + action)
		if not state.get("use_feedback","").is_empty(): facts.append(state.use_feedback)
	for bag in state.get("remains", []):
		if bag.reachable:
			keys.insert(0, "G 拾取遗物包")
			facts.append("遗物 %d 格" % bag.stacks)
			if title.is_empty(): title = "公共遗物包"
			break
	if not state.container_error.is_empty():
		var reason: String = ROUTE_ERRORS.get(state.container_error, state.container_error)
		if not errors.has(reason): errors.append(reason)
	_show_line(target, title)
	_show_line(actions, "     ".join(keys))
	_show_line(detail, "   ·   ".join(facts))
	_show_line(error, "   ·   ".join(errors))
	visible = target.visible or actions.visible or detail.visible or error.visible
	if not visible: return
	# Keep the plate tight to the copy and away from the glove on the lower right.
	size = Vector2(_width, get_combined_minimum_size().y)
	position = Vector2(roundf((viewport.x - size.x) * 0.5), viewport.y * 0.5 + 36)
	var bounds := get_rect().grow_individual(12,5,12,5)
	if _width > viewport.x * 0.48 or bounds.end.y + Palette.GAP > hud.hotbar.position.y or bounds.intersects(hud.vitals.get_rect()):
		position.y = viewport.y * 0.5 - 36 - size.y

func _draw() -> void:
	draw_style_box(_plate,Rect2(Vector2.ZERO,size).grow_individual(12,5,12,5))

func _show_line(line: Label, value: String) -> void:
	if line.text != value:
		line.text = value
		var measured := ceilf(line.get_theme_font("font").get_string_size(
			value,HORIZONTAL_ALIGNMENT_LEFT,-1,line.get_theme_font_size("font_size")).x)
		_widths[line] = minf(measured, POWER_WIDTH) if line == power else measured
		_width = minf(MAX_WIDTH, _widths.values().max() + 4)
		# Clipped wrapping labels can report a one-pixel minimum to the VBox.
		# Reserve the actual rows before positioning the plate around the sight.
		if line.max_lines_visible == 2:
			var height := line.get_line_height()
			var limit := POWER_WIDTH if line == power else MAX_WIDTH
			if measured > limit or value.contains("\n"):
				height = 2 * height + line.get_theme_constant("line_spacing")
			line.custom_minimum_size.y = height
	line.visible = not value.is_empty()

func _build(build: Dictionary, keys: PackedStringArray, facts: PackedStringArray, errors: PackedStringArray) -> String:
	invalid = not build.valid
	if invalid: errors.append(build.reason)
	else: keys.append("右键建造")
	if build.tank or build.kind in [Kind.COLUMN, Kind.REFLUX_COLUMN]:
		keys.append("B 规格")
		if not build.tank: keys.append("J 设计")
		facts.append("Ø%d × %d m" % [build.diameter, build.height])
		if build.tank: facts.append("%.0f L" % (build.design_capacity_m3 * 1000))
	if build.axis_count > 1:
		keys.append("R 旋转")
		facts.append("%s 轴" % ["X","Y","Z"][build.axis] if build.axis_count == 3 else "朝向 %d/%d" % [build.axis + 1, build.axis_count])
	if build.kind == Kind.PIPE: keys.append("P 两点铺管")
	facts.append("消耗 1 件")
	return "%s  ·  %s" % [build.name, "无法建造" if invalid else "可建造"]

func _route(route: Dictionary, keys: PackedStringArray, facts: PackedStringArray, errors: PackedStringArray) -> String:
	var started: bool = not route.get("start", {}).is_empty()
	var aimed: bool = not route.get("target", {}).is_empty()
	var title := "铺管  ·  选择终点" if started else "铺管  ·  选择起点"
	if route.get("pending", false):
		title = "铺管  ·  等待服务端确认" if started else "铺管  ·  等待确认起点"
	elif not started:
		if aimed: keys.append("右键选定起点")
		else: facts.append("瞄准空闲接口")
	elif route.valid:
		title = "铺管  ·  可铺设 %d 段" % route.length
		keys.append("右键提交")
	else:
		invalid = true
		if aimed: title = "铺管  ·  无法铺设"
		var message: String = route.message
		if route.get("length", 0) > 0: message = "管道不足"
		errors.append(ROUTE_ERRORS.get(message, message))
	keys.append("Esc / P 取消草稿")
	if route.get("length", 0) > 0:
		facts.append("%d 弯头" % route.elbows)
		facts.append("需管道 %d 件" % route.materials)
	facts.append("持有 %d 件" % route.get("held", 0))
	return title
