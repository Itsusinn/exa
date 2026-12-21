extends Node3D

const HudScript = preload("res://src/hud.gd")
const IndustryView = preload("res://src/industry_view.gd")
const DistillationView = preload("res://src/distillation_view.gd")
const MaterialShader = preload("res://materials/voxel.gdshader")
const WaterShader = preload("res://materials/water.gdshader")
const WorldLighting = preload("res://src/world_lighting.gd")
const DistantView = preload("res://src/distant_view.gd")
const VegetationView = preload("res://src/vegetation_view.gd")
const ActorVisual = preload("res://src/actor_visual.gd")
const ItemVisual = preload("res://src/item_visual.gd")
const FirstPersonView = preload("res://src/first_person_view.gd")
const ActionEffects = preload("res://src/action_effects.gd")
var v6_enabled := preload("res://src/app_config.gd").environment("V6") != "0"
var v11_enabled := v6_enabled and preload("res://src/app_config.gd").environment("V11") != "0"
var v7_enabled := preload("res://src/app_config.gd").environment("V7") != "0"
var v9_enabled := v7_enabled and preload("res://src/app_config.gd").environment("V9") != "0"
const Atmosphere = preload("res://src/atmosphere.gd")
var atmosphere: Atmosphere
var weather_driver := preload("res://src/weather_driver.gd").new()
var weather_views: Array[Node] = []
var weather_frame: Dictionary = {}
enum GiPhase { WAITING_FOR_TERRAIN, RESIDENT, FILLING }
var _gi_phase := GiPhase.WAITING_FOR_TERRAIN
var _gi_pending: bool:
	get: return _gi_phase == GiPhase.WAITING_FOR_TERRAIN
	set(value): _gi_phase = GiPhase.WAITING_FOR_TERRAIN if value else GiPhase.RESIDENT
var _gi_position := Vector3.INF
var _gi_fill: Array[OmniLight3D] = []
var _gi_frame := 0
var first_person: Node3D
var action_effects: Node3D
var vegetation := VegetationView.new()
var bridge: GameBridge
var frontier := preload("res://src/frontier_view.gd").new()
var camera: Camera3D
var hud: CanvasLayer
var environment: Environment
var sun: DirectionalLight3D
var terrain_root: Node3D
var terrain_nodes: Dictionary = {}
var terrain_pending: Dictionary = {}
var terrain_uploaded: Dictionary = {}
var distant: Node3D
var near_stats := {}
var near_timings: Array[Vector3i] = []
var terrain_updates_last_frame := 0
var terrain_total_updates_last_frame := 0
var terrain_upload_usec_last_frame := 0
var terrain_dirty_usec_last_frame := 0
var terrain_select_usec_last_frame := 0
var terrain_geometry_usec_last_frame := 0
var terrain_mesh_usec_last_frame := 0
var terrain_nodes_usec_last_frame := 0
var terrain_distant_sync_usec_last_frame := 0
var terrain_distant_upload_usec_last_frame := 0
var terrain_equipment_usec_last_frame := 0
const TERRAIN_BUDGET_USEC := 2000
const TERRAIN_UPDATES_PER_FRAME := 2
var entities: Dictionary = {}
var item_nodes: Dictionary = {}
var ground_batches: Dictionary = {}
var remains_nodes: Dictionary = {}
var last_remains: Array = []
# Immutable bridge arrays keep their identity until the corresponding data changes.
var last_actors: Array = []
var last_items: Array = []
var last_batches: Array = []
var actor_meshes: Array[ArrayMesh] = []
var item_mesh: ArrayMesh
var material: ShaderMaterial
var water_material := ShaderMaterial.new()
var state: Dictionary = {}
var revision := Vector2i(-1, -1)
var yaw := 0.0
var pitch := -0.10
var attack := false
var pickup := false
enum Pointer { FREE, VIRTUAL, CAPTURED }
var _pointer := Pointer.FREE
var captured: bool:
	get: return _pointer != Pointer.FREE
	set(value):
		# Scripted controls never acquire the user's desktop pointer.
		if not value: _release_mouse()
		elif _pointer == Pointer.FREE: _pointer = Pointer.VIRTUAL
var _owns_pointer: bool:
	get: return _pointer == Pointer.CAPTURED
# Scripted runs exercise world controls without taking the desktop pointer.
var _scripted_input := OS.get_cmdline_args().has("--script") or OS.get_cmdline_args().has("-s")
var _auto_activate_controls := false
var focused := true
var capture_path := ""
var capture_frames := 64
var ready_frames := 0
enum Capture { DISABLED, WAIT_MENU, WAIT_WORLD, CAPTURING, FINISHED }
var _capture_phase := Capture.DISABLED
var started := Time.get_ticks_msec()
var options: Dictionary = {}
enum Flow { HOME, ENTERING, WORLD, RETURNING, QUITTING }
var flow := Flow.HOME
var _menu_drawn := DisplayServer.get_name() == "headless"
var _entry_after_draw: Callable
var entering_game: bool:
	get: return flow == Flow.ENTERING
var pending_action: String:
	get:
		match flow:
			Flow.RETURNING: return "home"
			Flow.QUITTING: return "quit"
		return ""
var exit_code := 0
var hotbar_cursor := 0
var industry: Node3D
var distillation: CanvasLayer

