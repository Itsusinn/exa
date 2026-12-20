extends RefCounted
## Revision-driven, local to the equipment mesh. Only immutable drawing resources
## are shared. All measurements and node lifetimes belong to the current device.
const KIND = preload("res://src/industry_models.gd").Kind
const Palette = preload("res://src/interface_theme.gd")
const STATUS_LABELS := {"disconnected":"未连通","closed":"已隔离","flowing":"输送中","idle":"静止"}
enum Sample { MISSING, PAUSED, LIVE }
const TAGS := {
	KIND.TANK: "TK  常压罐",
	KIND.VESSEL: "V  密闭罐",
	KIND.PUMP: "P  输送泵",
	KIND.VALVE: "FV  调节阀",
	KIND.COLUMN: "T  规划塔",
	KIND.REFLUX_COLUMN: "TR  规划回流塔",
	KIND.HEAT_EXCHANGER: "E  双流换热器",
	KIND.CONDENSER: "C  冷凝器",
	KIND.REBOILER: "RB  再沸器",
}
const STEEL := Color("889499")
const GRAPHITE := Color("152026")
const GOLD := Color("efc374")
const LIVE := Color("86e0b5")
const WHITE := Color("eef4ed")
static var _enabled := preload("res://src/app_config.gd").environment("V5") != "0"
static var _boxes := {}


# Single adapter for legacy status strings. Unknown diagnostics cannot
# authorize numeric telemetry, even if the snapshot still contains values.
static func sample_state(status: String) -> Sample:
	if STATUS_LABELS.has(status): return Sample.LIVE
	if status.begins_with("暂停"): return Sample.PAUSED
	return Sample.MISSING

## True when a dynamic face was refreshed. The panel owns its last scalar
## inputs so replacing the shape also invalidates readings, even for reused IDs.
static func sync_device(node: MeshInstance3D, device: Dictionary) -> bool:
	if not _enabled:
		return false
	var panel := node.get_node_or_null("Instruments") as Node3D
	var kind: int = device.kind
	var shape := [
		kind, device.get("axis", 0), device.get("diameter", 2), device.get("height", 3), device.id
	]
	if panel != null and panel.get_meta("shape") != shape:
		panel.free()
		panel = null
	if not TAGS.has(kind):
		return false
	var tank := kind in [KIND.TANK, KIND.VESSEL]
	var inline_device := kind in [KIND.PUMP, KIND.VALVE]
	if panel == null:
		panel = Node3D.new()
		panel.name = "Instruments"
		panel.set_meta("shape", shape)
		node.add_child(panel)
		_mount(panel, device)
		_build(panel, device, tank, inline_device)
	if not (tank or inline_device):
		return false
	var reading: Dictionary = device.get("reading", {})
	var status := str(reading.get("status", ""))
	var sample := sample_state(status)
	var missing := "已暂停" if sample == Sample.PAUSED else "无读数"
	if sample != Sample.LIVE:
		reading = {}
	# Telemetry may change independently of the control revision. Never retain
	# a mutable reading dictionary or key this cache on the revision alone.
	var inputs: Array
	if tank:
		inputs = [missing, reading.get("volume_m3"), reading.get("capacity_m3"), reading.get("pressure_pa")]
	else:
		var setting: Variant = device.get("enabled" if kind == KIND.PUMP else "opening")
		inputs = [missing, typeof(setting), setting, reading.get("flow_m3_s")]
	if panel.has_meta("inputs") and panel.get_meta("inputs") == inputs:
		return false
	panel.set_meta("inputs", inputs)
	if tank:
		_tank(panel, kind, reading, missing)
	else:
		_inline(panel, device, reading, missing)
	return true


