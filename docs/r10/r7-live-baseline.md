# R10-M1c · R7 正式单人采掘图形基线

2026-12-21，Windows x64。**两轮均采到两块木板，同身份重开和停服读档一致。无回读首击到首次合格后绘 2744.588 ms，次击 39.225 ms。** 首击长帧可复核。跨时钟对齐失败，不能把 CPU 或 GPU 读数归到这两帧。

## 本轮实现与证据

本轮只采集旧宿主，未实现或验收新客户端。以 `Itsusinn/exa-r10-render` 的 `5f33eebcdb612e9b7b1365004b01b7a28abb7824` 重建 debug DLL、世界工具和启动器。并行提交仅涉及文档。沿用[短程驱动](godot-live.md)的 `r10-live-r6-v1` 路线标签。B2 v1 仅取 129–131 的机位与双靶，旧 sim_tick、authority_tick 和几何不参与实时世界。两轮 route.json SHA-256 为 `576a55b2cc3fdfa5adfacffd7fc7b72bea42cb508fb80270f5d17259eef2cdaf`。下文命令固定 B2 清单。

[世界工具](../../crates/render-capture/examples/live_world.rs)以种子 12345 新建沙盒，放置两木两石，落盘再读。运行[正式主场景](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/tests/r10_live.gd)，R7 协议 37、内置单人权威服、30 Hz、localhost TLS QUIC，证书按次在内存交付并校验，隔离 user 下无 cert.der。两次进入均检查 local_running、connected、ready，使用 /fly on、/tp 及准星虚拟左键。UDP 为窗口进程的回环绑定观测，未抓包。

| 轮次与本机 target 下目录 | 窗口 PID | 两个 UDP 端口 | 后绘行 | 终态 tick |
| --- | ---: | --- | ---: | ---: |
| capture · `r10-live-b926a639c6654e198452ff1d59b246d9` | 31556 | 50392、63403 | 1175 | 380 |
| 无回读采样 · `r10-live-aa173839e1164b55b980fe31ee6326de` | 15648 | 65434、51850 | 1133 | 362 |

本机 `target/r10-m1c-5f33eebc-4794/` 保留构建、导入、诊断、复算日志及原 DLL。两轮共 271 文件的 `evidence.sha256` 自身摘要为 `5f384127b2ff0540751837e617b7c890559ef26ad318ae09a1e9881a5c18b63c`。运行目录未入库，复测使用新 ID。rustc 1.100.1、gdext 0.5.5、SDK 8.0.427、Godot 4.7.2 Mono ed1daf0bf。完整工具摘要另见 pre-hashes.txt 和 built.txt。

| 文件 | SHA-256 |
| --- | --- |
| original.dll | `37f9d353243cce2c7bb77bc1a9bf536e063b73b22c55538e188cef89bb4fd5af` |
| 新 exa_godot.dll，两处一致 | `f9b178804c99e17119303cb72fd6bbef3e571780e3adcf3d40490fac007b537a` |
| live_world.exe | `80b95f526d5bee81eb1a86d2115a102fd8c52bedb24aa8e884b5bf40958b4643` |
| replay_pair.exe | `1d23175414666fade9ee2ec5b19c0e6d359c60bcd0ce8d1e1914ecbb426e347b` |

## 逐项复测判据与实测

RX 7900 XTX，驱动 32.0.31036.5004，Vulkan 1.4.349、Forward+、1280×800、垂直 72°、高画质、MSAA4、阴影距离 100、VSync 关、上限 120 FPS、Dummy。两轮各两次进入均见等待时 GI 关，恢复补光 36 帧后 SDFGI 驻留。四视点均有 49 列 392 段已上传、待处理 0，角色节点 3、物品节点 1、植被批次 0。机位 (16,109.58,11.5)，俯仰 −0.34，偏航 0。截图帧和全程无回读帧分别列出，后者亦不读几何。

| capture 的 out 原图 | 两轮帧号 | 逐张目检 | 左 / 右段三角形数（木顶、石顶、接缝） |
| --- | --- | --- | --- |
| before.png | 412 / 410 | 两块木板并排，准星提示木板，空手空栏 | 2,0,0 / 2,0,0 |
| left.png | 452 / 455 | 左石顶露出，右木板保留，手持木板，首格 1 | 0,2,0 / 2,0,2 |
| right.png | 520 / 535 | 两石顶连续，木板提示消失，首格 2 | 0,2,0 / 0,2,0 |
| reopen.png | 1165 / 1121 | 石台、手持和数量 2 保留，未重生木板 | 0,2,0 / 0,2,0 |

