extends SceneTree
## R10-B3. Run only with an externally verified B2 v1/v2 package. See docs/r10/godot-replay.md.
const Data = preload("res://tests/r10_replay_data.gd")
const Cut = preload("res://tests/r10_replay_cut.gd")
const Paint = preload("res://tests/r10_replay.gdshader")
const SIZE := Vector2i(1280, 800)
const TIMEOUT_MS := 180000

class Receipt:
	var session: int
	var key: Dictionary
	var mesh: ArrayMesh
	var nodes: Array[MeshInstance3D] = []
	var triangles := 0
	var selected := false


var world := Node3D.new()
var camera := Camera3D.new()
var terrain := ShaderMaterial.new()
var live: Dictionary[int, Receipt] = {}
var manifest: Dictionary
var output: String
var capture := false
var bench := false
var quality: WorldEnvironment
const PROFILE := "r6-daylight-v1"
var iteration := 0
var upload_api_calls := 0
var upload_api_us := 0
var passes := []
var startup := _anchor()
var images := {}
var rows := []
var partial := false
var flight_center := []
var loader := Thread.new()
var started := Time.get_ticks_msec()
var report := {
	"passed": false, "uploads": 0, "empty": 0, "upload_triangles": 0, "released": 0,
	"gallery_instances": 0, "steps": 0,
}


func _anchor() -> Dictionary:
	var before := Time.get_ticks_usec()
	var unix_seconds := Time.get_unix_time_from_system()
	var after := Time.get_ticks_usec()
	# Integer microseconds fit exactly below 2^53. Do not JSON-encode epoch seconds.
	return {"before_us": before, "unix_us": roundi(unix_seconds * 1000000.0), "after_us": after}


func _initialize() -> void:
	auto_accept_quit = false
	if DisplayServer.get_name() != "headless":
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_NO_FOCUS, true)
	root.add_child(world)
	world.add_child(camera)
	call_deferred("_run")


func _process(_delta: float) -> bool:
	if not loader.is_started() and Time.get_ticks_msec() - started > TIMEOUT_MS \
			and not report.has("error"):
		_finish("timeout")
	return false


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() >= 5 and args[4] == "--godot-quality":
		if not OS.get_environment("EXA_R10_DESKTOP").begins_with("exa-r10-"):
			_finish("requires replay_pair")
			return
		quality = load("res://tests/r10_replay_quality.gd").new()
		root.add_child(quality)
		args.remove_at(4)
		report.profile = PROFILE
		report.pid = OS.get_process_id()
		report.desktop = OS.get_environment("EXA_R10_DESKTOP")
		report.material_uploads = []
	bench = args.size() == 5 and args[4] == "--bench-v1" and args[3] == "no-readback"
	if (args.size() != 4 and not bench) or args[3] not in ["capture", "no-readback"]:
		_finish("expected PACKAGE SCENE_SHA256 NEW_OUTPUT capture|no-readback")
		return
	var dest := args[2].replace("\\", "/").simplify_path()
	var target := ProjectSettings.globalize_path("res://../target/").simplify_path().trim_suffix("/")
	if not args[0].is_absolute_path() or not dest.begins_with(target + "/") \
			or DirAccess.make_dir_absolute(dest) != OK:
		_finish("expected absolute package and new directory under target")
		return
	output = dest
	capture = args[3] == "capture"
	report.mode = args[3]
	report.fingerprint = args[1]
	# Only the ordinary audit caps idle redraws while loading.
	Engine.max_fps = 0 if bench or quality else 60
	if bench:
		report.benchmark = "r10-d2b-v1" if quality else "r10-d1b-v1"
		report.pid = OS.get_process_id()
		report.passes = passes
		report.startup = startup
		report.load_begin = _anchor()
	var start := Time.get_ticks_usec()
	if loader.start(Data.read_package.bind(args[0], args[1], quality != null)) != OK:
		_finish("loader start")
		return
	while loader.is_alive():
		await process_frame
	var loaded: Variant = loader.wait_to_finish()
	report.load_us = Time.get_ticks_usec() - start
	if bench:
		report.load_end = _anchor()
	if not loaded is Dictionary or loaded.has("error"):
		_finish(loaded.error if loaded is Dictionary else "loader failed")
		return
	manifest = loaded
	report.geometry_sha256 = manifest.geometry_sha256
	if not _setup():
		_finish("requires a Windows Forward+ Vulkan window at 1280x800")
		return
	await RenderingServer.frame_post_draw
	if bench:
		report.initialized = _anchor()
	for n in (4 if bench else 1):
		iteration = n + 1
		if quality:
			quality.environment.sdfgi_enabled = true
			if quality.settings(camera) != report.graphics.daylight:
				_finish("daylight changed")
				return
		var first := rows.size()
		if bench:
			for key in ["uploads", "empty", "upload_triangles", "released", "gallery_instances", "steps"]:
				report[key] = 0
			passes.append({"pass": iteration, "begin": _anchor()})
		var error: String = await _pass()
		if not error.is_empty():
			_finish(error)
			return
		if bench:
			var p: Dictionary = passes.back()
			p.batches = rows.size() - first
			for key in ["uploads", "empty", "upload_triangles", "released", "gallery_instances",
					"steps", "close", "remaining_ids", "remaining_objects"]:
				p[key] = report[key]
				report.erase(key)
			p.closed = _anchor()
		if quality:
			report.material_uploads.append(quality.uploads.duplicate())
			for key in quality.uploads:
				quality.uploads[key] = 0
			camera.transform = Transform3D.IDENTITY
			quality.environment.sdfgi_enabled = false
		# A separate empty redraw after each close, never between batches.
		await RenderingServer.frame_post_draw
		if bench:
			if quality:
				passes.back().blank_sdfgi = quality.environment.sdfgi_enabled
			passes.back().blank_draw_frame = Engine.get_frames_drawn()
			passes.back().reset = _anchor()
	if bench:
		report.finished = _anchor()
	_finish("")


