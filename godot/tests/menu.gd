extends SceneTree
## Headless input travels through the root window, including _input and Control.
var scene
var menu
var failed := false

func _initialize() -> void:
	call_deferred("run")

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func settle() -> void:
	for i in 4: await process_frame

func key(code: Key, unicode := 0) -> void:
	for pressed in [true, false]:
		var event := InputEventKey.new()
		event.keycode = code
		event.unicode = unicode
		event.pressed = pressed
		root.push_input(event, true)
	await settle()

func check_layout(page: String) -> void:
	menu.show_page(page)
	await settle()
	var area: Rect2 = menu.scroll.get_global_rect()
	check(root.get_visible_rect().encloses(area) and area.end.x <= menu.size.x * 0.51, page + " left column")
	if page != "busy":
		check(root.get_visible_rect().encloses(menu.navigation.get_global_rect()) and not menu.navigation.get_global_rect().intersects(area),page+" navigation clears content")
	var owner := root.gui_get_focus_owner()
	check(owner != null and menu.pages[page].is_ancestor_of(owner), page + " focus")
	check(menu.scroll.scroll_vertical == 0, page + " opens at top")
	var previous := area.position.y
	for child: Control in menu.pages[page].get_children():
		if not child.visible: continue
		var rect := child.get_global_rect().grow(-1)
		check(rect.position.y >= previous - 1 and rect.size.y > 0, page + " row order " + child.name)
		check(rect.position.x >= area.position.x and rect.end.x <= area.end.x, page + " row width")
		if page != "settings": check(area.encloses(rect), page + " visible " + child.name)
		previous = rect.end.y
	if page == "settings":
		var back: Button = menu.pages.settings.get_child(-1)
		back.grab_focus()
		await settle()
		check(area.encloses(back.get_global_rect().grow(-1)), "focus scrolls to return")
		menu.ui_scale.grab_focus()
		await settle()
		check(area.encloses(menu.ui_scale.get_global_rect().grow(-1)), "focus scrolls to scale")

func check_input() -> void:
	menu.show_page("home")
	await settle()
	await key(KEY_DOWN)
	var multiplayer := root.gui_get_focus_owner()
	check(multiplayer is Button and multiplayer.text == "多人游戏", "arrow navigation")
	await key(KEY_ENTER)
	check(menu.page == "multiplayer" and menu.address.has_focus(), "keyboard opens server field")
	menu.address.text = "127.0.0.1:"
	menu.address.caret_column = menu.address.text.length()
	for digit in "9876": await key(digit.unicode_at(0), digit.unicode_at(0))
	check(menu.address.text == "127.0.0.1:9876", "digits are not hotbar actions")
	await key(KEY_TAB)
	check(menu.player_name.has_focus(), "Tab to name")
	await key(KEY_TAB)
	check(menu.certificate.has_focus(), "Tab to certificate")
	await key(KEY_ESCAPE)
	check(menu.page == "home" and multiplayer.has_focus(), "Escape restores selection")
	await key(KEY_DOWN)
	await key(KEY_ENTER)
	check(menu.page == "settings" and menu.ui_scale.has_focus(), "settings focus")
	await key(KEY_PAGEDOWN)
	check(menu.scroll.scroll_vertical > 0 and menu.scroll.get_global_rect().encloses(root.gui_get_focus_owner().get_global_rect()),"settings page keeps focus visible")
	await key(KEY_PAGEUP)
	check(menu.scroll.scroll_vertical == 0 and menu.scroll.get_global_rect().encloses(root.gui_get_focus_owner().get_global_rect()),"settings page returns to top")
	var number: SpinBox = menu.fov_slider.get_parent().get_child(-1)
	var field := number.get_line_edit()
	field.grab_focus()
	await settle()
	field.select_all()
	await key(KEY_8, 56)
	await key(KEY_4, 52)
	await key(KEY_ENTER)
	check(menu.fov_slider.value == 84 and scene.camera.fov == 84, "numeric setting updates slider and game")
	menu.fov_slider.value = 91
	check(number.value == 91, "slider updates numeric setting")
	await key(KEY_ESCAPE)
	check(menu.page == "home" and root.gui_get_focus_owner().text == "设置", "settings return")

