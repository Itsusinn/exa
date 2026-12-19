extends PanelContainer
signal transfer_requested(request: Dictionary)
signal move_requested(revision: int, source: int, target: int, quantity: int)
signal quick_move_requested(revision: int, slot: int)
signal close_requested
const Slot = preload("res://src/item_slot.gd")
const Palette = preload("res://src/interface_theme.gd")
var player_slots: Array = []
var chest_slots: Array = []
var chest_section: VBoxContainer
var details: VBoxContainer
var feedback: Label
var heading: Label
var carry: Label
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
var mass: Label
var volume: Label
var durability: Label
var condition: ProgressBar
var filters: Array[Button] = []
var filter_index := 0
var numeric_font := Palette.technical_font()

func _ready() -> void:
	set_anchors_and_offsets_preset(Control.PRESET_CENTER)
	add_theme_stylebox_override("panel", Palette.box(Palette.INK, 16))
	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 8)
	add_child(column)
	var top := HBoxContainer.new()
	top.add_theme_constant_override("separation", 16)
	column.add_child(top)
	heading = _label(top, "物品栏", 22)
	heading.add_theme_font_override("font", Palette.display_font())
	heading.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	carry = _label(top, "", 15)
	carry.add_theme_font_override("font", numeric_font)
	carry.add_theme_color_override("font_color", Palette.ACCENT)
	var close := _button(top, "关闭  Esc")
	close.pressed.connect(func(): close_requested.emit())

	var body := HBoxContainer.new()
	body.add_theme_constant_override("separation", 16)
	column.add_child(body)
	var grids := VBoxContainer.new()
	grids.add_theme_constant_override("separation", 8)
	body.add_child(grids)
	var categories := HBoxContainer.new()
	categories.add_theme_constant_override("separation", 4)
	grids.add_child(categories)
	for caption in ["全部", "可堆叠", "有耐久", "数据不全"]:
		var button := _button(categories, caption)
		button.pressed.connect(_filter.bind(filters.size()))
		filters.append(button)

	chest_section = VBoxContainer.new()
	chest_section.add_theme_constant_override("separation", 4)
	grids.add_child(chest_section)
	_label(chest_section, "箱子    /    Shift + 点击取出", 14)
	var chest_grid := _grid(chest_section, 8)
	for i in range(24): chest_slots.append(_slot(chest_grid,"chest",i))
	_label(grids,"背包",15)
	var bag_grid := _grid(grids, 9)
	player_slots.resize(36)
	for i in range(9,36): player_slots[i] = _slot(bag_grid,"player",i)
	_label(grids,"快捷栏",15)
	var bar := _grid(grids, 9)
	for i in range(9):
		player_slots[i] = _slot(bar,"player",i)
		player_slots[i].number = str(i+1)
	_build_details(body)
	feedback = _label(column,"",14)
	feedback.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	feedback.custom_minimum_size.y = 24
	minimum_size_changed.connect(_fit)
	get_viewport().size_changed.connect(_fit)
	visibility_changed.connect(_visibility_changed)
	hide()

func _visibility_changed() -> void:
	if visible:
		_fit.call_deferred()
		_refresh_details.call_deferred()
	else:
		hovered_slot = null

func _fit() -> void:
	if not visible: return
	size = get_combined_minimum_size()
	pivot_offset = size * 0.5
	position = (get_viewport_rect().size - size) * 0.5
	var available := get_viewport_rect().size - Vector2(32, 32)
	scale = Vector2.ONE * clampf(minf(available.x / size.x, available.y / size.y), 0.01, 1.0)

func _grid(parent: Node, columns: int) -> GridContainer:
	var grid := GridContainer.new()
	grid.columns = columns
	grid.add_theme_constant_override("h_separation", 4)
	grid.add_theme_constant_override("v_separation", 4)
	parent.add_child(grid)
	return grid

func _button(parent: Node, caption: String) -> Button:
	var button := Button.new()
	button.text = caption
	button.add_theme_font_size_override("font_size", 14)
	button.add_theme_stylebox_override("normal", Palette.box(Palette.SURFACE, 8))
	button.add_theme_stylebox_override("hover", Palette.box(Palette.HOVER, 8))
	button.add_theme_stylebox_override("pressed", Palette.box(Palette.INK, 8))
	parent.add_child(button)
	return button

