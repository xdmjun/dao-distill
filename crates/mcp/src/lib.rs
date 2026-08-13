//! dao-distill-mcp 核心库 — 供 stdio MCP 和 Tauri 内嵌 MCP 共用。
//!
//! 导出工具定义、执行函数、上下文，两种入口（stdio / HTTP）只需实现
//! JSON-RPC 2.0 传输层并调用 `execute_tool` 即可。
//!
//! # 性能优化
//!
//! - 启动时构建完整内存索引（`McpIndex`），后续查询走内存，避免重复磁盘 I/O。
//! - 索引构建使用 `rayon` 并行处理，2000 笔记约 26ms（Apple Silicon 10 核）。
//! - 文件监听器（`notify`）增量更新索引，vault 外编辑后自动同步。
//! - 目录遍历使用 `ignore` crate，原生支持 `.gitignore` 和隐藏目录跳过。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::sync::mpsc;
use std::time::Duration;

use dao_distill_core::config::Config;
use dao_distill_core::vault;
use notify::Watcher;
use rayon::prelude::*;

// ---------------------------------------------------------------------------
// Vault 内存索引
// ---------------------------------------------------------------------------

/// Vault 内存索引 — 启动时完整构建，文件监听器增量更新。
///
/// 所有 vault 级操作（搜索、标签、链接图）均走此索引，避免重复全量磁盘遍历。
pub struct McpIndex {
    vault_root: PathBuf,
    /// 内容缓存（路径 → 前 8K 字符），供全文搜索
    content_cache: HashMap<PathBuf, String>,
    /// 元数据缓存（路径 → 标题、标签、出链）
    meta_cache: HashMap<PathBuf, vault::NoteMeta>,
    /// 反向链接索引（目标 stem → 来源路径列表）
    backlink_index: HashMap<String, Vec<PathBuf>>,
    /// 标签索引（标签 → 文件路径列表）
    tag_index: HashMap<String, Vec<PathBuf>>,
    /// 目录树缓存（懒构建，文件变更时失效）
    tree_cache: Option<serde_json::Value>,
    /// 所有 Markdown 文件路径
    all_paths: Vec<PathBuf>,
}

impl McpIndex {
    /// 从磁盘构建完整索引（启动时调用，并行处理）。
    fn build(vault_root: &Path, extra_skip: &[String]) -> Self {
        let paths = vault::walk_markdown(vault_root, extra_skip);
        let total = paths.len();

        // 并行读取并解析所有文件
        let entries: Vec<_> = paths
            .par_iter()
            .map(|path| {
                let content = std::fs::read_to_string(path).unwrap_or_default();
                let preview = content.chars().take(8192).collect::<String>();
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let meta = vault::NoteMeta {
                    title: vault::note_title(&content, &stem),
                    tags: vault::note_tags(&content),
                    outlinks: vault::resolve_outlinks(&content),
                };
                (path.clone(), preview, meta)
            })
            .collect();

        let mut content_cache = HashMap::with_capacity(entries.len());
        let mut meta_cache = HashMap::with_capacity(entries.len());
        let mut tag_index: HashMap<String, Vec<PathBuf>> = HashMap::new();
        let mut backlink_index: HashMap<String, Vec<PathBuf>> = HashMap::new();

        for (path, preview, meta) in &entries {
            content_cache.insert(path.clone(), preview.clone());
            meta_cache.insert(path.clone(), meta.clone());

            for tag in &meta.tags {
                tag_index.entry(tag.clone()).or_default().push(path.clone());
            }
            for outlink in &meta.outlinks {
                backlink_index
                    .entry(outlink.clone())
                    .or_default()
                    .push(path.clone());
            }
        }

        let all_paths: Vec<PathBuf> = entries.into_iter().map(|(p, _, _)| p).collect();

        eprintln!(
            "[dao-distill-mcp] 索引构建完成：{total} 文件，{} 标签，{} 反向链接条目",
            tag_index.len(),
            backlink_index.len(),
        );

        McpIndex {
            vault_root: vault_root.to_path_buf(),
            content_cache,
            meta_cache,
            backlink_index,
            tag_index,
            tree_cache: None,
            all_paths,
        }
    }

