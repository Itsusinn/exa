extends RefCounted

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
# Small front elevations for the inventory and held miniatures, in icon units.
const TIMBER := Color("c18a56")
const FURNITURE := {
	"exa:furniture/bed": [[-15,-8,3,20,TIMBER],[12,3,3,9,TIMBER],[-12,2,24,5,TIMBER],[-12,-4,24,6,Color("49899d")],[-11,-8,8,4,Color.IVORY]],
	"exa:furniture/table": [[-14,-9,28,5,TIMBER],[-12,-4,4,17,TIMBER],[8,-4,4,17,TIMBER]],
	"exa:furniture/chair": [[-10,-15,20,12,TIMBER],[-11,0,22,4,TIMBER],[-10,-3,3,3,TIMBER],[7,-3,3,3,TIMBER],[-10,4,3,10,TIMBER],[7,4,3,10,TIMBER]],
	"exa:furniture/cabinet": [[-14,-13,28,26,Color("684530")],[-12,-11,11,22,TIMBER],[1,-11,11,22,TIMBER],[-5,-2,2,5,Color.IVORY],[3,-2,2,5,Color.IVORY]],
	"exa:furniture/shelf": [[-14,-14,3,28,Color("92a5af")],[11,-14,3,28,Color("92a5af")],[-11,-14,22,3,TIMBER],[-11,-6,22,3,TIMBER],[-11,3,22,3,TIMBER],[-11,11,22,3,TIMBER]],
	"exa:furniture/medical_cabinet": [[-11,-14,22,28,Color.IVORY],[-7,-2,14,4,Color("278575")],[-2,-7,4,14,Color("278575")]],
	"exa:furniture/toolbox": [[-7,-11,14,3,Color("92a5af")],[-7,-8,3,4,Color("92a5af")],[4,-8,3,4,Color("92a5af")],[-15,-4,30,15,Color("b94824")],[-15,-4,30,4,Color("92a5af")],[-3,0,6,4,Color.IVORY]],
}
const ORES := {
	"exa:coal_ore": Color("262830"),
	"exa:iron_ore": Color("f3ae75"),
	"exa:copper_ore": Color("58ebbc"),
}

const STEEL := Color("a8babe")
const DARK := Color("51666b")
const BRASS := Color("daaa62")
const COOL := Color("73c3de")
const HOT := Color("ed9144")
const ENAMEL := Color("468e81")
const ROAD_DEPTH := {"exa:road/step":0.5, "exa:road/landing":1.0}

