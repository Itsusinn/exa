# 生存配方与练习

[服务端加载器](../../src/recipes.rs)将本目录两份 JSON 编译进单人服和独立服。生存登录前按[物品表](../items/README.md)校验，协议 33 下发两表，客户端用同次登录的物品定义重新校验。当前有 15 条制作、8 条拆解、2 条修理，各配一条练习规则。玩家操作见[随身制作与职业](../../../README.md#随身制作与职业)。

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

[practice.json](practice.json) 每行含 `recipe_id` 和 `rule`。规则内 `skill` 取 `carpentry`、`first_aid` 或 `mechanics`，`minimum_level` 为 0–3，`base_duration_ticks` 为 1–1800 步（每秒 30 步），`success_experience` 为 1–10。当前每次成功给对应技能 2 点。以原木制板为例，无职业也能做，前五次各需 60 步，木工达到 10 点后下一次需 54 步。等级与继任规则见[状态机](../../../STATE_MACHINES.md#生存制作拆解与修理)。

## 同一背包内的结算顺序

1. [选择目标与工具](../../../simulation/src/crafting/recipe.rs)。只用快捷栏和背包共 36 格。储物家具先清空、破坏并收回随身格。工具不占目标格，也不重复使用同一实例。按磨损需求从高到低，为每行选耐久足够且剩余耐久最低的同类工具，同值取槽号最小者。
2. [在副本扣料](../../../simulation/src/crafting.rs)。拆解先从指定格取一件，再按材料行逐项从低槽号向高槽号扣，目标格余量可用。随后处理修理和磨损。撬棍小修加 8、常修加 24，保留原 UUID，超出 60 整笔拒绝。工具磨至零时移除。
3. 按产物行顺序插入，可复用刚腾出的格子。新工具按出现顺序由服务端分配唯一 UUID。一批需要 N 个编号时最多尝试 4N 次，未凑齐则整批失败。预检不占用世界编号。全部成功才提交背包、增加一次版本并奖励经验。中断、缺料、满包放不下或实例校验失败都不部分结算。

## 修改后验收

在仓库根目录依次运行，改动会随构建生效。

```powershell
cargo test -p exa-server --jobs 2 --test recipe_catalog --test recipe_progression --test recipe_balance
cargo test -p exa-simulation --lib --jobs 2 crafting::
cargo test -p exa-server --lib --jobs 2 crafting::
just test-multiplayer
```

- [生产表回归](../../tests/recipe_progression.rs)检查两表往返、无职业零技能路线、修理和八组制作再拆解。起步测试预置木石及已收回的家具。逐种核对材料净变化、无净增和石锤磨损，新增配对时同步补测试。
- [配方边界](../../tests/recipe_catalog.rs)和[循环检查](../../tests/recipe_balance.rs)另用测试配方，覆盖超限、目标冲突、最后一项放不下和故意多返材料。它们不保证任意配方组合都守恒。
- [服务端逐步测试](../../src/voxel/crafting/tests.rs)检查中断、结算与身份，[真实 QUIC](../../../client/tests/multiplayer/crafting.rs)检查下发、私有反馈、争用和重开。若改动物品 ID、堆叠或耐久上限，还要检查[旧档迁移](../items/README.md#工具与随身物品)并跑全仓 `just test`。
