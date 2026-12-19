extends VBoxContainer
signal transfer_requested(request: Dictionary)
signal move_requested(revision: int, source: int, target: int, quantity: int)
signal quick_move_requested(revision: int, slot: int)
signal use_requested(slot: int, item_id: String)
var consume := Button.new()
var use_index := -1
signal stack_selected(slot: Control)
const Slot = preload("res://src/item_slot.gd")
const Display = preload("res://src/item_display.gd")
const Palette = preload("res://src/interface_theme.gd")

var player_slots: Array = []
var chest_slots: Array = []
var chest_section: VBoxContainer
var storage_title: Label
var spaces: Dictionary = {}
var details: VBoxContainer
var feedback: Label
var carry := Label.new()
var view: Dictionary = {}
var selected: Dictionary = {}
var snapshot: Dictionary = {}
var rendered_selection: Dictionary = {}

var preview: Control
var preview_item: Dictionary = {}
var hovered_slot: Slot
var origin: Label
var item_name: Label
var amount: Label
var amount_title: Label
var mass: Label
var volume: Label
var durability: Label
var condition: ProgressBar
var move_hint: Label
var quick_hint: Label
var filters: Array[Button] = []
var filter_index := 0

func _ready() -> void:
	carry.add_theme_font_override("font", Palette.technical_font())
	carry.add_theme_color_override("font_color", Palette.GOOD)
	var body := HBoxContainer.new()
	body.add_theme_constant_override("separation", Palette.INSET)
	add_child(body)
	var grids := VBoxContainer.new()
	body.add_child(grids)
	var categories := HBoxContainer.new()
	categories.add_theme_constant_override("separation", 2)
	grids.add_child(categories)
	for caption in ["全部", "方块", "设备", "工具", "补给", "可堆叠", "其他", "数据不全"]:
		var button := Button.new()
		button.text = caption
		button.toggle_mode = true
		button.add_theme_font_size_override("font_size", Palette.CAPTION)
		button.pressed.connect(_filter.bind(filters.size()))
		categories.add_child(button)
		filters.append(button)

	chest_section = VBoxContainer.new()
	grids.add_child(chest_section)
	var chest_grid := _grid(chest_section, "箱子", 8)
	for i in 24:
		var slot := _slot(chest_grid, "chest", i)
		slot.custom_minimum_size = Vector2(59, 46)
		chest_slots.append(slot)
	var bag_grid := _grid(grids, "背包", 9)
	player_slots.resize(36)
	for i in range(9,36): player_slots[i] = _slot(bag_grid,"player",i)
	var bar := _grid(grids, "快捷栏", 9)
	for i in 9:
		player_slots[i] = _slot(bar,"player",i)
		player_slots[i].number = str(i+1)
	_build_details(body)
	feedback = _label(self,"",Palette.BODY)
	feedback.add_theme_stylebox_override("normal", Palette.box(Palette.SURFACE,6))
	feedback.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	feedback.custom_minimum_size.y = 22
	visibility_changed.connect(_visibility_changed)
	hide()

func _visibility_changed() -> void:
	if visible: _refresh_details.call_deferred()
	else: hovered_slot = null

func _grid(parent: Node, title: String, columns: int) -> GridContainer:
	var section := VBoxContainer.new()
	section.add_theme_constant_override("separation", 4)
	parent.add_child(section)
	var row := HBoxContainer.new()
	section.add_child(row)
	var heading := _label(row, title, Palette.BODY)
	heading.add_theme_font_override("font", Palette.display_font())
	if parent == chest_section: storage_title = heading
	var space := _label(row, "", Palette.BODY)
	space.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	space.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	space.add_theme_font_override("font", Palette.technical_font())
	spaces[title] = space
	var grid := GridContainer.new()
	grid.columns = columns
	grid.add_theme_constant_override("h_separation", 4)
	grid.add_theme_constant_override("v_separation", 4)
	section.add_child(grid)
	return grid

func _space(title: String, free: int, total: int) -> void:
	var label: Label = spaces[title]
	label.text = "空位  %d / %d" % [free, total]
	label.add_theme_color_override("font_color", Palette.GOOD if free else Palette.ACCENT)

