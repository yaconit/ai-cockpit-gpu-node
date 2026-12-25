//! 算力机侧配置：与 exe 同目录的 gpu-node.json，缺省时写一份默认出来。
//!
//! 启停指令只在本机配置——驾驶舱侧只填地址，不下发指令内容。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const CONFIG_FILE: &str = "gpu-node.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 监听地址。默认 0.0.0.0 表示局域网可达（只在内网环境使用）
    pub listen: String,
    /// 本机在驾驶舱日志里的名字
    pub name: String,
    /// 大模型服务启动指令（本机执行的命令行或脚本绝对路径）
    pub start_cmd: String,
    /// 大模型服务停止指令
    pub stop_cmd: String,
    /// 本机 ComfyUI 安装根目录（可空，驾驶舱只拿它做提示用）
    pub comfyui_root: String,
    /// 指令等待退出的上限秒数
    pub cmd_timeout_secs: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: "0.0.0.0:39010".to_string(),
            name: "算力机".to_string(),
            start_cmd: String::new(),
            stop_cmd: String::new(),
            comfyui_root: String::new(),
            cmd_timeout_secs: 300,
        }
    }
}

impl Config {
    pub fn start_ready(&self) -> bool {
        !self.start_cmd.trim().is_empty()
    }
    pub fn stop_ready(&self) -> bool {
        !self.stop_cmd.trim().is_empty()
    }
}

pub fn config_path() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    exe.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from(".")).join(CONFIG_FILE)
}

/// 读配置；文件不存在就写一份默认配置出来，方便用户改。
pub fn load() -> Config {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(s) => serde_json::from_str::<Config>(&s).unwrap_or_default(),
        Err(_) => {
            let cfg = Config::default();
            if let Ok(json) = serde_json::to_string_pretty(&cfg) {
                let _ = std::fs::write(&path, json);
            }
            cfg
        }
    }
}

pub fn describe_path() -> String {
    config_path().to_string_lossy().to_string()
}

/// 界面改完存盘（界面只改启停指令与 ComfyUI 目录，不动监听地址）。
pub fn save(cfg: &Config) -> Result<(), String> {
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(config_path(), json).map_err(|e| format!("写入配置失败：{e}"))
}