四张均见飞行、HP 100/100 和沙盒 HUD。right 左下角比 reopen 多出水岸和树，远景边界可见，未等完整外圈。固定机位正对接缝，补面以网格回读为准。复测对照主体、材质、遮挡、准星和 HUD，动态背景不要求逐像素一致。audit.json 给出解码 RGB 摘要，文件摘要另查清单。

### 两次采掘

按[原审计](../../crates/render-wgpu/examples/replay_pair/live_audit.rs)从虚拟输入调用返回起计，调用本身单列。下表单位 ms，括号为 out/frames.jsonl 的一基帧。权威为绘制前首次看到靶格为空且地形修订增长，入账要求背包修订增长、格子与数量正确。两段均须上传替换且选中。首次合格后绘取上述条件齐备的首个 post，远景另取目标细级源和网格修订均增长。调用返回不保证发送，远景变化不保证已绘，后绘不代表物理显示。

| 轮次与 X | 调用 | 权威与入账 | 两段替换 | 合格后绘 | 远景 |
| --- | ---: | ---: | ---: | ---: | ---: |
| capture 15 | 0.123 | 131.191 (415) | 1609.853 (416) | 2741.181 (416) | 1609.853 (416) |
| capture 16 | 0.086 | 105.844 (455) | 108.752 (456) | 111.142 (456) | 105.844 (455) |
| 无回读 15 | 0.071 | 38.443 (415) | 1612.972 (416) | 2744.588 (416) | 1612.972 (416) |
| 无回读 16 | 0.057 | 32.015 (460) | 37.639 (461) | 39.225 (461) | 96.484 (468) |

两轮第 415 帧已入账，待上传 2，两段未选中。第 416 帧替换 2 段并选中，待上传归零。两帧 pre→post 分别为 capture 1465.191、1131.328 ms，无回读 1564.576、1131.616 ms。次击对应两帧为 1.686、2.390 ms 和 3.392、1.586 ms。地形修订均 509→510→511。复测应保留逐帧记录和两次点击，报告各自差异。帧号及耗时是观测值，两个事件不足以估计分位或归因。

### 停服、重开与核账

- 每轮 before.json 均为零 tick、无身份、空玩家归档、全地形等于初始参考。两靶 (15,108,8)、(16,108,8) 由 [7,7] 经 [0,7] 至 [0,0]，下方 Y=107 始终 [3,3]。物品数量 0→1→2→2，背包修订 0→1→2→0，重开世代 2→5。
- 两轮两次离开均经过 saved、clean，等待本地服和关闭任务结束、断开、近远节点及队列清空。按 events.time.before_us 相减，首次 leave→clean、restart→resident、末次 leave→clean 依次为 capture 1344.036、4115.958、651.859 ms，无回读 800.967、4012.562、604.114 ms。两个窗口和包装器均退出 0，Job 排空，四个绑定均已释放。
- 每轮仅一份 user/world3d.bin，标记 DNG3D001、v29。退出后独立 load，核对两个 16³ 段除靶格外与参考一致，其余区域未全量比较。after.json 唯一玩家归档 restore 后恰好一格 exa:plank ×2，匹配 user/client.uuid。capture 为 `003bc0f2-c0a9-436d-8673-0b46f0cfb374`，无回读为 `3e13b751-542d-4266-84bd-9c59b73f66e2`。

### 资源覆盖与对时缺口

无回读 resources.json v2 可用，450 点，窗口发现前 4 点，446 个有效速率区间，whole_process_coverage=false。进程寿命 34084.2509 ms，首尾缺 2.3062、63.3694 ms，采样起点跨度覆盖 99.806%。进程累计 CPU 平均 3.372 核，物理 0 引擎 0 的 3D 计数覆盖 33790.4284 ms（99.138%），忙时增量 1742.4523 ms。工作集、私有提交、专用和共享 GPU 内存采样最大值分别为 2095489024、3557040128、1470283776、103661568 B。含 Godot、游戏及内置服，可能漏峰。

**未通过额外的逐帧对时。** 原短程启动器与实录审计均通过。另按[对时预算](bench-report.md)取 startup、全部 events.time、finished 的 Unix 微秒偏移区间交集，每点下限为 unix_us − after_us − 1010，上限为 unix_us − before_us + 1010。无回读末次 saved 帧 1132 下限 1797843626164413，高于 leave 帧 1121 上限 1797843626164157，差 256 µs。capture 的 clean 帧 1175 与 reopen 帧 1165 也差 257 µs。见 analysis.log 的断言、clock-*.txt 与 coverage.log。未删点或扩大预算。首击两帧的独立 CPU、3D 忙时均留空。补齐需新 ID 另跑无回读，先验证全程锚点交集，再只取完整落在帧内的相邻采样区间。无需重解释同一进程的单调时间差。

