extends Control
const Palette = preload("res://src/interface_theme.gd")
const Wood = preload("res://materials/textures/weathered_brown_planks_diff_1k.jpg")
const Stone = preload("res://materials/textures/stone_brick_wall_001_diff_1k.jpg")
const Grass = preload("res://materials/textures/leafy_grass_diff_1k.jpg")
const Bark = preload("res://materials/textures/bark_brown_02_diff_1k.jpg")
signal activated(area: String, index: int, mouse_button: int, quick: bool)
signal dropped(area: String, index: int, payload: Dictionary)
var area := "player"
var index := 0
var item: Dictionary = {}
var payload: Dictionary = {}
var selected := false
var picked := false
var number := ""

func _ready() -> void:
	custom_minimum_size = Vector2(52,52)
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	mouse_entered.connect(queue_redraw)
	mouse_exited.connect(queue_redraw)

func update_slot(value: Dictionary, active: bool, chosen: bool, data: Dictionary) -> void:
	item = value
	selected = active
	picked = chosen
	payload = data
	tooltip_text = "空槽位" if item.is_empty() else "%s × %d" % [item.name,item.quantity]
	if item.has("durability"):
		tooltip_text += "\n耐久 %d / %d   ·   #%s" % [item.durability, item.durability_max, item.instance_id.left(6)]
	if not item.is_empty():
		if item.get("mass_g",0) and item.get("volume_ml",0):
			tooltip_text += "\n%.2f kg   ·   %.2f L" % [item.mass_g / 1000.0, item.volume_ml / 1000.0]
		else:
			tooltip_text += "\n重量或体积未知"
	queue_redraw()