func _ready() -> void:
	bridge = GameBridge.new()
	bridge.name = "GameBridge"
	add_child(bridge)
	add_child(frontier)
	frontier.setup(bridge)
	_setup_input()
	_setup_world()
	hud = HudScript.new()
	add_child(hud)
	hud.craft_page.bridge = bridge
	hud.craft_page.accepts_input = func() -> bool:
		return focused and flow == Flow.WORLD and state.get("ready", false) and state.get("connected", false) \
			and not state.get("dead", false) and not hud.menu.visible and not hud.equipment_open \
			and hud.overlay in [HudScript.Overlay.INVENTORY, HudScript.Overlay.CRAFT] and not captured
	industry = IndustryView.new()
	industry.name = "Industry"
	add_child(industry)
	industry.close_requested.connect(_close_equipment)
	distillation = DistillationView.new()
	distillation.name = "Distillation"
	add_child(distillation)
	distillation.close_requested.connect(_close_distillation)
	for panel in [industry.panel, industry.build_panel, distillation.panel]:
		hud.feedback.watch_panel(panel)
	hud.successor_requested.connect(func():
		hud.successor_error = "" if bridge.new_character() else "请求未发送，请重试。")
	hud.connect_requested.connect(_connect_game)
	hud.demo_requested.connect(_demo)
	hud.disconnect_requested.connect(_disconnect_game)
	hud.chat_requested.connect(func(text: String): bridge.send_chat(text))
	hud.container_transfer_requested.connect(func(request: Dictionary): bridge.transfer_container(request))
	hud.inventory_move_requested.connect(func(r: int, f: int, t: int, q: int): bridge.move_inventory(r,f,t,q))
	hud.inventory_quick_move_requested.connect(func(r: int, s: int): bridge.quick_move_inventory(r,s))
	hud.container_close_requested.connect(_close_inventory)
	hud.body_page.treatment.connect(func(part: int, slot: int, action_id: int):
		if focused and hud.body_page.is_visible_in_tree() and not hud.menu.visible:
			bridge.bandage(part,slot,action_id)
	)
	hud.panel.use_requested.connect(func(slot: int, item_id: String):
		if focused and hud.panel.is_visible_in_tree() and not hud.menu.visible:
			bridge.use_stack(slot, item_id)
	)
	hud.fov_changed.connect(func(value: float): camera.fov = value)
	hud.lighting_changed.connect(_set_gi)
	hud.singleplayer_requested.connect(_singleplayer)
	hud.resume_requested.connect(_resume_game)
	hud.home_requested.connect(func(): _leave_game(false))
	hud.quit_requested.connect(func(): _leave_game(true))
	camera.fov = hud.fov_slider.value
	environment.sdfgi_enabled = hud.gi_toggle.button_pressed
	if v7_enabled:
		for component in [preload("res://src/sky_cycle.gd"), preload("res://src/weather_surface.gd"), preload("res://src/world_audio.gd")]:
			var view: Node = component.new()
			add_child(view)
			view.setup(self)
			weather_views.append(view)
		if v9_enabled:
			atmosphere = Atmosphere.new()
			add_child(atmosphere)
			atmosphere.setup(self,weather_views[0])
			weather_views.append(atmosphere)
	hud.menu.quality_changed.connect(_apply_graphics_quality)
	_apply_graphics_quality(hud.menu.shadows.selected, hud.menu.particles.selected)
	get_tree().auto_accept_quit = false
	options = _parse_options(OS.get_cmdline_user_args())
	if options.has("server"): hud.address.text = options.server
	if options.has("name"): hud.player_name.text = options.name
	if options.has("cert"): hud.certificate.text = options.cert
	if options.has("fov"): hud.fov_slider.value = clampf(float(options.fov),55,100)
	if options.has("yaw"): yaw = deg_to_rad(float(options.yaw))
	if options.has("capture"): capture_path = options.capture
	if not capture_path.is_empty():
		var needs_world := options.has("demo") or options.has("connect") or options.has("singleplayer")
		_capture_phase = Capture.WAIT_WORLD if needs_world else Capture.WAIT_MENU
		_scripted_input = true
	_auto_activate_controls = _scripted_input
	if options.has("capture-frames"): capture_frames = clampi(int(options["capture-frames"]),1,4096)
	if options.get("lighting", "gi") == "direct": hud.gi_toggle.button_pressed = false
	if not _menu_drawn: _observe_menu_draw()
	if options.has("demo"): _demo()
	if options.has("singleplayer"): _singleplayer(options.has("survival"))
	if options.has("connect"): _connect_game(hud.address.text,hud.player_name.text,hud.certificate.text)
	state = bridge.snapshot()
	hud.update_state(state, captured)
	get_window().focus_exited.connect(_focus_lost)
	get_window().focus_entered.connect(_focus_gained)
	focused = get_window().has_focus()
	hud.feedback.set_focused(focused)

func _apply_graphics_quality(shadow: int, particles: int) -> void:
	const Quality = preload("res://src/quality.gd")
	Quality.apply_shadow(sun, shadow)
	if atmosphere: atmosphere.set_quality(shadow)
	for view in weather_views:
		if view.has_method("set_particle_density"):
			view.set_particle_density(Quality.DENSITIES[particles])

# Suspend before rendering the first frame at an incomplete destination.
# Otherwise the camera jump voxelizes the empty cascades, and we pay again
# to rebuild them after streaming. The menu always holds the user's choice.
func _sync_static_gi() -> void:
	var feet: Vector3 = state.body_position
	if feet.distance_squared_to(_gi_position) >= 16.0 * 16.0:
		_stop_gi_fill()
		_gi_phase = GiPhase.WAITING_FOR_TERRAIN
	_gi_position = feet
	if not _gi_pending: return
	if not _gi_destination_ready(feet):
		if environment.sdfgi_enabled: environment.sdfgi_enabled = false
		return
	_gi_phase = GiPhase.RESIDENT
	# A vertical jump within resident columns needs no extra toggle.
	if not environment.sdfgi_enabled and hud.gi_toggle.button_pressed:
		_resume_static_gi()

func _gi_destination_ready(feet: Vector3) -> bool:
	if not terrain_pending.is_empty() or terrain_nodes.is_empty(): return false
	if not state.demo:
		if state.loaded_sections != 392 or terrain_uploaded.size() != 392: return false
		# A new position can arrive ahead of the unload messages. Verify
		# the 49 complete columns actually surround this destination.
		var center := Vector2i(floori(feet.x/16.0),floori(feet.z/16.0))
		for z in range(center.y-3,center.y+4):
			for x in range(center.x-3,center.x+4):
				if distant.near_counts.get(Vector2i(x,z),0) != 8: return false
	return true

func _resume_static_gi() -> void:
	_set_gi(true)

func _reset_static_gi() -> void:
	_stop_gi_fill()
	_gi_phase = GiPhase.WAITING_FOR_TERRAIN
	_gi_position = Vector3.INF
	if not state.get("ready",false):
		environment.sdfgi_enabled = hud.gi_toggle.button_pressed

func _set_gi(enabled: bool) -> void:
	environment.sdfgi_enabled = enabled and not (_gi_pending and state.get("ready",false))
	_stop_gi_fill()
	if not enabled or not state.get("ready",false) or _gi_pending: return
	# Empty probes initially replace sky diffuse with black. Approximate
	# diffuse sky and weaker ground bounce locally while they accumulate.
	# No specular, shadow maps or feedback into SDFGI itself.
	if _gi_fill.is_empty():
		for tint in [Color("c1d9ff"), Color("ede1ce")]:
			var light := OmniLight3D.new()
			light.light_bake_mode = Light3D.BAKE_DISABLED
			light.light_specular = 0.0
			light.light_color = tint
			light.omni_range = 64.0
			light.omni_attenuation = 0.0
			add_child(light)
			_gi_fill.append(light)
	_gi_phase = GiPhase.FILLING
	_gi_frame = 0
	for light in _gi_fill: light.show()
	_step_gi_fill()
	RenderingServer.frame_post_draw.connect(_step_gi_fill)

func _step_gi_fill() -> void:
	if _gi_frame >= 36:
		_stop_gi_fill()
		return
	# Accumulation advances by rendered frames even at low frame rates.
	var weight := sun.light_energy * pow(1.0 - _gi_frame / 36.0, 2)
	if atmosphere:
		weight *= atmosphere.fill_scale()
		atmosphere.set_fill(weight)
	_gi_fill[0].position = camera.position + Vector3.UP * 20.0
	_gi_fill[1].position = camera.position - Vector3.UP * 8.0
	_gi_fill[0].light_energy = 0.79 * weight
	_gi_fill[1].light_energy = 0.11 * weight
	_gi_frame += 1

