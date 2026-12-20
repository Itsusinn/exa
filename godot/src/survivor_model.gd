extends "res://src/actor_model.gd"
## Separate wardrobe, shared actor joint coordinates and indexed box builder (cm).
const AID := 1
const CREW := 2
const CREAM := Color("eee2bf")
const JADE := Color("248779")
const PINE := Color("164947")
const OCHRE := Color("d78a32")
const DENIM := Color("354451")
const RUSSET := Color("994a2b")
const GLASS := Color("659699")
const IRON := Color("acb6b5")
const CURL := Color("392627")
const CHESTNUT := Color("763d29")

var _outfits := {}

func outfit(faction: int) -> Dictionary:
	if faction != AID and faction != CREW:
		return {}
	if not _outfits.has(faction):
		_outfits[faction] = _tailor(faction == AID)
	return _outfits[faction]

func _tailor(medic: bool) -> Dictionary:
	_paint.vertex_color_use_as_albedo = true
	_paint.vertex_color_is_srgb = true
	_paint.roughness = 0.85
	if _outfits.is_empty():
		_surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	_jacket(medic)
	var result := {"Torso": _finish()}
	_face(medic)
	result.Head = _finish()
	for side: int in [-1, 1]:
		var label := "Left" if side < 0 else "Right"
		_box(0,-15,0, 15,34,21, CREAM if medic else OCHRE)
		_box(0,-5,0, 17,16,25, JADE if medic else DENIM)
		_box(0,-15,0, 16,4,23, PINE if medic else FLAX)
		_box(0,-30,3, 15.8,10,16, PINE if medic else RUSSET)
		if medic:
			_box(side*8,-5,0, 2,10,10, CREAM)
			_box(side*9,-5,0, 1,6,4, JADE)
		else:
			_box(side*8,-6,0, 2,4,17, OCHRE)
		result[label+"Arm"] = _finish()
		_box(0,-10,0, 14,25,18, JADE if medic else OCHRE)
		_box(0,-19,0, 16,8,21, CREAM if medic else LEATHER)
		_box(0,-16,0, 17,3,22, PINE if medic else BRASS)
		var palm := SKIN if medic else EDGE
		_box(0,-29,0, 14,15,18, palm)
		_box(-side*7,-28,-7, 5,10,7, palm)
		for i in 3:
			_box(0,-25-5*i,-9, 13,3.5,3, Color("ba7954") if medic else LEATHER)
			_box(0,-25-5*i,9, 12,3.5,2, Color("cb8962") if medic else LEATHER)
		result[label+"Forearm"] = _finish()
	_thigh(false)
	result.Leg = _finish()
	_boot(false)
	result.Boot = _finish()
	_far_body(medic)
	result.Distant = _finish()
	return result

# A stepped river drop with a split tip, stitched on the bib and satchel.
func _drop(x: float, y: float, z: float, normal: int) -> void:
	_box(x,y,z, 10,7,2, CREAM)
	_box(x,y+5,z, 6,4,2, CREAM)
	_box(x+1,y+8,z, 3,3,2, CREAM)
	_box(x-2,y,z+normal, 2,4,1, JADE)

func _jacket(medic: bool) -> void:
	_box(0,70,0, 25,9,26, SKIN if medic else Color("ac704d"))
	_box(0,34,0, 46,68,32, CREAM if medic else OCHRE)
	_box(0,65,0, 39,8,35, PINE if medic else RUSSET)
	_box(0,6,0, 47,9,34, LEATHER)
	_box(0,6,-18, 10,7,3, BRASS)
	if medic:
		_box(0,51,0, 46.5,21,33, JADE)
		_box(0,36,-16, 2,52,2, PINE)
		_drop(12,49,-17, -1)
		# Shoulder sling runs from left shoulder to the opposite hip.
		for i in 10:
			_box(-16+3*i,65-6*i,-17.5, 6,6,3.5, EDGE)
		_box(-16,66,0, 6,5,38, EDGE)
		_box(-16,51,17, 6,32,3, EDGE)
		_box(12,7,0, 6,6,38, EDGE)
		_box(-4,24,25, 39,30,18, PINE)
		_box(-4,29,34, 40,17,4, JADE)
		_drop(-5,27,37, 1)
		for x in [-19,11]:
			_box(x,23,36, 4,17,3, EDGE)
			_box(x,18,38, 4,4,2, BRASS)
		for x in [-14,1]:
			_box(x,45,25, 13,12,12, CREAM)
			_box(x,45,31, 7,7,2, FLAX)
			_box(x,45,32, 4,4,1, EDGE)
	else:
		_box(0,27,0, 44,34,34, DENIM)
		for side in [-1,1]:
			_box(side*15,52,0, 6,32,36, DENIM)
			_box(side*15,44,-19, 7,5,3, BRASS)
			_box(side*13,10,-19, 15,15,7, EDGE)
			_box(side*13,15,-23, 16,6,3, LEATHER)
			_box(side*13,13,-25, 3,3,2, BRASS)
		_box(0,31,-18, 23,14,4, STEEL)
		_box(0,36,-20, 24,4,2, FLAX)
		_box(6,40,-19, 3,6,2, RUSSET)
		# Open spanner and screwdriver tucked under a leather tool roll.
		_box(-10,25,20, 5,36,5, IRON)
		_box(-10,42,20, 15,5,6, IRON)
		for x in [-15,-5]:
			_box(x,48,20, 5,8,6, IRON)
		_box(10,26,20, 4,29,4, IRON)
		_box(10,39,20, 8,15,8, RUSSET)
		_box(0,15,23, 42,20,12, LEATHER)
		_box(0,22,29, 43,6,3, EDGE)
		for x in [-17,0,17]:
			_box(x,15,30, 3,18,3, BRASS)