func _build_details(body: Container) -> void:
	var card := PanelContainer.new()
	card.add_theme_stylebox_override("panel", Palette.box(Palette.SURFACE, 16))
	body.add_child(card)
	details = VBoxContainer.new()
	details.custom_minimum_size.x = 240
	details.add_theme_constant_override("separation", 8)
	card.add_child(details)
	origin = _label(details, "", 14)
	origin.add_theme_color_override("font_color", Palette.ACCENT)
	preview = Control.new()
	preview.custom_minimum_size.y = 96
	preview.size_flags_vertical = Control.SIZE_EXPAND_FILL
	preview.draw.connect(_draw_preview)
	preview.resized.connect(preview.queue_redraw)
	details.add_child(preview)
	item_name = _label(details, "", 20)
	item_name.clip_text = true
	item_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	item_name.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	item_name.add_theme_font_override("font", Palette.display_font())
	details.add_child(HSeparator.new())
	amount = _property_row("数量 / 上限")
	mass = _property_row("整组重量")
	volume = _property_row("整组体积")
	durability = _property_row("耐久")
	condition = ProgressBar.new()
	condition.show_percentage = false
	condition.custom_minimum_size.y = 4
	condition.add_theme_stylebox_override("background", Palette.box(Palette.INK, 0))
	details.add_child(condition)
	details.add_child(HSeparator.new())
	_hint("左键或拖动", "移动 / 合并 / 交换")
	_hint("右键", "取半组 / 放入 1 个")
	_hint("Shift + 点击", "快速转移")

func _hint(action: String, description: String) -> void:
	var row := HBoxContainer.new()
	details.add_child(row)
	_label(row, action, 14).custom_minimum_size.x = 96
	_label(row, description, 14).add_theme_color_override("font_color", Palette.MUTED)

func _property_row(caption: String) -> Label:
	var row := HBoxContainer.new()
	details.add_child(row)
	var title := _label(row, caption, 14)
	title.add_theme_color_override("font_color", Palette.MUTED)
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var value := _label(row, "", 15)
	value.add_theme_font_override("font", numeric_font)
	return value

func _draw_preview() -> void:
	var center := preview.size * 0.5
	var side := minf(160, preview.size.y - 8)
	var rect := Rect2(center - Vector2.ONE * side * 0.5, Vector2.ONE * side)
	if preview_item.is_empty():
		preview.draw_rect(rect.grow(-8), Palette.MUTED, false, 1)
	else:
		Slot.draw_icon(preview, preview_item, rect)

func _filter(index: int) -> void:
	filter_index = index
	for i in range(filters.size()):
		filters[i].add_theme_color_override("font_color", Palette.ACCENT if i == index else Palette.MUTED)
	for slot in player_slots + chest_slots:
		var item: Dictionary = slot.item
		var matches := true
		if not item.is_empty():
			match index:
				1: matches = item.get("stack_limit", 1) > 1
				2: matches = item.has("durability")
				3: matches = not item.get("mass_g", 0) or not item.get("volume_ml", 0)
		slot.modulate = Color.WHITE if matches else Color(1, 1, 1, 0.4)

func _hover(slot: Slot) -> void:
	hovered_slot = slot
	_refresh_details()

func _refresh_details() -> void:
	if snapshot.is_empty(): return
	var slot: Slot = player_slots[snapshot.selected_slot]
	var mode := "当前"
	if not selected.is_empty():
		slot = chest_slots[selected.slot] if selected.area == "chest" else player_slots[selected.slot]
		mode = "选中"
	elif hovered_slot != null and hovered_slot.is_visible_in_tree() and not hovered_slot.item.is_empty():
		slot = hovered_slot
		mode = "查看"
	var section := "箱子" if slot.area == "chest" else ("快捷栏" if slot.index < 9 else "背包")
	var number: int = slot.index - 8 if section == "背包" else slot.index + 1
	origin.text = "%s    /    %s  %02d" % [mode, section, number]
	preview_item = slot.item
	preview.queue_redraw()
	item_name.text = preview_item.get("name", "悬停物品查看详情")
	item_name.tooltip_text = item_name.text
	amount.text = "—" if preview_item.is_empty() else "%d / %d" % [preview_item.quantity, preview_item.get("stack_limit", snapshot.stack_limit)]
	mass.text = _measure("mass_g", "kg")
	volume.text = _measure("volume_ml", "L")
	var maximum := int(preview_item.get("durability_max", 0))
	var current := int(preview_item.get("durability", 0))
	durability.text = "%d / %d" % [current, maximum] if maximum > 0 else "—"
	condition.modulate.a = 1.0 if maximum > 0 else 0.0
	var tint := Palette.DANGER if current <= maximum * 0.2 else Palette.GOOD
	durability.add_theme_color_override("font_color", tint if maximum > 0 else Palette.MUTED)
	if maximum > 0:
		condition.max_value = maximum
		condition.value = current
		condition.add_theme_stylebox_override("fill", Palette.box(tint, 0))

