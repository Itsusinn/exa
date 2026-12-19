extends SceneTree
## Run once with defaults and once with EXA_V5=0 to exercise startup selection.
const Materials = preload("res://src/industry_materials.gd")
var failed := false

func check(ok: bool, message: String) -> void:
	if not ok:
		push_error(message)
		failed = true

func state(m: StandardMaterial3D) -> Array:
	return [m.resource_name,m.albedo_color,m.metallic,m.clearcoat_enabled,m.clearcoat,
		m.clearcoat_roughness,m.roughness,m.normal_enabled,m.normal_texture,m.normal_scale,
		m.roughness_texture,m.roughness_texture_channel,m.uv1_triplanar,m.uv1_world_triplanar,
		m.uv1_triplanar_sharpness,m.uv1_scale,m.texture_filter]

func _initialize() -> void:
	var library := Materials.new()
	var v5 := preload("res://src/app_config.gd").environment("V5") != "0"
	var pairs := {
		"Brushed stainless":[Materials.SteelGrain,Materials.SteelWear],
		"Safety_brass":[Materials.BrassGrain,Materials.BrassWear],
		"Cast_graphite":[Materials.CastGrain,Materials.CastWear],
		"Warm_process":[Materials.PaintNormal,Materials.EnamelWear],
		"Cool_process":[Materials.PaintNormal,Materials.EnamelWear],
		"Marine_enamel":[Materials.PaintNormal,Materials.EnamelWear],
	}
	var wear_maps := {}
	for label: String in pairs:
		var source := StandardMaterial3D.new()
		source.resource_name = label
		var metal := label.replace(" ","_") in Materials.METALS
		source.metallic = 1.0 if metal else 0.0
		source.clearcoat_enabled = not metal
		source.albedo_color = Color.ORANGE if label == "Warm_process" else Color.STEEL_BLUE
		source.roughness = 0.38
		source.uv1_scale = Vector3(2,3,4)
		var before := state(source)
		var finish := library.resolve(source) as StandardMaterial3D
		check(finish != source and library.resolve(source) == finish,label+" copy reused")
		var active := state(finish)
		check(active.slice(0,6) == before.slice(0,6),label+" identity, tint, metal and coat")
		var expected: Array = pairs[label]
		if not v5:
			expected = [Materials.MetalNormal,Materials.MetalRoughness] if metal else [Materials.PaintNormal,Materials.PaintRoughness]
		check([finish.normal_texture,finish.roughness_texture] == expected,label+" startup texture selection")
		check(finish.uv1_world_triplanar and finish.uv1_scale == Vector3.ONE*4.0,label+" world scale")
		wear_maps[finish.roughness_texture] = true
		var other := Materials.new().resolve(source) as StandardMaterial3D
		check(other != finish and state(other) == active,label+" separate caches share textures")
		library.set_surface_detail(false)
		check(state(finish) == before,label+" detail off")
		library.set_surface_detail(true)
		check(library.resolve(source) == finish and state(finish) == active,label+" reversible detail")
		check(state(source) == before,label+" source immutable")
	check(wear_maps.size() == (4 if v5 else 2),"distinct roughness profiles")
	check(Materials.SteelGrain.width < Materials.BrassGrain.width and Materials.BrassGrain.width < Materials.CastGrain.width,"grain aspect ordering")
	var untouched := StandardMaterial3D.new()
	untouched.resource_name = "Gauge_porcelain"
	check(library.resolve(untouched) == untouched,"unlisted finish preserved")
	untouched.resource_name = "Safety_brass"
	untouched.albedo_texture = GradientTexture2D.new()
	check(library.resolve(untouched) == untouched and library.cached_materials.size() == pairs.size(),"authored textures bypass cache")
	print("GODOT_INDUSTRY_MATERIALS_V5_RESULT=","FAIL" if failed else "PASS")
	quit(1 if failed else 0)
