//! dao-distill-core — 知识蒸馏智能体的共享核心库。
//!
//! 提供：配置、扫描、vault 通用工具、后台调度器、状态模型。
//! Tauri 应用、`dao-distill` CLI、`dao-distill-mcp` 检索服务均依赖本库，
//! 确保「主控(WorkBuddy) ↔ 智能体(Tauri)」共用同一份逻辑与配置事实。

pub mod config;
pub mod error;
pub mod scanner;
pub mod scheduler;
pub mod status;
pub mod trigger;
pub mod vault;

pub use config::Config;
pub use error::{Error, Result};
pub use scanner::{Candidate, Diff, Manifest};
pub use status::PipelineStatus;
