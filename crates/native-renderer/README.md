# 原生客户端实时地形

这个库把离线漫游或在线会话交给控制器的地形画到 wgpu 目标上。[原生桌面程序](../native-desktop/README.md)和离屏验收共用这条绘制路径。旧 Godot 客户端的行为与画质基线见[历史记录](../../docs/r10/test-matrix.md#r7-行为验收矩阵)。

## 工业部件原件

`components::Library::load()` 从程序内嵌的 [Blender 原件](../../assets/industry/chemical_equipment.glb) 解码 15 个部件。宿主加载一次后可用 `Arc` 跨线程共享，按 R7 节点名查询。

原件与 R7 使用相同的右手坐标，Y 向上，全部根节点变换均为单位矩阵。保留 glTF 逆时针三角形、法线、原始 UV 和材质槽。`dished_head`、`open_shell`、`shell_band` 缺少 UV，填零。七种材质保留原名、线性 RGBA、金属度（缺省为 1）与粗糙度。校验双面与清漆参数，但并未向下游传递，也未复现 Godot 三平面细节贴图和动态覆色。解码器只支持当前紧密排列的 GLB 2 布局，重新导出时需复核变换、属性、材质和测试基准。

本机 Windows debug 默认与全特性各测一次，33 个图元共 19,766 个顶点、40,284 个索引，解码约 5.94 与 6.47 毫秒。按结构体大小和容器容量估算常驻 796,828 字节，另有内嵌原件 728,732 字节，未计分配器开销与解析峰值。可用 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer components:: -- --test-threads=1 --nocapture` 复测。

## 工业设备装配

原生端已能在 CPU 上组装 16 类设备并投影场景。桌面端使用同一批模型绘制实物和建造预览。静态模型和接线支持 R7 的两档 V5 设置。关闭后仍能看到法兰、管口色环、爬梯、塔板环和机械表盘，省去焊缝、检修盖、底脚附件、接线盒触点和净水器刻度等细节。窗口验证范围见[工业沙盒](../../docs/r10/native-industry.md)、[建站](../../docs/r10/native-station.md)和[投产](../../docs/r10/native-operation.md)。

1. 对实物或预览的 `Equipment` 调用 [`machinery::Shape::from_device`](src/machinery.rs)。按 `(Shape, v5)` 缓存 `machinery::build_with_v5(&library, &shape, v5)` 的结果。`build` 默认开启 V5。切换时需要重选模型并刷新附件，`Shape` 本身不变。端口和管颈来自共享查询，旧直管与等价显式接头共用模型。设备换位置、调流量或反转泵时可复用静态几何。
2. 坐标单位为米，原点是设备占地最小角。按 `Mesh` 分批，材质参数随实例传递，用 `Mesh::data` 借用原始表面或共享单位附件。顶点乘 `basis` 后加 `offset`，最后加设备世界原点。法线乘 `normal_matrix` 后归一化，保留逆时针索引和 UV。`bounds` 仅包围局部静态网格，不能代替碰撞或直接用于跨格线缆剔除。
3. `Finish::surface` 返回线性颜色和材质参数，新增漆色有清漆系数。原件缺少的 UV、未传递的双面与清漆信息仍沿用上节限制。箱体与圆柱附件独立生成，拓扑和 UV 未逐面比对 Godot。原生着色器按世界轴投影程序纹理。
4. `Shape::ports()` 给出局部接口。`Model::instrument` 给出朝外面板位置、基底及底座深度。`pump_basis` 以格心为原点，默认出口沿局部 +X，反向同时翻转 X、Y。由共享 `presentation::wiring::faces` 决定线缆归属，按 `WIRE_DIRECTIONS` 从 `junction` 延伸，开启 V5 时为仪表避让。

本机 CPU 测试遍历 100 种罐体和 770 种塔体规格及进料位置。默认开启 V5 时，直管为 13 个表面实例、2,024 个三角形，默认常压罐为 44 个、5,180 个，直径 6 米的 12 板回流塔为 125 个、17,952 个。数字按单台展开计算，实际批次见下文，未测帧率。复测用 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer machinery:: -- --test-threads=1 --nocapture`。

## 工业场景与建造预览

每个控制器保留一个 [`facility::Facility`](src/facility.rs)。每次 tick 后调用 `update(&controller)`，包括离开世界时。只显示已发布且仍与已知近区相交的设备。失焦或打开面板时收起轮廓，保留实物。建造受阻时保留原因，隐藏临时接线。铺管起终点分别显示，材料足够时，待确认的路线仍沿用有效颜色。取消后立即撤掉路线和标记，回执由会话处理。

- 绘制端调用 `changes(installed)`。首次安装或图形设备重建传 `None`。收到 `Replace` 时清空旧实例并读取 `devices()`，即使结果为空。收到 `Patch` 时按 ID 移除或读取当前实例，`Keep` 可跳过。换源和漏过多版设备更新会要求完整安装。仅在实物和预览都成功交接后保存 `revision()`。
- 实例按 `(shape, v5)` 查装配缓存，按 `origin` 平移。依据 `signals` 更新 `instruments()` 与 `device().utility`，按 `pump_reversed` 应用泵基底。线缆只绘制 `leads.faces` 指定的面，位序为 −X、+X、−Y、+Y、−Z、+Z，V5 开启时按 `leads.clearance` 绕开泵表盘。接触面不代表实际供电。
- `replace_overlay` 单独控制 `overlay()` 的交接。建造轮廓与管段各带形状和位置，不能用预览占位 ID 覆盖实物。有效性和待确认只用于显示，点击仍走控制器。

CPU 测试通过真实控制器验证漫游、失焦和断开，通过内存发布夹具验证设备更新和换源，预览直接使用共享投影类型。默认调试构建下，1,024 根管道首次投影约 2.20 毫秒，随后 1,000 次稳定同步共约 0.12 毫秒，未扫描设备。这组计时不含会话、准星查询、模型装配和绘制。复测用 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer facility:: -- --test-threads=1 --nocapture`。

## 设备仪表、泵向与线路

两种罐显示液量和绝压，压力条会自动换量程，不表示安全上限。泵和阀分别显示开关或开度，流量正负沿用检查页的端口约定。暂停、无读数和实测无流量分别显示。两类塔、换热器、冷凝器和再沸器只显示铭牌。桌面端用原生 UI 的字形图集绘制这些文字，按世界深度遮挡，再叠加 HUD。

- [`fittings::device(model, instance, v5)`](src/fittings.rs) 输出设备局部的 `Visual`。按 `Part.group` 分开更新泵向、线缆与仪表。每台泵四面各两层，每层九条，共 72 个方块。每个接触面直线用 5 个圆柱，绕表盘用 6 个，六面保守上限 36 个。关闭 V5 后不生成动态仪表和文字，泵向保留，线缆直连。实物和预览应传入与静态装配相同的 `v5`。
- 每台最多 6 个仪表方块、5 条 `Label`。按设备 ID 和 `role` 替换，空串清除旧值。标签中心为 `offset`，`basis` 的 +Z 朝外，+Y 向上。按 `height` 排版，超过 0.31 米等比缩小。颜色为线性 RGBA。桌面按下述距离筛选后，将可见行交给原生 UI 做单面文字和深度测试。
- `preview_with_v5(model, ghost, v5)` 只生成泵向和临时接线。`preview` 默认开启 V5。关闭后实物与预览都忽略 `leads.clearance`，保留 `leads.faces` 的所有连接面。主体和路线管段按各自的 `Shape` 装配。`markers(trail)` 直接返回世界坐标的起点菱形和目标圆环，分别为 4 和 24 个方块。箭头和锚点用分段方块近似原曲面和交叉带，实窗辨识度仍待验证。

### 仪表距离与显隐

桌面每帧把当前眼睛坐标传入 `Renderer::update_equipment_at`。按[仪表安装点](src/machinery/assembly.rs)计算距离，先从设备原点减去眼睛坐标，再加本地偏移。保留 [R7 仪表](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/industry_instruments.gd)的 14 米范围和 1 米余量。这里按整块仪表做一次决定，原节点逐件设置范围，临界处的个别部件可能有差异。

首次安装在 14 米内显示，已显示时超过 15 米才隐藏，隐藏后回到 13 米内才显示。文字、底板、指示条和支座一起切换。主体、走线、泵向与预览不受影响。只改变读数会保留显隐状态，设备卸载、移动、换形、换来源或重装 V5 后重新判断。相机固定且设备未变时跳过检查。移动时只检查有仪表的设备，未跨阈值不重传实例。无相机的离屏装配检查可调用 `update_equipment` 保留所有仪表。

[批次测试](src/gpu/equipment/tests.rs)覆盖双泵共用网格、远处开泵后返回、同编号重装及跨会话替换。文字测试核已选中的远侧行仍产生字形，普通独立行仍按 14 米裁剪。上述 CPU 检查不验证 GPU 遮挡或实窗可读性。

## 工业离屏绘制

允许建造时，半透明轮廓为绿色，端口带圆环。受阻时显示红色轮廓、菱形端口和地面交叉线。铺管时，起点用金色菱形、终点用白色圆环标出。整条预览沿用共享规划结果，颜色只提示材料是否足够。

1. 每台图形设备调用一次 [`Renderer::install_equipment`](src/gpu/equipment.rs)，传入宿主共享的 `Arc<components::Library>`。每次同步 `Facility` 后调用 `update_equipment(&facility, v5)`，断开时也交接空场景。V5 切换清空装配和实例缓存，主体、线缆与预览同步恢复。更新失败撤下旧图，下一次成功交接重新安装。设备丢失仍需由宿主重建渲染器。
2. 地形与物件照常更新，使用 `encode_with_equipment(encoder, color, depth, camera, size, seconds)` 获取 `(Draws, ItemDraws, EquipmentDraws)`。设备写入反向深度，预览测试深度但不写入，最后恢复地形相机画水面。透明部件按稳定批次混合，未逐三角形排序。旧 `encode` 与 `encode_with_items` 不绘制设备。后续文字层可从 `equipment_labels()` 读取 ID、世界原点与局部标签。场景层绘制表板和指示条，桌面另由原生 UI 绘制文字。
3. 静态、泵向、线缆和仪表分别记录槽位。一个网格在实物和预览间共享顶点与索引，实例行各 144 字节。移除时用尾行补位，合并连续写入。`EquipmentUploads` 记录本次网格和实例字节数、实例写入次数。稳定帧只更新相机，无场景上传。`EquipmentDraws` 统计实际编码的批次和部件，包含被遮挡或视锥外的设备。

材质沿用线性颜色、金属度和粗糙度。按 R7 六种表面区分钢、黄铜、铸件和漆面，关闭 V5 时退回金属和漆面两档。着色器用三平面程序细纹近似原版法线和磨损，未逐像素还原 Godot 噪声贴图。泵近景单独关闭法线扰动、粗糙度变化分别影响 49,178 和 36 个像素，深度均不变，粗糙度差异在该视角很小。

按下文设备守卫和隔离步骤另建新目录，将 `EXA_M3C_DIR` 换为 `EXA_M8G5_DIR`，仅在获准的独占时段执行。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --features gpu --lib gpu::equipment::tests::offscreen::industrial_scene -- --exact --ignored --test-threads=1 --nocapture
```

RX 7900 XTX Vulkan 补验逐项核对 16 类发布记录和形状，输出 768×512 PNG、反向深度和有效实例回读。首轮夹具漏填三种热控设备的设定，客户端拒绝记录并保留上一台设备，首轮这三张图作废。修正后确认冷凝器、再沸器、换热器各自成像。净水器取景主要为背板，尚未验收正面刻度。泵 9 批 91 个部件，反转只写 10,368 字节。实物与预览线缆都验证了 V5 关闭直连和重新开启绕行。1,024 根管道仅核对 6 批共 1,916,928 字节实例及重建后的回读，未绘制该压力场景。未验证真实设备丢失、工业与水面混合实景、桌面窗口或线上玩法。

## 接入窗口

1. 在设备创建后调用一次 `gpu::Faults::watch` 安装丢失与未捕获错误回调，保留副本供宿主检查。用同一设备、队列和颜色格式创建 `gpu::Renderer`。优先使用 RGBA8 或 BGRA8 sRGB，深度用 `gpu::DEPTH`，均为单采样。窗口负责表面、尺寸和提交。
2. 每帧处理输入、调用 `Controller::tick`，读取 `camera()`，将同一环境帧传给 `Renderer::set_weather`，再调用 `Renderer::update`。关闭 V7 或无天气帧时传 `None` 恢复静态清晨。`set_sky` 可单独测试光照并清空降水，未调用这一接口的离屏工具保留原有固定参考光。断开后也调用一次以释放资源。返回的帧可检查近区和远景交接进度。上传成功只表示缓冲可排入随后绘制的命令。
3. 有相机且物理尺寸非零时，把编码器、颜色与深度视图、相机和尺寸传给 `encode`。每次提交只编码一个地形视角。后续绘制可加载两张附件，采用无限远反向深度，近面 5 厘米，深度越大越近。宿主提交后继续检查 `Faults::check`。生产路径只做非阻塞轮询。
4. 更新或绘制出错时停止提交并报告。设备丢失时调用 `reset`，丢弃旧渲染器与旧命令，在新设备上重新初始化。不能把新设备与旧回调或旧缓冲混用。

每张非空票据以一次写入交接实体面和水面，空票据不分配缓冲。按 `Frame::visible` 选择回退段和远近层级，隐藏父层保留到 `released`。改签只作用于未交接的 CPU 数据。植被位置可从 `terrain().anchors()` 读取。视锥只剔除完全在外的包围盒。[日月与天空](../../docs/r10/native-weather.md)跟随同步时刻和天气。桌面调用 [set_water_surface](src/gpu/water.rs) 启用[水深与波纹](../../docs/r10/native-weather.md#水深与波纹)，关闭时改画写入深度的不透明方块。未调用此方法的工具保留简化水面。透明水面按票据中心由远到近混合且不写深度，同一票据内或相交水面的排序有局限。远景水沿用共享网格的图案 0 和水色约定。桌面程序用 [原生 UI](../native-ui/README.md) 叠加界面。`encode_world` 另按近区锚点绘制[植被实例](../../docs/r10/native-vegetation.md)。[近区体素间接光](#近区体素间接光)随画质切换。离开世界后首次更新即释放水面深度绑定，见[中断光照与重连](../../docs/r10/native-quality.md#中断光照与重连)。

## 地形照片材质

木板、石砖、草地和树皮沿用 [Poly Haven 的 12 张 CC0 原图](../../assets/textures/LICENSE.md)。原生绘制端已支持照片材质，桌面后台加载和实窗效果另行验收。开启 `gpu` 后，宿主在后台调用一次 [`materials::Maps::load()`](src/materials.rs)，失败时报告原图名和原因。绘制循环不等待加载，也不重复解码。原件编译时嵌入，无需外部路径或导入缓存。

1. 准备好后调用 [`Renderer::install_materials(&maps)`](src/gpu/material.rs)。先检查所有尺寸，再排入 98 次纹理写入，约 44 MiB。首次成功返回 `true`，重复调用返回 `false`。之后可释放 CPU 数据，或保留一份供重建设备使用。切换世界可以沿用同一渲染器的贴图。
2. `materials_ready()` 表示已有可供下次提交绑定的贴图。未安装时继续用程序材质。用 `set_material_options(gpu::MaterialOptions { enabled: false, ..Default::default() })` 对照原画面。其余开关默认全开，宿主按启动设置传入 `v4` 和 `vegetation`。后者控制树叶方块的明暗斑块和世界绘制时的近景植被。
3. `encode` 返回的 `Draws` 和 `encode_with_items` 返回的首项均用 `photo` 记录本帧采用照片管线的不透明地形绘制次数。取世界截图时检查 `draws.photo > 0`。即使贴图已安装，关闭照片或剔除所有不透明地形时也会返回零。该计数只证明已编码，提交、设备状态和实际画面仍需独立核对。

| 字段 | 纹理排列和采样 |
| --- | --- |
| `color` | 第 0–3 层依次为木板、石砖、草地、树皮。每层 1024² 到 1² 共 11 级，RGBA8 sRGB，A 恒为 255。在线性空间过滤后编码。 |
| `surface` | 与颜色相同的层序、行序和 11 级尺寸。RGBA8 线性 UNORM，RGB 为归一化的 OpenGL 切线法线，A 为独立线性粗糙度。沿用 JPEG 自上而下行序，保留绿色通道方向。 |
| `granular` | 单张 512² 到 1² 共 10 级的线性 RGBA8 法线，A 恒为 255，按周期重复采样。用于沙、黏土、冰雪和石木微表面。 |

各级紧密排列，无行填充。[颗粒生成](src/materials/granular.rs)沿用[原定义](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/materials/granular_normal.tres)的种子 731、三层噪声和强度 12，把 0.08 的基础频率取整为每边 41 格。采用周期值噪声与跨边界中心差分，颗粒分布和坡度与 FastNoiseLite 有差异。

[表面着色](src/gpu/material/surface.wgsl)按世界坐标重复采样，三线性过滤、8 倍各向异性。木板横纹、树皮竖纹、砖缝方向跨区段延续，草叶两次采样共用颜色、法线与粗糙度的偏移和权重。近区标签控制草边、苔斑和邻水潮痕。暴露边控制圆角和磨损，四角遮蔽沿面平滑插值。距离和像素覆盖限制微细节。[照明](src/gpu/material/light.wgsl)采用同帧方向光、天空反射和随粗糙度变化的高光。顶部潮湿效果读取近区露天高度，方向光阴影和间接光见下文。几何、视锥、反向深度及地形、物件、水面的先后顺序不变。

## 步行角色

[角色状态](src/actors.rs)直接读取已发布的场景。略过本人及已入座玩家，居民与战斗角色各用独立 ID 空间。每次控制器更新后按水平位移累计步幅，角色的转身、受击、居民挥手只影响姿态。传送、退场、断线、换人会清除相应历史。开启 V6 和 V11 时近身玩家和丧尸各有十个关节，关闭 V11 退到六个，关闭 V6 使用静态模型。两类居民保留各自衣着。超过 28 米换远模，回到 24 米恢复近模。

桌面端调用 [`Renderer::encode_world`](src/gpu/actors.rs)，把角色和地形、地面物品、设备画到同一张深度图。先剔除视锥外包围盒，减去相机位置后再组合关节，按造型与关节批量绘制。当帧有可见角色时只上传一次变换。单个模型的绘制次数与同造型人数无关。`Draws::actors` 统计通过视锥的角色，不能表明其像素一定可见。

- 离线单线程复测用 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --features gpu --lib actors:: -- --test-threads=1`。离屏测试先按[显卡守卫](../../docs/r10/terrain-buffer-benchmark.md)核对独占和设备，设 `EXA_R10_ADAPTER=AMD Radeon RX 7900 XTX`，把 `EXA_M9A_DIR` 指向本树 target 下新建的空目录。再单独执行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --features gpu --lib actors::tests::hardware::visible_poses_and_depth -- --ignored --exact --test-threads=1 --nocapture`，检查后守卫和 actors 目录内 PNG 及深度。
- 本机离屏证据在 `target/m9a-actors-1797883865486/15-poses`。首轮前景呼吸相位不一致，保留失败。统一起始相位后，前景胸前 60×90 区域的颜色和深度完全一致。补齐居民肩部接缝后再验四种角色，32 只近处丧尸共 10 次绘制，角色清空后颜色和深度与空场相同。这组测试没有地形或网络。
- 肩部修正前，同一构建实窗[漫游](../../docs/r10/native-window.md) `51b41cef65a84327ba31f006e10d00c0`、菜单 `9ed1e63cd60243b88a535a33f26c6d71` 和[单人生存](../../docs/r10/native-world.md) `4ef7e8c36f264f0d97bcf0440f50f559` 及三模式材质复核通过。漫游仓房和生存湖边都看到了丧尸。这三轮未见居民或其他玩家，未验证联网动作、接触阴影或长期帧率。

## 车辆与驾驶员

[车队](src/actors/fleet.rs)和步行角色共用同一份场景与相机。本车使用预测姿态，按相机插值位移修正车身。其他车使用发布的姿态。轴轮与曲柄按前后有符号行程转动，横移和上下颠簸不推进踏板。换人清除曲柄相位，超过两米的跳变重置整车动画。显示结果不参与操作请求或碰撞。

- [车身与部件](src/actors/fleet/model.rs)区分未装、完好、磨损和损坏，缺轴时显示支架。入座后改用可动曲柄和水平踏板。[远端驾驶员](src/actors/fleet/rider.rs)按握把与踏板反解肘、膝位置，头部随视线转动，向正后方看时逐渐回正。本人驾驶时保留控制件，隐藏自身模型。
- `Draws::fleet` 分列视锥内车辆、有人座位、可绘制的驾驶员、部件实例及调用数。驾驶员在远处仍保持坐姿。各车共用模型，随步行角色一起上传一次当帧变换。遮挡由深度测试决定。
- CPU 测试运行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --features gpu --lib actors::fleet:: -- --test-threads=1`。遍历 32 种装配组合，检查一整圈 121 个姿态的握把、踏板接触及净空，另核对发布、下车、断开和视锥剔除。
- 先按[显卡守卫](../../docs/r10/terrain-buffer-benchmark.md)核对独占与设备。设 `EXA_R10_ADAPTER=AMD Radeon RX 7900 XTX`，将 `EXA_M9B_DIR` 指向本树 target 下新的空目录，单跑 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --all-features --lib actors::fleet::tests::hardware::seated_and_parked -- --ignored --exact --test-threads=1 --nocapture`，核对后守卫与 fleet 目录的颜色和深度。
- 本机 Vulkan 离屏记录在 `target/m9b-fleet-1797884606661/09-fleet`。完好车停车时 6 次绘制，远端入座 21 次，本人入座 8 次，移除后有效深度像素归零。侧视复查了肘部和靴口重叠面修正。同行的 `10-walkers` 步行角色深度回归也通过。这是合成场景，实际两端驾驶、网络延迟、地形遮挡与性能仍须另测。

## 第一人称手持与动作

在 [Actors::update_view](src/actors.rs) 传入捕获状态和本帧的本地动作。V6 开启、世界可用、存活且已捕获时才显示手臂。空手、握柄、托物三种手型各有 V11 和简化两档，袖口围绕同一个腕点转动。手持物只取前九格的当前正数量物品。切换时只保留一份手持物 GPU 网格。移动距离驱动摆臂，腾空时跟随升降，落地后回弹。单帧位移超过两米会重置姿势。切换生命或会话、释放控制和等待座位会清除手臂。

手和物品使用相机局部坐标，随视场及宽高比调整大小，共用世界的反向深度。着色器通过基向量叉积变换法线，支持非等比缩放。挖掘、放置、近战和拾取只播放腕部动作。生产输入到动作的对应关系见[控制器测试](../native-client/tests/controller.rs)。

- 用 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --all-features --lib actors::hand::tests:: -- --test-threads=1 --nocapture` 核对两档、四动作、四种宽高比、55°/72°/100° 和 63 种物品及空手、未知物。测试采样中最近深度 0.0542 米，最远 0.1371 米，包围盒左缘到准星至少为半屏宽的 6.49%。
- [离屏专项](src/actors/hand/tests/hardware.rs) 遵守[设备守卫](../../docs/r10/terrain-buffer-benchmark.md)，为 `EXA_M9C_DIR` 指定新的隔离目录，在上述命令中用 `actors::hand::tests::hardware::poses_depth_and_turns` 替换前缀并加 `--ignored --exact`。RX 7900 XTX Vulkan 在 576×768 的简化袖口首次出现小缝，调整腕点和皮革衔接后 14 张回读通过。挥动时覆盖 56,368 像素，恢复后与握持静帧一致，释放后零绘制。证据在 `target/m9c-hand-1797885126784/10-hand`。
- [工业实窗](../../docs/r10/native-industry.md) 复验批次 `1bf2f8a0a4e54e81ab6c31c7ca4d05b8` 在受阻、可放置两帧显示储罐，近看仪表时托着蒸馏塔，五行读数可辨。面板内和重开未捕获时隐藏手臂。重开时原有提示条仍跨过液位刻度。较早批次 `606e34acee784cf58b095f37d54e0de1` 的退出检查发现外部构建，不计入验收。实窗未覆盖每一种物品和动作的动态穿插。

## 动作粒子

[控制器](../native-client/src/controller/feedback.rs)核对世界变化后，桌面端在本帧更新姿势后调用 `Actors::feedback`。采掘产生九块碎屑，放置和拾取各五块。V11 下放置扬尘沿地面向外散开，拾取亮屑向内上升。本人受伤时从当前视角右下方发出五块红色碎屑。释放控制后清空。粒子只供显示，不参与碰撞。水面单独绘制，水下粒子与水面的透明混合顺序仍需核对。

[粒子池](src/actors/debris.rs)同时保留至多 48 块，按出生位置和初速度计算重力轨迹，0.25–0.46 秒后消失。按观察方向从远到近排序，单次实例绘制，最多上传 3,072 字节。复用角色网格缓冲，使用独立透明管线，测试世界深度且不改写深度。

验证时先跑 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --all-features --lib actors::debris:: -- --test-threads=1`。以下专项另行独占，每次按[设备守卫](../../docs/r10/terrain-buffer-benchmark.md)检查显卡和资源，为 `EXA_M9D_DIR` 指定本树 target 下的全新目录。把上述筛选替换为完整测试名，测试参数改用 `--ignored --exact --test-threads=1 --nocapture`。实测记录在 `target/m9d-feedback-1797885996365`。

- `actors::debris::tests::hardware::impacts_fade_without_touching_depth` 是合成姿势和遮挡对照。粒子消退中点的画面差值总量为原来的 46%，被前景角色完全挡住时颜色和深度与无粒子时相同。受伤仅验证了合成画面和 CPU 扣血触发。
- [单人离屏](src/actors/debris/tests/live.rs)使用真实本机 TLS QUIC、虚拟输入、49 列 392 段及照片材质。分别执行 `actors::debris::tests::live::articulated`、`actors::debris::tests::live::simple`、`actors::debris::tests::live::disabled`。逐轮采样本机 UDP 并复核进程退出及双锁释放。每轮使用独立沙盒，按图冻结客户端视觉时间，服务端继续运行。用同一帧隐藏粒子的回读核对颜色差异和深度，未包含 HUD 或实窗合成，不能用于帧率结论。

| RX 7900 XTX Vulkan，1280×800 | 挖掘草方块 | 放回原位 | 拾取补给 |
| --- | ---: | ---: | ---: |
| V11 变化像素 | 2546 | 825 | 1229 |
| 简化 V6 变化像素 | 2546 | 823 | 947 |
| 关闭 V6 变化像素 | 0 | 0 | 0 |

三轮均从空背包开始，拾取后修订为 3。近战挥动、尝试放置非方块补给和连续两次挖掘都没有生成粒子。最后一组中第一笔生效，背包修订升至 4。三轮退出后均无本轮进程或已采样端点残留。

## 渲染视图边界

角色、地面物品和工业设备都从 `Controller::render()` 借用的只读 `render::View` 读取。每个投影保留来源、就绪条件和修订号，断开、重连、死亡或世代切换会使旧缓存失效。渲染器不会持有整份会话模型，也不会重新解释联网、离线或当前玩家判定。

远景几何通过 `TerrainMesh { solid, water }` 显式传递水面分类。近远交接沿用原票据、层级和顶点预算，上传、回放和场景编译都按这两个顶点流处理。

## 地面物件与遗物

[ground](src/ground.rs) 准备 CPU 显示数据。地面重叠的每件物品各有一个位置和 ID，旧名可共用外观。公共遗物包另列，拾取仍由服务端裁定。[小模型](src/miniatures.rs) 提供网格和变换。[实例绘制](src/gpu/items.rs) 已通过实机离屏专项，桌面接线、遗物标签和拾取亮屑另行验收。

每个 Host 的当前区域保留一份 `ground::Ground::default()`，每次 tick 后调用 `update(&controller.render())`，离开世界也要调用。连接、会话、玩家和生死代次限定 ID 的有效范围。`published()` 代表世界已发布，允许地面为空。暂存页不会进入缓存。在线帧地面戳不变时不访问地面行，遗物包独立比较。漫游没有地面戳，直接核对小集合。

- `ordered()` 按发布顺序返回外观键和实例，`get(id)` 查当前物件。每个 `Instance` 占 16 字节，依次为世界坐标 `[f32; 3]` 和 `u32` ID。绘制端统一传入动画时间，按模型中心自转与浮动，无需改写实例。遗物包用 `remains()` 的显示位置和独立的 `u64` ID。
- 设备保存上次成功交接的 `revision()`，用 `changes_since(uploaded)` 获取差异。首次、换设备或写入中途失败时传 `None`。仅在物件和遗物全部交接成功后更新版本。CPU 版本不能证明已呈现。
- `Drops::Replace` 同帧撤掉两种旧表示，再读 `singles()` 或 `batches()`。最多 1024 件逐件显示，超过时按目录键分批，查不到的键共用 `unknown`。`Drops::Keep` 无需交接。`replace_remains` 单独控制遗物替换。
- `Drops::Patch` 按返回顺序逐条处理。按 `kind` 找批，若 `write` 有值则写入 `index`，随后将实例数设为 `len`，为零就释放。批内末行可补位，不能用槽号作为身份。在线大集合只允许删除，且 ID 唯一、幸存行保序。首项不符直接弹出队首，其余位置二分定位首处不符，再从双端队列移除。中间删除仍可能搬移半个队列的 ID。一次最多交接 16 条补丁。累计移除更多或设备错过中间版本时支持完整替换。
- 只在观察拾取时调用 `candidates(&frame)`，按身体位置查严格小于 2 米的物件，最坏扫描全部发布行。第 17 件或来源失效时放弃反馈。`disappeared(&candidate)` 返回 `None` 表示旧观察失效。触发亮屑仍需本人日志新增、背包修订加一、对应数量增加一且恰好一个候选符合全部条件。不能用候选限制拾取。

### 物品小模型

沿用 [R7 物品造型](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/item_models.gd) 和[配色](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/item_icons.gd)。[目录](src/miniatures/catalog.rs) 包含 22 种方块和矿石、两种道路、七件家具、三种工具、八种补给与材料、五种车辆部件和 16 种设备。普通物品在掌上托起，撬棍、石刀和石锤以手柄为原点。落地后都绕自身包围盒中心旋转。公共遗物包静止，沿用服务端给出的显示位置，水中也不自行推算高度。

- 对 `Ground::singles()` 的外观名或 `batches()` 的 `kind` 调用 `miniatures::ground(id, v6)`。按返回的 `Model.key` 缓存设备网格，保留原批次名以处理补丁。手持用 `held(id, v6)`，两处共用不可变 CPU 网格。目录按需构建，另有三份独立资源，合计最多 66 份。空手无模型，`unknown`、`legacy:*`（包括 `legacy:exa:pipe`）和其他未登记的非空 ID 共用深色黄铜绑带箱，不按旧名称猜测物品。
- `vertices` 为 48 字节的 C 布局。依次为位置、法线、sRGB 三个 `[f32; 3]`，再接 `[f32; 2]` UV 和 `u32` 图案号。`indices` 为逆时针三角形的 `u16` 索引，右手系，Y 向上。上传时可用 `Vertex::linear_rgb()` 解码一次，已有线性数据不要再转换。设备、撬棍、废金属、轮轴和动力机的金属度与粗糙度为 0.46 和 0.36，其余普通模型为 0 和 0.84。
- 单件用 `Model::world(position, seconds)`，时间从该实例出现起算，相同快照不重置。批绘每批共用 `ground_local(seconds)`，先应用局部矩阵再加实例位置。该矩阵已减去 `center`，缩放到 0.38 米，按每秒 0.65 弧度旋转，中心在 0.28 米上下浮动 0.028 米。法线只取旋转并归一化，剔除需包含运动范围。手持改用 `wrist(detailed)` 相对手腕装配，`detailed` 对应 V11，`grip` 标记工具握点。
- V6 关闭时手持为空，地面统一复用 [共享旧掉落箱](../client/src/presentation.rs)，保留米制尺寸、UV、图案和体素材质基值，木纹采样留给绘制端。两档都用 `miniatures::remains()` 取得公共遗物包，传入 `Ground::remains()` 的显示位置。包体无自转和浮动，`REMAINS_LABEL` 给出面向相机的文字、相对锚点和样式，7 米限制仅用于标签。

[CPU 专项](src/miniatures/tests.rs) 对照 [R7 物品测试](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/item_visual_v6.gd)，核对正式注册表、网格、材质、两档握持、变换、回退及单件与十万件批次切换。未绘制标签、手臂、动作和二维图标，未验证 GPU 颜色、明暗截图、手套穿插、动作中不同视场的近面与准星避让。原图形专项仍需保留。

### 地面物件的桌面接线

1. 每次 tick 更新 `Ground`，包括跳绘和断开。取得可绘制的纹理后，用 `Renderer::update_items(&ground, startup.features.v6, seconds)` 上传当前发布。离开世界时即使没有纹理也交接空投影，释放旧批次与网格。时间取同一单调时钟的非负有限 `f64` 秒数。跳绘时可以暂缓上传，避免向未提交的队列堆积补丁。
2. 沿用地形的 `Renderer::update`。同一帧把相同秒数传给 `encode_with_items(encoder, color, depth, camera, size, seconds)`，得到 `(Draws, ItemDraws)`。原 `encode` 仍只绘制地形与天空。物件与地形共用投影和反向深度，在不透明地形之后绘制，再恢复相机绑定绘制透明水面。每次编码后先提交，再更新下一帧。生产路径不回读、不等待 GPU。
3. `ItemUploads` 分别记录散落物和遗物行数、写入行数、散落物批数、移除数、撤下批数及网格增减。`instance_bytes()` 只计实例数据。每行 20 字节，前三字为位置，随后是 ID 和出生相位，遗物最后两字为 ID 低位和高位。`ItemDraws` 的 `calls`、`drops` 和 `bags` 计已编码的绘制调用和实例，包含视锥外和遮挡物件，不能当作可见像素数或 GPU 完成证明。
4. 单件按 ID 和模型保留第一次成功交接时的相位，同类共用网格和实例缓冲。换代、切回单件或重新开启 V6 时从零开始。大集合按批次同相，稳定帧仅更新每种网格的变换和材质。遗物和旧箱始终静止。切换 V6 只重建散落物，移动遗物不重传散落物。跨多版删除直接重建当前批次。同步交接失败时丢弃两组资源，下次完整上传。设备故障按上方步骤停用旧设备，重建后单件相位重新起算。

## 首页河谷

`gpu` 特性提供独立的 `landscape::Landscape`。它只绘制首页背景，不启动会话或加载玩家世界。左侧为菜单留空，右岸是两座储罐和一座塔。关闭动效时，水波和风中的枝叶一起固定在零秒。桌面程序已接入该场景，[菜单实窗验收](../../docs/r10/native-menu.md)记录了河面动效、页面切换和缩放结果。

宿主用已有的设备、队列和表面格式调用一次 `Landscape::new(device, queue, format)`。每次提交前调用一次 `encode(encoder, view, [width, height], seconds, motion)`，传入非零物理尺寸、有限秒数和动效开关。视图须与尺寸和格式一致，使用单采样 RGBA8 或 BGRA8 sRGB。随后加载颜色附件叠加界面，由宿主检查 `Faults`、提交和呈现。换设备或格式时重建，缩放只需传入新尺寸。

构图、配色和几何取自项目的 [Godot 河谷](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/menu_landscape.gd)、[工业模型](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/industry_models.gd)与[植被](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/vegetation_assets.gd)。沿用 16∶10 下 50° 的竖直视场和 6° 俯角，窄窗偏移视锥并适当扩大视场。近松向外移以露出右罐。云层参考[原日光天空](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/daylight_sky.gdshader)，石材、草地和树皮改用程序纹理，未添加外部素材。场景一次合批，逐帧绘制 2048² 日影、半分辨率平面倒影和 4 倍多重采样主画面。可对照日光方向、层次、遮挡和动态范围。金属的天空反射是近似，水面没有折射，未复现 Godot 的照片贴图、完整材质和全局光照。展示模型不含设备业务逻辑，不能据此验收游戏世界的工业、植被或 GI。

## 验证

仓库根目录，Windows PowerShell。默认测试仅覆盖 CPU。开启 `gpu` 后，实机测试仍默认忽略。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
cargo +stable test --locked --jobs 2 -p exa-native-renderer
cargo +stable test --locked --jobs 2 -p exa-native-renderer --all-features
cargo +stable clippy --locked --jobs 2 -p exa-native-renderer --all-targets --all-features -- -D warnings
```

### 地形材质 CPU 专项

沿用上面的环境变量，先对照[原件清单](../../assets/textures/sources.json)核查文件和摘要，再单独生成整组 mip。计时只含 `Maps::load()`，不含测试断言、GPU 上传和画面渲染。

```powershell
$root = 'assets/textures'
$records = Get-Content -Raw "$root/sources.json" | ConvertFrom-Json
$actual = (Get-ChildItem "$root/*.jpg" -File).Name
if ($records.Count -ne 12 -or (Compare-Object $actual $records.file)) { throw 'Source manifest mismatch' }
foreach ($record in $records) {
    $file = Join-Path $root $record.file
    $sha = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
    $md5 = (Get-FileHash -LiteralPath $file -Algorithm MD5).Hash
    if ($sha -ne $record.sha256 -or $md5 -ne $record.md5) { throw $file }
}
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --lib --features gpu materials::tests::real_maps -- --exact --ignored --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --lib --release --features gpu materials::tests::real_maps -- --exact --ignored --nocapture --test-threads=1
```

本机 Windows 单次测量，Debug 用时 1.469 秒，Release 用时 106.69 毫秒。两次各生成 46,137,332 字节的紧密 RGBA8 数据，约 44 MiB。此值不含解码期间的临时分配、内嵌 JPEG 或设备资源。

### 地面投影 CPU 专项

沿用上面的环境变量。每条命令单独启动普通 release 测试进程，使用内存中的真实分页和世界发布接口。十万件分 25 页。分散组含绷带、石块、木板和四万个不同旧名。按源序逐件核对 ID、坐标位模式、外观及固定摘要。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --release --lib ground::tests::load::coincident -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --release --lib ground::tests::load::scattered -- --ignored --exact --nocapture --test-threads=1
```

原线性扫描版的 Windows 单次测量如下。稳定段在一次空增量后重复更新并查询交接差异，访问地面行数为零。移除段每次删一件，共 32 次，累计比对 3,199,504 个 ID、补位 32 次，余 99,968 件。计时排除夹具、协议发布和逐项核验，不代表 GPU 耗时或实际游戏帧率。

| 十万件 | 批数 | 首次构建 | 稳定 10,000 次合计 | 首次移除 | 移除中位数 | 移除最大值 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 同类同位 | 1 | 3.297 ms | 63.5 µs | 280.1 µs | 267.4 µs | 292.8 µs |
| 异构分散 | 4 | 7.856 ms | 63.3 µs | 264.2 µs | 266.95 µs | 279.1 µs |

Linux 上按同一组命令复测，原版见 `target/linux-r10/ground-3mseh6ub`，双端队列版见 `target/linux-r10/ground-eTubQlmd`。两组均从队首连续移除 32 次，累计 ID 比对降至 32 次，补位次数和前后摘要均相同。单次运行，纳秒级计时包含时钟开销，不能外推到任意位置的删除。客户端发布仍保留连续数组，服务端及客户端的数组搬移未计入下表。

| 十万件 | 原版移除中位数 | 新版移除中位数 | 新版移除最大值 | 新版首次构建 |
| --- | ---: | ---: | ---: | ---: |
| 同类同位 | 191.459 µs | 150 ns | 920 ns | 3.043 ms |
| 异构分散 | 192.748 µs | 150 ns | 880 ns | 6.216 ms |

另有[跳帧回归](src/ground/tests.rs)，128 次更新各跨过两批共 16 次删除及空帧，混合首尾、中部和分散位置。每轮逐件核对权威顺序和索引，按补丁重放后与完整批次比较。

### 实机验收

`Renderer::set_horizon` 可选默认 `Layered`、`Standard` 或诊断用 `Clear`。仅在本次地形更新有在线视图时为实体地形和水面叠加距离大气，断开或重置后停用。参数、回读和限制见[地形大气对照](../../docs/r10/native-horizon.md#地形大气对照)。

[联机远景与离屏深度](../../docs/r10/native-horizon.md)使用独立单人沙盒和 Release 渲染器，核对森林完整覆盖、同机位远景开关、飞行跨列、传送与落地重开。仅森林等待全覆盖，其他机位单列实际进度。

仅在实机独占时段运行下列测试。指定本机核实过的 Vulkan 硬件全名，拒绝软件回退。图形命令前后按[设备检查](../../docs/r10/terrain-buffer-benchmark.md#口径与复跑)记录显卡、驱动、进程和系统事件。设备丢失、重置或隔离异常立即停止，保留原件。

```powershell
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
$d = Join-Path $env:CARGO_TARGET_DIR ("m3c-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $d -ErrorAction Stop
$env:EXA_M3C_DIR = $d
$env:EXA_IDENTITY_PATH = Join-Path $d 'identity'
$env:EXA_SAVE_PATH = Join-Path $d 'world.bin'
$env:EXA_CERT_PATH = Join-Path $d 'server.cert.der'
$env:EXA_SETTINGS_PATH = Join-Path $d 'settings.cfg'
$env:EXA_COLUMN_DESIGN_PATH = Join-Path $d 'column-design.json'
$env:APPDATA = Join-Path $d 'roaming'
$env:LOCALAPPDATA = Join-Path $d 'local'
$env:USERPROFILE = Join-Path $d 'profile'
$env:HOME = $env:USERPROFILE
New-Item -ItemType Directory -Path $env:APPDATA,$env:LOCALAPPDATA,$env:USERPROFILE
cargo +stable test --locked --jobs 2 -p exa-native-renderer --features gpu --test offscreen -- --ignored --exact live_demo --nocapture *> "$d/gpu.log"
$LASTEXITCODE
```

测试在新建的 `offscreen/` 内保存设备信息、PNG 和逐像素小端 f32 深度。使用虚拟输入，不开窗、不开服。核对加载途中、完整近区、竖屏、转身和断开后的回读。完整漫游的正中视线应先击中石墙，转身后落在草地。离屏回读只证明该次提交和指定像素行为。漫游没有在线远景和水体，无法据此验收联网、透明排序、实窗输入或完整画质。

### 世界画面抗锯齿

桌面每帧按设置调用 [set_fxaa](src/gpu/fxaa.rs)。启用时 `encode_world` 先把世界颜色映射到与输出同尺寸、同格式的 sRGB 颜色纹理，再由[方向滤波](src/gpu/fxaa.wgsl)按局部亮度差决定是否沿边缘搜索，单侧最多 8 个像素。保留原像素透明度和场景深度。文字与界面在此后叠加。切换尺寸只替换输入资源，关闭、重置或返回标题释放中间目标。该滤波会柔化细叶和部分材质细节。

[离屏回归](src/gpu/fxaa/tests.rs) 沿用上方空目录和设备守卫，用 `EXA_M10O_DIR` 替换 `EXA_M3C_DIR`。执行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --all-features --lib gpu::fxaa::tests::edges_and_roaming -- --ignored --exact --test-threads=1 --nocapture`。

`target/m10o-fxaa-1797901359009/02-vulkan` 首次比较时植被还在分批上传，两次观察到的深度不同。修正测试准备后，`04-vulkan` 在 RX 7900 XTX 上通过。斜线处 128 个像素出现中间色，竖边和平坦区域均保持原色，透明度与深度不变。漫游场景固定 62 批 2043 株，1024×640 有 8954 个像素至少一通道改变超过 5 级，深度逐字节一致。重复绘制同图，缩至 640×399 后再关闭并恢复原尺寸，与首帧颜色和深度一致。未验证该选项下的实窗和实际帧率。

[多重采样](src/gpu/msaa.rs) 由桌面按适配器与颜色格式选择。在 sRGB 输出下，若 RGBA16Float、RGBA8Unorm 与 Depth32Float 均支持 2×，创建设备时请求 `msaa_features` 返回的扩展特性。否则把 2× 请求提升至 4×。每帧先 `set_msaa` 设置 1、2 或 4 个样本，再配置 FXAA 和 TAA，三者互斥。仍传入单采样输出视图。桌面创建设备后调用 `prepare_msaa`，提前建立 4× 和可用的 2× 世界绘制与深度解析管线，持续保留到渲染器释放。其他调用方可在第一次选档时按需创建。缩放或切档只保留一套匹配当前尺寸与采样数的多重采样附件，复用地形、物品网格、设备实例和材质。1280×800 的 4× 场景颜色、环境漫反射和深度附件按像素计算额外占 62.5 MiB，独立的单采样场景颜色和环境漫反射占 11.71875 MiB，未计驱动开销。

光学水面使用多重采样深度测试和[最近深度](src/gpu/msaa.wgsl)取样。反向深度取所有样本的最大值，水面与降水不写深度，颜色在最后一遍解析。仪表和遗物文字复用单采样的最近深度，避免从遮挡边缘漏出，代价是部分覆盖的边缘可能少显示文字。

按上方 FXAA 步骤使用 `EXA_M10P_DIR`，分别在新目录运行 [gpu::msaa::tests::coverage_and_world](src/gpu/msaa/tests.rs) 和 [gpu::water::tests::multisampled_bed](src/gpu/water/tests.rs)。前者需要硬件原生支持两种采样数。引入[世界颜色映射](../../docs/r10/native-quality.md#世界颜色映射)前的实测记录在 `target/m10p-msaa-1797901571526`。

- `05-msaa` 在单采样基准图完成后进程访问冲突，未见驱动重置事件。后续按采样数分开编译深度读取，把测试中的动态片元掩码改为固定管线掩码。没有单独归因。
- `07-bed` 在 4× 下两个时刻水面改变 483077 个像素，深度不变，不透明回退改变深度。恢复同一时刻后颜色和深度都相同。
- `09-mask` 和增加实际附件采样数断言的 `11-msaa` 均通过。黑底白色覆盖在 2× 下得到 0、188、255，在 4× 下得到 0、137、188、225、255。部分覆盖时深度均为 0.75，空处为 0.25。漫游转到 2× 后 12925 个像素颜色改变，再转到 4× 改变 14087 个，关闭后与基准完全一致。实窗结果见[工业沙盒](../../docs/r10/native-industry.md#世界多重采样回归)。

[时间抗锯齿](src/gpu/taa.rs)在第一帧不偏移相机，后续使用居中的八个子像素偏移，每个世界帧必须单独提交。[重投影](src/gpu/taa/history.rs)使用前后两帧相机的相对位移。世界或角色切换、失焦导致作用域变化、视野或尺寸改变、跨帧超 250 ms、移动超 2 米或朝向点积低于 0.9 时，重新从首帧开始。1280×800 下当前颜色、两组历史颜色和深度共占约 19.53 MiB。

[合成](src/gpu/taa.wgsl)对上一帧四个相邻像素逐个检查反向深度，相差超过较大值的 2.5% 则不采纳。用当前 3×3 邻域限制历史颜色，再在线性空间按权重混合，历史最多占 7/8。界面和仪表文字后画，深度遮挡使用本帧偏移后的深度。没有独立运动矢量，移动物体、水面和透明物仍可能拖影，细叶和高频纹理会变软。

沿用 FXAA 设备守卫，以 `EXA_M10Q_DIR` 指定新目录，执行 [gpu::taa::tests::reprojection_and_roaming](src/gpu/taa/tests.rs)。`target/m10q-temporal-1797902028976/02-taa` 在 RX 7900 XTX Vulkan 通过。黑白交界移动一像素时，同深度得到约 188 的中间色，深度突变后没有旧色。漫游固定机位和时刻，前后两个八帧周期逐通道相邻帧绝对差之和分别为 9479259 和 6650550。横移 0.4 米沿用历史，突然转向和缩小窗口后分别与关闭 TAA 的同机位颜色及深度完全一致。[TAA 实窗切换](../../docs/r10/native-quality.md#实窗切换画质)已核对，长时帧率待验。

### 世界方向光阴影

桌面进入世界时用 [set_shadows](src/gpu/shadow.rs) 传入当前设置的阴影档，返回主菜单后释放世界深度数组。每个世界帧沿当前太阳或月亮方向绘制独立反向深度，计算[分层投影](src/gpu/shadow/projection.rs)时把中心对齐到纹理像素。采用以相机为中心的径向距离，和 R7 相同的分层比例不保证边界像素一致。

| 档位 | 分层半径（米） | 每层边长 | 深度数组 |
| --- | --- | --- | --- |
| 低 | 12、48 | 1024 | 8 MiB |
| 中 | 18、72 | 1024 | 8 MiB |
| 高 | 10、25、50、100 | 1536 | 36 MiB |
| 极高 | 14.4、36、72、144 | 2048 | 64 MiB |

按光照空间包围盒剔除实体地形，保留相机外投影。远景仅用步长 1 的已选瓦片。已安装设备沿用实体实例缓冲，预览不投影。[光照采样](src/gpu/shadow.wgsl)在各层末尾 10% 平滑过渡，四次双线性深度比较只调制直射光。地形、模型、草叶和光学水面可接收阴影。角色、载具和地面物品可投影。[额外植被](src/gpu/foliage/wind.wgsl)两面均投影，随风摆动和距离渐隐与主画面共用变换，阴影层单独剔除批次。低角度下可能漏光，法线偏移可能使细小物体和投影稍有分离。

沿用抗锯齿专项的独占设备和空目录检查，指定 `EXA_M10R_DIR`，运行 [gpu::equipment::tests::shadows::directional_light](src/gpu/equipment/tests/shadows.rs)。证据在 `target/m10r-shadows-1797902417707`。首次 `02-shadows` 的合成设备所在区块未发布，设备正确被过滤。补发区块后 `04-shadows` 通过，再加入落地设备对照并限制远景投影层级，`07-shadows` 在 RX 7900 XTX Vulkan 上通过。

1024×640 固定漫游机位，低至极高四档日照下分别有 51258、50261、48599、48474 个像素至少一通道变暗超过 5 级，月光高档为 46022 个。每组与关闭阴影时深度和透明度相同。4× MSAA 下预览的 94 个部件未投影。悬空罐装好后每层 15 批，在预览范围外且深度不变处有 15051 个像素红通道变暗超过 8 级。移至地面后阴影与罐底相接，9157 个像素达到同一变化量且深度不变。[工业实窗](../../docs/r10/native-industry.md#方向光阴影回归)另验高档。未测持续移动的开销和全距离阴影覆盖。

[角色和载具](src/gpu/actors.rs)逐关节复用同帧姿态。可见实例排在前面，视锥外但与最外层光照区域相交的实例排在后面。世界画面只绘制前者，阴影层使用两者。第一人称手臂、手持物和碎屑不投影。地面物品与遗留包复用各自的实例缓冲和[摆放变换](src/gpu/items/placement.wgsl)，包括单件出现时的相位。每层仍提交全部物品批次。[十万件密排](../../docs/r10/native-quality.md#十万件地面物品)的两组高档对照中，四层物品投影使 GPU 中位耗时增加约 5.0 至 5.3 毫秒。

同上指定 `EXA_M10T_DIR`，精确运行 [gpu::shadow::tests::moving_casters](src/gpu/shadow/tests.rs)。`target/m10t-dynamic-1797903171903` 的 `04-dynamic` 和 `05-dynamic` 分别因夹具的 NPC 编号不在高半区、同一来源内新增掉落物而被拒。修正编号并为掉落物另起来源后 `06-dynamic` 通过。冻结呼吸并补画内外同模型混合对照后 `08-dynamic` 通过。高档四层，1024×640 漫游地形，合成角色在画内、画外分别使 2123、2626 个深度不变的像素红通道降低超过 8 级。停放车辆、单件补给、遗留包分别为 2927、267、309 个。画外同模型实例加入后主画面深度逐字节不变，第一人称空手无投影，全部移除后颜色和深度恢复。

指定 `EXA_M10U_DIR`，精确运行同文件的 `gpu::shadow::tests::wind_and_shade`。`target/m10u-wind-1797903480682` 的 `04-wind` 用 0 与 1.7 秒两组叶片位置，逐像素排除植被自身、背景和关闭阴影仍会变色的表面，要求开关阴影时世界深度完全相同。V3 与 V4 分别在 7791 与 7809 个静态表面像素上测得红通道变化超过 8 级。关闭植被后投影批次归零，重新启用并等待上传后恢复原画面。另用 `05-leaves`、`06-dynamic` 回归[距离渐隐](../../docs/r10/native-vegetation.md)和角色、物品投影。均为 RX 7900 XTX Vulkan 离屏。

### 近区体素间接光

桌面在每次地形更新前调用 [set_indirect](src/gpu/indirect.rs)。选项开启时，[缓存](src/gpu/indirect/cache.rs)按实际上传的近区票据复制方块，512 个槽各有 4096 字节，另有 8192 字节的有符号坐标和有效位。进入世界、换源或位置跳变至少 16 米后，等脚下为中心的 7×7 列 392 段齐全且队列清空再启用，漫游只需固定 4×4 列。天气下一帧读取就绪状态。关闭后释放体素页和两幅光照历史。

[计算着色器](src/gpu/indirect/integrate.wgsl)每帧在 48³ 个一米格中心各取两对反向射线，沿体素边界检查最多 24 次、最远 16 米。命中后按材质类别估计反射率，再沿日月方向测遮挡，并加入上一帧的漫反射。未命中时估计半球环境光，水视为透光。两幅 RGBA16F 纹理共 1728 KiB，按相机整数位移重投影，按有效权重做三线性插值。36 帧渐入，距相机 16 到 23 米渐退。地形、植被、角色、设备和掉落物都接收间接光。只有近区地形参与反弹，动态物体和设备仍只投方向光阴影。薄墙、未知区交界和移动中的历史可能漏光。这套局部算法与 R7 SDFGI 的覆盖范围和采样方式不同。

沿用方向光阴影的独占守卫，改用全新 `EXA_M10W_DIR`，单跑 [gpu::indirect::tests::roaming_bounce](src/gpu/indirect/tests.rs)。`target/m10w-indirect-1797903909663/02-bounce` 在 RX 7900 XTX Vulkan 验证负坐标处草地偏绿、土壤偏红和密闭探针变暗。640×400 漫游 128 段首次上传，下一帧零上传。第 61 帧有 615570 个颜色通道值相对首帧变化超过 5 级，各采样帧深度一致。关闭、切换阴影并重开时首帧与基准逐字节相同。

#### 森林过渡

[forest_transition](src/gpu/horizon/diffuse.rs) 用 [远景单人隔离](../../docs/r10/native-horizon.md)的 Vulkan 守卫、全新 `EXA_M10X_DIR` 和 release 精确测试 `gpu::horizon::diffuse::forest_transition`。真实单人沙盒开启飞行，传送到 (−191.5, 37, 11.5)，按游戏眼高加 1.58 米，固定偏航 0、俯仰 −0.24 和 72° 视野。每帧从 1280×800 的 sRGB 图中按 [R7 采样区域](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/quality_gi.gd)取 16200 点，保留第 0、1、3、12、24、36、60 帧图。日历和风继续推进。无 HUD、手臂或显示器扫描输出。读回、写图与低速组至少 50 ms 的帧间隔均会影响用时。

`target/m10x-forest-gi-1797904268704` 的 `09-focus` 实测 143 个非空近区段、6786 个附加植被实例。开启前末帧为 95.398。虚拟失焦和恢复时输入上下文已换，光照连续到第 62、63 帧，亮度 43.370、43.538。关闭后为 95.387，低档为 95.431。

| 过渡 | 首帧 | 第 60 帧 | 最大相邻变化 |
| --- | ---: | ---: | ---: |
| 首次到达 | 95.386 | 43.782 | 2.026 |
| 手动恢复 | 95.388 | 43.780 | 2.030 |
| 低档回高档 | 95.393 | 43.782 | 2.027 |
| 慢速重新开启 | 95.379 | 43.779 | 2.024 |

两次停服后均核对存档锁和身份锁。重开时来源变化，角色落地，首帧光照重新开始。最初两轮分别错误沿用飞行高度和植被计数，保留失败记录。修正后先以原机位核对 6786，再用落地后实际眼高 37.582 重新选择并独立计数 6804 个实例。`07-live` 通过后补入失焦验证。亮度曲线验证收敛，不评价与原引擎的画质差异或持续帧率。

### 照片材质离屏专项

在全新目录沿用上述隔离环境，将 `EXA_M3C_DIR` 换为 `EXA_M3F2_DIR`。仅在 AMD Radeon RX 7900 XTX 独占时段执行，每条图形命令前后独立检查设备。原有 `live_demo` 另开目录验证未安装路径。

[邻接效果专项](src/gpu/material/tests/offscreen/surface.rs) 对照 [R7 材质墙](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/surface_v4.gd)。另起新目录，变量改为 `EXA_M10M_DIR`，测试名改为 `gpu::material::tests::offscreen::surface::tagged_wall`，输出目录为 `surface/`。使用正交投影固定每格 192×192 像素，先在 4 米核对完整材质，再关掉有机材质去重复来单独检查边缘与遮蔽，最后比较 42 米和关闭倒角、接触遮蔽的结果。每组比较都要求深度完全一致。

本机 `target/m10m-surface-1797900870372/02-wall` 保存 11 对颜色与深度。按每像素 RGB 三通道绝对差之和除以 255 后取区域平均，变化项要求大于 0.001，不变项小于 0.0001。完整材质的泥土差为 0.04192，未标记面为零，从 V4 切回 V3 后与初帧逐字节相同。

- 独立检查中草边 0.20548、上有草地的泥土 0.18925、湿沙 0.16351、邻苔石 0.01965、苔石 0.08461、松针 0.03587、外露边 0.01740、接触遮蔽 0.01373。
- 草地下部、干沙、内部接缝、裸土与邻水冰面差值均为零。远处和关闭对应开关时，外露边及接触遮蔽均无变化。
- 同轮 `03-legacy` 的原照片材质专项复跑通过。以上为受控合成面，实际地形的顶点覆盖见[八个机位的诊断](../../docs/r10/native-vegetation.md#实际顶点标签)。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --features gpu --lib gpu::material::tests::offscreen::terrain_materials -- --exact --ignored --nocapture --test-threads=1 *> "$d/gpu.log"
$LASTEXITCODE
Get-ChildItem "$d/materials" -File | Get-FileHash -Algorithm SHA256 | Export-Csv "$d/hashes.csv" -NoTypeInformation
```

[专项](src/gpu/material/tests/offscreen.rs)在 `materials/` 保存 1024×512 的 PNG、深度和适配器信息。真实漫游使用相同相机和补给，测试墙则用跨负坐标的两段共享网格，覆盖图案 1–14。墙上每格核对正面深度，半高道路只量下半格。下表是本机一次回读，按 RGB 最大通道绝对差统计，所有比较的深度字节一致。

| 比较 | 通道差阈值 | 超过阈值的像素 |
| --- | ---: | ---: |
| 漫游安装前与安装后，9 批地形、1 件补给 | 4 | 434,813 |
| 石阶接触遮蔽开关 | 2 | 93,272 |
| 测试墙原图与各层均色，保留法线和粗糙度 | 3 | 228,325 |
| 测试墙法线开关 | 3 | 233,240 |
| 石木近景微细节开关 | 1 | 116,337 |
| 草叶减重复开关 | 3 | 142,546 |
| 斜视圆角开关 | 3 | 4,193 |
| 石木近景风化开关 | 0 | 7,011 |
| 关闭后与安装前、同设备重建后与重建前 | 0 | 各 0 |

风化差异较弱，草地偏黄褐，背光砖墙较暗。固定光照离屏图尚未验证运动闪烁、真实远景接缝、水面混合、设备丢失恢复或与 Godot 的完整画质等价。

### 地面物件离屏专项

地面专项也须单独执行前后守卫。沿用上面的隔离设置并新建一套目录，改用下列命令。

```powershell
$env:EXA_M3E3_DIR = $d
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --all-features --lib -- --ignored --exact gpu::items::tests::offscreen::ground_items --nocapture --test-threads=1 *> "$d/gpu.log"
$LASTEXITCODE
```

本机 RX 7900 XTX Vulkan 实测，`items/` 保存 320×192 PNG、逐像素深度和各批有效实例的显存副本。漫游实测补给旋转、石墙遮挡和断开。同类先后出现使用可修改的漫游夹具。分页和遗物使用内存里的正式发布接口，1,026 件实例分四批提交绘制，只有首件位于视锥内。移除首件并补位后画面清空，切换至 1,024 件时仍为空。另核对织带颜色、旧箱与遗物静止和遗物移动。十万件同位组开启 V6，分散组关闭 V6 以验证四批共用旧箱模型。两组只回读缓冲，逐行核对 ID、坐标和批内顺序。各组首次上传 2,000,000 字节，稳定帧零实例写入，四次补位共 80 字节。跨过两版和在同一设备上重建渲染器后均完整恢复 99,994 行。本专项未实测驱动丢失、在线传输、水面与物件叠加、实窗或手持效果。十万件另有[实际绘制计时](../../docs/r10/native-quality.md#十万件地面物品)和[双窗口实测](../../docs/r10/native-drops.md)。

### 首页离屏专项

只验证首页时，沿用上面的设备守卫和隔离环境，在全新目录中将 `EXA_M3C_DIR` 改为 `EXA_M5D_DIR`，用下列命令替换漫游测试。

```powershell
cargo +stable test --locked --jobs 2 -p exa-native-renderer --features gpu --lib -- --ignored --exact landscape::tests::daylight --nocapture *> "$d/gpu.log"
$LASTEXITCODE
```

`river/` 保存 1280×800、913×511 和 600×800 的 PNG 与 `stats.txt`。核对塔、两罐、岸线和水面时，单独将对应批次的反射率清零，统计指定矩形中任一通道变化超过 3 级的像素。另测右罐受光与背阴处、左罐倒影、两种颜色格式、缩放后冻结帧及两次运动差异。像素变化范围不代表帧率。

### 屏幕空间环境遮蔽

完整世界入口使用可采样的单采样反向深度，并在颜色映射前单独衰减环境漫反射。调用方可检查 `Draws.screen_contacts`。见[算法、资源和离屏验证](../../docs/r10/native-quality.md#屏幕空间环境遮蔽)。

### 屏幕空间反射

在不透明场景与透明层之间追踪半分辨率反射。多种采样数共享同一份天气屋顶高度，切换后无需等待地形修订。调用方可检查 `Draws.screen_reflections`。见[算法、湿地切档与倒影回归](../../docs/r10/native-quality.md#屏幕空间反射)。
