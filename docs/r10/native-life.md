# 生存死亡、重开和遗物回收

[实窗驱动](../../crates/native-desktop/src/check/life.rs)从空目录打开单人生存世界。先用虚拟左键捕获，靠近敌人受伤，再用斜杠打开日志，输入 `/unsent` 并保留草稿。期间不发送聊天、不切换无敌、不改服务端生命值。死亡后从死亡卡片返回首页，等本机服退出、存档落盘、世界和身份两把锁释放，再以原身份打开同一存档。

第二次登录应看到相同的死亡时间、原因、位置、流血计数、体温和公开遗物包。创建一次下一代角色，检查没有继承草稿、旧撬棍和受伤红边。主动点击后向遗物位置前进，使用 F 近战并核对磨损。遗物只在权威三维距离 16 米内同步，能看到标记后还要等到落地且允许拾取。只按一次 G，核对地面标记清除、快捷栏第四格、新旧撬棍耐久及背包修订，最后经暂停菜单返回并退出。

## 复跑

1. 沿用[实窗构建与设备检查](native-window.md#复跑)，为本轮生成全新标识和独立构建回执。两条构建命令均加 `--offline`，构建客户端时另加 `--config profile.dev.package.exa-server.opt-level=3`。这是仅优化本机服包的 Debug 验收构建。
2. 按[生存实窗](native-world.md)的单人回环守卫记录窗口、进程、本地 UDP 和退出清理。本轮命令为 `target/debug/examples/replay_pair.exe --native-life $id`。启动器独占非输入桌面，为子进程设置 `EXA_R10_NATIVE_LIFE=1`，禁止同时运行其他验收模式。不向桌面发送输入。客户端上限 210 秒、2048 批，启动器上限 240 秒。异常保留现场，不复用编号。
3. 运行和后置检查通过后，保持构建及目录不变，按原编号执行一次[独立审核](../../crates/render-wgpu/examples/replay_pair/desktop/life.rs)。检查 `native-life.json` 及 `out` 下八张 PNG，按截图顺序逐张看图。

```powershell
$env:EXA_R10_LIFE_ID = $id
try {
    cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair launch::desktop::life::tests::review_captured_life -- --ignored --exact --test-threads=1 --nocapture
    if ($LASTEXITCODE) { throw 'Life review failed' }
} finally {
    Remove-Item Env:EXA_R10_LIFE_ID
}
```

每张图都要有前一呈现的预约和同阶段回读。审核逐帧核对连接来源、代次、输入批次、点击位置及消费、伤势、遗物和背包，另从 PNG 解码 RGBA 核对当帧摘要。像素检查独立取样文字与背景对比、两侧红边、拾取提示左段及快捷栏。它不能识别每个字，也不能单凭相同卡片证明重开过。报告中的文件摘要防误换，不能认证不可信输入。

## 实测

在 Windows、RX 7900 XTX Vulkan、1280×800、缩放 1.25 下，`target/r10-native-e69621832bdd40129ee3d3eb442d9cff` 完成 3058 帧、1016 批输入和两次停服，耗时 43.120 秒。启动器 26716 与窗口所属进程 20984 均正常退出，后置检查未发现残留端点。相邻 `.logs/verified-sha256.csv` 共 47 项，清单 SHA-256 为 `55527B064343B4CEFD06D128D33D8C32AC04491D93E0A2164A18519FF23B6952`。

| 图片 | 呈现序号 | 观察结果 |
| --- | ---: | --- |
| alive | 382 | 第一代，100 HP，握撬棍，第四格空 |
| injury | 882 | 96 HP，红边和流血提示可见。第 839 帧编码了 5 个粒子，截图时已消失 |
| draft | 885 | 88 HP，行动记录保留未发送文本，手持隐藏 |
| fallen | 1827 | 战斗死亡，第一天 08:00，六处流血，遗物对所有人开放 |
| restored | 2332 | 来源从 1 变为 2，同一死亡记录，背景敌人位置变化 |
| successor | 2467 | 第二代 100 HP，新撬棍耐久 60，受伤红边消失 |
| relic | 3039 | 岸边四格遗物包，G 提示可见，新撬棍耐久 56 |
| collected | 3044 | 包和 G 提示消失，第四格出现原撬棍，背包修订从 4 变为 5 |

八图已人工核对。20 组事件篡改均被拒绝。56 组异图互换中，同帧摘要拒绝全部，单独的像素检查拒绝 50 组。首轮 `a2ba1e148ce24de5a2cd879ec6ff2ef3` 错把出生时看不见远处遗物包判为失败，保留失败现场。修正距离判据后，第二轮 `47c0e987c3dd477fb162e7a80fc5d394` 通过。当时用中文控件名标记事件，表中最终轮改为英文事件名，并核对死亡标题对应的死因。

另在 `target/m12b-life-1797911453487` 留存 CPU、复核与独立回环证据。新档 `1797912129896` 从急救继续到继任，[回环和停服审计](../../crates/native-desktop/README.md)确认两把撬棍耐久为 51 和 60，审计前后 18 项不变。该档与实窗档分开。未测试物理输入、显示器扫描输出、音频听感或双人争抢。端口为本机采样，无法排除采样间隔内的活动。

## 单人急救实窗

[急救驱动](../../crates/native-desktop/src/check/life/route/aid.rs)从空档开始。保持第一代角色存活，在受伤后通过日志编辑框提交 `/spawn`。等到服务器回显并确认角色已在出生区落地，再打开身体面板。按 Tab、B、上方向键选择左腿。先按 Enter 开始并取消，再次开始，关闭面板、点击视角，按住空格至权威位置离地后松开。等落地，重新选左腿并包扎至完成。最后用鼠标点击开始和结束短休。两次返回首页都等本机服退出，同时核对世界锁和身份锁。

1. 沿用上节复跑的构建、隔离和设备守卫。Windows 缩放固定 125%，窗口 1280×800。为急救单独分配全新小写 32 位十六进制标识，生成独立的构建回执和日志目录。只运行一次 `target/debug/examples/replay_pair.exe --native-aid $id`。启动器向子进程传入 `EXA_R10_NATIVE_AID=1`，与其他模式互斥。总时限 210 秒，启动器 240 秒，虚拟输入上限 2048 批，事件单行最多 8192 字节、合计最多 64 MiB。
2. 仅在运行、进程和设备后置检查均通过后，保留同一程序及回执，执行一次[同号审核](../../crates/render-wgpu/examples/replay_pair/desktop/aid.rs)。如失败，保留整轮目录和日志。

```powershell
$env:EXA_R10_AID_ID = $id
try {
    cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair launch::desktop::aid::tests::review_captured_aid -- --ignored --exact --test-threads=1 --nocapture
    if ($LASTEXITCODE) { throw 'First aid review failed' }
} finally {
    Remove-Item Env:EXA_R10_AID_ID
}
```

3. 在 `target/r10-native-<标识>` 核对 `native-aid.json` 和 `out` 下的九张原图。依次查看健康、受伤、左腿流血、取消成功、跳跃打断、治疗进度、止血、短休结束和重开。核对红边、手持物、中文可读性、按钮、库存和伤情。两次中断都保留两份绷带。第四笔完成才扣一份，第五笔短休后左腿损伤从 16 降至 12、生命增加一点，第六笔结束短休。重开后物品和伤情保留，来源改变，背包修订及行动编号归零。

审核逐帧复算输入顺序、按放位置、回执和重开边界。短休按钮按下后的文字中心允许水平移动最多 1.25 像素，实际光标不动。九张图分别绑定预约帧、下一帧回读与 RGBA 摘要。72 组互换须全部被摘要拒绝。另报单独用像素拒绝的数量，字色和背景对比不能证明读字正确。停服检查覆盖清单、归档头和玩家身份字节，完整解码另验。

Linux 已用[真实本机回环](../../crates/native-ui/README.md#自然受伤与包扎回环)检查七组连续两帧的完整字框，并通过[合成双会话与篡改测试](../../crates/render-wgpu/examples/replay_pair/desktop/aid/tests.rs)。Windows GNU 交叉检查已通过。实窗、实录复审和九图人工检查尚未执行。

### 急救停服归档

[服务端停服审计](../../crates/server/src/voxel/utility_graphics/audit/aid.rs)先核世界 v29 清单、五项归档世代和身份，持有世界及身份两个空锁。以生产加载器读取停服世界，在内存中恢复同一角色，不推进模拟也不存盘。核左腿损伤 12、已包扎、无流血、其他五处无伤、背包四格、撬棍耐久 60 和一份绷带。前后核对 11 份文件及两个锁的内容、时间和集合。此处覆盖出生区四个区域的验收档。

Linux 回环使用 `target/linux-r10/aid-XXXXXXXX` 作为全新 `EXA_HOST_TEST_DIR`，末尾八位为字母或数字。等唯一的 inventory 子目录所属测试正常退出，设置 `EXA_AID_UI_RUN` 为该父目录的末级名称，运行一次下列命令。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::utility_graphics::audit::aid::stopped_ui_aid -- --ignored --exact --test-threads=1 --nocapture
```

实测 `aid-uZA7tbAL` 归档解码一项通过，HP 为 97。外层清单、长度、时间和 SHA-256 前后一致，见 `target/linux-r10/aid-decode-ed674GW3`。另有报告错配、路径歧义和锁占用反例。

Windows 实窗在同号复审通过后，使用本轮新建的 GUID v4 标识和保存的报告摘要。停服审计还须复核运行目录、退出记录、最后两张图的状态、撬棍身份摘要及 11 份文件摘要。此条尚待实测。

```powershell
$env:EXA_R10_AID_ID = $id
$env:EXA_R10_AID_SHA256 = (Get-FileHash -Algorithm SHA256 -LiteralPath "$run/native-aid.json").Hash
try {
    cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::utility_graphics::audit::aid::stopped_window_aid -- --ignored --exact --test-threads=1 --nocapture
    if ($LASTEXITCODE) { throw 'First aid archive audit failed' }
} finally {
    Remove-Item Env:EXA_R10_AID_ID, Env:EXA_R10_AID_SHA256
}
```
