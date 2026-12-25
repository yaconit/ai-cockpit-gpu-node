//! 极简 HTTP/1.1 服务端（标准库 TcpListener，无第三方框架）。
//!
//! 契约（与 core/src/gpu/node.rs 对齐）：
//! - GET  /health → {"ok":true,"name":"...","vram":{"used_mb":u,"total_mb":u}|null}
//! - GET  /vram   → {"used_mb":u|null,"total_mb":u|null}
//! - GET  /info   → {"ok":true,"name","comfyui_root","start_ready","stop_ready","listen"}
//! - POST /svc    → body {"op":"start"|"stop"}；执行本机配置里的起停指令
//!                  {"ok":bool,"exit_code":i|null,"output":"..."}
//!
//! 启停指令只从本机 gpu-node.json 取，外部无法下发任意命令。
//! 局域网内免鉴权：只应在可信内网监听。收到请求即回调进界面日志。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

use crate::config::Config;
use crate::events::Event;
use crate::runner;
use crate::vram;

pub fn spawn_server(cfg: Arc<Mutex<Config>>, tx: Sender<Event>) {
    thread::spawn(move || serve(cfg, tx));
}

fn serve(cfg: Arc<Mutex<Config>>, tx: Sender<Event>) {
    let listen = cfg.lock().ok().map(|c| c.listen.clone()).unwrap_or_else(|| "0.0.0.0:39010".to_string());
    let listener = match TcpListener::bind(listen.as_str()) {
        Ok(l) => l,
        Err(e) => {
            let _ = tx.send(Event::ServerFailed(format!("监听 {listen} 失败：{e}")));
            return;
        }
    };
    let name = cfg.lock().map(|c| c.name.clone()).unwrap_or_default();
    let _ = tx.send(Event::ServerUp(listen, name));

    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let cfg = cfg.clone();
                let tx = tx.clone();
                thread::spawn(move || {
                    if let Err(e) = handle(s, &cfg, &tx) {
                        let _ = tx.send(Event::Info(format!("连接处理失败：{e}")));
                    }
                });
            }
            Err(e) => {
                let _ = tx.send(Event::Info(format!("接受连接失败：{e}")));
            }
        }
    }
}

fn handle(mut stream: TcpStream, cfg: &Arc<Mutex<Config>>, tx: &Sender<Event>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(30)))?;
    let peer = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_else(|_| "?".to_string());
    let mut reader = BufReader::new(stream.try_clone()?);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut content_len: usize = 0;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_uppercase();
    let raw_path = parts.next().unwrap_or("/").to_string();
    let path = raw_path.split('?').next().unwrap_or("/").trim_end_matches('/').to_string();
    let path = if path.is_empty() { "/".to_string() } else { path };

    let body = read_body(&mut reader, content_len)?;
    let (status, payload) = route(&method, &path, &body, &peer, cfg, tx);
    write_response(&mut stream, status, &payload)
}

fn read_body(reader: &mut BufReader<TcpStream>, len: usize) -> std::io::Result<Vec<u8>> {
    const MAX_BODY: usize = 1024 * 1024;
    if len == 0 || len > MAX_BODY {
        return Ok(Vec::new());
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(buf)
}

fn route(method: &str, path: &str, body: &[u8], peer: &str, cfg: &Arc<Mutex<Config>>, tx: &Sender<Event>) -> (u16, Value) {
    match path {
        "/health" => {
            let v = vram::query();
            let name = cfg.lock().map(|c| c.name.clone()).unwrap_or_default();
            (
                200,
                json!({
                    "ok": true,
                    "name": name,
                    "vram": v.map(|(u, t)| json!({ "used_mb": u, "total_mb": t })),
                }),
            )
        }
        "/vram" => match vram::query() {
            Some((u, t)) => (200, json!({ "used_mb": u, "total_mb": t })),
            None => (200, json!({ "used_mb": Value::Null, "total_mb": Value::Null })),
        },
        "/info" => {
            let c = cfg.lock().map(|c| c.clone()).unwrap_or_default();
            (
                200,
                json!({
                    "ok": true,
                    "name": c.name,
                    "listen": c.listen,
                    "comfyui_root": c.comfyui_root,
                    "start_ready": c.start_ready(),
                    "stop_ready": c.stop_ready(),
                }),
            )
        }
        "/svc" => {
            if method != "POST" {
                return (405, json!({ "ok": false, "output": "/svc 只接受 POST" }));
            }
            handle_svc(body, peer, cfg, tx)
        }
        _ => (404, json!({ "ok": false, "output": format!("未知路径 {path}") })),
    }
}

/// 执行本机配好的起停指令。外部只能发语义，不能发任意命令。
fn handle_svc(body: &[u8], peer: &str, cfg: &Arc<Mutex<Config>>, tx: &Sender<Event>) -> (u16, Value) {
    let v: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return (400, json!({ "ok": false, "output": format!("body 不是合法 JSON：{e}") })),
    };
    let op = v.get("op").and_then(|x| x.as_str()).unwrap_or("").trim().to_lowercase();
    if op != "start" && op != "stop" {
        let _ = tx.send(Event::Rejected { peer: peer.to_string() });
        return (400, json!({ "ok": false, "output": "op 只能是 start / stop" }));
    }
    let (cmd, timeout) = {
        let c = cfg.lock().map(|c| c.clone()).unwrap_or_default();
        (if op == "start" { c.start_cmd.trim().to_string() } else { c.stop_cmd.trim().to_string() }, c.cmd_timeout_secs)
    };
    if cmd.is_empty() {
        let _ = tx.send(Event::Rejected { peer: peer.to_string() });
        return (200, json!({ "ok": false, "output": format!("本机未配置{}指令", if op == "start" { "启动" } else { "停止" }) }));
    }

    let _ = tx.send(Event::Requested { peer: peer.to_string(), cmd: cmd.clone(), op: op.clone() });
    // 启动：起完即回（服务常驻，等退出会卡死）；停止：等退出确认显存真释放
    let out = if op == "start" {
        runner::run_detached(&cmd)
    } else {
        runner::run_blocking(&cmd, std::time::Duration::from_secs(timeout.max(10)))
    };
    let _ = tx.send(Event::Executed {
        peer: peer.to_string(),
        cmd,
        op: op.clone(),
        ok: out.ok,
        detail: out.detail.clone(),
    });
    (200, json!({ "ok": out.ok, "exit_code": out.exit_code, "output": out.detail }))
}

fn write_response(stream: &mut TcpStream, status: u16, payload: &Value) -> std::io::Result<()> {
    let bytes = payload.to_string();
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reason(status),
        bytes.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(bytes.as_bytes())?;
    stream.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Internal Server Error",
    }
}
