extends Control
signal singleplayer_requested(survival: bool)
signal connect_requested(address: String, player_name: String, certificate: String)
signal resume_requested
signal home_requested
signal quit_requested
signal fov_changed(value: float)
signal lighting_changed(enabled: bool)
signal quality_changed(shadow: int, particles: int)
signal page_opened(navigation: bool)

const Palette = preload("res://src/interface_theme.gd")
const ACCENT := Palette.ACCENT
var page := "home"
var return_page := "home"
var in_game := false
var address: LineEdit
var player_name: LineEdit
var certificate: LineEdit
var fov_slider: HSlider
var gi_toggle: CheckButton
var sensitivity: HSlider
var world_volume: HSlider
var world_muted: CheckButton
var ui_motion: CheckButton
var ui_sound: CheckButton
var fullscreen: CheckButton
const UI_SCALES := [0, 100, 110, 125]
var ui_scale: OptionButton
const Quality = preload("res://src/quality.gd")
const AA_MODES := Quality.AA
var quality: OptionButton
var shadows: OptionButton
var particles: OptionButton
var _custom: Dictionary
var antialiasing: OptionButton
var aa_hint: Label
var pages: Dictionary = {}
var heading: Label
var feedback: Label
var scroll: ScrollContainer
var navigation: Label
var shade: TextureRect
var backdrop: SubViewport
var settings := ConfigFile.new()
var _saved_text := ""
var loading_settings := true
var _previous_focus: Control
var _cancel: Button

func _ready() -> void:
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_STOP
	theme = Palette.create()
	shade = TextureRect.new()
	shade.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	shade.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	shade.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(shade)
	scroll = ScrollContainer.new()
	scroll.follow_focus = true
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	scroll.anchor_left = 0.08
	scroll.anchor_right = 0.08
	scroll.anchor_top = 0.08
	scroll.anchor_bottom = 0.92
	add_child(scroll)
	navigation = _text(self, "", Palette.BODY, Palette.PAPER)
	navigation.mouse_filter = Control.MOUSE_FILTER_IGNORE
	navigation.anchor_left = scroll.anchor_left
	navigation.anchor_right = scroll.anchor_left
	navigation.anchor_top = scroll.anchor_bottom
	navigation.anchor_bottom = scroll.anchor_bottom
	navigation.offset_top = 10
	navigation.offset_right = 428
	var content := VBoxContainer.new()
	content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	content.size_flags_vertical = Control.SIZE_EXPAND_FILL
	content.alignment = BoxContainer.ALIGNMENT_CENTER
	content.add_theme_constant_override("separation", Palette.INSET)
	scroll.add_child(content)
	heading = _text(content, "", Palette.HEADLINE)
	heading.add_theme_font_override("font", Palette.display_font())
	feedback = _text(content, "", Palette.BODY)
	feedback.hide()
	for key in ["home", "singleplayer", "multiplayer", "settings", "pause", "busy"]:
		var column := VBoxContainer.new()
		column.add_theme_constant_override("separation", 12)
		content.add_child(column)
		pages[key] = column
	var home: VBoxContainer = pages.home
	var logo := TextureRect.new()
	logo.texture = preload("res://materials/exa.svg")
	logo.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	logo.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT
	logo.custom_minimum_size = Vector2(244, 84)
	logo.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	logo.mouse_filter = Control.MOUSE_FILTER_IGNORE
	home.add_child(logo)
	home.add_spacer(false).custom_minimum_size.y = Palette.INSET
	_button(home, "单人游戏", func(): show_page("singleplayer"), Palette.PRIMARY)
	_button(home, "多人游戏", func(): show_page("multiplayer"))
	_button(home, "设置", open_settings)
	_button(home, "退出游戏", func(): quit_requested.emit(), Palette.QUIET)
	var pause: VBoxContainer = pages.pause
	_text(pause, "世界仍在运行", Palette.BODY, ACCENT)
	_button(pause, "继续游戏", func(): resume_requested.emit(), Palette.PRIMARY)
	_button(pause, "设置", open_settings)
	_button(pause, "返回主菜单", func(): home_requested.emit())
	_button(pause, "退出游戏", func(): quit_requested.emit(), Palette.QUIET)
	_cancel = _button(pages.busy, "取消", func(): home_requested.emit())
	_build_singleplayer()
	_build_multiplayer()
	_build_settings()
	_load_settings()
	visibility_changed.connect(_sync_backdrop)
	show_page("home")

