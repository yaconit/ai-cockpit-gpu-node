//! GPU 算力机代理：接收驾驶舱的显存查询与大模型起停请求，并把全过程显示在界面上。
//!
//! 用法：双击 exe。同目录 gpu-node.json 存监听端口、节点名、起停指令、ComfyUI 根目录。
//! 起停指令只在这台机器上配，驾驶舱那边只填地址。
//! 局域网内免鉴权，只在可信内网监听。

#![cfg_attr(not(feature = "console"), windows_subsystem = "windows")]

mod config;
mod events;
mod http;
mod runner;
mod vram;

use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

use gpui::{
    prelude::*, App, AppContext, AsyncApp, Bounds, ClipboardItem, Context, PathPromptOptions,
    SharedString, WeakEntity, Window, WindowBounds, WindowOptions, div, px, rgb, size,
};
use gpui_platform::application;

use config::Config;
use events::{Event, Level, LogLine};

const LOG_LIMIT: usize = 300;
const TITLE: &str = "GPU 算力机代理";

fn main() {
    let cfg = Arc::new(Mutex::new(config::load()));
    let (tx, rx) = channel::<Event>();
    http::spawn_server(cfg.clone(), tx);

    application().run(move |cx: &mut App| {
        let app = cx.new(|_| NodeApp::new(cfg, rx));
        let weak = app.downgrade();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |cx| loop {
            bg.timer(std::time::Duration::from_secs(2)).await;
            let _ = cx.update(|cx| weak.update(cx, |app, _| app.tick()));
            cx.refresh();
        })
        .detach();

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(900.0), px(700.0)),
                    cx,
                ))),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(SharedString::from(TITLE)),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, _| app,
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

struct NodeApp {
    cfg: Arc<Mutex<Config>>,
    /// 界面上正在编辑的值（点保存才写盘）
    draft: Config,
    dirty: bool,
    server_up: bool,
    server_err: Option<String>,
    peer: Option<String>,
    peer_secs: Option<u64>,
    vram: Option<(u64, u64)>,
    logs: Vec<LogLine>,
    rx: Receiver<Event>,
}

impl NodeApp {
    fn new(cfg: Arc<Mutex<Config>>, rx: Receiver<Event>) -> Self {
        let draft = cfg.lock().map(|c| c.clone()).unwrap_or_default();
        let mut app = Self {
            cfg,
            draft,
            dirty: false,
            server_up: false,
            server_err: None,
            peer: None,
            peer_secs: None,
            vram: None,
            logs: Vec::new(),
            rx,
        };
        app.push(Level::Info, &format!("配置文件：{}", config::describe_path()));
        app
    }

    fn push(&mut self, level: Level, text: &str) {
        self.logs.push(LogLine::new(level, text));
        if self.logs.len() > LOG_LIMIT {
            let cut = self.logs.len() - LOG_LIMIT;
            self.logs.drain(..cut);
        }
    }

    fn tick(&mut self) {
        self.vram = vram::query();
        self.peer_secs = self.peer_secs.map(|s| s + 2);
    }

    /// 把 draft 写盘并同步给服务端（起停指令即时生效）。
    fn save(&mut self) {
        match config::save(&self.draft) {
            Ok(()) => {
                if let Ok(mut c) = self.cfg.lock() {
                    *c = self.draft.clone();
                }
                self.dirty = false;
                self.push(Level::Ok, "配置已保存，立即生效");
            }
            Err(e) => self.push(Level::Err, &e),
        }
    }

