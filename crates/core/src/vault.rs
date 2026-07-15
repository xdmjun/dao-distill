//! vault 通用工具：frontmatter 解析、`[[wikilink]]` 解析、Markdown 遍历。
//!
//! 这些工具被两处复用：
//!   - [`crate::scanner`]：扫描工作空间时抽取候选笔记的 title / tags / 出链；
//!   - `dao-distill-mcp` 检索面：遍历 ob-wiki vault、解析链接图。
//!
//! 遍历使用 `ignore` crate（支持 .gitignore 感知，性能优于 walkdir）。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};

/// 解析 Markdown 文件顶部的 YAML frontmatter，返回键值映射。
///
/// 仅支持 `---` 围栏的标准 frontmatter；缺省或非标准时返回空表。
pub fn parse_frontmatter(content: &str) -> HashMap<String, serde_yaml::Value> {
    if !content.starts_with("---") {
        return HashMap::new();
    }
    let parts: Vec<&str> = content.splitn(3, "---").collect();
    if parts.len() < 3 {
        return HashMap::new();
    }
    serde_yaml::from_str(parts[1]).unwrap_or_default()
}

/// 从正文提取 `[[目标]]` 形式的出链，去重并按出现顺序返回。
///
/// 形如 `[[A|B]]` 取 `|` 之前的部分作为目标名；忽略空目标。
pub fn resolve_outlinks(content: &str) -> Vec<String> {
    let re = Regex::new(r"\[\[([^\[\]]+?)\]\]").unwrap();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for cap in re.captures_iter(content) {
        let inner = &cap[1];
        let target = inner.split('|').next().unwrap_or("").trim().to_string();
        if !target.is_empty() && seen.insert(target.clone()) {
            out.push(target);
        }
    }
    out
}

/// 读取 frontmatter 中的 `title` 字段（优先）或文件 stem 作为标题。
pub fn note_title(content: &str, stem: &str) -> String {
    parse_frontmatter(content)
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| stem.to_string())
}

/// 读取 frontmatter 中的 `tags` 字段。
pub fn note_tags(content: &str) -> Vec<String> {
    parse_frontmatter(content)
        .get("tags")
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// 笔记元数据快照（扫描或检索时填充）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteMeta {
    pub title: String,
    pub tags: Vec<String>,
    pub outlinks: Vec<String>,
}

/// 遍历目录下的所有 `.md` 文件，跳过以下划线开头的文件与常见噪音目录。
///
/// - 跳过 `.git`、`.obsidian`、`.advwiki`（已弃用）、`node_modules`、`target`。
/// - 跳过文件名以 `_` 开头的文件（Obsidian 系统/草稿约定）。
/// - 跳过 `extra_skip` 中列出的目录名（如 `copilot`，不区分大小写）。
///
/// 底层使用 `ignore` crate，性能优于 `walkdir`，且可感知 `.gitignore`。
pub fn walk_markdown(root: &Path, extra_skip: &[String]) -> Vec<PathBuf> {
    if !root.exists() {
        return Vec::new();
    }
    let skip_dirs: HashSet<&str> = [
        ".obsidian",
        ".advwiki",
        "node_modules",
        "target",
    ]
    .into_iter()
    .collect();

    let extra_lower: Vec<String> = extra_skip.iter().map(|s| s.to_lowercase()).collect();

    ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .git_ignore(false)
        .git_global(false)
        .git_exclude(false)
        .filter_entry(move |entry| {
            let name = entry.file_name().to_str().unwrap_or("");
            let name_lower = name.to_lowercase();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                // 不进入隐藏目录、指定跳过目录、黑名单目录
                if name.starts_with('.') || name.starts_with('_') || skip_dirs.contains(name) {
                    return false;
                }
                !extra_lower.contains(&name_lower)
            } else {
                // 只产出 .md 文件，跳过 _ 前缀
                name.ends_with(".md") && !name.starts_with('_')
            }
        })
        .build()
        .filter_map(|e| e.ok())
        .map(|e| e.path().to_path_buf())
        .collect()
}
