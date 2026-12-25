//! 服务端 → 界面 的事件流。
//!
//! 界面每帧用 try_recv 非阻塞取空队列，服务端线程不直接碰界面状态。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Ok,
    Req,
    Err,
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub time: String,
    pub level: Level,
    pub text: String,
}

impl LogLine {
    pub fn new(level: Level, text: &str) -> Self {
        Self { time: now_hms(), level, text: text.to_string() }
    }
}

/// 本机时分秒。
fn now_hms() -> String {
    let now = chrono::Local::now().format("%H:%M:%S").to_string();
    now
}

#[derive(Debug, Clone)]
pub enum Event {
    ServerUp(String, String),
    ServerFailed(String),
    Requested { peer: String, cmd: String, op: String },
    Rejected { peer: String },
    Executed { peer: String, cmd: String, op: String, ok: bool, detail: String },
    Info(String),
}
