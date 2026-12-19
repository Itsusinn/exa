extends "res://tests/zombie_encounter.gd"
## Two normal --connect clients. Markers order observations, never game state.
const WALL := Vector3(-387.5,34,201.5)
const AISLE := Vector3(-383.5,34,198.5)
const SECOND := Vector3(-383.5,34,199.9)
var role := OS.get_environment("EXA_EXPEDITION_ROLE")
var phase := OS.get_environment("EXA_EXPEDITION_PHASE")
var hunter := role == "1"
var other := "2" if hunter else "1"
var cert := OS.get_environment("EXA_CERT_PATH")
var address := OS.get_environment("EXA_TEST_ADDRESS")
var identity := OS.get_environment("EXA_IDENTITY_PATH")
var base := cert.get_base_dir()
var profile := ""
var remote_id := 0

func capture(file: String) -> void:
	await super.capture(file)
	var frame := Image.load_from_file(folder.path_join(file))
	if not check(frame!=null and not frame.is_empty(),"read back "+file): return
	var low := 1.0
	var high := 0.0
	for y in range(0,frame.get_height(),19):
		for x in range(0,frame.get_width(),19):
			var light := frame.get_pixel(x,y).get_luminance()
			low = minf(low,light)
			high = maxf(high,light)
	check(high-low>0.1,"nonuniform rendered frame "+file)

func barrier(tag: String) -> bool:
	var path := base.path_join(phase+"-"+tag+"-")
	var marker := FileAccess.open(path+role,FileAccess.WRITE)
	if not check(marker!=null,"publish "+tag): return false
	marker.close()
	return await until_live(func(): return FileAccess.file_exists(path+other),110,"both "+tag)

func peers() -> Array:
	return scene.state.actors.filter(func(a): return a.kind==0)

func alongside(point: Vector3) -> bool:
	var players := peers()
	return players.size()==1 and players[0].position.distance_to(point)<0.28 and scene.entities.has(players[0].id)

func arrive(stage: String) -> bool:
	if not await until_live(near_ready,100,stage+" 392 sections uploaded with SDFGI"): return false
	var uuid := FileAccess.get_file_as_string(identity).strip_edges()
	if profile.is_empty(): profile = uuid
	print("ARRIVAL ",stage," t=",Time.get_ticks_msec()," user=",OS.get_user_data_dir()," uuid=",uuid,
		" id=",scene.state.player_id," generation=",scene.state.generation," feet=",scene.state.body_position,
		" near=",scene.terrain_uploaded.size()," distant=",scene.distant.coverage_ratio)
	if not check(scene._scripted_input and scene.captured and not scene._owns_pointer and scene.state.connected
			and not scene.state.local_running and scene.state.game_mode=="sandbox" and profile==uuid and not uuid.is_empty()
			and scene.v7_enabled and sound.active and sound.generation==scene.state.generation,"virtual remote session and current audio"): return false
	if not await barrier(stage+"-joined"): return false
	if not await until_live(func(): return peers().size()==1,8,"only one remote player"): return false
	remote_id = peers()[0].id
	scene.hud.chat_requested.emit("court-"+stage+"-"+role)
	var line := "Player %d: court-%s-%s" % [remote_id,stage,other]
	if not await until_live(func(): return scene.state.journal.has(line),8,line): return false
	return await barrier(stage+"-chat")

func travel(point: Vector3) -> bool:
	scene.bridge.send_chat("/tp %s %s %s" % [point.x,point.y,point.z])
	if not await until_live(func(): return scene.state.body_position.distance_to(point)<0.02,50,"tp "+str(point)): return false
	await watch(0.75)
	return await until_live(near_ready,70,"uploaded after tp")

func boundary() -> bool:
	if hunter:
		if not await travel(START): return false
	else:
		scene.bridge.send_chat("/fly on")
		if not await until_live(func(): return scene.state.flying,5,"hover"): return false
		await watch(0.75)
	for dx in [48,49]:
		var high := Vector3(WEST.x+dx,90,WEST.z)
		if not hunter and not await travel(high): return false
		if not await barrier("dx"+str(dx)): return false
		var remote := high if hunter else START
		if not await until_live(func(): return alongside(remote),8,"other player at "+str(remote)): return false
		var visible: bool = hunter or dx==48
		await watch(0.4)
		print("BOUNDARY dx=",dx," self=",scene.state.body_position," peer=",peers()," guard=",guard())
		if not check(scene.entities.has(GUARD)==visible and (guard().get("hp")==30 if visible else guard().is_empty()),
				"per-player actor projection dx="+str(dx)): return false
		if not await barrier("seen"+str(dx)): return false
	if not hunter:
		if not await travel(WALL): return false
		scene.bridge.send_chat("/fly off")
		if not await until_live(func(): return not scene.state.flying and scene.state.grounded,6,"observer grounded"): return false
	if not await barrier("stationed"): return false
	return await until_live(func(): return alongside(WALL if hunter else START) and guard().get("hp")==30,8,"court and west wall")

