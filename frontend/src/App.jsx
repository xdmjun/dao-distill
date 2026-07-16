import React, { useState, useEffect, useRef, useCallback } from "react";
import { invoke } from "./tauri";
import "./App.css";

// ---------- 常量 ----------
const ORBIT_DATA = [
  { k: "ti", n: "体", clr: "var(--c-qing)" },
  { k: "luo", n: "络", clr: "var(--c-jin)" },
  { k: "heng", n: "衡", clr: "var(--c-bi)" },
  { k: "yu", n: "域", clr: "var(--c-zi)" },
  { k: "huo", n: "活", clr: "var(--c-zhu)" },
];

const BOARD_CONFIG = {
  ti: { glyph: "体", title: "项目本体", desc: "库藏规模与层级分布" },
  luo: { glyph: "络", title: "关联网络", desc: "连接之两端：枢纽与孑立" },
  heng: { glyph: "衡", title: "健康衡度", desc: "均态、分野与沉疴" },
  yu: { glyph: "域", title: "分野领域", desc: "知识星图与跨域星宿" },
  huo: { glyph: "活", title: "活跃生机", desc: "近期脉动与沉寂" },
};

// ---------- 工具函数 ----------
function relTime(days) {
  if (days == null) return "—";
  if (days <= 0) return "今日";
  if (days === 1) return "昨日";
  if (days < 7) return days + " 天前";
  if (days < 30) return Math.floor(days / 7) + " 周前";
  return Math.floor(days / 30) + " 月前";
}

// ===================================================================
// 星空背景
// ===================================================================
function StarField() {
  const svgRef = useRef(null);
  useEffect(() => {
    const svg = svgRef.current;
    if (!svg) return;
    const ws = window.innerWidth, hs = window.innerHeight;
    const n = Math.min(90, Math.floor(ws * hs / 14000));
    let seed = 137;
    const rnd = () => { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return seed / 0x7fffffff; };
    for (let i = 0; i < n; i++) {
      const c = document.createElementNS("http://www.w3.org/2000/svg", "circle");
      c.setAttribute("cx", rnd() * ws);
      c.setAttribute("cy", rnd() * hs);
      c.setAttribute("r", rnd() * 1.3 + 0.3);
      const pick = rnd();
      c.setAttribute("fill", pick < 0.6 ? "oklch(0.92 0.02 240)" : pick < 0.82 ? "oklch(0.82 0.15 190)" : "oklch(0.85 0.15 92)");
      c.setAttribute("opacity", rnd() * 0.5 + 0.15);
      svg.appendChild(c);
    }
  }, []);
  return <svg ref={svgRef} className="star-field" aria-hidden="true" />;
}

// ===================================================================
// 道之环（5 个节点，带计数）
// ===================================================================
function DaoOrbit({ activeTab, onSelect, counts }) {
  return (
    <div className="dao-orbit" id="dao-orbit">
      <span className="orbit-line"></span>
      {ORBIT_DATA.map((nd, i) => {
        const angle = i * 72;
        const isActive = activeTab === nd.k;
        const count = counts ? counts[nd.k] : 0;
        return (
          <div
            key={nd.k}
            className={"orbit-node" + (isActive ? " rn-active" : "")}
            data-tab={nd.k}
            style={{ "--a": angle + "deg" }}
            onClick={() => onSelect(nd.k)}
          >
            <div className="node-inner" style={{ "--nc": nd.clr }}>
              <span className="node-glyph">{nd.n}</span>
              <span className="node-count">{count}</span>
            </div>
          </div>
        );
      })}
    </div>
  );
}