func check_session() -> void:
	var before: WeakRef = weakref(menu.backdrop)
	scene._demo()
	scene._process(0.0)
	check(not menu.visible and not menu.backdrop, "enter stops presentation immediately")
	await settle()
	check(before.get_ref() == null, "presentation resources released")
	await key(KEY_ESCAPE)
	check(menu.page == "pause" and not menu.backdrop and root.get_camera_3d() == scene.camera, "pause keeps world")
	for size in [Vector2i(2560, 1600), Vector2i(800, 500), Vector2i(1280, 720), Vector2i(1280, 800)]:
		root.size = size
		await check_layout("pause")
	menu.open_settings()
	await settle()
	check(not menu.backdrop and menu.return_page == "pause", "in-game settings use world")
	await key(KEY_ESCAPE)
	await key(KEY_ESCAPE)
	check(not menu.visible and not menu.backdrop, "resume without menu viewport")
	scene._leave_game(false)
	check(menu.page == "busy" and not menu.pages.busy.get_child(0).visible, "shutdown cannot be cancelled")
	scene._process(0.0)
	await settle()
	check(menu.visible and menu.page == "home" and menu.backdrop != null, "return creates one fresh presentation")
	check(menu.find_children("*", "SubViewport", true, false).size() == 1, "no duplicate viewport")

func run() -> void:
	var folder := ProjectSettings.globalize_path("res://../target/menu-%d-%d" % [OS.get_process_id(), Time.get_ticks_usec()])
	if DirAccess.make_dir_recursive_absolute(folder) != OK:
		quit(1)
		return
	for suffix in ["SAVE", "CERT", "IDENTITY", "COLUMN_DESIGN", "SETTINGS"]:
		OS.set_environment("EXA_" + suffix + "_PATH", folder.path_join(suffix + ".cfg"))
	OS.set_environment("EXA_BIND", "127.0.0.1:0")
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	menu = scene.hud.menu
	await settle()
	var view: SubViewport = menu.backdrop
	check(view.own_world_3d and view.find_world_3d() != root.find_world_3d(), "independent landscape")
	check(view.get_camera_3d() != null and root.get_camera_3d() == scene.camera, "camera isolation")
	var tower: MeshInstance3D = view.get_node("Column")
	var bounds := tower.get_aabb()
	for index in 8:
		var pixel := view.get_camera_3d().unproject_position(tower.to_global(bounds.get_endpoint(index)))
		check(Rect2(680, 8, 600, 760).has_point(pixel), "tower framed to right of all forms " + str(pixel))
	check(view.size == Vector2i(1280, 800) and view.get_child_count() < 32, "bounded presentation")
	check(view.get_node("grass").multimesh.instance_count > 100 and view.get_node("ridge").multimesh.instance_count > 50, "planted banks and ridges")
	check(not scene.state.ready and not scene.state.connected and not scene.state.local_running, "no world on launch")
	check(view.find_world_3d().environment != scene.environment and not view.find_world_3d().environment.sdfgi_enabled, "separate direct lighting")
	for size in [Vector2i(800, 500), Vector2i(1280, 720), Vector2i(1280, 800)]:
		root.size = size
		for index in 4:
			menu.ui_scale.select(index)
			menu.ui_scale.item_selected.emit(index)
			await settle()
			for page in ["home", "singleplayer", "multiplayer", "busy", "settings"]:
				await check_layout(page)
			check(menu.backdrop == view, "same backdrop across pages and resize")
			check(not scene.state.ready and scene.terrain_nodes.is_empty(), "menu does not stream terrain")
	check(not FileAccess.file_exists(OS.get_environment("EXA_SAVE_PATH")), "no world save")
	menu.show_page("singleplayer")
	await settle()
	var warning: Label = menu.pages.singleplayer.get_child(-2)
	check(warning.text.contains("永久死亡") and warning.is_visible_in_tree(), "survival warning visible")
	menu.show_page("home")
	menu.set_feedback("连接失败 " + "certificate/".repeat(15))
	await settle()
	check(menu.feedback.get_line_count() > 1 and menu.scroll.get_global_rect().encloses(menu.feedback.get_global_rect()), "wrapped connection error")
	await check_input()
	menu.show_busy("正在连接服务器…")
	await settle()
	check(root.gui_get_focus_owner().text == "取消", "connection may be cancelled")
	await key(KEY_ENTER)
	check(scene.pending_action == "home", "cancel routes to session cleanup")
	scene._leave_game(true)
	check(scene.pending_action == "home", "second exit cannot replace an in-progress return")
	scene._process(0.0)
	await settle()
	check(menu.page == "home" and menu.backdrop == view, "cancel restores same backdrop")
	await check_session()
	await check_session()
	scene.queue_free()
	# Let Dummy consume stopped wind and canopy playback before engine teardown.
	await create_timer(0.25).timeout
	print("MENU_UI ", "FAIL" if failed else "PASS", " ", folder)
	quit(1 if failed else 0)