func _stop_gi_fill() -> void:
	if _gi_phase == GiPhase.FILLING: _gi_phase = GiPhase.RESIDENT
	if atmosphere: atmosphere.set_fill(0.0)
	if RenderingServer.frame_post_draw.is_connected(_step_gi_fill):
		RenderingServer.frame_post_draw.disconnect(_step_gi_fill)
	for light in _gi_fill: light.hide()

func _parse_options(args: PackedStringArray) -> Dictionary:
	var result := {}
	var i := 0
	while i < args.size():
		var key := args[i].trim_prefix("--")
		if key in ["demo", "connect", "singleplayer", "survival"]:
			result[key] = true
		elif key in ["server", "name", "cert", "fov", "yaw", "capture", "capture-frames", "lighting"]:
			i += 1
			if i < args.size(): result[key] = args[i]
		i += 1
	return result

func _setup_input() -> void:
	var mappings := {"forward": [KEY_W, KEY_UP], "back": [KEY_S, KEY_DOWN],
		"left": [KEY_A, KEY_LEFT], "right": [KEY_D, KEY_RIGHT], "jump": [KEY_SPACE],
		"descend": [KEY_SHIFT], "sprint": [KEY_CTRL], "interact": [KEY_E], "rotate_equipment": [KEY_R]}
	for action in mappings:
		if not InputMap.has_action(action): InputMap.add_action(action)
		for key in mappings[action]:
			var event := InputEventKey.new()
			if action in ["interact", "rotate_equipment"]: event.keycode = key
			else: event.physical_keycode = key
			InputMap.action_add_event(action,event)
	for i in range(9):
		var action := "hotbar_%d" % i
		if not InputMap.has_action(action): InputMap.add_action(action)
		var key := InputEventKey.new()
		key.keycode = KEY_1 + i
		InputMap.action_add_event(action,key)

func _setup_world() -> void:
	material = ShaderMaterial.new()
	material.shader = MaterialShader
	material.set_shader_parameter("granular_normal",load("res://materials/granular_normal.tres"))
	var surfaces := {"wood":"weathered_brown_planks", "stone":"stone_brick_wall_001", "grass":"leafy_grass", "bark":"bark_brown_02"}
	var maps := {"color":"diff", "normal":"nor_gl", "rough":"rough"}
	for surface in surfaces:
		for map in maps:
			material.set_shader_parameter("%s_%s" % [surface,map],load("res://materials/textures/%s_%s_1k.jpg" % [surfaces[surface],maps[map]]))
	set_water_enabled(preload("res://src/app_config.gd").environment("WATER") != "0")
	terrain_root = Node3D.new()
	terrain_root.name = "TerrainChunks"
	add_child(terrain_root)
	camera = Camera3D.new()
	camera.name = "FirstPersonCamera"
	camera.near = 0.05
	camera.far = 150
	camera.fov = 72
	camera.position = Vector3(28.5,8.58,32.5)
	camera.current = true
	add_child(camera)
	if v6_enabled:
		first_person = FirstPersonView.new(v11_enabled)
		camera.add_child(first_person)
		action_effects = ActionEffects.new(v11_enabled)
		add_child(action_effects)
	vegetation.camera = camera
	add_child(vegetation)
	set_v4_enabled(preload("res://src/app_config.gd").environment("V4") != "0")
	set_vegetation_enabled(preload("res://src/app_config.gd").environment("VEGETATION") != "0")
	sun = DirectionalLight3D.new()
	sun.name = "Sun"
	add_child(sun)
	environment = Environment.new()
	environment.sdfgi_enabled = true
	WorldLighting.apply(environment,sun)
	var world := WorldEnvironment.new()
	world.environment = environment
	add_child(world)
	distant = DistantView.new()
	distant.configure(self)
	add_child(distant)
	actor_meshes.append(_mesh(bridge.actor_geometry(0)))
	actor_meshes.append(_mesh(bridge.actor_geometry(1)))
	item_mesh = _mesh(bridge.item_geometry())

# Shared by resident sections and handoff meshes. Switch at a fixed camera
# without refreshing any geometry or modifying the opaque terrain material.
func set_water_enabled(enabled: bool) -> void:
	water_material.shader = WaterShader if enabled else material.shader
	if not enabled:
		for parameter in material.shader.get_shader_uniform_list():
			var value = material.get_shader_parameter(parameter.name)
			if value != null:
				water_material.set_shader_parameter(parameter.name,value)

func set_v4_enabled(enabled: bool) -> void:
	material.set_shader_parameter("v4_enabled",enabled)
	vegetation.set_v4_enabled(enabled)

func set_vegetation_enabled(enabled: bool) -> void:
	vegetation.set_enabled(enabled)
	for surface in [material, water_material]:
		if surface.shader != MaterialShader: continue
		for parameter in MaterialShader.get_shader_uniform_list():
			if parameter.name == &"vegetation_enabled":
				surface.set_shader_parameter(parameter.name,enabled)
				break

func _mesh(data: Dictionary) -> ArrayMesh:
	var result := ArrayMesh.new()
	if data.is_empty(): return result
	_append_surface(result,data,material)
	if data.has("water"):
		_append_surface(result,data.water,water_material)
	return result

func _append_surface(result: ArrayMesh, data: Dictionary, surface: ShaderMaterial) -> void:
	if data.vertices.is_empty(): return
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = data.vertices
	if data.has("indices"): arrays[Mesh.ARRAY_INDEX] = data.indices
	arrays[Mesh.ARRAY_NORMAL] = data.normals
	arrays[Mesh.ARRAY_COLOR] = data.colors
	arrays[Mesh.ARRAY_TEX_UV] = data.uv
	arrays[Mesh.ARRAY_TEX_UV2] = data.uv2
	result.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	result.surface_set_material(result.get_surface_count()-1, surface)

func _observe_menu_draw() -> void:
	# The window first samples the menu texture. Its UPDATE_WHEN_VISIBLE
	# SubViewport only draws on the next render pass. Either cold draw can
	# block polling long enough for the authority to disconnect a slow peer.
	await RenderingServer.frame_post_draw
	await RenderingServer.frame_post_draw
	_menu_drawn = true
	if is_inside_tree() and entering_game and _entry_after_draw.is_valid():
		_entry_after_draw.call()
	_entry_after_draw = Callable()

func _demo() -> void:
	_entry_after_draw = Callable()
	_release_mouse()
	bridge.start_demo()
	flow = Flow.WORLD
	hud.inventory_open = false
	hud.menu.hide()
	hud.menu.in_game = true
	yaw = deg_to_rad(float(options.get("yaw",0)))
	pitch = -0.10

