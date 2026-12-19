extends RefCounted

const INK := Color("171c20")
const SURFACE := Color("242b30")
const PAPER := Color("e8e9e5")
const MUTED := Color("98a4aa")
const ACCENT := Color("d8ae65")
const GOOD := Color("79b89b")
const DANGER := Color("d96c60")
const BLUE := GOOD
const BORDER := Color("475159")
const HOVER := Color("323c43")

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

static func box(color: Color, margin: int = 16) -> StyleBoxFlat:
	var style := StyleBoxFlat.new()
	style.bg_color = color
	style.set_corner_radius_all(4)
	style.content_margin_left = margin
	style.content_margin_right = margin
	style.content_margin_top = margin
	style.content_margin_bottom = margin
	return style

static func _frame(color: Color, edge: Color, margin: int) -> StyleBoxFlat:
	var style := box(color, margin)
	style.set_border_width_all(1)
	style.border_color = edge
	return style

static func create() -> Theme:
	var result := Theme.new()
	result.default_font = body_font()
	result.default_font_size = 16
	for type in ["Label", "TooltipLabel", "RichTextLabel"]:
		result.set_color("font_color", type, PAPER)
	result.set_color("default_color", "RichTextLabel", PAPER)
	result.set_stylebox("panel", "TooltipPanel", _frame(INK, BORDER, 8))
	result.set_font_size("font_size", "TooltipLabel", 14)
	var panel := _frame(Color(INK, 0.97), BORDER, 16)
	panel.shadow_color = Color(0, 0, 0, 0.32)
	panel.shadow_size = 12
	panel.shadow_offset = Vector2(0, 4)
	result.set_stylebox("panel", "PanelContainer", panel)
	for type in ["HBoxContainer", "VBoxContainer"]:
		result.set_constant("separation", type, 4)

	var focus := _frame(Color.TRANSPARENT, ACCENT, 0)
	focus.set_border_width_all(2)
	for type in ["Button", "CheckButton", "OptionButton", "CheckBox"]:
		result.set_stylebox("normal", type, _frame(SURFACE, BORDER, 8))
		result.set_stylebox("hover", type, _frame(HOVER, MUTED, 8))
		result.set_stylebox("pressed", type, _frame(INK, ACCENT, 8))
		result.set_stylebox("hover_pressed", type, _frame(SURFACE, ACCENT, 8))
		result.set_stylebox("disabled", type, _frame(INK, SURFACE, 8))
		result.set_stylebox("focus", type, focus)
		result.set_color("font_color", type, PAPER)
		result.set_color("font_disabled_color", type, MUTED)
		for state in ["hover", "focus", "pressed", "hover_pressed"]:
			result.set_color("font_%s_color" % state, type, ACCENT)
	for type in ["LineEdit", "TextEdit"]:
		result.set_stylebox("normal", type, _frame(INK, BORDER, 8))
		result.set_stylebox("focus", type, focus)
		result.set_stylebox("read_only", type, _frame(SURFACE, BORDER, 8))
		result.set_color("font_color", type, PAPER)
		result.set_color("font_placeholder_color", type, MUTED)
		result.set_color("caret_color", type, ACCENT)
		result.set_color("selection_color", type, Color(ACCENT, 0.32))
	result.set_stylebox("slider", "HSlider", box(BORDER, 4))
	result.set_stylebox("grabber_area", "HSlider", box(GOOD, 4))
	result.set_stylebox("grabber_area_highlight", "HSlider", box(ACCENT, 4))
	return result