static func _mount(panel: Node3D, device: Dictionary) -> void:
	var kind: int = device.kind
	var normal := Vector3.FORWARD
	if kind in [KIND.PUMP, KIND.VALVE]:
		# Keep text upright even on vertical pipe runs. For Z runs the local
		# handwheel points +X. Use the opposite cheek, clear of both flanges.
		if device.axis != 0:
			normal = Vector3.LEFT
		var offset := 0.294 if kind == KIND.PUMP else 0.207
		if device.axis == 2:
			offset = 0.296 if kind == KIND.PUMP else 0.235
		panel.position = Vector3.ONE * 0.5 + normal * offset
	elif kind == KIND.HEAT_EXCHANGER:
		panel.position = Vector3(1, 0.5, 0.205)
	elif kind in [KIND.CONDENSER, KIND.REBOILER]:
		panel.position = Vector3(1.5, 1.0, 0.83 if kind == KIND.CONDENSER else 0.78)
	else:
		# Tangent to the shell, +X of the ladder (half width .183), above
		# the existing dial at y=1.10. Keep column tags below the tray bands.
		var centre := float(device.diameter) * 0.5
		var radius := centre - 0.13
		var angle := asin(0.48 / radius)
		normal = Vector3(sin(angle), 0, -cos(angle))
		var y := 1.31 if kind in [KIND.COLUMN, KIND.REFLUX_COLUMN] else 1.61
		panel.position = Vector3(centre, y, centre) + normal * (radius + 0.010)
	var reach := 0.0
	match kind:
		KIND.HEAT_EXCHANGER:
			reach = 0.064
		KIND.CONDENSER, KIND.REBOILER:
			reach = 0.035
		KIND.PUMP:
			reach = 0.035 if device.axis != 2 else 0.0
		KIND.VALVE:
			reach = 0.05
	if reach > 0:
		_box(panel, "Shoe", Vector3(0.09, 0.055, reach), Vector3(0, 0, -reach * 0.5), STEEL)
	panel.basis = Basis(Vector3.UP.cross(normal), Vector3.UP, normal)


static func _install(panel: Node3D, part: GeometryInstance3D, title: String, pos: Vector3) -> void:
	part.name = title
	part.position = pos
	part.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	part.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
	part.visibility_range_end = 14.0
	part.visibility_range_end_margin = 1.0
	panel.add_child(part)


static func _box(panel: Node3D, title: String, size: Vector3, pos: Vector3, color: Color) -> void:
	if not _boxes.has(color):
		var paint := StandardMaterial3D.new()
		paint.albedo_color = color
		if color == STEEL:
			paint.metallic = 0.72
			paint.roughness = 0.38
		else:
			paint.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		var mesh := BoxMesh.new()
		mesh.size = Vector3.ONE
		mesh.material = paint
		_boxes[color] = mesh
	var part := MeshInstance3D.new()
	part.mesh = _boxes[color]
	part.scale = size
	_install(panel, part, title, pos)


static func _label(panel: Node3D, title: String, y: float, height: float, color: Color) -> void:
	var label := Label3D.new()
	label.font = Palette.body_font()
	label.font_size = 48
	label.pixel_size = height / 48.0
	label.outline_size = 0
	label.modulate = color
	label.double_sided = false
	label.alpha_cut = Label3D.ALPHA_CUT_DISCARD
	_install(panel, label, title, Vector3(0, y, 0.0015))


static func _write(label: Label3D, value: String) -> void:
	if label.text == value:
		return
	label.text = value
	var width := label.font.get_string_size(value, HORIZONTAL_ALIGNMENT_LEFT, -1, 48).x
	label.scale = Vector3.ONE * minf(1.0, 0.31 / (maxf(width, 1.0) * label.pixel_size))


static func _build(panel: Node3D, device: Dictionary, tank: bool, controls: bool) -> void:
	var h := 0.51 if tank else (0.22 if controls else 0.105)
	var depth := 0.004 if controls else 0.012
	_box(panel, "Rim", Vector3(0.35, h, depth), Vector3(0, 0, -depth * 0.5), STEEL)
	_box(panel, "Face", Vector3(0.338, h - 0.012, 0.001), Vector3.ZERO, GRAPHITE)
	_label(panel, "Tag", h * 0.5 - 0.05, 0.043, GOLD)
	_write(panel.get_node("Tag"), "%s  #%d" % [TAGS[device.kind], device.id])
	if tank:
		_label(panel, "Quantity", 0.129, 0.043, WHITE)
		_label(panel, "Volume", 0.068, 0.032, WHITE)
		_label(panel, "Pressure", -0.084, 0.04, WHITE)
		_label(panel, "Range", -0.153, 0.031, GOLD)
		_track(panel, "Liquid", 0.012, LIVE)
		_track(panel, "Absolute", -0.207, GOLD)
	elif controls:
		_label(panel, "Control", 0.005, 0.037, WHITE)
		_label(panel, "Flow", -0.049, 0.036, WHITE)
		_track(panel, "Setting", -0.088, GOLD)


