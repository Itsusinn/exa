extends SceneTree
var failed := false
var scene: Node3D
var chest_position: Vector3
var folder: String

func inspect_layout(page: String) -> void:
	var hud = scene.hud
	for resolution in [Vector2i(1280,720),Vector2i(800,500)]:
		root.size = resolution
		for i in range(8):
			await process_frame
			scene._process(0.0)
		if page in ["bag","chest"]:
			var slot: Control = hud.panel.player_slots[9] if page == "bag" else hud.panel.chest_slots[0]
			var hover := InputEventMouseMotion.new()
			hover.position = slot.get_global_rect().get_center()
			root.push_input(hover,true)
			# Check this injected motion before a real desktop cursor can supersede it.
			check(root.gui_get_hovered_control() == slot and hud.panel.item_name.text == "野外补给","resized slot receives hover")
		var bounds := root.get_visible_rect()
		for control in [hud.inventory_layer,hud.panel,hud.communications,hud.hotbar,hud.top,hud.vitals]:
			if control.is_visible_in_tree():
				check(bounds.encloses(control.get_global_rect()),page + " fits " + str(resolution))
		if page in ["bag","chest"]:
			check(not hud.chat.is_visible_in_tree() and not hud.chat.has_focus(),"chat clears inventory")
			check(hud.panel.get_global_rect().encloses(hud.panel.details.get_global_rect()), "details fit")
		if page == "log":
			check(hud.chat.is_visible_in_tree() and not hud.chat.get_global_rect().intersects(hud.journal.get_global_rect()),"chat clears journal")
		if DisplayServer.get_name() == "headless": continue
		await RenderingServer.frame_post_draw
		var image := root.get_texture().get_image()
		# The 16:10 texture excludes the window's pillarboxes. Read only the
		# game surface, even if another desktop window overlaps this one.
		var expected: Vector2i = Vector2i(1152,720) if resolution.x == 1280 else resolution
		check(root.size == resolution and image.get_size() == expected, "window and canvas " + str(resolution))
		check(image.save_png(folder.path_join("%s-%d.png" % [page,resolution.x])) == OK,"capture " + page + str(resolution))

func press(code: Key, shift := false) -> void:
	var key := InputEventKey.new()
	key.pressed = true
	key.keycode = code
	key.physical_keycode = code
	key.shift_pressed = shift
	root.push_input(key, true)
	key.pressed = false
	root.push_input(key, true)

func click_slot(slot: Control, button: MouseButton) -> void:
	var click := InputEventMouseButton.new()
	click.position = slot.get_global_rect().get_center()
	click.button_index = button
	click.pressed = true
	root.push_input(click,true)
	click.pressed = false
	root.push_input(click,true)

