extends RefCounted

## Shared by the HUD, menus and equipment. Only readings use the fixed-width face.
const INK := Color("141c1d")
const SURFACE := Color("232e30")
const PAPER := Color("f1f0e9")
const MUTED := Color("adbcbb")
const ACCENT := Color("e2b772")
const GOOD := Color("8acbae")
const DANGER := Color("fa9984")
const BLUE := GOOD
const BORDER := Color("465654")
const HOVER := Color("31413f")

const CAPTION := 14
const BODY := 16
const EMPHASIS := 20
const TITLE := 24
const HEADLINE := 32
const GAP := 8
const INSET := 16
const PRIMARY := &"PrimaryAction"
const QUIET := &"QuietAction"
const STOP := &"StopAction"
const HEADING := &"PanelHeading"
const NOTE := &"Caption"
const VALUE := &"Reading"

static var _body: SystemFont
static var _display: SystemFont
static var _technical: SystemFont

static func body_font() -> SystemFont:
	if _body == null:
		_body = SystemFont.new()
		_body.font_names = PackedStringArray([
			"Microsoft YaHei UI", "Microsoft YaHei", "PingFang SC",
			"Noto Sans CJK SC", "Source Han Sans SC", "Segoe UI", "sans-serif"
		])
	return _body

static func display_font() -> SystemFont:
	if _display == null:
		_display = SystemFont.new()
		_display.font_names = body_font().font_names
		_display.font_weight = 600
	return _display

static func technical_font() -> SystemFont:
	if _technical == null:
		_technical = SystemFont.new()
		_technical.font_names = PackedStringArray([
			"Cascadia Mono", "Consolas", "Menlo", "DejaVu Sans Mono", "monospace"
		])
		_technical.fallbacks = [body_font()]
	return _technical

static func box(color: Color, margin: int = INSET) -> StyleBoxFlat:
	var style := StyleBoxFlat.new()
	style.bg_color = color
	style.set_corner_radius_all(3)
	style.content_margin_left = margin
	style.content_margin_right = margin
	style.content_margin_top = margin
	style.content_margin_bottom = margin
	return style

static func caption_plate() -> StyleBoxFlat:
	var plate := box(Color(INK, 0.91), 5)
	plate.content_margin_left = 12
	plate.content_margin_right = 12
	return plate

static func _frame(color: Color, edge: Color, margin: int) -> StyleBoxFlat:
	var style := box(color, margin)
	style.set_border_width_all(1)
	style.border_color = edge
	return style

static func _label(theme: Theme, role: StringName, face: Font, pixels: int, color: Color) -> void:
	theme.set_type_variation(role, "Label")
	theme.set_font("font", role, face)
	theme.set_font_size("font_size", role, pixels)
	theme.set_color("font_color", role, color)

static func _action(theme: Theme, role: StringName, fill: Color, edge: Color, hover: Color, ink: Color) -> void:
	theme.set_type_variation(role, "Button")
	theme.set_stylebox("normal", role, _frame(fill, edge, GAP))
	theme.set_stylebox("hover", role, _frame(hover, hover, GAP))
	theme.set_stylebox("pressed", role, _frame(hover.darkened(0.16), edge, GAP))
	for state in ["font_color", "font_hover_color", "font_focus_color", "font_pressed_color"]:
		theme.set_color(state, role, ink)

static func create() -> Theme:
	var result := Theme.new()
	result.default_font = body_font()
	result.default_font_size = BODY
	_label(result, HEADING, display_font(), TITLE, PAPER)
	_label(result, NOTE, body_font(), CAPTION, MUTED)
	_label(result, VALUE, technical_font(), EMPHASIS, PAPER)
	for type in ["Label", "TooltipLabel", "RichTextLabel"]:
		result.set_color("font_color", type, PAPER)
	result.set_color("default_color", "RichTextLabel", PAPER)
	result.set_stylebox("panel", "TooltipPanel", _frame(INK, BORDER, GAP))
	result.set_font_size("font_size", "TooltipLabel", CAPTION)
	var panel := _frame(Color(INK, 0.98), BORDER, INSET)
	panel.shadow_color = Color(0, 0, 0, 0.32)
	panel.shadow_size = 12
	panel.shadow_offset = Vector2(0, 4)
	result.set_stylebox("panel", "PanelContainer", panel)
	for type in ["HBoxContainer", "VBoxContainer"]:
		result.set_constant("separation", type, GAP)

	var focus := _frame(Color.TRANSPARENT, ACCENT, 0)
	focus.set_border_width_all(2)
	_action(result, PRIMARY, ACCENT, ACCENT, Color("f6ce8e"), INK)
	result.set_font("font", PRIMARY, display_font())
	var bright_focus := focus.duplicate() as StyleBoxFlat
	bright_focus.border_color = INK
	bright_focus.set_border_width_all(3)
	bright_focus.draw_center = false
	bright_focus.set_expand_margin_all(-2)
	result.set_stylebox("focus", PRIMARY, bright_focus)
	_action(result, QUIET, Color.TRANSPARENT, Color.TRANSPARENT, HOVER, PAPER)
	_action(result, STOP, Color("392725"), Color("975b4d"), Color("58332c"), DANGER)
	for type in ["Button", "CheckButton", "OptionButton", "CheckBox"]:
		result.set_stylebox("normal", type, _frame(SURFACE, BORDER, GAP))
		result.set_stylebox("hover", type, _frame(HOVER, MUTED, GAP))
		result.set_stylebox("pressed", type, _frame(INK, ACCENT, GAP))
		result.set_stylebox("hover_pressed", type, _frame(SURFACE, ACCENT, GAP))
		result.set_stylebox("disabled", type, _frame(INK, SURFACE, GAP))
		result.set_stylebox("focus", type, focus)
		result.set_color("font_color", type, PAPER)
		result.set_color("font_disabled_color", type, MUTED)
		for state in ["hover", "focus", "pressed", "hover_pressed"]:
			result.set_color("font_%s_color" % state, type, ACCENT)
	for type in ["LineEdit", "TextEdit"]:
		result.set_stylebox("normal", type, _frame(Color("0d1516"), BORDER, GAP))
		result.set_stylebox("focus", type, focus)
		result.set_stylebox("read_only", type, _frame(SURFACE, BORDER, GAP))
		result.set_color("font_color", type, PAPER)
		result.set_color("font_placeholder_color", type, MUTED)
		result.set_color("caret_color", type, ACCENT)
		result.set_color("selection_color", type, Color(ACCENT, 0.32))
	for type in ["Tree", "RichTextLabel", "HSlider"]:
		result.set_stylebox("focus", type, focus)
	var track := box(Color(INK, 0.7), 5)
	result.set_stylebox("scroll", "VScrollBar", track)
	for state in ["grabber", "grabber_highlight", "grabber_pressed"]:
		result.set_stylebox(state, "VScrollBar", box(MUTED if state == "grabber" else ACCENT, 4))
	result.set_stylebox("slider", "HSlider", box(BORDER, 4))
	result.set_stylebox("grabber_area", "HSlider", box(GOOD, 4))
	result.set_stylebox("grabber_area_highlight", "HSlider", box(ACCENT, 4))
	return result
