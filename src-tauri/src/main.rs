//! dao-distill Tauri 客户端入口。
//!
//! 职责：
//! - 承载 UI（知微道场）+ 太极设置面板
//! - 后台调度器 + 扫描器
//! - 内嵌 MCP HTTP 服务器（阳·放），WorkBuddy 通过
//!   `http://127.0.0.1:<port>/mcp` 检索 vault 经验

// release 构建时不弹出命令行窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Arc, Mutex};

use dao_distill_core::config::Config;
use dao_distill_core::scheduler::Scheduler;
use dao_distill_core::trigger::maybe_emit_trigger;
use dao_distill_core::status::PipelineStatus;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

/// 应用共享状态：配置 / 状态 / 调度器。均为 `Arc<Mutex<…>>` 以满足
/// `Send + Sync`，供 Tauri 命令与后台线程安全访问。
struct AppState {
    config: Arc<Mutex<Config>>,
    status: Arc<Mutex<PipelineStatus>>,
    scheduler: Scheduler,
}

#[derive(serde::Serialize)]
struct ScanResult {
    candidate_count: usize,
    last_scan_at: Option<String>,
}

/// 读取当前配置（太极设置面板的回显数据源）。
#[tauri::command]
fn get_config(state: tauri::State<AppState>) -> Config {
    state.config.lock().unwrap().clone()
}

/// 写入配置：落盘 + 热更新内存（调度器每轮重新读取，立即生效）。
#[tauri::command]
fn set_config(state: tauri::State<AppState>, new: Config) -> Result<(), String> {
    new.save(None).map_err(|e| e.to_string())?;
    *state.config.lock().unwrap() = new;
    Ok(())
}

/// 立即触发一次扫描，返回候选数与时间戳（不阻塞调度循环）。
#[tauri::command]
fn scan_now(state: tauri::State<AppState>) -> Result<ScanResult, String> {
    state.scheduler.trigger_now().map_err(|e| e.to_string())?;
    let st = state.status.lock().unwrap();
    Ok(ScanResult {
        candidate_count: st.candidate_count,
        last_scan_at: st.last_scan_at.map(|t| t.to_rfc3339()),
    })
}

/// 读取管线状态（UI 状态条 / 状态面板数据源）。
#[tauri::command]
fn get_status(state: tauri::State<AppState>) -> PipelineStatus {
    state.status.lock().unwrap().clone()
}

/// 获取 vault 概要信息（UI 首页展示用）。
#[derive(serde::Serialize)]
struct VaultSummary {
    vault_path: String,
    vault_exists: bool,
    note_count: usize,
    tag_count: usize,
    workspace_count: usize,
    scan_enabled: bool,
    scan_interval_min: u64,
    min_score: f64,
    state_word: String,
    candidate_count: usize,
    mcp_port: u16,
}