// ===================================================================
// 道场地台
// ===================================================================
function Dais({ activeTab, onSelect, counts }) {
  return (
    <div className="dais" id="dais" aria-hidden="true">
      <div className="dais-ring r1"></div>
      <div className="dais-ring r2"></div>
      <div className="dais-core-glow"></div>
      <svg className="dais-astro" viewBox="0 0 260 260" aria-hidden="true">
        <circle cx="130" cy="130" r="122" fill="none" stroke="var(--c-qing)" strokeWidth="0.6" opacity="0.3" strokeDasharray="1 7" />
        <circle cx="130" cy="130" r="108" fill="none" stroke="var(--c-jin)" strokeWidth="0.5" opacity="0.28" strokeDasharray="14 10" />
      </svg>
      <svg className="dais-taiji" viewBox="0 0 200 200" aria-hidden="true">
        <defs>
          <radialGradient id="yangGrad2" cx="38%" cy="34%" r="75%">
            <stop offset="0%" stopColor="oklch(0.92 0.10 195)" />
            <stop offset="100%" stopColor="oklch(0.72 0.16 190)" />
          </radialGradient>
          <radialGradient id="yinGrad2" cx="62%" cy="66%" r="75%">
            <stop offset="0%" stopColor="oklch(0.34 0.14 295)" />
            <stop offset="100%" stopColor="oklch(0.20 0.10 285)" />
          </radialGradient>
        </defs>
        <circle cx="100" cy="100" r="92" fill="url(#yangGrad2)" />
        <path d="M100,8 a92,92 0 0 1 0,184 a46,46 0 0 1 0,-92 a46,46 0 0 0 0,-92 z" fill="url(#yinGrad2)" />
        <circle cx="100" cy="54" r="15" fill="url(#yinGrad2)" />
        <circle cx="100" cy="146" r="15" fill="url(#yangGrad2)" />
        <circle cx="100" cy="100" r="92" fill="none" stroke="var(--c-qing)" strokeWidth="1.2" opacity="0.6" />
      </svg>
      <DaoOrbit activeTab={activeTab} onSelect={onSelect} counts={counts} />
    </div>
  );
}

// ===================================================================
// 展示板内容
// ===================================================================
function MetricGrid({ cards }) {
  return (
    <div className="metric-grid">
      {cards.map((c, i) => (
        <div key={i} className={"metric-card " + (c.cls || "")}>
          <span className="m-label">{c.label}</span>
          <span className="m-number">{c.num}</span>
          <span className="m-note">{c.note}</span>
        </div>
      ))}
    </div>
  );
}

function BarRows({ rows, max }) {
  const m = max || Math.max(...rows.map(r => r.n), 1);
  return (
    <div className="hbar-list">
      {rows.map((t, i) => (
        <div key={i} className="hbar-row">
          <span className="hl">{t.label}</span>
          <span><i className="hbar-fill" style={{ width: (t.n / m * 100) + "%", background: t.color, color: t.color }}></i></span>
          <span className="hr">{t.n}</span>
        </div>
      ))}
    </div>
  );
}

function TierRows({ rows, max }) {
  const m = max || Math.max(...rows.map(r => r.n), 1);
  return (
    <div className="tier-bar">
      {rows.map((t, i) => (
        <div key={i} className="tier-row">
          <span className="tl">{t.label}</span>
          <span><i className="tier-fill" style={{ width: (t.n / m * 100) + "%", background: t.color, color: t.color }}></i></span>
          <span className="tr">{t.n}</span>
        </div>
      ))}
    </div>
  );
}

function RowList({ items, opts }) {
  if (!items || !items.length) {
    return <div className="empty-note">{(opts && opts.empty) || "暂无"}</div>;
  }
  return (
    <div className="row-list">
      {items.map((p, i) => (
        <div key={i} className="rrow">
          <span className="rrow-name">{p.name || p.path || p.title || ""}</span>
          {opts && opts.tier && p.tier && <span className={"rrow-badge r-" + p.tier}>{p.tier}</span>}
          <span className="rrow-meta">{(opts && opts.meta && opts.meta(p)) || ""}</span>
        </div>
      ))}
    </div>
  );
}

