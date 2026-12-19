extends Control
## Passive HUD layer. Only opacity changes, never layout, focus or input timing.
const Palette = preload("res://src/interface_theme.gd")
const LOW_ALPHA := 0.11
const HIT_ALPHA := 0.34
const QUIET_MS := 75
var voice := AudioStreamPlayer.new()
var click := _tone(640.0, 0.045)
var item := _tone(910.0, 0.055)
var hit := _tone(145.0, 0.12)
var next_sound := 0
var focused := false
var motion := true
var sound := true
var fades := {}
var damage: Tween
var critical := false

func _ready() -> void:
	mouse_filter = MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	modulate.a = 0.0
	var gradient := GradientTexture1D.new()
	gradient.width = 64
	gradient.gradient = Gradient.new()
	gradient.gradient.colors = PackedColorArray([Palette.DANGER, Color(Palette.DANGER, 0)])
	for right in [false, true]:
		var edge := TextureRect.new()
		edge.mouse_filter = MOUSE_FILTER_IGNORE
		edge.texture = gradient
		edge.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		edge.flip_h = right
		edge.anchor_left = 0.92 if right else 0.0
		edge.anchor_right = 1.0 if right else 0.08
		edge.anchor_bottom = 1.0
		add_child(edge)
	voice.volume_db = -20
	voice.max_polyphony = 1
	add_child(voice)

static func _tone(hz: float, seconds: float) -> AudioStreamWAV:
	# Two damped partials, with a short attack and zero endpoints.
	var clip := AudioStreamWAV.new()
	clip.format = AudioStreamWAV.FORMAT_16_BITS
	clip.mix_rate = 22050
	var frames := roundi(seconds * clip.mix_rate)
	var pcm := PackedByteArray()
	pcm.resize(frames * 2)
	for i in frames:
		var t := float(i) / (frames - 1)
		var phase := TAU * hz * i / clip.mix_rate
		var envelope := minf(t * 20.0, 1.0) * pow(1.0 - t, 3)
		pcm.encode_s16(i * 2, roundi(envelope * (22000 * sin(phase) + 7000 * sin(phase * 2.37))))
	clip.data = pcm
	return clip

func set_focused(value: bool) -> void:
	focused = value
	if not focused: reset()

func set_sound(value: bool) -> void:
	sound = value
	if not sound: _silence()

func set_motion(value: bool) -> void:
	motion = value
	if not motion: _stop_motion()

func _silence() -> void:
	voice.stop()
	next_sound = 0

func _stop_motion() -> void:
	for target in fades.keys():
		if is_instance_valid(target): _restore(target)
	fades.clear()
	clear_damage()

func reset() -> void:
	_silence()
	_stop_motion()

func _exit_tree() -> void:
	reset()

func _play(clip: AudioStreamWAV) -> void:
	var now := Time.get_ticks_msec()
	if not focused or not sound: return
	# Damage may interrupt a click. Never cut off a hit with an item update.
	if now < next_sound and (clip != hit or voice.stream == hit): return
	next_sound = now + maxi(QUIET_MS, ceili(clip.get_length() * 1000))
	voice.stream = clip
	voice.play()

func watch_panel(panel: Control) -> void:
	panel.visibility_changed.connect(func():
		if panel.is_visible_in_tree(): open_panel(panel)
		else: _restore(panel))
	for button: BaseButton in panel.find_children("*", "BaseButton", true, false):
		watch_button(button)

func watch_button(button: BaseButton) -> void:
	button.pressed.connect(_play.bind(click))

func open_panel(panel: Control) -> void:
	_play(click)
	reveal(panel)

func select_item(slot: Control) -> void:
	_play(item)
	reveal(slot)

func reveal(target: Control) -> void:
	if not focused or not motion or not target.is_visible_in_tree(): return
	_restore(target)
	var fade := create_tween()
	fades[target] = fade
	target.modulate.a = 0.68
	fade.tween_property(target, "modulate:a", 1.0, 0.12).set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_OUT)
	fade.finished.connect(func(): fades.erase(target))

func _restore(target: Control) -> void:
	if not fades.has(target): return
	fades[target].kill()
	fades.erase(target)
	target.modulate.a = 1.0

func clear_damage() -> void:
	if damage: damage.kill()
	damage = null
	critical = false
	modulate.a = 0.0

func vitals(hurt: bool, low: bool) -> void:
	if not focused: return
	if hurt: _play(hit)
	if not motion or (not hurt and critical == low): return
	clear_damage()
	critical = low
	var resting := LOW_ALPHA if low else 0.0
	if hurt:
		modulate.a = HIT_ALPHA
		damage = create_tween()
		damage.tween_property(self, "modulate:a", resting, 0.32).set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_OUT)
		damage.finished.connect(func(): damage = null)
	else:
		modulate.a = resting
