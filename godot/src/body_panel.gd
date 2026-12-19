extends VBoxContainer

signal treatment(part: int, slot: int, action_id: int)
const Palette = preload("res://src/interface_theme.gd")
const PARTS := ["头部", "躯干", "左臂", "右臂", "左腿", "右腿"]
const EFFECTS := ["短休恢复减慢", "短休恢复减慢", "近战间隔延长", "近战间隔延长", "步行与跳跃减弱", "步行与跳跃减弱"]

var targets: Array[Button] = []
var selected := 0
var summary := Label.new()
var status := Label.new()
var progress := ProgressBar.new()
var action := Button.new()
var slot := -1
var action_id := 0

func _init() -> void:
	add_theme_constant_override("separation", Palette.GAP)
	add_child(summary)
	var grid := GridContainer.new()
	grid.columns = 2
	grid.add_theme_constant_override("h_separation", Palette.GAP)
	grid.add_theme_constant_override("v_separation", Palette.GAP)
	add_child(grid)
	for i in PARTS.size():
		var target := Button.new()
		target.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		target.custom_minimum_size.y = 68
		target.alignment = HORIZONTAL_ALIGNMENT_LEFT
		target.pressed.connect(select_part.bind(i))
		grid.add_child(target)
		targets.append(target)
	var help := Label.new()
	help.text = "方向键选择部位，Enter 包扎或取消。保持静止 3 秒，成功消耗 1 件绷带。\n止血后按 Z 短休恢复伤势。食水均需超过 60%，体温至少 35°C。出生区按 K 可补给。"
	help.add_theme_color_override("font_color", Palette.MUTED)
	add_child(help)
	progress.show_percentage = false
	progress.custom_minimum_size.y = 8
	add_child(progress)
	var row := HBoxContainer.new()
	add_child(row)
	status.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	status.clip_text = true
	row.add_child(status)
	action.custom_minimum_size = Vector2(228,40)
	action.theme_type_variation = Palette.PRIMARY
	action.pressed.connect(apply)
	row.add_child(action)

func select_part(index: int) -> void:
	selected = index
	targets[index].grab_focus()

func apply() -> void:
	if not action.disabled and is_visible_in_tree():
		treatment.emit(selected,slot,action_id)

func key(code: Key) -> bool:
	match code:
		KEY_UP: select_part(posmod(selected - 2, 6))
		KEY_DOWN: select_part((selected + 2) % 6)
		KEY_LEFT, KEY_RIGHT: select_part(selected ^ 1)
		KEY_ENTER, KEY_KP_ENTER: apply()
		_: return false
	return true

func update_view(state: Dictionary) -> void:
	var count := 0
	slot = -1
	for i in state.inventory_slots.size():
		var stack: Dictionary = state.inventory_slots[i]
		if stack.get("item_id","") == "exa:bandage":
			if slot == -1: slot = i
			count += stack.quantity
	summary.text = "饱食 %.1f%%     水分 %.1f%%     疲劳 %.1f%%     体温 %.2f°C     绷带 × %d" % [state.food / 100.0,state.water / 100.0,state.fatigue / 100.0,state.temperature / 100.0,count]
	var exposure: String = state.shelter
	if state.snow_ground: exposure += " 雪冰"
	if state.high_ground: exposure += " 高地"
	if state.night: exposure += " 夜"
	if state.active_motion: exposure += " 活动"
	var recovery := "失温暂停回血" if state.cold_blocks_heal else ("寒冷减慢回血" if not state.cold.is_empty() else "体温正常")
	summary.text += "\n%s    %s    近战间隔 %.2f 秒" % [exposure,recovery,state.melee_ticks / 30.0]
	if state.damage_in > 0: summary.text += "    饥渴 %d 秒后扣血" % state.damage_in
	if state.cold_damage_in > 0: summary.text += "    失温 %d 秒后扣血" % state.cold_damage_in
	for i in targets.size():
		var w: Dictionary = state.wounds[i]
		var condition := "已包扎" if w.bandaged else "无流血"
		if w.bleeding > 0: condition = "流血 %d 级" % w.bleeding
		var target := targets[i]
		target.text = "  %s %s     损伤 %d / 100     %s\n       %s" % ["›" if i == selected else " ", PARTS[i], w.damage, condition, EFFECTS[i] if w.damage > 0 else "功能正常"]
		target.add_theme_color_override("font_color", Palette.DANGER if w.bleeding > 0 else (Palette.ACCENT if w.damage > 0 else Palette.PAPER))
	action_id = state.dressing_id
	progress.max_value = state.dressing_ticks
	progress.value = state.dressing_ticks - state.dressing_remaining if action_id else 0
	action.disabled = not action_id and (slot < 0 or state.rest_id > 0 or state.wounds[selected].bleeding == 0)
	action.text = "取消包扎   Enter" if action_id else "包扎%s   Enter" % PARTS[selected]
	if action_id:
		status.text = "正在包扎%s    还需 %.1f 秒" % [PARTS[state.dressing_part],state.dressing_remaining / 30.0]
	elif state.rest_id > 0:
		status.text = "请先关闭背包，按 Z 结束短休。"
	elif not state.get("use_feedback","").is_empty():
		status.text = state.use_feedback
	elif slot < 0:
		status.text = "没有绷带。出生区按 K 补给。"
	else:
		status.text = "选择流血部位进行包扎。"
