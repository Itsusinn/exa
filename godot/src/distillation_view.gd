extends CanvasLayer
## Presentation only. Rust owns submitted specifications, calculations and audit results.
const Palette = preload("res://src/interface_theme.gd")
const Profile = preload("res://src/distillation_profile.gd")
signal close_requested
var opened := false
var host_view: Node3D
var panel: Panel
var scroll: ScrollContainer
var workspace: BoxContainer
var inputs: BoxContainer
var report: BoxContainer
var fields: Dictionary = {}
var profile: Profile
var profile_title: Label
var reading: Label
var status: Label
var result_note: Label
var summary: Label
var metrics: VBoxContainer
var values: Array[Label] = []
var specification: Label
var audits: Label
var stages: Tree
var calculate: Button
var cancel: Button
var close_button: Button
var details_button: Button
var draft_loaded := false
var report_key := ""
var result_spec: Dictionary = {}
var last_size := Vector2.ZERO
var design_notice: Label

func _label(parent: Control, caption: String, role := &"", wrap := false) -> Label:
	var label := Label.new()
	label.theme_type_variation = role
	label.text = caption
	if wrap: label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	parent.add_child(label)
	return label

func _button(parent: Control, caption: String, action: Callable, role := &"") -> Button:
	var button := Button.new()
	button.text = caption
	button.theme_type_variation = role
	button.pressed.connect(action)
	parent.add_child(button)
	return button

func _ready() -> void:
	layer = 6
	panel = Panel.new()
	panel.theme = Palette.create()
	panel.add_theme_stylebox_override("panel",panel.theme.get_stylebox("panel","PanelContainer"))
	add_child(panel)
	var frame := VBoxContainer.new()
	panel.add_child(frame)
	frame.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT,Control.PRESET_MODE_MINSIZE,16)
	var header := HBoxContainer.new()
	frame.add_child(header)
	_label(header,"二元蒸馏设计器",Palette.HEADING)
	var model := _label(header,"正丁烷 / 正戊烷   ·   恒压稳态   ·   规划塔不运行",Palette.NOTE,true)
	model.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	result_note = _label(header,"")
	result_note.add_theme_font_override("font",Palette.display_font())
	scroll = ScrollContainer.new()
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.follow_focus = true
	frame.add_child(scroll)
	var content := VBoxContainer.new()
	content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	content.add_theme_constant_override("separation",12)
	scroll.add_child(content)
	workspace = BoxContainer.new()
	workspace.add_theme_constant_override("separation",16)
	content.add_child(workspace)
	_build_inputs()
	_build_report()
	_build_table(content)
	var footer := HBoxContainer.new()
	frame.add_child(footer)
	calculate = _button(footer,"计算设计",_calculate,Palette.PRIMARY)
	calculate.custom_minimum_size.x = 146
	cancel = _button(footer,"取消计算",_cancel)
	_button(footer,"编辑参数",func(): scroll.scroll_vertical = 0,Palette.QUIET)
	_button(footer,"工艺示意",_show_report,Palette.QUIET)
	details_button = _button(footer,"逐级数据与复核",func(): scroll.scroll_vertical = int(scroll.get_v_scroll_bar().max_value))
	var shortcuts := _label(footer,"F6 切换    PgUp / PgDn 翻页",Palette.NOTE)
	shortcuts.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	shortcuts.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	close_button = _button(footer,"返回游戏 · Esc",func(): close_requested.emit(),Palette.QUIET)
	panel.hide()

