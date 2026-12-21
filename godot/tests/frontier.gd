extends SceneTree
## Two real main scenes, independent worlds and identities, one external authority.
## Requires the isolated v37 survival checkpoint in the validation report.
var a
var b
var viewport: SubViewport
var failed := false
var folder: String
var address: String
var cert: String

func _initialize() -> void: call_deferred("run")

func check(ok: bool, label: String) -> bool:
	if ok: print("PASS: ",label)
	else:
		failed = true
		push_error(label)
	return ok

func create_client(parent: Viewport, identity: String):
	var scene = load("res://scenes/main.tscn").instantiate()
	parent.add_child(scene)
	scene.set_process(false)
	scene.set_process_input(false)
	scene.set_process_unhandled_input(false)
	scene._auto_activate_controls = false
	scene.hud.menu.loading_settings = true
	scene._focus_gained()
	scene.bridge.set_identity_path(folder.path_join(identity+".uuid"))
	return scene

func step(delta := 0.0) -> void:
	a._process(delta)
	b._process(delta)
	await create_timer(0.034).timeout

func settle(until: Callable, frames := 240, delta := 0.0) -> bool:
	for i in frames:
		await step(delta)
		if until.call(): return true
	print("timeout ",a.state.status," / ",b.state.status)
	for sc in [a,b]:
		print(sc.state.body_position," ",sc.yaw," ",sc.pitch," ",sc.state.frontier)
		print(sc.frontier.description.text," ",sc.frontier.feedback.text, " ",sc.frontier.tracking.text)
	return false

func key(sc, code: Key) -> void:
	var e := InputEventKey.new()
	e.pressed = true
	e.keycode = code
	sc._input(e)

func activate(sc) -> void:
	sc._focus_gained()
	var mouse := InputEventMouseButton.new()
	mouse.button_index = MOUSE_BUTTON_LEFT
	mouse.pressed = true
	sc._unhandled_input(mouse)
	check(sc.captured and not sc._owns_pointer and Input.mouse_mode == Input.MOUSE_MODE_VISIBLE, "virtual click begins control")

func button(sc, label: String) -> Button:
	for control in sc.frontier.buttons.get_children() + sc.frontier.pages.get_children():
		if control.text == label: return control
	return null

func press(sc, label: String) -> bool:
	var item := button(sc,label)
	if not check(item != null and item.is_visible_in_tree(),"visible button "+label): return false
	var click := InputEventMouseButton.new()
	click.position = item.get_global_rect().get_center()
	click.button_index = MOUSE_BUTTON_LEFT
	for down in [true,false]:
		click.pressed = down
		sc.get_viewport().push_input(click,true)
	check(not sc.captured and not sc._owns_pointer,"GUI click stayed in panel")
	return true

func photo(source: Viewport, label: String) -> void:
	if DisplayServer.get_name() == "headless": return
	for i in 4: await process_frame
	await RenderingServer.frame_post_draw
	check(source.get_texture().get_image().save_png(folder.path_join(label+".png"))==OK,"capture "+label)