#[tauri::command]
fn get_vault_summary(state: tauri::State<AppState>) -> VaultSummary {
    let cfg = state.config.lock().unwrap().clone();
    let st = state.status.lock().unwrap().clone();

    let vault_path = cfg.vault_path.clone();
    let vault_exists = vault_path.exists();
    let note_count = if vault_exists {
        dao_distill_core::vault::walk_markdown(&vault_path, &cfg.skip_dirs).len()
    } else {
        0
    };
    let tag_count = if vault_exists {
        // 简单统计：遍历所有笔记收集 tags
        let mut tags = std::collections::HashSet::new();
        for md in dao_distill_core::vault::walk_markdown(&vault_path, &cfg.skip_dirs) {
            if let Ok(content) = std::fs::read_to_string(&md) {
                for t in dao_distill_core::vault::note_tags(&content) {
                    tags.insert(t);
                }
            }
        }
        tags.len()
    } else {
        0
    };

    let mcp_port: u16 = std::env::var("DAO_DISTILL_MCP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(62525);

    VaultSummary {
        vault_path: cfg.vault_path.to_string_lossy().to_string(),
        vault_exists,
        note_count,
        tag_count,
        workspace_count: cfg.workspaces.len(),
        scan_enabled: cfg.scan_enabled,
        scan_interval_min: cfg.scan_interval_min,
        min_score: cfg.min_score,
        state_word: st.state_word,
        candidate_count: st.candidate_count,
        mcp_port,
    }
}

/// 获取 vault 完整分析数据（五玉简所需全部指标）。
#[derive(serde::Serialize)]
struct VaultAnalytics {
    state_word: String,
    // 体
    note_count: usize,
    tag_count: usize,
    tag_list: Vec<serde_json::Value>,
    dir_distribution: Vec<serde_json::Value>,
    // 络
    total_wikilinks: usize,
    hub_notes: Vec<serde_json::Value>,
    orphan_notes: Vec<String>,
    // 衡
    recently_modified: usize,
    stale_notes: usize,
    // 域
    mocs: Vec<serde_json::Value>,
    cross_concepts: Vec<serde_json::Value>,
    // 活
    activity_buckets: serde_json::Value,
    recent_notes: Vec<serde_json::Value>,
}

#[tauri::command]
fn get_vault_analytics(state: tauri::State<AppState>) -> VaultAnalytics {
    let cfg = state.config.lock().unwrap().clone();
    let vault_path = cfg.vault_path.clone();

    if !vault_path.exists() {
        return VaultAnalytics {
            state_word: "待命".to_string(),
            note_count: 0, tag_count: 0, tag_list: vec![],
            dir_distribution: vec![], total_wikilinks: 0,
            hub_notes: vec![], orphan_notes: vec![],
            recently_modified: 0, stale_notes: 0,
            mocs: vec![], cross_concepts: vec![],
            activity_buckets: serde_json::json!({}), recent_notes: vec![],
        };
    }

    use std::collections::{HashMap, HashSet};
    use std::time::{SystemTime, UNIX_EPOCH};

    // 扫描所有笔记
    let now_sec = SystemTime::now()
        .duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let day_sec: i64 = 86400;

    let mut all_tags: HashMap<String, usize> = HashMap::new();
    let mut dir_counts: HashMap<String, usize> = HashMap::new();
    let mut all_outlinks: HashMap<String, Vec<String>> = HashMap::new();
    let mut all_notes: Vec<(String, String, i64)> = Vec::new(); // (rel_path, stem, mtime)
    let mut note_stems: HashMap<String, String> = HashMap::new(); // stem → rel_path
    let mut mocs: Vec<serde_json::Value> = Vec::new();

    for md_path in dao_distill_core::vault::walk_markdown(&vault_path, &cfg.skip_dirs) {
        let content = std::fs::read_to_string(&md_path).unwrap_or_default();
        let rel = md_path.strip_prefix(&vault_path).unwrap_or(&md_path)
            .to_string_lossy().to_string();
        let stem = md_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let mtime = std::fs::metadata(&md_path).ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        // 标签
        let tags = dao_distill_core::vault::note_tags(&content);
        for t in &tags {
            *all_tags.entry(t.clone()).or_default() += 1;
        }
        let _tag_count = tags.len();

        // 目录分布
        if let Some(parent) = md_path.parent() {
            if let Some(dir_name) = parent.file_name().map(|s| s.to_string_lossy().to_string()) {
                if !dir_name.starts_with('.') && !dir_name.starts_with('_') {
                    *dir_counts.entry(dir_name).or_default() += 1;
                }
            }
        }

        // 出链
        let outlinks = dao_distill_core::vault::resolve_outlinks(&content);
        all_outlinks.insert(stem.clone(), outlinks.clone());

        all_notes.push((rel.clone(), stem.clone(), mtime));
        note_stems.insert(stem.clone(), rel.clone());

        // MOC（mocs/ 目录下的笔记）
        if rel.starts_with("mocs/") || rel.starts_with("mocs\\") {
            let title = dao_distill_core::vault::note_title(&content, &stem);
            mocs.push(serde_json::json!({
                "path": rel, "title": title, "tags": tags, "outlinks": outlinks.len()
            }));
        }
    }

    // ---- 标签排序 ----
    let mut tag_list: Vec<serde_json::Value> = all_tags.into_iter()
        .map(|(k, v)| serde_json::json!({"name": k, "count": v}))
        .collect();
    tag_list.sort_by(|a, b| b["count"].as_u64().unwrap_or(0).cmp(&a["count"].as_u64().unwrap_or(0)));
    tag_list.truncate(30);
    let tag_count = tag_list.len();

    // ---- 目录分布 ----
    let mut dir_distribution: Vec<serde_json::Value> = dir_counts.into_iter()
        .map(|(k, v)| serde_json::json!({"dir": k, "count": v}))
        .collect();
    dir_distribution.sort_by(|a, b| b["count"].as_u64().unwrap_or(0).cmp(&a["count"].as_u64().unwrap_or(0)));

    // ---- 链接图 ----
    let mut total_wikilinks: usize = 0;
    let mut link_counts: HashMap<String, usize> = HashMap::new();
    let mut has_backlinks: HashSet<String> = HashSet::new();

    for (stem, links) in &all_outlinks {
        total_wikilinks += links.len();
        *link_counts.entry(stem.clone()).or_default() += links.len();
        for link in links {
            has_backlinks.insert(link.clone());
        }
    }

    // 枢纽：出链 + 入链 ≥ 5
    let mut hub_notes: Vec<serde_json::Value> = Vec::new();
    for (stem, links) in &all_outlinks {
        let total = links.len() + if has_backlinks.contains(stem) { 1 } else { 0 };
        if total >= 3 {
            if let Some(rel) = note_stems.get(stem) {
                hub_notes.push(serde_json::json!({
                    "name": stem,
                    "path": rel,
                    "connections": total,
                    "outlinks": links.len(),
                }));
            }
        }
    }
    hub_notes.sort_by(|a, b| b["connections"].as_u64().unwrap_or(0).cmp(&a["connections"].as_u64().unwrap_or(0)));
    hub_notes.truncate(20);

    // 孤立笔记：零出链 且 无反向链接
    let mut orphan_notes: Vec<String> = Vec::new();
    for (stem, links) in &all_outlinks {
        if links.is_empty() && !has_backlinks.contains(stem) {
            if let Some(rel) = note_stems.get(stem) {
                orphan_notes.push(rel.clone());
            }
        }
    }
    orphan_notes.sort();
    orphan_notes.truncate(30);

    // ---- 活跃度 ----
    let mut d0 = 0; let mut d1 = 0; let mut d3 = 0; let mut d7 = 0; let mut old = 0;
    let mut recent_notes: Vec<serde_json::Value> = Vec::new();

    for (rel, stem, mtime) in &all_notes {
        let age_days = (now_sec - mtime) / day_sec;
        if age_days <= 1 { d0 += 1; } else if age_days <= 3 { d1 += 1; }
        else if age_days <= 7 { d3 += 1; } else if age_days <= 30 { d7 += 1; } else { old += 1; }

        recent_notes.push(serde_json::json!({
            "path": rel, "name": stem, "days_ago": age_days
        }));
    }
    recent_notes.sort_by(|a, b| a["days_ago"].as_i64().unwrap_or(9999).cmp(&b["days_ago"].as_i64().unwrap_or(9999)));
    recent_notes.truncate(15);

    let recently_modified = d0 + d1 + d3;
    let stale_notes = old;

    // ---- 跨域概念 ----
    let mut cross_concepts: Vec<serde_json::Value> = Vec::new();
    let mut concept_refs: HashMap<String, HashSet<String>> = HashMap::new();
    for (stem, links) in &all_outlinks {
        for link in links {
            if link.starts_with("concepts/") || link.starts_with("concepts\\") {
                let concept = link.trim_start_matches("concepts/").trim_start_matches("concepts\\");
                concept_refs.entry(concept.to_string()).or_default().insert(stem.clone());
            }
        }
    }
    for (concept, refs) in &concept_refs {
        if refs.len() >= 2 {
            cross_concepts.push(serde_json::json!({
                "name": concept,
                "ref_count": refs.len(),
                "refs": refs.iter().take(5).collect::<Vec<_>>(),
            }));
        }
    }
    cross_concepts.sort_by(|a, b| b["ref_count"].as_u64().unwrap_or(0).cmp(&a["ref_count"].as_u64().unwrap_or(0)));
    cross_concepts.truncate(20);

    mocs.sort_by(|a, b| a["title"].as_str().unwrap_or("").cmp(b["title"].as_str().unwrap_or("")));

    let st = state.status.lock().unwrap().clone();

    VaultAnalytics {
        state_word: st.state_word,
        note_count: all_notes.len(),
        tag_count,
        tag_list,
        dir_distribution,
        total_wikilinks,
        hub_notes,
        orphan_notes,
        recently_modified,
        stale_notes,
        mocs,
        cross_concepts,
        activity_buckets: serde_json::json!({
            "d0": d0, "d1": d1, "d3": d3, "d7": d7, "old": old
        }),
        recent_notes,
    }
}

// ---------------------------------------------------------------------------
// MCP HTTP 服务器（内嵌）
// ---------------------------------------------------------------------------

/// 在后台线程启动 MCP HTTP 服务器，返回监听端口。
fn start_mcp_http_server(config: Arc<Mutex<Config>>) -> u16 {
    let port: u16 = std::env::var("DAO_DISTILL_MCP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(62525);

    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new()
            .expect("创建 MCP HTTP tokio runtime 失败");

        rt.block_on(async move {
            let app = axum::Router::new()
                .route("/mcp", axum::routing::post(handle_mcp))
                .route("/health", axum::routing::get(|| async { "OK" }))
                .with_state(config);

            let addr = format!("127.0.0.1:{port}");
            eprintln!("[dao-distill-mcp] HTTP 服务器启动于 http://{addr}/mcp");

            let listener = tokio::net::TcpListener::bind(&addr).await
                .expect("MCP HTTP 端口绑定失败");

            axum::serve(listener, app).await
                .expect("MCP HTTP 服务器运行失败");
        });
    });

    port
}

