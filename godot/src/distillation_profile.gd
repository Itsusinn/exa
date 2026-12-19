extends Control
## The column and both plots share a vertical stage axis, including the separate kettle.
const Palette = preload("res://src/interface_theme.gd")
const FIRST := 80.0
const LEFT := 222.0
const TOWER := 96.0
const KETTLE := 161.0
signal picked(index: int)

var trays := 0
var feed := 0
var rows: Array = []
var selected := -1
var low := 0.0
var high := 0.0

func _init() -> void:
	custom_minimum_size = Vector2(450,374)
	size_flags_horizontal = SIZE_EXPAND_FILL
	mouse_filter = MOUSE_FILTER_PASS
	focus_entered.connect(queue_redraw)
	focus_exited.connect(queue_redraw)

func show_profile(count: int, inlet: int, values: Array) -> void:
	trays = count
	feed = inlet
	rows = values
	selected = -1
	focus_mode = FOCUS_NONE if rows.is_empty() else FOCUS_ALL
	mouse_default_cursor_shape = CURSOR_ARROW if rows.is_empty() else CURSOR_POINTING_HAND
	if not rows.is_empty():
		low = rows[0].temperature_k
		high = low
		for row in rows:
			low = minf(low,row.temperature_k)
			high = maxf(high,row.temperature_k)
	queue_redraw()

func highlight(index: int) -> void:
	if index == selected: return
	selected = index
	queue_redraw()

func _pitch() -> float:
	return (size.y-FIRST-66.0)/trays

func stage_y(index: int) -> float:
	return FIRST + index*_pitch()

func _gui_input(event: InputEvent) -> void:
	if rows.is_empty(): return
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		var i := roundi((event.position.y-FIRST)/_pitch())
		if event.position.y < FIRST-12 or event.position.y > stage_y(trays)+18: return
		if i >= 0 and i < rows.size():
			picked.emit(i)
			accept_event()
	elif event is InputEventKey and event.pressed and event.keycode in [KEY_UP,KEY_DOWN]:
		picked.emit(clampi(selected + (1 if event.keycode == KEY_DOWN else -1),0,rows.size()-1))
		accept_event()

func _text(x: float, y: float, caption: String, color := Palette.PAPER) -> void:
	var face := Palette.body_font()
	var width := face.get_string_size(caption,HORIZONTAL_ALIGNMENT_LEFT,-1,Palette.CAPTION).x
	draw_string(face,Vector2(x-width*0.5,y+5),caption,HORIZONTAL_ALIGNMENT_LEFT,-1,Palette.CAPTION,color)

func _pipe(points: PackedVector2Array, color: Color) -> void:
	draw_polyline(points,color,2,true)
	var tip := points[-1]
	var back := tip.direction_to(points[-2])*8
	var wing := back.orthogonal()*0.54
	draw_colored_polygon([tip,tip+back+wing,tip+back-wing],color)

func _exchanger(center: Vector2, color: Color) -> void:
	draw_circle(center,16,Palette.INK)
	draw_circle(center,16,color,false,2,true)
	draw_polyline([center+Vector2(-14,0),center+Vector2(-6,0),center+Vector2(-3,-8),
		center+Vector2(3,8),center+Vector2(6,0),center+Vector2(14,0)],color,2,true)

