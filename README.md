# ai-cockpit-gpu-node

GPU compute node agent for AI Cockpit (AI ???).

A small GPUI desktop app that runs on a LAN machine alongside ComfyUI / local LLM.
AI Cockpit talks to it over HTTP (start/stop services, query VRAM, report ComfyUI root).

- Build (Windows, nightly toolchain pinned by rust-toolchain.toml):
  `cargo build --release` -> `target/release/gpu-node.exe`
- Run: double-click `gpu-node.exe`, configure service start/stop scripts and data dirs in its window.
- Example scripts: `examples/start-llm.ps1`, `examples/stop-llm.ps1`
- Prebuilt binaries: see [Releases](../../releases)

Docs (Chinese): https://www.yaconit.com/blog
