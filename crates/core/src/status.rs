//! 管线状态：供 UI 状态条 / `get_status` 命令 / MCP 回写展示。
//!
//! 基础版本仅记录上次扫描时间与候选计数；为后续 MCP 实时回写
//! （WorkBuddy 反向驱动时把摄取结果写回）预留 `last_ingest` 字段。

use serde::{Deserialize, Serialize};

/// 管线运行快照。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PipelineStatus {
    /// 上次扫描时间（UTC）。
    pub last_scan_at: Option<chrono::DateTime<chrono::Utc>>,
    /// 最近一次扫描发现的候选数。
    pub candidate_count: usize,
    /// 最近扫描增量变化数（新增+变更+删除）。
    pub last_delta: usize,
    /// 上次摄取完成时间（由 WorkBuddy/ob-wiki 回写，基础版本为空）。
    pub last_ingest_at: Option<chrono::DateTime<chrono::Utc>>,
    /// 最近一次摄取的笔记数（回写）。
    pub ingested_count: usize,
    /// 人类可读的运行状态词（如「自运转」「待命」）。
    pub state_word: String,
}

impl PipelineStatus {
    pub fn new() -> Self {
        Self {
            state_word: "待命".to_string(),
            ..Default::default()
        }
    }
}
