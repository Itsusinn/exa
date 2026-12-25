# 原生世界天气

## 日月与云层

[桌面循环](../../crates/native-desktop/src/main.rs)在每次模拟更新后仅向环境驱动取一帧。[客户端](../../crates/native-client/src/weather.rs)从日历秒数、已知地表与当前会话计算天气，混音和绘制共用同一帧。同步跳变、角色换代、停止及关闭 V7 由驱动清理。没有天空样本时显示静态 08:00。离线漫游固定早晨。首页河谷独立运行。

[天空](../../crates/native-renderer/src/gpu/sky.wgsl)沿用 R7 日月轨迹、星点、两层五级噪声云和闭合漂移路径。太阳或月亮随高度切换，只有一个直射光源。地平线雾与粗糙反射使用低频天空，水面反射包含云，日月圆盘仅绘制在背景。[统一照明](../../crates/native-renderer/src/gpu/lighting.rs)把主光与雾色从 sRGB 转换到线性空间。照片地形、程序地形、人物、手部、载具、物件及设备共用光向与亮度。开启[间接光](../../crates/native-renderer/README.md#近区体素间接光)时由近区体素探针调制环境漫射，等待期间使用半球补光。日月方向驱动[分层阴影](../../crates/native-renderer/README.md#世界方向光阴影)，[世界颜色映射](native-quality.md#世界颜色映射)使用固定曝光和白点。水体随天光变色，完整水面和自然降水实窗仍待验收。

## 对照方法

按[实窗守卫](native-window.md)检查设备和进程，使用本树独立 target、无构建包装器，独占运行。设 `EXA_R10_ADAPTER=AMD Radeon RX 7900 XTX`，`EXA_M10E_DIR` 指向 target 下新建空目录。每轮独立编号。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --all-features --lib gpu::lighting::tests::world_cycle -- --ignored --exact --test-threads=1 --nocapture
```

[离屏测试](../../crates/native-renderer/src/gpu/lighting/tests.rs)使用真实漫游地形、照片材质和虚拟输入。固定相机与物件时间，指定天气样本，不改权威日历。每张 1024×640，保存 sRGB 颜色与反向深度。按深度零和非零分别统计 RGB 字节均值。测试还以 08:00 日照方向为相机轴，按[原日月脚本](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/sky_cycle.gd)读取盘心与右侧两个位置的加权亮度。

| 样本 | 背景 | 非零深度 |
| --- | ---: | ---: |
| 08:00 | 186.85 | 108.60 |
| 12:00 | 185.01 | 115.27 |
| 12:00 满云 | 163.51 | 75.58 |
| 17:51 | 142.03 | 60.14 |
| 20:00 | 70.18 | 40.32 |

Vulkan 实测五种光照的深度逐字节相同，恢复清晨后颜色和深度均相同。单独移动云层后，背景有 136045 个像素红通道变化超过 12。日月盘心均为 1，右移 55 像素分别为 0.756 和 0.413，右移 120 像素分别为 0.639 和 0.212。两次独立回读见 `target/m10e-sky-1797897408811` 下 `06-vulkan` 和 `10-vulkan`，第二次追加同轴亮度断言。含前期编译诊断的 67 项清单 SHA256 为 `F05068BDFAB13DA260C682393D7BD7B8F800C2F912D38D52CB59E2869753F48C`。

[远景实窗](native-horizon.md) `0eb6a4bc284b475aabcc955264f24f4c` 使用隔离非输入桌面与单人回环。6546 帧、75 批、63.478 秒，森林首次完整覆盖 81 根 82944 列。五图人工检查及独立复核通过，20 组替图和 9 项事件变化均被拒绝。两次停服，退出后本机端点为零。相邻 `.logs/verified-sha256.csv` 共 44 项，SHA256 为 `3595A0314DE6D79843E94B20B77E9FD5917B44C2D64562277DD67D8850B82017`。五图均在 08:00，未证明实窗跨昼夜变化。雪面高光、远树轮廓和重开时的远景加载仍需改进。

## 降水与湿润

[天气缓存](../../crates/native-renderer/src/gpu/weather.rs)沿用客户端 33×33 有符号高度表，Z 为行，X 为列。修订或原点变化时保留最新 4356 字节，随下一次有效绘制上传。视点沿任一水平轴偏离中心超过 2 米时停用。关闭天气、切回单独测光和重建设备都会撤下这一帧的数据。

[降水绘制](../../crates/native-renderer/src/gpu/weather.wgsl)在水面之后批绘雨丝、雪花与溅水，上限分别为 8192、4096 和 768 个实例，使用反向深度测试，不写深度。风与 64 秒循环相位来自同一环境帧。未知列禁止降水，已知全空列允许降水但没有溅水。顶点和片元都检查屋顶，颗粒在距离眼位 10 至 14.5 米间淡出。[照片材质](../../crates/native-renderer/src/gpu/material/light.wgsl)对近区露天非树叶顶面施加湿润、粗糙度和法线变化，雨停后仍可有余湿。实际落雨不改变服务端天气规则、存档或地形。

按上文设备和守卫要求，改用 `EXA_M10F_DIR` 指向新的独立目录，执行[天气回读](../../crates/native-renderer/src/gpu/weather/tests.rs)。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --all-features --lib gpu::weather::tests::precipitation_and_wet_surfaces -- --ignored --exact --test-threads=1 --nocapture
```

实测使用漫游仓房及真实地表，固定光照，指定天气。另替换三组高度表验证未知、整体遮挡和旧位置。三组图与干燥基准逐字节一致。分离雨丝、溅水和潮湿后，分别改变 3215、167、366943 个像素。按深度反投影，取样的 1140 个屋顶下地板像素和 1786 个补给像素均未受湿润影响，13152 个露天地板像素均变化。各对照深度不变。

首轮要求半强度雪在单帧改变超过 500 个像素，实测 245，保留失败。只修改测试，改看连续四次取样，每次变化须在 100 至 5000 之间，两帧间变化须超过当帧对干燥图的变化，累计覆盖和累计运动各须超过 500。间隔 0.12 游戏秒，四帧分别变化 245、265、293、333 个像素，相邻帧分别变化 510、558、626 个像素。能看到稀疏雪花，未测持续运动闪烁。

证据 `target/m10f-rain-1797897811641` 下 `04-vulkan`、`06-vulkan` 和日月复测 `08-cycle`，93 项清单 SHA256 为 `BD26727DDE66D40BD2D9F2A26B7F5CAED15F04BD72A33AC9B7741FEB720AF9E7`。该仓房中没有水面，雨纹另用水域核对。

## 水深与波纹

[桌面](../../crates/native-desktop/src/gpu.rs)在发布天气后为渲染器指定同一帧的单采样深度视图和单调秒数。仅在视图变化时重建绑定。存在可见水面时，先完成实体、预览与碎屑，再以只读深度重开绘制，最后叠加降水。关闭水面效果时随地形直接绘制不透明方块。没有可采样深度的工具可以保留简化透明路径。

[水面着色](../../crates/native-renderer/src/gpu/water.wgsl)以同一条视线的反向深度比换算水面至最近不透明表面的距离，按距离衰减透射。没有深度命中按深水处理。七组波纹沿世界坐标运动，结合降雨与天空反射，26 至 48 米间淡出。侧面保持不透明。没有水下折射、岸边物体倒影、屏幕空间反射或水下相机专用效果。

按上文守卫要求设置独立的 `EXA_M10G_DIR`，执行[浅滩测试](../../crates/native-renderer/src/gpu/water/tests.rs)。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --all-features --lib gpu::water::tests::shelf_walls_and_weather -- --ignored --exact --test-threads=1 --nocapture
```

1280×800 合成沙石河床横跨两个区段，使用实际地形网格和程序材质，取景及亮度区域见[原对照](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/water.gd)。浅深亮度差 0.283，低角度关闭额外天空反射后的亮度差 0.117，露出侧壁差 0.341。波纹相隔一秒变化 486726 像素，整小时颜色和深度相同。关闭降水实例，仅开放水面雨纹时变化 75913 像素，未知和屋顶遮挡各为零。证据 `target/m10g-water-1797898128044` 共 40 项，清单 SHA256 为 `CBDAD735B8F34C8AD2F923BFE840E613C2AFD4C39A82E7B7802EFA7D86759E03`。

[生存实窗](native-world.md) `114f1ed0b0d74cfd9f7e7dcf1829bc87` 使用隔离非输入桌面，1058 帧、39 批、15.603 秒，两次停服，退出端点为零。六图可见浅水河床与不同波相，远岸反光有平行条纹。实窗仅为清晨。相邻 `.logs/verified-sha256.csv` 共 45 项，SHA256 为 `24CC17427C3FA57870839655D551E948D3070BB4B562C483A1FE29ABC8610F4B`。这是下述水体补光和波形调整前的版本。

## 河谷与洞穴回放

[原审查脚本](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/review_v7.gd)的机位、时刻和水域亮度区域用于[原生回放](../../crates/native-renderer/src/gpu/horizon/climate.rs)。在同一显卡和守卫条件下，另需独占单人 IPv4 TLS QUIC 回环。每次将 `EXA_M10H_DIR` 设到本树 target 下的全新空目录。使用虚拟输入，测后核查退出、端口和身份锁及存档锁。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-native-renderer --release --all-features --lib gpu::horizon::climate::river_and_shelter -- --ignored --exact --test-threads=1 --nocapture
```

同步到 28803 秒后由控制器发送飞行和传送指令，每站等 392 段及相邻细层到齐，暂停客户端处理，再用独立的 [Replay](../../crates/native-client/src/weather.rs) 采样。每次回读前后已发布日历相同。地形、地表、相机和天空使用线上路径。每组固定视角，未等全部远景生成。保留 23 组 1280×800 PNG 和反向深度。

| 河谷时刻 | 08:00 | 12:00 | 17:45 | 23:00 | 06:00 | 11:36 | 13:06 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 水面加权亮度 | 108.24 | 94.47 | 75.62 | 48.27 | 62.10 | 94.50 | 112.08 |

在 x 为 375 至 699、y 为 435 至 574 的范围各每 4 像素采样一次。晨间要求 100 至 175，夜间须高于 30 且低于晨间的 75%。四种波相下晨间为 108.12 至 108.24，夜间为 48.18 至 48.27。停用 V7 及 V9 后两图相同，均为 112.63。近岸水下可见河床，远岸有弯曲波带。仅关闭降水实例后，河面、林地、雪坡、洞内分别改变 6333、3172、735、0 个像素，深度均未改变。13:06 雨停后仍有湿润。另用[软件混音器](../../crates/native-renderer/src/gpu/horizon/climate/sound.rs)生成 3 秒 48 kHz 双声道河岸 WAV，失焦时下一缓冲全零。复读 PCM16 峰值 2044，归一化均方根 0.01471。

首轮夜间 29.77，缺少局部天光补色。第二轮加入按开阔度变化的水体颜色并压低间接光，晨间降到 98.72。第三轮在露天保留半份环境光，加入交叉波和长波扰动，按原门槛通过。重新测浅滩，浅深差 0.282、天空差 0.115、侧壁差 0.341、波动 482612 像素、露天雨纹 77027 像素，屋顶与未知区域仍为零。

`target/m10h-river-1797898553163` 保留前两轮 `03-run`、`06-run` 和通过的 `08-run/horizon`、`09-shelf/water`。244 项清单 SHA256 为 `DBBD3D1424D925DC6F4CF83A5A4C1E41323700AC38AFA25D1C1369550E1CD59E`。本次使用离屏 Vulkan，尚未覆盖实窗降水、长时间连续时钟、实机听感、GPU 性能分布、GI 过渡和抗锯齿。