func _build_singleplayer() -> void:
	var solo: VBoxContainer = pages.singleplayer
	var custom_path := preload("res://src/app_config.gd").environment("SAVE_PATH")
	_text(solo, "两种模式分别存档，进入时自动继续。" if custom_path.is_empty() else "已指定存档路径。已有世界沿用原模式。", Palette.BODY, Palette.MUTED)
	_button(solo, "沙盒世界", func(): singleplayer_requested.emit(false), Palette.PRIMARY)
	_text(solo, "可飞行、传送、测试工业设备。复活时保留背包。", Palette.BODY)
	_button(solo, "生存世界", func(): singleplayer_requested.emit(true)).name = "Survival"
	_text(solo, "角色永久死亡。遗物留在原地，任何人都能拾取。", Palette.BODY, Palette.DANGER)
	_button(solo, "返回", func(): show_page("home"), Palette.QUIET)

func _build_multiplayer() -> void:
	var multi: VBoxContainer = pages.multiplayer
	address = _field(multi, "服务器地址与端口", "127.0.0.1:9876")
	player_name = _field(multi, "玩家名称", "Explorer")
	certificate = _field(multi, "服务器证书 (.der)", ProjectSettings.globalize_path("res://../save/server.cert.der"))
	_button(multi, "连接服务器", func():
		connect_requested.emit(address.text.strip_edges(), player_name.text.strip_edges(), certificate.text.strip_edges()), Palette.PRIMARY)
	_button(multi, "返回", func(): show_page("home"), Palette.QUIET)

func _build_settings() -> void:
	var config: VBoxContainer = pages.settings
	_text(config, "显示", Palette.EMPHASIS, ACCENT)
	ui_scale = _option(config, "界面缩放", ["自动", "100%", "110%", "125%"])
	ui_scale.item_selected.connect(func(_index: int):
		_apply_ui_scale()
		_save_settings())
	fullscreen = CheckButton.new()
	fullscreen.text = "全屏显示"
	config.add_child(fullscreen)
	fullscreen.toggled.connect(func(enabled: bool):
		DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_FULLSCREEN if enabled else DisplayServer.WINDOW_MODE_WINDOWED)
		_save_settings())
	quality = _option(config, "画质", ["低", "中", "高（默认）", "极高", "自定义"])
	quality.item_selected.connect(func(index: int): set_quality(Quality.NAMES[index]))
	shadows = _option(config, "阴影", ["低 · 48 米", "中 · 72 米", "高 · 100 米", "极高 · 144 米"])
	particles = _option(config, "雨雪粒子", ["稀疏 · 25%", "适中 · 50%", "完整 · 100%"])
	shadows.item_selected.connect(func(_index: int): _customize())
	particles.item_selected.connect(func(_index: int): _customize())
	particles.visible = preload("res://src/app_config.gd").environment("V7") != "0"
	antialiasing = OptionButton.new()
	for label in ["抗锯齿：关闭", "抗锯齿：FXAA（轻量）", "抗锯齿：MSAA 2×", "抗锯齿：MSAA 4×（推荐）", "抗锯齿：TAA（时间累积）"]:
		antialiasing.add_item(label)
	config.add_child(antialiasing)
	aa_hint = _text(config, "", Palette.CAPTION, Palette.MUTED)
	antialiasing.item_selected.connect(func(index: int):
		set_antialiasing(AA_MODES[index])
		_customize())
	gi_toggle = CheckButton.new()
	gi_toggle.text = "全局光照"
	gi_toggle.button_pressed = true
	config.add_child(gi_toggle)
	gi_toggle.toggled.connect(func(enabled: bool):
		lighting_changed.emit(enabled)
		_customize())
	_text(config, "操作", Palette.EMPHASIS, ACCENT)
	fov_slider = _slider(config, "视野范围", 55, 100, 1, "°")
	fov_slider.value_changed.connect(func(value: float):
		fov_changed.emit(value)
		_save_settings())
	sensitivity = _slider(config, "鼠标灵敏度", 0.5, 2.0, 0.05, "×")
	sensitivity.value_changed.connect(func(_value: float): _save_settings())
	_text(config, "界面反馈", Palette.EMPHASIS, ACCENT)
	ui_motion = CheckButton.new()
	ui_motion.text = "界面动效与受伤边缘提示"
	config.add_child(ui_motion)
	ui_motion.toggled.connect(func(_enabled: bool): _save_settings())
	ui_sound = CheckButton.new()
	ui_sound.text = "界面音效"
	config.add_child(ui_sound)
	ui_sound.toggled.connect(func(_enabled: bool): _save_settings())
	if preload("res://src/app_config.gd").environment("V7") != "0":
		_text(config, "声音", Palette.EMPHASIS, ACCENT)
		world_volume = _slider(config, "世界音量", 0, 100, 1, "%")
		world_volume.value_changed.connect(func(_value: float): _save_settings())
		world_muted = CheckButton.new()
		world_muted.text = "世界静音"
		config.add_child(world_muted)
		world_muted.toggled.connect(func(_enabled: bool): _save_settings())
	_button(config, "返回", func(): show_page(return_page), Palette.QUIET)