    /// 弹系统选择器选目录/脚本文件填进指定字段。dirs=true 选文件夹，否则选文件。
    fn pick_path(&mut self, field: String, dirs: bool, cx: &mut Context<Self>) {
        let prompt = if dirs { "选择 ComfyUI 根目录" } else { "选择脚本文件" };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !dirs,
            directories: dirs,
            multiple: false,
            prompt: Some(SharedString::from(prompt)),
        });
        cx.spawn(async move |this: WeakEntity<NodeApp>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(p) = paths.into_iter().next() else { return };
            let raw = p.to_string_lossy().to_string();
            let value = raw;
            let _ = cx.update(|cx| this.update(cx, |a, _| a.set_field(&field, value)));
        })
        .detach();
    }

    fn set_field(&mut self, field: &str, value: String) {
        match field {
            "start" => self.draft.start_cmd = value.clone(),
            "stop" => self.draft.stop_cmd = value.clone(),
            "root" => self.draft.comfyui_root = value,
            "name" => self.draft.name = value,
            _ => return,
        }
        self.dirty = true;
        self.push(Level::Info, &format!("已填入{}（记得点保存）", field_name(field)));
    }

    /// 从剪贴板取一行文本填进指定字段（手输长串时的备用通道）。
    fn paste_into(&mut self, field: &str, cx: &App) {
        let text = match cx.read_from_clipboard().and_then(|c: ClipboardItem| c.text()) {
            Some(t) => t.trim().to_string(),
            None => {
                self.push(Level::Err, "剪贴板里没有文本");
                return;
            }
        };
        if text.is_empty() {
            self.push(Level::Err, "剪贴板是空的");
            return;
        }
        match field {
            "start" => self.draft.start_cmd = text.clone(),
            "stop" => self.draft.stop_cmd = text.clone(),
            "root" => self.draft.comfyui_root = text.clone(),
            "name" => self.draft.name = text.clone(),
            _ => return,
        }
        self.dirty = true;
        self.push(Level::Info, &format!("已粘贴到{}：{text}（记得点保存）", field_name(field)));
    }

    fn reload(&mut self) {
        let fresh = config::load();
        self.push(Level::Info, "已重新读取配置文件");
        if let Ok(mut c) = self.cfg.lock() {
            *c = fresh.clone();
        }
        self.draft = fresh;
        self.dirty = false;
    }

    fn open_notepad(&mut self) {
        let path = config::describe_path();
        let out = runner::run_detached(&format!("notepad.exe \"{path}\""));
        self.push(if out.ok { Level::Ok } else { Level::Err }, &format!("打开配置文件：{}", out.detail));
    }

    fn apply(&mut self, ev: Event) {
        match ev {
            Event::ServerUp(listen, name) => {
                self.server_up = true;
                self.server_err = None;
                self.push(Level::Ok, &format!("{name} 已监听 {listen}，等待驾驶舱连接"));
            }
            Event::ServerFailed(msg) => {
                self.server_up = false;
                self.server_err = Some(msg.clone());
                self.push(Level::Err, &msg);
            }
            Event::Requested { peer, cmd, op } => {
                self.peer = Some(peer.clone());
                self.peer_secs = Some(0);
                self.push(
                    Level::Req,
                    &format!("收到 {peer} 的{}请求，执行本机指令：{cmd}", if op == "start" { "启动" } else { "停止" }),
                );
                self.vram = vram::query();
            }
            Event::Rejected { peer } => self.push(Level::Err, &format!("拒绝 {peer} 的无效请求（本机未配好指令）")),
            Event::Executed { peer, cmd, op, ok, detail } => {
                self.push(
                    if ok { Level::Ok } else { Level::Err },
                    &format!(
                        "{} 的{}指令已执行：{cmd}｜{detail}",
                        peer,
                        if op == "start" { "启动" } else { "停止" }
                    ),
                );
            }
            Event::Info(msg) => self.push(Level::Info, &msg),
        }
    }
}

impl Render for NodeApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut drained = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            drained.push(ev);
        }
        for ev in drained {
            self.apply(ev);
        }

        let used = self.vram.map(|(u, _)| u).unwrap_or(0);
        let total = self.vram.map(|(_, t)| t).unwrap_or(0);
        let ratio = if total > 0 { used as f32 / total as f32 } else { 0.0 };
        let bar_w = px((ratio * 100.0).min(100.0) * 260.0);

        let status_text = if self.server_up {
            format!("监听中　{}", self.draft.listen)
        } else {
            self.server_err.clone().unwrap_or_else(|| "未监听".to_string())
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x14161A))
            .text_color(rgb(0xDFE3E8))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_3()
                    .bg(rgb(0x1B1E24))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .size_2()
                                    .rounded_full()
                                    .bg(if self.server_up { rgb(0x35C06A) } else { rgb(0xE05555) }),
                            )
                            .child(status_text)
                            .text_sm(),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(peer_cell(self.peer.as_ref(), self.peer_secs))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(px(260.0))
                                            .h(px(10.0))
                                            .rounded_sm()
                                            .bg(rgb(0x2A2F37))
                                            .child(
                                                div()
                                                    .w(bar_w)
                                                    .h(px(10.0))
                                                    .rounded_sm()
                                                    .bg(if ratio > 0.9 {
                                                        rgb(0xE05555)
                                                    } else if ratio > 0.7 {
                                                        rgb(0xE6A23C)
                                                    } else {
                                                        rgb(0x35C06A)
                                                    }),
                                            ),
                                    )
                                    .child(vram_text(self.vram))
                                    .text_sm(),
                            ),
                    ),
            )
            .child(config_block(self, cx))
            .child(
                div()
                    .id("gpu_node_logs")
                    .flex_1()
                    .w_full()
                    .overflow_scroll()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(self.logs.iter().cloned().map(|l| {
                        div()
                            .flex()
                            .gap_2()
                            .text_sm()
                            .line_height(px(20.0))
                            .text_color(log_color(l.level))
                            .child(l.time.clone())
                            .child(l.text.clone())
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_2()
                    .bg(rgb(0x1B1E24))
                    .text_color(rgb(0x9AA3AD))
                    .text_xs()
                    .child("驾驶舱「GPU 调度」里选远程算力机，只填 http://本机IP:端口")
                    .child(format!("本机名 {}", self.draft.name)),
            )
    }
}

fn field_name(field: &str) -> &'static str {
    match field {
        "start" => "启动指令",
        "stop" => "停止指令",
        "root" => "ComfyUI 根目录",
        "name" => "本机名",
        _ => "字段",
    }
}

