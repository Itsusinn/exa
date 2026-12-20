extends VBoxContainer
## Presentation only. The bridge supplies quantities, conditions and eligibility.
const Palette = preload("res://src/interface_theme.gd")
const Icons = preload("res://src/item_icons.gd")

static func title(row: Dictionary) -> String:
	match row.operation_type:
		"dismantle":
			return row.operation.trim_prefix("拆解 ")
		"repair":
			var kind := "修理"
			if row.recipe_id.ends_with("_small"): kind = "小修"
			elif row.recipe_id.ends_with("_standard"): kind = "常修"
			return "%s   +%d 耐久" % [kind, row.restore]
	var item: Dictionary = row.outputs[0]
	if row.materials.size() == 1:
		return "%s  ·  %s" % [item.name, row.materials[0].name]
	return item.name

static func slot_name(slot: int) -> String:
	return "快捷栏 %d" % (slot + 1) if slot < 9 else "背包 %d" % (slot - 8)

static func instance_text(item: Dictionary) -> String:
	var text := "%s    %s ×%d" % [slot_name(item.slot), item.name, item.quantity]
	if not item.instance_id.is_empty():
		text += "    耐久 %d/%d    #%s" % [item.durability, item.durability_max, item.instance_id.right(8)]
	return text

static func reward_text(recipe: Dictionary, skills_view: Array) -> String:
	for skill in skills_view:
		if skill.skill != recipe.skill: continue
		var room: int = skill.max_xp - skill.xp
		if room <= 0 or skill.next_xp < 0: return "经验已满"
		if room < recipe.experience: return "成功最多 +%d 经验" % room
		return "成功 +%d 经验" % recipe.experience
	return "经验信息暂缺"

static func label(parent: Control, text: String, tone := Palette.PAPER, pixels := Palette.BODY) -> Label:
	var result := Label.new()
	result.text = text
	result.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	result.size_flags_horizontal = SIZE_EXPAND_FILL
	result.add_theme_color_override("font_color", tone)
	result.add_theme_font_size_override("font_size", pixels)
	parent.add_child(result)
	return result

func clear() -> void:
	for child in get_children():
		remove_child(child)
		child.queue_free()

func line(item: Dictionary, text: String, tone := Palette.PAPER, pixels := Palette.BODY) -> void:
	var row := HBoxContainer.new()
	add_child(row)
	var icon := Control.new()
	icon.mouse_filter = MOUSE_FILTER_IGNORE
	icon.custom_minimum_size = Vector2(28, 28)
	icon.size_flags_vertical = SIZE_SHRINK_CENTER
	row.add_child(icon)
	icon.draw.connect(func(): Icons.draw_icon(icon, item, Rect2(Vector2.ZERO, icon.size)))
	label(row, text, tone, pixels)

func describe(recipe: Dictionary, skills_view: Array, choose: Callable) -> void:
	if recipe.requires_target:
		line({"item_id":recipe.target_item_id}, recipe.operation, Palette.ACCENT, Palette.EMPHASIS)
	else:
		line(recipe.outputs[0], recipe.outputs_text, Palette.ACCENT, Palette.EMPHASIS)
	var skill := "%s %d 级   /   需要 %d 级" % [recipe.skill, recipe.current_level, recipe.required_level]
	label(self, "%s    ·    %.1f 秒    ·    %s" % [skill, recipe.duration_seconds, reward_text(recipe, skills_view)],
		Palette.DANGER if recipe.current_level < recipe.required_level else Palette.PAPER)
	if recipe.requires_target:
		if not recipe.targets.is_empty():
			label(self, "随身目标  ·  选择一件" if recipe.operation_type == "repair" else "随身目标  ·  从所选格拆解一件", Palette.MUTED)
		for target in recipe.targets:
			var button := Button.new()
			button.text = instance_text(target)
			button.tooltip_text = target.instance_id
			button.alignment = HORIZONTAL_ALIGNMENT_LEFT
			button.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
			button.custom_minimum_size.y = 42
			add_child(button)
			button.pressed.connect(choose.bind(button, target))
			if not target.available: label(self, target.reason, Palette.DANGER, Palette.CAPTION)
		if recipe.operation_type == "dismantle":
			for item in recipe.outputs:
				line(item, "回收   %s ×%d" % [item.name, item.quantity], Palette.GOOD)
	if not recipe.materials.is_empty():
		label(self, "随身材料    已有 / 需要", Palette.MUTED)
		for item in recipe.materials:
			line(item, "%s    %d / %d" % [item.name, item.have, item.required],
				Palette.GOOD if item.enough else Palette.DANGER)
	if not recipe.tools.is_empty():
		label(self, "所需工具", Palette.MUTED)
		for tool in recipe.tools:
			var wear := "%s    磨损 %d 点耐久" % [tool.name, tool.required_wear]
			if tool.instances.is_empty(): wear += "    未携带"
			line(tool, wear, Palette.DANGER if tool.instances.is_empty() else Palette.PAPER)
			for item in tool.instances:
				var description := label(self, instance_text(item), Palette.GOOD if item.enough else Palette.DANGER)
				description.tooltip_text = item.instance_id
				description.mouse_filter = MOUSE_FILTER_PASS
	label(self, "只用随身物品，完成时才消耗材料、磨损工具。\n世界继续运行。移动、攻击或受伤会中断行动。", Palette.MUTED, Palette.CAPTION)

func skills(state: Dictionary, choose: Callable) -> void:
	var job: String = state.profession if not state.profession.is_empty() else "未选择"
	label(self, "第 %d 代    ·    %s" % [state.life_generation, job], Palette.ACCENT, Palette.EMPHASIS)
	label(self, "职业每代只能选一次，只加初始经验，不发装备。可以先练习再选，继任后重新练习。\n实践能提升技能，缩短耗时并解锁进阶配方。", Palette.MUTED)
	for index in state.skills.size():
		var skill: Dictionary = state.skills[index]
		var row := HBoxContainer.new()
		add_child(row)
		var info := VBoxContainer.new()
		info.size_flags_horizontal = SIZE_EXPAND_FILL
		row.add_child(info)
		var progress := "已满级" if skill.next_xp < 0 else "下一级 %d 经验" % skill.next_xp
		label(info, "%s   %d 级     %d 经验   ·   %s" % [skill.skill, skill.level, skill.xp, progress])
		var meter := ProgressBar.new()
		meter.show_percentage = false
		meter.custom_minimum_size.y = 7
		meter.max_value = skill.next_xp if skill.next_xp > 0 else skill.xp + 1
		meter.min_value = skill.thresholds[skill.level]
		meter.add_theme_stylebox_override("fill", Palette.box(Palette.GOOD, 0))
		meter.add_theme_stylebox_override("background", Palette.box(Palette.BORDER, 0))
		meter.value = skill.xp if skill.next_xp > 0 else meter.max_value
		info.add_child(meter)
		if state.profession.is_empty():
			var select := Button.new()
			select.text = "%s    +%d %s经验" % [skill.profession, skill.bonus_xp, skill.skill]
			select.custom_minimum_size.x = 218
			select.disabled = not state.can_choose
			row.add_child(select)
			select.pressed.connect(choose.bind(select, state.catalog_version, index, skill))
