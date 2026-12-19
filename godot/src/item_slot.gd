extends Control

const Palette = preload("res://src/interface_theme.gd")
const BLOCKS := {
	"exa:grass": Color("996e4b"), "exa:dirt": Color("996e4b"),
	"exa:stone": Color("93999d"), "exa:moss_stone": Color("858b83"),
	"exa:wood": Color("936338"), "exa:pine_wood": Color("674532"),
	"exa:birch_wood": Color("e0dac4"), "exa:leaves": Color("629259"),
	"exa:pine_leaves": Color("387560"), "exa:birch_leaves": Color("9bad52"),
	"exa:plank": Color("c49058"), "exa:chest": Color("be7a38"),
	"exa:sand": Color("e3c58c"), "exa:sandstone": Color("ce965b"),
	"exa:gravel": Color("928b83"), "exa:clay": Color("bc7861"),
	"exa:snow": Color("e2eff6"), "exa:ice": Color("84c8e2"),
	"exa:basalt": Color("515763"), "exa:coal_ore": Color("92989d"),
	"exa:iron_ore": Color("858c91"), "exa:copper_ore": Color("798488"),
}
const ORES := {
	"exa:coal_ore": Color("262830"),
	"exa:iron_ore": Color("f3ae75"),
	"exa:copper_ore": Color("58ebbc"),
}

signal activated(area: String, index: int, mouse_button: int, quick: bool)
signal dropped(area: String, index: int, payload: Dictionary)
var area := "player"
var index := 0
var item: Dictionary = {}
var payload: Dictionary = {}
var selected := false
var picked := false
var number := "":
	set(value):
		if number != value:
			number = value
			queue_redraw()
var _hovered := false
var _dragging := false

func _ready() -> void:
	custom_minimum_size = Vector2(52, 52)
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
	tooltip_text = "空槽位" if item.is_empty() else "%s × %d" % [item.name, item.quantity]
	if item.has("durability"):
		tooltip_text += "\n耐久 %d / %d   ·   #%s" % [item.durability, item.durability_max, item.instance_id.left(6)]
	if not item.is_empty():
		if item.get("mass_g", 0) and item.get("volume_ml", 0):
			tooltip_text += "\n%.2f kg   ·   %.2f L" % [item.mass_g / 1000.0, item.volume_ml / 1000.0]
		else:
			tooltip_text += "\n重量或体积未知"
	queue_redraw()

func _draw() -> void:
	var frame := Rect2(Vector2.ZERO, size)
	var fill := Palette.SURFACE if not item.is_empty() else Palette.INK
	var edge := Palette.MUTED if _hovered else Palette.BORDER
	if selected:
		fill = fill.lerp(Palette.ACCENT, 0.12)
		edge = Palette.ACCENT
	if _hovered:
		fill = fill.lightened(0.09)
	draw_rect(frame, Color(fill, 0.96))
	# A single logical pixel can vanish on alternate edges at fractional UI scales.
	draw_rect(frame.grow(-1), edge, false, 2)
	if selected:
		draw_rect(Rect2(size.x * 0.25, 2, size.x * 0.5, 2), Palette.ACCENT)
	if picked:
		draw_rect(frame.grow(-4), Palette.GOOD, false, 2)
	if not item.is_empty():
		_draw_stack(self, item, size)
	if _dragging:
		draw_rect(frame.grow(-2), Color(Palette.INK, 0.62))
	if not number.is_empty():
		var tint := Palette.ACCENT if selected else Palette.PAPER
		_text(self, number, Vector2(5, 15), 13, tint)

static func _text(c: Control, value: String, at: Vector2, px: int, tint: Color) -> void:
	var font := Palette.technical_font()
	c.draw_string_outline(font, at, value, HORIZONTAL_ALIGNMENT_LEFT, -1, px, 4, Palette.INK)
	c.draw_string(font, at, value, HORIZONTAL_ALIGNMENT_LEFT, -1, px, tint)

static func _draw_stack(c: Control, stack: Dictionary, extent: Vector2) -> void:
	draw_icon(c, stack, Rect2(extent * 0.5 - Vector2(18, 20), Vector2(36, 36)))
	if stack.has("durability"):
		var ratio := clampf(float(stack.durability) / maxi(1, stack.durability_max), 0, 1)
		var bar := Rect2(8, extent.y - 9, extent.x - 16, 3)
		c.draw_rect(bar, Palette.BORDER)
		bar.size.x *= ratio
		var tint := Palette.GOOD if ratio > 0.5 else Palette.ACCENT
		c.draw_rect(bar, Palette.DANGER if ratio <= 0.2 else tint)
	else:
		var count := str(stack.quantity)
		var width := Palette.technical_font().get_string_size(count, HORIZONTAL_ALIGNMENT_LEFT, -1, 15).x
		_text(c, count, extent - Vector2(width + 5, 5), 15, Palette.PAPER)