# One 36-unit drawing, lit from the upper left. CanvasItem retains the commands
# until the slot changes. Return false when the server supplies an unknown ID.
static func draw_icon(canvas: Control, item_data: Dictionary, rect: Rect2) -> bool:
	if item_data.is_empty() or not rect.has_area():
		return false
	var key := str(item_data.get("item_id", ""))
	var zoom := minf(rect.size.x, rect.size.y) / 36.0
	canvas.draw_set_transform(rect.get_center(), 0, Vector2.ONE * zoom)
	var known := true
	if BLOCKS.has(key):
		_block(canvas, key, BLOCKS[key])
	elif ROAD_DEPTH.has(key):
		_road(canvas, ROAD_DEPTH[key])
	elif key == "exa:craft/cloth":
		_cloth(canvas)
	elif key == "exa:craft/scrap":
		_scrap(canvas)
	elif key == "exa:vehicle/frame":
		_frame(canvas)
	elif key == "exa:vehicle/axle":
		_axle(canvas)
	elif key == "exa:vehicle/seat":
		_seat(canvas)
	elif key == "exa:vehicle/engine":
		_engine(canvas)
	elif key == "exa:vehicle/cargo_box":
		_cargo_box(canvas)
	elif key in ["exa:craft/stone_knife", "exa:craft/stone_hammer"]:
		_stone_tool(canvas, key == "exa:craft/stone_hammer")
	elif FURNITURE.has(key):
		for r in FURNITURE[key]:
			canvas.draw_rect(Rect2(r[0],r[1],r[2],r[3]),r[4])
	elif key in ["exa:supplies", "exa:field_supplies"]:
		_supplies(canvas, key == "exa:field_supplies")
	elif key == "exa:drinking_water":
		canvas.draw_rect(Rect2(-5,-16,10,7), ENAMEL)
		canvas.draw_rect(Rect2(-9,-10,18,25), COOL.darkened(0.25))
		canvas.draw_rect(Rect2(-9,-7,15,20), COOL)
		canvas.draw_rect(Rect2(-9,-3,18,10), Palette.PAPER)
		canvas.draw_line(Vector2(-6,-8), Vector2(-6,11), Color.WHITE, 1.6)
	elif key == "exa:bandage":
		canvas.draw_rect(Rect2(-14,-10,28,22), Color("c8baa1"))
		canvas.draw_rect(Rect2(-14,-12,28,20), Palette.PAPER)
		canvas.draw_rect(Rect2(-4,-12,8,24), ENAMEL)
		for y in [-6,0,6]:
			canvas.draw_line(Vector2(5,y),Vector2(13,y),Color("c8baa1"),1.4)
	elif key == "exa:ration":
		canvas.draw_rect(Rect2(-14,-12,28,24), BRASS.darkened(0.36))
		canvas.draw_rect(Rect2(-14,-10,25,19), BRASS)
		canvas.draw_rect(Rect2(-6,-12,12,24), ENAMEL)
		for y in [-5, 0, 5]:
			canvas.draw_line(Vector2(-3,y+1),Vector2(3,y-1),Palette.PAPER,2)
	elif key == "exa:berries":
		canvas.draw_line(Vector2(-9,-12),Vector2(2,-6),Color("91c266"),6,true)
		canvas.draw_line(Vector2(1,-5),Vector2(10,-15),Color("588d47"),5,true)
		for point in [Vector2(-8,1),Vector2(7,0),Vector2(0,8)]:
			canvas.draw_circle(point,8,Color("902d45"),true,-1,true)
			canvas.draw_circle(point-Vector2(1,2),6,Color("db4d61"),true,-1,true)
			canvas.draw_circle(point-Vector2(3,4),2,Color("ffcfc1"))
	elif key == "exa:crowbar":
		_crowbar(canvas)
	else:
		known = _equipment(canvas, key)
		if not known:
			canvas.draw_arc(Vector2.ZERO, 14, 0, TAU, 32, Palette.MUTED, 2, true)
			canvas.draw_string(Palette.technical_font(), Vector2(-7, 7), "?", HORIZONTAL_ALIGNMENT_LEFT, -1, 22, Palette.PAPER)
	canvas.draw_set_transform(Vector2.ZERO)
	return known

# Keep the spaces between the sills open even at the 28 px recipe size.
static func _frame(c: Control) -> void:
	for x in [-11, 0, 11]:
		c.draw_line(Vector2(x+2,-10), Vector2(x-2,10), TIMBER, 4, true)
	for side in [-1, 1]:
		var y: int = side * 10
		c.draw_rect(Rect2(-15-side*2,y-1,30,5), DARK)
		c.draw_rect(Rect2(-15-side*2,y-2,30,3), STEEL)
		for x in [-11, 11]:
			c.draw_circle(Vector2(x-side*2,y), 1.6, Palette.PAPER)

static func _axle(c: Control) -> void:
	c.draw_rect(Rect2(-12,-3,24,7), DARK)
	c.draw_rect(Rect2(-12,-3,24,3), STEEL)
	c.draw_circle(Vector2.ZERO, 5, BRASS)
	c.draw_circle(Vector2.ZERO, 2.5, DARK)
	for x in [-12, 12]:
		_ellipse(c, Vector2(x-1,0), Vector2(4,12), STEEL)
		_ellipse(c, Vector2(x+1,0), Vector2(4,12), DARK.darkened(0.35))
		_ellipse(c, Vector2(x+1,0), Vector2(2.8,8), STEEL)
		_ellipse(c, Vector2(x+2,0), Vector2(2,4), BRASS)

static func _seat(c: Control) -> void:
	c.draw_rect(Rect2(-10,11,23,4), STEEL)
	c.draw_rect(Rect2(-6,6,14,6), DARK)
	c.draw_line(Vector2(-7,7), Vector2(-12,-15), STEEL, 5, true)
	c.draw_line(Vector2(-4,4), Vector2(-8,-10), TIMBER, 7, true)
	c.draw_rect(Rect2(-10,2,24,7), TIMBER.darkened(0.28))
	c.draw_rect(Rect2(-7,2,21,4), TIMBER.lightened(0.22))
	c.draw_rect(Rect2(-15,-16,11,5), BRASS)
	c.draw_circle(Vector2(-7,6), 3, STEEL)
	c.draw_circle(Vector2(-7,6), 1.5, DARK)

