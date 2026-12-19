extends "res://tests/industry_flow.gd"
## Isolated singleplayer with the real bounded server calculation service.
var connected_test := false

func check_panel_layout(context: String) -> void:
	for i in range(3): await process_frame
	var viewport: Rect2 = scene.get_viewport().get_visible_rect()
	check(viewport.encloses(scene.distillation.panel.get_global_rect()),context+": panel stays inside viewport")
	check(viewport.encloses(scene.distillation.close_button.get_global_rect()),context+": close button stays inside viewport")
	check(scene.distillation.panel.get_global_rect().encloses(scene.distillation.close_button.get_global_rect()),context+": close button stays inside panel")

func check_empty(context: String) -> void:
	var view = scene.distillation
	check(view.profile.rows.is_empty() and view.profile.selected == -1 and view.stages.get_root() == null,context+": no plot or stage data")
	check(not view.metrics.visible and view.summary.text.is_empty() and view.audits.text.is_empty() and view.details_button.disabled,context+": no stale values or audit")

func click_chart(point: Vector2) -> void:
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.position = scene.distillation.profile.global_position + point
	for down in [true,false]:
		click.pressed = down
		root.push_input(click,true)

func check_report(result: Dictionary) -> void:
	var view = scene.distillation
	var chart = view.profile
	check(view.values[0].text == "%.3f %%" % (100*result.distillate_butane_fraction) and view.values[1].text == "%.3f %%" % (100*(1-result.bottoms_butane_fraction)),"both product purities use returned binary fractions")
	check(view.values[2].text == "%.4f kW" % (result.condenser_duty_w/1000) and view.values[3].text == "%.4f kW" % (result.reboiler_duty_w/1000),"heat duties retain four decimal places in kW")
	check(chart.selected == result.spec.feed_tray-1 and chart.rows == result.stages,"initial highlight is submitted feed and all points come from server")
	check(chart.point(0,0).x < chart.point(result.spec.trays,0).x and chart.point(0,1).x > chart.point(result.spec.trays,1).x and chart.point(0,2).x > chart.point(0,1).x,"default temperature and composition curves follow distinct returned trends")
	view.fields.trays.value = 2
	check(chart.trays == result.spec.trays and chart.feed == result.spec.feed_tray and view.result_note.text.contains("参数已修改"),"changed tray count cannot mix draft geometry with completed profiles")
	view.fields.trays.value = result.spec.trays
	view.fields.feed_tray.value = result.spec.feed_tray
	view.fields.diameter.value = 6
	check(view.result_note.text.contains("匹配"),"geometry-only diameter leaves result current")
	var saved: Dictionary = view.column_draft()
	view._save_design()
	view.fields.trays.value = 12
	view.fields.feed_tray.value = 11
	view.fields.feed_temperature_k.value = 344.15
	view.fields.pressure_pa.value = 700
	view.fields.diameter.value = 3
	view._load_design()
	check(view.column_draft() == saved and view.result_note.text.contains("匹配") and chart.rows == result.stages,"import restores draft and geometry without replacing the report")
	view.fields.diameter.value = 2
	await check_panel_layout("chart interaction")
	# Import changes the editor height. Use the same jump as the footer before
	# injecting clicks so that every plotted point is inside the scroll viewport.
	view._show_report()
	for frame in 2: await process_frame
	check(view.scroll.get_global_rect().encloses(chart.get_global_rect()),"whole chart reachable after import")
	click_chart(Vector2(chart.TOWER,chart.stage_y(0)))
	check(chart.selected == 0 and view.stages.get_selected().get_index() == 0,"clicking first tray selects first table row")
	for series in 3:
		var i: int = result.spec.trays - series
		click_chart(chart.point(i,series))
		check(chart.selected == i and view.stages.get_selected().get_index() == i and view.reading.text.contains("%.2f K" % result.stages[i].temperature_k),"plot %d selects matching stage and temperature" % series)
	var arrow := InputEventKey.new()
	arrow.pressed = true
	arrow.keycode = KEY_DOWN
	root.push_input(arrow)
	arrow.pressed = false
	root.push_input(arrow)
	check(chart.selected == result.spec.trays-1,"focused plot uses arrows")
	view.stages.get_root().get_child(result.spec.trays).select(0)
	check(chart.selected == result.spec.trays and view.reading.text.contains("再沸器"),"table selects separate reboiler on profile")
	var menu = scene.hud.menu
	var initial_size := root.size
	var initial_scale: int = menu.ui_scale.selected
	for dimensions in [Vector2i(800,500),Vector2i(1280,720),Vector2i(1280,800),Vector2i(2560,1600)]:
		root.size = dimensions
		for index in 4:
			menu.ui_scale.select(index)
			menu._apply_ui_scale()
			view.update_view(scene)
			view.scroll.scroll_vertical = 0
			for frame in 5: await process_frame
			var tag := "%s / %d" % [dimensions,index]
			var area: Rect2 = view.scroll.get_global_rect()
			var bounds: Rect2 = view.panel.get_global_rect()
			check(root.get_visible_rect().encloses(bounds) and bounds.encloses(view.close_button.get_global_rect()) and bounds.encloses(view.result_note.get_global_rect()),tag+" header and footer")
			check(view.workspace.size.x <= area.size.x and view.inputs.size.x <= area.size.x and view.report.size.x <= area.size.x,tag+" fits horizontally")
			check(not view.inputs.get_global_rect().intersects(chart.get_global_rect()) and not chart.get_global_rect().intersects(view.metrics.get_global_rect()),tag+" columns do not overlap")
			check(view.workspace.vertical == (index == 3 or (index == 0 and dimensions.y == 500)),tag+" compact groups follow logical width")
			check(view.fields.values().all(func(field): return area.encloses(field.get_global_rect())),tag+" all editable inputs visible")
			view._show_report()
			for frame in 2: await process_frame
			check(area.encloses(chart.get_global_rect()) and area.encloses(view.values[3].get_global_rect()),tag+" diagram and heat duties visible together")
			check(area.encloses(view.reading.get_global_rect()),tag+" selection stays visible below profile")
			view.details_button.pressed.emit()
			for frame in 2: await process_frame
			check(area.encloses(view.audits.get_global_rect()) and area.encloses(view.stages.get_global_rect()),tag+" all table columns and audit reachable")
	root.size = initial_size
	menu.ui_scale.select(initial_scale)
	menu._apply_ui_scale()
	view.update_view(scene)
	view.scroll.scroll_vertical = 0
	for frame in 5: await process_frame

