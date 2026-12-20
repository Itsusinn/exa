extends SceneTree
## Synthetic bridge snapshots only. No world, server or user save required.
const Instruments = preload("res://src/industry_instruments.gd")
const KIND = preload("res://src/industry_models.gd").Kind
var failed := false
var checks := 0


func _initialize() -> void:
	call_deferred("_run")


func _check(ok: bool, message: String) -> void:
	checks += 1
	if not ok:
		failed = true
		push_error(message)


func _check_small_tank(node: MeshInstance3D, device: Dictionary) -> void:
	var panel: Node3D = node.get_node("Instruments")
	var reading: Dictionary = device.reading
	reading.capacity_m3 = 7.1251
	for row in [
		[0.00025, "0.25 L / 7.125 m³", "0.004%"],
		[0.00325, "3.25 L / 7.125 m³", "0.046%"],
		[1e-12, "<0.001 L / 7.125 m³", "<0.001%"],
		[0.0, "0.000 / 7.125 m³", "0.0%"],
		[1.0, "1.000 / 7.125 m³", "14.0%"],
	]:
		reading.volume_m3 = row[0]
		Instruments.sync_device(node, device)
		_check(panel.get_node("Volume").text == row[1], "world volume " + row[1])
		_check(panel.get_node("Quantity").text == "液量  " + row[2], "world percent " + row[2])
		for part in ["Volume", "Quantity"]:
			var label: Label3D = panel.get_node(part)
			var width := label.font.get_string_size(label.text, HORIZONTAL_ALIGNMENT_LEFT, -1, label.font_size).x
			_check(width * label.pixel_size * label.scale.x <= 0.311, "label fits " + label.text)
	for invalid in [{}, {"status": "idle", "volume_m3": 0.00025},
			{"status": "error", "volume_m3": 0.00025, "capacity_m3": 7.1251}]:
		device.reading = invalid
		Instruments.sync_device(node, device)
		_check(panel.get_node("Volume").text.is_empty() and panel.get_node("Quantity").text == "液量  无读数",
			"no stale world volume")
	device.reading = reading
	reading.capacity_m3 = 4.0


func _run() -> void:
	var node := MeshInstance3D.new()
	root.add_child(node)
	var sample := {"status": "idle", "volume_m3": 1.0, "capacity_m3": 4.0, "pressure_pa": 150000.0}
	var d := {"id": 42, "kind": KIND.TANK, "diameter": 2, "height": 3, "axis": 0, "reading": sample}
	Instruments.sync_device(node, d)
	if preload("res://src/app_config.gd").environment("V5") == "0":
		_check(node.get_child_count() == 0, "V4 must have no instruments")
		print("INSTRUMENT_CHECKS=", checks)
		node.free()
		quit(int(failed))
		return
	var panel: Node3D = node.get_node("Instruments")
	for part in panel.get_children():
		_check(part.visibility_range_end == 14.0 and part.visibility_range_end_margin == 1.0, "range and hysteresis")
	_check(panel.get_node("Tag").text.contains("#42"), "equipment identity")
	_check(panel.get_node("Quantity").text.contains("25.0%"), "liquid fraction")
	_check(is_equal_approx(panel.get_node("Liquid").scale.x, 0.075), "quarter fill")
	_check(panel.get_node("Pressure").text.contains("150.00 kPa"), "absolute pressure")
	_check(panel.get_node("Range").text.contains("200 kPa"), "display scale")
	_check_small_tank(node, d)
	var count := panel.get_child_count()
	sample.volume_m3 = 4.0
	sample.pressure_pa = 300000.0
	Instruments.sync_device(node, d)
	_check(panel == node.get_node("Instruments") and count == panel.get_child_count(), "reuse")
	_check(is_equal_approx(panel.get_node("Liquid").scale.x, 0.3), "full")
	_check(panel.get_node("Range").text.contains("400 kPa"), "new scale")
	sample.pressure_pa = null
	Instruments.sync_device(node, d)
	_check(
		not panel.get_node("Absolute").visible and panel.get_node("Range").text == "",
		"nil pressure"
	)
	_check(panel.get_node("Liquid").visible, "independent volume")
	sample.volume_m3 = -0.0
	Instruments.sync_device(node, d)
	_check(panel.get_node("Quantity").text.ends_with("  0.0%") and not panel.get_node("Volume").text.begins_with("-"),"empty storage")
	sample.status = "暂停：测试"
	Instruments.sync_device(node, d)
	_check(not panel.get_node("Liquid").visible and panel.get_node("Volume").text == "", "paused")
	_check(panel.get_node("Quantity").text.contains("暂停"), "diagnostic")
	for diameter in range(2, 7):
		d.diameter = diameter
		d.kind = KIND.VESSEL
		Instruments.sync_device(node, d)
		panel = node.get_node("Instruments")
		var centre := diameter * 0.5
		for side in [-0.175, 0.175]:
			var edge: Vector3 = panel.transform * Vector3(side, 0, 0.003)
			_check(edge.x > centre + 0.183 and edge.z < centre, "ladder clearance")
			_check(
				Vector2(edge.x - centre, edge.z - centre).length() < centre - 0.075,
				"shell envelope"
			)
	sample.status = "idle"
	sample.volume_m3 = 0.00025
	Instruments.sync_device(node, d)
	_check(panel.get_node("Volume").text == "0.000 / 4.000 m³"
		and panel.get_node("Quantity").text == "液量  0.0%", "sealed vessel format unchanged")
	d.kind = KIND.PUMP
	d.enabled = true
	d.reading = {"status": "idle", "flow_m3_s": 0.0}
	for axis in range(3):
		d.axis = axis
		Instruments.sync_device(node, d)
		_check(not is_instance_valid(panel), "same ID changed geometry")
		panel = node.get_node("Instruments")
		_check(panel.basis.y == Vector3.UP and panel.basis.z[axis] == 0, "upright side mount")
		_check(panel.get_node("Control").text == "已启用", "enabled")
		_check(panel.get_node("Flow").text == "无流量", "enabled is not flow")
	d.reading = {"status": "flowing", "flow_m3_s": -0.002}
	Instruments.sync_device(node, d)
	_check(panel.get_node("Flow").text == "-2.000 L/s", "signed flow")
	d.enabled = false
	d.reading = {}
	Instruments.sync_device(node, d)
	_check(panel.get_node("Control").text == "已关闭", "disabled")
	_check(panel.get_node("Flow").text == "无读数", "clear stale flow")
	d.kind = KIND.VALVE
	d.opening = 0.375
	d.reading = {"status": "暂停：测试", "flow_m3_s": 0.012}
	Instruments.sync_device(node, d)
	panel = node.get_node("Instruments")
	_check(panel.get_node("Flow").text == "已暂停", "paused stale flow")
	_check(panel.get_node("Control").text.contains("37.5%"), "valve setting")
	d.opening = 0.0
	Instruments.sync_device(node, d)
	_check(not panel.get_node("Setting").visible, "closed")
	d.kind = KIND.REFLUX_COLUMN
	Instruments.sync_device(node, d)
	panel = node.get_node("Instruments")
	_check(panel.has_node("Tag") and not panel.has_node("Flow"), "planning identity only")
	d.kind = KIND.PIPE
	Instruments.sync_device(node, d)
	_check(node.get_child_count() == 0, "no stale tag on a pipe")
	d.kind = KIND.PUMP
	Instruments.sync_device(node, d)
	panel = node.get_node("Instruments")
	node.queue_free()
	await process_frame
	_check(not is_instance_valid(panel), "disconnect cleanup")
	print("INSTRUMENT_CHECKS=", checks)
	quit(int(failed))