/// MCP HTTP 请求处理：POST /mcp
async fn handle_mcp(
    state: axum::extract::State<Arc<Mutex<Config>>>,
    body: String,
) -> (axum::http::StatusCode, axum::response::Json<serde_json::Value>) {
    // 解析 JSON-RPC 2.0 请求
    let request: serde_json::Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                axum::response::Json(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                })),
            );
        }
    };

    let method = request.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let id = request.get("id").cloned().unwrap_or(serde_json::Value::Null);
    let is_notification = request.get("id").is_none();

    // 通知处理
    if is_notification {
        if method == "notifications/initialized" {
            eprintln!("[dao-distill-mcp] 客户端初始化完成");
        }
        return (
            axum::http::StatusCode::OK,
            axum::response::Json(serde_json::json!({})),
        );
    }

    // 从共享状态读取最新配置，创建 McpContext
    let cfg = state.lock().unwrap().clone();
    let ctx = dao_distill_mcp::McpContext::from_config(cfg);

    let response = match method {
        "initialize" => {
            let protocol_version = request
                .get("params")
                .and_then(|p| p.get("protocolVersion"))
                .and_then(|v| v.as_str())
                .unwrap_or("0.1.0");
            serde_json::json!({
                "jsonrpc": "2.0", "id": id,
                "result": {
                    "protocolVersion": protocol_version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "dao-distill-mcp", "version": "0.1.0" }
                }
            })
        }
        "tools/list" => {
            let tools = dao_distill_mcp::tool_definitions();
            serde_json::json!({
                "jsonrpc": "2.0", "id": id,
                "result": { "tools": tools }
            })
        }
        "tools/call" => {
            let params = request.get("params").cloned().unwrap_or(serde_json::Value::Null);
            let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let arguments = params.get("arguments").cloned().unwrap_or(serde_json::Value::Null);

            match dao_distill_mcp::execute_tool(&ctx, tool_name, &arguments) {
                Ok(text) => serde_json::json!({
                    "jsonrpc": "2.0", "id": id,
                    "result": { "content": [{"type": "text", "text": text}] }
                }),
                Err(err_msg) => serde_json::json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32000, "message": err_msg }
                }),
            }
        }
        _ => serde_json::json!({
            "jsonrpc": "2.0", "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {method}") }
        }),
    };

    (axum::http::StatusCode::OK, axum::response::Json(response))
}