func split_stacks() -> void:
	var hud = scene.hud
	press(KEY_TAB)
	scene._process(0.0)
	press(KEY_SLASH)
	check(hud.chat.has_focus() and hud.chat.text == "/", "slash from backpack focuses command entry")
	hud.chat.text = "/industry kit"
	press(KEY_ENTER)
	if not await settle(func(): return scene.state.inventory_slots[1].get("quantity") == 16):
		check(false,"Enter sends kit command")
		return
	check(hud.chat.text.is_empty() and hud.log_open and not scene.captured, "submit stays in journal")
	press(KEY_TAB)
	scene._process(0.0)
	check(not hud.inventory_open and not hud.chat.has_focus(), "Tab closes focused chat")
	press(KEY_TAB)
	for i in 4:
		scene._process(0.0)
		await process_frame
	var panel = hud.panel
	var pipe = panel.player_slots[1]
	var target = panel.player_slots[16]
	check(pipe.item.item_id == "exa:pipe" and panel.spaces["快捷栏"].text.contains("0 / 9"), "full hotbar")
	press(KEY_UP)
	check(panel.player_slots[8].has_focus(), "arrows start at current hotbar slot")
	press(KEY_LEFT)
	check(panel.player_slots[7].has_focus(), "keyboard focus moves to adjacent slot")
	press(KEY_ENTER)
	check(panel.selected.get("slot") == 7, "keyboard selection")
	press(KEY_ESCAPE)
	check(panel.selected.is_empty() and panel.visible, "keyboard selection cancelled")
	panel.filters[1].pressed.emit()
	check(not pipe.matches and target.matches, "unmatched item is dimmed and empty destination stays available")
	click_slot(pipe, MOUSE_BUTTON_RIGHT)
	scene._process(0.0)
	check(panel.selected.get("quantity") == 8 and panel.item_name.text == "管道", "right click halves unmatched stack")
	panel.player_slots[0].mouse_entered.emit()
	check(panel.preview_item == pipe.item and panel.feedback.text.contains("8 个"), "selection pins the source and chosen amount while hovering another item")
	click_slot(target, MOUSE_BUTTON_LEFT)
	check(await settle(func(): return target.item.get("quantity") == 8 and pipe.item.quantity == 8), "split validated by server")
	click_slot(target, MOUSE_BUTTON_LEFT)
	click_slot(pipe, MOUSE_BUTTON_RIGHT)
	check(await settle(func(): return target.item.get("quantity") == 7 and pipe.item.quantity == 9), "right click places one")
	target.grab_focus()
	press(KEY_SPACE)
	check(panel.selected.get("quantity") == 4, "odd half rounds up")
	press(KEY_ESCAPE)
	press(KEY_ENTER, true)
	check(await settle(func(): return target.item.is_empty() and pipe.item.quantity == 16), "Shift Enter merges into hotbar")
	press(KEY_ESCAPE)

func drag_stack(source: Control, target: Control) -> void:
	var start := source.get_global_rect().get_center()
	var finish := target.get_global_rect().get_center()
	var click := InputEventMouseButton.new()
	click.position = start
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	root.push_input(click,true)
	var motion := InputEventMouseMotion.new()
	motion.button_mask = MOUSE_BUTTON_MASK_LEFT
	motion.relative = finish - start
	motion.position = finish
	root.push_input(motion,true)
	await process_frame
	check(root.gui_is_dragging(),"mouse motion starts a GUI drag")
	click.position = finish
	click.pressed = false
	root.push_input(click,true)
	check(not root.gui_is_dragging() and root.gui_is_drag_successful(),"GUI accepts the target slot")

func check(condition: bool, message: String) -> void:
	if condition: print("PASS: ", message)
	else:
		failed = true
		push_error(message)

func _initialize() -> void: call_deferred("run")

func settle(until: Callable) -> bool:
	for i in range(400):
		scene._process(0.0)
		if until.call(): return true
		await create_timer(0.02).timeout
	return false

func open_chest() -> bool:
	var eye: Vector3 = scene.state.body_position + Vector3(0,1.58,0)
	var offset := chest_position + Vector3(0.5,0.5,0.5) - eye
	scene.yaw = atan2(offset.x,-offset.z)
	scene.pitch = atan2(offset.y,Vector2(offset.x,offset.z).length())
	scene.captured = true
	scene.focused = true
	var event := InputEventKey.new()
	event.pressed = true
	event.physical_keycode = KEY_E
	event.keycode = KEY_E
	scene._input(event)
	return await settle(func(): return scene.hud.container_open)