    /// 增量更新单文件（文件变更时由监听器调用）。
    fn update_file(&mut self, path: &Path) {
        let content = std::fs::read_to_string(path).unwrap_or_default();
        let preview = content.chars().take(8192).collect::<String>();
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let meta = vault::NoteMeta {
            title: vault::note_title(&content, &stem),
            tags: vault::note_tags(&content),
            outlinks: vault::resolve_outlinks(&content),
        };

        // 清理旧索引
        if let Some(old_meta) = self.meta_cache.get(path) {
            for tag in &old_meta.tags {
                if let Some(files) = self.tag_index.get_mut(tag) {
                    files.retain(|p| p != path);
                }
            }
            for outlink in &old_meta.outlinks {
                if let Some(backlinks) = self.backlink_index.get_mut(outlink) {
                    backlinks.retain(|p| p != path);
                }
            }
        }

        // 更新缓存
        self.content_cache.insert(path.to_path_buf(), preview);
        self.meta_cache.insert(path.to_path_buf(), meta.clone());

        // 添加新索引
        for tag in &meta.tags {
            self.tag_index
                .entry(tag.clone())
                .or_default()
                .push(path.to_path_buf());
        }
        for outlink in &meta.outlinks {
            self.backlink_index
                .entry(outlink.clone())
                .or_default()
                .push(path.to_path_buf());
        }

        // 确保路径在 all_paths 中
        if !self.all_paths.contains(&path.to_path_buf()) {
            self.all_paths.push(path.to_path_buf());
        }

        self.tree_cache = None;
    }

    /// 移除文件（文件删除时由监听器调用）。
    fn remove_file(&mut self, path: &Path) {
        self.content_cache.remove(path);
        self.all_paths.retain(|p| p != path);

        if let Some(meta) = self.meta_cache.remove(path) {
            for tag in &meta.tags {
                if let Some(files) = self.tag_index.get_mut(tag) {
                    files.retain(|p| p != path);
                }
            }
            for outlink in &meta.outlinks {
                if let Some(backlinks) = self.backlink_index.get_mut(outlink) {
                    backlinks.retain(|p| p != path);
                }
            }
        }

        self.tree_cache = None;
    }

    /// 获取或构建目录树缓存。
    fn get_or_build_tree(&mut self) -> serde_json::Value {
        if let Some(ref cached) = self.tree_cache {
            return cached.clone();
        }

        let skip_dirs: [&str; 4] = [".git", ".obsidian", ".advwiki", "node_modules"];
        let root = &self.vault_root;
        let mut tree: Vec<serde_json::Value> = Vec::new();

        let entries = match std::fs::read_dir(root) {
            Ok(e) => e,
            Err(_) => {
                return serde_json::json!({ "root": root.to_string_lossy(), "structure": [] });
            }
        };

        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name.starts_with('_') {
                continue;
            }
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                if skip_dirs.contains(&name.as_str()) {
                    continue;
                }
                let sub = Self::dir_tree(entry.path(), root, &skip_dirs);
                tree.push(serde_json::json!({
                    "type": "directory",
                    "name": name,
                    "children": sub
                }));
            } else if name.ends_with(".md") {
                tree.push(serde_json::json!({ "type": "file", "name": name }));
            }
        }

        let result = serde_json::json!({
            "root": root.to_string_lossy(),
            "structure": tree
        });
        self.tree_cache = Some(result.clone());
        result
    }

    fn dir_tree(dir: PathBuf, root: &Path, skip_dirs: &[&str]) -> Vec<serde_json::Value> {
        let mut children: Vec<serde_json::Value> = Vec::new();
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => return children,
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name.starts_with('_') {
                continue;
            }
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                if skip_dirs.contains(&name.as_str()) {
                    continue;
                }
                let sub = Self::dir_tree(entry.path(), root, skip_dirs);
                children.push(serde_json::json!({
                    "type": "directory",
                    "name": name,
                    "children": sub
                }));
            } else if name.ends_with(".md") {
                let rel = entry
                    .path()
                    .strip_prefix(root)
                    .unwrap_or(entry.path().as_ref())
                    .to_string_lossy()
                    .to_string();
                children.push(serde_json::json!({
                    "type": "file",
                    "name": name,
                    "path": rel
                }));
            }
        }
        children
    }
}

// ---------------------------------------------------------------------------
// 文件监听器（P3：增量更新）
// ---------------------------------------------------------------------------

