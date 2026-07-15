//! 共享配置：工作空间、阈值、vault 路径、扫描开关与间隔。
//!
//! 这是「主控(WorkBuddy) ↔ 智能体(Tauri)」之间的唯一事实来源：
//! Tauri 太极设置面板写入，WorkBuddy 自动化 / `dao-distill-mcp` 读取。
//! 默认落盘于 `~/.dao-distill/config.yaml`（与 `~/.workbuddy` 同风格），
//! 可通过环境变量 `DAO_DISTILL_CONFIG` 或显式路径覆盖。
//!
//! 阈值语义对接 chat-distiller 6 维评分：
//!   score ≥ 6.0 → high（优先摄入）
//!   score 3.5–5.9 → medium（可摄入，非优先）
//!   score 2.0–3.4 → low（已过滤，不建议摄入）
//!   score < 2.0 → skip（已丢弃）

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;

/// chat-distiller 评分分档阈值常量。
pub const SCORE_HIGH: f64 = 6.0;
pub const SCORE_MEDIUM: f64 = 3.5;
pub const SCORE_LOW: f64 = 2.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Obsidian vault 路径：蒸馏产物写入处，也是 `dao-distill-mcp` 检索目标。
    pub vault_path: PathBuf,
    /// 待扫描的工作空间目录列表（如 `E:/dev/project`）。
    pub workspaces: Vec<PathBuf>,
    /// 摄入阈值：仅 score ≥ min_score 的笔记才进入「待摄取」候选。
    /// 默认 3.5 = medium 及以上（high + medium）。
    pub min_score: f64,
    /// 是否启用定期扫描。
    pub scan_enabled: bool,
    /// 扫描间隔（分钟）。
    pub scan_interval_min: u64,
    /// 增量 manifest 路径；默认 `<config_dir>/manifest.json`。
    pub manifest_path: Option<PathBuf>,
    /// 黑名单子目录名：扫描 / 统计时跳过这些目录下的笔记（如 copilot、_dashboards）。
    /// 默认包含 copilot。
    pub skip_dirs: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            vault_path: PathBuf::from("E:/dev/project/ob-wiki"),
            workspaces: vec![PathBuf::from("E:/dev/project")],
            min_score: SCORE_MEDIUM,
            scan_enabled: false,
            scan_interval_min: 60,
            manifest_path: None,
            skip_dirs: vec!["copilot".to_string()],
        }
    }
}

impl Config {
    /// 按搜索顺序加载配置：
    /// 1. 显式 `path`；2. 环境变量 `DAO_DISTILL_CONFIG`；
    /// 3. 当前目录 `config/dao-distill.yaml`；4. 家目录 `~/.dao-distill/config.yaml`。
    /// 若无任何文件，返回内置默认（不落盘）。
    pub fn load(path: Option<&Path>) -> Result<Config> {
        let candidates: Vec<PathBuf> = path
            .map(|p| vec![p.to_path_buf()])
            .unwrap_or_else(|| {
                let mut v = Vec::new();
                if let Ok(envp) = std::env::var("DAO_DISTILL_CONFIG") {
                    v.push(PathBuf::from(envp));
                }
                v.push(PathBuf::from("config/dao-distill.yaml"));
                if let Some(home) = home_config_path() {
                    v.push(home);
                }
                v
            });

        for p in &candidates {
            if p.exists() {
                let text = std::fs::read_to_string(p)?;
                let cfg: Config = serde_yaml::from_str(&text).unwrap_or_default();
                return Ok(cfg);
            }
        }
        Ok(Config::default())
    }

    /// 落盘到指定路径；未指定则写到家目录 `~/.dao-distill/config.yaml`。
    pub fn save(&self, path: Option<&Path>) -> Result<PathBuf> {
        let target = match path {
            Some(p) => p.to_path_buf(),
            None => home_config_path()
                .ok_or_else(|| anyhow::anyhow!("无法确定配置目录，请显式指定路径"))?,
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_yaml::to_string(self)?;
        std::fs::write(&target, text)?;
        Ok(target)
    }

    /// 将评分映射为 chat-distiller 分档，用于 UI / 日志展示。
    pub fn category_for(&self, score: f64) -> &'static str {
        if score >= SCORE_HIGH {
            "high"
        } else if score >= SCORE_MEDIUM {
            "medium"
        } else if score >= SCORE_LOW {
            "low"
        } else {
            "skip"
        }
    }

    /// 该评分是否达到摄入阈值。
    pub fn should_ingest(&self, score: f64) -> bool {
        score >= self.min_score
    }
}

/// 家目录下的默认配置路径 `~/.dao-distill/config.yaml`。
pub fn home_config_path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var("USERPROFILE").ok()
    } else {
        std::env::var("HOME").ok()
    };
    base.map(|h| Path::new(&h).join(".dao-distill").join("config.yaml"))
}
