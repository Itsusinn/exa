extends VBoxContainer
## Catalog controls are immutable per version. Only the live status consumes
## per-tick updates. Closing the page revokes confirmation, not an active job.
const Palette = preload("res://src/interface_theme.gd")
const Details = preload("res://src/crafting_details.gd")
const CATEGORIES := {"craft":"制作", "dismantle":"拆解", "repair":"修理", "skills":"职业与技能"}

var bridge: GameBridge
var accepts_input: Callable
var tabs := {}
var category := "craft"
var recipes := VBoxContainer.new()
var list_scroll := ScrollContainer.new()
var detail_scroll := ScrollContainer.new()
var details := Details.new()
var columns := HBoxContainer.new()
var footer := HBoxContainer.new()
var progress := ProgressBar.new()
var status := Label.new()
var reason := Label.new()
var action: Button
var back: Button

var view := {}
var catalog := {}
var selected := {}
var target := {}
var start_ticket := 0
var profession_index := -1
var _shown := false
var _last_result := ""
var _feedback := ""
var _feedback_color := Palette.GOOD
var _until := 0
var _current_job := ""
var _job_id := 0

func _init() -> void:
	var bar := HBoxContainer.new()
	add_child(bar)
	for key in CATEGORIES:
		var button := _button(bar, CATEGORIES[key], _switch.bind(key))
		button.size_flags_horizontal = SIZE_EXPAND_FILL
		tabs[key] = button
	columns.custom_minimum_size.y = 328
	add_child(columns)
	list_scroll.custom_minimum_size.x = 232
	detail_scroll.size_flags_horizontal = SIZE_EXPAND_FILL
	for scroll in [list_scroll, detail_scroll]:
		scroll.follow_focus = true
		scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
		columns.add_child(scroll)
	recipes.size_flags_horizontal = SIZE_EXPAND_FILL
	list_scroll.add_child(recipes)
	details.size_flags_horizontal = SIZE_EXPAND_FILL
	detail_scroll.add_child(details)
	detail_scroll.add_theme_stylebox_override("panel", Palette.box(Palette.SURFACE, 12))
	progress.show_percentage = false
	progress.custom_minimum_size.y = 8
	progress.add_theme_stylebox_override("background", Palette.box(Palette.BORDER, 0))
	progress.add_theme_stylebox_override("fill", Palette.box(Palette.ACCENT, 0))
	add_child(progress)
	status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	add_child(status)
	add_child(footer)
	reason.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	reason.size_flags_horizontal = SIZE_EXPAND_FILL
	footer.add_child(reason)
	hide()

func _button(parent: Control, caption: String, callback: Callable) -> Button:
	var button := Button.new()
	button.text = caption
	button.custom_minimum_size.y = 38
	parent.add_child(button)
	button.pressed.connect(_activate.bind(button, callback))
	return button

func _allowed(button: Button) -> bool:
	return _shown and is_instance_valid(button) and button.is_visible_in_tree() and not button.disabled \
		and accepts_input.is_valid() and accepts_input.call()

func scroll_page(direction: int) -> void:
	var focus := get_viewport().gui_get_focus_owner()
	var area := list_scroll if focus and recipes.is_ancestor_of(focus) else detail_scroll
	area.scroll_vertical += direction * int(area.size.y - 36)

func _activate(button: Button, callback: Callable) -> void:
	if _allowed(button): callback.call()

func _revoke() -> void:
	if start_ticket > 0 and is_instance_valid(bridge): bridge.craft_clear_selection()
	start_ticket = 0
	profession_index = -1
	target = {}

func close() -> void:
	_revoke()
	_shown = false
	hide()

func reset() -> void:
	close()
	catalog = {}
	selected = {}
	category = "craft"
	view = {}
	_feedback = ""
	_last_result = ""
	_current_job = ""
	_job_id = 0
	_until = 0
	status.text = ""
	list_scroll.scroll_vertical = 0
	detail_scroll.scroll_vertical = 0

func _switch(key: String) -> void:
	if key == category: return
	category = key
	selected = {}
	list_scroll.scroll_vertical = 0
	detail_scroll.scroll_vertical = 0
	_rebuild()