func _pass() -> String:
	for frame: Dictionary in manifest.frames:
		if frame.tick != report.steps or frame.fov_y_deg != 72 or frame.batches.is_empty():
			return "frame header"
		for i in frame.batches.size():
			await process_frame
			if not await _batch(frame, i):
				return "batch %d.%d failed" % [frame.tick, i]
		report.steps += 1
	if bench:
		passes.back().end = _anchor()
	for item: Receipt in live.values():
		for node in item.nodes:
			node.hide()
		item.selected = false
	var closed := _release(manifest.close)
	report.close = Array(closed)
	report.remaining_ids = live.size()
	report.remaining_objects = world.get_child_count() - 1
	if closed != PackedInt32Array(manifest.close) or not live.is_empty() \
			or world.get_child_count() != 1 or report.uploads != manifest.resources.size() \
			or report.uploads != report.released + closed.size() or report.gallery_instances != 24 \
			or (not bench and (not partial or flight_center.is_empty())):
		return "close or route totals"
	return ""


func _setup() -> bool:
	if DisplayServer.get_name() != "Windows" or not root.unfocusable:
		return false
	DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
	Engine.max_fps = 0
	root.msaa_3d = Viewport.MSAA_4X if quality else Viewport.MSAA_DISABLED
	root.use_taa = false
	root.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED
	if not quality:
		root.use_debanding = false
	root.scaling_3d_scale = 1.0
	root.physics_interpolation_mode = Node.PHYSICS_INTERPOLATION_MODE_OFF
	camera.keep_aspect = Camera3D.KEEP_HEIGHT
	camera.set_perspective(72.0, manifest.clip[0], manifest.clip[1])
	camera.current = true
	if quality:
		if not quality.setup():
			return false
		quality.environment.sdfgi_enabled = true
	else:
		var env := Environment.new()
		env.background_mode = Environment.BG_COLOR
		env.background_color = Color("#97b9d0")
		env.tonemap_mode = Environment.TONE_MAPPER_LINEAR
		camera.environment = env
		terrain.shader = Paint
	report.graphics = {
		"version": Engine.get_version_info().string, "display": DisplayServer.get_name(),
		"adapter": RenderingServer.get_video_adapter_name(),
		"method": RenderingServer.get_current_rendering_method(),
		"driver": RenderingServer.get_current_rendering_driver_name(),
		"api": RenderingServer.get_video_adapter_api_version(),
		"viewport": [root.size.x, root.size.y], "scale": root.scaling_3d_scale,
		"msaa": root.msaa_3d, "taa": root.use_taa, "aa": root.screen_space_aa,
		"vsync": DisplayServer.window_get_vsync_mode(), "max_fps": Engine.max_fps,
		"fov": camera.fov, "near": camera.near, "far": camera.far,
	}
	if quality:
		report.graphics.daylight = quality.settings(camera)
		if report.graphics.daylight.is_empty():
			return false
		# Same GI-off empty redraw before each pass, including the first.
		quality.environment.sdfgi_enabled = false
	return report.graphics.method == "forward_plus" and report.graphics.driver == "vulkan" \
			and root.size == SIZE and root.get_visible_rect().size == Vector2(SIZE) \
			and root.visible and root.get_camera_3d() == camera