static func _engine(c: Control) -> void:
	c.draw_rect(Rect2(9,-15,5,19), STEEL)
	c.draw_rect(Rect2(8,-15,7,3), DARK)
	c.draw_rect(Rect2(-14,-9,21,16), DARK)
	for x in [-14,-7,0]:
		c.draw_rect(Rect2(x,-12,5,9), STEEL)
		c.draw_rect(Rect2(x,-12,5,2), Palette.PAPER)
	c.draw_rect(Rect2(-12,-2,25,14), Color("966041"))
	c.draw_rect(Rect2(-14,-3,28,3), BRASS)
	for y in [3,7]:
		c.draw_rect(Rect2(-10,y,9,2), STEEL)
	c.draw_circle(Vector2(8,7), 9, STEEL, true,-1,true)
	c.draw_circle(Vector2(8,7), 6.5, DARK, true,-1,true)
	c.draw_circle(Vector2(8,7), 3, BRASS)

static func _cargo_box(c: Control) -> void:
	c.draw_colored_polygon(PackedVector2Array([Vector2(-16,-5),Vector2(-11,-14),
		Vector2(12,-14),Vector2(16,-5)]), TIMBER.lightened(0.3))
	c.draw_colored_polygon(PackedVector2Array([Vector2(-12,-5),Vector2(-9,-11),
		Vector2(10,-11),Vector2(12,-5)]), Color("543b2b"))
	c.draw_rect(Rect2(-16,-5,32,18), TIMBER.darkened(0.42))
	for y in [-5,1,7]:
		c.draw_rect(Rect2(-16,y,32,5), TIMBER)
	for x in [-15,11]:
		c.draw_rect(Rect2(x,-6,4,19), STEEL)
		c.draw_rect(Rect2(x+1,-3,2,2), DARK)
	c.draw_line(Vector2(-10,10), Vector2(10,-3), Color("ebbd85"), 3, true)

static func _road(c: Control, depth: float) -> void:
	var gravel: Color = BLOCKS["exa:gravel"]
	var width := Vector2(16,8)
	var side := Vector2(16,-8) * depth
	var down := Vector2(0,9)
	var a := -(width + side + down) * 0.5
	var b := a + width
	c.draw_colored_polygon([a,b,b+down,a+down], gravel)
	c.draw_colored_polygon([b,b+side,b+side+down,b+down], gravel.darkened(0.34))
	c.draw_colored_polygon([a,a+side,b+side,b], gravel.lightened(0.32))
	for i in 5:
		var p := a + width * (0.2 + i * 0.15) + side * (0.32 if i % 2 else 0.7)
		c.draw_rect(Rect2(p-Vector2(1,1),Vector2(3,2)), gravel if i % 2 else gravel.lightened(0.65))

static func _cloth(c: Control) -> void:
	for i in 3:
		var y := 7 - i * 5
		c.draw_line(Vector2(-13,y),Vector2(13,y),Color("405565"),6)
		c.draw_line(Vector2(-13,y-1),Vector2(13,y-1),Color("84a7ba"),4)
		c.draw_circle(Vector2(-13 if i % 2 else 13,y-1),2.5,Color("abcada"))
	c.draw_colored_polygon([Vector2(-13,-6),Vector2(-6,-13),Vector2(15,-13),Vector2(13,-6)],Color("bdd6dd"))
	c.draw_line(Vector2(-8,-6),Vector2(-2,-13),Color("588098"),3)
	c.draw_line(Vector2(-8,-6),Vector2(-8,-1),Color("476878"),3)
	for x in range(-5,13,4):
		c.draw_line(Vector2(x,-4),Vector2(x+2,-4),Palette.PAPER,1.5)

