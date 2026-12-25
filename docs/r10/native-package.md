# Windows 独立包验收

[打包脚本](../../scripts/native.rs)负责生成包，[成品启动器](../../crates/render-wgpu/examples/replay_pair/desktop/package.rs)只在本机验证。随包提供[用户说明](windows.md)。普通客户端启用 `desktop`，不带 `window-check`。启动器留在包外。当前流程未切换正式发布入口。

## 构建与解压

打包脚本从工作区 Cargo 元数据读取构建目录，并为两次 stable 离线构建固定该值。可使用本树 `target` 或其中单独的构建目录，如 `target/cargo`。若系统全局配置使用外部缓存，请显式设置 `CARGO_TARGET_DIR`。构建目录不得使用 `native-package`、`native-package-gnu` 或 `r10-native-*` 证据目录。两份回执的 `target_directory` 须一致，程序路径与档位须吻合。旧版无此字段的回执只接受本树 `target`。ZIP、解压目录和运行记录始终以本树 `target` 为根。下列实窗流程使用 `CARGO_TARGET_DIR=$PWD/target`。

在干净的 R10 工作树按[实窗检查](native-window.md)配置本树 target、离线环境、独占资源和守卫。使用 `just native-package debug`、`just native-package release` 逐个构建。只用本次生成的 `target/native-package/<档位>-<时间戳>`，不搜索最新文件。用以下命令核对并解压单档。先将变量设为本次构建值。已存在的解压目录不复用。

```powershell
$ErrorActionPreference = 'Stop'
$kind = 'debug'
$stamp = '1797915162896534700'
$build = (Resolve-Path -LiteralPath "target/native-package/$kind-$stamp").Path
$name = "exa-$kind-windows-x86_64"
$zip = "$build/$name.zip"
if ((Get-FileHash -LiteralPath $zip).Hash -ne (Get-Content "$build/SHA256SUMS.txt").Split(' ')[0]) { throw 'ZIP digest' }
$expected = @('exa.exe','exa-server.exe','README.md','BUILD-INFO.txt','SHA256SUMS.txt','licenses/texture-sources.json','licenses/textures.md','licenses/LICENSE-IChemE','licenses/cargo-notices.txt')
$archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
try {
    if (Compare-Object ($expected | ForEach-Object { "$name/$_" }) $archive.Entries.FullName -CaseSensitive) { throw 'Unexpected package contents' }
} finally { $archive.Dispose() }
if (Test-Path -LiteralPath "$build/$name") { throw 'Destination already exists' }
[System.IO.Compression.ZipFile]::ExtractToDirectory($zip,$build)
$members = Get-Content "$build/$name/SHA256SUMS.txt"
$listed = @($members | ForEach-Object { ($_ -split '  ')[1] })
if (Compare-Object ($expected | Where-Object { $_ -ne 'SHA256SUMS.txt' }) $listed -CaseSensitive) { throw 'Unexpected manifest contents' }
foreach ($line in $members) {
    $sum,$file = $line -split '  '
    if ($file -cnotin $expected -or (Get-FileHash -LiteralPath "$build/$name/$file").Hash -ne $sum) { throw 'Member digest' }
}
```

核对两份 `*.build.json` 中的程序摘要、档位、包和特性。用 `cargo +stable build --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair` 构建启动器。保存三份程序、ZIP、构建回执及内外清单摘要。逐轮前后检查显卡、内存、驱动事件、进程与文件，按 PID 采样端口，遇错保留现场停止。使用非输入桌面与虚拟输入，设置 `EXA_R10_ADAPTER=AMD Radeon RX 7900 XTX`。每轮都将 `$id` 设为新建的 `[Guid]::NewGuid().ToString('N')`，为本轮新建相邻 `.logs` 并将 TMP、TEMP 指到该目录。

`target/debug/examples/replay_pair.exe --native-package $id $kind $stamp $case` 每次仅执行一行场景。客户端和服务器均取自解压目录，在独立目录启动。所有结果在 `target/r10-native-<id>/native-package.json`，分场景核窗口归属、退出码、输出和 `screen.png`。两次进入的场景第二张在 `reopen/`。每张均需人工检查。