func _draw() -> void:
	var frame := Rect2(Vector2.ZERO,size)
	draw_rect(frame,Color(0.045,0.055,0.045,0.8))
	draw_rect(frame.grow(-1),Color(0.6,0.65,0.55,0.26),false,1)
	if frame.has_point(get_local_mouse_position()): draw_rect(frame.grow(-2),Color(1,1,1,0.06))
	if selected:
		draw_rect(frame.grow(-1),Palette.ACCENT,false,1)
		draw_rect(Rect2(1,size.y-3,size.x-2,2),Palette.ACCENT)
	if picked: draw_rect(frame.grow(-3),Palette.BLUE,false,1)
	var font := ThemeDB.fallback_font
	if not item.is_empty():
		var key := str(item.get("item_id", ""))
		var center := size * 0.5
		var texture: Texture2D = {"exa:stone":Stone,"exa:grass":Grass,"exa:dirt":Grass,"exa:leaves":Grass,"exa:wood":Bark}.get(key,Wood)
		var tint := Color.WHITE
		if key == "exa:dirt": tint = Color("8d6948")
		elif key == "exa:leaves": tint = Color("749a65")
		draw_rect(Rect2(center-Vector2(16,13),Vector2(33,29)),Color(0,0,0,0.45))
		draw_texture_rect(texture,Rect2(center-Vector2(16,16),Vector2(32,28)),false,tint)
		draw_rect(Rect2(center-Vector2(16,16),Vector2(32,28)),Color("797468"),false,1)
		var minerals := {"exa:sand":"c7b37d","exa:sandstone":"b08f5c","exa:gravel":"7a7a70","exa:clay":"786e5c","exa:snow":"e5eff5","exa:ice":"87bfd6","exa:moss_stone":"5c7347","exa:basalt":"3d4247","exa:coal_ore":"34363a","exa:iron_ore":"a66e4c","exa:copper_ore":"69a37a"}
		var plants := {"exa:birch_wood":"d1cfb3","exa:birch_leaves":"85a147","exa:pine_wood":"573d2b","exa:pine_leaves":"305742"}
		if minerals.has(key) or plants.has(key):
			var color := Color(str(minerals.get(key,plants.get(key,"ffffff"))))
			draw_rect(Rect2(center-Vector2(16,16),Vector2(32,28)),color)
			for n in range(7):
				var point := center+Vector2((n*11)%27-13,(n*7)%23-13)
				draw_rect(Rect2(point,Vector2(3,2)),color.darkened(0.25))
		if key == "exa:chest" or key in ["exa:supplies","exa:field_supplies"]:
			draw_line(center-Vector2(15,8),center+Vector2(15,-8),Color("363a32"),2)
			draw_rect(Rect2(center-Vector2(11,15),Vector2(3,26)),Color("4a4f46"))
			draw_rect(Rect2(center+Vector2(8,-15),Vector2(3,26)),Color("4a4f46"))
			draw_rect(Rect2(center-Vector2(2,10),Vector2(4,6)),Palette.MUTED)
		if key in ["exa:tank","exa:pipe","exa:pump","exa:valve","exa:column","exa:reflux_column","exa:condenser","exa:reboiler","exa:tee","exa:vessel","exa:pipe_rack","exa:heat_exchanger"]:
			draw_rect(Rect2(center-Vector2(16,16),Vector2(32,28)),Color("202728"))
			if key in ["exa:column","exa:reflux_column"]:
				draw_rect(Rect2(center-Vector2(7,13),Vector2(14,25)),Color("87969b"))
				draw_ellipse_icon(center-Vector2(0,13),Vector2(7,3),Color("b3bec1"))
				draw_ellipse_icon(center+Vector2(0,12),Vector2(7,3),Color("62757c"))
				for level in [-7,-1,5]:
					draw_line(center+Vector2(-7,level),center+Vector2(7,level),Color("d2b16d"),2)
				draw_line(center+Vector2(-13,-1),center+Vector2(-7,-1),Color("d2b16d"),3)
				draw_line(center+Vector2(7,-10),center+Vector2(13,-10),Color("b3bec1"),3)
				draw_line(center+Vector2(7,10),center+Vector2(13,10),Color("b3bec1"),3)
				if key == "exa:reflux_column":
					draw_polyline(PackedVector2Array([center+Vector2(12,-10),center+Vector2(16,-10),center+Vector2(16,-3),center+Vector2(7,-3)]),Color("70c9b0"),2)
			elif key in ["exa:condenser","exa:reboiler"]:
				var accent := Color("78b7cd") if key == "exa:condenser" else Color("d5a364")
				draw_rect(Rect2(center-Vector2(13,7),Vector2(26,14)),Color("87969b"))
				for level in [-4,0,4]: draw_line(center+Vector2(-10,level),center+Vector2(10,level),accent,2)
				draw_line(center+Vector2(-16,0),center+Vector2(-12,0),Color("b3bec1"),4)
				draw_line(center+Vector2(12,0),center+Vector2(16,0),Color("b3bec1"),4)
				draw_line(center+Vector2(-7,7),center+Vector2(-7,12),accent,3)
				draw_line(center+Vector2(7,7),center+Vector2(7,12),accent,3)
				if key == "exa:reboiler": draw_line(center+Vector2(3,-7),center+Vector2(3,-13),accent,4)
			elif key == "exa:tee":
				draw_line(center-Vector2(14,0),center+Vector2(14,0),Color("a8b5ba"),7)
				draw_line(center,center-Vector2(0,14),Color("70c9b0"),7)
				draw_circle(center,5,Color("62757c"))
			elif key == "exa:pipe_rack":
				for side in [-1,1]:
					draw_line(center+Vector2(12*side,-5),center+Vector2(12*side,10),Color("87969b"),3)
					draw_line(center+Vector2(8*side,10),center+Vector2(16*side,10),Color("b3bec1"),3)
				draw_line(center+Vector2(-15,-3),center+Vector2(15,-3),Color("d2b16d"),4)
				draw_circle(center-Vector2(0,9),6,Color("b3bec1"))
				draw_circle(center-Vector2(0,9),3,Color("3a484c"))
			elif key == "exa:heat_exchanger":
				draw_rect(Rect2(center-Vector2(12,10),Vector2(24,19)),Color("62757c"))
				for side in [-1,1]:
					var fluid := Color("78c2df") if side > 0 else Color("f3aa61")
					draw_line(center+Vector2(-15,4*side),center+Vector2(15,4*side),fluid,3)
					draw_line(center+Vector2(10*side,4*side),center+Vector2(5*side,0),fluid,2)
					draw_line(center+Vector2(10*side,4*side),center+Vector2(5*side,8*side),fluid,2)
			elif key == "exa:vessel":
				draw_rect(Rect2(center-Vector2(10,8),Vector2(20,16)),Color("87969b"))
				draw_ellipse_icon(center-Vector2(0,8),Vector2(10,6),Color("a8b5ba"))
				draw_ellipse_icon(center+Vector2(0,8),Vector2(10,6),Color("62757c"))
				draw_line(center-Vector2(10,0),center+Vector2(10,0),Color("d2b16d"),3)
				draw_circle(center-Vector2(0,5),4,Palette.PAPER)
				draw_line(center-Vector2(0,5),center+Vector2(2,-7),Palette.INK,2)
			elif key == "exa:tank":
				draw_rect(Rect2(center-Vector2(11,12),Vector2(22,23)),Color("87969b"))
				draw_ellipse_icon(center-Vector2(0,12),Vector2(11,4),Color("b3bec1"))
				draw_ellipse_icon(center+Vector2(0,11),Vector2(11,4),Color("62757c"))
			else:
				draw_line(center-Vector2(13,0),center+Vector2(13,0),Color("a8b5ba"),9)
				draw_line(center-Vector2(12,6),center-Vector2(12,-6),Color("62757c"),3)
				draw_line(center+Vector2(12,-6),center+Vector2(12,6),Color("62757c"),3)
				if key == "exa:pump":
					draw_circle(center,9,Color("527a6b"))
					draw_colored_polygon(PackedVector2Array([center+Vector2(-3,-5),center+Vector2(5,0),center+Vector2(-3,5)]),Color("ced9d4"))
				elif key == "exa:valve":
					draw_colored_polygon(PackedVector2Array([center+Vector2(-8,-7),center,center+Vector2(-8,7)]),Color("b18a54"))
					draw_colored_polygon(PackedVector2Array([center+Vector2(8,-7),center+Vector2(8,7),center]),Color("b18a54"))
					draw_line(center,center-Vector2(0,11),Color("c5b091"),2)
					draw_line(center-Vector2(6,11),center+Vector2(6,-11),Color("c5b091"),3)
		if key == "exa:crowbar":
			draw_rect(Rect2(center-Vector2(17,17),Vector2(35,31)),Color("202728"))
			var hook := PackedVector2Array([center+Vector2(-12,11), center+Vector2(-9,10), center+Vector2(9,-11), center+Vector2(12,-11), center+Vector2(14,-8), center+Vector2(12,-5)])
			draw_polyline(hook, Color("111515"), 6, true)
			draw_polyline(hook, Color("c3cbc9"), 3, true)
			draw_line(center+Vector2(-7,8), center+Vector2(7,-9), Color("cf7653"), 4, true)
		if item.has("durability"):
			var fraction := clampf(float(item.durability) / maxi(1,item.durability_max),0,1)
			draw_rect(Rect2(7,size.y-9,size.x-14,3), Palette.INK)
			draw_rect(Rect2(7,size.y-9,(size.x-14)*fraction,3), Palette.ACCENT if fraction > 0.2 else Color("e8805e"))
		var count := "" if item.has("durability") else str(item.quantity)
		var width := font.get_string_size(count,HORIZONTAL_ALIGNMENT_LEFT,-1,16).x
		draw_string_outline(font,Vector2(size.x-width-4,size.y-5),count,HORIZONTAL_ALIGNMENT_LEFT,-1,16,4,Color("101318"))
		draw_string(font,Vector2(size.x-width-4,size.y-5),count,HORIZONTAL_ALIGNMENT_LEFT,-1,16,Color.WHITE)
	if not number.is_empty(): draw_string(font,Vector2(5,14),number,HORIZONTAL_ALIGNMENT_LEFT,-1,12,Color("bfc9d1"))

