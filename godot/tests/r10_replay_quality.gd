extends WorldEnvironment
## Only loaded for the single-host R6 daylight replay. Keep lights outside the
## receipt subtree so that its close invariant still counts every mesh.
const Lighting = preload("res://src/world_lighting.gd")
const Quality = preload("res://src/quality.gd")
const Solid = preload("res://materials/voxel.gdshader")
const Water = preload("res://materials/water.gdshader")
const MAPS := {"color":"diff", "normal":"nor_gl", "rough":"rough"}
const BASES := {"wood":"weathered_brown_planks", "stone":"stone_brick_wall_001",
	"grass":"leafy_grass", "bark":"bark_brown_02"}

var sun: DirectionalLight3D
var water := ShaderMaterial.new()
var solid := ShaderMaterial.new()
var textures := {}
var uploads := {"solid":0, "water":0, "industrial":0}


func setup() -> bool:
	# A rejected package never reaches setup. Only allocate the light when we can own it.
	sun = DirectionalLight3D.new()
	add_child(sun)
	environment = Environment.new()
	Lighting.apply(environment, sun)
	Quality.apply_shadow(sun, Quality.PRESETS.high.shadow)
	Lighting.apply_distance_horizon(environment, true)
	solid.shader = Solid
	water.shader = Water
	solid.set_shader_parameter("v4_enabled", true)
	solid.set_shader_parameter("vegetation_enabled", true)
	textures.granular_normal = "res://materials/granular_normal.tres"
	for base in BASES:
		for kind in MAPS:
			textures[base + "_" + kind] = "res://materials/textures/%s_%s_1k.jpg" % [
				BASES[base], MAPS[kind]]
	for key in textures:
		var tex := load(textures[key]) as Texture2D
		if not tex or tex.resource_path != textures[key] or not tex.get_rid().is_valid():
			return false
		solid.set_shader_parameter(key, tex)
		if solid.get_shader_parameter(key) != tex:
			return false
	return true


func settings(camera: Camera3D) -> Dictionary:
	var e := environment
	if not sun.is_visible_in_tree() or camera.environment != null or camera.get_world_3d().environment != e:
		return {}
	var shadow := "rendering/lights_and_shadows/directional_shadow/"
	return {
		"solid":solid.shader.resource_path, "water":water.shader.resource_path,
		"textures":textures.size(), "v4":solid.get_shader_parameter("v4_enabled"),
		"vegetation":solid.get_shader_parameter("vegetation_enabled"),
		"sky":e.sky.sky_material.shader.resource_path, "sky_background":e.background_mode == Environment.BG_SKY,
		"ambient_sky":e.ambient_light_source == Environment.AMBIENT_SOURCE_SKY,
		"reflected_sky":e.reflected_light_source == Environment.REFLECTION_SOURCE_SKY,
		"aces":e.tonemap_mode == Environment.TONE_MAPPER_ACES,
		"exposure":e.tonemap_exposure, "white":e.tonemap_white,
		"sun":sun.light_color.to_html(false), "energy":sun.light_energy,
		"elevation":sun.rotation_degrees.x, "azimuth":sun.rotation_degrees.y,
		"angle":sun.light_angular_distance, "shadows":sun.shadow_enabled,
		"atlas":ProjectSettings.get_setting(shadow + "size"),
		"filter":ProjectSettings.get_setting(shadow + "soft_shadow_filter_quality"),
		"distance":sun.directional_shadow_max_distance, "blend":sun.directional_shadow_blend_splits,
		"four_splits":sun.directional_shadow_mode == DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS,
		"split1":sun.directional_shadow_split_1, "split2":sun.directional_shadow_split_2,
		"split3":sun.directional_shadow_split_3, "bias":sun.shadow_bias, "normal_bias":sun.shadow_normal_bias,
		"sdfgi":e.sdfgi_enabled, "cell":e.sdfgi_min_cell_size, "cascades":e.sdfgi_cascades,
		"occlusion":e.sdfgi_use_occlusion, "read_sky":e.sdfgi_read_sky_light,
		"gi_energy":e.sdfgi_energy, "bounce":e.sdfgi_bounce_feedback,
		"ssao":e.ssao_enabled, "radius":e.ssao_radius, "intensity":e.ssao_intensity,
		"ssr":e.ssr_enabled, "steps":e.ssr_max_steps, "tolerance":e.ssr_depth_tolerance,
		"depth_fog":e.fog_enabled and e.fog_mode == Environment.FOG_MODE_DEPTH,
		"begin":e.fog_depth_begin, "end":e.fog_depth_end, "curve":e.fog_depth_curve,
		"density":e.fog_density, "aerial":e.fog_aerial_perspective,
		"vertical":camera.keep_aspect == Camera3D.KEEP_HEIGHT,
		"perspective":camera.projection == Camera3D.PROJECTION_PERSPECTIVE,
		"debanding":get_viewport().use_debanding,
	}


func material(m: Dictionary) -> Material:
	uploads[m.kind] += 1
	if m.kind == "solid":
		return solid
	if m.kind == "water":
		return water
	var paint := StandardMaterial3D.new()
	var c: Array = m.albedo_linear
	var tint := Color(c[0], c[1], c[2], c[3]).linear_to_srgb()
	paint.resource_name = m.name
	paint.albedo_color = tint
	paint.metallic = m.metallic
	paint.roughness = m.roughness
	if paint.shading_mode != BaseMaterial3D.SHADING_MODE_PER_PIXEL or paint.albedo_color != tint \
			or not is_equal_approx(paint.metallic, m.metallic) or not is_equal_approx(paint.roughness, m.roughness):
		return null
	return paint


# Match distant_view.gd's key stride, not its potentially degraded effective stride.
func instance(node: MeshInstance3D, key: Dictionary, configure: bool) -> bool:
	var detail: bool = key.kind != "far" or key.stride == 1
	var gi := GeometryInstance3D.GI_MODE_STATIC if detail else GeometryInstance3D.GI_MODE_DISABLED
	var shadow := GeometryInstance3D.SHADOW_CASTING_SETTING_ON if detail else GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	if configure:
		node.gi_mode = gi
		node.cast_shadow = shadow
	return node.gi_mode == gi and node.cast_shadow == shadow and node.material_override == null