func _build_inputs() -> void:
	var editor := VBoxContainer.new()
	workspace.add_child(editor)
	inputs = BoxContainer.new()
	inputs.add_theme_constant_override("separation",10)
	editor.add_child(inputs)
	var column := _group("塔体与操作")
	_number(column,"trays","理想板数",2,12,1)
	_number(column,"feed_tray","进料板",1,12,1)
	_number(column,"pressure_pa","压力 (kPa)",100,2000,1)
	var feed := _group("单股进料")
	_number(feed,"feed_mol_s","流量 (mol/s)",0.001,1000,0.001)
	_number(feed,"butane_fraction","丁烷摩尔分率",0.01,0.99,0.01)
	_number(feed,"feed_temperature_k","温度 (K)",293.15,400,0.05)
	var split := _group("分离与建造")
	_number(split,"reflux_ratio","回流比",0.05,20,0.05)
	_number(split,"distillate_fraction","馏出 / 进料",0.01,0.99,0.01)
	_number(split,"diameter","建造塔径 (m)",2,6,1)
	fields.trays.value_changed.connect(func(value): fields.feed_tray.max_value = value)
	var buttons := HBoxContainer.new()
	editor.add_child(buttons)
	_button(buttons,"保存设计",_save_design)
	_button(buttons,"导入设计",_load_design)
	_button(buttons,"用于建造",_use_design)
	_label(editor,"塔径仅影响外形。两种塔共用设计，保存与建造无需计算成功。",Palette.NOTE,true)
	design_notice = _label(editor,"",Palette.NOTE,true)
	design_notice.add_theme_stylebox_override("normal",Palette.box(Palette.SURFACE,6))
	design_notice.hide()
	design_notice.add_theme_color_override("font_color",Palette.ACCENT)

func _group(title: String) -> GridContainer:
	var group := VBoxContainer.new()
	group.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	inputs.add_child(group)
	_label(group,title).add_theme_color_override("font_color",Palette.ACCENT)
	var grid := GridContainer.new()
	grid.columns = 2
	grid.add_theme_constant_override("h_separation",12)
	grid.add_theme_constant_override("v_separation",4)
	group.add_child(grid)
	return grid

func _number(grid: GridContainer, field: String, caption: String, minimum: float, maximum: float, step: float) -> void:
	_label(grid,caption).custom_minimum_size.x = 112
	var number := SpinBox.new()
	number.min_value = minimum
	number.max_value = maximum
	number.step = step
	number.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	number.custom_minimum_size.x = 145
	number.value_changed.connect(func(_value): _describe_draft())
	grid.add_child(number)
	fields[field] = number

func _build_report() -> void:
	report = BoxContainer.new()
	report.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	report.add_theme_constant_override("separation",16)
	workspace.add_child(report)
	var drawing := VBoxContainer.new()
	drawing.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	report.add_child(drawing)
	profile_title = _label(drawing,"")
	profile = Profile.new()
	drawing.add_child(profile)
	profile.picked.connect(_select_stage)
	reading = _label(drawing,"",Palette.NOTE,true)
	reading.add_theme_font_override("font",Palette.technical_font())
	reading.add_theme_color_override("font_color",Palette.PAPER)
	var results := VBoxContainer.new()
	results.custom_minimum_size.x = 288
	report.add_child(results)
	_label(results,"稳态设计结果").add_theme_color_override("font_color",Palette.ACCENT)
	status = _label(results,"",&"",true)
	metrics = VBoxContainer.new()
	results.add_child(metrics)
	for title in ["馏出液  ·  正丁烷摩尔纯度","塔底液  ·  正戊烷摩尔纯度","冷凝器  ·  移出热量","再沸器  ·  加入热量"]:
		_label(metrics,title,Palette.NOTE)
		var value := _label(metrics,"",Palette.VALUE)
		value.add_theme_color_override("font_color",Palette.GOOD if values.size() in [0,2] else Palette.ACCENT)
		values.append(value)
	summary = _label(metrics,"",Palette.NOTE,true)
	specification = _label(metrics,"",Palette.NOTE,true)
	_label(results,"仅计算理想级稳态，不取用世界物料。建造只检查结构，含塔管组仍暂停。",Palette.NOTE,true)

func _build_table(content: VBoxContainer) -> void:
	stages = Tree.new()
	stages.columns = 6
	stages.hide_root = true
	stages.select_mode = Tree.SELECT_ROW
	stages.column_titles_visible = true
	stages.custom_minimum_size.y = 220
	stages.add_theme_font_override("font",Palette.technical_font())
	stages.add_theme_stylebox_override("panel",Palette.box(Palette.SURFACE,4))
	for state in ["selected","selected_focus"]:
		stages.add_theme_stylebox_override(state,Palette.box(Palette.HOVER,2))
	for i in range(6):
		stages.set_column_title(i,["级","温度 K","液相丁烷 x","气相丁烷 y","液流 mol/s","汽流 mol/s"][i])
		stages.set_column_expand(i,true)
		stages.set_column_custom_minimum_width(i,70 if i == 0 else 120)
	stages.item_selected.connect(_read_stage)
	content.add_child(stages)
	audits = _label(content,"",Palette.NOTE,true)

