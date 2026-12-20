extends "res://src/actor_model.gd"
## The seated jacket keeps the player's collar and harness, with a flat back
## against the cushion. Split the walking boot into a shin and a level shoe.
var jacket: ArrayMesh
var hips: ArrayMesh
var shin: ArrayMesh
var shoe: ArrayMesh

func _init() -> void:
	_paint.vertex_color_use_as_albedo = true
	_paint.vertex_color_is_srgb = true
	_paint.roughness = 0.85
	_surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	_torso(false)
	_box(0, 65, -1, 44, 10, 38, Color("a34c2d"))
	_box(0, 67, -2, 45, 6, 39, AMBER)
	_box(-6, 58, -18, 10, 10, 6, AMBER)
	_box(0, 37, 22, 36, 39, 6, EDGE)
	jacket = _finish()
	_box(0, 47, 0, 42, 15, 29, TROUSERS)
	hips = _finish()
	_box(0, -7, 0, 16, 19, 17, TROUSERS)
	_box(0, -18, 0, 16, 15, 17, LEATHER)
	_box(0, -12, 0, 17, 5, 18, EDGE)
	shin = _finish()
	_box(0, -1, -2, 17, 9, 21, LEATHER)
	_box(0, -6, -2, 18, 4, 23, SOLE)
	_box(0, -1, -12, 16, 6, 4, STEEL)
	shoe = _finish()
