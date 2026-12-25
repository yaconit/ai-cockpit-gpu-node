# ai-cockpit-gpu-node

AI 驾驶舱的算力机代理程序。

一个用 GPUI 写的 Windows 桌面小程序（单文件、运行期零依赖），装在局域网里专门跑大模型/出图的那台机器上。驾驶舱通过 HTTP 与它通信：启停大模型服务、查询显存、上报本机 ComfyUI 目录。

一个关键设计：大模型的启动/停止指令只存在算力机本机的 `gpu-node.json` 里，驾驶舱侧只填地址，不会通过网络下发任何命令内容。

## 用法

1. 解压 [Releases](../../releases) 里的压缩包，双击 `gpu-node.exe`，首次运行会在同目录生成默认配置。
2. 在它自己的窗口里配好大模型启动/停止指令（可直接填命令行，也可用选择器挑脚本文件）。`examples/start-llm.ps1`、`examples/stop-llm.ps1` 是按端口起停的示例脚本，改个端口就能用。
3. 驾驶舱「系统设置 → GPU 调度」切到远程，填这台机器的局域网地址（默认端口 39010），测试连接通过后保存。

## 编译

前置：Windows + Rust nightly 工具链（`rust-toolchain.toml` 已固定版本，装好 rustup 会自动选对）。

```bash
cargo build --release   # 产物 target/release/gpu-node.exe
```

加 `--features console` 编译可保留控制台窗口，便于查看崩溃输出。

## 接口

| 接口 | 作用 |
| --- | --- |
| `GET /health` | 报活：名字 + 当前显存 |
| `GET /vram` | 已用/总显存（MB） |
| `GET /info` | 自报名字、ComfyUI 根目录、起停指令是否已配好、监听地址 |
| `POST /svc` | 请求体 `{"op":"start"}` 或 `{"op":"stop"}`，执行本机配好的起停指令，回退出码与输出 |

局域网内免鉴权，只应在可信内网使用，不要把端口暴露到公网。

接口契约与使用说明详见官网文章：https://www.yaconit.com/blog/gpu-node-open-source