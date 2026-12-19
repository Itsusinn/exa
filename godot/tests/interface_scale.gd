extends SceneTree
## Exercise actual canvas transforms, settings reload and input through the root window.
const Palette = preload("res://src/interface_theme.gd")
var failed := false
var scene
var menu
var folder: String

func _initialize() -> void:
	call_deferred("run")

func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		push_error(message)

func open_scene() -> void:
	if is_instance_valid(scene):
		scene.queue_free()
		await process_frame
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	scene.set_process(false)
	menu = scene.hud.menu
	menu.open_settings()
	await create_timer(0.35).timeout

func select_scale(index: int) -> void:
	menu.ui_scale.select(index)
	menu.ui_scale.item_selected.emit(index)
	await process_frame
	await process_frame

func capture(page: String) -> void:
	if DisplayServer.get_name() == "headless": return
	await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(image.save_png(folder.path_join(page+".png")) == OK, page)

func turn() -> Vector2:
	menu.hide()
	scene.captured = true
	scene.focused = true
	scene.yaw = 0.0
	scene.pitch = 0.0
	var motion := InputEventMouseMotion.new()
	motion.relative = Vector2(80,40)
	root.push_input(motion, false)
	scene.captured = false
	return Vector2(scene.yaw, scene.pitch)

func run() -> void:
	folder = ProjectSettings.globalize_path("res://../target/interface-%d-%d" % [OS.get_process_id(),Time.get_ticks_usec()])
	if DirAccess.make_dir_recursive_absolute(folder) != OK:
		quit(1)
		return
	for key in ["SETTINGS","IDENTITY","CERT","SAVE"]:
		OS.set_environment("EXA_"+key+"_PATH",folder.path_join(key+".cfg"))
	var path := OS.get_environment("EXA_SETTINGS_PATH")
	var cfg := ConfigFile.new()
	cfg.set_value("interface","scale_percent",999)
	cfg.set_value("video","fov",80)
	check(cfg.save(path) == OK, "fixture")
	var original := FileAccess.get_sha256(path)
	await open_scene()
	check(menu.ui_scale.selected == 0, "unsupported scale falls back to automatic")
	for size in [Vector2i(1280,800), Vector2i(800,500), Vector2i(1280,720), Vector2i(1280,800)]:
		root.size = size
		for i in 6: await process_frame
		var factor := clampf(800.0 / size.y, 1.0, 1.25)
		check(is_equal_approx(root.content_scale_factor,factor),"auto scale at "+str(size))
		check(root.get_visible_rect().encloses(menu.scroll.get_global_rect()), "panel inside window")
		check(menu.scroll.get_global_rect().encloses(menu.ui_scale.get_global_rect()), "zoom available without scrolling")
		await capture("settings-%dx%d" % [size.x,size.y])
	check(FileAccess.get_sha256(path) == original, "resize and fallback leave old settings untouched")
	await select_scale(1)
	var baseline := turn()
	check(baseline.length() > 0.01, "mouse motion received")
	for index in [2,3]:
		await select_scale(index)
		check(baseline.distance_to(turn()) < 0.0005, "mouse turn independent of scale %d" % index)
	await open_scene()
	check(root.content_scale_factor == 1.25 and menu.ui_scale.selected == 3, "manual zoom reload")
	check(scene.camera.fov == 80, "zoom retains FOV")
	menu.show_page("multiplayer")
	await create_timer(0.35).timeout
	check(menu.scroll.get_global_rect().encloses(menu.certificate.get_global_rect()), "server form fits at maximum zoom")
	await capture("multiplayer-125")
	var primary: Button = scene.hud.successor
	var quiet: Button = scene.industry.panel_close
	check(primary.get_theme_stylebox("normal").bg_color == Palette.ACCENT, "primary treatment")
	check(quiet.get_theme_stylebox("normal").bg_color.a == 0, "quiet treatment")
	primary.disabled = true
	check(primary.get_theme_stylebox("disabled").bg_color != Palette.ACCENT, "disabled primary")
	await select_scale(0)
	check(cfg.load(path) == OK and cfg.get_value("interface","scale_percent") == 0, "automatic mode restored")
	print("INTERFACE_SCALE ", "FAIL" if failed else "PASS", " ", folder)
	quit(1 if failed else 0)
