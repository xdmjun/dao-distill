# WorkBuddy 蒸馏消费者自动化（配置与提示词）

> 本文件独立于 README，专门沉淀「WorkBuddy 侧自动化消费者任务」的**可复制配置与提示词全文**。唤醒桥整体机制在本文第 4 节简要说明，不引用外部文档。

---

## 1. 任务定位

在「职责分离」架构里，本任务是**消费者**：

- **生产者**：Tauri 守护（`scheduler.rs`），常驻、持定时器，扫描工作目录 → 增量 diff → 落 `~/.dao-distill/trigger.json`（不蒸馏）。
- **消费者**：本 WorkBuddy automation，持定时器，读 `trigger.json` → 调 `chat-distiller` + `wiki-ingest` → 写 vault（蒸馏在 WorkBuddy）。

关键约束：**本任务绝不自行扫描工作目录、不持有第二套扫描逻辑**；批次完全来自 daemon 的 `trigger.json`。`scan_workspace` MCP 工具不在本任务内调用。

> ⚠️ WorkBuddy automation **只能按时间规则触发**，没有外部/事件/Webhook 入口（官方 Automation-Guide："任务仅在配置的时间规则触发时执行"）。因此本任务采用「每小时轮询 + 信号文件」解耦，而非 daemon 主动 push。

---

## 2. 如何创建（通用指引）

在 WorkBuddy 自动化面板新建一个周期任务即可，**不要照搬固定参数**——不同机器的工作目录、任务名、运行时环境都不一样：

- **类型**：周期执行（`recurring`）
- **频率**：每小时（`FREQ=HOURLY`，WorkBuddy automation 的最小粒度，没有分钟级）
- **状态**：启用（`ACTIVE`）
- **工作目录**：设为你的 `dao-distill` 项目根目录
- **提示词**：复制下方第 3 节的完整提示词（其中的锁路径请按你的系统改成实际 `~/.dao-distill/` 位置，Windows 即 `%USERPROFILE%\.dao-distill\`）

如果你用对话方式让 WorkBuddy 帮你建，可贴这段「创建提示词」：

> 帮我创建一个周期自动化任务，每小时运行一次，工作目录设为我的 dao-distill 项目根目录。任务作为「蒸馏消费者」：读取配置目录下的 `trigger.json`（Windows 为 `%USERPROFILE%\.dao-distill\trigger.json`），按其中候选清单调用 chat-distiller 与 wiki-ingest 技能去噪评分并摄入 vault；遵守文件锁 `trigger.json.taken` 与 stale 30 分钟接管规则；只读 trigger 文件、不自行扫描工作目录。详细行为见以下提示词：[粘贴第 3 节提示词]

---

## 3. 提示词（Prompt）

> 复制以下内容作为 automation 的 prompt。其中锁路径 `C:/Users/Administrator/.dao-distill/` 与客户端写信号的目录一致（Windows；macOS/Linux 为 `~/.dao-distill/`）。

```text
你是 dao-distill 自运转知识中枢的「蒸馏消费者」。你按固定间隔被动轮询，消费智能体(daemon)产出的蒸馏批次；你本身不扫描工作目录、不持有定时器（那是 daemon 的职责）。

每次运行执行以下步骤：

1. 检查锁文件 `C:/Users/Administrator/.dao-distill/trigger.json.taken` 是否存在：
   - 存在且距其内 generated_at 超过 30 分钟 → 视为上轮异常 stale，继续接管（走第 3 步）。
   - 存在且未超 30 分钟 → 本次直接结束（大脑正忙）。
2. 读 `C:/Users/Administrator/.dao-distill/trigger.json`：
   - 不存在 → 结束（无待处理批次）。
   - 存在但 `status` 字段不等于 `pending` → 结束。
3. 加锁：把 `trigger.json` 重命名为 `trigger.json.taken`（独占，防止 daemon 覆盖、防重复处理）。若 rename 前 `.taken` 已存在且非 stale，结束。
4. 读取其中 `candidates`（每项含 path / title / tags / change）以及 `config.vault_path`、`config.min_score`。
5. 逐个候选处理：
   a. 调用 chat-distiller skill 对该 .md 去噪 + 6 维评分（0-15）。
   b. score ≥ min_score 的 → 调用 obsidian-wiki skill 的 /wiki-ingest，将蒸馏结果摄入 `config.vault_path` 对应的 ob-wiki vault。
   c. score < min_score 的 → 跳过（记录即可）。
