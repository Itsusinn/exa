# Windows 独立包验收

[打包脚本](../../scripts/native.rs)负责生成包，[成品启动器](../../crates/native-desktop/examples/acceptance/desktop/package.rs)只在本机验证。随包提供[用户说明](windows.md)。普通客户端启用 `desktop`，不带 `mcp`、`window-check` 或 `acceptance`。启动器留在包外，用普通命令行参数、截图和退出记录复核成品。

## 构建与解压

打包脚本从工作区 Cargo 元数据读取构建目录，并为两次 stable 离线构建固定该值。可使用本树 `target` 或其中单独的构建目录（如 `target/cargo`）；若系统全局配置使用外部缓存，请显式设置 `CARGO_TARGET_DIR`。构建目录不得使用 `native-package`、`native-package-gnu` 或 `r10-native-*` 证据目录。两份回执的 `target_directory` 须一致，程序路径与档位须吻合。ZIP、解压目录和运行记录始终以本树 `target` 为根。

在干净工作树按[实窗检查](native-window.md)配置本树 `target`、离线环境、独占资源和[设备守卫](gpu-guard.md)。使用 `just native-package debug`、`just native-package release` 逐个构建。只用本次生成的 `target/native-package/<档位>-<时间戳>`，不搜索最新文件，已存在的解压目录不复用。

```powershell
$ErrorActionPreference = 'Stop'
$kind = 'debug'
$stamp = '<本次时间戳>'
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

核对两份 `*.build.json` 中的程序摘要、档位、包和特性。用 `cargo +stable build --offline --locked --jobs 2 -p exa-desktop --features acceptance --example acceptance` 构建启动器。逐轮前后检查显卡、内存、驱动事件、进程与文件，按 PID 采样端口，遇错保留现场停止。使用非输入桌面与虚拟输入，设置 `EXA_R10_ADAPTER` 为核实过的硬件全名。每轮都将 `$id` 设为新建的 `[Guid]::NewGuid().ToString('N')`，为本轮新建相邻 `.logs` 并将 `TMP`、`TEMP` 指向该目录。

`target/debug/examples/acceptance.exe --native-package $id $kind $stamp $case` 每次仅执行一行场景。客户端和服务器均取自解压目录，在独立目录启动。结果写入 `target/r10-native-<id>/native-package.json`，分场景核对窗口归属、退出码、输出和 `screen.png`（两次进入的场景第二张在 `reopen/`），每张截图均需人工核查。

| 场景 | 验证内容 |
| --- | --- |
| `menu` | 首页渲染，无地面物品记录 |
| `demo` | 离线漫游，地面物品计数 |
| `survival` | 生存新建与重开，同身份、不同保存世代 |
| `server` | 包内独立服，证书登录、断开和保存 |
| `station` | 既有停产供水站，隔离副本写回、双锁和身份检查 |

`station` 需先完成[单人投产及停服审计](../../crates/native-desktop/README.md#从建好的站点取水和净水)，保留该轮十进制 `EXA_UTILITY_RUN`，并将 `target/r6-f1b-validation/run-<编号>/operation.json` 的独立记录 SHA-256 设为 `EXA_OPERATION_REPORT_SHA256`。启动器持有源档双锁，核对 25 阶段回执、身份、11 份文件摘要和工具实例后复制到全新用户目录，退出后复核原件与副本清单。

## 停服成品档复核

在同一 Windows 工作树保留投产原档、Debug 与 Release 两份 `station` 写回、启动器报告和截图。先确认进程已退出、输入路径无重解析点或硬链接。保持 `EXA_OPERATION_REPORT_SHA256` 为投产时记录的原报告摘要，从已核对记录填入两份 `native-package.json` 的摘要（按 Debug、Release 顺序，禁止从待验文件临时计算期望值），使用新的隔离日志目录执行：

```powershell
$env:EXA_PACKAGE_SOURCE_ID = ([long]$env:EXA_UTILITY_RUN).ToString('x32')
$env:EXA_PACKAGE_STATION_RUNS = "$debugId,$releaseId"
$env:EXA_PACKAGE_STATION_SHA256 = "$debugReportHash,$releaseReportHash"
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::utility_graphics::audit::packaged_station_archives_preserve_source_facts -- --ignored --exact --test-threads=1 --nocapture *> "$d/package-audit.log"
if ($LASTEXITCODE -or !(Select-String -LiteralPath "$d/package-audit.log" -SimpleMatch 'test result: ok. 1 passed; 0 failed; 0 ignored;')) { throw 'Station archive audit failed' }
```

[独立审计](../../crates/server/src/voxel/utility_graphics/audit/package.rs)持有三组双锁，使用服务端加载器读取 v29 存档，核对玩家、地图、设备、下一设备号、交换账目及保存时钟与世界 tick 的一致性，结束前复核报告和各 13 件文件的字节与修改时间不变。当前仪表深度补偿后的 Debug / Release 成品写回仍待在 Windows 新轮复验。

## Linux 交叉打包

在本树配置 stable 的 `x86_64-pc-windows-gnu` 目标与 MinGW-w64 工具链后，可串行生成静态复核用候选包：

```bash
export CARGO_TARGET_DIR="$PWD/target/linux-r10" CARGO_NET_OFFLINE=true
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
just native-package-gnu debug
just native-package-gnu release
```

在当次输出的 `target/native-package-gnu/<档位>-<时间戳>` 目录运行 `sha256sum -c SHA256SUMS.txt` 与 `unzip -t`，解压到新目录后核对九项成员及八条内层摘要、两份回执中的 `cross_target` 与特性列表，并用 `x86_64-w64-mingw32-objdump -p` 检查 x86-64 PE 架构与直接导入表。交叉包仅供静态复核，正式成品仍须在干净 Windows 环境构建并完成实窗验收。
