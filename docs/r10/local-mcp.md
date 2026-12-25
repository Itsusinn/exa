# 本地验收 MCP

本 MCP 只用于本地验收和自动化游玩，不属于发布包的默认功能。它通过标准输入和标准输出承载 JSON-RPC，不监听网络端口，也不直接修改权威服务端状态。所有控制器、窗口和 GPU 操作仍在桌面主线程执行。

## 启动

在独立 worktree 根目录运行以下命令。

```bash
mkdir -p target/mcp-run
EXA_MCP=1 \
EXA_MCP_ROOT="$PWD/target/mcp-run" \
cargo +stable run --locked --jobs 2 \
  -p exa-desktop --features mcp --bin exa
```

`EXA_MCP_ROOT` 必须位于当前 worktree 的 `target/` 目录内。MCP 会在这里创建隔离的设置文件、客户端身份、世界存档和截图。没有 `EXA_MCP=1` 时，`mcp` feature 不会改变普通客户端行为。

## 工具

### `exa_state`

读取当前客户端状态，包括 flow、连接状态、位置、朝向、生命值、生命代数、背包、生存数据、演员数量、地面物品数量和待确认输入数量。

### `exa_input`

通过现有客户端输入路径发送虚拟事件。`events` 是事件数组，支持以下类型。

- `key` 使用 `key` 和可选的 `edge`。边沿值可以是 `press`、`release` 或 `repeat`。
- `button` 使用 `button` 和可选的 `edge`。按钮可以是 `left` 或 `right`。
- `motion` 使用数值 `dx` 和 `dy`。
- `wheel` 使用数值 `lines`。
- `text` 使用字符串 `text`。

按键名覆盖常用移动、交互、菜单、数字键、修饰键和方向键。输入会经过 `Controls` 和 `Controller` 的原有路径，因此不会绕过 UI 消费、光标捕获或服务端校验。当前版本适合键盘、鼠标按钮和相对视角操作，尚未提供绝对屏幕坐标点击接口。

### `exa_world`

使用 `action` 打开或关闭本地世界。

- `open` 支持 `demo`、`sandbox` 和 `survival`。
- 沙盒默认保存为 `sandbox.bin`。
- 生存默认保存为 `survival.bin`。
- 可以用相对 `save` 路径和 `name` 覆盖默认值。
- `close` 复用正常断开、保存和 UI 同步流程。

所有存档路径都必须留在 `EXA_MCP_ROOT` 内，绝对路径和 `..` 逃逸会被拒绝。

### `exa_screenshot`

请求下一帧可用客户端画面写入 PNG。路径必须是 `EXA_MCP_ROOT` 内的相对路径，默认文件名为 `mcp-shot.png`，已有文件不会被覆盖。

工具返回 `queued` 后立即结束请求，实际文件在后续呈现帧完成 GPU 回读后写入。重复请求会在上一张截图完成或超时前被拒绝。

## 当前限制

- MCP 仅提供 stdio 通道，客户端退出不会因为 stdin 关闭而自动退出。
- 截图工具不等待 PNG 落盘，验收脚本应在收到文件后再读取。
- 事件注入以现有输入抽象为边界，复杂的文本编辑和绝对指针定位仍应通过游戏现有界面路径完成。
- `EXA_MCP_ROOT` 只能指向当前 worktree 的 `target/` 子目录，避免误触真实 `save/`。