func _build(id: int, frame: Dictionary) -> Receipt:
	var resource: Dictionary = manifest.resources[id]
	if resource.session != frame.session or resource.network_epoch != frame.network_epoch:
		return null
	var item := Receipt.new()
	item.key = resource.key
	item.session = int(resource.session)
	var gallery: bool = item.key.kind == "gallery"
	if resource.surfaces.is_empty():
		return null if gallery else item
	item.mesh = ArrayMesh.new()
	for i in resource.surfaces.size():
		var sid := int(resource.surfaces[i])
		if sid < 0 or sid >= manifest.surfaces.size():
			return null
		var s: Dictionary = manifest.surfaces[sid]
		if (s.material.kind == "industrial") != gallery:
			return null
		var paint: Material = terrain
		if quality:
			paint = quality.material(s.material)
			if not paint:
				return null
		elif gallery:
			var unlit := ShaderMaterial.new()
			unlit.shader = Paint
			var c: Array = s.material.albedo_linear
			unlit.set_shader_parameter("industrial", true)
			unlit.set_shader_parameter("albedo_linear", Vector3(c[0], c[1], c[2]))
			paint = unlit
		var flags := 0 if gallery or quality else (
			Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
		var before := Time.get_ticks_usec() if bench else 0
		item.mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, s.arrays, [], {}, flags)
		if bench:
			upload_api_us += Time.get_ticks_usec() - before
			upload_api_calls += 1
		if item.mesh.get_surface_count() != i + 1:
			return null
		item.mesh.surface_set_material(i, paint)
		# ArrayMesh metadata only. Do not pull buffers back from the renderer.
		var indices := item.mesh.surface_get_array_index_len(i)
		var format := item.mesh.surface_get_format(i)
		var required := Mesh.ARRAY_FORMAT_VERTEX | Mesh.ARRAY_FORMAT_NORMAL \
				| Mesh.ARRAY_FORMAT_TEX_UV | Mesh.ARRAY_FORMAT_INDEX
		if not gallery:
			required |= Mesh.ARRAY_FORMAT_TEX_UV2 | flags
			required |= Mesh.ARRAY_FORMAT_COLOR if quality else Mesh.ARRAY_FORMAT_CUSTOM0
		if (format & required) != required:
			return null
		if indices != s.indices or item.mesh.surface_get_array_len(i) != s.vertices \
				or item.mesh.surface_get_material(i) != paint:
			return null
		item.triangles += int(indices / 3.0)
	var positions := [Vector3.ZERO]
	if gallery:
		positions.clear()
		for t: Array in item.key.translations:
			positions.append(Vector3(t[0], t[1], t[2]))
		if positions.size() != 4:
			return null
	for position: Vector3 in positions:
		var node := MeshInstance3D.new()
		node.hide()
		node.mesh = item.mesh
		node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		node.position = position
		if quality and not quality.instance(node, item.key, true):
			node.free()
			return null
		world.add_child(node)
		item.nodes.append(node)
	return item


func _release(ids: Array) -> PackedInt32Array:
	var removed := PackedInt32Array()
	for id in PackedInt32Array(ids):
		if not live.has(id) or live[id].selected:
			break
		var item := live[id]
		for node in item.nodes:
			node.free()
		live.erase(id)
		removed.append(id)
	return removed


