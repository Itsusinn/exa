extends VBoxContainer
## The bridge owns the original plan and all settlement. A displayed control
## belongs to one panel number. Stock updates only change labels and hints.
const Palette = preload("res://src/interface_theme.gd")
const Dashboard = preload("res://src/industry_dashboard.gd")
const Kind = Dashboard.Kind
const ACTION_KINDS := [Kind.GENERATOR, Kind.WATER_INTAKE, Kind.WATER_PURIFIER, Kind.TANK]

signal feedback(message: String, warning: bool)

var host: Node3D
var target := 0
var kind := -1
var operating := false
var _identity := []
var _refresh_key := []
var _request := 0
var _device := 0
var _waiting := false
var _receipt := {}
var _panel := 0
var _choices := []
var _slot := -1
var _item := ""
var _amount := 1
var _ticket := 0
var _title := Label.new()
var _stock := Label.new()
var _actions := VBoxContainer.new()
var _confirm := VBoxContainer.new()
var _hints := Label.new()
var _loss: Button
var _load: Button
var _collect: Button

func _init() -> void:
	name = "Utility"
	hide()
	for child in [_title, _stock, _actions, _confirm, _hints]:
		add_child(child)
		child.hide()
		if child is Label:
			child.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_title.theme_type_variation = Palette.HEADING
	_stock.add_theme_color_override("font_color", Palette.ACCENT)
	_actions.name = "Actions"
	_confirm.name = "Confirmation"
	_hints.name = "Hints"
	_hints.theme_type_variation = Palette.NOTE

static func _login(state: Dictionary) -> Array:
	if not state.ready or not state.connected or state.demo or state.dead or state.hp <= 0:
		return []
	return [state.generation, state.player_id, state.life_generation, state.game_mode]

func reset_session() -> void:
	_identity = []
	_request = 0
	_device = 0
	_waiting = false
	_receipt = {}

func close() -> void:
	if target == 0: return
	if is_instance_valid(host): host.bridge.utility_close()
	host = null
	target = 0
	kind = -1
	operating = false
	_refresh_key = []
	_slot = -1
	_item = ""
	_amount = 1
	_stock.hide()
	_clear_confirmation()
	_clear_actions()
	hide()

func poll(owner_view: Node3D) -> void:
	var login := _login(owner_view.state)
	if _identity != login:
		close()
		reset_session()
		_identity = login
	if login.is_empty(): return
	var status: Dictionary = owner_view.bridge.utility_status()
	if _ticket != 0 and status.ticket != _ticket:
		_clear_confirmation()
		feedback.emit(status.invalidated if status.invalidated else "确认已失效，请重新检查。", true)
		_refresh_key = []
	if status.state == "idle":
		if _waiting:
			_waiting = false
			_refresh_key = []
			if operating: feedback.emit("等待已中断，请重新核对设备。", true)
		_request = 0
		_receipt = {}
	elif _waiting and status.request_id == _request and status.id == _device \
			and status.state in ["finished", "superseded"]:
		_waiting = false
		_refresh_key = []
		_receipt = status
		if operating:
			feedback.emit("", false)
			_show_receipt()

func _show_receipt() -> void:
	if _waiting:
		feedback.emit("设备 #%d · 已入队，等待服务端确认。" % _device, false)
	elif not _receipt.is_empty() and target == _device:
		var success: bool = _receipt.get("success", false)
		var prefix := "成功" if success else "未完成"
		if _receipt.state == "superseded": prefix = "结果未知"
		feedback.emit("%s · %s" % [prefix, _receipt.message], not success)
		_receipt = {}

func inspect(owner_view: Node3D, device: Dictionary, v5: bool) -> void:
	if device.kind not in ACTION_KINDS and device.kind not in [Kind.CABLE, Kind.PUMP]: return
	poll(owner_view)
	if _identity.is_empty(): return
	var state: Dictionary = owner_view.state
	operating = device.kind in ACTION_KINDS and state.game_mode == "survival" and state.life_generation > 0
	if device.kind == Kind.TANK and not operating: return
	host = owner_view
	target = device.id
	kind = device.kind
	_title.visible = not v5
	_title.text = "%s  #%d" % [device.name, target]
	if operating: _show_receipt()
	refresh()

