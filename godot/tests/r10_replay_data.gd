extends RefCounted
## Run on the loader thread after exa-render-scene verify. Hash the exact bytes
## decoded below. No scene tree, RenderingServer or Godot resources on this thread.

static func _read(path: String, limit: int) -> PackedByteArray:
	var file := FileAccess.open(path, FileAccess.READ)
	if not file or file.get_length() <= 0 or file.get_length() > limit:
		return PackedByteArray()
	var data := file.get_buffer(file.get_length())
	if data.size() != file.get_length():
		return PackedByteArray()
	return data


static func _sha(data: PackedByteArray) -> String:
	var hash_context := HashingContext.new()
	if hash_context.start(HashingContext.HASH_SHA256) != OK or hash_context.update(data) != OK:
		return ""
	return hash_context.finish().hex_encode()


# Rust verify checks the full u64 timeline before the host gets its pinned hash.
# Keep the origins as strings. JSON numbers cannot represent every tick.
static func _supported(m: Dictionary) -> bool:
	if m.get("version") == 1:
		return not m.has("source")
	var source: Variant = m.get("source")
	if m.get("version") != 2 or not source is Dictionary \
			or source.get("a2_version") != 3 or source.get("protocol") != 37 \
			or not source.get("collector_sha256") is String \
			or not source.get("sim_tick") is String or not source.get("clock_tick") is String:
		return false
	var first: Dictionary = m.frames[0]
	return first.get("frame_tick") == source.sim_tick and first.get("sim_tick") == source.sim_tick \
			and first.get("clock_sync") == source.clock_tick and first.get("clock_tick") == source.clock_tick


static func read_package(path: String, expected: String, quality: bool) -> Dictionary:
	var json := _read(path.path_join("scene.json"), 16 << 20)
	if expected.length() != 64 or _sha(json) != expected \
			or _read(path.path_join("scene.sha256"), 64) != expected.to_ascii_buffer():
		return {"error": "scene fingerprint"}
	var m: Variant = JSON.parse_string(json.get_string_from_utf8())
	if not m is Dictionary or not m.get("frames") is Array or m.frames.size() != 133 \
			or not _supported(m) or m.hz != 30 or m.front != "cw" \
			or m.viewport != [1280.0, 800.0] or m.clip != [0.05, 2048.0] \
			or m.resources.size() > 16384 or m.surfaces.size() > 32768:
		return {"error": "manifest header"}
	var data := _read(path.path_join("geometry.bin"), 1536 << 20)
	if data.is_empty() or data.size() != m.geometry_bytes or _sha(data) != m.geometry_sha256:
		return {"error": "geometry fingerprint"}
	var offset := 0
	for s: Dictionary in m.surfaces:
		var n := int(s.vertices)
		var k := int(s.indices)
		var terrain: bool = s.material.kind != "industrial"
		var end := offset + (56 if terrain else 32) * n + k * 4
		if n < 3 or n > 131072 or k < 3 or k > 196608 or k % 3 != 0 \
				or s.offset != offset or end > data.size():
			return {"error": "surface size at %d" % offset}
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = data.slice(offset, offset + 12*n).to_vector3_array()
		offset += 12*n
		arrays[Mesh.ARRAY_NORMAL] = data.slice(offset, offset + 12*n).to_vector3_array()
		offset += 12*n
		arrays[Mesh.ARRAY_TEX_UV] = data.slice(offset, offset + 8*n).to_vector2_array()
		offset += 8*n
		if terrain:
			# Preserve linear RGBA32F instead of quantizing the built-in vertex color.
			arrays[Mesh.ARRAY_CUSTOM0] = data.slice(offset, offset + 16*n).to_float32_array()
			offset += 16*n
			arrays[Mesh.ARRAY_TEX_UV2] = data.slice(offset, offset + 8*n).to_vector2_array()
			offset += 8*n
		if terrain and quality and not _restore_attributes(arrays, n):
			return {"error": "invalid R6 terrain quad"}
		var indices := data.slice(offset, end).to_int32_array()
		if indices.size() != k:
			return {"error": "index count"}
		for index in indices:
			if index < 0 or index >= n:
				return {"error": "index out of bounds"}
		for i in arrays.size():
			var count := n * 4 if i == Mesh.ARRAY_CUSTOM0 else n
			if arrays[i] != null and arrays[i].size() != count:
				return {"error": "vertex count"}
		arrays[Mesh.ARRAY_INDEX] = indices
		s.arrays = arrays
		offset = end
	if offset != data.size():
		return {"error": "trailing geometry"}
	return m


# B2 encodes CW corners 0,1,2,3 and individual attenuation, while voxel.gdshader
# expects the four two-bit counts repeated on every vertex (TerrainFace::append_to).
# Neither bevel bits nor block tags are present. Leave bevels zero and tag 255.
static func _restore_attributes(arrays: Array, n: int) -> bool:
	if n % 4 != 0:
		return false
	var linear: PackedFloat32Array = arrays[Mesh.ARRAY_CUSTOM0]
	var uv2: PackedVector2Array = arrays[Mesh.ARRAY_TEX_UV2]
	var colors := PackedColorArray()
	colors.resize(n)
	for base in range(0, n, 4):
		var packed := 0
		for k in 4:
			var i: int = base + k
			var j := i * 4
			colors[i] = Color(linear[j], linear[j+1], linear[j+2], linear[j+3]).linear_to_srgb()
			var count := roundi((1.0 - uv2[i].y) / 0.18)
			if count < 0 or count > 3 or not is_equal_approx(uv2[i].y, 1.0 - count * 0.18):
				return false
			packed |= count << (2 * k)
		for k in 4:
			uv2[base+k].y = packed
	arrays[Mesh.ARRAY_CUSTOM0] = null
	arrays[Mesh.ARRAY_COLOR] = colors
	arrays[Mesh.ARRAY_TEX_UV2] = uv2
	return true
