---
name: "chat-distiller"
description: "将 AI 对话导出（.md/.json/.jsonl/.txt）清洗为干净、评分过的 Markdown，作为 wiki-ingest 的前置步骤（阴·收的 Distiller 阶段）。多格式输入、200+ 套话过滤、6 维评分、--ob-wiki 双链模式。本技能为自包含技能，评分引擎随技能一同分发，无需外部安装。"
---

# Chat Distiller（自包含技能 · 道循环·阴·收）

将各种格式的 AI 对话导出清洗为干净、评分过的 Markdown，作为 **wiki-ingest** 的前置步骤，确保低价值知识不会混入 wiki。

> **本技能自包含**：评分引擎 `distiller/` 与 CLI `scripts/distill.py` 与本 SKILL.md 同目录，随技能一起分发到任意 IDE（WorkBuddy / Claude Code / Cursor / Trae）。不依赖 `tools/` 或全局安装的 chat-distiller。

## 依赖（一次性）

```bash
pip install -r requirements.txt   # PyYAML + click + jieba（位于本技能目录内）
```

## 使用方式（在本技能目录下执行）

```bash
# 基础清洗
python scripts/distill.py --source ./raw --output ./vault

# 清洗 + Obsidian 格式（双链 + 概念卡片 + MOC）——接 wiki-ingest 时必开
python scripts/distill.py --source ./raw --output ./vault --ob-wiki

# 仅评分预览（不输出文件）
python scripts/distill.py --source ./raw --dry-run

# 质量控制
python scripts/verify.py --dir ./vault
```

> 若当前工作目录不是本技能目录，先 `cd` 到本技能所在目录（即包含 `SKILL.md` 的这个文件夹），再运行上面的命令——引擎就在此目录内。

## 核心流程

```
原始对话（含大量 AI 套话） → chat-distiller（规则引擎）
  ├─ ① parse_dialogue()     → 多格式解析
  ├─ ② clean_200plus()      → 200+ 正则去套话
  ├─ ③ score_6dim()         → 0-15 评分
  ├─ ④ extract_concepts()   → jieba 概念抽取
  └─ ⑤ manifest_sync()      → 增量追踪

产出 → distilled/notes/*.md（干净、评分过、概念标注）
     → manifest.json（增量清单）
     → --ob-wiki 额外产出: concepts/*.md, moc/*.md, CLAUDE.md
```

## 评分系统（0-15）

| 分级 | 分数 | 处理 |
|------|------|------|
| high | ≥ 6.0 | 干净笔记 → wiki-ingest 候选 |
| medium | 3.5–5.9 | 保留但不优先 |
| low | 2.0–3.4 | 已过滤，不建议摄入 |
| skip | < 2.0 | 直接丢弃 |

## 与 wiki-ingest 的关系

chat-distiller 是 wiki-ingest 的上游。chat-distiller 负责「去噪音 + 打分」，wiki-ingest 负责「提取知识 + 写 wiki 页面」。两者是流水线前后序关系，均由智能体运行时（WorkBuddy / Claude / Cursor / Trae）加载执行。
