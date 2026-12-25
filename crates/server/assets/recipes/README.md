# 生存配方与练习

[服务端加载器](../../src/recipes.rs)将本目录两份 JSON 编译进单人服和独立服。生存登录前按[物品表](../../../catalog/items/README.md)校验，协议 37 下发两表，客户端用同次登录的物品定义重新校验。当前有 28 条制作、8 条拆解、2 条修理，共 38 条配方和 38 条练习规则。玩家操作见[随身制作与职业](../../../../README.md#随身制作与职业)。

## 定义与校验

两表都是非空数组，拒绝未知字段。按稳定配方 ID 一一对应，顺序无关，不能重复、遗漏或引用表外配方。字段定义见 [RecipeDefinition](../../../model/src/recipe.rs) 和 [PracticeRule](../../../model/src/progression.rs)。

| [crafting.json](crafting.json) 字段 | 约束 |
| --- | --- |
| `id` | 全表最多 1024 条。每个 ID 最长 64 字节，`exa:` 后只用小写英文字母、数字和下划线，至少一字符。与物品 ID 分开。 |
| `materials` | 每行用 `item_id` 和正整数 `quantity` 指定普通物品，可跨堆。只有拆解可以为空。 |
| `tools` | 可为空，每行用 `item_id` 和 `wear` 绑定一件独立耐久工具，磨损量为 1 至该定义的耐久上限。最多 36 行。 |
| `operation` | 三选一。`craft` 仅含 `outputs`，不接受目标格。`dismantle` 含 `target` 和 `outputs`，`repair` 含 `target` 和 `restore`。后两者以物品 ID 指定目标，操作时另选随身格。修复量须大于零且小于目标的耐久上限。 |
| `outputs` | 非空，`ordinary` 与普通材料同格式，`new_tool` 只填 `item_id`，每行新建一件满耐久工具。 |

所有物品引用都须命中定义，工具必须有耐久。材料和产物各最多 36 × 64 行。校验时按 ID 汇总数量、按堆叠上限换算最少格数，输入（含目标和工具）与产物各自不得超过 36 格。实际能否放下还取决于结算时的随身物品。

[practice.json](practice.json) 每行含 `recipe_id` 和 `rule`。规则内 `skill` 取 `carpentry`、`first_aid` 或 `mechanics`，`minimum_level` 为 0–3，`base_duration_ticks` 为 1–1800 步（每秒 30 步），`success_experience` 为 1–10。当前每次成功给对应技能 2 点。以原木制板为例，无职业也能做，前五次各需 60 步，木工达到 10 点后下一次需 54 步。等级与继任规则见[状态机](../../../../STATE_MACHINES.md#生存制作拆解与修理)。

## 供电与供水配方

下表八条均为制作。每批使用一把石锤，成功加 2 点机械经验。表中等级是开工所需的最低机械等级，步数未计等级减时。配方 ID 中的下划线与[设备物品 ID](../../../catalog/items/README.md#供电与供水设备)中的斜杠不能互换。

| 配方 ID | 每批材料 | 每批产物 | 石锤磨损 | 机械等级 | 基础步数 |
| --- | --- | --- | --- | --- | --- |
| `exa:utility_tank` | 铁矿石×2、木板×4 | 储罐×1 | 3 | 0 | 180 |
| `exa:utility_pipe` | 铁矿石×2 | 管道×8 | 2 | 0 | 120 |
| `exa:utility_pump` | 铁矿石×1、铜矿石×1、废金属×1 | 泵×1 | 3 | 1 | 180 |
| `exa:utility_valve` | 铁矿石×1、木板×1 | 阀门×1 | 2 | 0 | 90 |
| `exa:utility_generator` | 铁矿石×2、铜矿石×1、木板×2、废金属×1 | 燃料发电机×1 | 4 | 1 | 240 |
| `exa:utility_cable` | 铜矿石×1 | 电缆×12 | 1 | 0 | 90 |
| `exa:utility_intake` | 铁矿石×1、木板×2 | 取水机×1 | 3 | 1 | 150 |
| `exa:utility_purifier` | 铁矿石×1、石块×2 | 净水器×1 | 3 | 1 | 180 |

### 无职业双罐起步

[生产表测试](../../tests/recipe_progression/industry.rs)与[历史单人生存建造测试](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/utility_construction.gd)从零经验开始，预置原木 4、石块 4、铁矿石 12、铜矿石 4、已清空收回的工具箱 1、煤矿石 1。此路线未验证从自然地形采齐原料、搜到并收回工具箱的全过程。

1. 用三根原木分三次做出 12 块木板，耗石块 2、木板 1 做石锤。拆工具箱得木板 2、废金属 2，石锤余 38 耐久，机械经验为 4。
2. 做两批储罐、一批管道，机械经验到 10，升至 1 级。接着做一批阀门、两批电缆，再依次做泵、燃料发电机、取水机、净水器各一批。
3. 共 15 次结算、1788 步，木工 6、机械 24 点经验，石锤余 13/40。建造前有储罐 2、管道 8、电缆 24，其余五类各 1。另留原木 1、煤矿石 1 作燃料。

## 同一背包内的结算顺序

1. [选择目标与工具](../../../simulation/src/crafting/recipe.rs)。只用快捷栏和背包共 36 格。储物家具先清空、破坏并收回随身格。工具不占目标格，也不重复使用同一实例。按磨损需求从高到低，为每行选耐久足够且剩余耐久最低的同类工具，同值取槽号最小者。
2. [在副本扣料](../../../simulation/src/crafting.rs)。拆解先从指定格取一件，再按材料行逐项从低槽号向高槽号扣，目标格余量可用。随后处理修理和磨损。撬棍小修加 8、常修加 24，保留原 UUID，超出 60 整笔拒绝。工具磨至零时移除。
3. 按产物行顺序插入，可复用刚腾出的格子。新工具按出现顺序由服务端分配唯一 UUID。一批需要 N 个编号时最多尝试 4N 次，未凑齐则整批失败。预检不占用世界编号。全部成功才提交背包、增加一次版本并奖励经验。中断、缺料、满包放不下或实例校验失败都不部分结算。

## 修改后验收

在仓库根目录依次运行，改动会随构建生效。

```powershell
cargo test -p exa-server --jobs 2 --test recipe_catalog --test recipe_progression --test recipe_balance
cargo test -p exa-server --lib --jobs 2 recipes::tests
cargo test -p exa-simulation --lib --jobs 2 crafting::
cargo test -p exa-server --lib --jobs 2 crafting::
just test-multiplayer
```

- [生产表回归](../../tests/recipe_progression.rs)检查两表往返、无职业零技能路线、修理和八组制作再拆解。起步测试预置木石及已收回的家具。逐种核对材料净变化、无净增和石锤磨损，新增配对时同步补测试。
- [工业配方回归](../../tests/recipe_progression/industry.rs)另检查登录帧、上述路线和发电机结算复验。[登录消息](../../../protocol/src/crafting.rs)按 ID 排序后两表同序，前 25 条为 R5 配方，接着八条使用 `exa:utility_` 前缀，最后五条使用 `exa:vehicle_` 前缀。此顺序检查针对消息，源文件按 ID 关联。单跑这组用 `cargo test -p exa-server --jobs 2 --test recipe_progression industry::`。
- [配方边界](../../tests/recipe_catalog.rs)和[循环检查](../../tests/recipe_balance.rs)另用测试配方，覆盖超限、目标冲突、最后一项放不下和故意多返材料。它们不保证任意配方组合都守恒。
- [服务端逐步测试](../../src/voxel/crafting/tests.rs)检查中断、结算与身份，[真实 QUIC](../../../client/tests/multiplayer/crafting.rs)检查下发、私有反馈、争用和重开。若改动物品 ID、堆叠或耐久上限，还要检查[旧档迁移](../../../catalog/items/README.md#工具与随身物品)并跑全仓 `just test`。