func _rebuild() -> void:
	var owner := get_viewport().gui_get_focus_owner()
	var restore: String = owner.get_meta("recipe_id", "") if owner else ""
	var restore_tab := owner and (footer.is_ancestor_of(owner) or details.is_ancestor_of(owner))
	_revoke()
	for child in recipes.get_children():
		recipes.remove_child(child)
		child.queue_free()
	var previous: String = selected.get("recipe_id", "")
	selected = {}
	list_scroll.visible = category != "skills"
	for key in tabs:
		var tab: Button = tabs[key]
		tab.theme_type_variation = Palette.PRIMARY if key == category else &""
		if key == "skills": continue
		var count := 0
		for row in catalog.get("rows", []):
			if row.operation_type != key: continue
			count += 1
			if category != key: continue
			if selected.is_empty() or previous == row.recipe_id: selected = row
			var button := _button(recipes, Details.title(row), _select.bind(row))
			button.alignment = HORIZONTAL_ALIGNMENT_LEFT
			button.set_meta("recipe_id", row.recipe_id)
			button.set_meta("available", row.available)
			if row.recipe_id == restore: button.grab_focus()
		tab.text = "%s   %d" % [CATEGORIES[key], count]
	_show_details()
	if restore_tab: tabs[category].grab_focus()

func _select(row: Dictionary) -> void:
	_revoke()
	selected = row
	detail_scroll.scroll_vertical = 0
	_show_details()

func _show_details() -> void:
	details.clear()
	if category == "skills":
		details.skills(view, _profession)
	elif not selected.is_empty():
		for button: Button in recipes.get_children():
			var current: bool = button.get_meta("recipe_id") == selected.recipe_id
			button.theme_type_variation = &"" if current else Palette.QUIET
			var tone := Palette.GOOD if button.get_meta("available") else Palette.PAPER
			button.add_theme_color_override("font_color", Palette.ACCENT if current else tone)
		details.describe(selected, view.skills, _target)
	_actions()

func _profession(button: Button, version: int, index: int, skill: Dictionary) -> void:
	if not _allowed(button): return
	_revoke()
	profession_index = index
	_replace_actions()
	_hint("本代确定选择%s？%s经验 +%d，选定后不能更换。" % [skill.profession, skill.skill, skill.bonus_xp], Palette.ACCENT)
	_confirm("确定选为%s" % skill.profession, _submit_profession.bind(version, index))

func _target(button: Button, item: Dictionary) -> void:
	if not _allowed(button): return
	_revoke()
	target = item
	_actions()

func _hint(text: String, tone := Palette.MUTED) -> void:
	reason.text = text
	reason.add_theme_color_override("font_color", tone)

func _replace_actions() -> void:
	for button in [back, action]:
		if is_instance_valid(button):
			footer.remove_child(button)
			button.queue_free()
	back = null
	action = null
	_hint("")

func _primary(text: String, callback: Callable) -> void:
	action = _button(footer, text, callback)
	action.custom_minimum_size.x = 140
	action.theme_type_variation = Palette.PRIMARY

func _confirm(text: String, callback: Callable) -> void:
	back = _button(footer, "返回", _undo)
	_primary(text, callback)
	back.grab_focus()

func _undo() -> void:
	_revoke()
	_actions()
	tabs[category].grab_focus()

func _actions() -> void:
	_replace_actions()
	if view.cancel_ticket > 0:
		_hint("保持静止，收起背包后仍会继续。")
		_primary("取消行动", _cancel.bind(view.cancel_ticket))
		action.theme_type_variation = Palette.STOP
	elif view.pending_id > 0 or view.action_id > 0:
		_hint("等待服务端确认…")
	elif category == "skills":
		_hint("也可以暂不选择，直接制作。" if view.profession.is_empty() else "选择配方可查看技能要求和经验。")
		_primary("查看制作", _switch.bind("craft"))
	elif selected.is_empty():
		_hint(catalog.get("reason", view.reason), Palette.DANGER)
	else:
		var item: Dictionary = selected if target.is_empty() else target
		var prompt: String = item.reason
		if selected.requires_target and target.is_empty() and not selected.targets.is_empty():
			prompt = "请先选择随身目标。" if selected.available else selected.reason
		if not target.is_empty():
			prompt = "已选   " + Details.instance_text(target) + ("\n" + prompt if not prompt.is_empty() else "")
		elif item.choice_id > 0:
			prompt = "材料和技能满足要求。"
		_hint(prompt, Palette.GOOD if item.choice_id > 0 else Palette.DANGER)
		_primary("准备" + CATEGORIES[category], _prepare.bind(item.choice_id))
		action.disabled = item.choice_id == 0