/// 启动文件监听线程，监听 vault 目录的 `.md` 文件变更，增量更新索引。
///
/// 返回 `Sender<()>`，发送信号可关闭监听器。
fn start_watcher(vault_root: PathBuf, index: Arc<RwLock<McpIndex>>) -> mpsc::Sender<()> {
    let (shutdown_tx, shutdown_rx) = mpsc::channel::<()>();
    let (event_tx, event_rx) = mpsc::channel::<notify::Event>();

    let mut watcher = match notify::recommended_watcher(
        move |res: Result<notify::Event, notify::Error>| {
            if let Ok(event) = res {
                let _ = event_tx.send(event);
            }
        },
    ) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("[dao-distill-mcp] 文件监听器创建失败: {e}");
            return shutdown_tx;
        }
    };

    if let Err(e) = watcher.watch(&vault_root, notify::RecursiveMode::Recursive) {
        eprintln!("[dao-distill-mcp] 监听目录失败: {e}");
        return shutdown_tx;
    }

    std::thread::spawn(move || {
        let _watcher = watcher; // keep alive in this thread
        let mut changed: HashSet<PathBuf> = HashSet::new();
        let mut last_debounce = std::time::Instant::now();

        loop {
            // 检查关闭信号
            if shutdown_rx.try_recv().is_ok() {
                eprintln!("[dao-distill-mcp] 文件监听器已关闭");
                break;
            }

            // 收集事件
            while let Ok(event) = event_rx.try_recv() {
                if matches!(
                    event.kind,
                    notify::EventKind::Create(_)
                        | notify::EventKind::Modify(_)
                        | notify::EventKind::Remove(_)
                ) {
                    for path in &event.paths {
                        if path.extension().map(|e| e == "md").unwrap_or(false) {
                            changed.insert(path.clone());
                        }
                    }
                }
            }

            if !changed.is_empty() && last_debounce.elapsed() >= Duration::from_millis(500) {
                // 100ms 额外等待，收拢连续写入
                std::thread::sleep(Duration::from_millis(100));
                while let Ok(event) = event_rx.try_recv() {
                    if matches!(
                        event.kind,
                        notify::EventKind::Create(_)
                            | notify::EventKind::Modify(_)
                            | notify::EventKind::Remove(_)
                    ) {
                        for path in &event.paths {
                            if path.extension().map(|e| e == "md").unwrap_or(false) {
                                changed.insert(path.clone());
                            }
                        }
                    }
                }

                let paths: Vec<PathBuf> = changed.drain().collect();
                if let Ok(mut idx) = index.write() {
                    for path in &paths {
                        let path_abs = if path.is_relative() {
                            vault_root.join(path)
                        } else {
                            path.clone()
                        };
                        if path_abs.exists() {
                            idx.update_file(&path_abs);
                        } else {
                            idx.remove_file(&path_abs);
                        }
                    }
                }
                last_debounce = std::time::Instant::now();
            }

            std::thread::sleep(Duration::from_millis(200));
        }
    });

    shutdown_tx
}

// ---------------------------------------------------------------------------
// 工具定义
// ---------------------------------------------------------------------------

/// MCP 工具定义（tools/list 响应）。
#[derive(serde::Serialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: serde_json::Value,
}

/// 所有工具定义（12 个：8 检索 + 4 控制）。
pub fn tool_definitions() -> Vec<McpTool> {
    vec![
        McpTool {
            name: "search_vault".into(),
            description: "在 vault 中搜索笔记，按子串/关键词匹配文件名、标题、标签和内容，按相关度评分排序返回。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "搜索关键词"},
                    "limit": {"type": "integer", "description": "最大返回数", "default": 10},
                    "scope": {"type": "string", "description": "限定子目录，如 concepts/ 或 entities/", "default": ""}
                },
                "required": ["query"]
            }),
        },
        McpTool {
            name: "read_note".into(),
            description: "读取笔记全文与 frontmatter。path 为 vault 相对路径（如 concepts/model-distillation.md）。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "vault 相对路径（如 concepts/model-distillation.md）"}
                },
                "required": ["path"]
            }),
        },
        McpTool {
            name: "vault_structure".into(),
            description: "返回 vault 的目录树结构（排除 .obsidian/.git）。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        McpTool {
            name: "vault_tags".into(),
            description: "聚合 vault 中所有笔记的 frontmatter tags，同时读取 _tags/tag-index.md。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        McpTool {
            name: "wikilinks".into(),
            description: "解析笔记的 [[wikilink]] 链接图。支持反向链接、出站链接、孤立笔记三种模式。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "vault 相对路径（如 concepts/model-distillation.md）"},
                    "dir": {"type": "string", "description": "方向：backlinks（反向）/ outgoing（出站）/ orphans（孤立）", "default": "outgoing"}
                },
                "required": ["path"]
            }),
        },
        McpTool {
            name: "list_projects".into(),
            description: "读取 .manifest.json，列出所有已摄取项目及其来源路径、最后摄取时间、vault 页面数。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        McpTool {
            name: "list_mocs".into(),
            description: "列出 mocs/ 目录下的索引笔记（Map of Content）。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        McpTool {
            name: "search_metadata".into(),
            description: "按 frontmatter 键值对过滤笔记（如 {\"tags\": \"rust\", \"tier\": \"gold\"}）。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "key": {"type": "string", "description": "frontmatter 键名，如 tags / tier / lifecycle / base_confidence / category"},
                    "value": {"type": "string", "description": "要匹配的值"}
                },
                "required": ["key", "value"]
            }),
        },
        // 控制面 4 工具
        McpTool {
            name: "scan_workspace".into(),
            description: "重新扫描配置中的工作空间，返回新增/变更/删除的候选 .md（增量 diff）。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        McpTool {
            name: "list_candidates".into(),
            description: "列出当前所有待蒸馏候选笔记（扫描结果）。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "limit": {"type": "integer", "description": "最大返回数", "default": 50},
                    "offset": {"type": "integer", "description": "跳过前 N 条", "default": 0}
                }
            }),
        },
        McpTool {
            name: "get_status".into(),
            description: "获取管线状态：上次扫描时间、候选数、增量变化数、摄入状态。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        McpTool {
            name: "set_config".into(),
            description: "更新共享配置（workspace / 阈值 / vault 路径 / 扫描开关）。仅传需改的字段。".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "vault_path": {"type": "string", "description": "vault 路径"},
                    "workspaces": {"type": "array", "items": {"type": "string"}, "description": "工作空间路径列表"},
                    "min_score": {"type": "number", "description": "摄入阈值（≥6 high / ≥3.5 medium / ≥2 low）"},
                    "scan_enabled": {"type": "boolean", "description": "是否启用定期扫描"},
                    "scan_interval_min": {"type": "integer", "description": "扫描间隔（分钟）"}
                }
            }),
        },
    ]
}

