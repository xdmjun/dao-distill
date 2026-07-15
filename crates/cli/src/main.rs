//! dao-distill CLI — 基础版本验证入口。
//!
//! 行为：加载共享配置 → 扫描工作空间 → 输出候选统计与增量 diff → 写 manifest。
//! 仅用于本地验证 `dao-distill-core`（配置/扫描/调度）可用；
//! 真正蒸馏/摄取由 WorkBuddy（chat-distiller + obsidian-wiki skill）驱动。

use std::path::PathBuf;

use dao_distill_core::config::Config;
use dao_distill_core::scanner;

fn main() -> anyhow::Result<()> {
    let cfg = Config::load(None)?;
    println!("◆ dao-distill 扫描（基础版本）");
    println!("  vault    : {}", cfg.vault_path.display());
    println!("  工作空间 : {:?}", cfg.workspaces);
    println!("  摄入阈值 : {} (分档: ≥6 high / ≥3.5 medium / ≥2 low)", cfg.min_score);
    println!("  定期扫描 : {}", if cfg.scan_enabled { "启用" } else { "停用" });

    let candidates = scanner::scan(&cfg.workspaces, &cfg.skip_dirs)?;
    println!("\n发现 {} 个 Markdown 候选：", candidates.len());
    for c in candidates.iter().take(12) {
        let ws = c
            .workspace
            .as_ref()
            .map(|w| w.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())
            .unwrap_or_else(|| "-".into());
        println!(
            "  [{}] {}  ({}KB, {} 标签)",
            ws,
            c.title,
            c.size_bytes / 1024,
            c.tags.len()
        );
    }
    if candidates.len() > 12 {
        println!("  … 其余 {} 个省略", candidates.len() - 12);
    }

    // 增量 diff
    let manifest_path = cfg
        .manifest_path
        .clone()
        .unwrap_or_else(|| PathBuf::from(".dao-distill-manifest.json"));
    let prev = scanner::Manifest::load(&manifest_path);
    let diff = prev.diff(&candidates);
    println!(
        "\n增量 diff：新增 {} / 变更 {} / 删除 {}",
        diff.added.len(),
        diff.changed.len(),
        diff.removed.len()
    );

    // 写回 manifest（下次运行即增量）
    let mut m = scanner::Manifest::default();
    for c in &candidates {
        m.entries
            .insert(c.path.to_string_lossy().to_string(), c.hash.clone());
    }
    m.save(&manifest_path)?;
    println!("manifest 已写回：{}", manifest_path.display());

    Ok(())
}