func _build_details(body: Container) -> void:
	details = VBoxContainer.new()
	details.custom_minimum_size = Vector2(284, 370)
	details.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	details.add_theme_constant_override("separation", 5)
	body.add_child(details)
	origin = _label(details, "", Palette.CAPTION)
	origin.add_theme_color_override("font_color", Palette.ACCENT)
	item_name = _label(details, "", Palette.TITLE)
	item_name.clip_text = true
	item_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	item_name.add_theme_font_override("font", Palette.display_font())
	preview = Control.new()
	preview.custom_minimum_size.y = 68
	preview.add_theme_stylebox_override("panel", Palette.box(Palette.SURFACE,0))
	preview.size_flags_vertical = Control.SIZE_EXPAND_FILL
	preview.draw.connect(_draw_preview)
	preview.resized.connect(preview.queue_redraw)
	details.add_child(preview)
	amount = _property_row("数量 / 上限", Palette.EMPHASIS)
	amount_title = amount.get_parent().get_child(0)
	amount.add_theme_color_override("font_color", Palette.ACCENT)
	durability = _property_row("耐久", Palette.EMPHASIS)
	condition = ProgressBar.new()
	condition.show_percentage = false
	condition.custom_minimum_size.y = 5
	condition.add_theme_stylebox_override("background", Palette.box(Palette.SURFACE, 0))
	details.add_child(condition)
	mass = _property_row("整组重量")
	volume = _property_row("整组体积")
	move_hint = _hint("左键 / 拖动", "")
	_hint("右键", "取半组或放入 1 个")
	quick_hint = _hint("Shift + 点击", "")
	details.add_child(consume)
	consume.hide()
	consume.pressed.connect(func():
		if consume.visible and use_index >= 0:
			use_requested.emit(use_index, preview_item.item_id)
	)

func _hint(action: String, description: String) -> Label:
	var row := HBoxContainer.new()
	details.add_child(row)
	_label(row, action, Palette.CAPTION).custom_minimum_size.x = 100
	var hint := _label(row, description, Palette.CAPTION)
	hint.add_theme_color_override("font_color", Palette.MUTED)
	return hint

func _property_row(caption: String, pixels := Palette.BODY) -> Label:
	var row := HBoxContainer.new()
	details.add_child(row)
	var title := _label(row, caption, Palette.CAPTION)
	title.add_theme_color_override("font_color", Palette.MUTED)
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var value := _label(row, "", pixels)
	value.add_theme_font_override("font", Palette.technical_font())
	return value

func _draw_preview() -> void:
	preview.draw_style_box(preview.get_theme_stylebox("panel"),Rect2(Vector2.ZERO,preview.size))
	if preview_item.is_empty(): return
	var side := minf(152, preview.size.y - 8)
	var extent := Vector2.ONE * side
	Slot.draw_icon(preview, preview_item, Rect2((preview.size - extent) * 0.5, extent))

func _tags(item: Dictionary) -> Array:
	if item.is_empty(): return []
	var tags := [Display.category(item)]
	if item.get("stack_limit", 1) > 1: tags.append("可堆叠")
	if not item.get("mass_g", 0) or not item.get("volume_ml", 0): tags.append("数据不全")
	return tags

func _filter(index: int) -> void:
	var counts := {}
	var slots := player_slots + chest_slots
	for slot in slots:
		for tag in _tags(slot.item):
			counts[tag] = counts.get(tag, 0) + 1
	for button in filters:
		button.visible = button.text not in ["数据不全", "其他"] or counts.has(button.text)
		if button.text != "全部":
			button.tooltip_text = "高亮 %d 组，其他物品仍可操作" % counts.get(button.text, 0)
	filter_index = index if filters[index].visible else 0
	for i in filters.size():
		filters[i].set_pressed_no_signal(i == filter_index)
	for slot in slots:
		slot.matches = filter_index == 0 or slot.item.is_empty() or filters[filter_index].text in _tags(slot.item)
	_feedback()

func _hover(slot: Slot) -> void:
	hovered_slot = slot
	_refresh_details()

