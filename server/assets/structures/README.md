# 结构资源

`definitions.json`、`templates.json` 和 `loot.json` 由 `server/src/voxel/structures.rs` 嵌入；单人和独立服务端使用同一份资源。修改后重新构建 Rust 服务端及扩展。没有运行时热加载，也不读取 Minecraft NBT。

## 添加结构

1. 在 `templates.json` 添加命名模板。`fills` 按列表顺序覆盖，`from` / `to` 是包含端点的本地 `[x,y,z]`；`block` 使用 `exa_protocol::BLOCK_IDS` 中的稳定名称。显式 `game:air` 用于门窗与内部空间；未被填充指令覆盖的位置保持整地后的状态。
2. 在 `definitions.json` 的 `structures` 中添加唯一 `id`，设置非零 `weight`、`biomes`、`max_slope`、`max_distance_from_center` 和 `pieces`。
3. 每个 piece 在同一结构内有唯一 `id`，`offset` 是相对中心的 `[x,z]`，`rotation` 为 0–3 次 90° 旋转，变换为 `[x,z] -> [-z,x]`。模板池中的各项包含 `template` 引用和非零 `weight`。所有 piece 共享结构地坪，模板 y=0 对应地坪表面；结构整体还会按种子旋转。
4. 执行 `cargo test -p exa-server --jobs 2 voxel::terrain::structures`、`just check`、`just test` 和 `just godot-structures`，检查入口、跨区块拼接、种子分布、保存与截图。新增结构时同步调整测试的类型覆盖，不删除已有回归。

## 参数与限制

| 字段 | 当前支持范围 |
| --- | --- |
| `version` | 1，结构资源模式版本，不是世界存档版本 |
| `placement.spacing` | 8–128，单位为 16 格区块 |
| `placement.separation` | 4 至 spacing−1；相邻区域沿分隔方向的锚点间隔至少为 separation+1 个区块 |
| `placement.salt` | u64；参与区域锚点散列 |
| `biomes` | grassland、forest、taiga、desert、wetland、snow |
| `terrain_adaptation` | terrace；在自然地形和树木之后处理，结构内部整平，外缘 4 格渐变 |
| `max_slope` | 0–12；整片范围内 5×5 个地表采样点的最高与最低差 |
| `max_distance_from_center` | 8–32；模板变换后必须落在半径减 4 的方形内部，并保持相邻结构不重叠 |
| 结构/模板池 `weight` | 1–100；按确定性整数散列进行加权选择 |
| 模板填充坐标 | X/Z 为 −32 至 32；Y 为 0–24 |

每结构最多 64 个 piece，每个池最多 32 项，每模板最多 256 次填充；不支持嵌套模板池、递归 jigsaw 或角色生成。普通 `fills` 禁止写入箱子和储物家具，二者必须使用独立锚点。其他非法字段、缺失模板、未知方块或越界也会在接受会话前报错。

## 小镇布局

`town_layout.rs` 在 192×192 格规划单元内选择边长 97–159 的奇数方形。三格宽主街贯穿小镇，分支从主街两侧接出，保留 3–6 个出口。每镇至少有一栋住宅、一间杂货店、一间诊所和一座仓库。主街或所有支路选址失败、可用地块不足 8 个时放弃整镇。整镇避开村庄和城堡的完整整地范围、出生搜索范围与升级时的旧探索列。

门槛在模板局部 `[0,0,4]`，门廊延伸到 Z=6，Z=7 是同高的临街格。住宅和诊所宽 11 格，杂货店和仓库宽 13 格，纵向均为 −5 至 6。住宅、杂货店、诊所复用村庄同名模板及锚点，仓库独用 `warehouse` 模板和定义顶层同名锚点组。抽取按种子、房屋原点、用途模板和锚点区分，同名房屋不共用库存。原村庄与城堡的抽取键不变。

世界 v25 保存规则 1、三个嵌入 JSON 文件的内容标识（忽略 CR）、旧列集合及其校验值和每座已开始小镇的道路、出口、地块与朝向。修改资源即使只改空白也可能改变标识。调整规划、资源或抽取规则时应保留对应版本或提供显式迁移，不能悄悄用新模板续建。本版遇标识不符拒载。测试见 `server/src/voxel/town_tests.rs` 和 `godot/tests/town.gd`。

## 村庄布局

默认种子和选址沿用原方案。村庄中心是井，入口在局部正 Z 端，先沿碎石支路经过木柱，再沿井的两侧走到住宅和商铺。各屋门廊在模板正 Z，南侧两间随地块转半圈。以下位置为整村旋转前的 `[x,z]`，箱子和站位都比地坪高一格。

