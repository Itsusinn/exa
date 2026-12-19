extends RefCounted
## Session-owned copies of the imported finishes. World triplanar projection
## keeps the physical detail scale independent of vessel diameter/height/UVs.
const MetalNormal = preload("res://materials/industry/metal_normal.tres")
const MetalRoughness = preload("res://materials/industry/metal_roughness.tres")
const PaintNormal = preload("res://materials/industry/paint_normal.tres")
const PaintRoughness = preload("res://materials/industry/paint_roughness.tres")
const DETAIL_SCALE := Vector3(4.0,4.0,4.0) # One tile per 0.25 world metres.
const METALS := ["Brushed_stainless","Safety_brass"]
const PAINTS := ["Cool_process","Warm_process","Marine_enamel","Cast_graphite"]
# NoiseTexture2D builds these shared, seamless mip chains asynchronously.
# In a 25 cm tile the 64×512 steel grain stretches along U by 8×, brass by
# 4×. This shapes highlight breakup without changing the glTF BRDF or tint.
const SteelGrain = preload("res://materials/industry/steel_grain.tres")
const BrassGrain = preload("res://materials/industry/brass_grain.tres")
const CastGrain = preload("res://materials/industry/cast_grain.tres")
const SteelWear = preload("res://materials/industry/steel_wear.tres")
const BrassWear = preload("res://materials/industry/brass_wear.tres")
const CastWear = preload("res://materials/industry/cast_wear.tres")
const EnamelWear = preload("res://materials/industry/enamel_wear.tres")
var v5_enabled := preload("res://src/app_config.gd").environment("V5") != "0"
var surface_detail_enabled := true
var cached_materials: Dictionary = {}

func resolve(source: Material) -> Material:
	var base := source as StandardMaterial3D
	if base == null: return source
	if cached_materials.has(source): return cached_materials[source]
	var name := source.resource_name.replace(" ","_")
	if name not in METALS and name not in PAINTS: return source
	# Leave future textured authored finishes intact: world triplanar changes all
	# UV1 sampling, and this finite layer is for the existing scalar finishes.
	for slot in range(BaseMaterial3D.TEXTURE_MAX):
		if base.get_texture(slot) != null: return source
	var finish := source.duplicate() as StandardMaterial3D
	finish.resource_name = source.resource_name
	cached_materials[source] = finish
	_apply(base,finish)
	return finish

func set_surface_detail(enabled: bool) -> void:
	if surface_detail_enabled == enabled: return
	surface_detail_enabled = enabled
	# Existing device meshes share these owned copies; no geometry rebuild and
	# no imported resource mutation are needed for a development comparison.
	for source: StandardMaterial3D in cached_materials:
		_apply(source,cached_materials[source])

func _apply(source: StandardMaterial3D, finish: StandardMaterial3D) -> void:
	if not surface_detail_enabled:
		finish.normal_enabled = source.normal_enabled
		finish.normal_texture = source.normal_texture
		finish.normal_scale = source.normal_scale
		finish.roughness = source.roughness
		finish.roughness_texture = source.roughness_texture
		finish.roughness_texture_channel = source.roughness_texture_channel
		finish.uv1_triplanar = source.uv1_triplanar
		finish.uv1_world_triplanar = source.uv1_world_triplanar
		finish.uv1_triplanar_sharpness = source.uv1_triplanar_sharpness
		finish.uv1_scale = source.uv1_scale
		finish.texture_filter = source.texture_filter
		return
	var name := source.resource_name.replace(" ","_")
	var metal := name in METALS
	finish.normal_enabled = true
	if not v5_enabled:
		if metal:
			_texture_pair(source,finish,MetalNormal,MetalRoughness,0.16,0.92)
		else:
			_texture_pair(source,finish,PaintNormal,PaintRoughness,0.10,0.95)
	else:
		match name:
			"Brushed_stainless": _texture_pair(source,finish,SteelGrain,SteelWear,0.21,0.80)
			"Safety_brass": _texture_pair(source,finish,BrassGrain,BrassWear,0.17,0.76)
			"Cast_graphite": _texture_pair(source,finish,CastGrain,CastWear,0.28,0.85)
			_: _texture_pair(source,finish,PaintNormal,EnamelWear,0.12,0.84)
	finish.roughness_texture_channel = BaseMaterial3D.TEXTURE_CHANNEL_RED
	finish.uv1_triplanar = true
	finish.uv1_world_triplanar = true
	finish.uv1_triplanar_sharpness = 4.0
	finish.uv1_scale = DETAIL_SCALE
	finish.texture_filter = BaseMaterial3D.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS_ANISOTROPIC

func _texture_pair(source: StandardMaterial3D, finish: StandardMaterial3D, grain: Texture2D, wear: Texture2D, strength: float, midpoint: float) -> void:
	finish.normal_texture = grain
	finish.normal_scale = strength
	finish.roughness_texture = wear
	# Anchor the middle of each ramp at the authored roughness. Low tails
	# polish small patches, high tails scatter highlights like residue.
	finish.roughness = minf(source.roughness/midpoint,1.0)