## 验证范围

定向 fmt、三项构建、严格 Clippy 均退出 0。pair 组合另有 Cargo 清单警告（render-wgpu/Cargo.toml 第 36、52 行 windows-sys 和 png），三包全特性严格复核无警告。原生库与示例 140 通过、5 忽略，其中 recorded_rejections 随后用两份实录单跑通过，余 4 为旧导出与长程相关。导入成功，缺少可选 godot_mcp 插件有警告，165 份 UID 哈希不变，godot 无受控差异。前后未发现设备丢失、复位、相关系统事件或进程残留。未复跑长程、导出、全量基准、真人输入、声音或其他 GPU，未排除[曾发生的设备丢失](godot-live-long.md)。

## R7 历史专项，未在本轮重跑

下列名称相对本机 `C:/Users/iHsin/orca/workspaces/game/exa-r7-frontier/target/`。每目录读 `report.md`，报告摘要见本轮 `r7-reports.csv`。旧树仅供查证，复测须另建世界副本、身份、证书和回环端口。以下图形专项均为 Windows、RX 7900 XTX、Forward+、Dummy、虚拟输入。

- **协议与录制**　`r7-v37-integration-validation` 的 31-full 为 v3/37、133 样本、2 会话、2 次编辑。回环 13,210 条消息中有 7,326 条 World3d，小量沙盒无 GroundPage。该录制与本页 B2 输入分开，不能代替大地面分页测试。
- **1026→1025→1024**　`r7-final-acceptance` 的 `final-mixed.engine.log` 和 `final-edge.engine.log` 分别从 1026 和 1025 件开始，各按一次 G。33 列、间距 0.75 m、四种高度，绷带 1、石块 256、木板 257 或 256、两种旧名共 512。前者 4 批变 3 批，释放绷带节点及资源。后者释放全部 4 批，恢复 1024 个逐件节点。按 truth.csv 逐 ID 核类型、位置、变换、重连及释放。两次 `authority.log` 均仅少 ID 1，绷带 2→3。重连按格核账，背包版本归零。导出包仅测 392 段、1026 件 4 批及退出，未拾取。
- **十万件**　`r7-ground-budget-validation` 的 baseline 与 final 为同位置 exa:field_supplies，独立服真实 QUIC。带审计无头主场景拾取整步 822.679→13.417 ms，Godot 静态峰值 1,037,182,358→153,358,826 B。图形旧路径超时，无拾取对照。final-gfx 单批 100000→99999→0，诊断相机隐藏该批少 13,200,000 图元。reconnect 连续三代 99999、99999、0。另组 vulkan-serial 限 60 FPS，ready 52.630 ms、拾取 23.552 ms、稳定及拾取后间隔 P95 32.285 ms、最大 189.941 ms。未证稳定帧率、异构十万件或反复拾取，静态峰值不含全部进程内存。
- **双端**　`r7-godot-validation/gfx4` 和 `r7-godot-vehicle-ui-validation` 均为同进程两个正式主场景、独立身份和视口（1280×800、960×600），连接同一独立服。后者 [frontier](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/tests/frontier.gd) 图形 59 检查，驾驶 Z 30.5→29.0975，ACK 5→54，旁观收敛、下车、缺料拒绝、委托交付、重连清理。[workshop](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/tests/workshop.gd) 图形 249 检查，19 笔车辆请求，预置部件和受损车，燃料 60000000 mJ 时拒拆，货箱第 9 格存取、后轴 85→100、收架。3 木板换 1 绷带，17 项私有委托分页 16+1，另一人 0 项。最终专项两例仅重跑无头，未验证两个独立图形进程。
- **自然采集到脚踏驾驶**　`r7-final-acceptance/drive-final.engine.log` 的[生存路线](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/tests/survival_drive.gd)用独立服默认种子 12345，从 (35.5,25.002,28.5) 徒步到已知矿脉，未发料或传送。松木 3、石 10、铁矿 27，8 笔制作后余板 2、石 8、铁矿 20、石锤耐久 31。车架、双轴、驾驶座、检查和上车共 6 笔成功，脚踏 Z 27.5→26.255，前进 1.245 m，ACK 1022，待确认 0。无头另测 1.2 m。未测任意种子寻矿、自然取得动力机或长途驾驶。

## 在本树复测

