/**
 * Tauri invoke wrapper — 优雅降级。
 * 在纯浏览器预览（无 Tauri）下返回空数据，不抛异常。
 */
const hasTauri = !!(window.__TAURI__ && window.__TAURI__.core);

const invoke = hasTauri
  ? (cmd, args) => window.__TAURI__.core.invoke(cmd, args)
  : () => Promise.reject(new Error("NOT_TAURI"));

export { hasTauri, invoke };