static func _scrap(c: Control) -> void:
	var rust := Color("bd6745")
	c.draw_colored_polygon([Vector2(-15,5),Vector2(6,-13),Vector2(16,-7),Vector2(1,12)],rust)
	c.draw_polyline([Vector2(-14,4),Vector2(-5,-10),Vector2(1,1),Vector2(14,-6)],DARK,8,true)
	c.draw_polyline([Vector2(-15,2),Vector2(-5,-12),Vector2(1,-1),Vector2(14,-8)],STEEL,6,true)
	c.draw_polyline([Vector2(-16,1),Vector2(-5,-14),Vector2(1,-3),Vector2(13,-10)],Color("edf5f2"),1.7,true)
	c.draw_circle(Vector2(9,-5),2.1,DARK)

static func _stone_tool(c: Control, hammer: bool) -> void:
	var end := Vector2(-12,13)
	var neck := Vector2(5,-8) if hammer else Vector2(-2,2)
	c.draw_line(end,neck,Color("835138"),6,true)
	c.draw_line(end-Vector2.ONE,neck-Vector2.ONE,Color("daa56a"),3,true)
	if hammer:
		c.draw_colored_polygon([Vector2(-7,-8),Vector2(0,-16),Vector2(5,-16),Vector2(16,-7),
			Vector2(16,-2),Vector2(10,4),Vector2(5,3)],Color("78818a"))
		c.draw_colored_polygon([Vector2(-7,-8),Vector2(0,-16),Vector2(5,-16),Vector2(0,-7)],STEEL)
		c.draw_colored_polygon([Vector2(6,3),Vector2(16,-7),Vector2(16,-2),Vector2(10,4)],Color("45505a"))
		for x in [-1,3]:
			c.draw_line(Vector2(x,-3),Vector2(x+7,-12),Color("f0c987"),2.5,true)
	else:
		var tip := Vector2(15,-16)
		c.draw_colored_polygon([Vector2(-5,0),Vector2(1,-10),tip,Vector2(9,-3),Vector2(1,5)],STEEL)
		c.draw_colored_polygon([Vector2(-3,2),Vector2(4,-7),tip,Vector2(9,-3),Vector2(1,5)],Color("576675"))
		c.draw_polyline([Vector2(1,5),Vector2(9,-3),tip],Color("e1eded"),2,true)
		for x in [-6,-3]:
			c.draw_line(Vector2(x-2,-x-5),Vector2(x+4,-x),Color("f0c987"),2,true)

static func _block(c: Control, key: String, base: Color) -> void:
	var top := base.lightened(0.26)
	var log_block := key.ends_with("wood")
	if log_block:
		top = Color("e3ba7f")
	elif key in ["exa:grass", "exa:moss_stone"]:
		top = Color("8ab95a") if key == "exa:grass" else Color("809555")
	c.draw_polygon(PackedVector2Array([
		Vector2(-16,-8), Vector2(0,-16), Vector2(16,-8), Vector2(0,0)
	]), PackedColorArray([top.lightened(0.18), top, top.darkened(0.12), top]))
	if log_block:
		for r in [5, 10]:
			c.draw_polyline(PackedVector2Array([
				Vector2(-r,-8), Vector2(0,-8-r*0.5), Vector2(r,-8),
				Vector2(0,-8+r*0.5), Vector2(-r,-8)
			]), Color("a07246"), 1.2, true)
	elif ORES.has(key):
		for point in [Vector2(-6,-8), Vector2(1,-12), Vector2(4,-6)]:
			c.draw_line(point - Vector2(2,1), point + Vector2(2,1), ORES[key], 3, true)
	elif key in ["exa:plank", "exa:chest"]:
		for i in [-4, 4]:
			c.draw_line(Vector2(-8+i,-12-i*0.5), Vector2(8+i,-4-i*0.5), base.darkened(0.2), 1.5, true)
	elif key.ends_with("leaves") or key in ["exa:grass", "exa:moss_stone", "exa:gravel"]:
		for i in 7:
			var point := Vector2((i*7)%17 - 8, (i*3)%7 - 11)
			c.draw_rect(Rect2(point, Vector2(3,2)), top.lightened(0.22) if i%2 else top.darkened(0.18))
	for side in [-1, 1]:
		var face := base if side < 0 else base.darkened(0.28)
		var rise := Vector2(16 * side, -8)
		c.draw_polygon(PackedVector2Array([
			Vector2.ZERO, rise, rise + Vector2(0,17), Vector2(0,17)
		]), PackedColorArray([face.lightened(0.08), face, face.darkened(0.22), face.darkened(0.12)]))
		if key in ["exa:plank", "exa:chest", "exa:sandstone", "exa:clay"]:
			for y in [5, 11]:
				var seam := Vector2(0, y)
				c.draw_line(seam, seam + rise, face.darkened(0.44), 1.5, true)
			if key == "exa:sandstone":
				for i in 3:
					var start := rise * (0.3 if i%2 else 0.7) + Vector2(0, i*5.5)
					c.draw_line(start, start + Vector2(0,5), face.darkened(0.4), 1.5)
			if key == "exa:chest":
				c.draw_line(rise * 0.82, rise * 0.82 + Vector2(0,17), Palette.BORDER, 3)
				c.draw_line(Vector2(0,5), Vector2(0,5) + rise, Palette.INK, 2)
				if side < 0:
					c.draw_rect(Rect2(-11,-3,6,9), Palette.INK)
					c.draw_rect(Rect2(-10,-2,4,7), BRASS)
					c.draw_rect(Rect2(-10,-2,4,2), Palette.PAPER)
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
					var vein := Vector2(2 * side, -1)
					c.draw_line(p - vein, p + vein, face.darkened(0.5), 5, true)
					c.draw_line(p - vein, p + vein, ORES[key], 3.5, true)
				elif key == "exa:birch_wood":
					c.draw_rect(Rect2(p - Vector2(2,0), Vector2(4,1.5)), Palette.BORDER)
				elif key.ends_with("leaves"):
					var twig := Vector2(side * 1.4, -1.6 if key == "exa:pine_leaves" else 0.6)
					c.draw_line(p - twig, p + twig, mark, 2.5, true)
				else:
					c.draw_circle(p, 1.9 if key == "exa:gravel" else 1, mark)
			if key in ["exa:grass", "exa:moss_stone"]:
				c.draw_line(Vector2(0,2), rise + Vector2(0,2), top.darkened(0.12), 4, true)
	c.draw_line(Vector2.ZERO, Vector2(0,17), Color(1,1,1,0.19), 1)

