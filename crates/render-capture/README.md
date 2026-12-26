# R10-A2 共享场景采集

两个宿主应复制或只读打开**同一目录**，并核对 `snapshot.id`。重新采集会产生不同的临时身份、端口、接收顺序和时钟。身份、协议、种子和视距见[回放格式](../render-replay/README.md)。采集器仅依赖 Rust 工作区及现有锁文件中的库，正式桌面入口和独立服务端均不依赖本包。

## 采集与读取

[现役写入与读取](src/dataset.rs)只支持 **v3 / 协议 37**。`Index::new` 和 `Dataset::from_parts` 使用当前采集器身份，后者拒绝旧索引或其他程序的摘要。`capture`、`pilot`、`diagnose` 先检查生产协议和可执行文件 SHA-256，再启动同进程权威服。生产登录只收协议 37，旧协议由服务端拒绝。

| 索引与轨迹 / 协议 | `index.json` | `messages.rmp` 的世界与物品目录 |
| --- | --- | --- |
| v3 / 37 | `producer.protocol=37`，每个样本必有 `state.frame`，含 `tick`、`ack` | `World3d(WorldFrame)` 包含 `snapshot`、`frontier`、`ground`。按生产注册表规则检查目录。 |

每次登录按 `Welcome3d` → 沙盒 `ClockSync` → 一份 `ItemCatalog` 接收，重连须重新登录。世界消息必须使用 `WorldFrame` 包装。缺页、裸快照、错误协议和未知字段均拒绝。

1. `Dataset::load` 按原始 `index.json` 紧接 `messages.rmp` 计算 SHA-256，加 `sha256-` 前缀得到 `snapshot.id`，重建轨迹与解析后的 `capture.json` 核对。`producer.collector_sha256` 和协议须与轨迹顶层一致。拒绝错版、身份混用、显式 null 的身份或帧戳、未知字段和摘要不符。
2. [游标](src/dataset.rs)逐样本解码，按索引会话应用，检查沙盒快照、位置、非递减 ACK、状态及编辑。会话从 1 开始，只允许一次 1→2，重连重置 ACK。v3 按来源绑定[在线模型](../client-core/src/voxel/online.rs)，首个世界发布后才能取样，帧戳须等于最后已发布的 `frontier.tick` 和 `snapshot.seq`。
3. v3 支持内联、分页基线和增量。[采集接收器](src/lib.rs)要求首个地面页到匹配世界之间只出现连续页，且在同一样本内完成。缺页、乱序、重复、错来源或错拍均拒绝。见[版本与分页反例](src/tests/versions.rs)。

## 复跑

在仓库根目录用 PowerShell 7.4+，沿用[隔离环境](../../docs/r10/acceptance.md#环境与隔离)。首次构建与采集分开，完整采集可能需要数分钟；可先把 `capture` 换成 `pilot`（森林和航拍只等待近区，可做 `verify` 和 `trace`，不能用于完整远景、回环或场景包编译）。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = Join-Path (Get-Location) target
cargo +stable build --locked -p exa-render-capture --jobs 2
$out = & target/debug/exa-render-capture.exe capture
if ($LASTEXITCODE -ne 0) { throw 'capture failed' }
$a2 = (Resolve-Path $out[0]).Path
$id = $out[-1]
$index = Get-Content -Raw "$a2/index.json" | ConvertFrom-Json
$producer = $index.producer
$sha = (Get-FileHash target/debug/exa-render-capture.exe -Algorithm SHA256).Hash.ToLowerInvariant()
if ($index.version -ne 3 -or $producer.protocol -ne 37 -or $producer.collector_sha256 -cne $sha) { throw 'wrong producer' }
if ($index.samples.Count -ne 133 -or $id -cne (Get-Content -Raw "$a2/capture.json" | ConvertFrom-Json).snapshot.id) { throw 'wrong tour' }
target/debug/exa-render-capture.exe verify $a2
cargo +stable run --locked -p exa-render-replay --jobs 2 --example trace -- "$a2/capture.json"
cargo +stable test --locked -p exa-render-capture --jobs 2 -- --test-threads=1
cargo +stable clippy --locked -p exa-render-capture --jobs 2 --all-targets -- -D warnings
cargo +stable fmt -p exa-render-capture -- --check
```

`capture` 在本树 `target/r10-a2-<UUID>/` 新建目录，使用 `VoxelWorld::new(12345)`、IPv4 回环动态端口、本轮内存证书和 `connect_endpoint` TLS 校验，不打开用户存档，输出文件不含证书、私钥或登录请求。

- `messages.rmp` 是按接收顺序用 `rmp-serde` 重编码的连续 `ServerMessage` 对象（上限 128 MiB，单条读取上限 1 MiB）。
- `index.json` 每步记录采样名、姿态、门槛、编辑、累计字节终点、实采时间、服务端时钟、已探索列、会话、网络 epoch、中心、脚位、客户端日历、近区与设备修订及缓存计数（限 1–512 步，单个 JSON 最大 2 MiB）。
- 采集结束逐步应用消息，写出 `capture.json` 后重读三件并核对 ID。逐步检查支持 `near` 和 `full`（`full` 要求近区齐、81 根、全部目标收到且目标数至少 81）。

## CPU 与 IPv4 回环分项

新采沿用上面的 `$a2` 和 `$id` 执行：

```powershell
target/debug/exa-render-capture.exe verify $a2
target/debug/exa-render-capture.exe loopback $a2 $id
```

`loopback` 在新建的 `target/r10-d2c2-<UUID>/loopback.json` 输出内存、无节流 QUIC 和客户端应用耗时，要求末样本为会话 2、至少一个 `full` 门槛及恰好两次编辑（不含权威生成、网格构建或 GPU）。另跑 `target/debug/exa-render-capture.exe diagnose` 会重新采集 v3，在新建目录附加 `live.json` 并执行 `verify`。两种模式均限定在 IPv4 回环并执行 TLS 校验。

## 离线消费

```rust
let data = exa_render_capture::Dataset::load(dir)?;
let mut scene = data.cursor();
let mut playback = data.replay().playback();
let mut far = exa_client::distant::Mesher::default();
// Execute once per Step::Frame(frame).
scene.advance(frame.tick)?;
let sample = &data.index().samples[frame.tick as usize];
let model = scene.model();
let near = exa_client::presentation::terrain_chunk(model, origin);
let ready = scene.take_distant(&mut far);
```

每个宿主各建一套游标和网格器。重连时清理旧上传队列、可见集合和网格，并调用 `far.reset()`。`take_dirty_chunks()` 取走近区脏集合，持续轮询 `take_distant` 并检查 `far.error()`。遇 `Waiting` 继续处理资源，只有宿主按[覆盖规则](../render-replay/README.md#调度与覆盖)实测上传和交接后才可 `confirm`。

## 采集与回放时间

- 冷启动计时从创建内存世界前开始；检查点 `elapsed_ms` 包含之前的生成、传输、等待、序列化、应用及近区核对，不是单独的网络延迟。
- `authority_tick` 在采样时读取 `clock().elapsed_ticks()`，要求与 `elapsed_ms` 各自不回退且 `authority_tick >= state.clock_sync`；v3 另要求 `frame.tick > 0` 且 `frame.tick >= state.clock_sync`。
- 在线模型按连接检查时钟下界，连接内相邻世界的 `frontier.tick` 递增 1，重连不继承上个连接的下界。回放按 30 Hz 每样本一步，压缩实际等待与传送间隔。
