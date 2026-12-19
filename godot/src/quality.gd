extends RefCounted
## Stable ConfigFile keys. The high preset reproduces V7.
const NAMES := ["low", "medium", "high", "ultra", "custom"]
const AA := ["off", "fxaa", "msaa2", "msaa4", "taa"]
const PRESETS := {
	"low": {"antialiasing":"fxaa", "gi":false, "shadow":0, "particles":0},
	"medium": {"antialiasing":"msaa2", "gi":true, "shadow":1, "particles":1},
	"high": {"antialiasing":"msaa4", "gi":true, "shadow":2, "particles":2},
	"ultra": {"antialiasing":"msaa4", "gi":true, "shadow":3, "particles":2},
}
const DISTANCES := [48, 72, 100, 144]
const DENSITIES := [0.25, 0.5, 1.0]

static func read(config: ConfigFile, section: String) -> Dictionary:
	var result: Dictionary = PRESETS.high.duplicate()
	for key in result:
		var value = config.get_value(section, key, result[key])
		if typeof(value) != typeof(result[key]): continue
		if key == "antialiasing" and value not in AA: continue
		if key == "shadow" and (value < 0 or value >= DISTANCES.size()): continue
		if key == "particles" and (value < 0 or value >= DENSITIES.size()): continue
		result[key] = value
	return result

static func apply_shadow(sun: DirectionalLight3D, level: int) -> void:
	var mode := DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS if level < 2 else DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS
	var split := 0.25 if level < 2 else 0.1
	if sun.directional_shadow_mode != mode: sun.directional_shadow_mode = mode
	if not is_equal_approx(sun.directional_shadow_split_1, split): sun.directional_shadow_split_1 = split
	if sun.directional_shadow_max_distance != DISTANCES[level]:
		sun.directional_shadow_max_distance = DISTANCES[level]