// ---------------------------------------------------------------------------
// 技能初始化：把内置技能资源全局安装到用户磁盘的各 IDE 技能目录
// ---------------------------------------------------------------------------

/// 递归复制目录（合并式：覆盖同名文件，保留目标目录中其它内容）。返回复制的文件数。
fn copy_dir_recursive(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<u64> {
    let mut count = 0u64;
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            count += copy_dir_recursive(&path, &target)?;
        } else {
            std::fs::copy(&path, &target)?;
            count += 1;
        }
    }
    Ok(count)
}

/// 将打包内的 `resources/skills` 安装到用户家目录下的各 IDE 全局技能目录：
/// `~/.workbuddy/skills`、`~/.claude/skills`、`~/.cursor/skills`、`~/.trae/skills`。
fn init_skills(app: &tauri::AppHandle) -> String {
    let resource_dir = match app.path().resource_dir() {
        Ok(d) => d,
        Err(e) => return format!("无法定位资源目录：{e}"),
    };
    let skills_src = resource_dir.join("skills");
    if !skills_src.exists() {
        return "未找到内置技能资源（安装包可能缺少 resources/skills）".to_string();
    }
    let home = match app.path().home_dir() {
        Ok(h) => h,
        Err(e) => return format!("无法定位用户主目录：{e}"),
    };

    let targets = ["workbuddy", "claude", "cursor", "trae"];
    let mut lines = Vec::new();
    for name in targets {
        let dir = home.join(format!(".{name}")).join("skills");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            lines.push(format!("· {name}：创建目录失败（{e}）"));
            continue;
        }
        match copy_dir_recursive(&skills_src, &dir) {
            Ok(n) => lines.push(format!("· {name}：已安装 {n} 个文件 → ~/.{name}/skills")),
            Err(e) => lines.push(format!("· {name}：复制失败（{e}）")),
        }
    }
    lines.join("\n")
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
fn main() {
    // 共享状态
    let config = Arc::new(Mutex::new(
        Config::load(None).expect("加载配置失败（请检查 ~/.dao-distill/config.yaml 或环境变量 DAO_DISTILL_CONFIG）"),
    ));
    let status = Arc::new(Mutex::new(PipelineStatus::new()));
    let scheduler = Scheduler::new(config.clone(), status.clone());

    // 注入定时回调：扫描工作空间 → 更新候选计数与增量
    {
        let cfg = config.clone();
        let st = status.clone();
        scheduler.set_on_tick(Arc::new(move || {
            match maybe_emit_trigger(&cfg.lock().unwrap()) {
                Ok(o) => {
                    let mut s = st.lock().unwrap();
                    s.candidate_count = o.total_candidates;
                    s.state_word = if o.wrote {
                        "批次就绪".to_string()
                    } else {
                        "自运转".to_string()
                    };
                }
                Err(e) => eprintln!("定时触发（写 trigger.json）失败：{e}"),
            }
        }));
    }
    scheduler.start();

    // 启动内嵌 MCP HTTP 服务器
    let mcp_port = start_mcp_http_server(config.clone());
    eprintln!("[dao-distill] MCP 检索面已就绪：http://127.0.0.1:{mcp_port}/mcp");

    tauri::Builder::default()
        .setup(|app| {
            // 系统托盘：支持后台运行
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let show = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
            let hide = MenuItem::with_id(app, "hide", "隐藏窗口", true, None::<&str>)?;
            let init_skills_item = MenuItem::with_id(app, "init_skills", "技能初始化", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &hide, &init_skills_item, &quit])?;
            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().cloned().expect("缺少窗口图标"))
                .tooltip("知微 · 太虚道枢")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "quit" => app.exit(0),
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "hide" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.hide();
                        }
                    }
                    "init_skills" => {
                        let msg = init_skills(app);
                        app.dialog().message(msg.as_str()).title("技能初始化").show(|_| {});
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    // 仅左键单击切换窗口显隐；右键留给系统菜单
                    if let tauri::tray::TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Left,
                        button_state: tauri::tray::MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            if w.is_visible().unwrap_or(false) {
                                let _ = w.hide();
                            } else {
                                let _ = w.show();
                                let _ = w.set_focus();
                            }
                        }
                    }
                })
                .build(app)?;

            // 关闭窗口时隐藏到系统托盘，而非退出应用
            if let Some(window) = app.get_webview_window("main") {
                let w = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = w.hide();
                    }
                });
            }

            // 初始状态：显示窗口（默认）
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            config,
            status,
            scheduler,
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            set_config,
            scan_now,
            get_status,
            get_vault_summary,
            get_vault_analytics
        ])
        .run(tauri::generate_context!())
        .expect("启动 dao-distill 失败");
}