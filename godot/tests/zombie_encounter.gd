extends "res://tests/village.gd"
## Forward+ singleplayer. Keep the normal render loop (and its real delta)
## running through the encounter, including repeats of immutable actor rows.
const GuardSteps := preload("res://src/zombie_audio.gd")
const GUARD := 0x817e780c
const START := Vector3(-370.5, 34, 201.5)
const WEST := Vector3(-384.5, 34, 201.5)
const BOX := Vector3i(-385, 34, 198)
var fixture := OS.get_environment("EXA_KEEP_FIXTURE")
var sound: Node
var repeated := 0
var updates := 0
var last_rows: Array
var strikes := {}
var peak := -100.0
var hurt := false
var first_hp: int
var max_tracks := 0
var max_playing := 0
var last_guard := Vector3.INF
var single_ticks := 0
var bundled := 0
var height_changes := 0

func cell(x: int, z: int) -> Vector3:
	return Vector3(x + 0.5, 34, z + 0.5)

func guard() -> Dictionary:
	for actor in scene.state.actors:
		if actor.id == GUARD: return actor
	return {}

func playing() -> int:
	var n := 0
	for voice in sound.zombies.voices:
		if voice.playing: n += 1
	return n

func sample() -> void:
	if not scene.state.ready: return
	if scene.state.hp < first_hp and not scene.action_effects.motions.is_empty(): hurt = true
	var enemy := guard()
	if not enemy.is_empty() and enemy.position != last_guard:
		if last_guard.is_finite():
			var delta: Vector3 = enemy.position - last_guard
			var dx := Vector2(delta.x,delta.z).length()
			if absf(dx-0.0448)<0.0001: single_ticks += 1
			elif dx>0.045: bundled += 1
			if absf(delta.y)>0.001: height_changes += 1
		last_guard = enemy.position
	if not sound: return
	var steps: RefCounted = sound.zombies
	max_tracks = maxi(max_tracks, steps._tracks.size())
	max_playing = maxi(max_playing, playing())
	if is_same(last_rows,scene.state.actors): repeated += 1
	else: updates += 1
	last_rows = scene.state.actors
	for i in steps.voices.size():
		var voice: AudioStreamPlayer3D = steps.voices[i]
		if not voice.playing or voice.get_playback_position() <= 0 or steps._owners[i] != GUARD: continue
		var bus := AudioServer.get_bus_index(voice.bus)
		if bus < 1 or voice.bus != sound.bus_name: continue
		peak = maxf(peak,AudioServer.get_bus_peak_volume_left_db(bus,0))
		if not strikes.has(voice.stream):
			print("STRIKE ",voice.stream.resource_path," pitch=",voice.pitch_scale," at=",voice.global_position," player=",scene.state.body_position)
			strikes[voice.stream] = true

func until_live(test: Callable, seconds: float, label: String) -> bool:
	var end := Time.get_ticks_msec() + int(1000 * seconds)
	while Time.get_ticks_msec() < end:
		await process_frame
		sample()
		if test.call(): return check(true,label)
		if scene.state.dead: break
	print("TIMEOUT ",scene.state.status," feet=",scene.state.body_position," enemy=",guard()," hp=",scene.state.hp," pending=",scene.state.pending," sections=",scene.state.loaded_sections)
	return check(false,label)

func watch(seconds: float) -> void:
	var end := Time.get_ticks_msec() + int(1000 * seconds)
	while Time.get_ticks_msec() < end:
		await process_frame
		sample()

func approach(point: Vector3) -> bool:
	var end := Time.get_ticks_msec() + 8000
	while Time.get_ticks_msec() < end:
		var offset: Vector3 = point - scene.state.body_position
		if offset.length() < 0.16 or not scene.captured: break
		scene.yaw = atan2(offset.x,-offset.z)
		scene.pitch = -0.12
		Input.action_press("forward")
		await process_frame
		sample()
	Input.action_release("forward")
	# Even when stationary, the normal loop keeps submitting neutral controls.
	# Check the settled position instead of assuming pending can reach zero.
	await watch(0.25)
	if not check(scene.state.grounded,"grounded after releasing forward"): return false
	return check(scene.captured and not scene._owns_pointer and not scene.state.flying and scene.state.body_position.distance_to(point)<0.25,
		"on foot to %s arrived %s" % [point,scene.state.body_position])

func aim_at_guard() -> void:
	var offset: Vector3 = guard().position - scene.state.body_position
	scene.yaw = atan2(offset.x,-offset.z)
	scene.pitch = atan2(offset.y-0.58,Vector2(offset.x,offset.z).length())

func swing() -> void:
	aim_at_guard()
	var key := InputEventKey.new()
	key.physical_keycode = KEY_F
	key.pressed = true
	scene._unhandled_input(key)

func silent() -> bool:
	return not sound.active and AudioServer.is_bus_mute(AudioServer.get_bus_index(sound.bus_name)) and playing()==0 and sound.zombies._tracks.is_empty()

