extends RefCounted
## Slow path at milestones. Rust audits the disjoint cut independently after exit.
static func key(p: Vector3i) -> Array:
	return [p.x,p.y,p.z]

static func at_plan(s: Node) -> bool:
	var plan: Dictionary = s.distant.snapshot
	var p: Vector3 = s.state.body_position
	return plan.get("epoch",0)>0 and plan.epoch==s.bridge.distant_epoch() \
		and plan.generation==s.state.generation and plan.center==Vector2i(floori(p.x/16.0),floori(p.z/16.0))

static func guard(s: Node) -> bool:
	var c: Vector2i = s.distant.snapshot.center
	for x in range(c.x-4,c.x+5):
		for z in range(c.y-4,c.y+5):
			if s.distant.near_counts.get(Vector2i(x,z),0)!=8 and not s.distant.active.has(Vector3i(16*x,1,16*z)):
				return false
	return true

static func snapshot(s: Node) -> Dictionary:
	var d: Node = s.distant
	var plan: Dictionary = d.snapshot
	var live: Dictionary = s.bridge.distant_state()
	var proof := {"roots":[],"sections":[],"nodes":[],"wanted":[],"fallback":d.fallback.size(),
		"pending":live.pending,"ready":live.ready,"in_flight":live.in_flight,"active":d.active.size(),
		"epoch":live.epoch,"generation":live.generation,"center":[live.center.x,live.center.y],
		"near_visible":[],"near_hidden":[],"received":0,"current":0,"error":live.error}
	if live.epoch!=plan.epoch or live.generation!=plan.generation or live.center!=plan.center \
			or live.wanted.size()!=d.wanted.size() or live.roots.size()!=d.root_keys.size():
		proof.error = "unprocessed plan"
		return proof
	for k: Vector3i in live.roots:
		if not d.root_keys.has(k): proof.error = "root plan"
		proof.roots.append(key(k))
	var cols := {}
	for p: Vector3i in s.terrain_uploaded:
		if s.terrain_pending.has(p) or not s.bridge.has_chunk(p): continue
		proof.sections.append(key(p))
		var k := Vector3i(p.x,1,p.z)
		cols[k] = cols.get(k,0)+1
	for p: Vector3i in s.terrain_nodes:
		var visible: bool = s.terrain_nodes[p].is_visible_in_tree()
		if visible==d.active.has(Vector3i(p.x,1,p.z)): proof.error = "handoff"
		(proof.near_visible if visible else proof.near_hidden).append(key(p))
	var covered := {}
	for k: Vector3i in cols:
		if cols[k]==8: covered[k] = true
	for k: Vector3i in d.nodes:
		var v: Dictionary = d.versions[k]
		var visible: bool = d.nodes[k].is_visible_in_tree()
		if visible!=d.active.has(k) or (v.vertices>0 and d.nodes[k].mesh==null): proof.error = "visibility"
		if visible: covered[k] = true
		proof.nodes.append([k.x,k.y,k.z,v.revision,v.mesh_revision,v.vertices,visible])
	var raw := {}
	for t in live.tiles: raw[t.key] = t
	for k: Vector3i in live.wanted:
		if not d.wanted.has(k): proof.error = "wanted plan"
		var t: Dictionary = raw.get(k,{})
		var cached: Dictionary = d.raw_tiles.get(k,{})
		var v: Dictionary = d.versions.get(k,{})
		var rev: int = t.get("revision",-1)
		var mesh: int = t.get("mesh_revision",-1)
		proof.wanted.append([k.x,k.y,k.z,rev,mesh,cached.get("revision",-1),cached.get("mesh_revision",-1)])
		if mesh<0: continue
		proof.received += 1
		if v.get("mesh_revision",-1)==mesh and v.revision==rev and cached.get("mesh_revision",-1)==mesh and cached.revision==rev:
			proof.current += 1
	for stride in [1,2,4,8,16]:
		var parents := {}
		for k: Vector3i in covered:
			if k.y!=stride: continue
			var p: Vector3i = d.coverage.parent_key(k)
			parents[p] = parents.get(p,0)+1
		for p: Vector3i in parents:
			if parents[p]==4: covered[p] = true
	proof.covered = 0
	for k: Vector3i in live.roots:
		if covered.has(k): proof.covered += 1
	proof.full = proof.covered==81 and proof.sections.size()==392 and guard(s) and proof.current==live.wanted.size() \
		and proof.current>0 and live.pending+live.in_flight+live.ready==0 and proof.fallback==0
	return proof
