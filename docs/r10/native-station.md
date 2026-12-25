# 岸边生存建站实窗验收

本项从只有原料的 F0 档开始。用虚拟输入打开背包和制作页，制作、拆解共 15 笔，步行放置 15 件设备，停服后用原身份重开。建站结束时不投煤、不启动设备。后续生产、取水及能量审计见[投产实窗](native-operation.md)及[单人运行回归](../../crates/native-desktop/README.md)。

## 复跑

仅在 Windows 独占构建、图形和单人回环时段运行。使用 PowerShell 7.4+、本树本地缓存、AMD Radeon RX 7900 XTX、Vulkan 和驱动 32.0.31036.5004。窗口为 1280×800，系统和界面缩放均为 1.25。按[实窗构建](native-window.md#复跑)设置当前进程变量，使用仓库根目录下的 `target`，清空 `RUSTC_WRAPPER`，开启 Cargo 离线模式。仅使用受限 Job 和非输入桌面，不直接启动验收版客户端。

1. 每次取一个从未用过的正十进制 i64 编号。以以下片段替换实窗构建中的随机编号生成行。新建独立的 `$run.logs` 并将当前进程的 TEMP 和 TMP 指向该目录。不要预建运行目录。

```powershell
$n = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$id = $n.ToString('x32')
if (Test-Path -LiteralPath "target/r6-f0-validation/run-$n") { throw 'Fixture directory already exists' }
```

2. 在构建启动器之前，生成一次原料档。确认只运行一项并通过。保留原档和日志，后续失败也换新编号。

```powershell
$env:EXA_UTILITY_RUN = "$n"
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::utility_graphics::utility_start -- --ignored --exact --test-threads=1 *> "$d/fixture.log"
if ($LASTEXITCODE -or !(Select-String -LiteralPath "$d/fixture.log" -SimpleMatch 'test result: ok. 1 passed; 0 failed; 0 ignored;')) { throw 'Fixture generation failed' }
Remove-Item Env:EXA_UTILITY_RUN
```

3. 串行离线构建 `replay_pair` 和 `exa` 的 `window-check` 版本。按实窗构建步骤写入同编号的 `.build.json`，核对可执行文件、特性、标记与 SHA-256。按[现场守卫](terrain-buffer-benchmark.md)和[单人生存端口采样](native-world.md#复跑)运行，把模式替换为 `--native-station`，报告文件替换为 `native-station.json`。每轮只运行一次 `target/debug/examples/replay_pair.exe --native-station <id>`。启动器验证原料档的 8 件文件后独占创建同级空文件 `started`，复制到新目录的 `user`，将 `1.uuid` 映射为 `client.uuid`。只允许内置单人服的本机 TLS QUIC。异常立即停下，保留首错，检查退出后端点、进程、事件、显卡和资源。

4. 运行与后守卫均通过后，逐图核对制作进度、提示、预览及仪表，用同一编号只读复验。复验只在内存中篡改事件。

```powershell
$env:EXA_R10_STATION_ID = $id
cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair launch::desktop::station::captured::review_captured_station -- --ignored --exact --test-threads=1 --nocapture
```

## 核对内容

| 操作 | 证据 |
| --- | --- |
| 首次点击只捕获视角。Tab 打开背包，C 进入制作，等切页结算再点击 | 逐帧比对布局入口、结算面板、作用域与鼠标状态 |
| 用工具箱拆解，查看储罐、发电机和净水器的开工进度 | `toolbox.png`、`utility_tank.png`、`utility_generator.png`、`utility_purifier.png` |
| 按实际站位依次建造，检查地面射线、接线与取水提示 | `preview-02.png`、`tank-line.png`、`preview-06.png`、`preview-08.png`、`preview-11.png`、`preview-15.png` |
| 完工后从多个方向检查设备，再停服重开 | `wired.png`、`front.png`、`east.png`、`shutdown.png`、`reopened.png` |

初次背包修订从 0 增至 30，重开连接后修订回到 0。石锤使用相同实例，耐久 13/40，技能经验为 6/0/24。按原始 16 字节计算石锤摘要，不在报告中写入原始身份。首次停服的双锁由客户端检查，审核侧结合重开事实核对。最终退出后审核侧独占两把空锁，复核源档、清单、区域引用与玩家档关键字段。该检查没有独立解码全部归档。端口表只覆盖采样时刻，窗口回读无法证明显示器扫描输出或物理键鼠体验。

## 实测记录

第三轮编号 `1797878517146`，对应 `target/r10-native-0000000000000000000001a299e90d9a`。原料档生成、实窗和精确实录复验各执行一次。启动器 31696、游戏和窗口 37836 退出码均为 0。事件流共 12896 帧、1157 批，耗时 129042 毫秒。第 12408、12892 帧完成停服。采到两组本机回环和通配地址的 UDP 端口 60433/60434、64481/64482，退出后无残留。构建回执、现场守卫与逐项哈希在同名的 `.build.json` 和 `.logs` 目录。

15 张原图均经人工检查。工具箱已准备，储罐、发电机和净水器分别显示第 6、13、15 笔开工回执。泵、取水机、净水器、电缆和发电机都有绿色预览。取水机显示 1 号罐和水源坐标，净水器显示 5 号罐，电缆及发电机分别显示相邻 2 和 1 段电缆。总览先等两只罐都有液量读数。接线、停服前、重开后三张保持站位，分别瞄准 X 为 30.5、29.6、31.4 的点，Y 为 48.8、Z 为 40。审核端独立投影两只罐的表座，检查深底、亮字和周围罐壁。像素检查与同帧 RGBA 摘要各自拒绝全部 210 组错配。实录复验重新计算报告，并逐项拒绝篡改的输入、时序、库存、接线和停服证据。

总览中 K 键提示横过部分低处管线，预览时上方状态条可能覆盖背景仪表。远处表字很小，不能据此声称能逐字辨认全部读数。本轮只覆盖 1280×800、1.25 倍和单人虚拟输入，未验证多人争用和投产。

前两轮保留失败。第一轮 `1797877824405` 在背包切换制作页时过早检查面板。第二轮 `1797877954413` 客户端完成，审核未正确处理释放帧，且管线图拍摄时 5 号罐还没有读数。两轮均未重新判为通过。

本轮 `native-station.json` 的 SHA-256 为 `B847D95E6BE929A01214EA9D4DB56FF108A6AFC2D9A693527FDAC4315099B557`。`verified-sha256.csv` 共 57 项，其 SHA-256 为 `3DEC4239CFFD400A3DC0CC88608B124F1B9BDB5D6E417F14DDD06D9829525582`。

## M13f 复跑发现的仪表回归

编号 `1798001115215` 的 15 张回读已保存，独立审核在 `wired.png` 失败。保留原机位和失败结论。按实录五个相机位置对两只罐逐一计算，4× MSAA 取最近样本后，接线机位的底板深度差折合沿板面法向约 2.3 毫米，超过文字与底板的 1 毫米间距。东侧对应值约 0.5–0.7 毫米。原图中仅东侧两罐检出白色字迹。

[文字网格](../../crates/native-ui/src/world_text/depth.rs)按斜面深度梯度和物理尺寸计算采样偏移，只调整仪表字形的反向深度。沿视轴补偿小于 1 厘米，保留前景深度测试、背面剔除和原投影。关闭抗锯齿或使用 FXAA 时没有补偿。遗物标记沿用原深度。

[像素审核](../../crates/render-wgpu/examples/replay_pair/desktop/station/panel.rs)在中心分别检查暗底和偏绿白字，另在两侧检查色调映射后的蓝灰钢材。金色压力条不能代替文字。Linux 上对失败轮 10 个表盘区域做只读复核，东侧两处检出 18 和 24 个文字像素，其余八处均为 0，全部仍检出钢材。CPU 回归覆盖五机位、两只罐和前景遮挡边界。实际修复效果须在 Windows 用新号重跑上述流程，含 15 图人工检查和 210 组互换拒绝。

## Linux 仪表离屏复核

[桌面测试](../../crates/native-desktop/src/offscreen/station.rs)只读失败轮 `target/r10-native-0000000000000000000001a2a137c04f/user` 的身份与世界归档共 11 件。每轮另建副本，使用虚拟输入、单人生存 TLS QUIC、原身份、固定早晨光照、照片材质、四层阴影、间接光和 4× MSAA。近区 392 段和 15 件设备齐备、两罐均有液量读数后固定场景，使用桌面端的仪表布局、egui 绘制及 BGRA 回读。五个机位采用原实录的相机参数。每个机位先保存世界底图，再复用同一颜色和深度分别绘制原深度与补偿后的字形，最后以一米处的前景深度遮住仪表，要求整图回到无字底图。共用实窗的表盘像素分类器。

在本树配置离线构建目录、系统中文字体和空闲硬件 Vulkan，取消 DISPLAY、WAYLAND_DISPLAY。将 `EXA_R10_ADAPTER` 设为核对过的设备全名，`EXA_STATION_GPU_DIR` 设为本树 target 下的新空目录，驱动缓存单独隔离。运行前后检查适配器、设备状态与源目录文件摘要。设备丢失、复位或隔离异常时停止。

```bash
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --lib --features offscreen offscreen::station::station_panels -- --ignored --exact --test-threads=1 --nocapture
```

本机使用 Ryzen 9 7900X 集显、RADV 和系统 Noto Sans CJK 可变字体集合首面，物理画面 1280×800，每逻辑点 1.25 像素。首轮 `target/linux-r10/vulkan-1798139078571895840` 保存 20 幅图。原深度仅东侧两处检出白字，补偿后按接线、正面、东侧、停服前和重开机位，X 为 27／32 的两罐分别检出 11／13、6／8、7／10、6／10 和 15／12 个白字像素。十处暗底和钢材均通过。远处只能确认有字迹，不能判断每个数字可读。五个名称表示相机位置，此处未重放实窗建造、停服和重开操作，也未绘制 HUD。原实窗失败结论保留。

增加距离检查后，`vulkan-1798139278336451266` 水平机位被外围墙遮住，`vulkan-1798139324096593994` 把裸罐环缝的 99 个深色像素计入底板。两轮保留失败。改从墙上方瞄准 X 为 32 的罐，使用 18° 测试视野，取避开环缝的中央 36×51 区域，同时要求隐藏时全部是蓝灰钢材。此视野仅用于放大像素，未改游戏可选范围。

`vulkan-1798139381336165457` 完整通过，34 幅回读，原目录 37 件摘要不变。远离时在 14、14.99 米有暗底和白字，15.01 米隐藏。靠近时 14、13.01 米仍隐藏，12.99 米恢复，退至 14 米保持。三次隐藏均为 1836 个钢材像素，绘制文字前后区域逐字节相同。四次可见分别有 63、79、85、63 个白字像素。首视图后均无模型重建或网格重新上传。正常退出后身份不变、近景和设备文字清空。另见 `desktop-check-1798139442949577064` 的普通测试和交叉检查。仍需 Windows 原流程、正常视野的距离实测和实机输入。
