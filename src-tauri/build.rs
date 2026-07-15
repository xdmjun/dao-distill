//! dao-distill Tauri 构建脚本。
//!
//! 职责：
//! - 把 `agent-skills/`（唯一真相源）同步进 `src-tauri/resources/skills/`，
//!   使 `pnpm tauri build` 时技能随安装包分发（用户安装后经托盘「技能初始化」落地到磁盘）。
//! - 调用 `tauri_build::build()` 生成上下文。

use std::fs;
use std::path::Path;

/// 把 `../agent-skills` 递归复制到 `resources/skills`（覆盖同名文件，保留其它内容）。
fn sync_skills_resource() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = manifest.join("../agent-skills");
    let dst = manifest.join("resources/skills");

    // 始终确保目标目录存在：即使源缺失也建空目录，
    // 避免 tauri-build 因 `bundle.resources` 指向的路径不存在而报错。
    let _ = fs::create_dir_all(&dst);

    if !src.exists() {
        eprintln!("cargo:warning=agent-skills 不存在，跳过技能资源同步（分发版将不含技能）");
        return;
    }

    fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let path = entry.path();
            let target = dst.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                copy_recursive(&path, &target)?;
            } else {
                fs::copy(&path, &target)?;
            }
        }
        Ok(())
    }

    match copy_recursive(&src, &dst) {
        Ok(()) => {
            println!("cargo:rerun-if-changed=../agent-skills");
            eprintln!("cargo:warning=技能资源已同步：{}", dst.display());
        }
        Err(e) => eprintln!("cargo:warning=同步技能资源失败：{e}"),
    }
}

fn main() {
    sync_skills_resource();
    tauri_build::build();
}