// ---------------------------------------------------------------------------
// 上下文
// ---------------------------------------------------------------------------

/// MCP 检索上下文，持有共享配置与 vault 内存索引。
pub struct McpContext {
    pub config: Config,
    pub index: Arc<RwLock<McpIndex>>,
    /// 文件监听器关闭通道（Drop 时自动发送关闭信号）
    pub(crate) watcher_shutdown: Option<mpsc::Sender<()>>,
}

impl Drop for McpContext {
    fn drop(&mut self) {
        if let Some(tx) = self.watcher_shutdown.take() {
            let _ = tx.send(());
        }
    }
}

impl McpContext {
    /// 从磁盘加载配置，并构建 vault 内存索引 + 启动文件监听器。
    pub fn load() -> Self {
        let config = Config::load(None).unwrap_or_default();
        let vault_root = config.vault_path.clone();
        eprintln!("[dao-distill-mcp] vault_path = {}", vault_root.display());

        if vault_root.exists() {
            eprintln!("[dao-distill-mcp] 正在构建 vault 索引（并行）...");
        } else {
            eprintln!("[dao-distill-mcp] 警告：vault 路径不存在，索引为空");
        }

        let index = Arc::new(RwLock::new(McpIndex::build(&vault_root, &config.skip_dirs)));
        let note_count = index.read().unwrap().all_paths.len();

        let watcher_shutdown = if vault_root.exists() {
            let tx = start_watcher(vault_root, index.clone());
            eprintln!("[dao-distill-mcp] 文件监听器已启动");
            Some(tx)
        } else {
            eprintln!("[dao-distill-mcp] 文件监听器未启动（vault 路径不存在）");
            None
        };

        eprintln!("[dao-distill-mcp] 已就绪（{note_count} 文件索引）");
        Self {
            config,
            index,
            watcher_shutdown,
        }
    }

    /// 从已有 Config 创建上下文（供 Tauri 内嵌使用）。
    pub fn from_config(config: Config) -> Self {
        let vault_root = config.vault_path.clone();
        let index = Arc::new(RwLock::new(McpIndex::build(&vault_root, &config.skip_dirs)));
        let watcher_shutdown = if vault_root.exists() {
            let tx = start_watcher(vault_root, index.clone());
            Some(tx)
        } else {
            None
        };
        Self {
            config,
            index,
            watcher_shutdown,
        }
    }

    pub fn vault_path(&self) -> &Path {
        &self.config.vault_path
    }
}

// ---------------------------------------------------------------------------
// 工具执行
// ---------------------------------------------------------------------------

/// 执行工具调用，返回结果文本。
pub fn execute_tool(ctx: &McpContext, name: &str, args: &serde_json::Value) -> Result<String, String> {
    match name {
        "search_vault" => cmd_search_vault(ctx, args),
        "read_note" => cmd_read_note(ctx, args),
        "vault_structure" => cmd_vault_structure(ctx),
        "vault_tags" => cmd_vault_tags(ctx),
        "wikilinks" => cmd_wikilinks(ctx, args),
        "list_projects" => cmd_list_projects(ctx),
        "list_mocs" => cmd_list_mocs(ctx),
        "search_metadata" => cmd_search_metadata(ctx, args),
        "scan_workspace" => cmd_scan_workspace(ctx),
        "list_candidates" => cmd_list_candidates(ctx, args),
        "get_status" => cmd_get_status(ctx),
        "set_config" => cmd_set_config(ctx, args),
        _ => Err(format!("未知工具：{name}")),
    }
}

// -- search_vault -----------------------------------------------------------
// 走 content_cache + meta_cache，避免全量磁盘遍历

