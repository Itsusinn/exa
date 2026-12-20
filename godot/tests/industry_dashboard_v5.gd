extends SceneTree
## Run with --script res://tests/industry_dashboard_v5.gd. No world or server.
const View = preload("res://src/industry_view.gd")
const Kind = View.Kind
const UTILITIES := {
	Kind.GENERATOR:"燃料发电机", Kind.CABLE:"电缆",
	Kind.WATER_INTAKE:"取水机", Kind.WATER_PURIFIER:"净水器",
}
var failed := false
var checks := 0
var shots := 0
var path := OS.get_environment("EXA_DASHBOARD_SHOTS")

func _initialize() -> void:
	call_deferred("run")

func check(value: bool, description: String) -> void:
	checks += 1
	if value: return
	failed = true
	push_error(description)

func fixture(kind: int) -> Dictionary:
	if kind in UTILITIES:
		return utility_fixture(kind)
	var tower := kind in [Kind.COLUMN,Kind.REFLUX_COLUMN]
	var ports := []
	for i in (5 if kind == Kind.REFLUX_COLUMN else (3 if tower else 2)):
		ports.append({"id":i,"normal":Vector3i.LEFT if i == 0 else Vector3i.RIGHT,
			"role":"进料" if tower and i == 0 else "","position":Vector3(0,1.5+i,0)})
	return {"kind":kind,"name":"中文设备名称与运行状态换行检查".repeat(4),"id":507,"revision":1,
		"origin":Vector3i.ZERO,"tank":kind in [Kind.TANK,Kind.VESSEL],"planning":tower,
		"process_unit":kind in [Kind.TEE,Kind.CONDENSER,Kind.REBOILER],"unit_enabled":true,
		"assembly_check":false,"thermal_control":kind in [Kind.HEAT_EXCHANGER,Kind.CONDENSER,Kind.REBOILER],
		"thermal":{"mode":1,"duty_fraction":0.6,"target_temperature_k":340.0},
		"diameter":2,"height":8,"axis":0,"axis_count":12,"enabled":true,"opening":0.25,
		"pump_reversed":true,"ports":ports,"empty":true,"design_capacity_m3":2.0,
		"column_design":{"diameter":2,"spec":{"trays":6,"feed_tray":3,"pressure_pa":300000.0,
			"feed_mol_s":1.0,"butane_fraction":0.5,"feed_temperature_k":320.0,"reflux_ratio":1.5,"distillate_fraction":0.4}},
		"reading":{"status":"idle","volume_m3":0.5,"capacity_m3":2.0,"flow_m3_s":0.0,
			"pressure_pa":null,"temperature_k":null,"thermal":{}}}

# Same dictionary shape as equipment_dictionary, including empty readings and inventories.
func utility_fixture(kind: int) -> Dictionary:
	var stock := {}
	if kind == Kind.GENERATOR: stock = {"fuel_mj":0}
	if kind == Kind.WATER_PURIFIER: stock = {"drinking_water":0}
	return {"utility":stock,"id":507,"revision":1,"name":UTILITIES[kind],"kind":kind,
		"planning":false,"process_unit":false,"tank":false,"axis_count":1,
		"thermal_control":false,"assembly_check":false,"origin":Vector3i.ZERO,"axis":0,
		"ports":[],"pipe_ends":[],"contents":[],"internal_energy_j":0.0,"diameter":1,
		"height":1,"column_design":{},"design_capacity_m3":0.0,"empty":true,"enabled":false,
		"unit_enabled":false,"opening":1.0,"pump_reversed":false,"thermal":{},"reading":{}}

func sample(state: String) -> Dictionary:
	return {"temperature_k":null,"pressure_pa":null,"volume_m3":0.0,"capacity_m3":0.0,
		"flow_m3_s":0.0,"status":state,"thermal":{}}

