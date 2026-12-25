# 物品定义

[共享加载器](../src/lib.rs)将 [blocks.json](blocks.json) 31 项、[equipment.json](equipment.json) 16 项、[supplies.json](supplies.json) 7 项和 [crafting.json](crafting.json) 9 项编译为同一份 63 项物品表。修改后重新构建，首次取表时校验完整定义。独立服和单人服在协议 37 登录时发送一次 ItemCatalog，生存登录另发[配方与练习表](../../server/assets/recipes/README.md)。

客户端以本次登录定义计算分类、堆叠、重量、体积、用途和耐久。已知 ID 沿用[本地中文名称](../../client/src/presentation.rs)，陌生 ID 归入“其他”并显示服务端名称或原键。离线漫游直接使用内嵌表。

| 字段 | 约定 |
| --- | --- |
| `id` | 永久唯一的 `exa:` 标识，普通后缀限小写英文字母、数字和下划线，另允许下述家具、道路、制作物品、车辆部件与供电供水设备的指定斜杠 ID，整个 ID 最长 64 字节。发布后不要改名或复用。 |
| `name` | 玩家看到的名称，最多 128 字节。允许重名。 |
| `legacy_name` | 世界 v1–16 的原始物品名称，按原文精确匹配。修改显示文字时保留此字段，新物品可省略。 |
| `kind` | 方块使用 `{"block":"game:stone"}`，设备使用 `{"equipment":"Tank"}`。普通补给使用 `"supply"`，工具使用 `"tool"`。 |
| `stack_limit` | 玩家每格 1–64 件。降低已有上限前须设计迁移，超限旧背包会被拒绝加载。箱子有 24 格，普通堆叠按 ID 合并，最多 999 件。独立工具每件占一格。 |
| `mass_g`、`volume_ml` | 可选正整数，单位为克和毫升。当前按游戏内携带单位估算，方块按一份材料，工业设备按建造套件计，和建成后的设备容量无关。 |
| `effect` | 可选，限无旧名称的普通补给。`{"food":4500}` 恢复饱食，`{"water":5000}` 恢复水分，整数范围 1–10000。每次使用消耗一件，仅生存模式可用。 |
| `durability_max` | 仅限堆叠上限为 1 的工具，必须是正整数。有该字段的物品必须有独立实例。降低上限或移除定义前须设计旧实例迁移。 |

所有可采集方块与工业设备都必须有唯一对应项。方块 ID 的后缀与 [方块表](../../model/src/block.rs) 一致，空气和水不参与。设备 ID 必须匹配 [EquipmentKind](../../model/src/equipment.rs) 的稳定绑定。注册表最多 1024 项。只新增定义不会自动生成物品或添加获取途径。

从世界 v17 开始，将背包、箱子和地面物品记录中的字符串解释为物品 ID。迁移时旧名 `石块` 映射为 `exa:stone`。未识别的旧名加上保留前缀 `legacy:`，显示时去掉这一层前缀。比如旧存档中的字面名称 `exa:stone` 会保存为 `legacy:exa:stone`，可转移和保存，不能用它放置石块。地面物品自身的数字 ID 和已放置的设备 ID 保持独立。

## 家具与道路

`exa:furniture/` 下的 `bed`、`table`、`chair`、`cabinet`、`shelf`、`medical_cabinet`、`toolbox` 七个 ID 和道路物品 `exa:road/step`、`exa:road/landing` 使用斜杠，此前合法的未知 ID 如 `exa:bed` 仍不可放置。半板没有朝向，其余物品绑定正 Z 方块，四个朝向拆回同一物品，放置时按玩家水平朝向重新定向。旧名迁移和工具实例编码不变。

## 供电与供水设备

[物品注册表](../../model/src/item.rs)只允许下列四个 `exa:utility/` ID，必须绑定对应设备、堆叠上限为 64 且不设 `legacy_name`。随身物品用 `exa:` 键，建成后由[工业归档](../../server/src/industry_data.rs)按 `game:` 稳定名保存。

| 物品 ID | 名称 | EquipmentKind | 归档稳定名 | 克 | 毫升 |
| --- | --- | --- | --- | --- | --- |
| `exa:utility/generator` | 燃料发电机 | `Generator` | `game:generator` | 6500 | 6500 |
| `exa:utility/cable` | 电缆 | `Cable` | `game:cable` | 250 | 200 |
| `exa:utility/intake` | 取水机 | `WaterIntake` | `game:water_intake` | 3200 | 3000 |
| `exa:utility/purifier` | 净水器 | `WaterPurifier` | `game:water_purifier` | 3500 | 4000 |

世界 v28 起可保存这四种物品。[读档](../../server/src/voxel/persistence.rs)拒绝 v17–27 玩家、地面、箱子或遗物中直接出现的新键。v1–16 的同名字面量按旧名保留，`legacy:` 键不升级为设备。泵仍用 `exa:pump`、`Pump` 和 `game:pump`，显示为「泵」，旧名「测试泵」仍精确迁移到同一物品。