function BoardTi({ data }) {
  const dirs = (data.dir_distribution || []).map(d => ({ label: d.dir, n: d.count, color: "var(--c-qing)" }));
  const tags = (data.tag_list || []).slice(0, 10).map(t => ({ label: (t.name || "").length > 8 ? (t.name || "").slice(0, 8) + "…" : (t.name || ""), n: t.count || 0, color: "var(--c-jin)" }));
  const recent = (data.recent_notes || []).slice(0, 10);
  const maxDir = Math.max(...dirs.map(d => d.n), 1);
  const maxTag = Math.max(...tags.map(t => t.n), 1);
  return (
    <div>
      <MetricGrid cards={[
        { label: "笔记", num: data.note_count || 0, note: "总篇数", cls: "mc-qing" },
        { label: "标签", num: data.tag_count || 0, note: "去重", cls: "mc-jin" },
        { label: "链接", num: data.total_wikilinks || 0, note: "[[双链]]", cls: "mc-yu" },
        { label: "目录", num: (data.dir_distribution || []).length, note: "分区", cls: "mc-zhu" },
      ]} />
      <div className="board-cols">
        <div className="block"><div className="block-head"><h3>层级</h3></div><TierRows rows={dirs} max={maxDir} /></div>
        <div className="block"><div className="block-head"><h3>置信 · base_confidence</h3></div><BarRows rows={tags} max={maxTag} /></div>
      </div>
      <div className="block"><div className="block-head"><h3>近况 · 最近改动</h3></div><RowList items={recent} opts={{ meta: p => relTime(p.days_ago) }} /></div>
    </div>
  );
}