func _refresh_details() -> void:
	if snapshot.is_empty(): return
	var slot: Slot = player_slots[snapshot.selected_slot]
	var mode := "当前"
	var focused := get_viewport().gui_get_focus_owner() as Slot
	if not selected.is_empty():
		slot = chest_slots[selected.slot] if selected.area == "chest" else player_slots[selected.slot]
		mode = "选中"
	elif hovered_slot != null and hovered_slot.is_visible_in_tree() and not hovered_slot.item.is_empty():
		slot = hovered_slot
		mode = "查看"
	elif focused != null and focused.is_visible_in_tree() and is_ancestor_of(focused):
		slot = focused
		mode = "查看"
	var chest := slot.area == "chest"
	var section := storage_title.text if chest else ("快捷栏" if slot.index < 9 else "背包")
	var number: int = slot.index - 8 if section == "背包" else slot.index + 1
	origin.text = "%s   %s  %02d" % [mode, section, number]
	preview_item = slot.item
	preview.queue_redraw()
	var verb: String = preview_item.get("use_verb", "")
	use_index = slot.index if not chest and mode != "查看" else -1
	consume.visible = snapshot.get("game_mode","") == "survival" and use_index >= 0 and not verb.is_empty()
	if consume.visible:
		consume.text = "%s一份   ·   %s +%.0f%%" % [verb, "饱食" if verb == "食用" else "水分", preview_item.restore / 100.0]
	var empty := preview_item.is_empty()
	item_name.text = "空位" if empty else Display.item_name(preview_item)
	item_name.tooltip_text = item_name.text
	move_hint.text = "取出到指定格" if chest else "移动、合并或交换"
	if chest_section.visible:
		quick_hint.text = "取出到随身物品" if chest else "存入" + storage_title.text
	else:
		quick_hint.text = "移入背包" if slot.index < 9 else "移到快捷栏"
	for row in [amount, mass, volume]:
		row.get_parent().visible = not empty
	var maximum := int(preview_item.get("durability_max", 0))
	durability.get_parent().visible = maximum > 0
	condition.visible = maximum > 0
	if empty:
		move_hint.text = "选择物品再放入"
		quick_hint.text = "快速转移"
		return
	origin.text += "    ·    " + Display.category(preview_item)
	amount_title.text = "库存数量 / 单次可取" if chest else "数量 / 上限"
	var limit: int = preview_item.get("stack_limit", snapshot.stack_limit)
	amount.text = "%d / %d" % [preview_item.quantity, mini(preview_item.quantity, limit) if chest else limit]
	mass.text = Display.reading(preview_item, "mass_g", "kg")
	volume.text = Display.reading(preview_item, "volume_ml", "L")
	if maximum > 0:
		var tint := Slot.condition_color(preview_item)
		durability.text = "%d / %d" % [preview_item.durability, maximum]
		durability.add_theme_color_override("font_color", tint)
		condition.max_value = maximum
		condition.value = preview_item.durability
		condition.add_theme_stylebox_override("fill", Palette.box(tint, 0))

func _label(parent: Node, text: String, size: int) -> Label:
	var label := Label.new()
	label.text = text
	label.add_theme_font_size_override("font_size",size)
	parent.add_child(label)
	return label

func _slot(parent: Node, area: String, index: int) -> Slot:
	var slot := Slot.new()
	slot.area = area
	slot.index = index
	parent.add_child(slot)
	slot.mouse_entered.connect(_hover.bind(slot))
	slot.mouse_exited.connect(_hover.bind(null))
	slot.focus_entered.connect(_hover.bind(null))
	slot.focus_exited.connect(_refresh_details.call_deferred)
	slot.activated.connect(_activate)
	slot.dropped.connect(_drop)
	return slot

func clear_selection() -> void:
	selected = {}

func _feedback() -> void:
	var message := "方向键选格    Enter 选取    空格取半组    Shift + Enter 快速转移"
	if chest_section.visible: message = "存入时自动合并同类物品，取出时可指定随身空位"
	if filter_index != 0: message = "高亮「%s」    其他槽位仍可操作" % filters[filter_index].text
	if not selected.is_empty():
		message = "已选 %d 个    左键 / Enter 放入    右键 / 空格放 1 个    Esc 取消选择" % selected.quantity
	if not snapshot.get("use_feedback","").is_empty(): message = snapshot.use_feedback
	var error: String = snapshot.container_error
	feedback.text = message if error.is_empty() else error
	if not error.is_empty() and not selected.is_empty():
		feedback.text += "    已选 %d 个    Esc 取消" % selected.quantity
	var tone := Palette.PAPER if selected.is_empty() else Palette.GOOD
	feedback.add_theme_color_override("font_color", tone if error.is_empty() else Palette.DANGER)