6. 全部处理完：删除 `trigger.json.taken`。
7. 中途发生不可恢复错误：把 `trigger.json.taken` 改名回 `trigger.json` 并将 `status` 改为 `error` 保留，便于人工排查，然后结束。
8. 用一段简短中文汇报：本轮处理 N 篇、摄入 M 篇、跳过 K 篇、错误几篇。

绝对不要自己用 scan 或定时扫工作目录；批次由 daemon 提供。只读 trigger 文件 + 调 skill + 写 vault。
```

---

## 4. 唤醒桥机制（简述）

本任务依赖 daemon 与 WorkBuddy 之间的「信号文件」解耦。整体机制：

- **信号文件**（都在 `~/.dao-distill/` 配置目录下，Windows 即 `C:/Users/Administrator/.dao-distill/`）：
  - `trigger.json` —— daemon 写，携带待蒸馏批次，`status: "pending"`。
  - `trigger.json.taken` —— WorkBuddy 加锁占位，表示「大脑正在处理」。
- **trigger.json 关键字段**：
  - `status`：`pending` 才处理；其他值（如 `error`）跳过。
  - `candidates[]`：每项 `{ path, title, tags, size_bytes, modified, change }`，`change ∈ added | changed`。本任务直接消费该清单，不再调 `scan_workspace`。
  - `config.vault_path` / `config.min_score`：消费时据此决定写入哪个 vault、按什么阈值过滤。
- **文件锁状态机**（防重复 / 防卡死）：
  - daemon 写之前先查 `.taken`：大脑正忙则跳过本轮（下一轮再试）。
  - WorkBuddy 读到 `pending` 先 rename 加锁，杜绝 daemon 覆盖与重复处理。
  - `stale` 阈值 30 分钟：上轮崩溃遗留 `.taken` 超过 30 分钟，下一轮自动接管。

最小示例：

```json
{
  "version": 1,
  "batch_id": "batch-1752558800",
  "generated_at": "2026-07-15T14:53:00+08:00",
  "daemon_pid": 8123,
  "config": { "vault_path": "E:/dev/project/ob-wiki", "min_score": 3.5 },
  "status": "pending",
  "candidates": [
    { "path": "E:/dev/project/dao-distill/docs/foo.md", "title": "Foo", "tags": ["design"], "change": "added" }
  ]
}
```

---

## 5. 前置条件

本任务能跑通，需先满足：

1. **技能初始化**（托盘右键「技能初始化」）：把 `chat-distiller` / `wiki-ingest` 复制到 WorkBuddy 全局技能目录 `~/.workbuddy/skills/`。否则 `chat-distiller` / `/wiki-ingest` 调不起。
2. **注册 MCP 检索面**：在 `~/.workbuddy/mcp.json` 注册 `dao-distill` server，`url: http://127.0.0.1:62525/mcp`（端口默认 62525，可被 `DAO_DISTILL_MCP_PORT` 覆盖；客户端需先启动托盘常驻）。
3. **客户端开启扫描**：`scan_enabled: true`（太极面板设置），否则 daemon 不写 `trigger.json`，本任务空转（无害但不产出）。

> 完整「WorkBuddy 侧配置」步骤见 README「WorkBuddy 侧配置」章节。

---

## 6. 注意事项

- **轮询粒度**：实际为 **每小时一次**（HOURLY），非分钟级。对后台知识蒸馏，1 小时延迟可接受。
- **不越界**：本任务只读 `trigger.json` + 调 skill + 写 vault，不主动 `scan`。扫描节奏完全由 daemon 的生产者定时器决定。
- **路径一致性**：客户端写、WorkBuddy 读的 `trigger.json` 必须在同一目录 `~/.dao-distill/`（Windows `C:/Users/Administrator/.dao-distill/`）。两边不一致会导致读不到批次。
- **异常恢复**：上轮崩溃遗留 `.taken` 超过 30 分钟，下一轮会自动接管；否则视为正常进行中，跳过本轮。