static func _supplies(c: Control, field: bool) -> void:
	var fabric := Color("648b75") if field else Color("bb834b")
	c.draw_rect(Rect2(-8,-14,12,7), DARK, false, 3)
	c.draw_line(Vector2(-9,-15), Vector2(5,-15), STEEL, 1.6)
	c.draw_colored_polygon(PackedVector2Array([
		Vector2(-16,-7), Vector2(-11,-11), Vector2(16,-11), Vector2(11,-7)
	]), fabric.lightened(0.34))
	c.draw_colored_polygon(PackedVector2Array([
		Vector2(11,-7), Vector2(16,-11), Vector2(16,9), Vector2(11,13)
	]), fabric.darkened(0.44))
	c.draw_rect(Rect2(-16,-7,27,20), fabric.darkened(0.18))
	c.draw_rect(Rect2(-16,-7,27,9), fabric)
	c.draw_line(Vector2(-16,2), Vector2(11,2), fabric.darkened(0.54), 2)
	for x in [-13, 5]:
		c.draw_line(Vector2(x+1.5,-7), Vector2(x+6.5,-11), DARK, 3, true)
		c.draw_rect(Rect2(x,-7,3,20), Palette.INK)
		c.draw_rect(Rect2(x-1,0,5,4), BRASS)
		c.draw_rect(Rect2(x-1,0,5,1), Palette.PAPER)
	c.draw_rect(Rect2(-8,1,11,3), Palette.PAPER)
	if field:
		c.draw_rect(Rect2(-4,-3,3,11), Palette.PAPER)

static func _crowbar(c: Control) -> void:
	var hook := PackedVector2Array([
		Vector2(-14,14), Vector2(-10,12), Vector2(6,-11), Vector2(9,-14),
		Vector2(13,-13), Vector2(15,-9), Vector2(12,-5)
	])
	c.draw_polyline(hook, Palette.INK, 6, true)
	c.draw_polyline(hook, STEEL, 4, true)
	c.draw_polyline(hook, Palette.PAPER, 1.3, true)
	c.draw_line(Vector2(-9,10), Vector2(7,-12), Color("b14432"), 5, true)
	c.draw_line(Vector2(-10,9), Vector2(6,-13), Palette.DANGER, 1.6, true)
	c.draw_line(Vector2(-8,9), Vector2(-2,1), DARK, 6, true)
	for i in 4:
		var p := Vector2(-7,8) + Vector2(1.45,-2) * i
		c.draw_line(p - Vector2(2,1.4), p + Vector2(2,1.4), Palette.INK, 1.3, true)
	c.draw_line(Vector2(-16,15), Vector2(-13,13), Palette.INK, 1.4, true)