func _prepare(choice: int) -> void:
	var reply := bridge.craft_prepare(choice)
	if not reply.ok:
		_rejected(reply.reason)
		return
	start_ticket = reply.start_ticket
	_feedback = ""
	_until = 0
	_live_status()
	_show_confirmation()

func _show_confirmation() -> void:
	_replace_actions()
	var subject := Details.title(selected)
	if category == "dismantle":
		subject = "%s 的%s，本次只拆 1 件" % [Details.slot_name(target.slot), target.name]
	elif category == "repair":
		subject = Details.instance_text(target) + "\n" + subject
	_hint("%s   %s  ·  %.1f 秒    完成时结算" % [CATEGORIES[category], subject, selected.duration_seconds], Palette.ACCENT)
	_confirm("开始" + CATEGORIES[category], _start.bind(start_ticket))

func _start(ticket: int) -> void:
	var reply := bridge.craft_start(ticket)
	if reply.queued:
		_job_id = reply.request_id
		_current_job = CATEGORIES[category] + " " + Details.title(selected)
	_submitted(reply)

func _submit_profession(version: int, index: int) -> void:
	_submitted(bridge.craft_select_profession(version, index))

func _cancel(ticket: int) -> void:
	_submitted(bridge.craft_cancel(ticket))

func _submitted(reply: Dictionary) -> void:
	if not reply.queued:
		_rejected(reply.reason)
		return
	_feedback = ""
	_revoke()
	update_view(bridge.craft_state(), true)

func _rejected(message: String) -> void:
	_undo()
	_feedback = message
	_feedback_color = Palette.DANGER
	_until = Time.get_ticks_msec() + 5000
	_live_status()

func update_view(snapshot: Dictionary, opened: bool) -> void:
	var opening := opened and not _shown
	var changed: bool = view.get("catalog_version") != snapshot.catalog_version
	var initial := view.is_empty()
	view = snapshot
	if not opened and _shown: close()
	if changed:
		_revoke()
		catalog = {}
	if opened and (opening or changed):
		_shown = true
		show()
		if catalog.is_empty(): catalog = bridge.craft_catalog()
		if opening and view.action_id > 0:
			for row in catalog.get("rows", []):
				if row.recipe_id == view.recipe_id:
					category = row.operation_type
					selected = row
					break
		_rebuild()
	var result := "%d/%s" % [view.result_id, view.result_kind]
	if result != _last_result:
		_last_result = result
		if not initial and view.result_id > 0 and view.result_kind != "started":
			_feedback_color = Palette.DANGER if view.result_kind in ["rejected", "interrupted"] else Palette.GOOD
			_feedback = view.result_message
			if view.result_kind == "completed" and view.result_id == _job_id:
				_feedback = _current_job + "  ·  " + _feedback
			_until = Time.get_ticks_msec() + 5000
	_live_status()

func _live_status() -> void:
	var active: bool = view.action_id > 0
	progress.visible = active
	var text := ""
	var tint := Palette.ACCENT
	if active:
		progress.max_value = view.total_ticks
		progress.value = view.total_ticks - view.remaining_ticks
		var seconds: float = float(view.remaining_ticks) / view.ticks_per_second
		text = "%s   剩余 %.1f 秒" % [_current_job if _job_id == view.action_id else "制作中", seconds]
		if view.target_slot >= 0: text += "   " + Details.slot_name(view.target_slot)
	if view.pending_id > 0:
		text += "   等待服务端确认…" if active else "已提交，等待服务端确认…"
	elif Time.get_ticks_msec() < _until and not _feedback.is_empty():
		if not active or view.result_kind == "rejected":
			text += ("  ·  " if active else "") + _feedback
			tint = _feedback_color
	status.visible = not text.is_empty()
	if status.text != text: status.text = text
	if status.get_theme_color("font_color") != tint: status.add_theme_color_override("font_color", tint)
