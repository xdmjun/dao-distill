#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
dao-distill 流水线编排器（道循环 · 阴·收）

职责：
  1. 解析配置（config/dao-distill.yaml 或 CLI 参数）得到 workspace 列表 / vault 路径 / 阈值
  2. 对每个 workspace 运行 chat-distiller（vendoring 于 tools/chat-distiller）做去噪 + 6 维评分
     —— 这一步是确定性的，可 headless 运行
  3. 把"语义摄入"这步（wiki-ingest，LLM 驱动的 agent 技能）以 handoff 形式交给 agent
     —— wiki-ingest 没有 headless CLI，必须由 WorkBuddy / Claude Code / Cursor 等编程工具
        读取 .workbuddy/.claude/.cursor/skills/wiki-ingest 后执行

用法：
  python scripts/pipeline.py                         # 用 config/dao-distill.yaml
  python scripts/pipeline.py --source ./raw --vault E:/ob-wiki --min-score 3.5
  python scripts/pipeline.py --source a.md b.md      # 直接喂文件

产物：
  <output>/distilled/notes/*.md   干净、评分过、带 [[双链]] 的笔记（--ob-wiki）
  <output>/manifest.json          增量清单
  <output>/_pipeline-handoff.json 交给 agent 做 wiki-ingest 的清单 + 提示词
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
DISTILL = REPO / "tools" / "chat-distiller" / "scripts" / "distill.py"


def load_config(path: Path) -> dict:
    """读取 dao-distill 配置。优先用 PyYAML；没有则做极简解析。"""
    if not path.exists():
        return {}
    try:
        import yaml  # type: ignore
        return yaml.safe_load(path.read_text(encoding="utf-8")) or {}
    except Exception:
        # 极简回退：只取 vault_path / workspaces / min_score 三个键
        cfg: dict = {}
        text = path.read_text(encoding="utf-8")
        for line in text.splitlines():
            line = line.strip()
            if line.startswith("vault_path:"):
                cfg["vault_path"] = line.split(":", 1)[1].strip().strip('"').strip("'")
            elif line.startswith("min_score:"):
                try:
                    cfg["min_score"] = float(line.split(":", 1)[1].strip())
                except ValueError:
                    pass
            elif line.startswith("workspaces:"):
                cfg["_in_workspaces"] = True
            elif cfg.get("_in_workspaces") and line.startswith("- "):
                cfg.setdefault("workspaces", []).append(
                    line[2:].strip().strip('"').strip("'")
                )
        cfg.pop("_in_workspaces", None)
        return cfg


def resolve_sources(args, cfg) -> list[Path]:
    sources: list[Path] = []
    if args.source:
        for s in args.source:
            sources.append(Path(s))
    elif cfg.get("workspaces"):
        for w in cfg["workspaces"]:
            sources.append(Path(w))
    if not sources:
        sys.exit("❌ 没有可扫描的源：请用 --source 或在配置里设置 workspaces")
    missing = [str(s) for s in sources if not s.exists()]
    if missing:
        sys.exit(f"❌ 源路径不存在：{missing}")
    return sources


def run_distill(source: Path, output: Path, min_score: float) -> None:
    cmd = [
        sys.executable, str(DISTILL),
        "--source", str(source),
        "--output", str(output),
        "--min-score", str(min_score),
        "--ob-wiki",   # 必须：为 wiki-ingest 产出 [[双链]]/概念卡片/MOC
    ]
    print(f"\n🔧 chat-distiller @ {source}")
    subprocess.run(cmd, check=True)


def write_handoff(output: Path, vault: Path | None, sources: list[Path]) -> None:
    notes_dir = output / "distilled" / "notes"
    files = sorted(str(p) for p in notes_dir.rglob("*.md")) if notes_dir.exists() else []
    handoff = {
        "vault_path": str(vault) if vault else None,
        "distilled_dir": str(notes_dir),
        "distilled_files": files,
        "count": len(files),
        "next_step": "wiki-ingest",
        "prompt": (
            f"Ingest these distilled files into the wiki at {vault} using the "
            f"wiki-ingest skill:\n"
            + "\n".join(files)
        ),
    }
    out = output / "_pipeline-handoff.json"
    out.write_text(json.dumps(handoff, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"\n📨 Handoff 写入: {out}")
    print(f"   待摄入文件数: {len(files)}")
    if vault:
        print(f"   目标 vault: {vault}")
        print("\n— 下一步（由 agent 执行 wiki-ingest）—")
        print(handoff["prompt"])


def main() -> None:
    ap = argparse.ArgumentParser(description="dao-distill 流水线编排器")
    ap.add_argument("--config", default=str(REPO / "config" / "dao-distill.yaml"))
    ap.add_argument("--source", nargs="*", help="要扫描的目录/文件（覆盖配置里的 workspaces）")
    ap.add_argument("--vault", help="ob-wiki vault 路径（覆盖配置 vault_path）")
    ap.add_argument("--output", default=str(REPO / "_distilled"), help="蒸馏暂存目录（默认 <repo>/_distilled）")
    ap.add_argument("--min-score", type=float, default=2.0, help="最低评分阈值（默认 2.0）")
    args = ap.parse_args()

    cfg = load_config(Path(args.config))
    vault = Path(args.vault) if args.vault else (
        Path(cfg["vault_path"]) if cfg.get("vault_path") else None
    )
    min_score = args.min_score if args.min_score != 2.0 else cfg.get("min_score", 2.0)
    sources = resolve_sources(args, cfg)
    output = Path(args.output)

    print(f"📋 vault   : {vault}")
    print(f"📋 源      : {[str(s) for s in sources]}")
    print(f"📋 暂存    : {output}")
    print(f"📋 阈值    : {min_score}")

    for src in sources:
        run_distill(src, output, float(min_score))

    write_handoff(output, vault, sources)
    print("\n✅ 阴·收（扫描+蒸馏）完成；阳·放前的语义摄入请交由 wiki-ingest 技能。")


if __name__ == "__main__":
    main()