static func _track(panel: Node3D, title: String, y: float, color: Color) -> void:
	_box(panel, title + "Track", Vector3(0.30, 0.012, 0.001), Vector3(0, y, 0.0012), STEEL)
	_box(panel, title, Vector3(0.30, 0.012, 0.001), Vector3(0, y, 0.0024), color)


static func _fill(bar: MeshInstance3D, fraction: float) -> void:
	bar.visible = fraction > 0
	if bar.visible:
		bar.scale.x = 0.30 * fraction
		bar.position.x = (fraction - 1.0) * 0.15


static func _number(value: Variant) -> bool:
	return (value is float or value is int) and is_finite(float(value))


static func liquid_ratio(reading: Dictionary) -> float:
	var capacity: Variant = reading.get("capacity_m3")
	var volume: Variant = reading.get("volume_m3")
	if not _number(capacity) or not _number(volume):
		return -1.0
	if capacity <= 0 or volume < 0 or volume > capacity:
		return -1.0
	return absf(volume) / capacity


static func tank_amount(value: float) -> String:
	return "<0.001" if value > 0 and value < 0.001 else String.num(value, 3)


static func liquid_percent(kind: int, fraction: float) -> String:
	var percent := fraction * 100.0
	if kind == KIND.TANK and percent > 0 and percent < 0.1:
		return tank_amount(percent) + "%"
	return "%.1f%%" % percent


static func _tank(panel: Node3D, kind: int, reading: Dictionary, missing: String) -> void:
	# This fraction is not a measured surface elevation in the decorative shell.
	var fraction := liquid_ratio(reading)
	var amount := ""
	if fraction >= 0:
		var volume := absf(reading.volume_m3)
		if kind == KIND.TANK and volume > 0 and volume < 0.01:
			amount = "%s L / %.3f m³" % [tank_amount(volume * 1000.0), reading.capacity_m3]
		else:
			amount = "%.3f / %.3f m³" % [volume, reading.capacity_m3]
	_write(
		panel.get_node("Quantity"),
		"液量  " + (liquid_percent(kind, fraction) if fraction >= 0 else missing)
	)
	_write(panel.get_node("Volume"), amount)
	_fill(panel.get_node("Liquid"), fraction)
	var pressure: Variant = reading.get("pressure_pa")
	var value := missing
	var legend := ""
	var ratio := -1.0
	if _number(pressure) and pressure >= 0:
		var kpa := float(pressure) / 1000.0
		# Display auto-range only. No design pressure or safety limit is supplied.
		var ceiling := 100.0
		while ceiling < kpa:
			ceiling *= 2.0
		ratio = kpa / ceiling
		value = "%.2f kPa" % kpa
		legend = "显示 0–%.0f kPa" % ceiling
	_write(panel.get_node("Pressure"), "绝压  " + value)
	_write(panel.get_node("Range"), legend)
	_fill(panel.get_node("Absolute"), ratio)


static func _inline(
	panel: Node3D, device: Dictionary, reading: Dictionary, missing: String
) -> void:
	var setting := -1.0
	var control := "设置未知"
	if device.kind == KIND.PUMP:
		if device.get("enabled") is bool:
			setting = 1.0 if device.enabled else 0.0
			control = "已启用" if device.enabled else "已关闭"
	elif _number(device.get("opening")) and device.opening >= 0 and device.opening <= 1:
		setting = device.opening
		control = "开度  %.1f%%" % (100.0 * setting)
	_write(panel.get_node("Control"), control)
	_fill(panel.get_node("Setting"), setting)
	var flow: Variant = reading.get("flow_m3_s")
	var label: Label3D = panel.get_node("Flow")
	label.modulate = LIVE if _number(flow) and flow != 0 else WHITE
	_write(label, flow_text(flow, missing, "无流量"))


static func flow_text(flow: Variant, missing: String, zero := "0.000 L/s") -> String:
	var feedback := missing
	var moving: bool = _number(flow) and flow != 0
	if moving:
		var rate := float(flow) * 1000.0
		feedback = "%+.3f L/s" % rate
		if absf(rate) < 0.0005:
			feedback = ("+" if rate > 0 else "−") + "<0.0005 L/s"
	elif _number(flow):
		feedback = zero
	return feedback
