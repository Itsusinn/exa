# 双窗口失温救援与继任

[生产虚拟输入](../../crates/native-desktop/src/check/rescue.rs)驱动两个 1280×800 的 Vulkan 窗口，在两张独立非输入桌面连接同一台独立生存服。[一次性场景](../../crates/server/src/voxel/personal/tests/workshop/rescue.rs)用雪地、4 点生命和严重失温启动第一名玩家，另一名玩家背包只容得下一份口粮。只有死亡者能看到死因、死亡位置和继任按钮。

## 复跑

按[双窗口地面物品](native-drops.md)和[实窗守卫](terrain-buffer-benchmark.md)独占本树构建、回环和 GPU。先按[实窗构建](native-window.md)生成全新窗口标识、日志及客户端回执，再按地面物品步骤生成独立服回执。三个程序均须核路径及 SHA-256。跳过地面物品的夹具和运行部分，改为执行下列专用步骤。

```powershell
$env:EXA_RESCUE_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$world = Join-Path $env:CARGO_TARGET_DIR "m9j-world-$env:EXA_RESCUE_RUN"
if (Test-Path $world) { throw 'Fixture exists' }
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::rescue::prepare_rescue -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Fixture creation failed' }
Get-FileHash -LiteralPath $exe,$server,$pair,"$run.build.json","$run.server.json" | Export-Csv "$d/built.csv" -NoClobber
```

确认恰过一项。在地面物品的第二段命令中把 `--native-drops` 换成 `--native-rescue`、`EXA_PICKUP_RUN` 换成 `EXA_RESCUE_RUN`、`native-drops.json` 换成 `native-rescue.json`。原有的 PID、端口、显卡、内存、磁盘、系统事件和清理检查均保留。每次只运行一次，失败保留全套现场，下轮换两个新编号。

仅在运行及后守卫通过时，记录世界目录、实录目录的文件清单、长度、修改时间和 SHA-256，再分别执行以下两项各一次。核对每项恰过一例，结束后重算清单，独立查看两端的七张图。

```powershell
$env:EXA_R10_RESCUE_ID = $id
cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair launch::desktop::drops::rescue::review_captured_rescue -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Rescue review failed' }
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_rescue -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Stopped rescue audit failed' }
```

## 证据边界

[独立审核](../../crates/render-wgpu/examples/replay_pair/desktop/drops/rescue.rs)重算虚拟输入、死亡与重连、新旧工具、两端背包和遗物包变化。逐帧核服务器拍数与回执，两个进程的本地时钟不直接比较。工具身份只记录摘要。图像审查使用裁剪内的文字框、亮度和颜色，以及第四格物品等特征。两次死亡卡片内容相同，绑定具体呈现帧依赖 RGBA 摘要。最终角色、物品实例和归档由[服务端读档](../../crates/server/src/voxel/personal/tests/workshop/audit.rs)独立核对。

## M12e 实测

窗口 `b485d72a92c3479c8e0f8ded3fa521bc`，世界 `1797913824822`，RX 7900 XTX，Vulkan。死亡者 1951 帧、14 批，帮手 2194 帧、8 批。两端各一张虚拟桌面，录得两个客户端 UDP 和一个服务端回环 UDP，退出后端点归零。

| 服务端拍数 | 本轮实录 |
| --- | --- |
| 301、354 | 死亡者看到第一代失温、坐标与下一代按钮。帮手只有公共遗物包、四格提示和本人背包 |
| 405、423 | 帮手口粮从 63 到 64。满包再按 G 显示红色提示，四格仍在，修订仍为 1 |
| 572、628 | 同一身份从来源 1 换到 2，死亡卡片仍保留。主动确认并再次捕获后，第二代有新工具，显示拾取提示 |
| 682 | 双方同拍看到遗物包消失。第二代第四格取回旧撬棍，口粮、饮用水和绷带分别为 3、4、4 |

两端共七张图逐张复核，42 种有向替图均被摘要拒绝，另拒绝 24 个事件反例。停服读回 72 格、两件旧工具与一件新工具，前后清单 73 项一致。查看继任者近距离俯视图时，拾取提示紧邻遗物包标牌上沿。未覆盖物理桌面输入、弱网和其他 DPI。

实录位于本树 `target/r10-native-<窗口标识>`，相邻 `.logs/verified-sha256.csv` 核 67 项，摘要 `5122E0D214D9BC23D43CB1AC7269CF48FD35AF08318134BC311213576943B137`。离线日志位于 `target/m12e-rescue-1797913295449`。首轮 `ba2bc786354b40f1954eb03cca2f2385` 未处理退出中的停机呈现，保留失败。第二轮 `1c816d220db74cba8623b09fd196ef00` 已通过实录与读档，额外清单比较中四个 AMD 缓存目录时间不同，54 个文件和 22 项夹具均未变。终轮逐项刷新元数据再比较。