func check_utility(view: View, device: Dictionary, summary: String, state: String) -> void:
	view._describe(device)
	var text := view.details.text
	var cable: bool = device.kind == Kind.CABLE
	var setting := "开关  " + ("开启" if device.enabled else "关闭")
	check(text.contains(summary) and text.contains("状态  "+state),"utility details "+summary+" "+state)
	check(not text.contains("开关") if cable else text.contains(setting),"authoritative switch "+summary)
	check(text.contains("可拆除回收" if device.empty else "禁止拆除"),"inventory protection "+summary)
	for field in ["方向","端口","轴","L/s","kPa","温度","mol","泵向"]:
		check(not text.contains(field),"unexpected "+field+" in "+text)
	check(not view.pump_controls.visible and not view.valve_controls.visible and not view.unit_controls.visible,"old controls cleared")
	check(not view.thermal_controls.visible and not view.assembly_button.visible,"old process controls cleared")
	if not view.v5: return
	var board := view.dashboard
	check(board.primary.text == summary and board.status.text == state,"utility face "+summary+" "+state)
	check(not board.setting.visible and board.setting.text.is_empty() if cable else board.setting.visible and board.setting.text == setting,"utility switch "+summary)
	check(not board.level.visible and not board.metrics.visible and not board.ports.visible,"no fluid instruments")
	for passage in board.passages:
		check(not passage.visible and passage.text.is_empty(),"no stale thermal passage")

func exercise_utility(view: View, device: Dictionary) -> void:
	var missing := "暂无运行读数"
	match device.kind:
		Kind.GENERATOR:
			check_utility(view,device,"燃料余量  0 J",missing)
			device.enabled = true
			device.empty = false
			for pair in [[1,"1 mJ"],[1250,"1.25 J"],[240_000_000,"240 kJ"],[3_840_000_000,"3840 kJ"]]:
				device.utility.fuel_mj = pair[0]
				check_utility(view,device,"燃料余量  "+pair[1],missing)
		Kind.CABLE:
			check_utility(view,device,"传输电力","电力线路")
		Kind.WATER_INTAKE,Kind.WATER_PURIFIER:
			var intake: bool = device.kind == Kind.WATER_INTAKE
			var summary := "原水采集" if intake else "饮用水  可取 0 份"
			check_utility(view,device,summary,missing)
			device.enabled = true
			if not intake:
				device.empty = false
				device.utility.drinking_water = 1
				summary = "饮用水  可取 1 份"
			var live := "取水中" if intake else "净水中"
			device.reading = sample(live)
			check_utility(view,device,summary,live)
			for reason in ["暂停：供电不足。","暂停：无可用水源，请检查水面遮挡。" if intake else "暂停：罐内原水不足一份或状态异常。"]:
				device.reading = sample(reason)
				device.reading.flow_m3_s = 0.25
				device.reading.pressure_pa = 101325.0
				check_utility(view,device,summary,reason)
			if not intake:
				device.utility.drinking_water = 64
				summary = "饮用水  可取 64 份"
				device.reading = sample("暂停：饮用水库存已满。")
				check_utility(view,device,summary,"暂停：饮用水库存已满。")
			device.enabled = false
			device.reading = {}
			check_utility(view,device,summary,missing)

func utility_shot(v5: bool, label: String, resolution: Vector2i) -> void:
	if DisplayServer.get_name() == "headless": return
	await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(image.get_size() == resolution,"utility screenshot dimensions")
	var name := "%s-utility-%s-%dx%d.png" % ["V5" if v5 else "V4",label,resolution.x,resolution.y]
	check(image.save_png(path.path_join(name)) == OK,"screenshot "+name)
	shots += 1