func settle(until: Callable) -> bool:
	for i in range(3000):
		scene._process(0.0)
		if connected_test and (not scene.state.ready or scene.state.hp <= 0): return false
		if until.call(): return true
		await create_timer(0.02).timeout
	return false

func expect(until: Callable, message: String) -> bool:
	var ok := await settle(until)
	check(ok,message)
	if not ok:
		print("DISTILLATION_DIAGNOSTIC state=",scene.bridge.distillation_state()," ready=",scene.state.ready," hp=",scene.state.hp," status=",scene.state.status)
		await finish()
	return ok

func finish() -> void:
	connected_test = false
	scene._leave_game(false)
	await settle(func(): return scene.pending_action.is_empty())
	print("DISTILLATION_TEST_SAVE=",path)
	print("GODOT_DISTILLATION_RESULT=", "FAIL" if failed else "PASS")
	scene.queue_free()
	await process_frame
	quit(1 if failed else 0)

func run() -> void:
	path = ProjectSettings.globalize_path("res://../target/godot-distillation-%d-%d/world3d.bin" % [OS.get_process_id(),Time.get_ticks_usec()])
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	OS.set_environment("EXA_SAVE_PATH",path)
	OS.set_environment("EXA_CERT_PATH",path.get_base_dir().path_join("server.cert.der"))
	OS.set_environment("EXA_IDENTITY_PATH",path.get_base_dir().path_join("design-client.uuid"))
	OS.set_environment("EXA_SETTINGS_PATH",path.get_base_dir().path_join("settings.cfg"))
	OS.set_environment("EXA_COLUMN_DESIGN_PATH",path.get_base_dir().path_join("design.json"))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.hud.menu.loading_settings = true
	scene.hud.gi_toggle.button_pressed = true
	scene.set_process(false)
	scene._singleplayer()
	if not await expect(func(): return scene.state.ready,"isolated design world starts"): return
	connected_test = true
	scene._focus_gained()
	scene.bridge.send_chat("/fly on")
	if not await expect(func(): return scene.state.flying,"safe suspended test position enables flight"): return
	await create_timer(0.6).timeout
	scene.bridge.send_chat("/tp 0.5 120 0.5")
	if not await expect(func(): return scene.state.body_position.distance_to(Vector3(0.5,120,0.5)) < 0.2,"test leaves enemies below"): return
	if not await expect(func(): return scene.terrain_pending.is_empty(),"initial geometry settles"): return
	scene._focus_gained()
	Input.action_press("forward")
	scene.attack = true
	key(KEY_J)
	scene._process(0.0)
	check(scene.distillation.opened and not scene.captured,"J opens design workspace and releases mouse")
	check(not Input.is_action_pressed("forward") and not scene.attack,"opening clears world actions")
	check(not scene.hud.reticle.visible and not scene.hud.hotbar.visible,"design workspace hides world interaction HUD")
	var start: Vector3 = scene.state.body_position
	var count_before: int = scene.state.equipment_count
	var bag_before: Array = scene.state.inventory_slots.duplicate(true)
	var click := InputEventMouseButton.new()
	click.pressed = true
	click.button_index = MOUSE_BUTTON_RIGHT
	scene._unhandled_input(click)
	scene._process(0.1)
	check(scene.state.body_position.distance_to(start) < 0.05 and scene.state.equipment_count == count_before,"panel input cannot move or construct")
	if failed:
		await finish()
		return
	await check_panel_layout("inputs")
	check_empty("new workspace")
	key(KEY_F6)
	await process_frame
	var first := root.gui_get_focus_owner()
	check(first != null and scene.distillation.panel.is_ancestor_of(first),"F6 enters designer without changing workspace")
	key(KEY_F6)
	await process_frame
	check(first != root.gui_get_focus_owner() and not scene.captured and not scene.hud.inventory_open,"F6 advances within design")
	var back := InputEventKey.new()
	back.keycode = KEY_F6
	back.pressed = true
	back.shift_pressed = true
	root.push_input(back)
	back.pressed = false
	root.push_input(back)
	await process_frame
	check(root.gui_get_focus_owner() == first,"Shift F6 steps back")
	key(KEY_PAGEDOWN)
	await process_frame
	check(scene.distillation.scroll.scroll_vertical > 0,"page down reveals report")
	key(KEY_PAGEUP)
	check(scene.distillation.scroll.scroll_vertical == 0,"page up returns to inputs")
	var draft: Dictionary = scene.distillation.draft()
	scene.distillation.fields.trays.value = 12
	scene.distillation.fields.feed_tray.value = 12
	await process_frame
	check(scene.distillation.profile.trays == 12 and scene.distillation.profile.feed == 12,"draft diagram follows last feed at maximum tray count")
	scene.distillation.fields.trays.value = draft.trays
	scene.distillation.fields.feed_tray.value = draft.feed_tray
	await screenshot("distillation-inputs.png")
	scene.distillation.calculate.pressed.emit()
	check(scene.bridge.distillation_state().pending,"accepted queue submission enters pending")
	# Cancel before consuming the server response; even a fast completion is late.
	scene.distillation.cancel.pressed.emit()
	check(not scene.bridge.distillation_state().pending,"cancel immediately retires local request")
	await create_timer(0.8).timeout
	scene._process(0.0)
	check(not scene.bridge.distillation_state().has("result"),"cancelled request cannot publish a late result")
	check(scene.distillation.status.text.contains("取消"),"cancelled status is visible")
	check_empty("cancellation")
	await screenshot("distillation-cancelled.png")
	key(KEY_ESCAPE)
	check(not scene.distillation.opened and not scene.hud.menu.visible,"Escape closes design before pause menu")
	var original_size := root.size
	var original_scale: int = scene.hud.menu.ui_scale.selected
	root.size = Vector2i(800,500)
	scene.hud.menu.ui_scale.select(3)
	scene.hud.menu._apply_ui_scale()
	key(KEY_J)
	scene.distillation.calculate.pressed.emit()
	# The editable draft may change while the immutable submitted input computes.
	scene.distillation.fields.reflux_ratio.value = 3
	if not await expect(func(): return not scene.bridge.distillation_state().pending,"default design calculation terminates"): return
	var reply: Dictionary = scene.bridge.distillation_state()
	check(reply.get("status","") == "completed","real PR78 design succeeds")
	if failed:
		print("DISTILLATION_DIAGNOSTIC ",reply)
		await finish()
		return
	var result: Dictionary = reply.result
	for i in 5: await process_frame
	var visible_report: Rect2 = scene.distillation.scroll.get_global_rect()
	check(visible_report.encloses(scene.distillation.reading.get_global_rect()) and visible_report.encloses(scene.distillation.profile.get_global_rect()),"compact calculation scroll keeps chart and reading together")
	root.size = original_size
	scene.hud.menu.ui_scale.select(original_scale)
	scene.hud.menu._apply_ui_scale()
	scene.distillation.update_view(scene)
	scene.distillation.scroll.scroll_vertical = 0
	check(result.stages.size() == result.spec.trays+1,"table includes trays and separate equilibrium reboiler")
	check(result.distillate_butane_fraction > result.spec.butane_fraction and result.bottoms_butane_fraction < result.spec.butane_fraction,"products separate the light component")
	check(scene.distillation.stages.get_root().get_child_count() == result.stages.size(),"stage table displays every returned stage")
	check(scene.distillation.summary.text.contains("馏出液") and scene.distillation.summary.text.contains("冷凝器"),"products and thermal duties are visible")
	check(scene.state.equipment_count == count_before and scene.state.inventory_slots == bag_before,"design calculation does not consume equipment or inventory")
	check(scene.distillation.fields.reflux_ratio.value == 3,"completed reply cannot overwrite edits made during calculation")
	check(scene.distillation.result_note.text.contains("参数已修改"),"editing marks the result as belonging to old parameters")
	check(scene.bridge.distillation_state().result.spec.reflux_ratio == 2,"editing cannot rewrite accepted result inputs")
	scene.distillation.fields.reflux_ratio.value = 2
	await check_report(result)
	if failed:
		await finish()
		return
	await check_panel_layout("completed result")
	await screenshot("distillation-result.png")
	check(scene.distillation.scroll.get_v_scroll_bar().max_value > scene.distillation.scroll.get_v_scroll_bar().page,"long results expose a vertical scroll range")
	scene.distillation.scroll.scroll_vertical = int(scene.distillation.scroll.get_v_scroll_bar().max_value)
	for i in range(3): await process_frame
	check(scene.distillation.scroll.get_global_rect().encloses(scene.distillation.audits.get_global_rect()),"scrolling to bottom exposes the full residual audit")
	check(scene.distillation.audits.text.contains("×10^"),"small nonzero residuals retain scientific precision")
	check(scene.distillation._scientific(0.00000000001) != "0","small residual is never rounded into a false exact zero")
	await check_panel_layout("scrolled audit")
	await screenshot("distillation-audit.png")
	scene.distillation.scroll.scroll_vertical = 0
	# At atmospheric pressure a strongly butane-rich product needs a condenser
	# below the package's 293.15 K lower limit; this must be an honest failure.
	scene.distillation.fields.pressure_pa.value = 100
	scene.distillation.fields.butane_fraction.value = 0.99
	scene.distillation.calculate.pressed.emit()
	check_empty("replacement request")
	if not await expect(func(): return not scene.bridge.distillation_state().pending,"unsupported design terminates with diagnostic"): return
	check(scene.bridge.distillation_state().get("status","") == "failed","no converged out-of-domain result is published")
	check(not scene.bridge.distillation_state().has("result") and not scene.distillation.status.text.is_empty(),"failure shows a diagnostic without partial stages")
	if failed:
		print("DISTILLATION_DIAGNOSTIC ",scene.bridge.distillation_state())
		await finish()
		return
	check(scene.distillation.status.text.contains("诊断：") and scene.distillation.status.text.contains("气液平衡"),"scientific failure explains the cause in Chinese and preserves the diagnostic")
	check_empty("out-of-domain failure")
	await check_panel_layout("failure")
	await screenshot("distillation-failure.png")
	scene.distillation.fields.pressure_pa.value = 400
	scene.distillation.fields.butane_fraction.value = 0.5
	scene.distillation.calculate.pressed.emit()
	scene._focus_lost()
	check(not scene.distillation.opened and not scene.bridge.distillation_state().pending,"focus loss closes and cancels design")
	scene._focus_gained()
	await create_timer(0.8).timeout
	scene._process(0.0)
	check(not scene.bridge.distillation_state().has("result"),"closed workspace ignores later replies")
	key(KEY_J)
	check(not scene.bridge.distillation_state().has("result"),"reopened workspace starts without stale reports")
	key(KEY_TAB)
	check(not scene.distillation.opened and scene.hud.inventory_open,"Tab switches to inventory with design closed")
	key(KEY_TAB)
	await finish()
