#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
skills-sync.py —— 从 agent-skills/ 单一真相源，部署技能到各 IDE 的技能目录。

dao-distill 把流水线技能集中在 agent-skills/（工具无关的唯一真相源），
各编程 IDE 从各自约定的目录加载技能。本脚本在「初始化 / 更新技能」时，
把 agent-skills/ 下的每个技能原样复制到下列目标目录：

    WorkBuddy  -> .workbuddy/skills/
    Claude Code-> .claude/skills/
    Cursor     -> .cursor/skills/
    Trae       -> .trae/skills/

特性：
    - 幂等：重复运行结果一致。
    - 安全：只覆盖 agent-skills/ 中存在的同名技能，不破坏目标目录的其它内容。
    - 跨平台：Windows 用真实副本（不走符号链接，避免坏链接）。

用法：
    python skills-sync.py            # 部署全部技能到四套 IDE 目录
    python skills-sync.py --check    # 仅校验源与目标是否一致，不写入
"""
import argparse
import filecmp
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SRC = ROOT / "agent-skills"

# IDE 名 -> 技能目录（与各工具官方约定一致）
TARGETS = {
    "workbuddy": ROOT / ".workbuddy" / "skills",
    "claude":    ROOT / ".claude" / "skills",
    "cursor":    ROOT / ".cursor" / "skills",
    "trae":      ROOT / ".trae" / "skills",
}


def _sync_one(skill: Path, dst: Path) -> bool:
    """把单个技能复制/校验到目标目录，返回是否有变更。"""
    tgt = dst / skill.name
    changed = False
    if tgt.exists():
        if not _tree_equal(skill, tgt):
            changed = True
            shutil.rmtree(tgt)
            shutil.copytree(skill, tgt, ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
    else:
        changed = True
        shutil.copytree(skill, tgt, ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
    return changed


def _tree_equal(a: Path, b: Path) -> bool:
    """逐文件比较两目录树（内容 + 相对路径），忽略 __pycache__。"""
    def walk(p: Path):
        for f in p.rglob("*"):
            if "__pycache__" in f.parts or f.name.endswith(".pyc"):
                continue
            if f.is_file():
                yield f.relative_to(p)
    files_a = list(walk(a))
    files_b = list(walk(b))
    if {str(x) for x in files_a} != {str(x) for x in files_b}:
        return False
    for rel in files_a:
        if not filecmp.cmp(a / rel, b / rel, shallow=False):
            return False
    return True


def main() -> int:
    ap = argparse.ArgumentParser(description="把 agent-skills/ 部署到各 IDE 技能目录")
    ap.add_argument("--check", action="store_true", help="仅校验一致性，不写入")
    args = ap.parse_args()

    if not SRC.is_dir():
        print(f"[error] 找不到单一真相源目录: {SRC}", file=sys.stderr)
        return 1

    skills = sorted(p for p in SRC.iterdir() if p.is_dir())
    if not skills:
        print("[warn] agent-skills/ 为空，无技能可部署")
        return 0

    total_changed = 0
    for label, dst in TARGETS.items():
        if args.check:
            dst.mkdir(parents=True, exist_ok=True)
            mism = [s.name for s in skills if not _tree_equal(s, dst / s.name)]
            status = "OK" if not mism else f"MISMATCH: {mism}"
            print(f"[check] {label:9s} {dst.relative_to(ROOT)}  -> {status}")
            total_changed += len(mism)
        else:
            dst.mkdir(parents=True, exist_ok=True)
            n = 0
            for s in skills:
                if _sync_one(s, dst):
                    n += 1
            total_changed += n
            print(f"[deploy] {label:9s} {dst.relative_to(ROOT)}  ({len(skills)} skills, {n} changed)")

    if args.check and total_changed:
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