func utility_layout(view: View, resolution: Vector2i) -> void:
	# Reuse an ID with a different shape and a previous live measurement.
	var pump := fixture(Kind.PUMP)
	pump.name = "泵"
	pump.reading.flow_m3_s = 0.012
	pump.reading.pressure_pa = 150250.0
	view.records[pump.id] = pump
	view.show_device(pump)
	check(view.details.text.contains("+12.000 L/s"),"live pump before utility switch")
	var screen := Rect2(Vector2.ZERO,Vector2(resolution))
	for kind in [Kind.GENERATOR,Kind.WATER_INTAKE,Kind.WATER_PURIFIER,Kind.CABLE]:
		var device := utility_fixture(kind)
		device.enabled = kind != Kind.CABLE
		match kind:
			Kind.GENERATOR:
				device.utility.fuel_mj = 3_840_000_000
				device.empty = false
			Kind.WATER_INTAKE:
				device.reading = sample("暂停：无可用水源，请检查水面遮挡。")
			Kind.WATER_PURIFIER:
				device.utility.drinking_water = 32
				device.empty = false
				device.reading = sample("净水中")
		view.records[device.id] = device
		view.show_device(device)
		for i in 6: await process_frame
		check(not view.details.text.contains("L/s") and not view.pump_controls.visible,"no previous pump values")
		check(screen.encloses(view.panel.get_global_rect()),"utility panel on screen")
		var area := view.scroll_area.get_global_rect()
		if view.v5:
			var board := view.dashboard
			check(board.heading.text.contains(device.name) and not view.details.visible,"new device and collapsed details")
			check(area.encloses(board.schematic.get_global_rect()) and area.encloses(board.primary.get_global_rect()),"diagram and stock in view")
			check(board.primary.get_line_count() == 1,"utility reading fits one line")
			check(not board.setting.visible or area.encloses(board.setting.get_global_rect()),"switch in view")
		else:
			check(area.encloses(view.details.get_global_rect()),"V4 utility details in view")
		await utility_shot(view.v5,str(kind),resolution)
		if kind != Kind.WATER_INTAKE: continue
		var warning := "暂停：" + "无可用水源，请检查水面遮挡。".repeat(4)
		device.reading = sample(warning)
		view._describe(device)
		if view.v5: view.detail_switch.button_pressed = true
		for i in 6: await process_frame
		check(screen.encloses(view.panel.get_global_rect()) and screen.encloses(view.panel_close.get_global_rect()),"long warning fits")
		if view.v5:
			var label := view.dashboard.status
			check(label.text == warning and label.get_line_count() > 1,"long status wraps")
			check(label.get_visible_line_count() == label.get_line_count() and view.panel.get_global_rect().encloses(label.get_global_rect()),"full status visible")
		view.scroll_area.scroll_vertical = 10000
		await process_frame
		area = view.scroll_area.get_global_rect()
		var rect := view.details.get_global_rect()
		check(view.details.text.contains(warning) and rect.position.x >= area.position.x and rect.end.x <= area.end.x+1,"detail text wraps within panel")
		check(rect.end.y <= area.end.y+1 and view.details.get_visible_line_count() == view.details.get_line_count(),"full detail reachable")
		await utility_shot(view.v5,"long",resolution)

func exercise_tank(view: View) -> void:
	var tank := fixture(Kind.TANK)
	tank.reading.capacity_m3 = 5.0
	for row in [
		[0.0,"0.0","0.0%"],[1e-12,"<0.001","<0.001%"],[0.000001,"0.001","<0.001%"],
		[0.00025,"0.25","0.005%"],[0.00325,"3.25","0.065%"],
		[1.2,"1200.0","24.0%"],[4.3211234,"4321.123","86.4%"],
	]:
		tank.reading.volume_m3 = row[0]
		view._describe(tank)
		var amount := "%s / 5000.0 L" % row[1]
		check(view.details.text.split("\n").has("液量  "+amount),"tank detail "+amount)
		if view.v5:
			check(view.dashboard.metrics.text.get_slice("\n",0) == amount,"tank face "+amount)
			check(view.dashboard.primary.text == "液量  "+row[2],"tank percent "+row[2])
	for reading in [
		{},{"status":"idle","capacity_m3":5.0},{"status":"idle","volume_m3":0.00025},
		{"status":"idle","volume_m3":0.00025,"capacity_m3":0.0},
		{"status":"idle","volume_m3":NAN,"capacity_m3":5.0},
		{"status":"暂停：错误","volume_m3":0.00025,"capacity_m3":5.0},
		{"status":"stale","volume_m3":0.00025,"capacity_m3":5.0},
	]:
		tank.reading = reading
		view._describe(tank)
		check(not view.details.text.contains("液量"),"no tank detail for "+str(reading))
		if view.v5:
			check(view.dashboard.primary.text == "液量  未测" and not view.dashboard.level.visible
				and view.dashboard.metrics.text.begins_with("设计容量  2000.0 L"),"no tank reading "+str(reading))

