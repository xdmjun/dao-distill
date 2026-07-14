//! 统一错误类型。本库所有 fallible 函数返回 `Result<T, Error>`。

use anyhow::Error as AnyhowError;

/// 核心库错误类型别名。
pub type Error = AnyhowError;

/// 核心库结果别名。
pub type Result<T = (), E = AnyhowError> = core::result::Result<T, E>;