func run() -> void:
	var fixture = JSON.parse_string(FileAccess.get_file_as_string("res://../target/spawn-site.json"))
	if not fixture is Dictionary:
		push_error("Run natural_spawn_is_safe_seeded_and_supports_sixteen_players first")
		quit(1)
		return
	chest_position = Vector3(fixture.chest[0],fixture.chest[1],fixture.chest[2])
	var previous_save := preload("res://src/app_config.gd").environment("SAVE_PATH")
	var path := ProjectSettings.globalize_path("res://../target/godot-chest-%d-%d/world3d.bin" % [OS.get_process_id(),Time.get_ticks_usec()])
	OS.set_environment("EXA_SAVE_PATH",path)
	folder = path.get_base_dir()
	print("CONTAINER_CAPTURE_DIR=",folder)
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process(false)
	scene._focus_gained()
	scene.bridge.set_identity_path(path + ".client.uuid")
	scene.hud.menu.loading_settings = true
	scene._singleplayer()
	check(await settle(func(): return scene.state.ready),"chest test starts isolated single-player authority")
	for i in range(30):
		scene.bridge.advance(1.0/30.0,{"pickup":true})
		await create_timer(1.0/30.0).timeout
	check(await settle(func(): return scene.state.pending == 0 and not scene.state.inventory.is_empty()),"collect existing world item for storage")
	check(scene.state.inventory[0].item_id == "exa:field_supplies" and scene.state.inventory[0].name == "Field supplies","stable item ID and server label reach the inventory")
	await inspect_layout("hud")
	var bag_key := InputEventKey.new()
	bag_key.pressed = true
	bag_key.keycode = KEY_TAB
	scene._input(bag_key)
	scene._process(0.0)
	var slots_panel = scene.hud.panel
	check(slots_panel.visible and slots_panel.player_slots.size() == 36,"27 inventory slots plus 9 shared hotbar slots")
	slots_panel.player_slots[0].activated.emit("player",0,MOUSE_BUTTON_LEFT,true)
	check(await settle(func(): return not scene.state.inventory_slots[9].is_empty()),"Shift moves hotbar stack into backpack")
	await process_frame
	slots_panel.player_slots[9].mouse_entered.emit()
	check(slots_panel.item_name.text == "野外补给" and slots_panel.mass.text == "0.75 kg" and slots_panel.volume.text == "1 L","hover shows backpack stack measurements")
	check(slots_panel.player_slots[9].tooltip_text.contains("野外补给") and slots_panel.preview_item.name == "Field supplies", "localized tooltip preserves server label")
	check(slots_panel.spaces["背包"].text.contains("26 / 27") and slots_panel.spaces["快捷栏"].text.contains("9 / 9"), "free slots per section")
	await inspect_layout("bag")
	scene.hud.log_button.pressed.emit()
	scene._process(0.0)
	check(scene.hud.communications.is_visible_in_tree() and not slots_panel.visible and scene.hud.chat.has_focus() and not scene.captured,"log replaces backpack and allows chat focus")
	await inspect_layout("log")
	var journal: RichTextLabel = scene.hud.journal
	var original := journal.text
	journal.text = "过往记录与较长的中文段落。".repeat(600)
	scene.hud.chat.text = "/help"
	for frame in 4: await process_frame
	var bar := journal.get_v_scroll_bar()
	bar.value = bar.max_value
	var end := bar.value
	press(KEY_PAGEUP)
	check(bar.value < end and scene.hud.chat.has_focus(),"journal pages while editing")
	press(KEY_PAGEDOWN)
	check(is_equal_approx(bar.value,end) and scene.hud.chat.text == "/help","journal paging retains command draft")
	journal.text = original
	scene.hud.chat.text = "   "
	scene._process(0.0)
	check(scene.hud.send_chat.disabled, "cannot send blank message")
	scene.hud.chat.text = "Field supplies 9"
	scene._process(0.0)
	check(not scene.hud.send_chat.disabled, "typing enables send")
	scene.hud.send_chat.pressed.emit()
	check(await settle(func(): return scene.hud.journal.text.contains("Field supplies 9")), "chat reaches journal without item name substitution")
	check(scene.hud.chat.has_focus() and scene.hud.chat.text.is_empty(), "sending returns focus to entry")
	scene.hud.log_button.pressed.emit()
	scene._process(0.0)
	check(slots_panel.visible and not scene.hud.communications.visible and not scene.hud.chat.has_focus(),"log toggle restores backpack")
	for i in range(4):
		await process_frame
		scene._process(0.0)
	await drag_stack(slots_panel.player_slots[9],slots_panel.player_slots[2])
	check(await settle(func(): return not scene.state.inventory_slots[2].is_empty() and scene.state.inventory_slots[9].is_empty()),"slot drag/drop routes through server authority")
	slots_panel.player_slots[2].activated.emit("player",2,MOUSE_BUTTON_RIGHT,false)
	scene._process(0.0)
	bag_key.keycode = KEY_ESCAPE
	scene._input(bag_key)
	check(slots_panel.selected.is_empty() and scene.hud.inventory_open and not scene.state.inventory_slots[2].is_empty(),"Escape cancels selection without losing items")
	slots_panel.player_slots[2].activated.emit("player",2,MOUSE_BUTTON_LEFT,false)
	slots_panel.player_slots[0].activated.emit("player",0,MOUSE_BUTTON_LEFT,false)
	check(await settle(func(): return not scene.state.inventory_slots[0].is_empty() and scene.state.inventory_slots[2].is_empty()),"click-to-move returns item to first hotbar slot")
	scene.hud.log_button.pressed.emit()
	scene._process(0.0)
	check(scene.hud.chat.has_focus(), "chat has focus before hotbar isolation check")
	bag_key.keycode = KEY_9
	scene._input(bag_key)
	scene._process(0.0)
	check(scene.state.selected_slot == 0,"chat focus prevents hotbar selection")
	bag_key.keycode = KEY_ESCAPE
	scene._input(bag_key)
	check(not scene.hud.chat.has_focus() and not scene.hud.log_open,"Escape releases chat focus and closes log")
	scene._resume_game()
	for index in [1,2,3,4,5,6,7,0,8]:
		bag_key.keycode = KEY_1 + index
		scene._input(bag_key)
		check(await settle(func(): return scene.state.selected_slot == index), "number key selects slot %d" % (index+1))
		check(scene.hud.hotbar_slots[index].selected and scene.hud.hotbar_slots[index].number == str(index+1), "selection matches key")
	var old_fov: float = scene.camera.fov
	var wheel := InputEventMouseButton.new()
	wheel.pressed = true
	wheel.button_index = MOUSE_BUTTON_WHEEL_DOWN
	scene._unhandled_input(wheel)
	check(await settle(func(): return scene.state.selected_slot == 0),"wheel cycles hotbar from ninth to first")
	wheel.button_index = MOUSE_BUTTON_WHEEL_UP
	scene._unhandled_input(wheel)
	check(await settle(func(): return scene.state.selected_slot == 8),"wheel cycles hotbar from first to ninth")
	wheel.button_index = MOUSE_BUTTON_WHEEL_DOWN
	scene._unhandled_input(wheel)
	check(await settle(func(): return scene.state.selected_slot == 0),"wheel returns to supplies")
	check(scene.camera.fov == old_fov,"hotbar wheel does not alter FOV")
	check(await open_chest(),"crosshair E opens authoritative chest")
	check(not scene.captured and scene.hud.container_panel.visible,"chest panel releases mouse")
	var panel = scene.hud.container_panel
	if scene.hud.container_open and not scene.state.inventory.is_empty():
		var before_deposit: Dictionary = scene.state
		panel.player_slots[0].activated.emit("player",0,MOUSE_BUTTON_LEFT,true)
		check(await settle(func(): return not scene.state.container.is_empty() and scene.state.container.items.size() == 1 and scene.state.inventory.is_empty()),"deposit UI transfers item to shared chest")
		check(before_deposit.carry_mass_g == 750 and before_deposit.carry_volume_ml == 1000 and scene.state.carry_mass_g == 0 and scene.state.carry_volume_ml == 0,"chest contents do not count towards carried load")
		check(before_deposit.container.items.is_empty() and not before_deposit.inventory.is_empty(),"container update preserves earlier snapshot values")
		check(not is_same(before_deposit.inventory_slots,scene.state.inventory_slots) and not is_same(before_deposit.container,scene.state.container),"deposit replaces both affected snapshot sections")
		check(scene.state.container.items.is_read_only() and scene.state.container.items[0].is_read_only(),"container items and their dictionaries are read-only")
		panel.chest_slots[0].mouse_entered.emit()
		check(panel.spaces["箱子"].text.contains("23 / 24") and panel.amount.text == "1 / 1", "chest free space and withdrawal quantity")
		check(panel.preview_item == scene.state.container.items[0] and not scene.hud.communications.visible,"chest details replace carried selection without chat")
		await inspect_layout("chest")
		panel.chest_slots[0].activated.emit("chest",0,MOUSE_BUTTON_LEFT,true)
		check(await settle(func(): return not scene.state.inventory.is_empty() and scene.state.container.items.is_empty()),"withdraw UI returns item to inventory")
		check(scene.state.carry_mass_g == 750 and scene.state.carry_volume_ml == 1000 and panel.carry.text.contains("0.75 kg"),"withdrawal restores carried totals in the open panel")
		panel.player_slots[0].activated.emit("player",0,MOUSE_BUTTON_LEFT,true)
		check(await settle(func(): return scene.state.inventory.is_empty()),"deposit again for save/reopen verification")
	var key := InputEventKey.new()
	key.pressed = true
	key.keycode = KEY_ESCAPE
	scene._input(key)
	check(not scene.hud.container_open and not scene.hud.menu.visible,"Escape closes chest before opening game menu")
	check(scene.captured and not scene._owns_pointer,"scripted chest returns to virtual controls only")
	await settle(func(): return scene.state.container.is_empty())
	check(await open_chest(),"closed chest can reopen")
	scene._focus_lost()
	check(not scene.hud.container_open and not scene.captured,"focus loss closes chest and releases controls")
	scene._leave_game(false)
	check(await settle(func(): return scene.pending_action.is_empty()),"local world saves and closes")
	scene._singleplayer()
	check(await settle(func(): return scene.state.ready),"saved world reopens")
	check(await open_chest(),"persisted chest opens after restarting authority")
	check(scene.state.container.get("items",[]).size() == 1,"chest contents persist across restart")
	panel = scene.hud.container_panel
	panel.chest_slots[0].activated.emit("chest",0,MOUSE_BUTTON_LEFT,true)
	check(await settle(func(): return not scene.state.inventory_slots[0].is_empty()),"withdraw saved item for player persistence")
	scene.bridge.move_inventory(scene.state.inventory_revision,0,35,1)
	check(await settle(func(): return not scene.state.inventory_slots[35].is_empty()),"persistent item occupies exact backpack slot")
	scene.bridge.select_hotbar(8)
	check(await settle(func(): return scene.state.selected_slot == 8),"selected hotbar ready for save")
	scene._close_inventory()
	scene.yaw = 1.1
	scene.pitch = -0.2
	scene.bridge.advance(1.0/30.0,{"yaw":scene.yaw,"pitch":scene.pitch})
	await settle(func(): return scene.state.pending == 0)
	scene._leave_game(false)
	check(await settle(func(): return scene.pending_action.is_empty()),"player checkpoint saves on leaving world")
	scene.hud.player_name.text = "RenamedExplorer"
	scene._singleplayer()
	check(await settle(func(): return scene.state.ready),"same UUID rejoins after nickname change")
	check(not scene.state.inventory_slots[35].is_empty() and scene.state.selected_slot == 8,"backpack slot and hotbar restore after server restart")
	check(absf(scene.yaw-1.1) < 0.001 and absf(scene.pitch+0.2) < 0.001,"saved camera orientation restores")
	check(scene.state.items.is_empty(),"collected ground item stays collected after restart")
	await split_stacks()
	print("GODOT_CONTAINER_RESULT=", "FAIL" if failed else "PASS")
	print("CONTAINER_TEST_SAVE=",path)
	if preload("res://src/app_config.gd").environment("CHEST_MANUAL") == "1" and not failed:
		scene._close_container()
		scene.set_process(true)
		return
	scene._leave_game(false)
	await settle(func(): return scene.pending_action.is_empty())
	OS.set_environment("EXA_SAVE_PATH",previous_save)
	scene.queue_free()
	await process_frame
	quit(1 if failed else 0)
