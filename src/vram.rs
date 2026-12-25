//! 本机显存读数（MB）。非 NVIDIA 机器 / 命令不可用返回 None。

use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn query() -> Option<(u64, u64)> {
    let mut cmd = std::process::Command::new("nvidia-smi");
    cmd.args(["--query-gpu=memory.used,memory.total", "--format=csv,noheader,nounits"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?;
    let mut it = line.split(',');
    let used = it.next()?.trim().parse().ok()?;
    let total = it.next()?.trim().parse().ok()?;
    if total == 0 {
        return None;
    }
    Some((used, total))
}
