//! 后台调度器：基于 std 线程的定时器，到点触发扫描回调。
//!
//! 设计原则：本库**不**直接调用引擎（蒸馏/摄取），只负责「什么时候跑」。
//! 真正的扫描逻辑由宿主（Tauri 应用）通过 `on_tick` 回调注入，从而保证
//! 模块边界：调度器无业务逻辑，Tauri 持有引擎与状态。
//!
//! 使用 std::thread + Arc<Mutex> 而非 tokio，避免引入未缓存依赖，
//! 保证沙箱内 `cargo build` 可直接通过；Tauri 侧在其 tokio 运行时内
//! 调用本模块也完全兼容。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::config::Config;
use crate::error::Result;
use crate::status::PipelineStatus;

/// 扫描回调：由宿主注入，在每次定时触发时执行。
pub type TickFn = Arc<dyn Fn() + Send + Sync>;

/// 后台调度器。
pub struct Scheduler {
    config: Arc<Mutex<Config>>,
    status: Arc<Mutex<PipelineStatus>>,
    on_tick: Arc<Mutex<Option<TickFn>>>,
    running: Arc<AtomicBool>,
    handle: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl Scheduler {
    pub fn new(config: Arc<Mutex<Config>>, status: Arc<Mutex<PipelineStatus>>) -> Self {
        Self {
            config,
            status,
            on_tick: Arc::new(Mutex::new(None)),
            running: Arc::new(AtomicBool::new(false)),
            handle: Arc::new(Mutex::new(None)),
        }
    }

    /// 注入定时触发时要执行的回调。
    pub fn set_on_tick(&self, f: TickFn) {
        *self.on_tick.lock().unwrap() = Some(f);
    }

    /// 启动后台循环（幂等：已在跑则忽略）。
    pub fn start(&self) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let running = self.running.clone();
        let config = self.config.clone();
        let status = self.status.clone();
        let on_tick = self.on_tick.clone();

        let handle = thread::spawn(move || {
            while running.load(Ordering::SeqCst) {
                // 读取当前配置（支持热更新）
                let (enabled, interval_min) = {
                    let cfg = config.lock().unwrap();
                    (cfg.scan_enabled, cfg.scan_interval_min.max(1))
                };

                if !enabled {
                    // 未启用：短暂轮询，便于启用后尽快生效
                    thread::sleep(Duration::from_secs(5));
                    continue;
                }

                // 可中断地睡眠（每 1s 检查一次停止/配置变化）
                let total = Duration::from_secs(interval_min * 60);
                let mut elapsed = Duration::ZERO;
                while elapsed < total && running.load(Ordering::SeqCst) {
                    let step = Duration::from_secs(1);
                    thread::sleep(step);
                    elapsed += step;
                }
                if !running.load(Ordering::SeqCst) {
                    break;
                }

                // 执行回调
                if let Some(f) = on_tick.lock().unwrap().as_ref() {
                    f();
                }
                // 更新状态时间戳
                {
                    let mut st = status.lock().unwrap();
                    st.last_scan_at = Some(chrono::Utc::now());
                }
            }
        });
        *self.handle.lock().unwrap() = Some(handle);
    }

    /// 停止后台循环。
    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(h) = self.handle.lock().unwrap().take() {
            let _ = h.join();
        }
    }

    /// 是否正在运行。
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// 立即手动触发一次（供 `scan_now` 命令调用），不阻塞调度循环。
    pub fn trigger_now(&self) -> Result<()> {
        if let Some(f) = self.on_tick.lock().unwrap().as_ref() {
            f();
            let mut st = self.status.lock().unwrap();
            st.last_scan_at = Some(chrono::Utc::now());
        }
        Ok(())
    }
}
