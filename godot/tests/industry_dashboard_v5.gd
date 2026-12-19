extends SceneTree
## Run with --script res://tests/industry_dashboard_v5.gd. No world or server.
const View = preload("res://src/industry_view.gd")
const Kind = View.Kind
var failed := false

func _initialize() -> void:
	call_deferred("run")

func check(value: bool, description: String) -> void:
	if value: return
	failed = true
	push_error(description)

func fixture(kind: int) -> Dictionary:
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

func run() -> void:
	var view := View.new()
	root.add_child(view)
	await process_frame
	for kind in 12:
		var device := fixture(kind)
		view.records[device.id] = device
		view.show_device(device)
		await process_frame
		await process_frame
		check(view.panel.visible and view.details.text.contains("#507"),"legacy inspection fields %d" % kind)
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
		if kind == Kind.PUMP: check(board.primary.text.contains("−X") and view.pump_controls.visible,"pump direction")
		if kind == Kind.VALVE: check(view.valve_buttons[1].disabled and board.primary.text.contains("25%"),"valve opening")
		if kind == Kind.HEAT_EXCHANGER:
			view.thermal_target.value = 365
			device.revision = 2
			device.reading.thermal = {"quality":"available","heat_w":-1200.0,"sampled_at_tick":42,
				"control_state":"manual","vapor_fraction":null,"flow_m3_s":[0.001,-0.002],
				"inlet_temperature_k":[349.0,290.0],"outlet_temperature_k":[345.0,null]}
			view._describe(device)
			check(board.passages[0].text.contains("345.00 K") and board.passages[1].text.contains("未计算") and board.passages[1].text.contains("-2.000 L/s"),"separate temperatures and signed flows")
			check(view.draft_revision == 1 and view.thermal_target.value == 365 and view.thermal_facts.text.contains("版本已变化"),"stale draft retained")
			device.reading.thermal.quality = "unavailable"
			view._describe(device)
			check(not board.passages[0].text.contains("345.00"),"invalidated passage")
	for resolution in [Vector2i(1280,720),Vector2i(800,500)]:
		root.size = resolution
		root.content_scale_size = resolution
		var device := fixture(Kind.HEAT_EXCHANGER)
		device.name = "双流换热器"
		view.records[device.id] = device
		view.show_device(device)
		for i in 6: await process_frame
		if DisplayServer.get_name() != "headless":
			var path := ProjectSettings.globalize_path("res://../target/v5e/")
			DirAccess.make_dir_recursive_absolute(path)
			await RenderingServer.frame_post_draw
			var image := root.get_texture().get_image()
			check(image.get_size() == resolution,"actual window dimensions")
			check(image.save_png(path+("V5" if view.v5 else "V4")+"-panel-%d.png"%resolution.x) == OK,"panel screenshot")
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
		pump.name = "测试泵"
		view.records[pump.id] = pump
		view.show_device(pump)
		for pressure in [null,150250.0]:
			for temperature in [null,319.75]:
				pump.reading.pressure_pa = pressure
				pump.reading.temperature_k = temperature
				view._describe(pump)
				for i in 4: await process_frame
				var metrics := view.dashboard.metrics
				var expected := "\n绝压  %s\n温度  %s" % [
					"未计算" if pressure == null else "150.25 kPa",
					"未计算" if temperature == null else "319.75 K"]
				check(metrics.text.ends_with(expected),"independent pressure and temperature labels"+expected)
				check(metrics.get_line_count() == 3 and view.scroll_area.get_global_rect().encloses(metrics.get_global_rect()),"pump metrics visible without wrapping or scrolling")
				check(Rect2(Vector2.ZERO,Vector2(resolution)).encloses(view.panel.get_global_rect()),"pump panel entirely on screen")
				if resolution.x == 800 and pressure != null and temperature != null and DisplayServer.get_name() != "headless":
					await RenderingServer.frame_post_draw
					check(root.get_texture().get_image().save_png(ProjectSettings.globalize_path("res://../target/v5e/V5-pump-values-800.png")) == OK,"small pump panel screenshot")
	view.close()
	check(not view.opened and not view.panel.visible,"close")
	view.queue_free()
	await process_frame
	print("GODOT_INDUSTRY_DASHBOARD_RESULT=","FAIL" if failed else "PASS")
	quit(1 if failed else 0)