# Icons use a centered 36-unit grid, shared by the slot, preview and details.
static func draw_icon(canvas: Control, item_data: Dictionary, rect: Rect2) -> void:
	if item_data.is_empty() or not rect.has_area():
		return
	var key := str(item_data.get("item_id", ""))
	var zoom := minf(rect.size.x, rect.size.y) / 36.0
	canvas.draw_set_transform(rect.get_center(), 0, Vector2.ONE * zoom)
	if BLOCKS.has(key):
		_block(canvas, key, BLOCKS[key])
	elif key in ["exa:supplies", "exa:field_supplies"]:
		_supplies(canvas, key == "exa:field_supplies")
	elif key == "exa:crowbar":
		_crowbar(canvas)
	else:
		_equipment(canvas, key)
	canvas.draw_set_transform(Vector2.ZERO)

static func _block(c: Control, key: String, base: Color) -> void:
	var top := base.lightened(0.26)
	var log_block := key.ends_with("wood")
	if log_block:
		top = Color("e3ba7f")
	elif key in ["exa:grass", "exa:moss_stone"]:
		top = Color("8ab95a") if key == "exa:grass" else Color("809555")
	c.draw_colored_polygon(PackedVector2Array([
		Vector2(-16,-8), Vector2(0,-16), Vector2(16,-8), Vector2(0,0)
	]), top)
	if log_block:
		for r in [5, 10]:
			c.draw_polyline(PackedVector2Array([
				Vector2(-r,-8), Vector2(0,-8-r*0.5), Vector2(r,-8),
				Vector2(0,-8+r*0.5), Vector2(-r,-8)
			]), Color("a07246"), 1.2, true)
	for side in [-1, 1]:
		var face := base if side < 0 else base.darkened(0.28)
		var rise := Vector2(16 * side, -8)
		c.draw_colored_polygon(PackedVector2Array([
			Vector2.ZERO, rise, rise + Vector2(0,17), Vector2(0,17)
		]), face)
		if key in ["exa:plank", "exa:chest", "exa:sandstone", "exa:clay"]:
			for y in [5, 11]:
				var seam := Vector2(0, y)
				c.draw_line(seam, seam + rise, face.darkened(0.44), 1.5, true)
			if key == "exa:chest":
				c.draw_line(rise * 0.82, rise * 0.82 + Vector2(0,17), Palette.BORDER, 3)
				c.draw_line(Vector2(0,5), Vector2(0,5) + rise, Palette.INK, 2)
				if side < 0:
					c.draw_rect(Rect2(-10,-2,4,7), Palette.ACCENT)
		elif key == "exa:ice":
			for x in [4, 9]:
				c.draw_line(Vector2(x*side, 10-x), Vector2((x+4)*side, 3-x), Palette.PAPER, 1.5, true)
		elif log_block and key != "exa:birch_wood":
			for x in [3, 8, 13]:
				var start: Vector2 = rise * (x / 16.0) + Vector2(0, x % 4)
				c.draw_line(start, start + Vector2(0, 12), face.darkened(0.33), 2)
		else:
			for i in range(6):
				var p := rise * ((i % 3) * 0.31 + 0.18) + Vector2(0, 4 + (i * 7) % 11)
				var mark := face.lightened(0.18) if i % 2 else face.darkened(0.24)
				if ORES.has(key) and i % 2 == 0:
					c.draw_line(p - Vector2(2,0), p + Vector2(2,-2), ORES[key], 4, true)
				elif key == "exa:birch_wood":
					c.draw_rect(Rect2(p, Vector2(3,1.5)), Palette.BORDER)
				else:
					c.draw_circle(p, 1.9 if key.ends_with("leaves") or key == "exa:gravel" else 1, mark)
			if key in ["exa:grass", "exa:moss_stone"]:
				c.draw_line(Vector2(0,2), rise + Vector2(0,2), top.darkened(0.12), 4, true)
	c.draw_line(Vector2.ZERO, Vector2(0,17), Color(1,1,1,0.19), 1)

