extends "res://tests/scene_performance.gd"
## Compare presets at the same live forest site in opposite orders.
## Keep this separate from the high-only benchmarks.
const Quality = preload("res://src/quality.gd")

func route() -> void:
	scene.pitch = -0.24
	scene.yaw = 0
	var site := Vector3(-191.5,37,11.5)
	if not await settle("forest_guard",site,true): return
	# Show whether re-enabling GI after low produces the same picture as
	# arriving at this site with the startup preset still active.
	await sample("arrival_high")
	var reference: int = phase.vegetation.instances
	if "--hold-high" in OS.get_cmdline_user_args():
		for i in 8:
			await sample("hold_%d"%i)
			check(phase.preset==2 and phase.sdfgi and phase.vegetation.instances==reference,"constant high control")
		await sample("return_high")
		return
	for pass_index in 2:
		for i in (range(4) if pass_index==0 else range(3,-1,-1)):
			var preset: String = Quality.NAMES[i]
			scene.hud.menu.set_quality(preset)
			await sample("%s_%d"%[preset,pass_index+1])
			check(phase.preset==i and phase.sdfgi==(i!=0) and phase.msaa==[0,1,2,2][i],"AA and GI "+preset)
			check(phase.shadow_distance==Quality.DISTANCES[i] and scene.hud.menu.particles.selected==Quality.PRESETS[preset].particles,"shadow and particle preset "+preset)
			check(scene.state.body_position.distance_to(site)<0.1 and phase.vegetation.instances>0,"stationary forest")
			check(reference==phase.vegetation.instances,"preset changed vegetation load")
	scene.hud.menu.set_quality("high")
	await sample("return_high")
	check(phase.preset==2 and phase.sdfgi and phase.msaa==Viewport.MSAA_4X and phase.vegetation.instances==reference,"return to high")