func _load_settings() -> void:
	settings.load(_settings_path())
	_saved_text = settings.encode_to_text()
	ui_scale.select(maxi(0, UI_SCALES.find(settings.get_value("interface", "scale_percent", 0))))
	ui_motion.set_pressed_no_signal(bool(settings.get_value("interface", "motion", true)))
	ui_sound.set_pressed_no_signal(bool(settings.get_value("audio", "ui_sound", true)))
	get_window().size_changed.connect(_apply_ui_scale)
	_apply_ui_scale()
	resized.connect(_fit_shade)
	if world_volume:
		world_volume.value = clampf(float(settings.get_value("audio", "world_volume", 70)), 0, 100)
		world_muted.button_pressed = bool(settings.get_value("audio", "world_muted", false))
	fov_slider.value = clampf(float(settings.get_value("video", "fov", 72)), 55, 100)
	sensitivity.value = clampf(float(settings.get_value("input", "sensitivity", 1.0)), 0.5, 2.0)
	fullscreen.button_pressed = bool(settings.get_value("video", "fullscreen", false))
	# Explicit legacy fields win over a stale preset name.
	var active := Quality.read(settings, "video")
	var preset := str(settings.get_value("video", "quality", "high"))
	if Quality.PRESETS.get(preset) != active: preset = "custom"
	if settings.has_section("custom_quality"): _custom = Quality.read(settings, "custom_quality")
	if preset == "custom": _custom = active
	set_quality(preset)
	loading_settings = false

func _apply_ui_scale() -> void:
	var window := get_window()
	var percent: int = UI_SCALES[ui_scale.selected]
	var factor := percent / 100.0
	if percent == 0:
		# At native size keep the authored canvas. On smaller windows recover
		# text size up to 125%, keeping at least 1024 x 640 for panel layouts.
		var ratio := Vector2(window.size) / Vector2(window.content_scale_size)
		factor = 1.0 / clampf(minf(ratio.x, ratio.y), 0.8, 1.0)
	if not is_equal_approx(window.content_scale_factor, factor):
		window.content_scale_factor = factor

func _sync_backdrop() -> void:
	if is_visible_in_tree() and not in_game:
		# Direct launch options may enter a session in the same frame.
		if not backdrop: _create_backdrop.call_deferred()
	elif backdrop:
		backdrop.render_target_update_mode = SubViewport.UPDATE_DISABLED
		backdrop.get_parent().hide()
		backdrop.get_parent().queue_free()
		backdrop = null

func _create_backdrop() -> void:
	if backdrop or not is_visible_in_tree() or in_game: return
	var picture := TextureRect.new()
	picture.mouse_filter = Control.MOUSE_FILTER_IGNORE
	picture.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	picture.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	add_child(picture)
	move_child(picture, 0)
	backdrop = preload("res://src/menu_landscape.gd").new()
	picture.add_child(backdrop)
	picture.texture = backdrop.get_texture()

func show_busy(title: String, can_cancel := true) -> void:
	_cancel.visible = can_cancel
	show_page("busy")
	heading.text = title