func _select_stage(index: int) -> void:
	stages.get_root().get_child(index).select(0)
	stages.ensure_cursor_is_visible()
	_read_stage()

func _read_stage() -> void:
	var row := stages.get_selected()
	if row == null: return
	profile.highlight(row.get_index())
	var title := "再沸器" if profile.selected == profile.trays else "第 %s 板" % row.get_text(0)
	reading.text = "%s   ·   %s K    液相 x %s    气相 y %s\n液流 %s mol/s    汽流 %s mol/s" % [
		title,row.get_text(1),row.get_text(2),row.get_text(3),row.get_text(4),row.get_text(5)]

func _show_report() -> void:
	if not opened: return
	scroll.scroll_vertical = int(report.position.y + workspace.position.y)

func show_design(host: Node3D) -> bool:
	if not host.bridge.open_distillation(): return false
	host_view = host
	if not draft_loaded:
		var defaults: Dictionary = host.bridge.distillation_defaults()
		for name in fields:
			if name == "diameter": continue
			fields[name].value = defaults[name] / 1000.0 if name == "pressure_pa" else defaults[name]
		draft_loaded = true
		design_notice.text = ""
		design_notice.hide()
	opened = true
	report_key = ""
	result_spec.clear()
	scroll.scroll_vertical = 0
	panel.show()
	update_view(host)
	return true

func draft() -> Dictionary:
	return {"trays":int(fields.trays.value),"feed_tray":int(fields.feed_tray.value),
		"feed_mol_s":fields.feed_mol_s.value,"butane_fraction":fields.butane_fraction.value,
		"feed_temperature_k":fields.feed_temperature_k.value,"pressure_pa":fields.pressure_pa.value*1000.0,
		"reflux_ratio":fields.reflux_ratio.value,"distillate_fraction":fields.distillate_fraction.value}

func _calculate() -> void:
	if not opened: return
	host_view.bridge.calculate_distillation(draft())
	update_view(host_view)
	_queue_report()

func _queue_report() -> void:
	# Allow the chart, table and scrollbar to negotiate the new scroll range.
	if not workspace.sort_children.is_connected(_show_report):
		workspace.sort_children.connect(_show_report,CONNECT_ONE_SHOT | CONNECT_DEFERRED)
		workspace.queue_sort()

func _cancel() -> void:
	if not opened: return
	host_view.bridge.cancel_distillation()
	update_view(host_view)

func _describe_draft() -> void:
	if not opened: return
	var spec := draft()
	if result_spec.is_empty():
		profile.show_profile(spec.trays,spec.feed_tray,[])
		profile_title.text = "草稿示意   ·   自上而下 %d 板   ·   第 %d 板进料" % [spec.trays,spec.feed_tray]
		return
	var changed := false
	for name in result_spec:
		# A single 0.001 mol/s step at 1000 mol/s is smaller than is_equal_approx's tolerance.
		if absf(float(spec[name])-float(result_spec[name])) > 1e-8:
			changed = true
			break
	result_note.text = "参数已修改  ·  显示上次结果" if changed else "结果匹配当前参数"
	result_note.add_theme_color_override("font_color",Palette.DANGER if changed else Palette.GOOD)
	profile_title.text = ("上次结果" if changed else "稳态结果")+"   ·   点击塔板或曲线查看读数，↑ ↓ 切换"

