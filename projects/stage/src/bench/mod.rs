//! P8 性能与场景切换探测模块（stage 主二进制内部，不是库 API）。

mod frame;
mod metrics;
mod perf;
mod scene;
mod state;
mod stat;
mod switch;
mod switch_report;

pub use perf::run_bench;
pub use switch::run_switch_loop;
