extends "res://tests/frontier.gd"
## Isolated workshop checkpoint described in the R7 vehicle UI validation report.
## A holds 17 commissions. B has parts, a clear floor in front and a damaged axle behind.

var request := 0

func click(sc, label: String) -> bool:
	await process_frame
	await process_frame
	var item := button(sc,label)
	if item == null:
		print("missing ",label," ",sc.frontier.description.text," ",sc.frontier.feedback.text)
		for child in sc.frontier.buttons.get_children(): print("choice ",child.text)
		return check(false,"expected "+label)
	if item.get_parent() == sc.frontier.buttons:
		sc.frontier.actions.ensure_control_visible(item)
		await process_frame
		if not check(sc.frontier.actions.get_global_rect().has_point(item.get_global_rect().get_center()),"action in view "+label): return false
	return press(sc,label)

func navigate(label: String) -> bool:
	var version: int = b.frontier.version
	if not await click(b,label): return false
	await step()
	return check(b.frontier.version != version and not b.frontier.failure.visible,"navigate "+label)

func submit(label: String, success := true, bag_delta := 1) -> bool:
	# Allow the authority's edit cooldown to elapse before the next valid click.
	var tick: int = b.state.frontier.tick
	if not check(await settle(func(): return b.state.frontier.tick >= tick+7),"authority ready for "+label): return false
	var version: int = b.frontier.version
	var revision: int = b.state.inventory_revision
	if not await click(b,label): return false
	request += 1
	var expected := "车辆请求 #%d  %s" % [request,"成功" if success else "拒绝"]
	check(not b.bridge.frontier_press(version,0),"obsolete command rejected")
	var pending: Dictionary = b.bridge.frontier_panel(b.yaw,b.pitch)
	if not check(pending.feedback.contains("等待车辆回执") and not pending.feedback.contains("成功"),"pending replaces prior result"): return false
	if not check(await settle(func(): return b.frontier.feedback.text.contains(expected)),label+" "+expected): return false
	print("receipt ",b.frontier.feedback.text," ",b.frontier.description.text)
	return check(b.state.inventory_revision==revision+bag_delta,"inventory revision for "+label)

func quantity(sc, id: String) -> int:
	var total := 0
	for item in sc.state.inventory_slots:
		if item.get("item_id") == id: total += item.quantity
	return total