func _begin_entry(start: Callable, title: String) -> void:
	_release_mouse()
	if _menu_drawn: start.call()
	else: _entry_after_draw = start
	hud.inventory_open = false
	flow = Flow.ENTERING
	hud.menu.in_game = false
	hud.menu.show_busy(title)

func _connect_game(address: String, player_name: String, certificate: String) -> void:
	_begin_entry(bridge.connect_game.bind(address,player_name,certificate), "正在连接服务器…")

func _singleplayer(survival := false) -> void:
	var save_path := preload("res://src/app_config.gd").environment("SAVE_PATH")
	if save_path.is_empty():
		save_path = "save/survival/world3d.bin" if survival else "save/world3d.bin"
	_begin_entry(bridge.start_singleplayer_mode.bind(save_path,hud.player_name.text,survival), "正在进入世界…")

func _resume_game() -> void:
	if not state.get("ready", false): return
	hud.menu.hide()
	hud.inventory_open = false
	var owner := get_viewport().gui_get_focus_owner()
	if owner: owner.release_focus()
	_release_mouse()
	_sync_mouse_capture()

func _leave_game(quit_game: bool) -> void:
	if flow in [Flow.RETURNING, Flow.QUITTING]: return
	# A failed save stays visible. A subsequent explicit quit may still close the app.
	if quit_game and state.get("local_error", false) and not state.get("local_running", false) and not state.get("shutdown_pending", false):
		get_tree().quit(exit_code)
		return
	flow = Flow.QUITTING if quit_game else Flow.RETURNING
	_disconnect_game()
	hud.menu.show_busy("正在退出…", false)

func _notification(what: int) -> void:
	if what == NOTIFICATION_WM_CLOSE_REQUEST and is_instance_valid(hud): _leave_game(true)

func _disconnect_game() -> void:
	frontier.clear()
	_entry_after_draw = Callable()
	hud.reset_feedback()
	_stop_gi_fill()
	_reset_weather()
	vegetation.clear()
	_close_distillation()
	_close_equipment()
	_close_container()
	_release_mouse()
	bridge.disconnect_game()
	hud.inventory_open = false

func _release_mouse() -> void:
	_reset_feedback()
	if is_instance_valid(hud): hud.clear_utility_preview()
	attack = false
	pickup = false
	if _owns_pointer:
		Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
	_pointer = Pointer.FREE
	for action in ["forward","back","left","right","jump","descend","sprint"]: Input.action_release(action)
	if is_instance_valid(bridge): bridge.clear_actions()

func _focus_lost() -> void:
	focused = false
	frontier.close()
	if hud.overlay == HudScript.Overlay.CRAFT: _close_inventory()
	hud.feedback.set_focused(false)
	_close_distillation()
	if is_instance_valid(bridge): bridge.cancel_pipe_route()
	_close_equipment()
	_close_container()
	_release_mouse()

func _focus_gained() -> void:
	focused = true
	hud.feedback.set_focused(true)
	_sync_mouse_capture()

func _sync_mouse_capture(clicked := false) -> void:
	var owner := get_viewport().gui_get_focus_owner()
	var ui_focused := owner != null and owner.is_visible_in_tree()
	var should_capture: bool = (focused and flow == Flow.WORLD and state.get("ready",false)
		and not state.get("dead",false) and not hud.menu.visible and hud.overlay == HudScript.Overlay.NONE
		and not industry.opened and not industry.build_opened and not distillation.opened and not ui_focused
		and not frontier.panel.visible and not state.get("frontier",{}).get("seat_pending",false))
	if should_capture and not captured and (clicked or _auto_activate_controls):
		_pointer = Pointer.VIRTUAL
		if clicked and not _scripted_input and DisplayServer.get_name() != "headless":
			Input.mouse_mode = Input.MOUSE_MODE_CAPTURED
			_pointer = Pointer.CAPTURED
	elif not should_capture and captured:
		_release_mouse()

func _close_container() -> void:
	if hud.container_wanted or hud.container_open: bridge.close_container()
	hud.container_wanted = false
	hud.container_open = false
	hud.container_panel.hide()
	hud.container_panel.clear_selection()

func _close_inventory() -> void:
	_close_container()
	hud.inventory_open = false
	hud.close_communications()
	_release_mouse()
	var owner := get_viewport().gui_get_focus_owner()
	if owner: owner.release_focus()
	_sync_mouse_capture()

func _select_hotbar(slot: int) -> void:
	_close_equipment()
	bridge.cancel_pipe_route()
	hotbar_cursor = posmod(slot,9)
	bridge.select_hotbar(hotbar_cursor)

func _open_container() -> void:
	bridge.cancel_pipe_route()
	var device := bridge.equipment_target(yaw,pitch)
	if not device.is_empty():
		industry.show_device(device)
		_release_mouse()
		return
	var target := bridge.container_target(yaw,pitch)
	if target.is_empty(): return
	hud.request_chest(target.position, Time.get_ticks_msec())
	bridge.open_container(target.position)
	_release_mouse()

func _close_equipment() -> void:
	if not is_instance_valid(industry): return
	industry.close()
	var owner := get_viewport().gui_get_focus_owner()
	if owner: owner.release_focus()
	_sync_mouse_capture()

func _close_distillation() -> void:
	if not is_instance_valid(distillation): return
	distillation.close()
	var owner := get_viewport().gui_get_focus_owner()
	if owner: owner.release_focus()
	_sync_mouse_capture()

# Tab already switches between inventory and world/design. Cycle the visible
# panel without passing that shortcut on to the world or any hidden controls.
func _cycle_panel(panel: Control, backwards: bool) -> void:
	var owner := get_viewport().gui_get_focus_owner()
	if owner == null or not panel.is_ancestor_of(owner): owner = panel
	var next := owner.find_prev_valid_focus() if backwards else owner.find_next_valid_focus()
	if next and panel.is_ancestor_of(next): next.grab_focus()