static func _supplies(c: Control, field: bool) -> void:
	var fabric := Color("638275") if field else Color("b78550")
	c.draw_rect(Rect2(-7,-14,14,8), Palette.MUTED, false, 3)
	c.draw_rect(Rect2(-15,-10,30,23), fabric.darkened(0.25))
	c.draw_rect(Rect2(-15,-10,30,10), fabric)
	for x in [-11, 7]:
		c.draw_rect(Rect2(x,-10,4,23), Palette.INK)
		c.draw_rect(Rect2(x,0,4,4), Palette.ACCENT)
	c.draw_rect(Rect2(-5,1,10,3), Palette.PAPER)
	if field:
		c.draw_rect(Rect2(-1.5,-2.5,3,10), Palette.PAPER)

static func _crowbar(c: Control) -> void:
	var hook := PackedVector2Array([
		Vector2(-15,14), Vector2(-10,12), Vector2(7,-12), Vector2(10,-14),
		Vector2(14,-13), Vector2(15,-9), Vector2(12,-5)
	])
	c.draw_polyline(hook, Palette.INK, 6, true)
	c.draw_polyline(hook, Color("abbcc4"), 4, true)
	c.draw_line(Vector2(-8,9), Vector2(6,-11), Palette.DANGER, 5, true)
	c.draw_line(Vector2(-9,8), Vector2(5,-12), Color("f3ac85"), 1.2, true)
	for n in range(4):
		var p := Vector2(-7,8) + Vector2(1.45,-2) * n
		c.draw_line(p - Vector2(2,1.4), p + Vector2(2,1.4), Palette.INK, 1.4, true)
	c.draw_line(Vector2(-16,14), Vector2(-13,13), Palette.INK, 1, true)

