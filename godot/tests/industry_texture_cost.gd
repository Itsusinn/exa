extends SceneTree
## Keep this script independent of the gallery and its transitive preloads.
## A new process measures each selected set in isolation.
func _initialize() -> void:
	call_deferred("run")

func run() -> void:
	var maps := ["metal_normal","metal_roughness","paint_normal","paint_roughness"]
	if preload("res://src/app_config.gd").environment("V5") != "0":
		maps = ["steel_grain","steel_wear","brass_grain","brass_wear",
			"cast_grain","cast_wear","paint_normal","enamel_wear"]
	var textures: Array[NoiseTexture2D] = []
	var start := Time.get_ticks_usec()
	for name in maps:
		textures.append(load("res://materials/industry/"+name+".tres"))
	var loaded := Time.get_ticks_usec()
	while textures.any(func(t): return t.get_image() == null):
		if Time.get_ticks_usec()-start > 10000000:
			push_error("Noise textures did not finish")
			quit(1)
			return
		await process_frame
	var ready := Time.get_ticks_usec()
	var bytes := 0
	for texture in textures: bytes += texture.get_image().get_data_size()
	print("maps=",maps.size()," sync_us=",loaded-start," ready_us=",ready-start," image_bytes=",bytes)
	quit()