func _input(event: InputEvent) -> void:
	if state.get("dead",false): return
	if event is InputEventKey and event.pressed and not event.echo:
		if frontier.panel.visible:
			if event.keycode in [KEY_ESCAPE, KEY_V]:
				frontier.close()
				get_viewport().set_input_as_handled()
			return
		if event.keycode == KEY_V and captured and focused and state.frontier.get("available",false):
			bridge.cancel_pipe_route()
			_release_mouse()
			frontier.show_panel(yaw,pitch)
			get_viewport().set_input_as_handled()
			return
		if event.keycode == KEY_ESCAPE:
			if distillation.opened:
				_close_distillation()
				get_viewport().set_input_as_handled()
				return
			if industry.route_state.get("active",false):
				bridge.cancel_pipe_route()
				industry.route_state.clear()
				get_viewport().set_input_as_handled()
				return
			if industry.opened or industry.build_opened:
				_close_equipment()
				get_viewport().set_input_as_handled()
				return
			if hud.panel.visible and not hud.panel.selected.is_empty():
				hud.panel.clear_selection()
				get_viewport().set_input_as_handled()
				return
			if hud.container_wanted or hud.container_open or hud.inventory_open:
				_close_inventory()
				get_viewport().set_input_as_handled()
				return
			_release_mouse()
			if flow in [Flow.HOME, Flow.WORLD]:
				if hud.menu.visible:
					if hud.menu.page == "settings": hud.menu.show_page(hud.menu.return_page)
					elif hud.menu.page in ["singleplayer", "multiplayer"]: hud.menu.show_page("home")
					elif hud.menu.page == "pause": _resume_game()
				elif state.get("ready", false):
					hud.inventory_open = false
					hud.menu.in_game = true
					hud.menu.show_page("pause")
			get_viewport().set_input_as_handled()
		elif focused and hud.craft_button.is_visible_in_tree() and event.keycode == KEY_C:
			hud.toggle_craft()
			get_viewport().set_input_as_handled()
		elif focused and hud.craft_page.is_visible_in_tree() and event.keycode == KEY_F6:
			_cycle_panel(hud.inventory_layer, event.shift_pressed)
			get_viewport().set_input_as_handled()
		elif focused and hud.body_button.is_visible_in_tree() and event.keycode == KEY_B:
			hud.toggle_body()
			get_viewport().set_input_as_handled()
		elif focused and hud.body_page.is_visible_in_tree() and hud.body_page.key(event.keycode):
			get_viewport().set_input_as_handled()
		elif event.keycode in [KEY_PAGEUP,KEY_PAGEDOWN]:
			var direction := 1 if event.keycode == KEY_PAGEDOWN else -1
			if industry.opened:
				industry.page_inspection(direction)
			elif distillation.opened:
				var scroll: ScrollContainer = distillation.scroll
				scroll.scroll_vertical += direction * int(scroll.size.y - 40)
			elif hud.craft_page.is_visible_in_tree():
				hud.craft_page.scroll_page(direction)
			elif hud.menu.visible and hud.menu.page == "settings":
				hud.menu.page_settings(direction)
			elif hud.communications.is_visible_in_tree():
				var bar: VScrollBar = hud.journal.get_v_scroll_bar()
				bar.value += direction * maxf(1,bar.page - 32)
			else:
				return
			get_viewport().set_input_as_handled()
		elif event.keycode == KEY_F6 and (industry.build_opened or distillation.opened):
			_cycle_panel(industry.build_panel if industry.build_opened else distillation.panel,event.shift_pressed)
			get_viewport().set_input_as_handled()
		elif industry.opened:
			# Godot needs an initial focus owner before it can traverse the controls.
			if event.keycode == KEY_TAB and get_viewport().gui_get_focus_owner() == null:
				industry.focus_inspection(event.shift_pressed)
				get_viewport().set_input_as_handled()
			return
		elif event.keycode == KEY_J and captured and focused and state.get("ready",false) and not state.get("demo",false):
			if distillation.show_design(self):
				bridge.cancel_pipe_route()
				_close_equipment()
				_close_container()
				_release_mouse()
			get_viewport().set_input_as_handled()
			return
		elif event.keycode == KEY_B and captured and focused and state.get("ready",false) and not hud.menu.visible and not hud.inventory_open:
			if industry.show_build(self):
				bridge.cancel_pipe_route()
				_release_mouse()
			get_viewport().set_input_as_handled()
			return
		elif event.keycode == KEY_P and captured and focused and state.get("ready",false) and not hud.menu.visible and not hud.inventory_open:
			bridge.toggle_pipe_mode()
			industry.route_state = bridge.pipe_route_state(yaw,pitch)
			get_viewport().set_input_as_handled()
			return
		elif event.is_action_pressed("interact") and captured and not hud.menu.visible and not hud.inventory_open:
			_open_container()
			get_viewport().set_input_as_handled()
		elif event.keycode == KEY_TAB and state.get("ready", false) and not hud.menu.visible:
			_close_distillation()
			bridge.cancel_pipe_route()
			_close_equipment()
			_close_container()
			hud.inventory_open = not hud.inventory_open
			if not hud.inventory_open: hud.close_communications()
			_release_mouse()
			var focus_owner := get_viewport().gui_get_focus_owner()
			if focus_owner: focus_owner.release_focus()
			_sync_mouse_capture()
			get_viewport().set_input_as_handled()
		elif hud.panel.is_visible_in_tree() and get_viewport().gui_get_focus_owner() == null and event.keycode in [KEY_UP, KEY_DOWN, KEY_LEFT, KEY_RIGHT]:
			hud.panel.player_slots[state.selected_slot].grab_focus()
			get_viewport().set_input_as_handled()
		elif event.keycode == KEY_SLASH and (captured or (hud.inventory_open and not hud.log_open)) and state.get("ready", false) and not state.get("demo", false):
			bridge.cancel_pipe_route()
			hud.inventory_open = true
			hud.log_open = true
			_release_mouse()
			hud.update_state(state, false)
			hud.chat.text = "/"
			hud.chat.grab_focus()
			hud.chat.caret_column = 1
			get_viewport().set_input_as_handled()
		elif captured and focused and not hud.menu.visible and not hud.inventory_open and not hud.container_open:
			if state.get("life_generation",0) > 0 and event.keycode in [KEY_U, KEY_K, KEY_H, KEY_Z]:
				if event.keycode == KEY_Z:
					bridge.rest(state.rest_id)
				elif event.keycode == KEY_K:
					bridge.claim_provisions()
				elif event.keycode == KEY_H:
					bridge.gather(yaw,pitch)
				else:
					var stack: Dictionary = state.inventory_slots[hotbar_cursor]
					bridge.use_stack(hotbar_cursor,stack.get("item_id",""))
				get_viewport().set_input_as_handled()
				return
			if event.is_action_pressed("rotate_equipment"):
				bridge.rotate_equipment()
				get_viewport().set_input_as_handled()
				return
			for i in range(9):
				if event.is_action_pressed("hotbar_%d" % i):
					_select_hotbar(i)
					get_viewport().set_input_as_handled()

func _reset_feedback() -> void:
	if is_instance_valid(first_person): first_person.reset_view()
	if is_instance_valid(action_effects): action_effects.reset_effects()

func _intent(action: String) -> void:
	if not v6_enabled or not state.get("ready",false) or state.dead or state.demo: return
	first_person.play_action(action)
	if action == "melee": return
	var target: Dictionary = {} if action == "pickup" else bridge.block_target(yaw,pitch)
	if action == "pickup" and not state.ground_batches.is_empty():
		target = {"drops":bridge.pickup_effect_rows(ActionEffects.MAX_DROPS)}
	action_effects.observe(action,state,target,bridge.visual_cell,Time.get_ticks_msec())