| 场景 | 验证内容 | Debug 运行号 | Release 运行号 |
| --- | --- | --- | --- |
| menu | 首页，无地面物品记录 | `0ae41317ea8b44399057cc98a844fde0` | `e9a460fefd21455f9c26ead9497de5dd` |
| demo | 离线漫游，地面物品计数 | `ff8ff31f502b4bcc8e6d3d679530207c` | `d5ff0c18ca8e469f9d6db8b3de53626b` |
| survival | 生存新建与重开，同身份、不同保存世代 | `d9ea109245154f1abdef5ffda28fc8f9` | `01aa2536d270497ab40581209cc7b3d7` |
| server | 包内独立服，证书登录、断开和保存 | `0806a900e3d04aed87ed7265b4416c30` | `90aff830fd86432699b08fc54bb106ec` |
| station | 既有停产供水站，隔离副本写回、双锁和身份检查 | `f9bd1a228b404187887e6b73720e862a` | `c76ea2d06bea4582a4c2a8fbcc8564c3` |

仅 station 需要先完成[单人投产及停服审计](../../crates/native-desktop/README.md#从建好的站点取水和净水)。保留该轮十进制 `EXA_UTILITY_RUN`，将独立记录的 `target/r6-f1b-validation/run-<编号>/operation.json` 的 SHA-256 作为 `EXA_OPERATION_REPORT_SHA256`。启动器持有源档双锁，核对 25 阶段回执、身份、11 份文件摘要和锤实例，复制到全新用户目录。退出后复核原件与副本清单。下方旧实窗的实测编号仅作历史记录。

## M13e 本机记录

两档均来自 `ec5a7271`，Windows x86-64，Rust stable 1.100.1。各 ZIP 8 项，内层清单覆盖其余 7 项。两次构建均逐项读回并另行解压复核。

| 档位与时间戳 | ZIP SHA-256 |
| --- | --- |
| debug-1797915162896534700 | `9a2ef997c4d8191202e503f91957653a8491cac2699c12d3e1435b05c7547e96` |
| release-1797915198084603000 | `ea7a1c12e7a9fa63006573f54698e7422f2e9fa3456d92d56427a5b79973191e` |

两档各五轮通过，人工核对 12 张 1280×800 Vulkan 截图。联机与单人截图均有 392 段当前近景，远景只覆盖 81–82 / 82944 列，未完成全量加载。供水站可见两罐、管线及设备，快捷栏饮用水 11 份。独立服分别记录一次登录、断开及保存。各轮退出后采样无残留端点。端口采样不涵盖采样间隙，不能证明远端地址。

首个 Debug 供水站运行 `825d75d0df4947968368d038a3e2537a` 的启动器通过，额外守卫发现旧目录两项 AMD 缓存时间戳不一致，保留为异常轮。源档没有该差异。44 个文件的长度和哈希一致，逐文件刷新后元数据和直接读取一致。上述两轮供水站均使用新目录及刷新后的检查，44 项全部一致。两份写回工业归档去掉世代号后与原件仍有字节差异，不能直接据此推断账目变化。

证据在 `target/m13e-dist-1797915162198`。基础场景 `windows.csv` 218 项，供水站含异常轮 `station.csv` 100 项。19 项 `evidence.csv` 的 SHA-256 为 `58B8E6FB542656F80A9FD3FC27B259F9E1371ED5219D26C64D83E8B19417783D`。所有工作目录都在本树 target 下，未验证工程外干净系统、物理输入、系统音频、签名、CI 和发布。

## M13f 停服成品档复核

在同一 Windows 工作树保留投产原档、两份写回、启动器报告和截图。仅使用已通过的投产轮与两次独立的 station 场景。先按上述守卫确认进程已退出，输入路径及缓存无重解析点和硬链接。保持 `EXA_OPERATION_REPORT_SHA256` 为投产时记录的原报告摘要。从已核对的构建记录取两份 `native-package.json` 的摘要，按 Debug、Release 顺序填入，不能从待验文件临时生成期望值。使用新的隔离日志目录。

```powershell
$env:EXA_PACKAGE_SOURCE_ID = ([long]$env:EXA_UTILITY_RUN).ToString('x32')
$env:EXA_PACKAGE_STATION_RUNS = "$debugId,$releaseId"
$env:EXA_PACKAGE_STATION_SHA256 = "$debugReportHash,$releaseReportHash"
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::utility_graphics::audit::packaged_station_archives_preserve_source_facts -- --ignored --exact --test-threads=1 --nocapture *> "$d/package-audit.log"
if ($LASTEXITCODE -or !(Select-String -LiteralPath "$d/package-audit.log" -SimpleMatch 'test result: ok. 1 passed; 0 failed; 0 ignored;')) { throw 'Station archive audit failed' }
```

[独立审计](../../crates/server/src/voxel/utility_graphics/audit/package.rs)核三份报告的摘要、程序与窗口退出、源号、档位、截图及每份档案的 11 项摘要，持有三组双锁，使用服务端加载器读取 v29 存档。检查玩家、地图、设备、下一设备号和交换账目。工业归档允许世代不同和保存时钟前进，时间须与各自世界 tick 一致。结束前复核三份报告和各 13 件含空锁的字节与修改时间。驱动缓存由外层守卫另查。退出后复核锁可独占、目录和摘要不变。

Linux 已验证合成报告拒绝路径、隔离建站和再次保存、玩家或设备缺失及账目改动拒绝。迁机后的工作树缺少 M13e 原始成品目录。实际 Debug、Release 成品写回尚待 Windows 新轮复验。

## Linux 交叉打包

在本树配置 stable 的 `x86_64-pc-windows-gnu` 目标、MinGW-w64 编译器、链接器和 pthread 头文件与库。将目标专用的链接器及搜索路径指向同一工具链。依次运行以下命令。脚本先构建客户端，再构建独立服务端。

```bash
export CARGO_TARGET_DIR="$PWD/target/linux-r10" CARGO_NET_OFFLINE=true
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
just native-package-gnu debug
just native-package-gnu release
```

每档只取当次输出的 `Build records` 目录 `target/native-package-gnu/<档位>-<时间戳>`。在该目录运行 `sha256sum -c SHA256SUMS.txt`，用 `unzip -t` 检查 `exa-<档位>-windows-x86_64-gnu.zip`，解压到新目录后复核上表所列九项及八条内层摘要。两份回执须含 `cross_target`，程序位于指定 Cargo 目录的目标三元组子目录。核对解压程序与回执中的摘要及档位，用 `x86_64-w64-mingw32-objdump -p` 检查架构和直接导入表。交叉包名和证据目录单独保留，勿传给本机 Windows 成品启动器。

| 构建目录 | 解压与导入表记录（target/linux-r10） | ZIP SHA-256 |
| --- | --- | --- |
| debug-1798138513741455144 | package-debug-1798138513098328996 | `1750830f824e7aba4a176b411c7fea19a7dcf1442ef2b7553c999d14a7879b7f` |
| release-1798138761523268221 | package-release-1798138760817432527 | `1d75f91d4bf68658ac3cb175e913f7a343413eb7d7f55a015fd78508f8b5973a` |

两档均为 Rust 1.100.1、`14c66b0-dirty`，包含打包脚本、辅助模块及 justfile 的本轮改动，另有本机未跟踪的 Cargo 配置。输入摘要见各自 `inputs.sha256`。暂停中断的 `package-release-1798138580852508749` 保留，未计通过。脚本检查与测试见 `scripts-1798138467974170390`。两档 ZIP 各八项，七份成员摘要通过。四份程序均为 x86-64 PE，直接导入表未见 Godot、MCP、libgcc、libstdc++ 或 winpthread。客户端仅启用 default 和 desktop，独立服务端无特性。静态检查不能验证运行时动态加载、驱动、音频或独立启动。仍需在干净工作树按 Windows 流程重建并验收。

### 含 Cargo 许可清单的交叉包

以下两档来自 `e734b38-dirty`，各九项。已复核构建输入、ZIP 及八条内层摘要。每档的 `notices.log` 记录 252 个包、470 条文本引用、192 份不同正文，其中 19 条引用采用注明来源的标准文本。两档清单 SHA-256 均为 `10c981281b5029d0577bf7669239cd2dda1be8793008c7cfdf41e5626ce736f2`。仍需人工核对缺少原文的依赖署名，并在 Windows 上验证独立启动与写回。

| 构建目录 | 解压记录（target/linux-r10） | ZIP SHA-256 |
| --- | --- | --- |
| debug-1798140981431604343 | package-debug-1798140980741426055 | `4176ad8d52c3390e5550548e4403818d25408ff22bb6ef105912a33edc496d1f` |
| release-1798141032082047781 | package-release-1798141031959380860 | `0acdd42dabe2e608a95695c0995b90ac6bd9ced080661f036291016b4e56b935` |
