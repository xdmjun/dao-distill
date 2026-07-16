# 知微 · 知识蒸馏中间件 (dao-distill)

> **知微：让智能体见微知著的知识回环。**

**知微（dao-distill）** — 基于道家阴阳回环的智能体知识中间件：以「阴·收」沉淀对话精华，以「阳·放」检索反哺上下文，为 WorkBuddy 等 MCP 宿主提供跨会话的收集 · 整理 · 反馈记忆层。

[![Rust](https://img.shields.io/badge/Rust-1.75%2B-dea584?logo=rust)](https://www.rust-lang.org)
[![Tauri](https://img.shields.io/badge/Tauri-v2-ffc131?logo=tauri)](https://v2.tauri.app)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

---

## 目录

- [设计哲学](#设计哲学)
- [架构概览](#架构概览)
- [快速开始](#快速开始)
- [配置](#配置)
- [WorkBuddy 侧配置](#workbuddy-侧配置)
- [模块说明](#模块说明)
  - [dao-distill-core](#dao-distill-core)
  - [dao-distill (CLI)](#dao-distill-cli)
  - [dao-distill-mcp](#dao-distill-mcp)
  - [Tauri 桌面客户端](#tauri-桌面客户端)
- [数据流](#数据流)
- [开发指南](#开发指南)
- [相关项目](#相关项目)

---

## 设计哲学

系统遵循 **道的循环**，以"阴·收 / 阳·放"两仪驱动知识流转：

```
① 工作空间 .md ──→ ② Scanner(阴·收) ──→ ③ WorkBuddy 主控(去噪→摄入)
                    │
                    ├─ chat-distiller skill（必经去噪·6 维评分）
                    │     └─ 按阈值过滤：high(≥6) / medium(≥3.5) / low(≥2) / skip(<2)
                    │
                    └─ obsidian-wiki skill（语义富化摄入）

                        ▼
                  ④ ob-wiki vault
                        │
⑤ WorkBuddy 经 MCP 检索(阳·放) ──→ 反哺开发 ──→ 回到①
```

- **阴（摄入·收）**：Scanner 扫描 → chat-distiller 去噪 → obsidian-wiki 摄入 → vault
- **阳（检索·放）**：vault → dao-distill-mcp 检索面 → WorkBuddy 上下文 → 指导开发
- **太极（Tauri 智能体）**持两仪：一侧跑 Scanner / 控制面（收），一侧挂 MCP 检索面（放）

每转一圈，vault 越厚、开发越聪明。

---

## 架构概览

```
dao-distill/
├── crates/
│   ├── core/           # dao-distill-core — 共享核心库
│   │   ├── config.rs   #   配置管理（工作空间、阈值、vault 路径）
│   │   ├── scanner.rs  #   扫描器（增量 .md 候选发现）
│   │   ├── vault.rs    #   vault 工具（frontmatter / [[链接]] 解析）
│   │   ├── scheduler.rs#   后台定时调度器
│   │   └── status.rs   #   管线状态模型
│   │
│   ├── cli/            # dao-distill CLI — 基础版本验证
│   │   └── main.rs     #   加载配置 → 扫描 → 增量 diff → 写 manifest
│   │
│   └── mcp/            # dao-distill-mcp — MCP 检索/控制面服务
│       ├── main.rs     #   JSON-RPC 2.0 over stdio 传输层
│       └── lib.rs      #   8 检索工具 + 4 控制工具
│
├── src-tauri/          # Tauri 桌面客户端（含图标、tauri.conf）
│   └── src/main.rs     #   Tauri commands + HTTP MCP server + 托盘
│
├── frontend/           # React + Vite 前端（太极设置界面）
│   └── src/            #   App.jsx + 组件
│
└── config/             # 配置文件示例
    └── dao-distill.yaml.example
```

### 模块职责

| 模块 | 语言 | 职责 |
|---|---|---|
| **Scanner** | Rust | 遍历 workspace 找 `.md` + 增量 manifest（mtime/hash） |
| **Distiller** | Python (chat-distiller) | 规则蒸馏、6 维评分、按阈值过滤（WorkBuddy skill） |
| **Ingester** | obsidian-wiki skill | LLM 语义富化、写入最终 wiki 页（WorkBuddy skill） |
| **Scheduler** | Rust | 定时触发器，读取配置启动扫描 |
| **Settings/UI** | React (Tauri) | 太极入口写配置 + 状态面板 |
| **MCP Server** | Rust | 暴露检索/控制工具集（jsonrpc2 over stdio/HTTP） |

---

## 快速开始

### 前置条件

- [Rust](https://www.rust-lang.org/) 1.75+
- [Node.js](https://nodejs.org/) 18+ (前端构建)
- [Tauri v2 环境](https://v2.tauri.app/start/prerequisites/) (完整桌面客户端)
- [pnpm](https://pnpm.io/) (推荐)

### 构建

```bash
# 克隆项目
git clone <repo-url> && cd dao-distill

# 构建核心库 + CLI + MCP（完整 workspace）
cargo build --workspace

# 仅构建核心库
cargo build -p dao-distill-core

# 构建 Tauri 桌面客户端（需 WebView2 环境）
pnpm install
pnpm tauri build
```

### 运行 CLI 验证

```bash
# 确保 config/dao-distill.yaml 已配置，然后：
cargo run -p dao-distill

# 预期输出：
# ◆ dao-distill 扫描（基础版本）
#   vault    : E:\dev\project\ob-wiki
#   工作空间 : ["E:/dev/project"]
#   摄入阈值 : 3.5
#   发现 N 个 Markdown 候选：
#   ...
#   增量 diff：新增 X / 变更 Y / 删除 Z
```

### 启动 MCP 服务

```bash
# stdio 模式（供 WorkBuddy / Claude Code 等 MCP client 使用）
cargo run -p dao-distill-mcp
```

---

## 配置

配置是"主控(WorkBuddy) ↔ 智能体(Tauri)"之间的唯一事实来源。搜索优先级：

1. 显式指定路径
2. `$DAO_DISTILL_CONFIG` 环境变量
3. `config/dao-distill.yaml`（项目本地）
4. `~/.dao-distill/config.yaml`（用户全局）
5. 内置默认值

```yaml
# config/dao-distill.yaml.example
vault_path: "/path/to/ob-wiki"          # Obsidian vault 路径
workspaces:                             # 待扫描的工作空间
  - "/path/to/projects"
min_score: 3.5                          # 摄入阈值（≥6 high / ≥3.5 medium / ≥2 low）
scan_enabled: true                      # 是否启用定期扫描
scan_interval_min: 60                   # 扫描间隔（分钟）
skip_dirs: ["copilot"]                  # 黑名单子目录
```

---

## WorkBuddy 侧配置

dao-distill 采用「**智能体(Tauri) 持定时器 + 配置中心**」「**WorkBuddy 持 LLM 蒸馏大脑**」的职责分离。客户端构建安装、运行后，WorkBuddy 侧需完成以下配置，知识闭环才能运转。

### 1. 安装后配置落在哪（客户端侧管理）

> 构建安装后运行客户端，配置由**太极设置面板（UI）**写入，落盘位置为：
> - **Windows**：`%USERPROFILE%\.dao-distill\config.yaml`（即 `C:\Users\<用户名>\.dao-distill\config.yaml`）
> - **macOS / Linux**：`~/.dao-distill/config.yaml`
>
> 这是「主控(WorkBuddy) ↔ 智能体(Tauri)」的**唯一事实来源**。`Config::load()` 的搜索优先级（高 → 低）：
> 1. 显式指定路径
> 2. `$DAO_DISTILL_CONFIG` 环境变量（可指向任意文件覆盖之）
> 3. `config/dao-distill.yaml`（相对运行 cwd，**安装后不建议依赖**）
> 4. `~/.dao-distill/config.yaml`（太极面板实际写这里）
> 5. 内置默认值

### 2. 技能初始化（前置）

WorkBuddy 必须能调用 `chat-distiller`（去噪评分）与 `wiki-ingest`（语义摄入）两个技能。安装运行客户端后，**右键托盘图标 →「技能初始化」**，会把内置技能递归复制到 WorkBuddy 全局技能目录 `~/.workbuddy/skills/`（幂等覆盖）。完成后 WorkBuddy 才能在自动化中加载它们。

### 3. 注册 MCP 检索面（阳·放）

WorkBuddy 通过 MCP 反向检索 vault 经验。客户端运行时会启动内嵌 **MCP HTTP server**，默认端口 **`62525`**，可由环境变量 `DAO_DISTILL_MCP_PORT` 覆盖。

在 `~/.workbuddy/mcp.json` 注册：

```json
{
  "mcpServers": {
    "dao-distill": {
      "url": "http://127.0.0.1:62525/mcp"
    }
  }
}
```

> 客户端必须先启动（托盘常驻），MCP server 才在 `62525` 监听；URL 末尾固定为 `/mcp`（Streamable HTTP 传输）。

### 4. 蒸馏消费者自动化（阴·收轮询）

WorkBuddy 侧已提供一个 recurring automation（每小时）作为「蒸馏消费者」，被动消费客户端产出的批次。**完整提示词（可复制）与创建参数、触发协议、前置条件见 [`docs/workbuddy-automation.md`](./docs/workbuddy-automation.md)**。

概要：

- **名称**：`dao-distill 蒸馏消费者轮询`
- **频率**：每小时（`FREQ=HOURLY`，WorkBuddy automation 的最小粒度）
- **机制**：读 `~/.dao-distill/trigger.json` → 加锁 rename 为 `trigger.json.taken` → 逐篇调 `chat-distiller` 评分、≥ `min_score` 的调 `wiki-ingest` 摄入 `vault_path` → 处理完删除锁

> ⚠️ 客户端侧需开启扫描（`scan_enabled: true`，在太极面板设置），调度器才会把增量批次写入 `trigger.json`；否则该 automation 会空转（无害但不产出）。

### 5. 配置一致性约定

| 字段 / 文件 | 负责方 | 说明 |
|---|---|---|
| `vault_path` | 客户端 config（唯一事实源） | WorkBuddy 经 `trigger.json` 携带该值，`wiki-ingest` 写入同一 ob-wiki vault |
| `min_score` | 客户端 config | 消费者按此阈值决定摄入 / 跳过 |
| `~/.dao-distill/trigger.json` | 客户端写 / WorkBuddy 读 | 唤醒桥信号文件，路径固定 `~/.dao-distill/` |
| `trigger.json.taken` | WorkBuddy 持有（锁） | 防止重复处理；异常超过 30 分钟可由下一轮接管 |

这套即「双向通道」：**客户端管「何时就绪 + 配置事实」，WorkBuddy 管「何时动手 + 蒸馏大脑」**。

---

## 内置技能（Bundled Skills）

dao-distill 的两个核心技能 —— **chat-distiller**（阴·收 · 对话去噪）与 **obsidian-wiki 技能集**（阳·放前 · 语义摄入）—— 作为桌面 app 的**外挂资源**内置，随安装包分发给终端用户，而非塞进 Rust 引擎本身。

### 分发模型（面向终端用户）

技能是 app 的外挂资源，走「打包 → 安装 → 托盘初始化」三步落地到用户磁盘：

1. **打包**：`src-tauri/build.rs` 在构建期把 `agent-skills/` 同步进 `src-tauri/resources/skills/`，再由 `tauri.conf.json` 的 `bundle.resources` 打进安装包（资源路径 `$RESOURCE/skills`）。
2. **安装**：用户运行 `pnpm tauri build` 产出的安装包，技能随 app 一起落到本机。
3. **初始化**：右键托盘图标 → **「技能初始化」** 菜单项，app 把内置技能**递归复制**到用户家目录各 IDE 的全局技能目录（合并式、幂等覆盖），并弹窗回报结果。

> 初始化**只复制技能文件，不跑蒸馏 pipeline**。复制完成后，用户在其 agent 工具中调用 `chat-distiller` / `wiki-ingest` 等技能即可，IDE 会自动发现。

| 目标 IDE | 全局技能目录 |
|---|---|
| WorkBuddy | `~/.workbuddy/skills/` |
| Claude Code | `~/.claude/skills/` |
| Cursor | `~/.cursor/skills/` |
| Trae | `~/.trae/skills/` |

### 开发模型（面向仓库贡献者）

在仓库内开发 / 调试技能时，使用项目级部署（与打包分发相互独立）：

- **唯一真相源**：`agent-skills/`（工具无关，chat-distiller 为自包含技能，含 SKILL.md + 评分引擎 + CLI）。
- **项目级部署**：运行 `python skills-sync.py` 把技能原样部署到仓库内的项目级 IDE 目录（生成产物，请勿手改）：

| IDE | 项目级技能目录 |
|---|---|
| WorkBuddy | `.workbuddy/skills/` |
| Claude Code | `.claude/skills/` |
| Cursor | `.cursor/skills/` |
| Trae | `.trae/skills/` |

```bash
python skills-sync.py          # 部署到四套项目级 IDE 目录（幂等、可重建）
python skills-sync.py --check  # 仅校验源与目标是否一致
```

> `.workbuddy/` `.claude/` `.cursor/` `.trae/` 下的 `skills/` 已被 `.gitignore` 忽略，是生成产物；改技能请编辑 `agent-skills/` 后重跑 sync。

### 两个同级技能

| 技能 | 许可证 | 角色 | 形态 |
|---|---|---|---|
| **chat-distiller** | MIT | 阴·收 · Distiller：对话去噪 + 6 维评分 | 自包含技能：SKILL.md + 评分引擎 `distiller/` + CLI `scripts/distill.py` 同目录分发 |
| **obsidian-wiki** 技能集 | MIT | 阳·放前的摄入：`wiki-ingest` + 相关 `llm-wiki` / `wiki-stage-commit` / `wiki-query` | 纯 LLM 驱动技能（markdown） |

chat-distiller 与 wiki-ingest 是**流水线前后序的同级技能**，均由 **WorkBuddy 主控**在运行时加载执行（chat-distiller 为确定性规则引擎，wiki-ingest 为 LLM 驱动摄入）。Tauri 智能体自身不持有 LLM、不执行技能，只负责**分发**（托盘「技能初始化」把技能复制到各 IDE 技能目录）与**触发**（扫描后写 `trigger.json` 信号）。

### 流水线编排

`scripts/pipeline.py` 串联「扫描 → chat-distiller 蒸馏 →（交给 wiki-ingest 摄入）」：

```bash
# chat-distiller 依赖本机 Python 环境
pip install -r agent-skills/chat-distiller/requirements.txt
python scripts/pipeline.py                             # 读 config/dao-distill.yaml
python scripts/pipeline.py --source ./raw --vault E:/ob-wiki --min-score 3.5
```

蒸馏是确定性的 headless 步骤；**语义摄入（wiki-ingest）是 LLM 驱动的 agent 技能**，由 pipeline 产出 `_pipeline-handoff.json` 后，交由 WorkBuddy / Claude Code / Cursor / Trae 读取对应 `wiki-ingest` 技能执行。

> ⚠️ chat-distiller 自带 Python 引擎，终端用户经「技能初始化」安装后，仍需本机具备 Python 且 `pip install -r requirements.txt` 才能实际运行蒸馏（v1 初始化步骤不强制安装该依赖，仅做提示）。

### 更新（从上游同步）

技能源自上游 [obsidian-wiki](https://github.com/Ar9av/obsidian-wiki)（MIT）与 [chat-distiller](https://github.com/xdmjun/chat-distiller)（MIT）。更新时从上游仓库同步到 `agent-skills/`：

```bash
# 1. 拉取上游（首次）
git clone https://github.com/xdmjun/chat-distiller.git /tmp/chat-distiller
git clone https://github.com/Ar9av/obsidian-wiki.git /tmp/obsidian-wiki

# 2. chat-distiller 整包更新
cp -r /tmp/chat-distiller/{distiller,scripts,config.yaml,requirements.txt,LICENSE} agent-skills/chat-distiller/
# 3. wiki-* 技能
cp -r /tmp/obsidian-wiki/.skills/<name>/. agent-skills/<name>/
```

之后：`python skills-sync.py` 重新部署项目级目录；下一次 `pnpm tauri build` 经 `build.rs` 自动打包进 app 资源。

---

## 模块说明

### dao-distill-core

共享核心库，同时服务 Tauri / CLI / MCP，确保三者共用同一份配置与逻辑。

```
crates/core/src/
├── config.rs      # 配置管理（加载/落盘/阈值判断）
├── scanner.rs     # 扫描器（ignore crate 遍历 + 增量 manifest + diff）
├── scheduler.rs   # 后台调度器（定时触发扫描）
├── vault.rs       # vault 工具（frontmatter 解析 / [[链接]] 图 / 遍历）
├── status.rs      # 管线状态模型
├── error.rs       # 统一错误类型
└── lib.rs         # 模块导出
```

### dao-distill (CLI)

基础版本验证入口，仅用于本地测试核心库可用性。不参与生产管线。

```bash
cargo run -p dao-distill
```

行为：加载配置 → 扫描 workspace → 打印候选统计 → 计算增量 diff → 写回 manifest。

### dao-distill-mcp

MCP (Model Context Protocol) 服务，向 WorkBuddy / Claude Code 等 AI 编程环境暴露知识检索与控制能力。

**检索工具（阳·放）：**

| 工具 | 说明 |
|---|---|
| `search_vault` | 全文检索 vault 笔记 |
| `read_note` | 读取笔记全文 |
| `vault_structure` | vault 目录树 |
| `vault_tags` | 标签聚合 |
| `wikilinks` | 解析 `[[双链]]` 链接图 |
| `list_projects` | 项目清单（读 `.manifest.json`） |
| `list_mocs` | MOC 索引 |
| `search_metadata` | 按 frontmatter 过滤 |

**控制工具（阴·收）：**

| 工具 | 说明 |
|---|---|
| `scan_workspace` | 触发一次扫描 |
| `list_candidates` | 列出当前候选 |
| `get_status` | 获取管线状态 |
| `set_config` | 写配置并热更新 |

### Tauri 桌面客户端

全功能智能体桌面壳，提供：

- **太极设置抽屉**：管理 workspace 路径、阈值、vault 路径、扫描间隔
- **状态面板**：上次扫描时间、候选数、摄入状态、配置摘要
- **后台调度**：定时自动扫描
- **内嵌 MCP server**：通过 HTTP 暴露检索/控制工具
- **系统托盘**：常驻后台运行

---

## 数据流

```
┌─────────────────────────────────────────────────────────┐
│                    Tauri 智能体                          │
│  ┌──────────┐   ┌──────────────┐   ┌────────────────┐  │
│  │ Scanner  │──▶│  配置中心    │──▶│  MCP Server    │  │
│  │ (阴·收)  │   │ (config.yaml)│   │ (HTTP / stdio) │  │
│  └────┬─────┘   └──────────────┘   └───────┬────────┘  │
│       │                                    │           │
│       ▼                                    ▼           │
│  ┌──────────┐                       ┌──────────────┐   │
│  │ Scheduler│                       │  状态面板    │   │
│  └──────────┘                       └──────────────┘   │
└──────────────────┬──────────────────────────────────────┘
                   │ trigger.json (信号文件 · 轮询消费)
                   ▼
┌──────────────────────────────────────────────────────────┐
│                   WorkBuddy 主控                          │
│  ┌────────────────┐   ┌────────────────┐                  │
│  │ chat-distiller │──▶│ obsidian-wiki │                  │
│  │ (去噪·评分)    │   │ (语义摄入)     │                  │
│  └────────────────┘   └───────┬────────┘                  │
│                               │                          │
│                               ▼                          │
│                       ┌──────────────┐                    │
│                       │  ob-wiki     │                    │
│                       │  vault       │                    │
│                       └──────┬───────┘                    │
│                              │                            │
│              ┌───────────────┘                            │
│              │ MCP (检索)                                  │
│              ▼                                            │
│         AI 编程上下文 ←── 知识反哺                         │
└──────────────────────────────────────────────────────────┘
```

> **调用方向**：Tauri 作为 MCP Server（HTTP `127.0.0.1:<port>/mcp`）提供检索面，WorkBuddy 作为 MCP Client 拉取检索（图中「MCP (检索)」）。
>
> 闭环通过信号文件解耦：Tauri 调度器检测到工作目录增量后写出 `~/.dao-distill/trigger.json`（含待蒸馏批次）；WorkBuddy 的 hourly automation 作为消费者轮询读取该文件，逐篇调用 `chat-distiller` + `wiki-ingest` 摄入 vault，处理完加锁清理。

---

## 开发指南

### 本地开发

```bash
# 运行所有 Rust 测试
cargo test --workspace

# 运行 Tauri dev 模式（热重载前端）
pnpm tauri dev

# 前端独立开发
cd frontend && pnpm dev
```

### 项目结构约定

- `crates/core` 是唯一共享库，不引入 GUI 或网络依赖
- 模块间通过文件路径 + 共享 config 通信，不跨进程 RPC
- 所有 MCP 工具定义集中在 `crates/mcp/src/lib.rs`，传输层在 `main.rs`
- 前端只在 `frontend/` 中修改，Tauri 通过 command 与 Rust 交互

### 构建产物

| 命令 | 产物 |
|---|---|
| `cargo build -p dao-distill-core` | 共享库 `.rlib` / `.dll` |
| `cargo build -p dao-distill` | CLI 二进制 |
| `cargo build -p dao-distill-mcp` | MCP 服务二进制 |
| `pnpm tauri build` | 桌面安装包 (msi/dmg/appimage) |

---

## 相关项目

| 项目 | 说明 |
|---|---|
| [chat-distiller](https://github.com/xdmjun/chat-distiller) | 纯规则蒸馏引擎（PyYAML + click + jieba），`--ob-wiki` 产出 [[双链]] —— **已内置为自包含技能 `agent-skills/chat-distiller/`（引擎随技能分发）** |
| [obsidian-wiki](https://github.com/Ar9av/obsidian-wiki) | AI Agent 技能框架，`/wiki-ingest` LLM 驱动语义摄入 —— **`wiki-ingest` 等已内置于 `agent-skills/`，并由 `skills-sync.py` 部署到 `.workbuddy/.claude/.cursor/.trae/skills/`** |
| [WorkBuddy](https://github.com/workbuddy) | AI 自动化主控（编排 + skill + LLM），驱动整条管线 |

---

## 许可

[MIT](LICENSE)