func shared_fight() -> bool:
	aim_at_guard()
	await watch(1.0)
	await capture("court.png")
	print("STILL ",guard()," self=",scene.state.body_position," peer=",peers())
	if not check(guard().get("hp")==30 and guard().kind==1 and guard().position.distance_to(WEST)<0.01
			and scene.state.actors.filter(func(a): return a.id==GUARD).size()==1
			and scene.state.body_position.distance_to(START if hunter else WALL)<0.01
			and sound.zombies._tracks.has(GUARD) and playing()==0,"stationary guard tracked without strikes"): return false
	if not await barrier("still"): return false
	if hunter: swing()
	if not await until_live(func(): return guard().get("hp")==30 and guard().position.x > -384,5,"cross -25 to -24"): return false
	print("CROSS ",guard()," self=",scene.state.body_position," peer=",peers())
	if not check(guard().position.distance_to(START)>13.0 and alongside(WALL if hunter else START),"crossed before visual range"): return false
	if not await until_live(func(): return guard().get("hp")==30 and guard().position.x > -380,9,"pursuit"): return false
	await capture("pursuit.png")
	if not check(strikes.has(GuardSteps.HEAVY) and strikes.has(GuardSteps.SCUFF) and single_ticks>0 and peak > -90,
			"both real 3D strikes and advancing mix"): return false
	print("AUDIO ticks=",single_ticks," bundled=",bundled," peak=",peak," tracks=",max_tracks," playing=",max_playing)
	if not await until_live(func(): return guard().get("hp")==30 and guard().position.distance_to(START)<2.35,12,"in melee range"): return false
	for hp in [20,10,0]:
		if not await barrier("before"+str(hp)): return false
		if hunter: swing()
		if not await until_live(func(): return guard().get("hp",0)==hp,5,"guard HP "+str(hp)): return false
		print("HIT ",hp," guard=",guard()," self=",scene.state.body_position," hp=",scene.state.hp," peer=",peers())
		if not check(scene.entities.has(GUARD)==(hp>0) and scene.state.hp>0 and alongside(WALL if hunter else START),"actor and players"): return false
		if hp:
			await capture("hp%d.png" % hp)
			await watch(0.5)
	var fighter_hp: int = scene.state.hp if hunter else peers()[0].hp
	if not check(fighter_hp>0 and fighter_hp<100 and (peers()[0].hp if hunter else scene.state.hp)==100,"only the fighter took damage"): return false
	if not check(not sound.zombies._tracks.has(GUARD) and not sound.zombies._owners.has(GUARD)
			and playing()==0 and guard().is_empty(),"guard removed from projection, scene and audio"): return false
	return await barrier("killed")

func loot() -> bool:
	if hunter:
		if not await approach(cell(-384,201)) or not await approach(AISLE): return false
	else:
		if not await until_live(func(): return alongside(Vector3(-377,34,201.5)),12,"saw fighter walking through court"): return false
		if not await until_live(func(): return alongside(AISLE),20,"observed walk to toolbox"): return false
	if not await barrier("walked"): return false
	if hunter:
		if not await until_live(func(): return alongside(cell(-384,201)),80,"observer entered room"): return false
		if not await until_live(func(): return alongside(Vector3(-383.5,34,200.7)),10,"saw observer walking north"): return false
	else:
		if not await travel(cell(-384,201)) or not await approach(SECOND): return false
		look(Vector3(BOX)+Vector3(0.5,0.25,0.5))
		press(KEY_E)
		if not await until_live(func(): return scene.state.container.get("position")==BOX,6,"watch toolbox"): return false
		var box: Dictionary = scene.state.container
		if not check(box.revision==0 and box.items.size()==1 and box.items[0].instance_id=="0cb416d14abe8f7a809ffe7f00c62200"
				and box.items[0].durability==35,"same original tool"): return false
		await capture("tool.png")
	if not await barrier("stock"): return false
	if hunter:
		if not await toolbox(false): return false
		if not check(scene.state.inventory_revision==1,"one inventory transfer"): return false
	else:
		if not await until_live(func(): return scene.state.container.get("revision")==1 and scene.state.container.items.is_empty(),8,"shared removal"): return false
		if not await close_box(): return false
	return await barrier("looted")

func close_box() -> bool:
	press(KEY_ESCAPE)
	return await until_live(func(): return scene.captured and scene.state.container.is_empty(),5,"close toolbox")

func coords(point: Vector3) -> Array:
	return [point.x,point.y,point.z]