static func _ellipse(c: Control, center: Vector2, radii: Vector2, color: Color) -> void:
	var points := PackedVector2Array()
	for i in 24:
		points.append(center + Vector2.from_angle(TAU * i / 24.0) * radii)
	c.draw_colored_polygon(points, color)

# Horizontal pipe or shell, with a dark bore and a pair of raised flanges.
static func _pipe(c: Control, y: float, radius: float, flange: Color) -> void:
	var top := y - radius
	var bottom := y + radius
	var ridge := y - radius * 0.4
	c.draw_rect(Rect2(-15,top,30,2*radius), STEEL)
	c.draw_polygon(PackedVector2Array([
		Vector2(-15,ridge), Vector2(15,ridge), Vector2(15,bottom), Vector2(-15,bottom)
	]), PackedColorArray([Palette.PAPER, STEEL, DARK.darkened(0.4), DARK]))
	for x in [-12, 11]:
		for dx in [0, 2]:
			_ellipse(c, Vector2(x + dx, y), Vector2(2.4,radius+2), flange.darkened(0.32) if dx else flange)
		c.draw_rect(Rect2(x-1,top-2,4,2), flange.lightened(0.42))
	_ellipse(c, Vector2(15,y), Vector2(2.4,radius), STEEL)
	_ellipse(c, Vector2(15,y), Vector2(1.6,radius-1), Palette.INK)

static func _drum(c: Control, radius: float, height: float) -> void:
	var cap := Vector2(radius, radius * 0.34)
	_ellipse(c, Vector2(0,height), cap, DARK)
	c.draw_polygon(PackedVector2Array([
		Vector2(-radius,-height), Vector2(radius,-height), Vector2(radius,height), Vector2(-radius,height)
	]), PackedColorArray([STEEL, DARK, DARK.darkened(0.4), STEEL.darkened(0.1)]))
	c.draw_rect(Rect2(-radius*0.75,-height,radius*0.3,2*height), Color(Palette.PAPER, 0.56))
	_ellipse(c, Vector2(0,-height), cap, Palette.PAPER)

static func _generator(c: Control) -> void:
	c.draw_rect(Rect2(-11,-14,7,4), STEEL)
	c.draw_rect(Rect2(-12,-11,21,6), HOT)
	c.draw_rect(Rect2(-12,-11,21,2), HOT.lightened(0.45))
	c.draw_rect(Rect2(-16,-8,32,21), DARK)
	c.draw_rect(Rect2(-13,-7,26,17), Color("ec762a"))
	c.draw_rect(Rect2(-13,-7,26,2), HOT.lightened(0.36))
	c.draw_rect(Rect2(-11,-3,13,11), Palette.INK)
	for y in [-2,1,4]:
		c.draw_rect(Rect2(-10,y,11,1.5), STEEL)
	c.draw_rect(Rect2(4,-3,7,11), DARK.darkened(0.35))
	c.draw_circle(Vector2(7.5,0.5), 2.6, BRASS)
	c.draw_circle(Vector2(7.5,0.5), 1.4, Palette.INK)
	c.draw_rect(Rect2(6,5,3,1.5), Color("ff6243"))
	for x in [-16,13]:
		c.draw_rect(Rect2(x,-10,3,22), STEEL)
		c.draw_rect(Rect2(x,-8,3,20), DARK)
	c.draw_rect(Rect2(-17,10,34,2), STEEL)

static func _cable(c: Control) -> void:
	var jacket := Color("394957")
	for side in [-1,1]:
		var y: int = -10 * side
		c.draw_line(Vector2(0,y), Vector2(12*side,y), jacket, 5)
		c.draw_line(Vector2(3*side,y-1), Vector2(12*side,y-1), STEEL, 1.4)
		c.draw_line(Vector2(11*side,y), Vector2(17*side,y), Color("ef9258"), 3)
		c.draw_line(Vector2(11*side,y-1), Vector2(17*side,y-1), Color("ffce92"), 1)
	for x in [2,-2]:
		var center := Vector2(x,0)
		c.draw_arc(center, 10, 0, TAU, 36, jacket, 5, true)
		c.draw_arc(center, 12, 0, TAU, 36, STEEL.darkened(0.25), 1.2, true)
		c.draw_arc(center, 10, PI, 1.6*PI, 16, STEEL, 1.4, true)
	for x in [-10,10]:
		c.draw_rect(Rect2(x-5,-2,10,4), HOT)
		c.draw_rect(Rect2(x-5,-2,10,1), Palette.PAPER)