function BoardLuo({ data }) {
  const hubs = data.hub_notes || [];
  const orphans = data.orphan_notes || [];
  return (
    <div>
      <MetricGrid cards={[
        { label: "总链", num: data.total_wikilinks || 0, note: "[[wikilink]]", cls: "mc-jin" },
        { label: "枢纽", num: hubs.length, note: "≥3 连接", cls: "mc-qing" },
        { label: "孤立", num: orphans.length, note: "零连接", cls: "mc-zhu" },
        { label: "MOC", num: (data.mocs || []).length, note: "内容地图", cls: "mc-yu" },
      ]} />
      <div className="board-cols">
        <div className="block">
          <div className="block-head"><h3>枢纽 · 高连接</h3></div>
          {!hubs.length ? <div className="empty-note">暂无枢纽</div> : (
            <div className="hub-grid">
              {hubs.slice(0, 12).map((p, i) => (
                <div key={i} className="hub-card">
                  {p.name}<span className="hub-meta">{p.connections} 链</span>
                </div>
              ))}
            </div>
          )}
        </div>
        <div className="block">
          <div className="block-head"><h3>孑立 · 零连接</h3></div>
          {!orphans.length ? <div className="empty-note">无孤立笔记</div> : (
            <div className="iso-list">
              {orphans.slice(0, 15).map((name, i) => (
                <div key={i} className="iso-row">
                  <span className="iso-dot"></span><span className="iso-name">{name}</span>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

function BoardHeng({ data }) {
  const total = data.note_count || 1;
  const stale = data.stale_notes || 0;
  const healthy = total - stale;
  const buckets = data.activity_buckets || {};
  const maxB = Math.max(buckets.d0 || 0, buckets.d1 || 0, buckets.d3 || 0, buckets.d7 || 0, buckets.old || 0, 1);
  const lowActive = (data.recent_notes || []).filter(n => n.days_ago > 14).slice(0, 10);
  return (
    <div>
      <MetricGrid cards={[
        { label: "近期活跃", num: data.recently_modified || 0, note: "≤7 天", cls: "mc-qing" },
        { label: "静默沉淀", num: stale, note: ">30 天", cls: "mc-zhu" },
        { label: "健康", num: healthy, note: "≤30 天", cls: "mc-jin" },
        { label: "总计", num: total, note: "笔记", cls: "mc-yu" },
      ]} />
      <div className="board-cols">
        <div className="block">
          <div className="block-head"><h3>健康分桶</h3></div>
          <BarRows rows={[
            { label: "当日", n: buckets.d0 || 0, color: "var(--c-jin)" },
            { label: "三日", n: buckets.d1 || 0, color: "var(--c-qing)" },
            { label: "周", n: buckets.d3 || 0, color: "var(--c-bi)" },
            { label: "月", n: buckets.d7 || 0, color: "var(--c-bi)" },
            { label: "沉寂", n: buckets.old || 0, color: "var(--c-zhu)" },
          ]} max={maxB} />
        </div>
        <div className="block">
          <div className="block-head"><h3>沉疴 · 低健或陈朽</h3></div>
          <RowList items={lowActive} opts={{ meta: p => relTime(p.days_ago) }} />
        </div>
      </div>
    </div>
  );
}

function BoardYu({ data }) {
  const mocs = data.mocs || [];
  const concepts = data.cross_concepts || [];
  const cx = 100, cy = 100, maxR = 72;
  const maxN = Math.max(...mocs.map(m => m.outlinks || 0), 1);
  const colors = ["var(--c-qing)", "var(--c-jin)", "var(--c-zhu)", "var(--c-zi)", "var(--c-bi)", "var(--c-qing)", "var(--c-jin)", "var(--c-zi)"];
  return (
    <div>
      <div className="block">
        <div className="block-head"><h3>领域罗盘</h3></div>
        <div className="moc-list">
          {!mocs.length ? <div className="empty-note">mocs/ 目录无索引</div> : (
            <svg className="moc-compass" viewBox="0 0 200 200">
              {[1, 2, 3].map(ri => <circle key={ri} cx={cx} cy={cy} r={maxR * ri / 3} fill="none" stroke="var(--hair)" strokeWidth="0.5" />)}
              {mocs.slice(0, 8).map((d, i) => {
                const rad = (i * 45 - 90) * Math.PI / 180;
                const len = ((d.outlinks || 0) / maxN) * maxR || 2;
                const ex = cx + len * Math.cos(rad), ey = cy + len * Math.sin(rad);
                return (
                  <g key={i}>
                    <line x1={cx} y1={cy} x2={ex} y2={ey} stroke={colors[i]} strokeWidth={d.outlinks ? "1.4" : "0.5"} opacity={d.outlinks ? "0.8" : "0.2"} />
                    <circle cx={ex} cy={ey} r={d.outlinks ? 2.8 : 1.2} fill={colors[i]} />
                    <text x={cx + (len + 17) * Math.cos(rad)} y={cy + (len + 17) * Math.sin(rad)} textAnchor="middle" dominantBaseline="central" fontSize="9" fill="var(--muted)">{d.title || d.path}</text>
                  </g>
                );
              })}
              <circle cx={cx} cy={cy} r={3} fill="var(--c-qing)" />
            </svg>
          )}
        </div>
      </div>
      <div className="block">
        <div className="block-head"><h3>星宿 · 跨项目概念（≥2 域引用）</h3></div>
        <div className="chip-list">
          {!concepts.length ? <div className="empty-note">暂无跨域概念</div> : concepts.map((c, i) => (
            <span key={i} className="chip">
              <span>{c.name}</span>
              <span className="chip-count">ref {c.ref_count}</span>
            </span>
          ))}
        </div>
      </div>
    </div>
  );
}

function BoardHuo({ data }) {
  const buckets = data.activity_buckets || {};
  const active7d = (buckets.d0 || 0) + (buckets.d1 || 0) + (buckets.d3 || 0);
  const maxB = Math.max(buckets.d0 || 0, buckets.d1 || 0, buckets.d3 || 0, buckets.d7 || 0, buckets.old || 0, 1);
  const recent = (data.recent_notes || []).slice(0, 10);
  return (
    <div>
      <MetricGrid cards={[
        { label: "7 日活跃", num: active7d, note: "脉动", cls: "mc-qing" },
        { label: "当日", num: buckets.d0 || 0, note: "<24h", cls: "mc-jin" },
        { label: "三日", num: buckets.d1 || 0, note: "<72h", cls: "mc-jin" },
        { label: "沉寂", num: buckets.old || 0, note: ">30d", cls: "mc-zhu" },
      ]} />
      <div className="block">
        <div className="block-head"><h3>脉动 · 改动时效分布</h3></div>
        <BarRows rows={[
          { label: "当日", n: buckets.d0 || 0, color: "var(--c-jin)" },
          { label: "三日", n: buckets.d1 || 0, color: "var(--c-qing)" },
          { label: "周", n: buckets.d3 || 0, color: "var(--c-qing)" },
          { label: "月内", n: buckets.d7 || 0, color: "var(--c-bi)" },
          { label: "沉寂", n: buckets.old || 0, color: "var(--c-zhu)" },
        ]} max={maxB} />
      </div>
      <div className="block">
        <div className="block-head"><h3>生机 · 最近活跃</h3></div>
        <RowList items={recent} opts={{ meta: p => relTime(p.days_ago) }} />
      </div>
    </div>
  );
}

// ===================================================================
// 展示板容器（3D 轮播）
// ===================================================================
function BoardCarousel({ data, activeTab, setActiveTab }) {
  const boardsRef = useRef(null);
  const R = 280;
  const N = 5;
  const tabs = ["ti", "luo", "heng", "yu", "huo"];

  const boardComponents = {
    ti: BoardTi, luo: BoardLuo, heng: BoardHeng, yu: BoardYu, huo: BoardHuo
  };

  return (
    <div className="boards" id="boards" ref={boardsRef}>
      {tabs.map((tab, i) => {
        const idx = tabs.indexOf(activeTab);
        const angle = (360 / N) * (i - idx);
        const rad = angle * Math.PI / 180;
        const z = Math.cos(rad) * R;
        const x = Math.sin(rad) * R;
        const scale = 0.7 + 0.3 * (z + R) / (2 * R);
        const opacity = 0.25 + 0.75 * (z + R) / (2 * R);
        const Comp = boardComponents[tab];
        const config = BOARD_CONFIG[tab];

        return (
          <section
            key={tab}
            className={"board" + (tab === activeTab ? " board-active" : "")}
            data-tab={tab}
            style={{
              transform: `translate3d(${x}px, 0, ${z - R}px) rotateY(${-angle}deg) scale(${scale})`,
              opacity,
              zIndex: tab === activeTab ? 10 : 0,
              pointerEvents: tab === activeTab ? "auto" : "none",
            }}
          >
            <div className="board-head">
              <span className="board-glyph">{config.glyph}</span>
              <div><h2>{config.title}</h2><p className="board-desc">{config.desc}</p></div>
            </div>
            <Comp data={data} />
          </section>
        );
      })}
    </div>
  );
}

// ===================================================================
// 轮播导航
// ===================================================================
function CarouselNav({ activeTab, tabs, onPrev, onNext, onSelect, playing, onTogglePlay }) {
  const idx = tabs.indexOf(activeTab);
  const N = tabs.length;

  return (
    <div className="carousel-nav">
      <button className="nav-btn" id="prev" aria-label="上一屏" onClick={onPrev}>▲</button>
      <div className="dots">
        {tabs.map((t, i) => (
          <button key={t} className={"dot" + (i === idx ? " dot-active" : "")} onClick={() => onSelect(t)} />
        ))}
      </div>
      <button className="nav-btn" id="next" aria-label="下一屏" onClick={onNext}>▼</button>
      <button className="nav-play" id="play" aria-label="暂停/播放" onClick={onTogglePlay}>{playing ? "⏸" : "▶"}</button>
      <span className="drag-hint">拖拽 / 滚轮环转</span>
    </div>
  );
}

// ===================================================================
// 设置抽屉
// ===================================================================
function SettingsDrawer({ open, onClose }) {
  const [cfg, setCfg] = useState(null);
  const [status, setStatus] = useState("");

  useEffect(() => {
    if (open) {
      invoke("get_config")
        .then(setCfg)
        .catch(() => setCfg(null));
    }
  }, [open]);

  const handleSave = () => {
    invoke("set_config", { new: cfg })
      .then(() => setStatus("✓ 已保存到共享配置"))
      .catch(() => setStatus("（非 Tauri 环境）配置仅在内存中"));
  };

  const handleScan = () => {
    setStatus("扫描中…");
    invoke("scan_now")
      .then(r => setStatus("✓ 发现 " + (r.candidate_count || 0) + " 个候选"))
      .catch(() => setStatus("（非 Tauri 环境）立即扫描需在客户端内执行"));
  };

  return (
    <>
      <div className={"drawer-mask" + (open ? " open" : "")} onClick={onClose}></div>
      <aside className={"drawer" + (open ? " open" : "")} aria-hidden={!open}>
        <div className="drawer-head">
          <svg className="taiji-mini" viewBox="0 0 100 100" width="28" height="28" aria-hidden="true">
            <circle cx="50" cy="50" r="46" fill="var(--c-qing)" opacity="0.9" />
            <path d="M50,4 a46,46 0 0 1 0,92 a23,23 0 0 1 0,-46 a23,23 0 0 0 0,-46 z" fill="var(--c-zi)" />
            <circle cx="50" cy="27" r="7.5" fill="var(--c-zi)" />
            <circle cx="50" cy="73" r="7.5" fill="var(--c-qing)" />
          </svg>
          <h2>道枢 · 设置</h2>
          <button className="close" onClick={onClose}>×</button>
        </div>
        <p className="drawer-sub">设置工作空间、摄入阈值与本地 Obsidian vault。</p>

        <div className="field">
          <label>工作空间</label>
          <div id="ws-list">
            {(cfg?.workspaces || []).map((p, i) => (
              <div key={i} className="ws-row">
                <input type="text" value={p} readOnly />
                <button className="pick" onClick={() => {
                  const ws = [...cfg.workspaces];
                  ws.splice(i, 1);
                  setCfg({ ...cfg, workspaces: ws });
                }}>移除</button>
              </div>
            ))}
          </div>
          <div className="row" style={{ marginTop: 8 }}>
            <input type="text" id="ws-input" placeholder="如 E:/dev/project" />
            <button className="pick" id="ws-add"
              onClick={() => {
                const inp = document.getElementById("ws-input");
                const v = inp?.value?.trim();
                if (!v) return;
                const ws = [...(cfg?.workspaces || []), v];
                setCfg({ ...cfg, workspaces: ws });
                if (inp) inp.value = "";
              }}
            >＋ 添加</button>
          </div>
          <div className="hint">多个工作空间逐行添加；每行一个绝对路径。</div>
        </div>

        <div className="field">
          <label>本地 Obsidian vault 路径</label>
          <div className="row">
            <input type="text" value={cfg?.vault_path || ""} onChange={e => setCfg({ ...cfg, vault_path: e.target.value })} />
          </div>
        </div>

        <div className="field">
          <label>摄入阈值 · <span className="threshold-val">{cfg?.min_score != null ? cfg.min_score.toFixed(1) : "3.5"}</span></label>
          <input type="range" min="2" max="6" step="0.5"
            value={cfg?.min_score ?? 3.5}
            onChange={e => setCfg({ ...cfg, min_score: parseFloat(e.target.value) })}
            style={{ width: "100%" }} />
          <div className="hint">chat-distiller 评分：≥6 高（优先）/ ≥3.5 中 / ≥2 低（过滤） / &lt;2 弃。</div>
        </div>

        <div className="field switch-row">
          <label style={{ margin: 0 }}>定期扫描</label>
          <label className="switch">
            <input type="checkbox" checked={!!cfg?.scan_enabled} onChange={e => setCfg({ ...cfg, scan_enabled: e.target.checked })} />
            <span className="slider"></span>
          </label>
        </div>

        <div className="field">
          <label>扫描间隔（分钟）</label>
          <input type="number" min="1" max="1440" value={cfg?.scan_interval_min ?? 60}
            onChange={e => setCfg({ ...cfg, scan_interval_min: parseInt(e.target.value) || 60 })} />
        </div>

        <div className="drawer-actions">
          <button className="btn" onClick={handleScan}>立即扫描</button>
          <button className="btn primary" onClick={handleSave}>保存</button>
        </div>
        <div className="drawer-status">{status}</div>
      </aside>
    </>
  );
}

// ===================================================================
// 主应用
// ===================================================================
export default function App() {
  const [data, setData] = useState({});
  const [activeTab, setActiveTab] = useState("ti");
  const [playing, setPlaying] = useState(true);
  const timerRef = useRef(null);
  const tabs = ["ti", "luo", "heng", "yu", "huo"];

  // 加载数据
  const loadData = useCallback(() => {
    invoke("get_vault_analytics")
      .then(d => setData(d))
      .catch(() => {});
  }, []);

  useEffect(() => { loadData(); }, [loadData]);
  useEffect(() => { const t = setInterval(loadData, 60000); return () => clearInterval(t); }, [loadData]);

  // 轮播自动播放
  useEffect(() => {
    if (playing) {
      timerRef.current = setInterval(() => {
        setActiveTab(prev => {
          const idx = tabs.indexOf(prev);
          return tabs[(idx + 1) % tabs.length];
        });
      }, 6000);
    }
    return () => { if (timerRef.current) clearInterval(timerRef.current); };
  }, [playing]);

  // 拖拽/滚轮
  const handleWheel = useCallback((e) => {
    if (e.deltaX) {
      const idx = tabs.indexOf(activeTab);
      setActiveTab(tabs[(idx + Math.sign(e.deltaX) + tabs.length) % tabs.length]);
    }
  }, [activeTab]);

  const [drawerOpen, setDrawerOpen] = useState(false);

  return (
    <>
      {/* 背景层 */}
      <div className="void-bg" aria-hidden="true"></div>
      <StarField />
      <div className="grid-floor" aria-hidden="true"></div>
      <div className="scan" aria-hidden="true"></div>

      {/* 主舞台 */}
      <div className="stage">
        {/* 顶栏 */}
        <header className="masthead">
          <div className="brand">
            <span className="brand-sigil" aria-hidden="true">
              <svg viewBox="0 0 40 40" width="38" height="38">
                <circle cx="20" cy="20" r="17" fill="none" stroke="var(--c-qing)" strokeWidth="1" opacity="0.9" />
                <circle cx="20" cy="20" r="12" fill="none" stroke="var(--c-jin)" strokeWidth="0.5" opacity="0.5" strokeDasharray="2 3" />
                <path d="M20,4 a16,16 0 0 1 0,32 a8,8 0 0 1 0,-16 a8,8 0 0 0 0,-16 z" fill="var(--c-qing)" opacity="0.85" />
                <circle cx="20" cy="12" r="2.4" fill="var(--void-0)" />
                <circle cx="20" cy="28" r="2.4" fill="var(--c-qing)" />
              </svg>
            </span>
            <div className="brand-text">
              <h1>知微</h1>
              <p className="brand-sub">太虚道枢 · 体络衡域活</p>
            </div>
          </div>
          <div className="status-strip" id="status-strip">
            <span className="status-led"></span>
            <span className="status-word">{data.state_word || "自运转"}</span>
            <span className="status-sep">·</span>
            <span id="st-projects">{(data.note_count || 0) + " 笔记"}</span>
            <span className="status-sep">·</span>
            <span id="st-nodes">{(data.total_wikilinks || 0) + " 链接"}</span>
          </div>
          <button className="taiji-entry" onClick={() => setDrawerOpen(true)} title="设置工作空间 / 阈值 / vault / 扫描">
            <svg className="taiji-mini" viewBox="0 0 100 100" aria-hidden="true">
              <circle cx="50" cy="50" r="46" fill="var(--c-qing)" opacity="0.9" />
              <path d="M50,4 a46,46 0 0 1 0,92 a23,23 0 0 1 0,-46 a23,23 0 0 0 0,-46 z" fill="var(--c-zi)" />
              <circle cx="50" cy="27" r="7.5" fill="var(--c-zi)" />
              <circle cx="50" cy="73" r="7.5" fill="var(--c-qing)" />
              <circle cx="50" cy="50" r="46" fill="none" stroke="var(--hair-strong)" strokeWidth="1.5" />
            </svg>
            <span className="taiji-label">道枢</span>
          </button>
        </header>

        {/* 太虚道场 */}
        <div className="cyber-space" id="cyber-space" onWheel={handleWheel}
          onMouseEnter={() => setPlaying(false)}
          onMouseLeave={() => setPlaying(true)}>
          <div className="space-3d" id="space-3d">
            <div className="rig" id="rig">
              <Dais activeTab={activeTab} onSelect={setActiveTab} counts={{
                ti: data.note_count || 0,
                luo: data.total_wikilinks || 0,
                heng: data.recently_modified || 0,
                yu: (data.mocs || []).length || 0,
                huo: (data.recent_notes || []).length || 0,
              }} />
              <div className="beams" id="beams" aria-hidden="true"></div>
              <BoardCarousel data={data} activeTab={activeTab} setActiveTab={setActiveTab} />
            </div>
          </div>
        </div>

        {/* 轮播导航 */}
        <CarouselNav
          activeTab={activeTab}
          tabs={tabs}
          onPrev={() => { const idx = tabs.indexOf(activeTab); setActiveTab(tabs[(idx - 1 + tabs.length) % tabs.length]); }}
          onNext={() => { const idx = tabs.indexOf(activeTab); setActiveTab(tabs[(idx + 1) % tabs.length]); }}
          onSelect={setActiveTab}
          playing={playing}
          onTogglePlay={() => setPlaying(p => !p)}
        />

        </div>

      {/* 设置抽屉 */}
      <SettingsDrawer open={drawerOpen} onClose={() => setDrawerOpen(false)} />
    </>
  );
}