func _publish(frame: Dictionary, batch: Dictionary, row: Dictionary) -> bool:
	upload_api_calls = 0
	upload_api_us = 0
	var empty_before: int = report.empty
	var receipts := PackedInt32Array()
	var triangles := 0
	for id in PackedInt32Array(batch.upload):
		if id != report.uploads or id >= manifest.resources.size() or live.has(id):
			return false
		var item := _build(id, frame)
		if not item:
			return false
		live[id] = item
		receipts.append(id)
		triangles += item.triangles
		report.uploads += 1
		if not item.mesh:
			report.empty += 1
	if receipts.size() > 32 or receipts != PackedInt32Array(batch.upload) \
			or triangles != batch.upload_triangles:
		return false
	row.upload = Array(receipts)
	row.upload_triangles = triangles
	report.upload_triangles += triangles
	row.ready_us = Time.get_ticks_usec()

	# No yield between switching the camera, visibility and retiring old instances.
	var selected := {}
	var visible_triangles := 0
	var visible_objects := 0
	var gallery := 0
	for id in PackedInt32Array(batch.visible):
		if not live.has(id) or selected.has(id) or live[id].session != frame.session:
			return false
		selected[id] = true
		if bench:
			var receipt := live[id]
			var copies := receipt.nodes.size()
			visible_triangles += receipt.triangles * copies
			visible_objects += copies
			if receipt.key.kind == "gallery":
				gallery += copies
	camera.position = Vector3(frame.eye[0], frame.eye[1], frame.eye[2])
	camera.rotation = Vector3(frame.pitch, -frame.yaw, 0)
	if frame.cut:
		camera.reset_physics_interpolation()
	for id in live:
		var item := live[id]
		if item.selected != selected.has(id):
			item.selected = selected.has(id)
			for node in item.nodes:
				node.visible = item.selected
	if bench:
		row.switched_us = Time.get_ticks_usec()
	var released := _release(batch.release)
	if released != PackedInt32Array(batch.release):
		return false
	report.released += released.size()
	row.release = Array(released)
	row.published_us = Time.get_ticks_usec()
	if not bench:
		return _audit(frame, batch, row, selected)
	row.visible = selected.keys()
	row.empty = report.empty - empty_before
	row.upload_api_calls = upload_api_calls
	row.upload_api_us = upload_api_us
	row.visible_triangles = visible_triangles
	row.visible_objects = visible_objects
	row.gallery_instances = gallery
	report.gallery_instances += gallery
	row.checked_us = Time.get_ticks_usec()
	return visible_triangles == batch.visible_triangles and root.get_camera_3d() == camera


func _audit(frame: Dictionary, batch: Dictionary, row: Dictionary, selected: Dictionary) -> bool:
	var forward := Vector3(sin(frame.yaw) * cos(frame.pitch), sin(frame.pitch),
			-cos(frame.yaw) * cos(frame.pitch))
	if root.get_camera_3d() != camera or not (-camera.global_basis.z).is_equal_approx(forward) \
			or camera.global_position != Vector3(frame.eye[0], frame.eye[1], frame.eye[2]):
		return false
	var cut := Cut.new()
	var triangles := 0
	var gallery := 0
	var gallery_triangles := 0
	var meshes := 0
	var objects := 0
	var visible_objects := 0
	var far := {}
	var far_indices := 0
	var fallback := PackedInt32Array(batch.fallback)
	for id in live:
		var item := live[id]
		if item.session != frame.session or item.selected != selected.has(id):
			return false
		if item.mesh:
			meshes += 1
			if not item.mesh.get_rid().is_valid() or item.nodes.is_empty():
				return false
		if item.key.kind == "far":
			var o: Array = item.key.origin
			var tile := Vector3i(o[0], item.key.stride, o[1])
			if far.has(tile):
				return false
			far[tile] = id
			far_indices += item.triangles * 3
		objects += item.nodes.size()
		for i in item.nodes.size():
			var node := item.nodes[i]
			if quality and not quality.instance(node, item.key, false):
				return false
			if node.mesh != item.mesh or not node.is_inside_tree() \
					or node.is_visible_in_tree() != item.selected:
				return false
			if item.key.kind == "gallery":
				var t: Array = item.key.translations[i]
				if node.global_position != Vector3(t[0], t[1], t[2]) or not item.selected:
					return false
				gallery += 1
				gallery_triangles += item.triangles
			if item.selected:
				visible_objects += 1
				triangles += item.triangles
		if item.selected and item.key.kind != "gallery" and not fallback.has(id):
			if not cut.add(id, item.key, item.triangles):
				return false
	var c: Dictionary = batch.coverage
	if triangles != batch.visible_triangles or objects + 1 != world.get_child_count() \
			or far.size() != c.nodes or far_indices != c.vertices or not cut.check(frame.center, c):
		return false
	if gallery != 0:
		if gallery != 24 or gallery_triangles != 129280 or frame.name != "gallery":
			return false
		report.gallery_instances += gallery
	if row.last and frame.gate != null:
		if cut.sections.size() != 392 or c.near_current != 392 or c.staged != 0 or c.outdated != 0:
			return false
		if frame.gate == "full" and (cut.roots != 81 or cut.guard != 81 \
				or c.level != "full" or c.uploaded != 581 or c.received != 581 or far.size() < 581):
			return false
	row.visible = selected.keys()
	row.live = live.keys()
	row.visible_triangles = triangles
	row.meshes = meshes
	row.objects = objects
	row.visible_objects = visible_objects
	row.gallery_instances = gallery
	row.gallery_triangles = gallery_triangles
	row.far_resources = far.size()
	row.near_sections = cut.sections.size()
	row.roots = cut.roots
	row.columns = cut.area
	row.guard = cut.guard
	row.edit_sections = cut.edits
	row.checked_us = Time.get_ticks_usec()
	return true