func update_view(state: Dictionary, with_chest: bool) -> void:
	# Drag payloads depend on both revisions, even if a slot looks identical.
	var unchanged: bool = (
		not snapshot.is_empty()
		and is_same(snapshot.inventory_slots,state.inventory_slots)
		and snapshot.get("use_feedback","") == state.get("use_feedback","")
		and snapshot.inventory_revision == state.inventory_revision
		and snapshot.selected_slot == state.selected_slot
		and snapshot.container_error == state.container_error
		and chest_section.visible == with_chest
		and (not with_chest or is_same(view,state.container))
		and rendered_selection == selected
	)
	snapshot = state
	if unchanged: return
	view = state.container if with_chest else {}
	chest_section.visible = with_chest
	storage_title.text = view.get("name", "箱子")
	carry.text = "%s    ·    %s" % [Display.measure(state.carry_mass_g, "kg"), Display.measure(state.carry_volume_ml, "L")]
	if state.carry_unmeasured > 0:
		carry.text += "   ·   %d 件数据不全" % state.carry_unmeasured
	if not selected.is_empty() and (selected.inventory_revision != state.inventory_revision or selected.revision != view.get("revision",-1)): clear_selection()
	rendered_selection = selected.duplicate()
	for i in 36:
		player_slots[i].update_slot(state.inventory_slots[i],i == state.selected_slot,selected.get("area","") == "player" and selected.get("slot",-1) == i,_payload("player",i))
	for i in 24:
		chest_slots[i].update_slot(_item("chest",i),false,selected.get("area","") == "chest" and selected.get("slot",-1) == i,_payload("chest",i))
	_space("背包", state.inventory_slots.slice(9).count({}), 27)
	_space("快捷栏", state.inventory_slots.slice(0,9).count({}), 9)
	_space("箱子", 24 - view.get("items",[]).size(), 24)
	_filter(filter_index)
	_refresh_details()

func _item(area: String, index: int) -> Dictionary:
	var items: Array = snapshot.get("inventory_slots",[]) if area == "player" else view.get("items",[])
	return items[index] if index >= 0 and index < items.size() else {}

func _payload(area: String, index: int) -> Dictionary:
	var item := _item(area,index)
	if item.is_empty(): return {}
	return {"kind":"inventory_stack","generation":snapshot.get("generation",0),"life":snapshot.get("life_generation",0),"area":area,"slot":index,"quantity":mini(int(item.quantity),int(item.get("stack_limit",snapshot.stack_limit))),"inventory_revision":snapshot.inventory_revision,"revision":view.get("revision",-1),"position":view.get("position",Vector3i.ZERO)}

func _activate(area: String, index: int, mouse_button: int, quick: bool) -> void:
	var source := _payload(area,index)
	if quick:
		clear_selection()
		if source.is_empty(): return
		if not view.is_empty(): _transfer(source,-1)
		elif area == "player": quick_move_requested.emit(snapshot.inventory_revision,index)
		return
	if selected.is_empty():
		if source.is_empty(): return
		selected = source
		if mouse_button == MOUSE_BUTTON_RIGHT: selected.quantity = ceili(float(source.quantity)/2.0)
		stack_selected.emit(player_slots[index] if area == "player" else chest_slots[index])
	else:
		var moving := selected.duplicate(true)
		if mouse_button == MOUSE_BUTTON_RIGHT: moving.quantity = 1
		_drop(area,index,moving)

func _drop(area: String, index: int, source: Dictionary) -> void:
	clear_selection()
	if source.get("generation",0) != snapshot.get("generation",0) or source.get("life",0) != snapshot.get("life_generation",0): return
	if source.area == area and source.slot == index: return
	if source.area == "player" and area == "player":
		move_requested.emit(source.inventory_revision,source.slot,index,source.quantity)
	elif not view.is_empty() and source.area != area:
		_transfer(source,index if area == "player" else -1)

func _transfer(source: Dictionary, target: int) -> void:
	transfer_requested.emit({"position":source.position,"revision":source.revision,"inventory_revision":source.inventory_revision,"slot":source.slot,"quantity":source.quantity,"deposit":source.area == "player","target":target})