func run() -> void:
	if DisplayServer.get_name() != "headless":
		if path.is_empty(): path = ProjectSettings.globalize_path("res://../target/v5e/")
		check(DirAccess.make_dir_recursive_absolute(path) == OK,"screenshot directory")
	var view := View.new()
	root.add_child(view)
	await process_frame
	check(Kind.size() == 16,"all equipment kinds covered")
	exercise_tank(view)
	for kind in 16:
		var device := fixture(kind)
		view.records[device.id] = device
		view.show_device(device)
		await process_frame
		await process_frame
		check(view.panel.visible and view.details.text.contains("#507"),"legacy inspection fields %d" % kind)
		if kind in UTILITIES: exercise_utility(view,device)
		if device.thermal_control:
			device.reading.thermal = {"quality":"available","heat_w":-1200.0,"sampled_at_tick":42,
				"control_state":"limited","vapor_fraction":null,"flow_m3_s":[0.001,-0.002],
				"inlet_temperature_k":[349.0,290.0],"outlet_temperature_k":[345.0,null]}
			view._describe(device)
			if view.v5:
				check(view.dashboard.status.text.contains("受限"),"limited thermal control warning")
				check(view.dashboard.passages[1].text.contains("-2.000 L/s"),"live water side")
			else:
				check(view.thermal_facts.text.contains("-2.000 L/s"),"fallback live water side")
			device.reading.status = "暂停：单元停止"
			view._describe(device)
			check(not view.thermal_facts.text.contains("-2.000") and not view.thermal_facts.text.contains("345.00"),"paused thermal fallback cleared")
			if view.v5:
				check(not view.dashboard.passages[1].visible and not view.dashboard.primary.text.contains("-1.200"),"paused thermal face cleared")
			device.reading.status = "idle"
			view._describe(device)
		if not view.v5:
			check(view.dashboard == null and view.details.visible,"V4 fallback")
			continue
		var board := view.dashboard
		check(board.heading.text.contains("#507") and not board.primary.text.is_empty(),"instrument identity %d" % kind)
		check(view.panel.size.x <= 800 and view.panel.size.y <= 500,"panel fits small viewport %d" % kind)
		check(not view.details.visible,"collapsed on open")
		view.detail_switch.button_pressed = true
		check(view.details.visible,"details accessible")
		if device.tank or kind == Kind.REBOILER:
			check(board.level.visible and is_equal_approx(board.level.value,0.25),"liquid fraction")
			device.reading.volume_m3 = -0.0
			view._describe(device)
			check(board.primary.text.contains("  0.0%") and not board.metrics.text.begins_with("-") and not view.details.text.contains("液量  -"),"empty storage has no negative zero")
			device.reading.status = "暂停：状态未知"
			view._describe(device)
			check(not board.level.visible and board.status.text.contains("暂停"),"paused readings cannot retain a level")
		if device.planning:
			check(board.status.text.contains("规划") and board.ports.text.contains("进料") and board.primary.text.contains("第 3 板"),"planning and feed definition")
		if kind == Kind.PUMP:
			check(board.setting.text.contains("−X") and view.pump_controls.visible,"pump direction")
			check(board.primary.text.ends_with("  0.000 L/s") and board.setting.text.contains("开启"),"enabled pump with measured zero")
			device.reading.flow_m3_s = -1e-8
			view._describe(device)
			check(board.primary.text.contains("−<0.0005 L/s"),"small negative flow stays distinct from stopped")
			device.reading = {}
			view._describe(device)
			check(board.primary.text.contains("未测") and not view.details.text.contains("L/s") and board.setting.visible,"lost sample clears flow without losing settings")
		if kind == Kind.VALVE: check(view.valve_buttons[1].disabled and board.setting.text.contains("25.0%"),"valve opening")
		if kind == Kind.HEAT_EXCHANGER:
			view.thermal_target.value = 365
			device.revision = 2
			view._describe(device)
			check(board.passages[0].text.contains("345.00 K") and board.passages[1].text.contains("未计算") and board.passages[1].text.contains("-2.000 L/s"),"separate temperatures and signed flows")
			check(not board.status.text.contains("静止") and not view.details.text.contains("静止"),"aggregate idle cannot mask active passages")
			device.reading.thermal.quality = "no_flow"
			device.reading.thermal.flow_m3_s[1] = 0.0
			view._describe(device)
			check(board.passages[0].text.contains("+1.000 L/s") and board.passages[1].text.contains("0.000 L/s"),"one live stream remains measurable without heat exchange")
			check(view.draft_revision == 1 and view.thermal_target.value == 365 and view.thermal_facts.text.contains("版本已变化"),"stale draft retained")
			check(view.thermal_apply.disabled and not view.thermal_reload.disabled,"stale draft cannot overwrite newer settings")
			view.thermal_reload.pressed.emit()
			check(not view.thermal_apply.disabled and view.thermal_target.value == 340.0,"reload resets the stale guard")
			for mode in [0,1,2]:
				view.thermal_mode.select(mode)
				view.thermal_mode.item_selected.emit(mode)
				check(view.thermal_target.is_visible_in_tree() == (mode == 2) and view.thermal_fraction.is_visible_in_tree() == (mode == 1),"only active thermal setting shown")
			device.reading.thermal.quality = "unavailable"
			view._describe(device)
			check(not board.passages[0].text.contains("345.00"),"invalidated passage")
	var resolutions := [Vector2i(1280,800),Vector2i(1280,720),Vector2i(800,500)]
	# Windows --wid fixes the physical window size. Run each embedded size
	# separately so both the layout and the image use the requested pixels.
	var graphical := DisplayServer.get_name() != "headless"
	if graphical and OS.get_environment("EXA_AUDIT_PARENT").to_int() > 0:
		check(root.size in resolutions,"supported embedded window size")
		resolutions = [root.size]
	var expected_shots := 0
	for resolution in resolutions:
		print("DASHBOARD_RESOLUTION=%dx%d" % [resolution.x,resolution.y])
		root.content_scale_size = resolution
		root.size = resolution
		for i in 3: await process_frame
		if graphical: check(root.size == resolution,"physical window dimensions")
		if resolution.y != 720:
			await utility_layout(view,resolution)
			if graphical: expected_shots += 5
		var device := fixture(Kind.HEAT_EXCHANGER)
		device.name = "双流换热器"
		view.records[device.id] = device
		view.show_device(device)
		for i in 6: await process_frame
		if DisplayServer.get_name() != "headless":
			await RenderingServer.frame_post_draw
			var image := root.get_texture().get_image()
			check(image.get_size() == resolution,"actual window dimensions")
			var suffix := "1280x800" if resolution.y == 800 else str(resolution.x)
			check(image.save_png(path.path_join(("V5" if view.v5 else "V4")+"-panel-"+suffix+".png")) == OK,"panel screenshot")
		if not view.v5: continue
		check(Rect2(Vector2.ZERO,Vector2(resolution)).encloses(view.panel.get_global_rect()),"panel entirely on screen")
		view.detail_switch.grab_focus()
		for i in 3: await process_frame
		var area := view.scroll_area.get_global_rect()
		check(view.detail_switch.has_focus() and area.encloses(view.detail_switch.get_global_rect()),"focus scrolls to toggle")
		view.detail_switch.button_pressed = true
		for i in 4: await process_frame
		view.scroll_area.scroll_vertical = 10000
		await process_frame
		check(view.scroll_area.scroll_vertical > 0 and view.details.get_global_rect().end.y <= area.end.y+1,"last detail line reachable")
		view.detail_switch.button_pressed = false
		view.thermal_apply.grab_focus()
		for i in 3: await process_frame
		check(view.thermal_apply.has_focus() and area.encloses(view.thermal_apply.get_global_rect()),"focus returns to thermal controls")
		var pump := fixture(Kind.PUMP)
		pump.name = "泵"
		view.records[pump.id] = pump
		view.show_device(pump)
		for pressure in [null,150250.0]:
			for temperature in [null,319.75]:
				pump.reading.pressure_pa = pressure
				pump.reading.temperature_k = temperature
				view._describe(pump)
				for i in 4: await process_frame
				var metrics := view.dashboard.metrics
				var expected := PackedStringArray()
				if pressure != null: expected.append("绝压    150.25 kPa")
				if temperature != null: expected.append("温度    319.75 K")
				check(metrics.text == "\n".join(expected) and metrics.visible == (not expected.is_empty()),"independent pressure and temperature labels")
				check(view.scroll_area.get_global_rect().encloses(view.dashboard.primary.get_global_rect()),"main flow visible without scrolling")
				if metrics.visible:
					check(metrics.get_line_count() == expected.size() and view.scroll_area.get_global_rect().encloses(metrics.get_global_rect()),"pump metrics visible without wrapping or scrolling")
				check(Rect2(Vector2.ZERO,Vector2(resolution)).encloses(view.panel.get_global_rect()),"pump panel entirely on screen")
				if resolution.x == 800 and pressure != null and temperature != null and DisplayServer.get_name() != "headless":
					await RenderingServer.frame_post_draw
					check(root.get_texture().get_image().save_png(path.path_join("V5-pump-values-800.png")) == OK,"small pump panel screenshot")
	# Keep the scale regression at 800x500 even when parented.
	root.content_scale_size = Vector2i(800,500)
	for scale in [1.0,1.1,1.25]:
		root.content_scale_factor = scale
		for kind in [Kind.PUMP,Kind.VALVE,Kind.REBOILER,Kind.REFLUX_COLUMN]:
			var device := fixture(kind)
			device.name = "仪表检查"
			view.records[device.id] = device
			view.show_device(device)
			for i in 5: await process_frame
			var screen := root.get_visible_rect()
			check(screen.encloses(view.panel.get_global_rect()) and screen.encloses(view.panel_close.get_global_rect()),"panel fits scaled small viewport %s %d" % [scale,kind])
			if kind == Kind.VALVE:
				check(view.valve_controls.get_global_rect().end.x <= view.panel_close.get_global_rect().position.x,"all five presets fit next to return")
				check(view.valve_buttons[1].text.contains("✓") and view.valve_buttons[1].disabled,"mark authoritative preset separately from focus")
				var footer := view.panel_close.get_global_rect()
				view._feedback("设备设置已被其他操作更新，请读取当前设置。".repeat(3),true)
				device.reading.flow_m3_s = -123456789.123456
				view._describe(device)
				for i in 4: await process_frame
				check(view.panel_close.get_global_rect() == footer and not footer.intersects(view.feedback.get_global_rect()),"long feedback leaves footer in place")
				if view.v5:
					check(view.dashboard.primary.text.contains("-123456789123.456 L/s") and view.dashboard.primary.get_line_count() == 1,"long signed flow stays with its unit")
			if not view.v5: continue
			view.detail_switch.button_pressed = true
			for i in 3: await process_frame
			view.page_inspection(1)
			check(screen.encloses(view.dashboard.heading.get_global_rect()) and screen.encloses(view.panel_close.get_global_rect()),"nameplate and return stay fixed")
			view.page_inspection(-1)
			check(view.scroll_area.scroll_vertical == 0,"keyboard scroll back to readings")
	view.close()
	check(not view.opened and not view.panel.visible,"close")
	view.queue_free()
	await process_frame
	check(shots == expected_shots,"utility screenshot count")
	print("DASHBOARD_CHECKS=",checks," kinds=16 utility_shots=",shots)
	print("GODOT_INDUSTRY_DASHBOARD_RESULT=","FAIL" if failed else "PASS")
	quit(1 if failed else 0)