func _batch(frame: Dictionary, i: int) -> bool:
	var batch: Dictionary = frame.batches[i]
	var row := {
		"start_us": Time.get_ticks_usec(), "tick": frame.tick, "batch": i,
		"last": i + 1 == frame.batches.size(), "session": frame.session,
		"name": frame.name, "cut": frame.cut, "eye": frame.eye, "yaw": frame.yaw,
		"pitch": frame.pitch, "center": frame.center, "epoch": frame.replay_epoch,
		"network_epoch": frame.network_epoch, "sim_tick": frame.sim_tick,
		"logical_ms": frame.logical_ms, "gate": frame.gate, "edit": frame.edit,
	}
	if bench:
		row["pass"] = iteration
	else:
		row.plan = batch.coverage
		row.fallback = batch.fallback
	if not _publish(frame, batch, row):
		return false
	await RenderingServer.frame_pre_draw
	row.pre_draw_us = Time.get_ticks_usec()
	await RenderingServer.frame_post_draw
	row.post_draw_us = Time.get_ticks_usec()
	row.draw_frame = Engine.get_frames_drawn()
	if quality:
		row.profile = PROFILE
		row.sdfgi = quality.environment.sdfgi_enabled
		row.msaa = root.msaa_3d
		row.shadow_calls = root.get_render_info(Viewport.RENDER_INFO_TYPE_SHADOW,
				Viewport.RENDER_INFO_DRAW_CALLS_IN_FRAME)
		row.shadow_primitives = root.get_render_info(Viewport.RENDER_INFO_TYPE_SHADOW,
				Viewport.RENDER_INFO_PRIMITIVES_IN_FRAME)
		if not row.sdfgi or row.msaa != Viewport.MSAA_4X or not quality.sun.shadow_enabled:
			return false
	row.draw_calls = root.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE,
			Viewport.RENDER_INFO_DRAW_CALLS_IN_FRAME)
	row.primitives = root.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE,
			Viewport.RENDER_INFO_PRIMITIVES_IN_FRAME)
	if not rows.is_empty() and (not bench or rows.back()["pass"] == iteration) \
			and row.draw_frame != rows.back().draw_frame + 1:
		return false
	if row.last and frame.gate != null and (row.draw_calls <= 0 or row.primitives <= 0):
		return false
	if root.size != SIZE or not root.visible or not DisplayServer.window_can_draw():
		return false
	if bench:
		row.end_us = Time.get_ticks_usec()
		rows.append(row)
		return true
	var sample: bool = row.last and (frame.name != "flight" or frame.center != flight_center)
	if row.last and frame.name == "flight":
		flight_center = frame.center
	if row.roots > 0 and row.roots < 81 and frame.name.begins_with("forest") \
			and (rows.is_empty() or rows.back().roots != row.roots):
		partial = true
		sample = true
	if capture and sample:
		var image := root.get_texture().get_image()
		if not image or image.get_size() != SIZE or _uniform(image):
			return false
		row.png = "%03d-%02d-%s.png" % [frame.tick, i, frame.name]
		images[row.png] = image
	row.end_us = Time.get_ticks_usec()
	rows.append(row)
	return true


func _uniform(image: Image) -> bool:
	var first := image.get_pixel(0, 0)
	for y in range(0, SIZE.y, 16):
		for x in range(0, SIZE.x, 16):
			if image.get_pixel(x, y) != first:
				return false
	return true


func _finish(error: String) -> void:
	if quality:
		quality.free()
	world.free()
	live.clear()
	manifest.clear()
	if bench:
		report.cleaned = _anchor()
		report.captures = images.size()
	report.batches = rows.size()
	report.elapsed_ms = Time.get_ticks_msec() - started
	for path in images:
		if images[path].save_png(output.path_join(path)) != OK:
			error = "PNG write"
			break
	if not output.is_empty():
		var log_file := FileAccess.open(output.path_join("batches.jsonl"), FileAccess.WRITE)
		if log_file:
			for row in rows:
				if not log_file.store_line(JSON.stringify(row, "", true, true)):
					error = "batch write"
					break
			log_file.close()
		else:
			error = "batch log"
		report.error = error
		report.passed = error.is_empty()
		var summary := FileAccess.open(output.path_join("result.json"), FileAccess.WRITE)
		if not summary or not summary.store_line(JSON.stringify(report, "\t")):
			error = "result write"
		else:
			summary.close()
	print("R10_GODOT_REPLAY ", "PASS" if error.is_empty() else "FAIL " + error,
			" batches=", rows.size(), " " + PROFILE if report.has("profile") else "")
	quit(0 if error.is_empty() else 1)