func _measure(key: String, unit: String) -> String:
	if preview_item.is_empty(): return "—"
	var value := int(preview_item.get(key, 0))
	return "%.3f %s" % [value / 1000.0, unit] if value > 0 else "未知"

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
	slot.activated.connect(_activate)
	slot.dropped.connect(_drop)
	return slot

func clear_selection() -> void:
	selected = {}

func update_view(state: Dictionary, with_chest: bool) -> void:
	# Drag payloads depend on both revisions, even if a slot looks identical.
	var unchanged: bool = (
		not snapshot.is_empty()
		and is_same(snapshot.inventory_slots,state.inventory_slots)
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
	heading.text = "箱子 / %d 格已用" % view.get("items",[]).size() if with_chest else "物品栏 / 36 格"
	carry.text = "随身  %.2f kg   ·   %.2f L" % [state.carry_mass_g / 1000.0, state.carry_volume_ml / 1000.0]
	if state.carry_unmeasured > 0:
		carry.text += "   ·   %d 件数据不全" % state.carry_unmeasured
	if not selected.is_empty() and (selected.inventory_revision != state.inventory_revision or selected.revision != view.get("revision",-1)): clear_selection()
	rendered_selection = selected.duplicate()
	feedback.text = state.container_error if not state.container_error.is_empty() else "分类仅高亮匹配物品，所有槽位均可操作"
	feedback.add_theme_color_override("font_color", Palette.DANGER if not state.container_error.is_empty() else Palette.MUTED)
	if not selected.is_empty():
		var prompt := "已选中 %d 个 · 点击目标槽位（Esc 取消）" % selected.quantity
		feedback.text = prompt if state.container_error.is_empty() else "%s    /    %s" % [state.container_error, prompt]
	for i in range(36):
		player_slots[i].update_slot(state.inventory_slots[i],i == state.selected_slot,selected.get("area","") == "player" and selected.get("slot",-1) == i,_payload("player",i))
	for i in range(24):
		chest_slots[i].update_slot(_item("chest",i),false,selected.get("area","") == "chest" and selected.get("slot",-1) == i,_payload("chest",i))

	_filter(filter_index)
	_refresh_details()

func _item(area: String, index: int) -> Dictionary:
	var items: Array = snapshot.get("inventory_slots",[]) if area == "player" else view.get("items",[])
	return items[index] if index >= 0 and index < items.size() else {}

func _payload(area: String, index: int) -> Dictionary:
	var item := _item(area,index)
	if item.is_empty(): return {}
	return {"kind":"inventory_stack","area":area,"slot":index,"quantity":mini(int(item.quantity),int(item.get("stack_limit",snapshot.stack_limit))),"inventory_revision":snapshot.inventory_revision,"revision":view.get("revision",-1),"position":view.get("position",Vector3i.ZERO)}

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
	else:
		var moving := selected.duplicate(true)
		if mouse_button == MOUSE_BUTTON_RIGHT: moving.quantity = 1
		_drop(area,index,moving)

func _drop(area: String, index: int, source: Dictionary) -> void:
	clear_selection()
	if source.area == area and source.slot == index: return
	if source.area == "player" and area == "player":
		move_requested.emit(source.inventory_revision,source.slot,index,source.quantity)
	elif not view.is_empty() and source.area != area:
		_transfer(source,index if area == "player" else -1)

func _transfer(source: Dictionary, target: int) -> void:
	transfer_requested.emit({"position":source.position,"revision":source.revision,"inventory_revision":source.inventory_revision,"slot":source.slot,"quantity":source.quantity,"deposit":source.area == "player","target":target})