| 地块 | 模板与用途 | 箱子 | 推荐站位 |
| --- | --- | --- | --- |
| north_west | cottage 厨房住宅 | pantry `[-13,-9]`，沿用四抽 | `[-11,-9]`，向右两格 `[-9,-9]` 可短休获得庇护 |
| north_east | hall 卧室住宅 | bedside `[9,-9]`，一抽食水 | `[11,-9]` |
| south_west | grocer 杂货店 | dry_goods `[-9,10]`、bottles `[-13,10]`，各抽一次 | `[-11,10]` |
| south_east | clinic 诊所 | dressings `[13,10]`，抽一次 | `[11,10]` |

杂货店两种货物分箱，诊所单独用药品表。各表只有一种物品，首次完整生成的数量下限由表项保证，无须检查已生成的邻列。床、桌、椅使用单格填充。厨房的橱柜在 `[-9,-13]`，杂货店两架货架在 `[-9,13]`、`[-13,13]`，诊所医疗柜在 `[13,13]`，均另抽一次对应物资。城堡主楼一层工具箱 `[2,-9]` 抽一把撬棍，货架 `[4,-9]` 抽一次食水。不要用黏土铺室内地板或雨棚，地表装饰会在上方生成芦苇。

## 储藏箱和战利品

在 piece 的可选 `containers` 数组中添加锚点，每个 piece 最多 8 个。村庄的 `north_west` 提供了一个实例。结构、piece、锚点和战利品表的 ID 由 1–64 个小写 ASCII 字母、数字、下划线或连字符组成，各自在所属范围内唯一。

- `block` 缺省为 `game:chest`。也可写 `game:furniture/cabinet`、`shelf`、`medical_cabinet` 或 `toolbox`（均带 `game:furniture/` 前缀）。家具默认朝正 Z，后缀 `_nx`、`_nz`、`_px` 对应负 X、负 Z、正 X，随 piece 和整座结构旋转。
- `at` 是模板本地坐标，Y 为 1–24。所有候选模板在该格最后一次填充都必须是空气，正下方是实心地板。锚点随 piece 和整座结构旋转，不能与其他锚点重合，也其他 piece 不能填充锚点位置，后续 piece 也不能覆盖支撑地板。先绘制的庭院地坪可由房屋地板覆盖。
- `table` 引用 [loot.json](loot.json) 的表 ID，`rolls` 为 1–24。最多 128 张表，每表 1–64 项，`weight` 为 1–10000 的整数。每抽按权重选一项，`kind` 为 `empty` 时本抽无物品，为 `table` 时沿 `id` 进入子表，含根表最多 8 层。拒绝循环和缺失引用。
- `item` 项用注册表中的稳定 `id`，`quantity` 是闭区间，最少 1，最多为该物品的堆叠上限。工具必须为单件，且指定 `durability` 闭区间，范围为 1 到定义上限。普通物品不带耐久。同种普通物品合并，工具各占一格。最大单抽数量乘抽数不得超过箱内单堆上限 999。

种子、结构中心和地坪、结构 / piece / 锚点 ID、抽取序号决定每抽。工具 UUIDv8 还编码精确世界坐标和抽取序号。远景只画方块。首次权威生成所属列时，服务端一起提交地形和实际库存。保存的是箱子状态，包括已搜空的状态，读档不会重抽。调整表项顺序、权重或锚点只影响未探索列。运行 `cargo test -p exa-server --jobs 2 voxel::loot_tests` 回归生成、搜空、拆除、工具归属与保存。

世界仍以区块 v3 调色板和既有箱子记录保存结构，家具类型和朝向取自方块，库存复用 `game:chest` 实体，不另存结构实例。生成只写当前未探索区块；不要借此覆盖既有建筑。更新 JSON 会改变尚未生成的部分，旧探索边界可能出现接缝；需要调整布局时应在独立新世界检查完整效果。

V10 沿用原选址、结构半径、模板池、旋转、地坪和门窗位置。村屋和会堂的正门在本地 Z=4，门廊在 Z=5–6，中央 X=−1 至 1 留空三格高。城门保留五格宽入口，墙道在 Y=7，中央行人通道上方不横跨垛口。改动后需检查各方向的通路与视线。结构测试还在默认种子的正负坐标样点逐列检查，要求地坪以上的实心构件通过面相邻方块连接到本列地坪，避免仅依靠相邻旧列中可能不存在的支撑。此检查不保证两代外观完全相同，也不限制玩家拆除方块。

设计参考：[Minecraft 结构定义](https://minecraft.wiki/w/Structure_definition)、[原版村庄定义](https://raw.githubusercontent.com/misode/mcmeta/data/data/minecraft/worldgen/structure/village_plains.json)、[原版村庄结构集](https://raw.githubusercontent.com/misode/mcmeta/data/data/minecraft/worldgen/structure_set/villages.json)。这里的模板为本项目编写，不包含 Minecraft 模型或贴图。
