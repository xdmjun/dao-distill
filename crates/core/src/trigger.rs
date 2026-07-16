//! 唤醒桥（阳·动）：daemon 将就绪的蒸馏批次落地为 `trigger.json`，
//! 供 WorkBuddy 定时自动化（消费者）轮询消费。
//!
//! 本模块只负责「写信号」，不蒸馏、不评分——那是 WorkBuddy 调
//! chat-distiller / obsidian-wiki skill 的活。
//!
//! 协调机制（文件锁）：
//! - daemon 写 `trigger.json`（status: pending）前，先查 `trigger.json.taken`；
//!   若存在说明大脑正忙 / 上次未完成，跳过本轮，避免覆盖未处理的批次。
//! - 消费者读到 pending 后 rename 为 `.taken` 加独占锁，处理完删除。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::error::Result;
use crate::scanner::{self, Candidate, Manifest};

pub const TRIGGER_FILE: &str = "trigger.json";
pub const TAKEN_FILE: &str = "trigger.json.taken";

/// `trigger.json` 中的单个待蒸馏候选（仅元数据，评分在消费阶段完成）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerCandidate {
    pub path: String,
    pub title: String,
    pub tags: Vec<String>,
    pub size_bytes: u64,
    pub modified: i64,
    /// 变更类型：`added` / `changed`。
    pub change: String,
}

/// daemon 产出的待处理批次信号。
#[derive(Debug, Serialize, Deserialize)]
pub struct TriggerFile {
    pub version: u8,
    /// 批次唯一 ID（毫秒时间戳），便于消费端去重 / 日志追踪。
    pub batch_id: String,
    /// 生成时间（RFC3339，含时区）。
    pub generated_at: String,
    pub daemon_pid: u32,
    /// 随批次携带的关键配置，避免消费者再回查。
    pub config: serde_json::Value,
    /// 状态：`pending`（待消费）。
    pub status: String,
    pub candidates: Vec<TriggerCandidate>,
}

/// `~/.dao-distill` 配置目录（`config.yaml` 的父目录）。
fn config_dir() -> Option<PathBuf> {
    crate::config::home_config_path().and_then(|p| p.parent().map(|pp| pp.to_path_buf()))
}

fn trigger_path() -> PathBuf {
    config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(TRIGGER_FILE)
}

fn taken_path() -> PathBuf {
    config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(TAKEN_FILE)
}

/// 计算 manifest 路径：优先用 `config.manifest_path`，否则 `~/.dao-distill/manifest.json`。
fn manifest_path(config: &Config) -> PathBuf {
    if let Some(p) = &config.manifest_path {
        return p.clone();
    }
    config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("manifest.json")
}

fn to_trigger_candidate(c: &Candidate, change: &str) -> TriggerCandidate {
    TriggerCandidate {
        path: c.path.to_string_lossy().to_string(),
        title: c.title.clone(),
        tags: c.tags.clone(),
        size_bytes: c.size_bytes,
        modified: c.modified,
        change: change.to_string(),
    }
}

/// 扫描结果摘要，供宿主更新 UI 状态。
#[derive(Debug, Default)]
pub struct EmitOutcome {
    /// 是否写出了新批次 `trigger.json`。
    pub wrote: bool,
    /// 当前工作空间候选总数。
    pub total_candidates: usize,
    /// 本批次新增数。
    pub added: usize,
    /// 本批次变更数。
    pub changed: usize,
}

/// 扫描工作空间，与上次 manifest 增量 diff；若有变更，写出 `trigger.json`。
///
/// 返回 `EmitOutcome`：`wrote=true` 表示已写出新批次；`wrote=false` 表示
/// 无变更或大脑正忙（跳过）。`total_candidates` 始终为当前候选总数。
pub fn maybe_emit_trigger(config: &Config) -> Result<EmitOutcome> {
    // 1. 大脑正忙（上轮未消费完）则跳过，避免覆盖待处理批次
    if taken_path().exists() {
        eprintln!("[dao-distill] 消费者正忙（.taken 存在），跳过本轮触发");
        return Ok(EmitOutcome::default());
    }

    // 2. 扫描 + 增量 diff
    let candidates = scanner::scan(&config.workspaces, &config.skip_dirs)?;
    let mpath = manifest_path(config);
    let prev = Manifest::load(&mpath);
    let diff = prev.diff(&candidates);
    if diff.is_empty() {
        return Ok(EmitOutcome {
            wrote: false,
            total_candidates: candidates.len(),
            ..Default::default()
        });
    }

    // 3. 更新 manifest（记录本轮全量 hash 快照）
    let mut m = Manifest::default();
    for c in &candidates {
        m.entries
            .insert(scanner::normalize_path_key(&c.path.to_string_lossy()), c.hash.clone());
    }
    m.save(&mpath)?;

    // 4. 收集增量候选（区分 added / changed）
    let mut trig_cands: Vec<TriggerCandidate> = Vec::new();
    trig_cands.extend(diff.added.iter().map(|c| to_trigger_candidate(c, "added")));
    trig_cands.extend(diff.changed.iter().map(|c| to_trigger_candidate(c, "changed")));
    let total = trig_cands.len();

    // 5. 组装并写 trigger.json
    let trigger = TriggerFile {
        version: 1,
        batch_id: chrono::Utc::now().timestamp_millis().to_string(),
        generated_at: chrono::Utc::now().to_rfc3339(),
        daemon_pid: std::process::id(),
        config: serde_json::json!({
            "vault_path": config.vault_path.to_string_lossy(),
            "min_score": config.min_score,
            "manifest_path": mpath.to_string_lossy(),
        }),
        status: "pending".to_string(),
        candidates: trig_cands,
    };

    let path = trigger_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(&trigger)?)?;
    eprintln!(
        "[dao-distill] 已写出蒸馏批次 trigger.json：{} 篇（added {} / changed {}）",
        total,
        diff.added.len(),
        diff.changed.len()
    );
    Ok(EmitOutcome {
        wrote: true,
        total_candidates: candidates.len(),
        added: diff.added.len(),
        changed: diff.changed.len(),
    })
}
