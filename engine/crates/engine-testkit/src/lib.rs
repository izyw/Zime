//! 测试工具库：对拍、回放、fuzz、基准的公共部分。
//!
//! 可执行程序（`src/bin/`）：
//! - `engine-oracle`：向现网 Zime 服务（librime 旧实现）取候选基线（临时，P3 退役）。
//! - `engine-replay`：旧基线（快照/管道）vs 新引擎对拍 + `.zscript` 会话脚本回放。
//! - `engine-bench`：内核延迟/内存基准与预算门禁（`--profile` 阶段耗时）。
//! - `engine-fuzz`：确定性随机事件序列 fuzz（api-v0 §8 不变量）。

pub mod script;
pub mod fuzz;
pub mod pipe;
