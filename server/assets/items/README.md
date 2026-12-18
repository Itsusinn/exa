# 物品定义

`blocks.json`、`equipment.json` 和 `supplies.json` 由 [服务端加载器](../../src/items.rs) 编译进独立服与单人服。修改后重新构建，启动时校验完整定义表。登录时服务端发送一次表，客户端校验通过后使用该表显示物品，不读取本地同名文件。离线展示使用内置表。

| 字段 | 约定 |
| --- | --- |
| `id` | 永久唯一的 `exa:` 标识，后缀限小写英文字母、数字和下划线，整个 ID 最长 64 字节。发布后不要改名或复用。 |
| `name` | 玩家看到的名称，最多 128 字节。允许重名。 |
| `legacy_name` | 世界 v1–16 的原始物品名称，按原文精确匹配。修改显示文字时保留此字段，新物品可省略。 |
| `kind` | 方块使用 `{"block":"game:stone"}`，设备使用 `{"equipment":"Tank"}`。普通补给使用 `"supply"`，工具使用 `"tool"`。 |
| `stack_limit` | 玩家每格 1–64 件。降低已有上限前须设计迁移，超限旧背包会被拒绝加载。箱子有 24 格，普通堆叠按 ID 合并，最多 999 件。独立工具每件占一格。 |
| `mass_g`、`volume_ml` | 可选正整数，单位为克和毫升。当前按游戏内携带单位估算，方块按一份材料，工业设备按建造套件计，和建成后的设备容量无关。 |
| `durability_max` | 仅限堆叠上限为 1 的工具，必须是正整数。有该字段的物品必须有独立实例。降低上限或移除定义前须设计旧实例迁移。 |

所有可采集方块与工业设备都必须有唯一对应项。方块 ID 的后缀与 [方块表](../../../model/src/block.rs) 一致，空气和水不参与。设备 ID 必须匹配 [EquipmentKind](../../../model/src/equipment.rs) 的稳定绑定。注册表最多 1024 项。只新增定义不会自动生成物品或添加获取途径。

从世界 v17 开始，将背包、箱子和地面物品记录中的字符串解释为物品 ID。迁移时旧名 `石块` 映射为 `exa:stone`。未识别的旧名加上保留前缀 `legacy:`，显示时去掉这一层前缀。比如旧存档中的字面名称 `exa:stone` 会保存为 `legacy:exa:stone`，可转移和保存，不能用它放置石块。地面物品自身的数字 ID 和已放置的设备 ID 保持独立。

### 工具与随身物品

协议 24 中，普通物品沿用定义 ID 和数量。带耐久的工具另有服务端生成的 UUID 和当前耐久，数量固定为 1。协议命令仍按槽位及版本号操作，客户端不能指定 UUID 或耐久。当前只对 `exa:crowbar` 实施命中磨损。新建生存角色领取一次，耗尽时移除，背包版本随命中更新。

世界 v18 继续使用区块 v3 和玩家 v1 的 rkyv 布局。归档层将工具编码为 `instance:<32 位小写十六进制 UUID>:<当前耐久>:<定义 ID>`。普通物品的键保持原样。载入时校验格式和定义，按整个世界检查 UUID 唯一性，包含离线玩家、地面和所有箱子。保存时再次检查，拒绝提交重复或损坏的实例。v17 中原来未知的撬棍 ID 转为保留旧名，不凭空生成工具。

背包按克和毫升对全部 36 格求和。缺少测量数据的旧物品仍可转移，界面另列数据不全的件数。修改重量和体积定义会改变显示总量，不影响存档数量。

验证定义与迁移可依次运行

```powershell
cargo test -p exa-server --lib --jobs 2 items::tests
cargo test -p exa-server --lib --jobs 2 voxel::regions::tests
cargo test -p exa-server --lib --jobs 2 worn_tools
just test-multiplayer
just godot-smoke
just godot-containers
just godot-editing
just godot-industry
```
