# 本地验收 MCP

[桌面客户端](../../crates/native-desktop/src/mcp.rs)通过标准输入输出接收 JSON-RPC 请求。它在主线程投递虚拟输入、观察实际会话和已呈现的帧。客户端仍通过正常的输入队列、QUIC 和权威服务端执行操作。MCP 不开监听端口，正式 `desktop` 构建不含此入口。

## Linux 自动验收

需要 Xvfb、可向 X11 呈现的 Vulkan 驱动、中文字体和[构建环境](../../AGENTS.md#工具链与链接器)。在仓库根目录串行运行以下命令。

```bash
just mcp-test smoke
just mcp-test multi
```

`just` 构建客户端与独立服后，[脚本](../../scripts/acceptance.rs)通过 [stdio](../../scripts/support/acceptance/mod.rs) 调用工具。每轮启动独立的 Xvfb，使用它返回的显示编号，不继承当前桌面或 Wayland 连接。退出时等待进程结束。遇到 Xvfb 没有 DRI3 时，可用 `VK_DRIVER_FILES` 指定本机 Mesa Lavapipe 的 ICD 文件。软件 Vulkan 只能验证交互和呈现流程，硬件验证另走[原生 Vulkan 回读](native-horizon.md)。

- `smoke` 点击中文首页和返回，调整窗口大小，在离线漫游检查近区 16 列 128 段、虚拟捕获、视角、焦点和非纯色 PNG。之后进入单人生存，切到第九格，保存退出，用原身份重开并核对选槽。
- `multi` 在回环地址启动独立服。两个客户端各用独立目录和身份，使用本次服务端证书登录。双方必须都看到这两个玩家 ID，一方退出后另一方必须只看到自己。最后检查停服存档。
- 每次产生全新的 `target/mcp-smoke-*` 或 `target/mcp-multi-*` 目录，包含各进程输出和存档。双端输出分别位于 `Alice/` 与 `Bob/`。失败时先看 `Xvfb.stderr`、`exa.stderr` 和 `exa.stdout`。不要复用失败目录或提交证据。

## 接入其他 MCP 客户端

在已有的隔离图形会话中构建并启动交互版。使用默认 Cargo 目标目录时可按下面的方式启动，由调用者持有进程的标准输入和标准输出。

```bash
cargo +stable build --locked --jobs 2 -p exa-desktop --features mcp --bin exa
export EXA_MCP=1
export EXA_MCP_ROOT="$(mktemp -d "$PWD/target/mcp-run-XXXXXXXX")"
target/cargo/debug/exa
```

根目录必须是本工作树 `target/` 的子目录。设置、设计文件、身份、单人存档和截图都在该目录内。工具只接受其中的相对路径，拒绝父目录、绝对路径和符号链接。证书需事先放入该目录。由工具打开多人连接和截图，不要同时指定 `--connect` 或 `--capture`。

[传输层](../../crates/native-desktop/src/mcp/transport.rs)使用 MCP `2024-11-05`，每行一个 JSON-RPC 2.0 消息，单行上限 1 MiB。依次发送 `initialize`、`notifications/initialized` 和 `tools/list`。一次等待一个工具结果。调用成功读取 `result.structuredContent`，工具拒绝时检查 `result.isError` 和 `result.content`。标准错误保留诊断。

```json
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"exa_wait","arguments":{"flow":"Home","frames":2}}}
```

| 工具 | 参数与完成条件 |
| --- | --- |
| `exa_state` | 读取流程、连接、生命世代、位置、视角、背包、生存、地面物品、待确认输入、焦点和捕获状态。联机时 `player_id` 为本人，`player_ids` 只含玩家。 |
| `exa_ui` | `action=inspect` 返回最近呈现的界面、物理尺寸和带文字的目标中心。用物理像素 `x,y` 发出 `click`、`move` 或 `scroll`，滚轮另给 `lines`，正数向上。`text` 仅向已聚焦编辑框提交 `text`。切页、调整尺寸或恢复焦点后等待新帧，重新查询坐标。 |
| `exa_input` | `events` 最多 256 项。按 `type` 指定 `key`、`button`、`motion`、`wheel`、`text`。按键和左右按钮用 `edge=press/release/repeat`，相对转向用 `dx,dy`，滚轮用 `lines`。首次点击只捕获虚拟指针。 |
| `exa_window` | `action=focus` 带布尔值 `focused`，`action=resize` 带物理尺寸 `width,height`。调整请求返回后用呈现统计核对实际尺寸。 |
| `exa_world` | `action=open` 带 `mode=demo/sandbox/survival`。后两者可指定 `name` 和 `save`，默认分别为 `sandbox.bin` 和 `survival.bin`。`action=close` 走正常断开与保存流程。 |
| `exa_connect` | `address` 只接受数字回环地址和非零端口，`certificate` 指定当前服务端的 DER 证书，可选 `name`。保持 TLS 校验。 |
| `exa_wait` | 等待所有指定条件满足，返回状态、帧号与近区就绪标记。支持 `flow`、`ready`、`connected`、`destination_ready`、`frames`。帧数从接收请求后计算。无条件时等待一帧。`timeout_ms` 默认 30000，最大 180000。 |
| `exa_render_stats` | 读取当前会话最近呈现帧的尺寸、绘制、材质、地面物品和近远景统计。`destination_ready` 表示目标近区就绪，完整远景另查 `distant.full`。 |
| `exa_screenshot` | 默认排队写入 `mcp-shot.png`，可指定 `path`。加 `wait=true` 等待 GPU 回读和 PNG 写入，成功回传路径和帧号。30 秒超时，不覆盖已有文件。 |
| `exa_exit` | 响应刷出后请求正常退出。调用方还要等待进程退出并检查退出码。关闭 stdin 本身不会关服。 |

## Windows 隔离与成品验收

[Windows 启动器](../../crates/native-desktop/examples/acceptance.rs)通过 `acceptance` 特性单独构建，在非输入桌面使用 Job 管理进程。`window-check` 客户端只接受与启动参数、运行目录和环境标记一致的 `exa_acceptance` 场景请求。启动回执只表示已接受请求，验收还要复核退出码、事件、截图和所需的存档证据。六个场景见[实窗步骤](native-window.md)。

[成品验收](native-package.md)从外部运行实际解压的程序，检查构建特性、文件摘要、截图和停服保存。启动器和 MCP 均不进入发布包。
