//! 执行驾驶舱下发的指令。
//!
//! 口径：指令是一段命令行文本（不是脚本文件路径），交给系统 shell 执行——
//! 看起来像 ps1 路径走 powershell，像 cmd/bat 走 cmd，其余按命令行交给 cmd 解析。
//! 不弹控制台窗口；cwd 取 exe 所在目录（相对路径指令能在同目录找到内核文件）。

use std::io::BufRead;
use std::io::BufReader;
use std::os::windows::process::CommandExt;
use std::process::Stdio;
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct RunOutcome {
    pub ok: bool,
    pub exit_code: Option<i32>,
    pub detail: String,
}

/// 起进程但不等退出（启动服务用：服务往 stdout 狂写会填满管道，这里直接丢弃输出）。
pub fn run_detached(cmd: &str) -> RunOutcome {
    match build(cmd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
    {
        Ok(c) => RunOutcome { ok: true, exit_code: None, detail: format!("已启动（pid {}）", c.id()) },
        Err(e) => RunOutcome { ok: false, exit_code: None, detail: format!("启动失败：{e}") },
    }
}

/// 起进程并等退出，输出收进 detail（停止服务用：必须确认真的结束了）。
pub fn run_blocking(cmd: &str, timeout: Duration) -> RunOutcome {
    let mut child = match build(cmd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return RunOutcome { ok: false, exit_code: None, detail: format!("启动失败：{e}") },
    };
    // 两条管道先读空再等退出，否则输出多会互相卡死
    let out = drain(child.stdout.take());
    let err = drain_err(child.stderr.take());
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut detail = join_output(&out.join().unwrap_or_default(), &err.join().unwrap_or_default());
                return RunOutcome {
                    ok: status.success(),
                    exit_code: status.code(),
                    detail: {
                        if detail.is_empty() {
                            detail = if status.success() { "已执行".to_string() } else { "无输出".to_string() };
                        }
                        detail
                    },
                };
            }
            Ok(None) => {
                if started.elapsed() > timeout {
                    let _ = child.kill();
                    return RunOutcome { ok: false, exit_code: None, detail: format!("超时（{}s），已强制结束", timeout.as_secs()) };
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return RunOutcome { ok: false, exit_code: None, detail: format!("等待失败：{e}") },
        }
    }
}

fn drain(stream: Option<std::process::ChildStdout>) -> std::thread::JoinHandle<String> {
    // stderr 与 stdout 类型不同，这里统一按 ChildStdout 收；stderr 用 drain_err
    std::thread::spawn(move || {
        let Some(s) = stream else { return String::new() };
        let mut buf = String::new();
        for line in BufReader::new(s).lines().map_while(Result::ok) {
            let line = line.trim().to_string();
            if !line.is_empty() {
                buf.push_str(&line);
                buf.push('\n');
            }
        }
        buf
    })
}

fn drain_err(stream: Option<std::process::ChildStderr>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let Some(s) = stream else { return String::new() };
        let mut buf = String::new();
        for line in BufReader::new(s).lines().map_while(Result::ok) {
            let line = line.trim().to_string();
            if !line.is_empty() {
                buf.push_str(&line);
                buf.push('\n');
            }
        }
        buf
    })
}

fn join_output(out: &str, err: &str) -> String {
    let mut s = String::new();
    let o = out.trim();
    let e = err.trim();
    if !o.is_empty() {
        s.push_str(o);
    }
    if !e.is_empty() {
        if !s.is_empty() {
            s.push('\n');
        }
        s.push_str(e);
    }
    const MAX: usize = 800;
    if s.len() > MAX {
        s.truncate(MAX);
        s.push('…');
    }
    s
}

/// 按指令文本挑解释器；cwd = exe 所在目录；不弹窗口。
fn build(cmd: &str) -> std::process::Command {
    let trimmed = cmd.trim();
    let lower = trimmed.to_lowercase();
    let mut c = if lower.ends_with(".ps1") {
        let mut c = std::process::Command::new("powershell.exe");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", trimmed]);
        c
    } else if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        let mut c = std::process::Command::new("cmd.exe");
        c.args(["/C", trimmed]);
        c
    } else if lower.ends_with(".py") {
        let mut c = std::process::Command::new("python");
        c.arg(trimmed);
        c
    } else {
        // 自由命令行：交给 cmd 解析，用户可写「python server.py --xx」这类整串
        let mut c = std::process::Command::new("cmd.exe");
        c.args(["/C", trimmed]);
        c
    };
    if let Some(dir) = exe_dir() {
        c.current_dir(dir);
    }
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

fn exe_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(|p| p.to_path_buf())
}
