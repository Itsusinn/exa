extends "res://tests/world_audio.gd"
## godot --headless --audio-driver Dummy --path godot --script res://tests/zombie_audio.gd
const Steps = preload("res://src/zombie_audio.gd")
const TICK := 1.0 / 30.0
const DX := 1.344 * TICK
var camera := Camera3D.new()
var steps := sound.zombies

func actor(pos: Vector3, id := 9001, hp := 20, kind := 1) -> Dictionary:
	var row := {"position":pos, "kind":kind, "hp":hp, "max_hp":20, "id":id, "yaw":0.0}
	row.make_read_only()
	return row

func snapshot(rows: Array, delta := TICK) -> void:
	rows.make_read_only()
	listener.state.actors = rows
	sound.present(frame, delta)

func walk(x: float, start := 0, ticks := 22) -> void:
	for i in range(start, start + ticks):
		snapshot([actor(Vector3(x, 0, (i - 21) * DX))])

func playing() -> int:
	var count := 0
	for voice in steps.voices:
		if voice.playing:
			count += 1
	return count

func stereo_peak(seconds := 0.24) -> Vector2:
	var deadline := Time.get_ticks_msec() + 1000
	while capture.get_frames_available() < seconds * AudioServer.get_mix_rate() and Time.get_ticks_msec() < deadline:
		await process_frame
	var count := capture.get_frames_available()
	check(count >= seconds * AudioServer.get_mix_rate() and capture.get_discarded_frames() == 0, "continuous Dummy samples")
	var levels := Vector2.ZERO
	for sample in capture.get_buffer(count):
		levels = levels.max(sample.abs())
	return levels

func isolated_walk(x: float, gain: float, yaw: float, ticks := 22) -> void:
	sound.reset_view()
	listener.gain = gain
	camera.rotation.y = yaw
	snapshot([])
	# Isolate spatial sources for this measurement, retaining the real bus fader.
	for voice in sound.voices:
		voice.stop()
	await create_timer(0.12).timeout
	capture.clear_buffer()
	for i in ticks:
		listener.state.actors = [actor(Vector3(x, 0, (i - 21) * DX))]
		steps.present(listener.state, camera, TICK)

func measure(x: float, gain: float, yaw: float) -> Vector2:
	await isolated_walk(x, gain, yaw)
	var result := await stereo_peak()
	if absf(x) < Steps.RANGE:
		check(playing() == 1, "one low heavy strike")
		check(steps.voices[0].stream == Steps.HEAVY and steps.voices[0].pitch_scale < 0.8, "heavy WAV")
	return result

func tails() -> void:
	for change in ["gone", "killed", "focus", "mute", "dead", "reset"]:
		listener.focused = true
		listener.state.dead = false
		await isolated_walk(2.0, 1.0, 0.0, 38 if change == "killed" else 22)
		# 3D playback starts on the physics tick, independently of the Dummy
		# mix thread. Stop on actual signal onset, not a fixed wall-clock delay.
		var deadline := Time.get_ticks_msec() + 1000
		var level := Vector2.ZERO
		while level.y <= 0.001 and Time.get_ticks_msec() < deadline:
			await process_frame
			for sample in capture.get_buffer(capture.get_frames_available()):
				level = level.max(sample.abs())
		check(capture.get_discarded_frames() == 0, "tail probe samples")
		check(level.y > level.x and level.y > 0.001, "audible before %s %s" % [change, level])
		check(playing() == 1, "started in mixer " + change)
		match change:
			"gone": snapshot([])
			"killed": snapshot([actor(Vector3(2, 0, 0), 9001, 0)])
			"focus":
				listener.focused = false
				advance(1)
			"mute":
				listener.gain = 0.0
				advance(1)
			"dead":
				listener.state.dead = true
				advance(1)
			"reset": sound.reset_view()
		for i in Sound.FOOT:
			sound.voices[i].stop()
		check(await peak() == 0.0, "no mixed tail " + change)

