extends "res://tests/industry_thermal.gd"
## Isolated real-server units: authority controls, phase instruments and saved facts.

func by_id(id: int) -> Dictionary:
	for value in scene.bridge.equipment_state():
		if value.id == id: return value
	return {}

func unit_reading(id: int) -> Dictionary:
	return by_id(id).get("reading",{}).get("thermal",{})

func total_moles(id: int) -> float:
	var total := 0.0
	for component in by_id(id).get("contents",[]): total += component.moles
	return total

func require(until: Callable, message: String) -> bool:
	var ok := await settle(until)
	check(ok,message)
	if not ok: await finish()
	return ok

func inspect_unit(id: int) -> bool:
	var current := by_id(id)
	if current.is_empty():
		check(false,"unit #%d exists" % id)
		await finish()
		return false
	var standing := Vector3(current.origin)+Vector3(1.5,0,-2.5)
	var sight := Vector3(current.origin)+Vector3(1.5,1,0.5)
	if current.kind == 9:
		# The bottom-product vessel occupies x 7..9, z 12..14.
		standing += Vector3(2.0,-1.0,0)
		sight.x += 0.5
	if current.kind == 11:
		standing.x -= 1.0
		sight = Vector3(current.origin)+Vector3(0.5,0.5,0.5)
	if not await teleport(standing):
		await finish()
		return false
	scene._focus_gained()
	aim(sight)
	if not await require(func(): return scene.bridge.equipment_target(scene.yaw,scene.pitch).get("id",0) == id,"target process unit #%d" % id): return false
	key(KEY_E)
	if not await require(func(): return scene.industry.opened and scene.industry.selected_id == id,"E inspects process unit #%d" % id): return false
	check(scene.industry.unit_controls.visible,"unit start/stop control visible")
	return true

func set_unit(id: int, enabled: bool) -> bool:
	if by_id(id).get("unit_enabled",not enabled) != enabled:
		scene.industry.unit_switch.pressed.emit()
	return await require(func(): return by_id(id).get("unit_enabled",not enabled) == enabled and scene.industry.pending_revision < 0,"unit #%d running permission is %s" % [id,enabled])

func panel_bounds() -> void:
	check(scene.get_viewport().get_visible_rect().encloses(scene.industry.panel.get_global_rect()),"unit panel stays inside viewport")
	check(scene.get_viewport().get_visible_rect().encloses(scene.industry.panel_close.get_global_rect()),"unit close button stays visible")

func finish() -> void:
	live_session = false
	scene._leave_game(false)
	await settle(func(): return scene.pending_action.is_empty())
	print("INDUSTRY_UNITS_TEST_SAVE=",path)
	print("GODOT_INDUSTRY_UNITS_RESULT=", "FAIL" if failed else "PASS")
	scene.queue_free()
	await process_frame
	quit(1 if failed else 0)