func scenario() -> void:
	a._connect_game(address,"R7Driver",cert)
	if not check(await settle(func(): return a.state.ready),"driver ready"): return
	b._connect_game(address,"R7Visitor",cert)
	if not check(await settle(func(): return b.state.ready and a.state.loaded_sections == 392 and b.state.loaded_sections == 392),"two independent worlds ready"): return
	print("spawn ",a.state.body_position," ",b.state.body_position," ",a.state.frontier," ",b.state.frontier)
	check(a.frontier.vehicles.size()==1 and b.frontier.residents.size()==1,"vehicle and patrol instantiated")
	check(not a.captured and not b.captured,"no automatic pointer lock")
	activate(a)
	activate(b)
	a.yaw=0.0
	a.pitch=-0.4
	b.yaw=0.0
	b.pitch=0.0
	for i in 5: await step(1.0/30.0)
	check(a.hud.interaction_hint.target.text == "车辆" and b.hud.interaction_hint.target.text == "居民","aim hints identify both targets")
	key(a,KEY_V)
	key(b,KEY_V)
	await process_frame
	await process_frame
	if not check(not a.captured and not b.captured and a.frontier.panel.visible and b.frontier.panel.visible,"V opens panels and releases control"): return
	print("targets ",a.frontier.description.text," ",b.frontier.description.text)
	var old: int = a.frontier.version
	if not press(a,"检查车辆") or not press(b,"与居民交谈"): return
	check(not a.bridge.frontier_press(old,0),"retired button cannot submit twice")
	if not check(await settle(func(): return button(a,"上车")!=null and button(b,"接受委托")!=null),"independent inspect and dialogue receipts"): return
	print("panels ",a.frontier.description.text," | ",b.frontier.description.text)
	await photo(root,"vehicle")
	await photo(viewport,"resident")
	for sc in [a,b]:
		check(sc.get_viewport().get_visible_rect().encloses(sc.frontier.panel.get_global_rect()),"panel within viewport")
	var original: int = b.state.inventory_revision
	if not press(b,"木板 × 3 换 绷带 × 1"): return
	if not check(await settle(func(): return b.frontier.feedback.text.contains("居民 #2  拒绝")),"unfunded trade rejected"): return
	check(b.state.inventory_revision == original,"rejected trade preserved inventory")
	if not press(b,"接受委托"): return
	if not check(await settle(func(): return button(b,"交付物资")!=null and b.frontier.tracking.text.contains("共 1 项")),"claim enters live tracking"): return
	if not press(b,"刷新首页"): return
	if not check(await settle(func(): return b.frontier.feedback.text.contains("追踪 #1")),"page receipt independent of claim"): return
	print("claim ",b.frontier.feedback.text," ",b.frontier.tracking.text)
	check(not a.frontier.tracking.text.contains("共 1 项"),"private claim never shown to driver")
	await photo(viewport,"claimed")
	if not press(b,"交付物资"): return
	if not check(await settle(func(): return b.frontier.feedback.text.contains("居民 #4  成功") and b.frontier.tracking.text.contains("共 0 项")),"delivery settles claim"): return
	check(b.state.inventory_revision == original+1 and b.frontier.tracking.text.contains("河谷声望 1"),"one inventory commit and reputation update")
	b._focus_lost()
	check(not b.frontier.panel.visible and not b.captured,"blur closes panel")
	b._focus_gained()
	check(not b.captured,"focus regain stays free")
	if not press(a,"上车"): return
	var wait_state: Dictionary = a.bridge.snapshot()
	check(wait_state.frontier.seat_pending,"board waiting before poll")
	var during: Dictionary = a.bridge.advance(0.1,{"forward":1.0,"attack":true,"pickup":true})
	check(during.pending <= wait_state.pending,"no motion enqueued during seat transfer")
	if not check(await settle(func(): return a.state.frontier.get("driving",false) and b.frontier.vehicles[1].driver_id()==a.state.player_id),"authoritative seat and remote driver"): return
	check(not b.entities.has(a.state.player_id),"remote driver not duplicated as walker")
	check(a.state.position.is_equal_approx(a.state.body_position),"board corrects camera without interpolation")
	print("boarded ",a.frontier.feedback.text)
	key(a,KEY_ESCAPE)
	activate(a)
	var start: Vector3 = a.state.body_position
	var ack: int = a.state.frontier.ack
	await step()
	check(a.hud.interaction_hint.target.text == "驾驶中","driving hint replaces underlying block")
	await photo(root,"driving")
	Input.action_press("forward")
	for i in 14: await step(1.0/30.0)
	Input.action_release("forward")
	for i in 36: await step(1.0/30.0)
	print("drive ",start," -> ",a.state.body_position," ack ",ack," -> ",a.state.frontier.ack)
	check(a.state.body_position.distance_to(start)>0.2 and a.state.frontier.ack>ack,"drive and acknowledge")
	check(await settle(func(): return a.state.pending==0 and a.frontier.vehicles[1].position.distance_to(b.frontier.vehicles[1].position)<0.01),"driver and observer converge")
	key(a,KEY_V)
	await process_frame
	await process_frame
	if not press(a,"下车"): return
	check(a.bridge.snapshot().frontier.seat_pending,"leave pending")
	if not check(await settle(func(): return not a.state.frontier.driving and b.entities.has(a.state.player_id)),"dismount restores walker"): return
	check(a.state.position.is_equal_approx(a.state.body_position),"leave corrects camera")
	var version: int = a.frontier.version
	var generation: int = a.state.generation
	var items: Array = a.state.items
	a._leave_game(false)
	check(await settle(func(): return not a.state.shutdown_pending and not a.state.ready and a.pending_action.is_empty()),"driver transport drained")
	check(a.frontier.vehicles.is_empty() and a.frontier.residents.is_empty() and a.state.items.is_empty() and not a.frontier.panel.visible,"scene and ground caches released")
	a._connect_game(address,"R7Again",cert)
	if not check(await settle(func(): return a.state.ready and a.state.generation!=generation),"same identity new generation"): return
	activate(a)
	key(a,KEY_V)
	check(not is_same(items,a.state.items) and not a.bridge.frontier_press(version,0) and a.frontier.feedback.text.is_empty(),"reconnect retires old buttons, results and arrays")

func run() -> void:
	address=OS.get_environment("EXA_TEST_ADDRESS")
	cert=OS.get_environment("EXA_CERT_PATH")
	folder=cert.get_base_dir()
	if address.is_empty() or cert.is_empty() or not FileAccess.file_exists(folder.path_join("b.uuid")):
		push_error("Requires isolated authority and two test identities")
		quit(1)
		return
	viewport=SubViewport.new()
	viewport.size=Vector2i(960,600)
	viewport.own_world_3d=true
	viewport.render_target_update_mode=SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	a=create_client(root,"a")
	b=create_client(viewport,"b")
	await scenario()
	a._leave_game(false)
	b._leave_game(false)
	check(await settle(func(): return not a.state.shutdown_pending and not b.state.shutdown_pending and not a.state.connected and not b.state.connected),"both network tasks released")
	a.queue_free()
	viewport.queue_free()
	await process_frame
	print("R7_FRONTIER_RESULT=", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)