func death_mix() -> void:
	sound.reset_view()
	snapshot([])
	advance(150)
	walk(2.0)
	advance(8, 0.132)
	var foot := sound.voices[Sound.FOOT]
	check(foot.playing and playing() == 1, "both footsteps before death")
	var rain := sound.voices[3].get_stream_playback()
	var water := sound.voices[1].get_stream_playback()
	listener.state.dead = true
	advance(1, 0.132)
	check(not foot.playing and playing() == 0, "death stops both footsteps immediately")
	for i in 40:
		listener.state.body_position.x += 0.132
		walk(2.0, 22 + i, 1)
		check(not foot.playing and playing() == 0 and sound.distance == 0.0 and steps._tracks.is_empty(),
			"no movement audio or accumulated stride during death")
	check(sound.voices[3].playing and sound.voices[3].get_stream_playback() == rain
		and sound.voices[3].volume_linear > 0.245, "rain continues at full level")
	check(sound.voices[1].playing and sound.voices[1].get_stream_playback() == water,
		"water continues through death")
	var ambient := await peak()
	check(ambient > 0.004 and ambient < 0.8, "ambient mix on death page")
	print("DEATH_AMBIENT peak=", ambient)
	# No generation change: the dead flag alone must discard both baselines.
	listener.state.dead = false
	listener.state.body_position.x += 0.132
	walk(2.0, 62, 1)
	check(not foot.playing and playing() == 0 and sound.distance == 0.0
		and steps._tracks.has(9001) and steps._tracks[9001].distance == 0.0, "fresh revival baselines")
	advance(7, 0.132)
	check(not foot.playing, "no early local step after revival")
	advance(1, 0.132)
	check(foot.playing, "local steps resume")
	walk(2.0, 63, 20)
	check(playing() == 0, "no early zombie step after revival")
	walk(2.0, 83, 1)
	check(playing() == 1, "zombie steps resume")

func boundaries() -> void:
	camera.rotation.y = 0.0
	listener.gain = 1.0
	sound.reset_view()
	walk(2.0, 0, 21)
	check(playing() == 0, "initial position and partial stride")
	advance(60)
	walk(2.0, 21, 1)
	check(playing() == 0, "idle reused snapshot cannot complete stride")
	for i in 50:
		snapshot([actor(Vector3(2, 0, 0)), actor(Vector3(i * DX, 0, 2), 20, 20, 0),
			actor(Vector3(i * DX, 0, 3), 30, 0), actor(Vector3(2, 0, 34 - i * DX), 40)])
	check(playing() == 0 and steps._tracks.size() == 1, "static, peer, dead and sleeping")
	for i in 40:
		snapshot([actor(Vector3(2, -i * 0.1, i * DX))])
	check(playing() == 0, "fall with lateral travel")
	snapshot([])
	walk(2.0)
	check(playing() == 1, "walk")
	advance(3)
	check(playing() == 1, "repeated frames preserve attack")
	advance(12)
	check(playing() == 0, "stop without new snapshot")
	for change in ["gone", "killed", "kind", "jump", "fall", "hitch", "listener", "dead",
			"generation", "life_generation", "player_id", "ready", "focus", "mute", "reset"]:
		snapshot([])
		walk(2.0)
		check(playing() == 1, "start " + change)
		match change:
			"gone": snapshot([])
			"killed": snapshot([actor(Vector3(2, 0, 0), 9001, 0)])
			"kind": snapshot([actor(Vector3(2, 0, 0), 9001, 20, 0)])
			"jump": snapshot([actor(Vector3(6, 0, 0))])
			"fall": snapshot([actor(Vector3(2, -0.1, 0))])
			"hitch": snapshot([actor(Vector3(2, 0, DX))], 0.5)
			"listener":
				camera.position.x += 3.0
				advance(1)
				camera.position.x -= 3.0
			"dead", "ready":
				listener.state[change] = not listener.state[change]
				advance(1)
				listener.state[change] = not listener.state[change]
			"generation", "life_generation", "player_id":
				listener.state[change] += 1
				advance(1)
			"focus":
				listener.focused = false
				advance(1)
				listener.focused = true
			"mute":
				listener.gain = 0.0
				advance(1)
				listener.gain = 1.0
			"reset": sound.reset_view()
		check(playing() == 0, "remove tail " + change)
		walk(2.0, 22, 2)
		check(playing() == 0, "no carry on reuse " + change)
	snapshot([])
	walk(2.0)
	walk(2.0, 22, 16)
	check(playing() == 1 and steps.voices[0].stream == Steps.SCUFF, "second foot scuffs at 1.65 m")
	snapshot([])
	walk(2.0, 0, 21)
	snapshot([])
	walk(2.0, 21, 3)
	check(playing() == 0, "reused ID starts fresh after partial stride")
	snapshot([])
	for i in 26:
		snapshot([actor(Vector3(0, 0, -10 + i * DX))])
	check(playing() == 1, "approach")
	for i in 17:
		snapshot([actor(Vector3(i * DX, 0, -10 + 25 * DX))])
	check(steps.voices[0].global_position.x > 0.0, "turn around listener")
	for i in 21:
		snapshot([actor(Vector3(16 * DX, 0, -10 + (25 - i) * DX))])
	check(steps.voices[0].global_position.z < -9.5, "recede")