func _unhandled_input(event: InputEvent) -> void:
	if not captured and event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		_sync_mouse_capture(true)
		if captured: get_viewport().set_input_as_handled()
		return
	if not captured or not focused or hud.menu.visible: return
	if event is InputEventKey and event.pressed and not event.echo:
		if captured and event.physical_keycode == KEY_F: attack = true
		elif captured and event.physical_keycode == KEY_G: pickup = true
	if event is InputEventMouseMotion and captured:
		# Canvas scaling divides relative motion. Preserve the pre-UI-zoom turn rate.
		var sensitivity: float = 0.0025 * hud.menu.sensitivity.value * get_window().content_scale_factor
		yaw = fposmod(yaw + event.relative.x * sensitivity,TAU)
		pitch = clampf(pitch - event.relative.y * sensitivity,-1.45,1.45)
	if event is InputEventMouseButton and event.pressed:
		if industry.route_state.get("active",false) and event.button_index in [MOUSE_BUTTON_LEFT,MOUSE_BUTTON_RIGHT]:
			if event.button_index == MOUSE_BUTTON_RIGHT: bridge.click_pipe_route(yaw,pitch)
			get_viewport().set_input_as_handled()
			return
		if event.button_index in [MOUSE_BUTTON_LEFT,MOUSE_BUTTON_RIGHT] and state.get("ready",false) and not hud.inventory_open and not hud.container_wanted and not hud.container_open:
			var place: bool = event.button_index == MOUSE_BUTTON_RIGHT
			_intent("place" if place else "mine")
			bridge.edit_block(yaw,pitch,place)
			get_viewport().set_input_as_handled()
		elif captured and event.button_index == MOUSE_BUTTON_WHEEL_UP: _select_hotbar(hotbar_cursor-1)
		elif captured and event.button_index == MOUSE_BUTTON_WHEEL_DOWN: _select_hotbar(hotbar_cursor+1)

func _update_flow(was_ready: bool) -> void:
	match flow:
		Flow.RETURNING, Flow.QUITTING:
			hud.menu.set_feedback(state.status)
			if state.local_running or state.shutdown_pending: return
			var exiting := flow == Flow.QUITTING
			flow = Flow.HOME
			hud.menu.in_game = false
			hud.menu.show_page("home")
			if state.local_error:
				hud.menu.set_feedback(state.status + "\n未自动退出，请检查存档错误。")
			elif exiting: get_tree().quit(exit_code)
		Flow.ENTERING:
			if _entry_after_draw.is_valid(): return
			hud.menu.set_feedback(state.status)
			if state.ready:
				flow = Flow.WORLD
				hud.menu.in_game = true
				hud.menu.hide()
			elif not state.connected and not state.local_running:
				flow = Flow.HOME
				hud.menu.show_page("home")
				hud.menu.set_feedback(state.status)
		Flow.WORLD:
			if was_ready and not state.ready:
				flow = Flow.HOME
				_reset_static_gi()
				vegetation.clear()
				_release_mouse()
				hud.inventory_open = false
				hud.menu.in_game = false
				hud.menu.show_page("home")
				hud.menu.set_feedback(state.status)

func _process(delta: float) -> void:
	_sync_mouse_capture()
	var controls := {"yaw": yaw, "pitch": pitch}
	if captured:
		controls.forward = Input.get_action_strength("forward") - Input.get_action_strength("back")
		controls.strafe = Input.get_action_strength("right") - Input.get_action_strength("left")
		controls.jump = Input.is_action_pressed("jump")
		controls.descend = Input.is_action_pressed("descend")
		controls.sprint = Input.is_action_pressed("sprint")
		controls.attack = attack
		controls.pickup = pickup
		if attack: _intent("melee")
		if pickup: _intent("pickup")
	attack = false
	pickup = false
	var previous := state
	var was_ready: bool = state.get("ready", false)
	var was_dead: bool = state.get("dead", false)
	state = bridge.advance(delta,controls)
	if state.dead and state.ready and (not was_dead or not was_ready):
		_release_mouse()
		_close_container()
		_close_equipment()
		_close_distillation()
		bridge.cancel_pipe_route()
		hud.inventory_open = false
		hud.menu.hide()
	if was_dead and not state.dead and state.ready:
		_release_mouse()
		var owner := get_viewport().gui_get_focus_owner()
		if owner: owner.release_focus()
		yaw = state.spawn_rotation.x
		pitch = state.spawn_rotation.y
		hotbar_cursor = state.selected_slot
	var first_ready: bool = state.ready and (not was_ready or state.generation != previous.generation)
	if not state.ready or hud.chest_should_close(state.container, Time.get_ticks_msec()):
		_close_container()
	if not state.ready: industry.close()
	distillation.update_view(self)
	if captured and state.life_generation > 0:
		state.gather_hint = bridge.gather_hint(yaw,pitch)
		state.frontier_hint = bridge.frontier_hint(yaw,pitch)
	hud.container_target = bridge.container_target(yaw,pitch) if captured else {}
	hud.block_target = bridge.block_target(yaw,pitch) if captured else {}
	hud.equipment_target = bridge.equipment_target(yaw,pitch) if captured else {}
	_update_flow(was_ready)
	_sync_mouse_capture()
	var next_revision := Vector2i(state.generation,state.revision)
	if revision.x != next_revision.x:
		_clear_world()
	if first_ready and not state.demo:
		yaw = state.spawn_rotation.x
		pitch = state.spawn_rotation.y
		hotbar_cursor = state.selected_slot
	if state.ready and revision != next_revision:
		revision = next_revision
		ready_frames = 0
	if state.ready: _rebuild_terrain()
	if state.ready:
		camera.position = state.position + Vector3(0,1.58,0)
		camera.rotation = Vector3(pitch,-yaw,0)
		_sync_static_gi()
		frontier.sync(state,yaw,pitch)
		_update_entities()
		industry.update_view(self)
		hud.supporting_pipe = industry.supports_pipe(hud.equipment_target)
		vegetation.sync_equipment(state.equipment_geometry_revision,industry.records,terrain_nodes)
		hud.equipment_placement = industry.placement
		hud.pipe_route = industry.route_state
		ready_frames += 1
	elif flow == Flow.HOME and hud.menu.visible and hud.menu.page == "home":
		ready_frames += 1
	if v6_enabled:
		_present_feedback(previous,delta)
	hud.equipment_open = industry.opened or industry.build_opened or distillation.opened or frontier.panel.visible
	hud.update_utility_preview(state, captured and focused, bridge.utility_preview_hints, yaw, pitch)
	if v7_enabled:
		if state.ready and (state.demo or state.connected):
			present_weather_at(weather_driver.world_seconds(state, delta), delta)
		else:
			_reset_weather()
	hud.distant_coverage_ratio = distant.coverage_ratio
	hud.update_state(state,captured)
	if _capture_phase in [Capture.WAIT_MENU, Capture.WAIT_WORLD]:
		if Time.get_ticks_msec() - started > 120000:
			push_error("Capture timed out waiting for world")
			_capture_phase = Capture.FINISHED
			exit_code = 1
			_leave_game(true)
		elif (state.ready or (_capture_phase == Capture.WAIT_MENU and hud.menu.visible and hud.menu.page == "home")) and ready_frames >= capture_frames and terrain_pending.is_empty():
			_capture_phase = Capture.CAPTURING
			_capture()