func show_page(next: String) -> void:
	var changed := page != next or not visible
	var navigating := page != "busy" and next != "busy"
	var restore: Control
	if next == "settings" or next in ["multiplayer", "singleplayer"]:
		_previous_focus = get_viewport().gui_get_focus_owner()
	elif next in ["home", "pause"] and page in ["settings", "multiplayer", "singleplayer"]:
		restore = _previous_focus
	page = next
	for key in pages: pages[key].visible = key == page
	heading.visible = page != "home"
	heading.text = {"home":"", "singleplayer":"单人游戏", "multiplayer":"多人游戏",
		"settings":"设置", "pause":"游戏菜单", "busy":"请稍候…"}[page]
	set_feedback("")
	var compact := page in ["home", "pause"]
	navigation.visible = page != "busy"
	if page in ["home", "pause"]:
		navigation.text = "↑ ↓ 选择     Enter 确认" + ("     Esc 继续" if in_game else "")
	else:
		navigation.text = "Tab 切换     Esc 返回" + ("     PgUp / PgDn 翻页" if page == "settings" else "")
	scroll.offset_right = 264 if compact else 428
	scroll.scroll_vertical = 0
	# Anchor the contrast gradient to the text column, including at 125% zoom.
	var fade := GradientTexture2D.new()
	fade.width = 512
	fade.height = 2
	fade.gradient = Gradient.new()
	fade.gradient.offsets = PackedFloat32Array([0.0, 0.53, 1.0])
	fade.gradient.colors = PackedColorArray([Color(Palette.INK, 0.96), Color(Palette.INK, 0.83),
		Color(Palette.INK, 0.24 if in_game else 0.0)])
	shade.texture = fade
	_fit_shade()
	show()
	_sync_backdrop()
	if changed: page_opened.emit(navigating)
	if is_instance_valid(restore) and pages[page].is_ancestor_of(restore):
		restore.grab_focus()
	elif page == "multiplayer":
		address.grab_focus()
	elif page == "busy" and not _cancel.visible:
		return
	else:
		pages[page].find_children("*", "Button", true, false)[0].grab_focus()

func page_settings(direction: int) -> void:
	var previous := scroll.scroll_vertical
	scroll.scroll_vertical += direction * int(scroll.size.y - 56)
	if previous == scroll.scroll_vertical: return
	# Children move during sorting. Choosing from stale rectangles would focus
	# the previous page, causing follow_focus to undo the scroll.
	await scroll.sort_children
	if page != "settings" or not is_visible_in_tree(): return
	var area := scroll.get_global_rect()
	var choices: Array[Node] = pages.settings.find_children("*", "Control", true, false)
	if direction < 0 and scroll.scroll_vertical > 0: choices.reverse()
	for child: Control in choices:
		if child.is_visible_in_tree() and child.focus_mode == Control.FOCUS_ALL and area.encloses(child.get_global_rect()):
			child.grab_focus()
			break

func _fit_shade() -> void:
	if size.x > 0:
		shade.texture.fill_to = Vector2((0.08 + scroll.offset_right / size.x) / 0.53, 0.0)

func set_feedback(message: String) -> void:
	if page == "busy" and message.trim_suffix("…") == heading.text.trim_suffix("…"): message = ""
	if message == feedback.text: return
	feedback.visible = not message.is_empty()
	feedback.text = message
	feedback.add_theme_color_override("font_color", ACCENT if page == "busy" else Palette.DANGER)

func open_settings() -> void:
	return_page = "pause" if in_game else "home"
	show_page("settings")

func _slider(parent: Control, caption: String, minimum: float, maximum: float, step: float, suffix: String) -> HSlider:
	var row := HBoxContainer.new()
	parent.add_child(row)
	var label := _text(row, caption, Palette.BODY)
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var slider := HSlider.new()
	slider.min_value = minimum
	slider.max_value = maximum
	slider.step = step
	slider.custom_minimum_size = Vector2(160, 36)
	slider.scrollable = false
	row.add_child(slider)
	var number := SpinBox.new()
	number.suffix = suffix
	number.custom_minimum_size.x = 104
	number.get_line_edit().add_theme_font_override("font", Palette.technical_font())
	row.add_child(number)
	slider.share(number)
	return slider

func _option(parent: Control, caption: String, choices: Array) -> OptionButton:
	var option := OptionButton.new()
	for choice in choices: option.add_item(caption + "：" + choice)
	parent.add_child(option)
	return option

func set_quality(preset: String) -> void:
	if preset not in Quality.NAMES: return
	if preset == "custom" and _custom.is_empty():
		_customize()
		return
	var values: Dictionary = _custom if preset == "custom" else Quality.PRESETS[preset]
	quality.select(Quality.NAMES.find(preset))
	shadows.select(values.shadow)
	particles.select(values.particles)
	set_antialiasing(values.antialiasing)
	if gi_toggle.button_pressed != values.gi:
		gi_toggle.set_pressed_no_signal(values.gi)
		lighting_changed.emit(values.gi)
	quality_changed.emit(shadows.selected, particles.selected)
	_save_settings()

func _customize() -> void:
	quality.select(Quality.NAMES.find("custom"))
	_custom = {"antialiasing":AA_MODES[antialiasing.selected], "gi":gi_toggle.button_pressed,
		"shadow":shadows.selected, "particles":particles.selected}
	quality_changed.emit(shadows.selected, particles.selected)
	_save_settings()