static func _equipment(c: Control, key: String) -> void:
	if key in ["exa:column","exa:reflux_column"]:
		c.draw_rect(Rect2(Vector2(-7,-13),Vector2(14,25)),Color("87969b"))
		_ellipse(c, Vector2(0,-13),Vector2(7,3),Palette.PAPER)
		_ellipse(c, Vector2(0,12),Vector2(7,3),Color("62757c"))
		c.draw_rect(Rect2(-6,-10,2,21),Color("aebdc3"))
		for level in [-7,-1,5]:
			c.draw_line(Vector2(-7,level),Vector2(7,level),Palette.ACCENT,2)
		c.draw_line(Vector2(-13,-1),Vector2(-7,-1),Palette.ACCENT,3)
		c.draw_line(Vector2(7,-10),Vector2(13,-10),Palette.PAPER,3)
		c.draw_line(Vector2(7,10),Vector2(13,10),Palette.PAPER,3)
		if key == "exa:reflux_column":
			c.draw_polyline(PackedVector2Array([Vector2(12,-10),Vector2(16,-10),Vector2(16,-3),Vector2(7,-3)]),Palette.GOOD,2)
	elif key in ["exa:condenser","exa:reboiler"]:
		var accent := Color("78b7cd") if key == "exa:condenser" else Color("d5a364")
		c.draw_rect(Rect2(Vector2(-13,-7),Vector2(26,14)),Color("87969b"))
		c.draw_rect(Rect2(-10,-6,20,12),Palette.BORDER)
		for level in [-4,0,4]:
			c.draw_line(Vector2(-10,level),Vector2(10,level),accent,2)
		c.draw_line(Vector2(-16,0),Vector2(-12,0),Palette.PAPER,4)
		c.draw_line(Vector2(12,0),Vector2(16,0),Palette.PAPER,4)
		c.draw_line(Vector2(-7,7),Vector2(-7,12),accent,3)
		c.draw_line(Vector2(7,7),Vector2(7,12),accent,3)
		if key == "exa:reboiler":
			c.draw_circle(Vector2(3,-7),6,accent)
			c.draw_line(Vector2(3,-7),Vector2(3,-13),accent,4)
	elif key == "exa:tee":
		c.draw_line(Vector2(-14,0),Vector2(14,0),Color("a8b5ba"),7)
		c.draw_line(Vector2.ZERO,Vector2(0,-14),Palette.GOOD,7)
		c.draw_circle(Vector2.ZERO,5,Color("62757c"))
		c.draw_line(Vector2(-5,-14),Vector2(5,-14),Palette.PAPER,3)
		for x in [-14,14]:
			c.draw_line(Vector2(x,-5),Vector2(x,5),Palette.PAPER,3)
	elif key == "exa:pipe_rack":
		for side in [-1,1]:
			c.draw_line(Vector2(12*side,-5),Vector2(12*side,10),Color("87969b"),3)
			c.draw_line(Vector2(8*side,10),Vector2(16*side,10),Palette.PAPER,3)
		c.draw_line(Vector2(-15,-3),Vector2(15,-3),Palette.ACCENT,4)
		c.draw_circle(Vector2(0,-9),6,Palette.PAPER)
		c.draw_circle(Vector2(0,-9),3,Color("3a484c"))
	elif key == "exa:heat_exchanger":
		c.draw_rect(Rect2(Vector2(-12,-10),Vector2(24,19)),Color("62757c"))
		for side in [-1,1]:
			var fluid := Color("78c2df") if side > 0 else Color("f3aa61")
			c.draw_line(Vector2(-15,4*side),Vector2(15,4*side),fluid,3)
			c.draw_line(Vector2(10*side,4*side),Vector2(5*side,0),fluid,2)
			c.draw_line(Vector2(10*side,4*side),Vector2(5*side,8*side),fluid,2)
	elif key == "exa:vessel":
		c.draw_rect(Rect2(Vector2(-10,-8),Vector2(20,16)),Color("87969b"))
		_ellipse(c, Vector2(0,-8),Vector2(10,6),Color("a8b5ba"))
		_ellipse(c, Vector2(0,8),Vector2(10,6),Color("62757c"))
		c.draw_line(Vector2(-10,0),Vector2(10,0),Palette.ACCENT,3)
		c.draw_circle(Vector2(0,-5),4,Palette.PAPER)
		c.draw_line(Vector2(0,-5),Vector2(2,-7),Palette.INK,2)
	elif key == "exa:tank":
		c.draw_rect(Rect2(Vector2(-11,-12),Vector2(22,23)),Color("87969b"))
		_ellipse(c, Vector2(0,-12),Vector2(11,4),Palette.PAPER)
		_ellipse(c, Vector2(0,11),Vector2(11,4),Color("62757c"))
		c.draw_rect(Rect2(-8,-7,4,15),Palette.INK)
		c.draw_rect(Rect2(-7,-2,2,9),Palette.GOOD)
		c.draw_line(Vector2(8,6),Vector2(16,6),Palette.PAPER,4)
	elif key in ["exa:pipe", "exa:pump", "exa:valve"]:
		c.draw_line(Vector2(-13,0),Vector2(13,0),Color("a8b5ba"),9)
		c.draw_line(Vector2(-12,-2),Vector2(12,-2),Palette.PAPER,2)
		c.draw_line(Vector2(-12,3),Vector2(12,3),Color("677e8a"),2)
		c.draw_line(Vector2(-12,-6),Vector2(-12,6),Color("62757c"),3)
		c.draw_line(Vector2(12,-6),Vector2(12,6),Color("62757c"),3)
		if key == "exa:pump":
			c.draw_rect(Rect2(-10,10,20,3),Palette.MUTED)
			c.draw_circle(Vector2.ZERO,11,Palette.GOOD)
			c.draw_circle(Vector2.ZERO,9,Color("395a50"))
			for x in [-5,5]:
				for y in [-5,5]:
					c.draw_circle(Vector2(x,y),1,Palette.PAPER)
			c.draw_colored_polygon(PackedVector2Array([Vector2(-3,-5),Vector2(5,0),Vector2(-3,5)]),Color("ced9d4"))
		elif key == "exa:valve":
			c.draw_colored_polygon(PackedVector2Array([Vector2(-8,-7),Vector2.ZERO,Vector2(-8,7)]),Color("b18a54"))
			c.draw_colored_polygon(PackedVector2Array([Vector2(8,-7),Vector2(8,7),Vector2.ZERO]),Color("b18a54"))
			c.draw_line(Vector2.ZERO,Vector2(0,-11),Color("c5b091"),2)
			_ellipse(c, Vector2(0,-11),Vector2(9,4),Palette.DANGER)
			_ellipse(c, Vector2(0,-11),Vector2(6,1.5),Palette.INK)
			c.draw_circle(Vector2(0,-11),2,Palette.PAPER)
	else:
		c.draw_circle(Vector2.ZERO, 14, Palette.BORDER)
		c.draw_arc(Vector2.ZERO, 14, 0, TAU, 32, Palette.MUTED, 2, true)
		_text(c, "?", Vector2(-6,7), 22, Palette.PAPER)

static func _ellipse(c: Control, center: Vector2, radius: Vector2, color: Color) -> void:
	var points := PackedVector2Array()
	for i in range(20):
		var angle := TAU * i / 20.0
		points.append(center+Vector2(cos(angle),sin(angle))*radius)
	c.draw_colored_polygon(points,color)

func _gui_input(event: InputEvent) -> void:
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
