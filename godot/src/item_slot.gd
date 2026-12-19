extends Control

const Palette = preload("res://src/interface_theme.gd")
const Icons = preload("res://src/item_icons.gd")
const Display = preload("res://src/item_display.gd")
const BLOCKS := Icons.BLOCKS
const ORES := Icons.ORES

signal activated(area: String, index: int, mouse_button: int, quick: bool)
signal dropped(area: String, index: int, payload: Dictionary)
var area := "player"
var index := 0
var item: Dictionary = {}
var payload: Dictionary = {}
var selected := false
var picked := false
var on_hud := false
var number := "":
	set(value):
		if number != value:
			number = value
			queue_redraw()
var _hovered := false
var _dragging := false
var matches := true:
	set(value):
		if value != matches:
			matches = value
			queue_redraw()

func _ready() -> void:
	custom_minimum_size = Vector2(56, 56) if on_hud else Vector2(52, 52)
	if on_hud: return
	focus_mode = Control.FOCUS_ALL
	focus_entered.connect(queue_redraw)
	focus_exited.connect(queue_redraw)
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	mouse_entered.connect(_hover.bind(true))
	mouse_exited.connect(_hover.bind(false))

func _hover(value: bool) -> void:
	_hovered = value
	queue_redraw()

func _notification(what: int) -> void:
	if what == NOTIFICATION_DRAG_END and _dragging:
		_dragging = false
		queue_redraw()

func update_slot(value: Dictionary, active: bool, chosen: bool, data: Dictionary) -> void:
	payload = data
	if item == value and selected == active and picked == chosen:
		return
	item = value
	selected = active
	picked = chosen
	tooltip_text = "空位" if item.is_empty() else "%s × %d" % [Display.item_name(item), item.quantity]
	if item.has("durability"):
		tooltip_text += "\n耐久 %d / %d   ·   #%s" % [item.durability, item.durability_max, item.instance_id.left(6)]
	if not item.is_empty():
		tooltip_text += "\n重量 %s   体积 %s" % [Display.reading(item,"mass_g","kg"), Display.reading(item,"volume_ml","L")]
	queue_redraw()

func _draw() -> void:
	var frame := Rect2(Vector2.ZERO, size)
	# Passive slots share a rail. Only interactive cells need a hit area.
	if not on_hud:
		draw_rect(frame, Palette.HOVER if _hovered else Palette.SURFACE)
		if _hovered:
			draw_rect(frame.grow(-1), Palette.MUTED, false, 2)
	elif not item.is_empty():
		draw_rect(frame, Color(Palette.SURFACE, 0.52))
	if selected:
		draw_rect(frame, Color(Palette.ACCENT, 0.16))
		draw_rect(Rect2(0, 0, size.x, 3), Palette.ACCENT)
	if picked:
		draw_rect(frame.grow(-1), Palette.GOOD, false, 3)
	if not item.is_empty():
		_draw_stack(self, item, size)
		if not matches and not (_hovered or has_focus() or picked):
			draw_rect(frame.grow(-3), Color(Palette.INK, 0.62))
	if _dragging:
		draw_rect(frame.grow(-2), Color(Palette.INK, 0.62))
	if not number.is_empty():
		if selected:
			draw_rect(Rect2(0, 0, 17, 18), Palette.ACCENT)
			draw_string(Palette.technical_font(), Vector2(4, 14), number, HORIZONTAL_ALIGNMENT_LEFT, -1, Palette.CAPTION, Palette.INK)
		else:
			_text(self, number, Vector2(4, 14), Palette.CAPTION, Palette.MUTED)

	# Keep keyboard focus outside the selected stack and active hotkey markers.
	if not on_hud and has_focus():
		draw_rect(frame.grow(1), Palette.PAPER, false, 2)

static func _text(c: Control, value: String, at: Vector2, px: int, tint: Color) -> void:
	var font := Palette.technical_font()
	c.draw_string_outline(font, at, value, HORIZONTAL_ALIGNMENT_LEFT, -1, px, 4, Palette.INK)
	c.draw_string(font, at, value, HORIZONTAL_ALIGNMENT_LEFT, -1, px, tint)

static func is_worn(stack: Dictionary) -> bool:
	return stack.has("durability") and stack.durability <= stack.durability_max * 0.2

static func condition_color(stack: Dictionary) -> Color:
	if is_worn(stack): return Palette.DANGER
	return Palette.ACCENT if stack.durability <= stack.durability_max * 0.5 else Palette.GOOD

static func _draw_stack(c: Control, stack: Dictionary, extent: Vector2) -> void:
	var side := extent.y - 16
	draw_icon(c, stack, Rect2((extent - Vector2.ONE * side) * 0.5, Vector2.ONE * side))
	if stack.has("durability"):
		var ratio := clampf(float(stack.durability) / maxi(1, stack.durability_max), 0, 1)
		var bar := Rect2(6, extent.y - 7, extent.x - 12, 4)
		c.draw_rect(bar.grow(1), Palette.INK)
		c.draw_rect(bar, Palette.BORDER)
		var tint := condition_color(stack)
		if ratio > 0:
			bar.size.x = maxf(2.0, bar.size.x * ratio)
			c.draw_rect(bar, tint)
		if is_worn(stack):
			_text(c, str(stack.durability), Vector2(extent.x - 21, extent.y - 10), Palette.CAPTION, tint)
	else:
		var count := str(stack.quantity)
		# The tooltip and details retain the exact stack count.
		if count.length() > 5: count = "99999+"
		var pixels := Palette.CAPTION if count.length() > 4 else Palette.BODY
		var width := Palette.technical_font().get_string_size(count, HORIZONTAL_ALIGNMENT_LEFT, -1, pixels).x
		_text(c, count, extent - Vector2(width + 3, 4), pixels, Palette.PAPER)

static func draw_icon(canvas: Control, item_data: Dictionary, rect: Rect2) -> void:
	Icons.draw_icon(canvas, item_data, rect)

func _gui_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo and event.keycode in [KEY_ENTER, KEY_KP_ENTER, KEY_SPACE]:
		activated.emit(area,index,MOUSE_BUTTON_RIGHT if event.keycode == KEY_SPACE else MOUSE_BUTTON_LEFT,event.shift_pressed)
		accept_event()
	if event is InputEventMouseButton and event.pressed and event.button_index in [MOUSE_BUTTON_LEFT,MOUSE_BUTTON_RIGHT]:
		activated.emit(area,index,event.button_index,event.shift_pressed)
		accept_event()

func _get_drag_data(_position: Vector2) -> Variant:
	if item.is_empty() or payload.is_empty(): return null
	var preview := Control.new()
	preview.mouse_filter = Control.MOUSE_FILTER_IGNORE
	preview.size = Vector2(52, 52)
	var stack := item.duplicate()
	stack.quantity = payload.quantity
	preview.draw.connect(func() -> void:
		var frame := Rect2(Vector2.ZERO, preview.size)
		preview.draw_rect(frame, Color(Palette.INK, 0.94))
		preview.draw_rect(frame.grow(-1), Palette.GOOD, false, 2)
		_draw_stack(preview, stack, preview.size)
	)
	_dragging = true
	queue_redraw()
	set_drag_preview(preview)
	return payload.duplicate(true)

func _can_drop_data(_position: Vector2, data: Variant) -> bool:
	return data is Dictionary and data.get("kind","") == "inventory_stack"

func _drop_data(_position: Vector2, data: Variant) -> void:
	dropped.emit(area,index,data)