func refresh() -> void:
	if target == 0: return
	var s: Dictionary = host.state
	var craft: Dictionary = host.hud.craft_page.view
	var key := [s.revision, s.equipment_revision, s.inventory_revision, s.dressing_id, s.rest_id,
		s.container.is_empty(), craft.get("action_id"), craft.get("pending_id"), _waiting]
	if key == _refresh_key: return
	_refresh_key = key
	var view: Dictionary = host.bridge.utility_panel(host.yaw, host.pitch)
	if view.get("id", 0) != target or view.get("kind") != kind:
		close()
		return
	show()
	_render_hints(view.hints)
	if not operating: return
	var stock := ""
	if kind == Kind.GENERATOR:
		stock = "燃料余额  %d mJ    ·    每次装入一件原木、木板或煤矿石" % view.fuel_mj
	elif kind == Kind.WATER_PURIFIER:
		stock = "饮用水库存  %d 份    ·    每批 1–64 份，数量不足时整批不取" % view.drinking_water
	_stock.text = stock
	_stock.visible = not stock.is_empty()
	if _waiting: return
	if not view.ok:
		_clear_actions()
		_stock.text = view.reason
		_stock.show()
		return
	if _panel != view.panel:
		_clear_actions()
		_panel = view.panel
		_actions.show()
		_build(view)
	elif kind == Kind.GENERATOR and _choices != view.choices:
		_fuels(view.choices)
	if kind == Kind.GENERATOR:
		_loss.disabled = view.enabled or view.fuel_mj == 0 or _ticket != 0

func _render_hints(hints: Dictionary) -> void:
	var lines := PackedStringArray()
	if hints.get("server_status", ""):
		lines.append("服务端 · " + Dashboard.status_text(kind, hints.server_status))
	if hints.get("water", ""): lines.append(hints.water)
	if hints.get("power", ""): lines.append(hints.power)
	if kind == Kind.CABLE: lines.append("电缆只读 · 用电设备和发电机需与电缆共面相邻。")
	_hints.text = "\n".join(lines)
	_hints.visible = not lines.is_empty()

static func _empty(parent: Container) -> void:
	for child in parent.get_children():
		parent.remove_child(child)
		child.queue_free()

func _clear_actions() -> void:
	_panel = 0
	_choices = []
	_loss = null
	_load = null
	_collect = null
	_empty(_actions)
	_actions.hide()

static func _row(parent: Container, path: String) -> HBoxContainer:
	var row := HBoxContainer.new()
	row.name = path
	parent.add_child(row)
	return row

func _button(parent: Container, path: String, text: String, callback: Callable) -> Button:
	var button := Button.new()
	button.name = path
	button.text = text
	button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var displayed := _panel
	button.pressed.connect(func():
		if displayed != _panel or _waiting or not button.is_visible_in_tree() or button.disabled: return
		if not host.focused or _login(host.state) != _identity: return
		callback.call())
	parent.add_child(button)
	return button

func _build(view: Dictionary) -> void:
	var switches := _row(_actions, "Controls")
	if kind != Kind.TANK:
		var toggle := _button(switches, "Toggle", "停机" if view.enabled else "启动",
			_prepare.bind("enable", int(not view.enabled)))
		toggle.theme_type_variation = Palette.QUIET if view.enabled else Palette.PRIMARY
	if kind == Kind.GENERATOR:
		var fuels := VBoxContainer.new()
		fuels.name = "Fuels"
		_actions.add_child(fuels)
		_load = _button(switches, "Load", "", func(): _prepare("load", _slot))
		_fuels(view.choices)
	elif kind == Kind.WATER_PURIFIER:
		_collect = _button(switches, "Collect", "", func(): _prepare("collect", _amount))
		var batch := _row(_actions, "Batch")
		_button(batch, "One", "单份", _select_amount.bind(1))
		for delta: int in [-10, -1, 1, 10]:
			var step_name := ("Plus" if delta > 0 else "Minus") + str(absi(delta))
			_button(batch, step_name, "%+d" % delta, func(): _select_amount(_amount + delta))
		_button(batch, "Max", "64 份", _select_amount.bind(64))
		_update_amount()
	if kind in [Kind.GENERATOR, Kind.TANK]:
		var drain := kind == Kind.TANK
		var row := _row(_actions, "Loss")
		_loss = _button(row, "Review", "排空原水…" if drain else "弃置燃料…",
			_prepare.bind("drain" if drain else "discard", 0))
		_loss.theme_type_variation = Palette.STOP
		var note := Label.new()
		note.text = "全部损失，不会获得饮用水" if drain else "仅限停机，全部损失且不返还物品"
		note.theme_type_variation = Palette.NOTE
		note.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		note.size_flags_stretch_ratio = 2.0
		note.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		row.add_child(note)

