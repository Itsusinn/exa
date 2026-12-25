extends SceneTree
## Headless B3 reader check. Supply the same external hash already checked by Rust.
const Data = preload("res://tests/r10_replay_data.gd")


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if DisplayServer.get_name() != "headless" or args.size() != 2:
		push_error("Expected --headless and PACKAGE SCENE_SHA256")
		quit(1)
		return
	for quality in [false, true]:
		if not _check(args[0], args[1], quality):
			quit(1)
			return
	quit()


func _check(path: String, expected: String, quality: bool) -> bool:
	var m := Data.read_package(path, expected, quality)
	if m.has("error"):
		push_error(m.error)
		return false
	var batches := 0
	for frame: Dictionary in m.frames:
		batches += frame.batches.size()
	print("B2 v", int(m.version), " sha256=", expected, " quality=", quality,
			" steps=", m.frames.size(), " batches=", batches, " surfaces=", m.surfaces.size())
	m.version = 99
	if Data._supported(m):
		push_error("Accepted unknown version")
		return false
	return true