func _face(medic: bool) -> void:
	var hair := CHESTNUT if medic else CURL
	_box(0,21,0, 39,39,37, SKIN if medic else Color("ac704d"))
	_box(0,17,-20, 6,7,5, Color("b37650") if medic else Color("915438"))
	_box(0,9,-19, 10,2,2, LEATHER)
	_box(0,35,0, 42,13,40, hair)
	_box(0,23,15, 42,27,11, hair)
	for side in [-1,1]:
		_box(side*6,10,-19, 3,2,2, LEATHER)
		_box(side*9,21,-19, 9,6,2, Color("fff3da"))
		_box(side*8,21,-20, 5,6,2, SOLE)
		_box(side*10,26,-19, 11,2,3, hair)
		_box(side*20,24,-8, 4,14,10, hair)
		_box(side*20,19,0, 4,8,7, SKIN if medic else Color("ac704d"))
	if medic:
		_box(0,39,0, 44,12,42, CREAM)
		_box(0,35,0, 45,6,43, JADE)
		_box(0,45,0, 35,4,34, CREAM)
		_box(0,33,-23, 40,3,9, PINE)
		_box(0,30,23, 12,10,7, JADE)
		_box(0,26,31, 19,21,13, hair)
		_box(0,13,32, 13,8,10, hair)
	else:
		for x in [-15,-5,5,15]:
			_box(x,42,0, 11,7+(x+15)%3,37, hair)
		_box(0,34,0, 45,7,44, LEATHER)
		_box(0,34,-23, 41,5,5, IRON)
		for side in [-1,1]:
			_box(side*11,35,-24, 18,15,7, SOLE)
			_box(side*11,35,-28, 14,11,3, GLASS)
			_box(side*11-3,37,-30, 5,3,1, CREAM)
			_box(side*22,24,0, 6,19,17, DENIM)
			_box(side*25,23,0, 4,15,13, OCHRE)

func _far_body(medic: bool) -> void:
	_box(0,96,0, 46,68,32, CREAM if medic else OCHRE)
	_box(0,151,0, 40,41,38, SKIN if medic else Color("ac704d"))
	_box(0,153,15, 42,28,12, CHESTNUT if medic else CURL)
	_box(0,140,-20, 11,2,3, LEATHER)
	_box(0,169,0, 44,15,43, CREAM if medic else CURL)
	if medic:
		_box(12,113,-18, 9,11,2, CREAM)
		_box(0,165,-3, 45,6,47, JADE)
		_box(0,154,27, 17,23,16, CHESTNUT)
		_box(0,113,0, 47,21,34, JADE)
		_box(-4,86,26, 39,30,20, PINE)
		_box(-6,107,25, 28,12,12, CREAM)
	else:
		_box(0,165,-24, 40,12,11, SOLE)
		_box(0,88,0, 44,34,34, DENIM)
		_box(0,77,23, 42,20,13, LEATHER)
		_box(-10,100,20, 7,26,6, IRON)
	for side in [-1,1]:
		_box(side*9,151,-20, 6,6,3, SOLE)
		if not medic:
			_box(side*10,165,-30, 14,9,2, GLASS)
			_box(side*23,153,0, 6,16,14, OCHRE)
			_box(side*15,114,-17, 6,33,4, DENIM)
		_box(side*13.5,36,0, 19,52,26, TROUSERS)
		_box(side*13.5,10,-3, 20,20,30, LEATHER)
		_box(side*32,102,0, 16,52,24, JADE if medic else OCHRE)
		_box(side*32,68,-5, 15,18,20, SKIN if medic else LEATHER)
