extends RefCounted
## Presentation only. Never use a translated label as an item key or edit the snapshot.
const BLOCK_NAMES := {
	"exa:road/step":"碎石台阶", "exa:road/landing":"碎石半板",
	"exa:furniture/bed":"床", "exa:furniture/chair":"椅子", "exa:furniture/table":"桌子", "exa:furniture/cabinet":"橱柜",
	"exa:furniture/medical_cabinet":"医疗柜", "exa:furniture/shelf":"货架", "exa:furniture/toolbox":"工具箱",
	"exa:grass":"草方块", "exa:dirt":"泥土", "exa:stone":"石块", "exa:wood":"原木",
	"exa:leaves":"树叶", "exa:plank":"木板", "exa:chest":"箱子", "exa:sand":"沙子",
	"exa:sandstone":"砂岩", "exa:gravel":"砾石", "exa:clay":"黏土", "exa:snow":"雪块",
	"exa:ice":"冰块", "exa:moss_stone":"苔石", "exa:basalt":"玄武岩",
	"exa:birch_wood":"白桦原木", "exa:birch_leaves":"白桦树叶",
	"exa:pine_wood":"松木", "exa:pine_leaves":"松针叶",
	"exa:coal_ore":"煤矿石", "exa:iron_ore":"铁矿石", "exa:copper_ore":"铜矿石",
}
const EQUIPMENT_NAMES := {
	"exa:column":"蒸馏塔", "exa:reflux_column":"回流蒸馏塔", "exa:condenser":"冷凝器",
	"exa:reboiler":"再沸器", "exa:tee":"回流三通", "exa:tank":"储罐", "exa:pipe":"管道",
	"exa:pump":"泵", "exa:valve":"阀门", "exa:vessel":"密闭罐",
	"exa:heat_exchanger":"双流换热器", "exa:pipe_rack":"管架",
	"exa:utility/generator":"燃料发电机", "exa:utility/cable":"电缆",
	"exa:utility/intake":"取水机", "exa:utility/purifier":"净水器",
}
const SUPPLY_NAMES := {
	"exa:vehicle/frame":"车架", "exa:vehicle/axle":"轮轴", "exa:vehicle/seat":"驾驶座",
	"exa:vehicle/engine":"动力机", "exa:vehicle/cargo_box":"货箱",
	"exa:bandage":"绷带", "exa:berries":"野果", "exa:drinking_water":"饮用水", "exa:ration":"口粮",
	"exa:field_supplies":"野外补给", "exa:supplies":"补给品", "exa:craft/cloth":"布料", "exa:craft/scrap":"废金属",
}
const TOOL_NAMES := {"exa:crowbar":"撬棍", "exa:craft/stone_knife":"石刀", "exa:craft/stone_hammer":"石锤"}
const GROUPS := {"方块":BLOCK_NAMES, "设备":EQUIPMENT_NAMES, "工具":TOOL_NAMES, "补给":SUPPLY_NAMES}

static func category(stack: Dictionary) -> String:
	var id: String = stack.get("item_id", "")
	for group in GROUPS:
		if GROUPS[group].has(id): return group
	return "其他"

static func item_name(stack: Dictionary) -> String:
	var id: String = stack.get("item_id", "")
	var group := category(stack)
	if GROUPS.has(group): return GROUPS[group][id]
	var original := str(stack.get("name", "")).strip_edges()
	if original.is_empty(): original = id if not id.is_empty() else "未知物品"
	return original.replace("\n", " ").replace("\r", " ").replace("\t", " ")

static func measure(value: int, unit: String) -> String:
	# Grams and millilitres are integers. Retain every significant digit.
	return String.num(value / 1000.0, 3).trim_suffix(".0") + " " + unit

static func reading(stack: Dictionary, key: String, unit: String) -> String:
	var value := int(stack.get(key, 0))
	return measure(value, unit) if value > 0 else "未知"