func update_view(host: Node3D) -> void:
	if not opened: return
	if not host.state.get("ready",false) or host.state.get("hp",0) <= 0 or host.state.get("demo",false):
		close_requested.emit()
		return
	var viewport_size := host.get_viewport().get_visible_rect().size
	if viewport_size != last_size:
		last_size = viewport_size
		var size := Vector2(minf(1240,viewport_size.x-32),minf(760,viewport_size.y-60))
		panel.position = (viewport_size-size)/2+Vector2(0,14)
		panel.size = size
		workspace.vertical = size.x < 1120
		inputs.vertical = not workspace.vertical or size.x < 925
		report.vertical = size.x < 820
	var reply: Dictionary = host.bridge.distillation_state()
	calculate.disabled = reply.get("pending",false)
	cancel.disabled = not calculate.disabled
	var key := "%s:%s:%s:%s" % [reply.get("request_id",0),reply.get("status",""),calculate.disabled,reply.get("local_message","")]
	if key == report_key: return
	report_key = key
	var names := {"running":"计算中…","completed":"计算完成","cancelled":"请求已取消","rejected":"请求未执行","failed":"未得到有效设计"}
	var state: String = reply.get("status","")
	var heading: String = names.get(state,"正在提交…" if calculate.disabled else "暂无结果")
	var message: String = reply.get("message","")
	status.text = _failure_message(message) if state == "failed" else message
	if state == "completed":
		status.text = message.replace("计算完成，","")
	if status.text.is_empty(): status.text = heading
	var local: String = reply.get("local_message","")
	if not local.is_empty():
		status.text = local
		heading = local if local.length() <= 12 else "请查看请求提示"
	var problem := state in ["failed","rejected"] or not local.is_empty()
	var tone := Palette.DANGER if problem else Palette.MUTED
	status.add_theme_color_override("font_color",tone)
	result_note.add_theme_color_override("font_color",tone)
	result_note.text = heading
	# The pending chart can hit the end of the scroll range before its title
	# reaches the top. Keep that anchor when the two-line reading arrives.
	var follow_report := workspace.vertical and not metrics.visible and reply.has("result") and scroll.scroll_vertical > 0 and is_equal_approx(
		float(scroll.scroll_vertical),scroll.get_v_scroll_bar().max_value - scroll.get_v_scroll_bar().page)
	_render_result(reply.get("result",{}))
	if follow_report: _queue_report()
	_describe_draft()

func _render_result(result: Dictionary) -> void:
	stages.clear()
	result_spec.clear()
	summary.text = ""
	audits.text = ""
	specification.text = ""
	reading.text = "理想板从塔顶向下编号，再沸器单列。"
	for value in values: value.text = ""
	metrics.visible = not result.is_empty()
	stages.visible = metrics.visible
	audits.visible = metrics.visible
	details_button.disabled = not metrics.visible
	if result.is_empty(): return
	result_spec = result.spec.duplicate()
	var spec: Dictionary = result.spec
	profile.show_profile(spec.trays,spec.feed_tray,result.stages)
	values[0].text = "%.3f %%" % (result.distillate_butane_fraction*100)
	values[1].text = "%.3f %%" % ((1-result.bottoms_butane_fraction)*100)
	values[2].text = "%.4f kW" % (result.condenser_duty_w/1000.0)
	values[3].text = "%.4f kW" % (result.reboiler_duty_w/1000.0)
	summary.text = "馏出液   %.6f mol/s\n丁烷 %.5f  /  戊烷 %.5f\n塔底液   %.6f mol/s\n丁烷 %.5f  /  戊烷 %.5f\n冷凝器   %.2f K" % [
		result.distillate_mol_s,result.distillate_butane_fraction,1-result.distillate_butane_fraction,
		result.bottoms_mol_s,result.bottoms_butane_fraction,1-result.bottoms_butane_fraction,result.condenser_temperature_k]
	specification.text = "计算输入   %d 板，第 %d 板进料\nF %.6f mol/s   z丁烷 %.4f\n%.2f K   %.1f kPa\n回流比 %.3f   D/F %.3f" % [
		spec.trays,spec.feed_tray,spec.feed_mol_s,spec.butane_fraction,spec.feed_temperature_k,
		spec.pressure_pa/1000.0,spec.reflux_ratio,spec.distillate_fraction]
	var root := stages.create_item()
	for tray in result.stages:
		var row := stages.create_item(root)
		row.set_text(0,"再沸器" if tray.number > spec.trays else str(tray.number))
		row.set_text(1,"%.2f" % tray.temperature_k)
		row.set_text(2,"%.5f" % tray.liquid_butane_fraction)
		row.set_text(3,"%.5f" % tray.vapor_butane_fraction)
		row.set_text(4,"%.6f" % tray.liquid_mol_s)
		row.set_text(5,"%.6f" % tray.vapor_mol_s)
	_select_stage(spec.feed_tray-1)
	audits.text = "独立复核最大残差：组分 %s mol/s · 能量 %s W · 相平衡 %s\n迭代 %d 次；结果仅适用于当前有限二元物性与理想级模型。" % [_scientific(result.max_component_residual_mol_s),_scientific(result.max_energy_residual_w),_scientific(result.max_equilibrium_residual),result.iterations]