/// 一段配置：当前值 + 粘贴按钮 + 保存/重载/记事本编辑。
fn config_block(app: &mut NodeApp, cx: &mut Context<NodeApp>) -> impl IntoElement {
    let rows = [
        ("start", "启动指令", &app.draft.start_cmd, "未配置"),
        ("stop", "停止指令", &app.draft.stop_cmd, "未配置"),
        ("root", "ComfyUI 根目录", &app.draft.comfyui_root, "未填（不影响出图）"),
    ];

    let mut col = div()
        .flex()
        .flex_col()
        .w_full()
        .px_4()
        .py_3()
        .gap_2()
        .bg(rgb(0x171A1F))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(0xB9C2CC))
                        .child("本机配置（起停指令只在这台机器上填，驾驶舱那边只填地址）"),
                )
                .child(
                    div().flex().gap_2().child(pill_btn("reload", "重载文件", cx, |a, _, cxapp| {
                        a.reload();
                        let _ = cxapp;
                    })),
                ),
        );

    for (key, label, value, placeholder) in rows {
        let shown = if value.trim().is_empty() { placeholder.to_string() } else { value.clone() };
        let empty = value.trim().is_empty();
        let key_owned = key.to_string();
        let key_paste = key.to_string();
        let key_id = key.to_string();
        let pick_label = if key == "root" { "选目录" } else { "选脚本" };
        let pick_dirs = key == "root";
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .w_full()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(0x9AA3AD))
                        .w(px(110.0))
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .text_color(if empty { rgb(0x6B7280) } else { rgb(0xDFE3E8) })
                        .child(shown),
                )
                .child(
                    div()
                        .id(format!("pick_{key_owned}"))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(rgb(0x2F4A6B))
                        .text_color(rgb(0xC9E2F7))
                        .cursor_pointer()
                        .text_xs()
                        .active(|s| s.opacity(0.8))
                        .child(pick_label)
                        .on_click(cx.listener(move |a, _, _, cxapp| a.pick_path(key_owned.clone(), pick_dirs, cxapp))),
                )
                .child(
                    div()
                        .id(format!("paste_{key_id}"))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(rgb(0x2A313B))
                        .text_color(rgb(0xBFD6EA))
                        .cursor_pointer()
                        .text_xs()
                        .active(|s| s.opacity(0.8))
                        .child("粘贴")
                        .on_click(cx.listener(move |a, _, _, cxapp| a.paste_into(&key_paste, cxapp))),
                ),
        );
    }

    col.child(
        div()
            .flex()
            .gap_2()
            .pt_1()
            .child(action_btn("save", if app.dirty { "保存配置（未保存）" } else { "保存配置" }, 0x2F6B45, cx, |a, _, _| a.save()))
            .child(action_btn("notepad", "用记事本编辑", 0x2A313B, cx, |a, _, _| a.open_notepad())),
    )
}

fn pill_btn(id: &'static str, text: &'static str, cx: &mut Context<NodeApp>, f: impl Fn(&mut NodeApp, &mut Window, &mut App) + 'static) -> impl IntoElement {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_sm()
        .bg(rgb(0x2A313B))
        .text_color(rgb(0xBFD6EA))
        .cursor_pointer()
        .text_xs()
        .active(|s| s.opacity(0.8))
        .child(text)
        .on_click(cx.listener(move |a, _, w, cxapp| f(a, w, cxapp)))
}

fn action_btn(id: &'static str, text: &'static str, bg: u32, cx: &mut Context<NodeApp>, f: impl Fn(&mut NodeApp, &mut Window, &mut App) + 'static) -> impl IntoElement {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_sm()
        .bg(rgb(bg))
        .text_color(rgb(0xFFFFFF))
        .cursor_pointer()
        .text_sm()
        .active(|s| s.opacity(0.8))
        .child(text)
        .on_click(cx.listener(move |a, _, w, cxapp| f(a, w, cxapp)))
}

fn peer_cell(peer: Option<&String>, secs: Option<u64>) -> impl IntoElement {
    match peer {
        Some(ip) => {
            let ago = secs.map(|s| format!("{s} 秒前")).unwrap_or_default();
            div()
                .flex()
                .items_center()
                .gap_1()
                .child("驾驶舱")
                .child(format!("{ip}　{ago}"))
                .text_color(rgb(0x8FD4FF))
                .text_sm()
                .into_any_element()
        }
        None => div()
            .child("驾驶舱：尚未连接")
            .text_color(rgb(0x6B7280))
            .text_sm()
            .into_any_element(),
    }
}

fn vram_text(v: Option<(u64, u64)>) -> String {
    match v {
        Some((u, t)) => format!("显存 {} / {} MB", u, t),
        None => "显存读数不可用（本机无 NVIDIA 卡或命令失败）".to_string(),
    }
}

fn log_color(level: Level) -> gpui::Hsla {
    match level {
        Level::Ok => rgb(0x7FD6A0).into(),
        Level::Req => rgb(0x8FD4FF).into(),
        Level::Err => rgb(0xF08A8A).into(),
        Level::Info => rgb(0xB9C2CC).into(),
    }
}