func _fuels(choices: Array) -> void:
	var fuels: VBoxContainer = _actions.get_node("Fuels")
	_empty(fuels)
	_choices = choices
	var retained := false
	for choice in choices:
		if choice.slot == _slot and choice.item_id == _item: retained = true
		var button := _button(fuels, "Slot%d" % choice.slot, choice.summary, _select_fuel.bind(choice))
		button.toggle_mode = true
		button.add_theme_font_size_override("font_size", Palette.CAPTION)
		button.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	if not retained:
		_slot = -1
		_item = ""
	_update_selection()

func _select_fuel(choice: Dictionary) -> void:
	_cancel()
	_slot = choice.slot
	_item = choice.item_id
	_update_selection()
	_load.grab_focus()

func _update_selection() -> void:
	for button: Button in _actions.get_node("Fuels").get_children():
		button.button_pressed = button.name == "Slot%d" % _slot
		button.theme_type_variation = Palette.PRIMARY if button.button_pressed else &""
	_load.disabled = _slot < 0
	_load.text = "装入第 %d 格 × 1" % (_slot + 1) if _slot >= 0 else "请选择燃料"
	if _choices.is_empty(): _load.text = "没有可装入的燃料"

func _select_amount(value: int) -> void:
	_cancel()
	_amount = clampi(value, 1, 64)
	_update_amount()

func _update_amount() -> void:
	_collect.text = "整批领取  %d 份" % _amount
	_collect.theme_type_variation = Palette.PRIMARY

func _prepare(action: String, argument: int) -> void:
	_clear_confirmation()
	var plan: Dictionary = host.bridge.utility_prepare(_panel, action, argument, host.yaw, host.pitch)
	if not plan.ok:
		feedback.emit(plan.reason, true)
		_refresh_key = []
		return
	if not plan.confirmation:
		_send(plan.ticket, false)
		return
	_ticket = plan.ticket
	_loss.disabled = true
	feedback.emit("", false)
	var summary := Label.new()
	summary.name = "Summary"
	summary.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	summary.text = plan.summary
	summary.add_theme_color_override("font_color", Palette.DANGER)
	_confirm.add_child(summary)
	var row := _row(_confirm, "Decision")
	var cancel := _button(row, "Cancel", "取消", _cancel)
	var confirm := _button(row, "Confirm", "确认排空" if action == "drain" else "确认弃置",
		_send.bind(_ticket, true))
	confirm.theme_type_variation = Palette.STOP
	_confirm.show()
	# Review occupies the left third. Even after scrolling, a second click
	# at its coordinates can only cancel, never confirm on the right.
	cancel.grab_focus()
	var scroll := get_parent().get_parent() as ScrollContainer
	if action == "drain" and host.industry.v5 and host.industry.details.visible:
		# Expanded details leave enough scroll range to hide the entire decision
		# while focus moves off Review. The tank action is the first row.
		scroll.set_deferred("scroll_vertical", 0)
	else:
		scroll.ensure_control_visible.call_deferred(_confirm)

func _cancel() -> void:
	host.bridge.utility_cancel()
	if _ticket != 0:
		_clear_confirmation()
		feedback.emit("已取消，未发送。", false)
	else:
		feedback.emit("", false)

func _clear_confirmation() -> void:
	if _ticket == 0: return
	_ticket = 0
	_confirm.hide()
	_empty(_confirm)
	if _loss: _loss.disabled = false

func _send(ticket: int, destructive: bool) -> void:
	if destructive and ticket != _ticket: return
	_clear_confirmation()
	var result: Dictionary = host.bridge.utility_confirm(ticket, host.yaw, host.pitch) if destructive \
		else host.bridge.utility_submit(ticket, host.yaw, host.pitch)
	_refresh_key = []
	if not result.queued:
		feedback.emit(result.reason, true)
		return
	_request = result.request_id
	_device = result.id
	_waiting = true
	_receipt = {}
	for button: Button in _actions.find_children("*", "Button", true, false):
		button.disabled = true
	_show_receipt()
