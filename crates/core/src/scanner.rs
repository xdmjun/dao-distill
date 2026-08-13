//! 扫描器（阴·收）：扫描配置的工作空间目录，找出待蒸馏的 `.md` 候选。
//!
//! 职责单一：只「找到候选」并做增量去重，**不**做蒸馏/评分/摄取——
//! 那是 WorkBuddy 调 chat-distiller skill 与 obsidian-wiki skill 的活。
//!
//! 增量策略：基于「内容哈希 + mtime」的 manifest，对比上次扫描结果，
//! 返回新增 / 变更 / 删除三类，避免每轮全量重扫与重复候选。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::vault;

/// 将路径字符串归一化为正斜杠，确保跨平台 manifest key 一致。
pub fn normalize_path_key(s: &str) -> String {
    s.replace('\\', "/")
}

/// 单个待蒸馏候选（扫描阶段仅记录元数据，评分在蒸馏阶段完成）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candidate {
    /// 绝对路径。
    pub path: PathBuf,
    /// 所属工作空间根（用于回溯来源）。
    pub workspace: Option<PathBuf>,
    pub size_bytes: u64,
    /// 修改时间（Unix 秒）。
    pub modified: i64,
    /// 内容哈希（blake3/sha256 均可；此处用简单稳定哈希）。
    pub hash: String,
    /// 标题（frontmatter `title` 或文件 stem）。
    pub title: String,
    pub tags: Vec<String>,
}

/// 扫描工作空间，返回当前全部 `.md` 候选。
///
/// `workspaces` 为空时返回空列表。跳过 `.git/.obsidian/.advwiki/node_modules/target`
/// 及下划线开头的文件（见 [`vault::walk_markdown`]）。
/// `extra_skip` 为额外跳过的目录名黑名单（如 `copilot`）。
pub fn scan(workspaces: &[PathBuf], extra_skip: &[String]) -> Result<Vec<Candidate>> {
    let mut out: Vec<Candidate> = Vec::new();
    for ws in workspaces {
        let ws = ws.clone();
        for path in vault::walk_markdown(&ws, extra_skip) {
            match build_candidate(&path, Some(ws.clone())) {
                Ok(c) => out.push(c),
                Err(e) => eprintln!("跳过 {path:?}: {e}"),
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn build_candidate(path: &Path, workspace: Option<PathBuf>) -> Result<Candidate> {
    let meta = std::fs::metadata(path)?;
    let modified = meta
        .modified()
        .map(|st| {
            use std::time::UNIX_EPOCH;
            st.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
        })
        .unwrap_or(0);
    let content = std::fs::read_to_string(path)?;
    let hash = simple_hash(&content);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(Candidate {
        path: path.to_path_buf(),
        workspace,
        size_bytes: meta.len(),
        modified,
        hash,
        title: vault::note_title(&content, &stem),
        tags: vault::note_tags(&content),
    })
}

/// 稳定但廉价的字符串哈希（FNV-1a 64）。仅用于增量比对，非安全用途。
fn simple_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// 增量 manifest：上轮扫描结果快照，用于 diff。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    /// 候选路径 → 哈希。
    pub entries: HashMap<String, String>,
}

impl Manifest {
    pub fn load(path: &Path) -> Manifest {
        if path.exists() {
            std::fs::read_to_string(path)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default()
        } else {
            Manifest::default()
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    /// 与当前候选比对，返回增量结果。
    ///
    /// - `added`：新出现（路径不在旧 manifest）
    /// - `changed`：路径在但哈希变化
    /// - `removed`：旧有但本轮消失
    /// `unchanged` 不返回（调用方可据全量自行判断）。
    pub fn diff(&self, current: &[Candidate]) -> Diff {
        let mut added = Vec::new();
        let mut changed = Vec::new();
        let mut current_keys: HashMap<String, &Candidate> = HashMap::new();

        for c in current {
            let key = normalize_path_key(&c.path.to_string_lossy());
            current_keys.insert(key.clone(), c);
            match self.entries.get(&key) {
                None => added.push(c.clone()),
                Some(old_hash) if old_hash != &c.hash => changed.push(c.clone()),
                Some(_) => {}
            }
        }

        let mut removed = Vec::new();
        for (key, _) in &self.entries {
            if !current_keys.contains_key(key) {
                removed.push(key.clone());
            }
        }

        Diff {
            added,
            changed,
            removed,
        }
    }
}

/// 扫描增量结果。
#[derive(Debug, Clone, Default)]
pub struct Diff {
    pub added: Vec<Candidate>,
    pub changed: Vec<Candidate>,
    pub removed: Vec<String>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
    pub fn total_changes(&self) -> usize {
        self.added.len() + self.changed.len() + self.removed.len()
    }
}