func _draw() -> void:
	if trays < 2: return
	draw_rect(Rect2(Vector2.ZERO,size),Palette.SURFACE)
	if has_focus(): draw_rect(Rect2(Vector2.ONE,size-Vector2(2,2)),Palette.ACCENT,false,2)
	var base := stage_y(trays)
	var end := stage_y(trays-1)+15
	var shell := Rect2(TOWER-26,FIRST-17,52,end-FIRST+17)
	var steel := Palette.box(Palette.INK,0)
	steel.set_corner_radius_all(18)
	steel.set_border_width_all(2)
	steel.border_color = Palette.MUTED
	draw_style_box(steel,shell)
	if selected >= 0:
		draw_rect(Rect2(6,stage_y(selected)-9,size.x-12,18),Color(Palette.ACCENT,0.18))
	for i in trays:
		var y := stage_y(i)
		var tone := Palette.ACCENT if i == selected else Palette.PAPER
		var offset := -4 if i%2 else 4
		draw_line(Vector2(TOWER-20+offset,y+7),Vector2(TOWER+20+offset,y+7),Palette.BORDER,2)
		_text(TOWER,y-1,str(i+1),tone)
	var inlet := stage_y(feed-1)
	_text(28,inlet-12,"进料",Palette.ACCENT)
	_pipe([Vector2(10,inlet),Vector2(69,inlet)],Palette.ACCENT)
	# The condenser splits the overhead into distillate and reflux.
	_pipe([Vector2(TOWER,shell.position.y),Vector2(TOWER,25),Vector2(KETTLE-16,25)],Palette.PAPER)
	_exchanger(Vector2(KETTLE,25),Palette.GOOD)
	_text(51,25,"全凝器",Palette.GOOD)
	_pipe([Vector2(KETTLE+16,25),Vector2(252,25)],Palette.GOOD)
	_text(285,25,"馏出液",Palette.GOOD)
	draw_circle(Vector2(201,25),3,Palette.GOOD)
	_pipe([Vector2(201,25),Vector2(201,58),Vector2(129,58),Vector2(122,FIRST-5)],Palette.GOOD)
	_text(166,49,"回流",Palette.GOOD)
	# Liquid enters the kettle, vapour returns to the bottom tray.
	_pipe([Vector2(TOWER,end),Vector2(TOWER,base),Vector2(KETTLE-16,base)],Palette.MUTED)
	_exchanger(Vector2(KETTLE,base),Palette.ACCENT)
	_text(51,base,"再沸器",Palette.ACCENT)
	_pipe([Vector2(KETTLE,base-16),Vector2(KETTLE,end-15),Vector2(123,end-15)],Palette.ACCENT)
	_pipe([Vector2(KETTLE,base+16),Vector2(KETTLE,base+44),Vector2(252,base+44)],Palette.ACCENT)
	_text(285,base+44,"塔底液",Palette.ACCENT)
	if rows.is_empty():
		_text((LEFT+size.x)/2,size.y/2-12,"温度与组成",Palette.PAPER)
		_text((LEFT+size.x)/2,size.y/2+12,"计算成功后显示",Palette.MUTED)
		return
	_draw_plots()

func _span() -> float:
	return (size.x-LEFT-54)/2

func point(index: int, series: int) -> Vector2:
	var row: Dictionary = rows[index]
	var x := LEFT
	if series == 0:
		x += _span()*(inverse_lerp(low,high,row.temperature_k) if high > low else 0.5)
	else:
		x += _span()+36+_span()*(row.liquid_butane_fraction if series == 1 else row.vapor_butane_fraction)
	return Vector2(x,stage_y(index))

func _draw_plots() -> void:
	var mid := LEFT+_span()
	var bottom := stage_y(trays)
	var right := mid+36
	_text(LEFT+_span()/2,58,"温度 K",Palette.ACCENT)
	_text(right+_span()/2,58,"正丁烷摩尔分率",Palette.PAPER)
	for x in [LEFT,mid,right,right+_span()]:
		draw_line(Vector2(x,FIRST-6),Vector2(x,bottom+6),Palette.BORDER)
	_text(LEFT,bottom+20,"%.2f" % low,Palette.ACCENT)
	_text(mid,bottom+20,"%.2f" % high,Palette.ACCENT)
	_text(right,bottom+20,"0",Palette.MUTED)
	_text(right+_span(),bottom+20,"1",Palette.MUTED)
	_text(right+_span()*0.5-24,bottom+44,"液 x",Palette.GOOD)
	_text(right+_span()*0.5+24,bottom+44,"汽 y",Palette.PAPER)
	for series in 3:
		var color: Color = [Palette.ACCENT,Palette.GOOD,Palette.PAPER][series]
		var path := PackedVector2Array()
		for i in rows.size():
			path.append(point(i,series))
		draw_polyline(path,color,2,true)
		for i in rows.size():
			var radius := 5 if i == selected else 3
			if series == 2:
				draw_circle(path[i],radius+1,color,false,1.5,true)
			else:
				draw_circle(path[i],radius,color)