func lure() -> bool:
	var enemy := guard()
	if not check(enemy.get("hp")==30 and enemy.position.distance_to(WEST)<0.01 and scene.entities.has(GUARD),"first visit, 30 HP west guard"): return false
	aim_at_guard()
	await watch(1.0)
	await capture("court.png")
	if not check(guard().position.distance_to(WEST)<0.01 and scene.state.body_position.distance_to(START)<0.01,"stationary at 14 m"): return false
	if sound:
		check(playing()==0 and sound.zombies._tracks.has(GUARD),"silent at rest")
		scene.hud.menu.world_muted.button_pressed = true
		await watch(0.2)
		check(silent(),"world muted")
	swing()
	var crossing := func(): return not guard().is_empty() and guard().position.x > -384
	if not await until_live(crossing,3,"F attracted guard across column -25 to -24"): return false
	print("CROSS ",guard()," feet=",scene.state.body_position)
	if not check(guard().hp==30 and guard().position.distance_to(scene.state.body_position)>13.0 and (not sound or silent()),"still beyond sight without playback"): return false
	if sound: scene.hud.menu.world_muted.button_pressed = false
	if not await until_live(func(): return guard().position.x > -381,5,"closing within sight"): return false
	if sound:
		if not check(strikes.has(GuardSteps.HEAVY) and strikes.has(GuardSteps.SCUFF),"both spatial voices advanced in real snapshots"): return false
		scene._focus_lost()
		await watch(0.15)
		check(silent() and not scene.captured,"focus loss clears voices and tracks")
		scene._focus_gained()
		strikes.clear()
		if not await until_live(func(): return strikes.has(GuardSteps.HEAVY),2,"new stride after focus returns"): return false
	await capture("pursuit.png")
	print("CHASE ",guard()," feet=",scene.state.body_position)
	return true

func evade() -> bool:
	if not await approach(cell(-361,188)): return false
	aim_at_guard()
	var before: Vector3 = guard().position
	await watch(5.0)
	var stopped: Vector3 = guard().position
	await watch(1.2)
	print("EVASION ",before," -> ",stopped," -> ",guard().position," feet=",scene.state.body_position)
	if not check(guard().position==stopped and stopped.distance_to(scene.state.body_position)>13 and scene.state.hp==first_hp,"escaped on foot, guard stopped, no damage"): return false
	if sound: check(playing()==0,"no lingering steps")
	await capture("evaded.png")
	return await approach(START)

func stats(label: String) -> void:
	var s: Dictionary = scene.state
	print(label," t=",s.elapsed_seconds," hp=",s.hp," food=",s.food," water=",s.water," fatigue=",s.fatigue," wounds=",s.wounds," bag=",s.inventory_slots.filter(func(row): return not row.is_empty()))

func fight() -> bool:
	aim_at_guard()
	# Let it land one real blow before counterattacking.
	if not await until_live(func(): return hurt,12,"lost HP and saw impact particles"): return false
	await capture("hurt.png")
	for hp in [20,10,0]:
		swing()
		if not await until_live(func(): return guard().get("hp",0)==hp,1,"F to %d HP" % hp): return false
		if hp:
			check(scene.entities[GUARD]._hurt>0,"actor recoil")
			await watch(0.52)
	if not check(not scene.entities.has(GUARD) and scene.state.hp>0 and not scene.state.dead,"alive, enemy node removed"): return false
	if sound: check(playing()==0 and not sound.zombies._tracks.has(GUARD),"despawn clears audio")
	stats("AFTER_FIGHT")
	if not fixture.is_empty():
		check(scene.state.inventory_slots[0].durability==57 and scene.state.wounds.any(func(w): return w.damage>0),"three hits cost three durability, wound recorded")
	return true

func toolbox(empty: bool) -> bool:
	look(Vector3(BOX)+Vector3(0.5,0.25,0.5))
	if not check(scene.hud.container_target.get("position")==BOX,"crosshair on original toolbox"): return false
	press(KEY_E)
	if not await until_live(func(): return scene.hud.container_open and scene.state.container.get("position")==BOX,3,"E opens toolbox"): return false
	var chest: Dictionary = scene.state.container
	if empty:
		return check(chest.revision==1 and chest.items.is_empty(),"same empty revision after restart")
	if not check(chest.revision==0 and chest.items.size()==1,"one untouched tool"): return false
	var tool: Dictionary = chest.items[0]
	if not check(tool.item_id=="exa:crowbar" and tool.instance_id=="0cb416d14abe8f7a809ffe7f00c62200" and tool.durability==35,"seeded UUID and durability"): return false
	await capture("tool.png")
	var slot: Control = scene.hud.container_panel.chest_slots[0]
	var event := InputEventMouseButton.new()
	event.position = slot.get_global_rect().get_center()
	event.button_index = MOUSE_BUTTON_LEFT
	event.shift_pressed = true
	event.pressed = true
	root.push_input(event,true)
	event.pressed = false
	root.push_input(event,true)
	var transferred := func():
		return scene.state.container.get("revision")==1 and scene.state.container.items.is_empty() and scene.state.inventory_slots.count(tool)==1
	if not await until_live(transferred,3,"Shift-click moves exact tool once"): return false
	press(KEY_ESCAPE)
	return await until_live(func(): return scene.captured and scene.state.container.is_empty(),3,"back to world")