生存用[八种设备配方](../../server/assets/recipes/README.md#供电与供水配方)制作上述四种设备及原有储罐、管道、泵、阀门。[沙盒补给](../../server/src/voxel/industry.rs)的 `/industry kit` 只发原有十二类设备，生存禁用工业测试指令。维护显示时同步核对[名称回退](../../client/src/presentation.rs)、[图标](../../native-ui/src/icons.rs)、[手持与掉落模型](../../native-renderer/src/miniatures.rs)以及[设备装配](../../native-renderer/src/machinery.rs)。

按[燃料与成品定义](../../model/src/utility.rs)，原木、白桦原木、松木每件折合 240 kJ 可用功，木板 60 kJ，煤矿石 960 kJ。发电机最多存 3840 kJ，无独立电池。净水器最多存 64 份，每份耗原水 0.5 升，批量领取后沿用 `exa:drinking_water`，每格 64 份，每次使用一份恢复 5000 水分。携带体积 550 毫升与耗水量分开计算。

## 工具与随身物品

普通物品沿用定义 ID 和数量。带耐久的工具另有服务端生成的 UUID 和当前耐久，数量固定为 1。移动和修理按槽位和背包版本操作，客户端不能指定 UUID 或耐久。每代新生存角色领取一根撬棍，与选职无关。手持撬棍近战命中扣 1 耐久并更新背包版本，耗尽时移除。

生存制作可产出满耐久的撬棍（60）、石刀（24）和石锤（40）。石刀用于制作绷带，石锤用于制作和拆解家具、制作和修理撬棍。石刀和石锤按配方磨损，仍可徒手采掘。`exa:craft/` 只允许 `cloth`、`scrap`、`stone_knife`、`stone_hammer`。布料和废金属是普通材料，不带实例。

世界 v18 继续使用区块 v3 和玩家 v1 的 rkyv 布局。归档层将工具编码为 `instance:<32 位小写十六进制 UUID>:<当前耐久>:<定义 ID>`。普通物品的键保持原样。载入时校验格式和定义，按整个世界检查 UUID 唯一性，包含离线玩家、地面和所有箱子。保存时再次检查，拒绝提交重复或损坏的实例。v17 中原来未知的撬棍 ID 转为保留旧名，不凭空生成工具。

世界 v19 起的公共遗物包直接在生存清单保存物品堆叠和实例，保留 v18 玩家和区块归档布局。死亡时整包移交，拾取时依旧按定义表检查背包空间，工具独占一格。遗物包参与全世界实例 UUID 唯一性检查。旧档角色升级时不补发工具。

世界 v20 增加 `exa:ration`、`exa:drinking_water` 和 `exa:berries`。各自沿用普通堆叠和箱子转移规则。旧存档中同名未知 ID 保留为旧名。新生的两份口粮、两份饮用水在已验证的撬棍初始化之后放入第 2、3 格。使用与补给事务尚未纳入 Verus 证明。

世界 v23 增加 `exa:bandage`。这是普通可堆叠补给，不提供食水效果。旧档同名未知 ID 在随身物品、地面、箱子和遗物中均保留为旧名。每代新角色第 9 格两件，K 应急包另含两件。包扎开始和结束都复验版本、槽位和物品，成功止血才扣一件。原有两种补给品用途不变。

世界 v27 起允许保存上述四个制作物品 ID。[读档](../../server/src/voxel/persistence.rs)在旧名转换和实例解码后检查版本。v17–26 的玩家、地面、箱子或遗物若含直接的 `exa:craft/` ID 则拒载，同名的旧版字面名称及 `legacy:` 键不会变成新物品。旧生存角色保留物资与世代，职业未选、经验从零开始，不补发物品。详见[存档与备份](../../../README.md#存档与备份)。

世界 v29 增加 `exa:vehicle/` 下的 `frame`、`axle`、`seat`、`engine`、`cargo_box` 五种车辆部件，均为堆叠上限 64、无耐久和食水效果的普通物品。安装后的车辆和居民由[独立归档](../../server/src/frontier_data.rs)保存。

背包按克和毫升对全部 36 格求和。缺少测量数据的旧物品仍可转移，界面另列数据不全的件数。重量和体积只供显示，不限制移动、拾取或制作。实际受格数、堆叠上限和独立实例占格约束。

验证定义与迁移可依次运行以下命令。制作规则另见[配方验收](../../server/assets/recipes/README.md#修改后验收)。图形回归见[原生渲染器](../../native-renderer/README.md)和[原生窗口](../../native-desktop/README.md)。

```powershell
cargo test -p exa-server --lib --jobs 2 items::tests
cargo test -p exa-server --lib --jobs 2 voxel::regions::tests
cargo test -p exa-server --lib --jobs 2 worn_tools
cargo test -p exa-server --lib --jobs 2 voxel::survival::progression_tests
cargo test -p exa-server --lib --jobs 2 voxel::persistence::tests::utility_ids
cargo test -p exa-server --lib --jobs 2 voxel::survival::utility_tests
cargo test -p exa-server --lib --jobs 2 voxel::industry::tests::utility_
just test-multiplayer
cargo test -p exa-native-ui --lib --jobs 2 inventory::grid::tests
cargo test -p exa-native-renderer --lib --jobs 2 miniatures::
```