func record(stage: String) -> bool:
	var bag := []
	for i in scene.state.inventory_slots.size():
		var item: Dictionary = scene.state.inventory_slots[i]
		if not item.is_empty(): bag.append([i,item.item_id,item.quantity,item.get("instance_id",""),item.get("durability",0)])
	var expected := [[0,"exa:crowbar",1,"0cb416d14abe8f7a809ffe7f00c62200",35]] if hunter else []
	if not check(scene.state.inventory_slots.size()==36 and bag==expected and scene.state.body_position.distance_to(AISLE if hunter else SECOND)<0.28
			and alongside(SECOND if hunter else AISLE) and not scene.entities.has(GUARD) and guard().is_empty()
			and not sound.zombies._tracks.has(GUARD) and not scene._owns_pointer,stage+" positions, slots and guard absence"): return false
	if not await toolbox(true): return false
	await capture(stage+"-empty.png")
	var report := {"uuid":profile,"player":scene.state.player_id,"peer":peers()[0].id,
		"position":coords(scene.state.body_position),"peer_position":coords(peers()[0].position),
		"slots":bag,"revision":scene.state.container.revision,"items":scene.state.container.items}
	print("REPORT ",stage," ",JSON.stringify(report))
	var out := FileAccess.open(base.path_join(stage+"-"+role+".json"),FileAccess.WRITE)
	if not check(out!=null,"open report"): return false
	out.store_string(JSON.stringify(report))
	out.close()
	if not await close_box(): return false
	return await barrier(stage+"-recorded")

func disconnect_peer() -> void:
	scene.set_process(false)
	await leave()
	check(not scene.state.connected and not scene.state.ready and scene.entities.is_empty()
		and scene.state.actors.is_empty() and silent() and not scene._owns_pointer,"disconnected, actors and voices cleared")

func reconnect(turn: String) -> bool:
	var me: int = scene.state.player_id
	var generation: int = scene.state.generation
	# The other process can already have left after publishing its marker.
	var remote := remote_id
	if role==turn:
		await disconnect_peer()
	else:
		if not await until_live(func(): return peers().is_empty() and not scene.entities.has(remote),12,"witnessed peer leave"): return false
	if not await barrier("offline-"+turn): return false
	if role==turn:
		scene._focus_gained()
		scene._connect_game(address,"Court"+role,cert)
		scene.set_process(true)
	if not await arrive("round"+turn): return false
	if role==turn:
		return check(scene.state.generation!=generation and scene.state.player_id!=me and peers()[0].id==remote,"same profile, fresh connection")
	return check(scene.state.generation==generation and scene.state.player_id==me and peers()[0].id!=remote
		and not scene.entities.has(remote),"only replacement peer visible")

func exercise() -> bool:
	# main._ready has already received --connect. Sampling the actual pending
	# request avoids mistaking network latency for a delay until menu drawing.
	var before: int = scene.bridge.snapshot().generation
	if not check(scene.entering_game and scene._entry_after_draw.is_valid() and not scene._menu_drawn,"remote request queued before first draw"): return false
	for i in 2:
		await RenderingServer.frame_post_draw
		print("DRAW ",i+1," t=",Time.get_ticks_msec()," queued=",scene._entry_after_draw.is_valid(),
			" generation=",scene.bridge.snapshot().generation," background=",scene.hud.menu.backdrop.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE,Viewport.RENDER_INFO_DRAW_CALLS_IN_FRAME))
		if i==0 and not check(scene._entry_after_draw.is_valid() and scene.bridge.snapshot().generation==before,"still deferred after first window draw"): return false
	if not check(scene._menu_drawn and not scene._entry_after_draw.is_valid() and scene.bridge.snapshot().generation!=before,"request consumed after background draw"): return false
	if not await arrive(phase): return false
	if phase=="reopen": return await record(phase)
	if not await boundary() or not await shared_fight() or not await loot(): return false
	if not await record("live"): return false
	for turn in ["1","2"]:
		if not await reconnect(turn): return false
		if not await barrier("replaced-"+turn): return false
	return await record("reconnect")

func run() -> void:
	if DisplayServer.get_name()=="headless" or RenderingServer.get_current_rendering_method()!="forward_plus" \
			or role not in ["1","2"] or phase not in ["live","reopen"] or not address.begins_with("127.0.0.1:") \
			or not FileAccess.file_exists(cert) or FileAccess.file_exists(identity)!=(phase=="reopen"):
		push_error("Run zombie_graphics with two isolated Forward+ peers")
		quit(1)
		return
	folder = base.path_join(phase+"-"+role)
	if DirAccess.make_dir_absolute(folder)!=OK:
		quit(1)
		return
	scene = load("res://scenes/main.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	root.focus_exited.disconnect(scene._focus_lost)
	scene.hud.menu.loading_settings = true
	scene._focus_gained()
	sound = scene.weather_views[2]
	var completed := await exercise()
	if not completed:
		print("FAILED ",scene.state.status," feet=",scene.state.body_position," actors=",scene.state.actors,
			" journal=",scene.state.journal," uploaded=",scene.terrain_uploaded.size()," pending=",scene.terrain_pending.size())
		await capture("failure.png")
	await disconnect_peer()
	scene.queue_free()
	await process_frame
	print("ZOMBIE_PEER_RESULT=","PASS" if completed and not failed else "FAIL")
	quit(0 if completed and not failed else 1)