func draw_ellipse_icon(center: Vector2, radius: Vector2, color: Color) -> void:
	var points := PackedVector2Array()
	for i in range(20):
		var angle := TAU * i / 20.0
		points.append(center+Vector2(cos(angle),sin(angle))*radius)
	draw_colored_polygon(points,color)

func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index in [MOUSE_BUTTON_LEFT,MOUSE_BUTTON_RIGHT]:
		activated.emit(area,index,event.button_index,event.shift_pressed)
		accept_event()

func _get_drag_data(_position: Vector2) -> Variant:
	if item.is_empty() or payload.is_empty(): return null
	var preview := Label.new()
	preview.text = "%s × %d" % [item.name,payload.quantity]
	preview.add_theme_color_override("font_color",Color.WHITE)
	preview.add_theme_color_override("font_shadow_color",Color.BLACK)
	preview.add_theme_constant_override("shadow_offset_x",2)
	preview.add_theme_constant_override("shadow_offset_y",2)
	set_drag_preview(preview)
	return payload.duplicate(true)

func _can_drop_data(_position: Vector2, data: Variant) -> bool:
	return data is Dictionary and data.get("kind","") == "inventory_stack"

func _drop_data(_position: Vector2, data: Variant) -> void:
	dropped.emit(area,index,data)