func near_ready() -> bool:
	return scene.state.ready and scene.state.loaded_sections==392 and scene.terrain_pending.is_empty() and scene.terrain_uploaded.size()==392 and scene.environment.sdfgi_enabled

func keep_route() -> bool:
	scene._singleplayer(not fixture.is_empty())
	if not await until_live(near_ready,65,"392 uploaded sections and SDFGI"): return false
	if fixture.is_empty():
		scene.bridge.send_chat("/tp -370.5 34 201.5")
	else:
		check(scene.state.game_mode=="survival" and scene.state.life_generation==1,"first survival life")
	if not await until_live(func(): return near_ready() and scene.state.body_position.distance_to(START)<0.01 and not guard().is_empty(),45,"east court ready"): return false
	first_hp = scene.state.hp
	stats("ARRIVAL")
	print("V7=",scene.v7_enabled," GI=",scene.environment.sdfgi_enabled," quality=",scene.hud.menu.quality.selected," coverage=",scene.distant.coverage_ratio)
	check(scene._scripted_input and scene.captured and not scene._owns_pointer and scene.hud.menu.quality.selected==2,"virtual controls, default high preset")
	if OS.get_environment("EXA_V7")=="0":
		check(not sound and not scene.v7_enabled and scene.weather_views.is_empty() and not scene.v9_enabled,"static fallback")
	else:
		check(sound!=null and scene.v7_enabled,"world audio installed")
	if not await lure() or not await evade() or not await fight(): return false
	print("GUARD single_ticks=",single_ticks," bundled=",bundled," vertical_over_mm=",height_changes)
	check(single_ticks>0 and max_tracks<=GuardSteps.MAX_TRACKS and max_playing<=GuardSteps.MAX_VOICES,"30 Hz stride samples within tracking and voice limits")
	if not await approach(cell(-384,201)) or not await approach(cell(-384,198)): return false
	if not await toolbox(false): return false
	stats("LOOT")
	var bag: Array = scene.state.inventory_slots.duplicate(true)
	var generation: int = scene.state.generation
	scene.set_process(false)
	await leave()
	if sound: check(silent(),"disconnect clears world and spatial voices")
	scene._focus_gained()
	scene._singleplayer(not fixture.is_empty())
	scene.set_process(true)
	if not await until_live(near_ready,65,"reopen with 49 columns"): return false
	await watch(0.8)
	if not check(scene.state.generation!=generation and scene.state.body_position.distance_to(cell(-384,198))<0.25 and guard().is_empty() and not scene.entities.has(GUARD),"new session, same room without guard"): return false
	check(scene.state.inventory_slots==bag,"entire inventory persisted")
	if sound: check(sound.active and sound.generation==scene.state.generation and playing()==0,"ambient resumed without stale steps")
	if not await toolbox(true): return false
	await capture("reopened.png")
	return true

func run() -> void:
	var base := ProjectSettings.globalize_path("res://../target/r4-f2")
	if fixture.is_empty():
		folder = base.path_join("sandbox-"+str(Time.get_unix_time_from_system()))
		if DirAccess.make_dir_recursive_absolute(folder)!=OK or FileAccess.file_exists(folder.path_join("world3d.bin")):
			quit(1)
			return
	else:
		folder = base.path_join("keep-"+fixture)
		if not fixture.is_valid_int() or not FileAccess.file_exists(folder.path_join("world3d.bin")) or not FileAccess.file_exists(folder.path_join("client.uuid")):
			quit(1)
			return
	print("ENCOUNTER_EVIDENCE=",folder)
	var names := {"SAVE":"world3d.bin","IDENTITY":"client.uuid","CERT":"server.cert.der","SETTINGS":"settings.cfg"}
	for key in names: OS.set_environment("EXA_"+key+"_PATH",folder.path_join(names[key]))
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.focus_exited.disconnect(scene._focus_lost)
	scene.hud.menu.loading_settings = true
	scene._focus_gained()
	if scene.v7_enabled: sound = scene.weather_views[2]
	var completed := await keep_route()
	print("AUDIO updates=",updates," repeated=",repeated," max_tracks=",max_tracks," max_playing=",max_playing," combined_world_peak_db=",peak)
	if sound:
		check(max_tracks==1 and max_playing==1 and sound.zombies.voices.size()==3 and peak>-90,"one real track, bounded pool and active mix")
	scene.set_process(false)
	await leave()
	scene.queue_free()
	await process_frame
	print("ENCOUNTER_RESULT=", "PASS" if completed and not failed else "FAIL")
	quit(0 if completed and not failed else 1)
