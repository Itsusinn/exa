extends SceneTree
## godot --headless --audio-driver Dummy --path godot --script res://tests/world_audio.gd
const Sound = preload("res://src/world_audio.gd")

class Listener extends Node3D:
	var focused := true
	var gain := 1.0
	var hud := {}
	var state := {"generation":1, "life_generation":1, "player_id":5, "ready":true,
		"body_position":Vector3.ZERO, "grounded":true, "flying":false, "dead":false}
	func world_gain() -> float:
		return gain

var listener := Listener.new()
var sound := Sound.new()
var frame := {"seconds":28800.0, "exposure":1.0, "rain":1.0, "snow":0.0,
	"forest":1.0, "water":1.0, "wind":1.0, "floor_id":"exa:grass"}
var capture := AudioEffectCapture.new()
var failed := false
var checks := 0

func check(ok: bool, message: String) -> void:
	checks += 1
	if not ok:
		failed = true
		push_error(message)

func _initialize() -> void:
	run.call_deferred()

func advance(count: int, dx := 0.0) -> void:
	for i in range(count):
		listener.state.body_position += Vector3(dx, 0, 0)
		sound.present(frame, 1.0 / 30.0)

func peak() -> float:
	# Discard buffered transitions. The probe receives the post-fader signal.
	await create_timer(0.1).timeout
	capture.clear_buffer()
	await create_timer(0.16).timeout
	var count := capture.get_frames_available()
	check(count > 0, "no audio driver frames")
	var value := 0.0
	for sample in capture.get_buffer(count):
		value = maxf(value, maxf(absf(sample.x), absf(sample.y)))
	return value

func run() -> void:
	var master := AudioServer.get_bus_volume_db(0)
	var muted := AudioServer.is_bus_mute(0)
	var probe := AudioServer.get_bus_count()
	AudioServer.add_bus()
	AudioServer.set_bus_name(probe, &"ExaTestProbe")
	AudioServer.add_bus_effect(probe, capture)
	AudioServer.set_bus_volume_db(probe, -80.0)
	root.add_child(listener)
	listener.hud = {"menu":listener}
	listener.add_child(sound)
	sound.setup(listener)
	var bus := AudioServer.get_bus_index(sound.bus_name)
	AudioServer.set_bus_send(bus, &"ExaTestProbe")
	sound.rng.seed = 17
	for i in range(4):
		var loop: AudioStreamWAV = Sound.BANK[i]
		check(loop.loop_mode == AudioStreamWAV.LOOP_FORWARD, "missing loop %d" % i)
	advance(150)
	var wet := await peak()
	check(wet > 0.004 and wet < 0.8, "mixed peak %f" % wet)
	check(sound.voices.size() == 6, "bounded voices")
	frame.exposure = 0.0
	var initial := sound.voices[3].volume_linear
	advance(10)
	var fading := sound.voices[3].volume_linear
	advance(140)
	print("Rain gain ", initial, " / ", fading, " / ", sound.voices[3].volume_linear)
	check(initial > fading and fading > sound.voices[3].volume_linear, "gradual shelter fade")
	check(sound.voices[3].volume_linear < 0.03, "roof attenuates rain")
	frame.exposure = 1.0
	frame.seconds = 0.0
	frame.rain = 0.0
	frame.water = 0.0
	sound.next_call = 0.0
	advance(210)
	check(not sound.voices[4].playing and not sound.voices[1].playing and not sound.voices[3].playing, "dry inland night")
	frame.seconds = 28800.0
	sound.next_call = 0.0
	advance(1)
	check(sound.voices[4].playing and sound.next_call >= 12.0, "daytime bird spacing")
	var surfaces := ["exa:grass", "exa:stone", "exa:wood", "exa:snow", "exa:sand"]
	for i in range(surfaces.size()):
		frame.floor_id = surfaces[i]
		advance(8, 0.132)
		check(sound.voices[5].playing and sound.voices[5].stream in Sound.BANK[5 + i], surfaces[i])
		sound.voices[5].stop()
	for key in ["flying", "grounded", "dead"]:
		if key == "dead":
			advance(8, 0.132)
			check(sound.voices[Sound.FOOT].playing, "local step before death")
		var wind := sound.voices[0].get_stream_playback()
		listener.state[key] = not listener.state[key]
		advance(12, 0.14)
		if key == "dead":
			check(sound.active and not AudioServer.is_bus_mute(bus), "death keeps world bus active")
			check(sound.voices[0].playing and sound.voices[0].get_stream_playback() == wind,
				"wind continues through death")
			check(not sound.voices[Sound.FOOT].playing and not sound.walking and sound.distance == 0.0,
				"death clears local step and distance")
		listener.state[key] = not listener.state[key]
		advance(1)
		check(not sound.voices[5].playing, key)
	advance(20)
	advance(1, 90.0)
	advance(7, 0.14)
	check(not sound.voices[5].playing, "idle and teleport")
	listener.state.generation += 1
	advance(1, 0.14)
	check(not sound.voices[5].playing and sound.distance == 0.0, "idle, teleport, reconnect")
	listener.gain = 0.25
	advance(90)
	check(is_equal_approx(db_to_linear(AudioServer.get_bus_volume_db(bus)), 0.25), "volume")
	listener.focused = false
	advance(1)
	var unfocused := await peak()
	listener.focused = true
	advance(90)
	listener.gain = 0.0
	advance(1)
	var silent := await peak()
	check(unfocused == 0.0 and silent == 0.0, "focus and mute")
	listener.gain = 1.0
	advance(90)
	sound.reset_view()
	var disconnected := await peak()
	check(disconnected == 0.0, "disconnect silence")
	for voice in sound.voices:
		check(not voice.playing, "disconnect")
	if "--wav" in OS.get_cmdline_user_args():
		frame.rain = 1.0
		frame.water = 1.0
		frame.floor_id = "exa:grass"
		advance(150)
		var wav := AudioStreamWAV.new()
		wav.format = AudioStreamWAV.FORMAT_16_BITS
		wav.mix_rate = int(AudioServer.get_mix_rate())
		wav.stereo = true
		var pcm := PackedByteArray()
		capture.clear_buffer()
		for i in 90:
			frame.exposure = 1.0 if i < 45 else 0.0
			advance(1, 0.13)
			await create_timer(1.0 / 30.0).timeout
			for sample in capture.get_buffer(capture.get_frames_available()):
				var offset := pcm.size()
				pcm.resize(offset + 4)
				pcm.encode_s16(offset, roundi(clampf(sample.x, -1, 1) * 32767))
				pcm.encode_s16(offset + 2, roundi(clampf(sample.y, -1, 1) * 32767))
		wav.data = pcm
		var folder := ProjectSettings.globalize_path("res://../target/v7e")
		DirAccess.make_dir_recursive_absolute(folder)
		check(wav.save_to_wav(folder.path_join("mix.wav")) == OK, "save mix")
		sound.reset_view()
		check(await peak() == 0.0, "recording stopped")
	listener.free()
	check(AudioServer.get_bus_count() == probe + 1, "world bus released")
	AudioServer.remove_bus(probe)
	check(AudioServer.get_bus_volume_db(0) == master and AudioServer.is_bus_mute(0) == muted, "Master unchanged")
	print("WORLD_AUDIO peak=", wet, " focus_loss=", unfocused, " mute=", silent, " checks=", checks)
	quit(1 if failed else 0)