static func _intake(c: Control) -> void:
	var blue := Color("277fc6")
	c.draw_rect(Rect2(-6,-16,12,7), STEEL, false, 2)
	c.draw_rect(Rect2(4,-7,11,6), STEEL)
	c.draw_rect(Rect2(13,-9,3,10), DARK)
	_ellipse(c, Vector2(15,-4), Vector2(1.6,3), Palette.INK)
	c.draw_rect(Rect2(-10,-10,19,11), blue)
	_ellipse(c, Vector2(-0.5,-10), Vector2(9.5,2.5), COOL)
	c.draw_rect(Rect2(-7,-10,3,10), COOL)
	c.draw_rect(Rect2(-9,0,17,15), Palette.INK)
	for x in [-8,-4,0,4]:
		c.draw_rect(Rect2(x,0,2,14), STEEL)
	for y in [0,7,13]:
		c.draw_rect(Rect2(-10,y,19,2.5), COOL if y == 7 else blue)

static func _purifier(c: Control) -> void:
	c.draw_rect(Rect2(-17,-12,34,5), BRASS)
	c.draw_rect(Rect2(-13,-13,26,7), Palette.PAPER)
	for x in [-7,7]:
		_ellipse(c, Vector2(x,13), Vector2(5,2.5), STEEL)
		c.draw_rect(Rect2(x-5,-6,10,19), STEEL)
		c.draw_rect(Rect2(x-5,-6,8,19), Palette.PAPER)
		c.draw_rect(Rect2(x-6,-7,12,4), Color("246eb7"))
		c.draw_rect(Rect2(x-5,10,10,2), COOL)
		c.draw_rect(Rect2(x-2,-1,4,8), COOL if x < 0 else ENAMEL)
	c.draw_circle(Vector2(0,-11), 5, DARK)
	c.draw_circle(Vector2(0,-11), 3.5, Palette.PAPER)
	c.draw_line(Vector2(-1,-10), Vector2(2,-13), Color("bb3929"), 1.7, true)