func _scientific(value: float) -> String:
	if value == 0.0: return "0"
	var exponent := int(floor(log(absf(value))/log(10.0)))
	return "%.3f ×10^%d" % [value/pow(10.0,exponent),exponent]

func _failure_message(diagnostic: String) -> String:
	var explanation := "当前参数未得到满足守恒与相平衡的有效设计，请调整压力、回流比或产品比例后重试。"
	if diagnostic.contains("bubble") or diagnostic.contains("temperature") or diagnostic.contains("equilibrium phases"):
		explanation = "当前压力与组成未能在物性范围 293.15–400 K 内找到有效气液平衡，请调整压力或组成后重试。"
	elif diagnostic.contains("time budget"):
		explanation = "计算达到时间上限，请减少理想板数或调整参数后重试。"
	elif diagnostic.contains("audit"):
		explanation = "计算结果未通过独立守恒或相平衡复核，因此未发布结果。"
	return explanation+"\n诊断："+diagnostic

func close() -> void:
	if is_instance_valid(host_view): host_view.bridge.close_distillation()
	opened = false
	panel.hide()
	report_key = ""
	_render_result({})
	profile.show_profile(0,0,[])

func reset() -> void:
	close()
	draft_loaded = false

func design_path() -> String:
	var override := preload("res://src/app_config.gd").environment("COLUMN_DESIGN_PATH")
	return override if not override.is_empty() else preload("res://src/app_config.gd").user_file("column-design.json")

func column_draft() -> Dictionary:
	return {"diameter":int(fields.diameter.value),"thermo_revision":"butane-pentane-pr78-cp298-r1","spec":draft()}

func _save_design() -> void:
	design_notice.show()
	var design := column_draft()
	if not host_view.bridge.validate_column_design(design):
		design_notice.text = "设计参数无效，未保存。"
		return
	var path := design_path()
	var file := FileAccess.open(path+".tmp",FileAccess.WRITE)
	if file == null:
		design_notice.text = "设计文件无法写入。"
		return
	file.store_string(JSON.stringify({"schema":1,"design":design}))
	file.flush()
	var error := file.get_error()
	file.close()
	if error != OK or DirAccess.rename_absolute(ProjectSettings.globalize_path(path+".tmp"),ProjectSettings.globalize_path(path)) != OK:
		design_notice.text = "保存失败，原设计保留。"
		return
	design_notice.text = "已保存结构设计："+ProjectSettings.globalize_path(path)

func read_saved_design() -> Dictionary:
	var file := FileAccess.open(design_path(),FileAccess.READ)
	if file == null: return {}
	if file.get_length() > 65536: return {}
	var parser := JSON.new()
	if parser.parse(file.get_as_text()) != OK: return {}
	var decoded = parser.data
	if not decoded is Dictionary or decoded.size() != 2 or decoded.get("schema",0) != 1 or not decoded.get("design") is Dictionary: return {}
	if not host_view.bridge.validate_column_design(decoded.design): return {}
	return decoded.design

func _load_design() -> void:
	design_notice.show()
	var design := read_saved_design()
	if design.is_empty():
		design_notice.text = "无法读取有效设计；原草稿保留。"
		return
	# Update trays first so the feed selector uses the imported range.
	fields.trays.value = design.spec.trays
	for name in design.spec:
		fields[name].value = design.spec[name]/1000.0 if name == "pressure_pa" else design.spec[name]
	fields.diameter.value = design.diameter
	design_notice.text = "已读取结构设计；计算结果仍独立，不代表热工验证。"

func _use_design() -> void:
	design_notice.show()
	if host_view.bridge.use_column_design(column_draft()):
		design_notice.text = "建造设计已冻结。持蒸馏塔或回流蒸馏塔按 B 查看，右键放置；塔体尚未运行。"
	else: design_notice.text = "设计参数无效，未用于建造。"
