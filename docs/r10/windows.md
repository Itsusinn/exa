# exa 原生 Windows 测试包

这是 Rust + wgpu 桌面客户端的独立测试包，适用于 Windows x86-64。当前仍在验证与已有客户端的兼容性。请先备份世界主文件、同名五个存档目录、身份、设置与设计文件。用副本验证，避免让两个程序同时打开同一世界。

## 开始

完整解压到可写的新目录。在解压目录打开终端，运行 `.\exa.exe` 进入首页，或使用下表中的命令。需要支持 Vulkan 的显卡和驱动，以及可读的简体中文系统字体，例如微软雅黑或 Noto Sans SC。照片纹理、工业模型和 22 份音效均已内嵌。无需安装 Godot、Rust 或编辑器。

| 命令 | 进入方式 |
| --- | --- |
| `.\exa.exe --demo` | 离线漫游，不保存世界 |
| `.\exa.exe --singleplayer` | 单人沙盒，默认使用当前目录的 `save/world3d.bin` |
| `.\exa.exe --singleplayer --survival` | 单人生存，默认使用 `save/survival/world3d.bin` |
| `.\exa-server.exe` | 独立服，默认只监听本机 UDP 9876，按 Ctrl+C 等待保存并退出 |
| `.\exa.exe --connect --server 127.0.0.1:9876 --name Explorer --cert save/server.cert.der` | 在另一终端连接已启动的独立服 |

单人与独立服默认共用沙盒存档路径。用环境变量 `EXA_SAVE_PATH` 指定其他世界文件。已有世界沿用原模式。独立服可用 `EXA_GAME_MODE=survival` 创建新生存世界，用 `EXA_BIND` 更改监听地址，用 `EXA_CERT_PATH` 指定证书输出。连接时使用服主提供的当前 DER 证书。每名玩家保管好自己的 `%APPDATA%\exa\client.uuid`，也可指定 `EXA_IDENTITY_PATH`。昵称不决定玩家身份。

进入游戏后，第一次左击只接管视角。WASD 行走，空格跳跃，Esc 打开暂停菜单并释放指针。左键采掘，右键放置，数字键或滚轮切换快捷格。F 近战，G 拾取，E 交互，Tab 打开背包。暂停菜单里世界仍在运行。退出时请等待保存完成。

## 文件核对

包外的 `SHA256SUMS.txt` 用于核对 ZIP。包内同名文件列出两份程序、本文、构建记录、三份素材说明和一份依赖许可清单的 SHA-256。用 PowerShell 的 `Get-FileHash` 核对相应文件。`BUILD-INFO.txt` 记录档位、源码提交、编译器和依赖锁文件摘要。提交后缀 `-dirty` 表示构建时存在未提交改动。纹理来源与许可、物性参考许可见 `licenses/`。第三方 Rust 包的版本、来源、许可声明和随包文本见 `licenses/cargo-notices.txt`，其中也列出构建工具和过程宏。