static func _equipment(c: Control, key: String) -> bool:
	match key:
		"exa:utility/generator":
			_generator(c)
		"exa:utility/cable":
			_cable(c)
		"exa:utility/intake":
			_intake(c)
		"exa:utility/purifier":
			_purifier(c)
		"exa:column", "exa:reflux_column":
			c.draw_rect(Rect2(-10,12,20,4), DARK)
			c.draw_rect(Rect2(-14,-1,12,4), BRASS)
			for y in [-11, 9]:
				c.draw_rect(Rect2(3,y,9,3), STEEL)
			if key == "exa:reflux_column":
				var loop := PackedVector2Array([Vector2(4,-12), Vector2(15,-12), Vector2(15,-2), Vector2(4,-2)])
				c.draw_polyline(loop, ENAMEL, 4)
				c.draw_polyline(loop, Palette.GOOD, 1.5)
			_drum(c, 6, 13)
			for y in [-7,0,7]:
				c.draw_rect(Rect2(-7,y,14,2), BRASS)
				c.draw_rect(Rect2(-6,y,4,1), Palette.PAPER)
		"exa:tank":
			c.draw_rect(Rect2(8,5,8,4), STEEL)
			_drum(c, 12, 11)
			_ellipse(c, Vector2(0,-11), Vector2(10,3), DARK)
			c.draw_rect(Rect2(-4,-7,6,17), Palette.INK)
			c.draw_rect(Rect2(-3,0,4,9), Palette.GOOD)
			for y in [-5,0,5]:
				c.draw_rect(Rect2(2,y,3,1), Palette.PAPER)
		"exa:vessel":
			_ellipse(c, Vector2(0,8), Vector2(11,7), DARK)
			_drum(c, 11, 8)
			_ellipse(c, Vector2(0,-9), Vector2(11,6), STEEL)
			_ellipse(c, Vector2(-2,-12), Vector2(6,2), Palette.PAPER)
			c.draw_rect(Rect2(-12,3,24,3), BRASS)
			c.draw_circle(Vector2(1,-4), 6, DARK)
			c.draw_circle(Vector2(1,-4), 4.5, Palette.PAPER)
			c.draw_line(Vector2(1,-3), Vector2(3,-7), Palette.INK, 2, true)
		"exa:heat_exchanger":
			c.draw_rect(Rect2(-12,-10,24,21), DARK)
			for x in range(-11,12,4):
				c.draw_rect(Rect2(x,-11,2,23), STEEL)
				c.draw_rect(Rect2(x,-11,2,3), Palette.PAPER)
			for side in [-1,1]:
				var tint := COOL if side > 0 else HOT
				c.draw_rect(Rect2(-16,5*side-2,32,4), Palette.INK)
				c.draw_line(Vector2(-16,5*side), Vector2(16,5*side), tint, 3)
				c.draw_colored_polygon(PackedVector2Array([
					Vector2(13*side,5*side), Vector2(5*side,0), Vector2(5*side,10*side)
				]), tint)
		"exa:condenser", "exa:reboiler":
			for x in [-9, 9]:
				c.draw_rect(Rect2(x-2,6,4,7), DARK)
				c.draw_rect(Rect2(x-3,12,6,2), STEEL)
			if key == "exa:reboiler":
				c.draw_rect(Rect2(1,-15,4,11), STEEL)
				c.draw_circle(Vector2(3,-7), 6, BRASS)
			else:
				for x in [-6,6]:
					c.draw_rect(Rect2(x-2,-12,4,12), COOL)
					c.draw_rect(Rect2(x-3,-12,6,2), Palette.PAPER)
			_pipe(c, 2, 6, HOT if key == "exa:reboiler" else COOL)
		"exa:pipe_rack":
			for x in [-11,11]:
				c.draw_rect(Rect2(x-2,-4,4,18), DARK)
				c.draw_rect(Rect2(x-2,-4,1.5,18), STEEL)
				c.draw_rect(Rect2(x-5,12,10,3), STEEL)
			c.draw_rect(Rect2(-16,-3,32,5), BRASS)
			c.draw_rect(Rect2(-16,-3,32,1.5), Palette.PAPER)
			c.draw_circle(Vector2(0,-8), 7, STEEL)
			c.draw_circle(Vector2(0,-8), 4.5, Palette.INK)
		"exa:tee":
			_pipe(c, 5, 5, DARK)
			c.draw_rect(Rect2(-5,-11,10,17), ENAMEL)
			c.draw_rect(Rect2(-4,-11,2,16), Palette.GOOD)
			_ellipse(c, Vector2(0,-10), Vector2(8,3), DARK)
			_ellipse(c, Vector2(0,-12), Vector2(8,3), STEEL)
			_ellipse(c, Vector2(0,-12), Vector2(5,2), Palette.INK)
		"exa:pipe":
			_pipe(c, 0, 5, DARK)
		"exa:valve":
			_pipe(c, 5, 4, DARK)
			c.draw_circle(Vector2(0,5), 7, BRASS)
			c.draw_circle(Vector2(-2,3), 3, BRASS.lightened(0.45))
			c.draw_rect(Rect2(-2,-10,4,11), STEEL)
			_ellipse(c, Vector2(0,-10), Vector2(10,5), Color("c04c38"))
			_ellipse(c, Vector2(0,-11), Vector2(7,2), Palette.INK)
			c.draw_circle(Vector2(0,-11), 2.5, Palette.PAPER)
		"exa:pump":
			c.draw_rect(Rect2(-12,9,24,5), DARK)
			c.draw_rect(Rect2(-12,9,24,2), STEEL)
			_pipe(c, 0, 4, DARK)
			c.draw_circle(Vector2.ZERO, 11, ENAMEL)
			c.draw_arc(Vector2.ZERO, 10, PI, TAU, 16, Palette.GOOD, 2, true)
			c.draw_circle(Vector2.ZERO, 8, DARK.darkened(0.4))
			c.draw_colored_polygon(PackedVector2Array([Vector2(-3,-5), Vector2(5,0), Vector2(-3,5)]), BRASS)
		_:
			return false
	return true