func scenario() -> void:
	a._connect_game(address,"Trader",cert)
	if not check(await settle(func(): return a.state.ready),"trader ready"): return
	b._connect_game(address,"Builder",cert)
	if not check(await settle(func(): return b.state.ready and a.state.loaded_sections == 392 and b.state.loaded_sections == 392),"workshop ready"): return
	for sc in [a,b]:
		activate(sc)
		sc.yaw = 0.0
	a.pitch = 0.0
	b.pitch = -0.5
	for i in 6: await step(1.0/30.0)
	key(a,KEY_V)
	key(b,KEY_V)
	await step()
	print("workshop ",a.state.body_position," ",b.state.body_position," ",a.frontier.description.text," ",b.frontier.description.text)
	if not await click(a,"与居民交谈"): return
	if not check(await settle(func(): return button(a,"木板 × 3 换 绷带 × 1") != null),"funded offer"): return
	var revision: int = a.state.inventory_revision
	var bandages := quantity(a,"exa:bandage")
	var planks := quantity(a,"exa:plank")
	if not await click(a,"木板 × 3 换 绷带 × 1"): return
	if not check(await settle(func(): return a.frontier.feedback.text.contains("居民 #2  成功")),"trade receipt"): return
	check(a.state.inventory_revision==revision+1 and quantity(a,"exa:bandage")==bandages+1 and quantity(a,"exa:plank")==planks-3,"exact trade debit and credit")
	check(a.frontier.tracking.text.contains("共 17 项") and a.frontier.tracking.text.count("\n")==16,"full first tracking page")
	print("trade ",a.frontier.feedback.text," planks ",planks," -> ",quantity(a,"exa:plank")," bandages ",bandages," -> ",quantity(a,"exa:bandage"))
	await photo(root,"trade")
	var old: int = a.frontier.version
	if not await click(a,"下一页"): return
	if not check(await settle(func(): return a.frontier.feedback.text.contains("追踪 #1  已更新") and button(a,"下一页")==null and a.frontier.tracking.text.count("\n")==1),"exclusive tail and matching page receipt"): return
	check(a.frontier.tracking.text.contains("(280, 7,") and a.frontier.tracking.text.contains("共 17 项"),"tail is the seventeenth resident")
	check(not a.bridge.frontier_press(old,0) and a.frontier.feedback.text.contains("居民 #2  成功") and b.frontier.tracking.text.contains("共 0 项"),"old page retired and private streams independent")
	print("tail ",a.frontier.tracking.text," ",a.frontier.feedback.text)
	await photo(root,"tail")
	if not await click(a,"刷新首页"): return
	if not check(await settle(func(): return a.frontier.feedback.text.contains("追踪 #2  已更新") and button(a,"下一页")!=null and a.frontier.tracking.text.count("\n")==16),"first page restored with second receipt"): return
	check(a.frontier.tracking.text.contains("(24, 7,") and not a.frontier.tracking.text.contains("(280, 7,"),"restored original first page")
	print("restored ",a.frontier.feedback.text," ",a.frontier.tracking.text)
	await photo(viewport,"placement")
	if not await submit("放置车架 · 背包 10"): return
	check(b.frontier.description.text.contains("车辆 #2 v1") and b.state.inventory_slots[9].is_empty(),"new vehicle and exact frame source")
	if not await navigate("装配与维护"): return
	await photo(viewport,"assembly")
	for label in ["安装前轴 · 背包 11 轮轴","安装后轴 · 背包 12 轮轴","安装车座 · 背包 13 驾驶座","安装动力机 · 背包 14 动力机","安装货箱 · 背包 15 货箱","加燃料 · 背包 16 木板"]:
		if not await submit(label): return
	check(b.frontier.description.text.contains("车辆 #2 v7") and b.frontier.description.text.contains("60000000 /") and b.state.inventory_slots[15].quantity==2,"all mounts and exact fuel debit")
	if not await submit("拆除动力机",false,0): return
	check(b.frontier.description.text.contains("车辆 #2 v7"),"rejected removal preserved vehicle version")
	await photo(viewport,"refused")
	if not await navigate("返回车辆") or not await navigate("货箱 0/9"): return
	await photo(viewport,"slots")
	if not await navigate("货箱 9 · 空"): return
	if not await submit("存入 · 背包 16 木板 × 2"): return
	check(b.frontier.description.text.contains("货箱 9  ·  木板 × 2") and b.state.inventory_slots[15].is_empty(),"deposit retains exact cargo hole")
	await photo(viewport,"cargo")
	if not await submit("取出 × 1"): return
	check(b.frontier.description.text.contains("货箱 9  ·  木板 × 1") and quantity(b,"exa:plank")==1,"partial withdrawal")
	if not await submit("取出 × 1"): return
	check(b.frontier.description.text.contains("货箱 9  ·  空") and quantity(b,"exa:plank")==2,"empty after withdrawal")
	await photo(viewport,"empty")
	if not await navigate("返回货箱") or not await navigate("返回车辆") or not await navigate("装配与维护"): return
	if not await submit("拆除货箱"): return
	check(quantity(b,"exa:vehicle/cargo_box")==1,"removed part returned")
	if not await navigate("丢弃燃料…"): return
	await photo(viewport,"confirm")
	if not await navigate("取消"): return
	check(b.frontier.description.text.contains("60000000 /"),"cancel preserves fuel")
	if not await navigate("丢弃燃料…") or not await submit("确认丢弃",true,0): return
	if not await submit("拆除动力机"): return
	if not await navigate("返回车辆") or not await submit("结束检查",true,0): return
	key(b,KEY_ESCAPE)
	activate(b)
	b.yaw = PI
	b.pitch = -0.4
	for i in 6: await step(1.0/30.0)
	key(b,KEY_V)
	await step()
	if not await submit("检查车辆",true,0) or not await navigate("装配与维护"): return
	check(b.frontier.description.text.contains("后轴 85"),"damaged vehicle selected")
	await photo(viewport,"damage")
	if not await submit("维修后轴 · 背包 17 废金属"): return
	check(b.frontier.description.text.contains("后轴 100") and b.state.inventory_slots[16].is_empty(),"repair consumed correct source")
	await photo(viewport,"repaired")
	if not await submit("拆除后轴") or not await submit("收回车架"): return
	check(quantity(b,"exa:vehicle/frame")==1 and not b.frontier.vehicles.has(1),"empty frame recovered and retired")
	for sc in [a,b]:
		check(sc.get_viewport().get_visible_rect().encloses(sc.frontier.panel.get_global_rect()),"panel within viewport")