func _present_feedback(previous: Dictionary, delta: float) -> void:
	var active: bool = captured and state.ready and not state.dead
	if state.ready and previous.get("ready",false):
		if state.generation != previous.generation or state.life_generation != previous.life_generation or state.player_id != previous.player_id or state.body_position.distance_to(previous.body_position) > 2.0:
			_reset_feedback()
		elif active and not previous.dead and state.hp < previous.hp:
			action_effects.hurt(camera.transform)
	first_person.present(state,active,delta)
	action_effects.step(delta)
	action_effects.confirm(state,bridge.visual_cell,Time.get_ticks_msec())

## Graphics tests can pause main processing and replay a fixed world instant.
func present_weather_at(seconds: float, delta: float) -> Dictionary:
	if not v7_enabled or not state.get("ready", false):
		return {}
	weather_frame = weather_driver.frame(bridge, state, camera.position, seconds, delta)
	for view in weather_views:
		view.present(weather_frame, delta)
	return weather_frame

func _reset_weather() -> void:
	if weather_frame.is_empty(): return
	weather_frame = {}
	weather_driver.reset_view()
	for view in weather_views:
		view.reset_view()

func _clear_world() -> void:
	frontier.clear()
	_reset_static_gi()
	_reset_weather()
	_reset_feedback()
	vegetation.clear()
	distillation.reset()
	industry.clear()
	hotbar_cursor = 0
	terrain_nodes.clear()
	terrain_pending.clear()
	near_stats.clear()
	near_timings.clear()
	terrain_uploaded.clear()
	terrain_updates_last_frame = 0
	terrain_total_updates_last_frame = 0
	terrain_upload_usec_last_frame = 0
	distant.clear()
	for child in terrain_root.get_children():
		terrain_root.remove_child(child)
		child.queue_free()
	for node in entities.values(): node.queue_free()
	for node in item_nodes.values(): node.queue_free()
	for node in ground_batches.values():
		node.hide()
		node.queue_free()
	ground_batches.clear()
	entities.clear()
	item_nodes.clear()
	for node in remains_nodes.values(): node.queue_free()
	remains_nodes.clear()
	last_remains = []
	last_actors = []
	last_items = []
	last_batches = []
	revision = Vector2i(state.generation,-1)

func _rebuild_terrain() -> void:
	var started_at := Time.get_ticks_usec()
	terrain_updates_last_frame = 0
	for origin in bridge.take_dirty_chunks():
		if not bridge.has_chunk(origin):
			terrain_pending.erase(origin)
			terrain_uploaded.erase(origin)
			_remove_terrain(origin,true)
		else:
			vegetation.remove_section(origin)
			terrain_pending[origin] = true
	var mark := Time.get_ticks_usec()
	terrain_dirty_usec_last_frame = mark-started_at
	terrain_geometry_usec_last_frame = 0
	terrain_mesh_usec_last_frame = 0
	terrain_nodes_usec_last_frame = 0
	terrain_equipment_usec_last_frame = 0
	near_timings.clear()
	# During sustained movement a two-section backlog must not starve the
	# retiring near columns. Share the second slot with a ready replacement.
	var reserve: bool = not distant.fallback.is_empty() and bridge.distant_ready_key().y != 0
	for index in (1 if reserve else TERRAIN_UPDATES_PER_FRAME):
		if index > 0 and Time.get_ticks_usec()-started_at >= TERRAIN_BUDGET_USEC: break
		mark = Time.get_ticks_usec()
		var result := bridge.take_near_mesh()
		var generated_at := Time.get_ticks_usec()
		terrain_geometry_usec_last_frame += generated_at-mark
		if result.is_empty(): break
		var origin: Vector3i = result.origin
		near_timings.append(Vector3i(result.queue_us,result.work_us,result.wait_us))
		var geometry: Dictionary = result.data
		terrain_updates_last_frame += 1
		if result.anchors_only:
			if vegetation.refresh_pending.erase(origin) and terrain_nodes.has(origin) and not terrain_pending.has(origin):
				vegetation.replace_section(origin,terrain_nodes[origin],geometry.get("vegetation",{}))
			terrain_equipment_usec_last_frame += Time.get_ticks_usec()-generated_at
			continue
		terrain_pending.erase(origin)
		terrain_uploaded[origin] = true
		distant.section_uploaded(origin)
		var node: MeshInstance3D = terrain_nodes.get(origin)
		if geometry.is_empty():
			_remove_terrain(origin)
			terrain_nodes_usec_last_frame += Time.get_ticks_usec()-generated_at
			continue
		var mesh := _mesh(geometry)
		mark = Time.get_ticks_usec()
		terrain_mesh_usec_last_frame += mark-generated_at
		if mesh.get_surface_count() == 0:
			_remove_terrain(origin)
			terrain_nodes_usec_last_frame += Time.get_ticks_usec()-mark
			continue
		if not is_instance_valid(node):
			node = MeshInstance3D.new()
			node.name = "Chunk_%d_%d_%d" % [origin.x,origin.y,origin.z]
			node.gi_mode = GeometryInstance3D.GI_MODE_STATIC
			terrain_root.add_child(node)
			terrain_nodes[origin] = node
		node.mesh = mesh
		vegetation.replace_section(origin,node,geometry.get("vegetation",{}))
		terrain_nodes_usec_last_frame += Time.get_ticks_usec()-mark
	# Pending keys survive dispatch and are retired only on upload or unload.
	mark = Time.get_ticks_usec()
	var previous_error: String = near_stats.get("error","")
	near_stats = bridge.schedule_near(state.body_position,vegetation.refresh_pending.keys())
	if near_stats.error != previous_error and not near_stats.error.is_empty(): push_error(near_stats.error)
	terrain_select_usec_last_frame = Time.get_ticks_usec()-mark
	mark = Time.get_ticks_usec()
	distant.sync()
	var synced_at := Time.get_ticks_usec()
	terrain_distant_sync_usec_last_frame = synced_at-mark
	terrain_total_updates_last_frame = terrain_updates_last_frame
	if terrain_updates_last_frame==0 or (terrain_updates_last_frame<TERRAIN_UPDATES_PER_FRAME and Time.get_ticks_usec()-started_at<TERRAIN_BUDGET_USEC):
		if distant.upload_one(): terrain_total_updates_last_frame += 1
	mark = Time.get_ticks_usec()
	terrain_distant_upload_usec_last_frame = mark-synced_at
	terrain_upload_usec_last_frame = mark-started_at

