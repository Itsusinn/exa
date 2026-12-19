extends "res://tests/streaming_performance.gd"
## A fixed high observation point, then two visual-only stress fixtures
## and a forest site. The local server and distant stream remain live.
const Gallery = preload("res://tests/industry_models.gd")

func sample(name: String) -> void:
	begin()
	for i in 120: await frame()
	begin()
	for i in 360: await frame()
	finish(name)
	check(near_ready() and phase.distant.finest_guard_ready and phase.viewport_gpu.p50_ms>0,name+" missing coverage or GPU samples")
	await RenderingServer.frame_post_draw
	var image := root.get_texture().get_image()
	check(image.save_png(folder.path_join(name+".png"))==OK,name+" screenshot")

func route() -> void:
	scene.pitch = -0.2
	scene.yaw = 0
	var site := Vector3(64.5,110,32.5)
	if not await settle("guard",site,true): return
	await sample("vista")
	var fixture := Node3D.new()
	scene.add_child(fixture)
	var library := preload("res://src/industry_models.gd").new()
	var kinds := [0,4,5,9,10,2]
	for i in 24:
		var model := MeshInstance3D.new()
		var layout := scene.bridge.equipment_model_layout(Gallery.input(kinds[i%6]))
		model.mesh = library.build(layout)
		check(model.mesh.get_surface_count()>0,"empty device")
		model.position = site+Vector3((i%6)*3-8.5,-1+floorf(i/6.0)*1.5,-8-floorf(i/6.0)*4)
		fixture.add_child(model)
	report.devices = fixture.get_child_count()
	check(report.devices==24,"missing device fixture")
	scene.pitch = -0.04
	await sample("industry")
	fixture.queue_free()
	fixture = Node3D.new()
	scene.add_child(fixture)
	for i in 32:
		var node := preload("res://src/actor_visual.gd").new()
		fixture.add_child(node)
		var pos := site+Vector3((i%8)*1.45-5.075,0.75*floorf(i/8.0),-6-2*floorf(i/8.0))
		actors.append({"node":node,"x":pos.x,"data":{"id":100+i,"kind":i%2,"hp":10,"yaw":PI,"position":pos}})
	report.actors = fixture.get_child_count()
	check(report.actors==32,"missing actor fixture")
	await sample("characters")
	actors.clear()
	fixture.queue_free()
	scene.pitch = -0.24
	if not await settle("forest_guard",Vector3(-191.5,37,11.5),true): return
	await sample("forest")
	check(phase.vegetation.instances>0 and phase.vegetation.batches>0,"missing forest vegetation")