Windows 上的 PowerShell 7，在仓库根目录用独占时段。先确认源码版本、工作树、B2 摘要、SDK 8 路径、GODOT_BIN 指向 4.7.2 Mono 主程序、显卡全名以及 DLL 无占用。每个图形命令**前后分别**按[设备检查](terrain-buffer-benchmark.md#口径与复跑)查控制器、进程、System 和 Application 自启动前一分钟起的 Display、AMD、WHEA、DxgKrnl、4101、崩溃和 LiveKernelEvent。遇设备丢失、复位、隔离异常即停，保留现场。下列命令分段执行，每步查退出码和日志。

```powershell
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$env:CARGO_TARGET_DIR="$PWD/target"
$env:RUSTC_WRAPPER=''
$env:PATH="C:\Apps\dotnet;$env:PATH"
$env:EXA_R10_ADAPTER='AMD Radeon RX 7900 XTX'
$d=(New-Item -ItemType Directory "target/r10-m1c-$([guid]::NewGuid())").FullName
$env:CARGO_BUILD_BUILD_DIR="$d/build"
$p='target/r10-b2-7fd24d1c/run1'
$h='ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
if ((Get-FileHash "$p/scene.json").Hash -ne $h) { throw 'B2' }
$dll='godot/bin/debug/exa_godot.dll'
Copy-Item $dll "$d/original.dll"
Get-FileHash $dll,"$d/original.dll"
cargo +stable fmt --check -p exa-godot -p exa-render-capture -p exa-render-wgpu
cargo +stable build --locked --jobs 2 -p exa-godot
cargo +stable build --locked --jobs 2 -p exa-render-capture --example live_world
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair
cargo +stable clippy --locked --jobs 2 -p exa-godot -p exa-render-capture -p exa-render-wgpu --features pair --all-targets -- -D warnings
cargo +stable test --locked --jobs 2 -p exa-godot -p exa-render-capture -p exa-render-wgpu --features pair --lib --examples
```

按[安装逻辑](../../scripts/support/mod.rs)复制并比对。导入用独立用户目录，结束核对 UID、工作树和引擎日志。

```powershell
if ((Get-FileHash $dll).Hash -ne (Get-FileHash target/debug/exa_godot.dll).Hash) {
    Copy-Item target/debug/exa_godot.dll $dll
}
Get-FileHash $dll,target/debug/exa_godot.dll
$u=(New-Item -ItemType Directory "$d/import-user").FullName
$keys='APPDATA','LOCALAPPDATA','HOME','USERPROFILE','TEMP','TMP','DOTNET_CLI_HOME'
$old=@{}
try {
    foreach ($k in $keys) {
        $old[$k]=[Environment]::GetEnvironmentVariable($k)
        Set-Item "Env:$k" $u
    }
    $paths=@{EXA_SAVE_PATH='world3d.bin'; EXA_IDENTITY_PATH='client.uuid'; EXA_CERT_PATH='cert.der'; EXA_SETTINGS_PATH='settings.cfg'}
    foreach ($k in $paths.Keys) {
        $old[$k]=[Environment]::GetEnvironmentVariable($k)
        Set-Item "Env:$k" (Join-Path $u $paths[$k])
    }
    $con=$env:GODOT_BIN.Replace('.exe','_console.exe')
    & $con --headless --audio-driver Dummy --editor --path godot --import --quit --log-file "$d/import.engine.log"
} finally {
    foreach ($k in $old.Keys) { [Environment]::SetEnvironmentVariable($k,$old[$k]) }
}
git status --short -- godot
git diff --exit-code -- godot
```

只用[隔离启动器](../../crates/render-wgpu/examples/replay_pair/native.rs)开窗。每次随机非输入桌面和独立 Job，不切换桌面。核查每轮 launch.json 的 passed、exit、窗口 PID 和两个端口，engine.log 与 stdout.log 均须有 PASS，核查 before、after、audit 和 out/result。采样另查 resources.json v2 的 available。

```powershell
$pair='target/debug/examples/replay_pair.exe'
$c=[guid]::NewGuid().ToString('N')
& $pair --live $p $h $c capture
$env:EXA_LIVE_CAPTURE=(Resolve-Path "target/r10-live-$c").Path
# Finish the checks above before starting the second run
$s=[guid]::NewGuid().ToString('N')
& $pair --live $p $h $s no-readback --sample
$env:EXA_LIVE_SAMPLE=(Resolve-Path "target/r10-live-$s").Path
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair recorded_rejections -- --ignored
cargo +stable clippy --locked --jobs 2 -p exa-godot -p exa-render-capture -p exa-render-wgpu --all-features --all-targets -- -D warnings
```