func set_antialiasing(mode: String) -> void:
	var index := AA_MODES.find(mode)
	if index < 0: index = 3
	mode = AA_MODES[index]
	antialiasing.select(index)
	var viewport := get_viewport()
	# Keep techniques exclusive, including when leaving a temporal mode.
	var msaa := Viewport.MSAA_DISABLED
	if mode == "msaa2": msaa = Viewport.MSAA_2X
	if mode == "msaa4": msaa = Viewport.MSAA_4X
	var screen := Viewport.SCREEN_SPACE_AA_FXAA if mode == "fxaa" else Viewport.SCREEN_SPACE_AA_DISABLED
	if viewport.use_taa and mode != "taa": viewport.use_taa = false
	if viewport.msaa_3d != msaa: viewport.msaa_3d = msaa
	if viewport.screen_space_aa != screen: viewport.screen_space_aa = screen
	if not viewport.use_taa and mode == "taa": viewport.use_taa = true
	aa_hint.text = ["保留原始像素边缘。", "开销较低，画面会稍柔和。", "平滑轮廓，保留纹理清晰度。", "更细致地平滑轮廓，GPU 开销较高。", "改善细节闪烁；移动时可能模糊或拖影。"][index]

func world_gain() -> float:
	return world_volume.value / 100.0 if world_volume and not world_muted.button_pressed else 0.0

func _save_settings() -> void:
	if loading_settings: return
	settings.set_value("interface", "scale_percent", UI_SCALES[ui_scale.selected])
	settings.set_value("interface", "motion", ui_motion.button_pressed)
	settings.set_value("audio", "ui_sound", ui_sound.button_pressed)
	if world_volume:
		settings.set_value("audio", "world_volume", world_volume.value)
		settings.set_value("audio", "world_muted", world_muted.button_pressed)
	settings.set_value("video", "fov", fov_slider.value)
	settings.set_value("video", "quality", Quality.NAMES[quality.selected])
	settings.set_value("video", "shadow", shadows.selected)
	settings.set_value("video", "particles", particles.selected)
	for key in _custom: settings.set_value("custom_quality", key, _custom[key])
	settings.set_value("video", "gi", gi_toggle.button_pressed)
	settings.set_value("video", "antialiasing", AA_MODES[antialiasing.selected])
	settings.set_value("video", "fullscreen", fullscreen.button_pressed)
	settings.set_value("input", "sensitivity", sensitivity.value)
	var next := settings.encode_to_text()
	if next == _saved_text: return
	if settings.save(_settings_path()) == OK:
		_saved_text = next
	else:
		set_feedback("设置保存失败，请检查用户目录权限。")

func _text(parent: Node, text: String, font_size: int, color := Palette.PAPER) -> Label:
	var result := Label.new()
	result.text = text
	result.add_theme_color_override("font_color", color)
	result.add_theme_font_size_override("font_size", font_size)
	result.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	parent.add_child(result)
	return result

func _button(parent: Node, text: String, callback: Callable, role := &"") -> Button:
	var result := Button.new()
	result.text = text
	result.alignment = HORIZONTAL_ALIGNMENT_LEFT
	result.custom_minimum_size.y = 48
	result.theme_type_variation = role
	parent.add_child(result)
	if parent in [pages.home, pages.pause]:
		result.add_theme_font_size_override("font_size", Palette.EMPHASIS)
		for state in ["normal","pressed","hover","hover_pressed"]:
			var style := result.get_theme_stylebox(state).duplicate() as StyleBoxFlat
			style.content_margin_left = Palette.INSET
			result.add_theme_stylebox_override(state,style)
	if role == Palette.PRIMARY:
		result.add_theme_color_override("font_hover_pressed_color", Palette.INK)
		result.add_theme_stylebox_override("hover_pressed", result.get_theme_stylebox("pressed"))
	result.pressed.connect(callback)
	return result

func _field(parent: Node, caption: String, text: String) -> LineEdit:
	_text(parent, caption, Palette.CAPTION)
	var result := LineEdit.new()
	result.text = text
	result.custom_minimum_size.y = 38
	parent.add_child(result)
	return result

func _settings_path() -> String:
	const Config = preload("res://src/app_config.gd")
	var path := Config.environment("SETTINGS_PATH")
	return Config.user_file("settings.cfg") if path.is_empty() else path