func run() -> void:
	var pointer := ProjectSettings.globalize_path("res://../target/industry-units-fixture-path.txt")
	if not FileAccess.file_exists(pointer):
		push_error("Run the industry_units Rust integration test first")
		quit(1)
		return
	var source := FileAccess.get_file_as_string(pointer).strip_edges().trim_prefix("\\\\?\\").replace("\\","/")
	path = ProjectSettings.globalize_path("res://../target/godot-industry-units-%d/world3d.bin" % Time.get_ticks_usec())
	if not copy_directory(source.get_base_dir(),path.get_base_dir()):
		push_error("Cannot copy isolated process-unit fixture")
		quit(1)
		return
	OS.set_environment("EXA_SAVE_PATH",path)
	OS.set_environment("EXA_IDENTITY_PATH",path.get_base_dir().path_join("units-client.uuid"))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.hud.menu.loading_settings = true
	scene.hud.gi_toggle.button_pressed = true
	check(scene.environment.sdfgi_enabled,"unit scene uses SDFGI without saving user settings")
	scene.set_process(false)
	scene._singleplayer()
	if not await require(func(): return scene.state.ready,"isolated unit world ready"): return
	scene._focus_gained()
	live_session = true
	if not await require(func(): return not by_id(1).is_empty() and not by_id(2).is_empty() and not by_id(21).is_empty(),"physical process units received"): return
	if not await require(func(): return scene.state.loaded_sections == 392 and scene.terrain_pending.is_empty(),"near terrain uploaded"): return
	for id in [1,2,21]: check(not by_id(id).unit_enabled,"new unit starts stopped")
	if not await inspect_unit(1): return
	check(scene.industry.thermal_controls.visible,"reboiler thermal controls visible")
	check(is_equal_approx(by_id(1).design_capacity_m3,2.0),"reboiler exposes its fixed 2 cubic metre process volume")
	check(scene.industry.details.text.contains("真实持液") and scene.industry.details.text.contains("禁止拆除"),"charged reboiler shows real holdup and removal protection")
	check(scene.industry.thermal_target_label.text.contains("持液温度"),"reboiler target describes pool temperature")
	var reboiler_node: int = scene.industry.nodes[1].get_instance_id()
	var original_settings: Dictionary = by_id(1).thermal.duplicate(true)
	scene.industry.thermal_target.value = 340
	scene.industry.thermal_fraction.value = 70
	if not await set_unit(1,true): return
	check(is_equal_approx(scene.industry.thermal_target.value,340) and is_equal_approx(scene.industry.thermal_fraction.value,70),"unit permission acknowledgment preserves the unsent thermal draft")
	check(by_id(1).thermal == original_settings,"unit start does not silently apply thermal draft")
	await create_timer(0.25).timeout
	scene.industry.thermal_mode.select(2)
	scene.industry.thermal_apply.pressed.emit()
	if not await require(func(): return by_id(1).thermal.mode == 2 and is_equal_approx(by_id(1).thermal.target_temperature_k,340) and scene.industry.pending_revision < 0,"reboiler temperature control accepted after enabling"): return
	if not await inspect_unit(2): return
	check(scene.industry.thermal_target_label.text.contains("工艺出口温度"),"condenser target describes process outlet")
	check(scene.industry.details.text.contains("出口可能部分冷凝"),"condenser panel does not promise complete condensation")
	if not await set_unit(2,true): return
	if not await require(func(): return unit_reading(1).get("heat_w",0.0) > 0.1 and unit_reading(2).get("heat_w",0.0) < -0.1,"finite utility streams heat reboiler and cool condenser"): return
	if not await require(func(): return unit_reading(2).get("vapor_fraction",null) != null,"condenser publishes actual outlet phase fraction"): return
	check(scene.industry.thermal_facts.text.contains("工艺出口气相摩尔分率") and not scene.industry.thermal_facts.text.contains("相库存"),"condenser outlet phase is distinct from vessel inventory")
	var utility: Label = scene.industry.dashboard.passages[1] if scene.industry.v5 else scene.industry.thermal_facts
	check(utility.visible and utility.text.contains("冷却水") and utility.text.contains("L/s"),"condenser utility observations shown separately")
	scene.industry.scroll_area.scroll_vertical = 400
	await screenshot("condenser-outlet.png")
	panel_bounds()
	await create_timer(0.25).timeout
	scene.industry.thermal_reload.pressed.emit()
	scene.industry.thermal_mode.select(1)
	scene.industry.thermal_fraction.value = 75
	scene.industry.thermal_apply.pressed.emit()
	if not await require(func(): return is_equal_approx(by_id(2).thermal.duty_fraction,0.75) and scene.industry.pending_revision < 0,"condenser manual heat setting accepted"): return
	if not await inspect_unit(1): return
	if not await require(func(): return unit_reading(1).get("quality","") == "available","reboiler phase instruments available"): return
	check(scene.industry.thermal_facts.text.contains("相库存") and scene.industry.thermal_facts.text.contains("正丁烷"),"reboiler displays both component phase inventories")
	check(scene.industry.nodes[1].get_instance_id() == reboiler_node,"unit controls and readings reuse the rendered equipment")
	scene.industry.scroll_area.scroll_vertical = 300
	await screenshot("reboiler-holdup.png")
	panel_bounds()
	if not await inspect_unit(21): return
	check(not scene.industry.thermal_controls.visible,"liquid tee has no heat controls")
	check(scene.industry.details.text.contains("单入口、双出口"),"tee panel states its supported topology")
	var branch_a := total_moles(22)
	var branch_b := total_moles(23)
	if not await set_unit(21,true): return
	if not await require(func(): return total_moles(22) > branch_a and total_moles(23) > branch_b,"real liquid reaches both tee branches"): return
	await screenshot("tee-split.png")
	await create_timer(0.25).timeout
	if not await set_unit(21,false): return
	if not await inspect_unit(2): return
	if not await set_unit(2,false): return
	var saved_reboiler: Dictionary = by_id(1).duplicate(true)
	var saved_condenser: Dictionary = by_id(2).duplicate(true)
	check(saved_reboiler.unit_enabled and not saved_condenser.unit_enabled,"stopping condenser isolates its group while preserving reboiler permission")
	await create_timer(0.7).timeout
	scene._process(0.0)
	check(by_id(1).contents == saved_reboiler.contents and by_id(1).internal_energy_j == saved_reboiler.internal_energy_j,"stopped connected unit preserves holdup and energy")
	key(KEY_ESCAPE)
	aim(Vector3(4,83,18))
	await screenshot("process-unit-loop.png")
	live_session = false
	scene._leave_game(false)
	if not await require(func(): return scene.pending_action.is_empty(),"unit world saves and closes"): return
	check(scene.industry.nodes.is_empty(),"unit display resources released")
	scene._singleplayer()
	if not await require(func(): return scene.state.ready,"saved unit world reopens"): return
	live_session = true
	if not await require(func(): return not by_id(1).is_empty() and not by_id(2).is_empty(),"saved units received"): return
	check(by_id(1).unit_enabled and not by_id(2).unit_enabled,"independent unit permissions persist")
	check(by_id(1).thermal == saved_reboiler.thermal and by_id(2).thermal == saved_condenser.thermal,"unit thermal controls persist")
	check(by_id(1).contents == saved_reboiler.contents and by_id(1).internal_energy_j == saved_reboiler.internal_energy_j,"reboiler component amounts and energy persist exactly")
	if not await inspect_unit(1): return
	check(scene.industry.details.text.contains("单元已启用"),"reopened panel reflects saved permission")
	await screenshot("units-reopened.png")
	scene.industry.panel_close.pressed.emit()
	scene._process(0.0)
	check(not scene.industry.opened,"fixed close button closes unit inspection")
	await finish()