/// 计算单篇笔记的匹配分数与命中类型（文件名 > 标题 > 标签 > 内容）。
fn score_note(
    fname: &str,
    title: &str,
    tags: &[String],
    preview: &str,
    query_lower: &str,
) -> Option<(i32, String)> {
    let mut score = 0i32;
    let mut matched = String::new();

    if fname.to_lowercase().contains(query_lower) {
        score += 100;
        matched = "filename".to_string();
    }
    if title.to_lowercase().contains(query_lower) {
        score += 80;
        if matched.is_empty() {
            matched = "title".to_string();
        }
    }
    if tags.iter().any(|t| t.to_lowercase().contains(query_lower)) {
        score += 60;
        if matched.is_empty() {
            matched = "tag".to_string();
        }
    }
    let content_hits = preview.to_lowercase().matches(query_lower).count();
    if content_hits > 0 {
        // 内容命中按出现次数计分，上限 50（约 5 次）
        score += (content_hits.min(5) as i32) * 10;
        if matched.is_empty() {
            matched = "content".to_string();
        }
    }

    if score == 0 {
        None
    } else {
        Some((score, matched))
    }
}

fn cmd_search_vault(ctx: &McpContext, args: &serde_json::Value) -> Result<String, String> {
    let query = args
        .get("query")
        .and_then(|v| v.as_str())
        .ok_or("缺少 query 参数")?;
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(10) as usize;
    let scope = args
        .get("scope")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());

    let query_lower = query.to_lowercase();
    let idx = ctx.index.read().map_err(|e| e.to_string())?;

    // 收集全部命中并计分（不做中途截断，排序后再取 limit）
    let mut scored: Vec<(i32, serde_json::Value)> = Vec::new();
    for (path, preview) in &idx.content_cache {
        let rel = path
            .strip_prefix(&idx.vault_root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        if let Some(sub) = scope {
            if !rel.starts_with(sub) {
                continue;
            }
        }

        let fname = path
            .file_name()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        let Some(meta) = idx.meta_cache.get(path) else {
            continue;
        };
        let Some((score, matched)) =
            score_note(&fname, &meta.title, &meta.tags, preview, &query_lower)
        else {
            continue;
        };

        scored.push((
            score,
            serde_json::json!({
                "path": rel,
                "title": meta.title,
                "matched": matched,
                "score": score
            }),
        ));
    }

    // 相关度降序；同分按路径字典序，保证结果稳定可复现
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0).then_with(|| {
            a.1["path"]
                .as_str()
                .unwrap_or_default()
                .cmp(b.1["path"].as_str().unwrap_or_default())
        })
    });
    let total = scored.len();
    let results: Vec<serde_json::Value> = scored
        .into_iter()
        .take(limit)
        .map(|(_, v)| v)
        .collect();

    drop(idx); // 显式释放读锁
    let output = serde_json::json!({
        "query": query,
        "total": total,
        "results": results
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

// -- read_note --------------------------------------------------------------
// 单文件操作，仍直接读磁盘（走 meta_cache 获取标题/标签）

fn cmd_read_note(ctx: &McpContext, args: &serde_json::Value) -> Result<String, String> {
    let rel_path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("缺少 path 参数")?;

    let full_path = ctx.vault_path().join(rel_path);
    if !full_path.exists() {
        return Err(format!("笔记不存在：{rel_path}"));
    }

    let content = std::fs::read_to_string(&full_path).map_err(|e| e.to_string())?;
    let fm = vault::parse_frontmatter(&content);
    let body = strip_frontmatter(&content);

    // 从索引获取标题和标签（避免重复解析）
    let (title, tags) = {
        let idx = ctx.index.read().map_err(|e| e.to_string())?;
        match idx.meta_cache.get(&full_path) {
            Some(meta) => (meta.title.clone(), meta.tags.clone()),
            None => {
                let stem = full_path
                    .file_stem()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default();
                (vault::note_title(&content, &stem), vault::note_tags(&content))
            }
        }
    };

    let output = serde_json::json!({
        "path": rel_path,
        "title": title,
        "tags": tags,
        "frontmatter": fm,
        "body": body
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

fn strip_frontmatter(content: &str) -> &str {
    if content.starts_with("---") {
        let parts: Vec<&str> = content.splitn(3, "---").collect();
        if parts.len() >= 3 {
            return parts[2].trim();
        }
    }
    content.trim()
}

// -- vault_structure --------------------------------------------------------
// 走 tree_cache，懒构建 + 监听器失效

fn cmd_vault_structure(ctx: &McpContext) -> Result<String, String> {
    let root = ctx.vault_path();
    if !root.exists() {
        return Err(format!("vault 路径不存在：{}", root.display()));
    }

    let mut idx = ctx.index.write().map_err(|e| e.to_string())?;
    let tree = idx.get_or_build_tree();
    serde_json::to_string_pretty(&tree).map_err(|e| e.to_string())
}

// -- vault_tags -------------------------------------------------------------
// 走 tag_index，全内存操作

fn cmd_vault_tags(ctx: &McpContext) -> Result<String, String> {
    let idx = ctx.index.read().map_err(|e| e.to_string())?;

    if idx.meta_cache.is_empty() {
        return Err("vault 为空或未找到笔记".into());
    }

    let mut tag_notes: Vec<serde_json::Value> = idx
        .tag_index
        .iter()
        .map(|(tag, paths)| {
            let notes: Vec<String> = paths
                .iter()
                .map(|p| {
                    p.strip_prefix(&idx.vault_root)
                        .unwrap_or(p)
                        .to_string_lossy()
                        .to_string()
                })
                .collect();
            serde_json::json!({
                "tag": tag,
                "count": notes.len(),
                "notes": notes
            })
        })
        .collect();

    tag_notes.sort_by(|a, b| {
        let ca = a["count"].as_u64().unwrap_or(0);
        let cb = b["count"].as_u64().unwrap_or(0);
        cb.cmp(&ca)
    });

    // 尝试读取 _tags/tag-index.md 的摘要
    let tag_index_path = idx.vault_root.join("_tags").join("tag-index.md");
    let tag_index_content = if tag_index_path.exists() {
        std::fs::read_to_string(&tag_index_path).ok()
    } else {
        None
    };

    let output = serde_json::json!({
        "tags": tag_notes,
        "total_tags": tag_notes.len(),
        "tag_index_exists": tag_index_path.exists(),
        "tag_index_path": if tag_index_path.exists() {
            tag_index_path.to_string_lossy().to_string()
        } else {
            String::new()
        },
        "tag_index_excerpt": tag_index_content
            .as_deref()
            .unwrap_or("")
            .chars()
            .take(500)
            .collect::<String>()
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

// -- wikilinks --------------------------------------------------------------
// 出链走 meta_cache，反向链接走 backlink_index，孤立走全量图

fn cmd_wikilinks(ctx: &McpContext, args: &serde_json::Value) -> Result<String, String> {
    let rel_path = args
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or("缺少 path 参数")?;
    let dir = args
        .get("dir")
        .and_then(|v| v.as_str())
        .unwrap_or("outgoing");

    let full_path = ctx.vault_path().join(rel_path);
    if !full_path.exists() {
        return Err(format!("笔记不存在：{rel_path}"));
    }

    let stem = full_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();

    match dir {
        "outgoing" => {
            let idx = ctx.index.read().map_err(|e| e.to_string())?;
            let links = idx
                .meta_cache
                .get(&full_path)
                .map(|m| m.outlinks.clone())
                .unwrap_or_default();
            drop(idx);
            let output = serde_json::json!({
                "note": rel_path,
                "direction": "outgoing",
                "links": links,
                "total": links.len()
            });
            serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
        }
        "backlinks" => {
            let idx = ctx.index.read().map_err(|e| e.to_string())?;
            let backlinks: Vec<String> = idx
                .backlink_index
                .get(&stem)
                .map(|sources| {
                    sources
                        .iter()
                        .map(|p| {
                            p.strip_prefix(&idx.vault_root)
                                .unwrap_or(p)
                                .to_string_lossy()
                                .to_string()
                        })
                        .collect()
                })
                .unwrap_or_default();
            drop(idx);
            let output = serde_json::json!({
                "note": rel_path,
                "direction": "backlinks",
                "backlinks": backlinks,
                "total": backlinks.len()
            });
            serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
        }
        "orphans" => {
            // 孤立笔记 = 无出链 且 无人引用
            let idx = ctx.index.read().map_err(|e| e.to_string())?;
            let mut orphans: Vec<String> = Vec::new();
            for (path, meta) in &idx.meta_cache {
                let note_stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                if meta.outlinks.is_empty()
                    && !idx.backlink_index.contains_key(&note_stem)
                {
                    let rel = path
                        .strip_prefix(&idx.vault_root)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .to_string();
                    orphans.push(rel);
                }
            }
            drop(idx);
            orphans.sort();
            let output = serde_json::json!({
                "direction": "orphans",
                "orphans": orphans,
                "total": orphans.len()
            });
            serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
        }
        _ => Err(format!(
            "不支持的链接方向：{dir}（可选：backlinks / outgoing / orphans）"
        )),
    }
}

// -- list_projects ----------------------------------------------------------
// 读 .manifest.json，不变

fn cmd_list_projects(ctx: &McpContext) -> Result<String, String> {
    let manifest_path = ctx.vault_path().join(".manifest.json");
    if !manifest_path.exists() {
        return Err(format!(
            ".manifest.json 不存在于 vault：{}",
            manifest_path.display()
        ));
    }

    let content = std::fs::read_to_string(&manifest_path).map_err(|e| e.to_string())?;
    let parsed: serde_json::Value =
        serde_json::from_str(&content).map_err(|e| format!("解析 .manifest.json 失败：{e}"))?;

    let projects = match &parsed {
        serde_json::Value::Array(arr) => arr.clone(),
        serde_json::Value::Object(_) => parsed
            .get("projects")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_else(|| vec![parsed.clone()]),
        _ => return Err(".manifest.json 格式异常：既不是数组也不是对象".into()),
    };

    let output = serde_json::json!({
        "source": manifest_path.to_string_lossy(),
        "total_projects": projects.len(),
        "projects": projects
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

// -- list_mocs --------------------------------------------------------------
// 走 all_paths 过滤 mocs/ 目录，全内存操作

fn cmd_list_mocs(ctx: &McpContext) -> Result<String, String> {
    let idx = ctx.index.read().map_err(|e| e.to_string())?;
    let mocs_prefix = "mocs";
    let mut mocs: Vec<serde_json::Value> = Vec::new();

    for path in &idx.all_paths {
        let rel = path
            .strip_prefix(&idx.vault_root)
            .unwrap_or(path)
            .to_string_lossy();
        if !rel.starts_with(mocs_prefix) {
            continue;
        }
        if let Some(meta) = idx.meta_cache.get(path) {
            mocs.push(serde_json::json!({
                "path": rel,
                "title": meta.title,
                "tags": meta.tags,
                "outlinks": meta.outlinks
            }));
        }
    }
    drop(idx);

    mocs.sort_by(|a, b| {
        a["title"]
            .as_str()
            .unwrap_or("")
            .cmp(b["title"].as_str().unwrap_or(""))
    });

    let output = serde_json::json!({
        "total_mocs": mocs.len(),
        "mocs": mocs
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

// -- search_metadata --------------------------------------------------------
// 走 meta_cache，全内存操作

fn cmd_search_metadata(ctx: &McpContext, args: &serde_json::Value) -> Result<String, String> {
    let key = args
        .get("key")
        .and_then(|v| v.as_str())
        .ok_or("缺少 key 参数")?;
    let value = args
        .get("value")
        .and_then(|v| v.as_str())
        .ok_or("缺少 value 参数")?;

    let value_lower = value.to_lowercase();
    let idx = ctx.index.read().map_err(|e| e.to_string())?;
    let mut results: Vec<serde_json::Value> = Vec::new();

    // 直接从 meta_cache 遍历，但需要 frontmatter 原始数据——从磁盘读
    for path in &idx.all_paths {
        let content = std::fs::read_to_string(path).unwrap_or_default();
        let fm = vault::parse_frontmatter(&content);

        let matched = match fm.get(key) {
            Some(serde_yaml::Value::String(s)) => s.to_lowercase().contains(&value_lower),
            Some(serde_yaml::Value::Sequence(arr)) => arr.iter().any(|v| {
                v.as_str()
                    .map(|s| s.to_lowercase().contains(&value_lower))
                    .unwrap_or(false)
            }),
            Some(serde_yaml::Value::Number(n)) => n.to_string().contains(value),
            Some(serde_yaml::Value::Bool(b)) => (*b).to_string() == value_lower,
            _ => false,
        };

        if matched {
            let rel = path
                .strip_prefix(&idx.vault_root)
                .unwrap_or(path)
                .to_string_lossy()
                .to_string();
            if let Some(meta) = idx.meta_cache.get(path) {
                results.push(serde_json::json!({
                    "path": rel,
                    "title": meta.title,
                    "tags": meta.tags,
                    "frontmatter": fm
                }));
            }
        }
    }

    drop(idx);
    let output = serde_json::json!({
        "filter": {"key": key, "value": value},
        "total": results.len(),
        "results": results
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

// -- scan_workspace (控制面) --------------------------------------------------
// 使用 index 中的路径列表代替 walk_markdown 调用

fn cmd_scan_workspace(ctx: &McpContext) -> Result<String, String> {
    let workspaces = &ctx.config.workspaces;
    if workspaces.is_empty() {
        return Err("未配置工作空间".into());
    }

    let candidates = dao_distill_core::scanner::scan(workspaces, &ctx.config.skip_dirs)
        .map_err(|e| format!("扫描失败：{e}"))?;

    let manifest_path = ctx
        .config
        .manifest_path
        .clone()
        .unwrap_or_else(|| PathBuf::from(".dao-distill-manifest.json"));
    let prev = dao_distill_core::scanner::Manifest::load(&manifest_path);
    let diff = prev.diff(&candidates);

    let mut m = dao_distill_core::scanner::Manifest::default();
    for c in &candidates {
        m.entries
            .insert(c.path.to_string_lossy().to_string(), c.hash.clone());
    }
    m.save(&manifest_path)
        .map_err(|e| format!("写 manifest 失败：{e}"))?;

    let output = serde_json::json!({
        "total_candidates": candidates.len(),
        "added": diff.added.len(),
        "changed": diff.changed.len(),
        "removed": diff.removed.len(),
        "manifest_path": manifest_path.to_string_lossy(),
        "added_samples": diff.added.iter().take(10).map(|c| serde_json::json!({
            "path": c.path.to_string_lossy(),
            "title": c.title,
            "tags": c.tags
        })).collect::<Vec<_>>()
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

// -- list_candidates (控制面) -------------------------------------------------

fn cmd_list_candidates(ctx: &McpContext, args: &serde_json::Value) -> Result<String, String> {
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(50) as usize;
    let offset = args
        .get("offset")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;

    let workspaces = &ctx.config.workspaces;
    if workspaces.is_empty() {
        return Err("未配置工作空间".into());
    }

    let candidates = dao_distill_core::scanner::scan(workspaces, &ctx.config.skip_dirs)
        .map_err(|e| format!("扫描失败：{e}"))?;

    let total = candidates.len();
    let slice: Vec<serde_json::Value> = candidates
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|c| {
            serde_json::json!({
                "path": c.path.to_string_lossy(),
                "title": c.title,
                "tags": c.tags,
                "size_bytes": c.size_bytes,
                "modified": c.modified
            })
        })
        .collect();

    let output = serde_json::json!({
        "total": total,
        "returned": slice.len(),
        "offset": offset,
        "candidates": slice
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

// -- get_status (控制面) ------------------------------------------------------
// vault_note_count 走 index 而非重复 walk_markdown

fn cmd_get_status(ctx: &McpContext) -> Result<String, String> {
    let manifest_path = ctx
        .config
        .manifest_path
        .clone()
        .unwrap_or_else(|| PathBuf::from(".dao-distill-manifest.json"));
    let manifest_exists = manifest_path.exists();
    let candidate_count = if manifest_exists {
        let m = dao_distill_core::scanner::Manifest::load(&manifest_path);
        m.entries.len()
    } else {
        0
    };

    let vault_note_count = {
        let idx = ctx.index.read().map_err(|e| e.to_string())?;
        idx.all_paths.len()
    };

    let output = serde_json::json!({
        "vault_path": ctx.config.vault_path.to_string_lossy(),
        "vault_exists": ctx.vault_path().exists(),
        "vault_note_count": vault_note_count,
        "workspaces": ctx.config.workspaces.iter().map(|w| w.to_string_lossy().to_string()).collect::<Vec<_>>(),
        "min_score": ctx.config.min_score,
        "scan_enabled": ctx.config.scan_enabled,
        "scan_interval_min": ctx.config.scan_interval_min,
        "manifest_exists": manifest_exists,
        "candidate_count": candidate_count,
        "config_paths": vec![
            "config/dao-distill.yaml",
            "~/.dao-distill/config.yaml",
        ]
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

// -- set_config (控制面) ------------------------------------------------------

fn cmd_set_config(ctx: &McpContext, args: &serde_json::Value) -> Result<String, String> {
    let mut new_config = ctx.config.clone();

    if let Some(vp) = args.get("vault_path").and_then(|v| v.as_str()) {
        new_config.vault_path = PathBuf::from(vp);
    }
    if let Some(ws) = args.get("workspaces").and_then(|v| v.as_array()) {
        new_config.workspaces = ws
            .iter()
            .filter_map(|v| v.as_str().map(PathBuf::from))
            .collect();
    }
    if let Some(ms) = args.get("min_score").and_then(|v| v.as_f64()) {
        new_config.min_score = ms;
    }
    if let Some(en) = args.get("scan_enabled").and_then(|v| v.as_bool()) {
        new_config.scan_enabled = en;
    }
    if let Some(si) = args.get("scan_interval_min").and_then(|v| v.as_u64()) {
        new_config.scan_interval_min = si;
    }

    new_config
        .save(None)
        .map_err(|e| format!("保存配置失败：{e}"))?;

    let output = serde_json::json!({
        "status": "ok",
        "saved_to": "~/.dao-distill/config.yaml",
        "config": {
            "vault_path": new_config.vault_path.to_string_lossy(),
            "workspaces": new_config.workspaces.iter().map(|w| w.to_string_lossy().to_string()).collect::<Vec<_>>(),
            "min_score": new_config.min_score,
            "scan_enabled": new_config.scan_enabled,
            "scan_interval_min": new_config.scan_interval_min,
        }
    });
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}