func dense_mix() -> void:
	sound.reset_view()
	snapshot([])
	advance(150)
	capture.clear_buffer()
	var rows := []
	for i in 1024:
		rows.append(actor(Vector3(40, 0, 0), 10000 + i))
	for i in 25:
		var moving := rows.duplicate()
		for j in 64:
			moving.append(actor(Vector3(0.5 + j * 0.08, 0, (i - 23) * DX), 20000 + j))
		snapshot(moving)
	check(steps._tracks.size() == Steps.MAX_TRACKS and steps._tracks.has(20000), "bounded late IDs")
	check(playing() == Steps.MAX_VOICES and steps.voices.size() == Steps.MAX_VOICES, "fixed pool")
	check(steps._owners.has(20000) and not steps._owners.has(20063), "near priority")
	advance(8, 0.132)
	check(sound.voices[Sound.FOOT].playing and sound.voices[Sound.FOOT].volume_linear >= 0.31,
		"full strength local step")
	check(sound.voices[3].volume_linear > 0.245, "rain preserved")
	var mixed := await stereo_peak()
	check(maxf(mixed.x, mixed.y) > 0.02 and maxf(mixed.x, mixed.y) < 0.8,
		"dense mixed peak")
	print("DENSE_MIX ", mixed)
	snapshot([])
	check(playing() == 0 and steps._tracks.is_empty(), "dense despawn")

func run() -> void:
	var master := AudioServer.get_bus_volume_db(0)
	var muted := AudioServer.is_bus_mute(0)
	var probe := AudioServer.get_bus_count()
	AudioServer.add_bus()
	AudioServer.set_bus_name(probe, &"ExaZombieProbe")
	capture.buffer_length = 4.0
	AudioServer.add_bus_effect(probe, capture)
	AudioServer.set_bus_volume_db(probe, -80.0)
	root.add_child(listener)
	listener.hud = {"menu":listener}
	listener.add_child(camera)
	camera.position = Vector3(0, 1.58, 0)
	camera.current = true
	listener.add_child(sound)
	sound.setup(listener)
	sound.rng.seed = 17
	AudioServer.set_bus_send(AudioServer.get_bus_index(sound.bus_name), &"ExaZombieProbe")
	var left := await measure(-3.0, 1.0, 0.0)
	var right := await measure(3.0, 1.0, 0.0)
	var turned := await measure(3.0, 1.0, PI)
	var far := await measure(12.0, 1.0, 0.0)
	var outside := await measure(16.0, 1.0, 0.0)
	var quiet := await measure(3.0, 0.25, 0.0)
	print("STEREO left=", left, " right=", right, " turned=", turned,
		" far=", far, " outside=", outside, " quarter=", quiet)
	check(left.x > left.y * 1.8 and right.y > right.x * 1.8 and turned.x > turned.y * 1.8, "camera panning")
	check(right.y > 0.01 and right.y > far.y * 2 and far.y > 0.001 and outside == Vector2.ZERO,
		"range rolloff")
	check(absf(quiet.y / maxf(right.y, 0.001) - 0.25) < 0.035, "post-fader quarter volume")
	boundaries()
	await dense_mix()
	await death_mix()
	await tails()
	walk(2.0)
	check(playing() == 1, "active before disconnect")
	sound.reset_view()
	check(await peak() == 0.0, "disconnect silence")
	walk(2.0)
	check(playing() == 1, "active before exit")
	listener.free()
	check(await peak() == 0.0, "exit silence")
	check(AudioServer.get_bus_count() == probe + 1, "released bus")
	AudioServer.remove_bus(probe)
	check(AudioServer.get_bus_volume_db(0) == master and AudioServer.is_bus_mute(0) == muted, "Master unchanged")
	print("ZOMBIE_AUDIO checks=", checks, " failed=", failed)
	quit(1 if failed else 0)