func _remove_terrain(origin: Vector3i, keep_until_replaced: bool = false) -> void:
	vegetation.remove_section(origin)
	var node: MeshInstance3D = terrain_nodes.get(origin)
	if is_instance_valid(node):
		if not keep_until_replaced or not distant.retain_unloaded(origin,node):
			terrain_root.remove_child(node)
			node.queue_free()
	terrain_nodes.erase(origin)

func _update_entities() -> void:
	if not is_same(last_remains,state.remains):
		last_remains = state.remains
		var live := {}
		for bag in last_remains:
			live[bag.id] = true
			if not remains_nodes.has(bag.id):
				var node := _make_remains()
				add_child(node)
				remains_nodes[bag.id] = node
			remains_nodes[bag.id].position = bag.position
		for id in remains_nodes.keys():
			if not live.has(id):
				remains_nodes[id].queue_free()
				remains_nodes.erase(id)
	if not is_same(last_actors,state.actors):
		last_actors = state.actors
		_sync_actors()
	if not is_same(last_items,state.items):
		last_items = state.items
		_sync_items()
	if (not last_batches.is_empty() or not state.ground_batches.is_empty()) and not is_same(last_batches,state.ground_batches):
		last_batches = state.ground_batches
		_sync_batches(last_batches)

func _sync_actors() -> void:
	var live := {}
	for actor in last_actors:
		live[actor.id] = true
		if not entities.has(actor.id):
			var node: Node3D = ActorVisual.new(v11_enabled) if v6_enabled else MeshInstance3D.new()
			if not v6_enabled:
				node.mesh = actor_meshes[clampi(actor.kind,0,1)]
				node.gi_mode = GeometryInstance3D.GI_MODE_DYNAMIC
			add_child(node)
			entities[actor.id] = node
		if v6_enabled:
			entities[actor.id].sync_actor(actor)
		else:
			entities[actor.id].position = actor.position
			entities[actor.id].rotation.y = -actor.yaw
	for id in entities.keys():
		if not live.has(id):
			entities[id].queue_free()
			entities.erase(id)

func _make_remains() -> Node3D:
	var bag := Node3D.new()
	var parts := [
		[Vector3(0,0.16,0),Vector3(0.52,0.30,0.34),Color("98623e")],
		[Vector3(0,0.30,0),Vector3(0.54,0.09,0.36),Color("c48d59")],
		[Vector3(0,0.37,0),Vector3(0.16,0.05,0.06),Color("443c31")]
	]
	for side in [-1,1]:
		parts.append([Vector3(side*0.16,0.18,0),Vector3(0.055,0.35,0.38),Color("423c30")])
		parts.append([Vector3(side*0.16,0.23,0),Vector3(0.075,0.05,0.4),Color("d2bc83")])
	for part in parts:
		var piece := MeshInstance3D.new()
		var box := BoxMesh.new()
		box.size = part[1]
		var surface := StandardMaterial3D.new()
		surface.albedo_color = part[2]
		box.material = surface
		piece.mesh = box
		piece.position = part[0]
		bag.add_child(piece)
	var caption := Label3D.new()
	caption.text = "公共遗物包"
	caption.position.y = 0.62
	caption.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	caption.font_size = 28
	caption.outline_size = 5
	caption.pixel_size = 0.003
	caption.modulate = Color("e6e4db")
	caption.visibility_range_end = 7
	bag.add_child(caption)
	return bag

func _sync_items() -> void:
	var live := {}
	for item in last_items:
		live[item.id] = true
		if not item_nodes.has(item.id):
			var node: Node3D = ItemVisual.new() if v6_enabled else MeshInstance3D.new()
			if not v6_enabled: node.mesh = item_mesh
			add_child(node)
			item_nodes[item.id] = node
		if v6_enabled and item_nodes[item.id].get_meta("visual_id","") != item.item_id:
			item_nodes[item.id].set_item(item.item_id,false)
			item_nodes[item.id].set_meta("visual_id",item.item_id)
		item_nodes[item.id].position = item.position
	for id in item_nodes.keys():
		if not live.has(id):
			item_nodes[id].queue_free()
			item_nodes.erase(id)

func _sync_batches(batches: Array) -> void:
	var live := {}
	for batch in batches:
		var kind: String = batch.item_id
		live[kind] = true
		var node: MultiMeshInstance3D = ground_batches.get(kind)
		if node == null:
			node = MultiMeshInstance3D.new()
			var multi := MultiMesh.new()
			multi.transform_format = MultiMesh.TRANSFORM_3D
			multi.mesh = ItemVisual.Models.for_item(kind) if v6_enabled else item_mesh
			if v6_enabled:
				var paint: StandardMaterial3D = multi.mesh.surface_get_material(0)
				var spin := ShaderMaterial.new()
				spin.shader = preload("res://materials/ground_item.gdshader")
				spin.set_shader_parameter("center",multi.mesh.get_aabb().get_center())
				spin.set_shader_parameter("metallic",paint.metallic)
				spin.set_shader_parameter("roughness",paint.roughness)
				node.material_override = spin
				# Include the animated vertices outside the static mesh bounds.
				node.extra_cull_margin = 1.0
			node.multimesh = multi
			add_child(node)
			ground_batches[kind] = node
		node.multimesh.instance_count = batch.ids.size()
		node.multimesh.buffer = batch.buffer
	for kind in ground_batches.keys():
		if not live.has(kind):
			ground_batches[kind].hide()
			ground_batches[kind].queue_free()
			ground_batches.erase(kind)

func _capture() -> void:
	await RenderingServer.frame_post_draw
	if state.get("ready", false):
		var instances := 0
		for batch in ground_batches.values():
			instances += batch.multimesh.instance_count
		print("CAPTURE_GROUND=", JSON.stringify({
			"published": state.ground_count, "individual": item_nodes.size(),
			"batches": ground_batches.size(), "instances": instances,
		}))
	# Record what was actually resident; a capture delay alone is not evidence
	# that the independent distant stream and worker have finished.
	var far: Dictionary = distant.stats()
	print("CAPTURE_DISTANT=",JSON.stringify({"tiles":far.stream.get("tiles",[]).size(),"nodes":far.nodes,"wanted":far.wanted_nodes,"uploaded":far.wanted_uploaded,"roots_covered":far.roots_covered,"roots_total":far.roots_total,"coverage_ratio":far.coverage_ratio,"pending":far.stream.get("pending",0),"in_flight":far.stream.get("in_flight",false),"ready":far.stream.get("ready",false),"outdated":far.outdated,"vertices":far.vertices,"loaded_sections":state.get("loaded_sections",0)}))
	var image := get_viewport().get_texture().get_image()
	var error := image.save_png(capture_path)
	if error != OK: push_error("Capture save failed: %s" % error)
	_capture_phase = Capture.FINISHED
	exit_code = 0 if error == OK else 1
	_leave_game(true)

func _exit_tree() -> void:
	_entry_after_draw = Callable()
	_stop_gi_fill()
	_release_mouse()
	if is_instance_valid(bridge): bridge.disconnect_game()
