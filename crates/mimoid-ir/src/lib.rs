//! `mimoid-ir`: IR, optimization passes, profiler, and shared compilation options.

pub mod builtins;
pub mod cycle_rt;
pub mod exact;
pub mod expr;
pub mod frontend_ir;
pub mod mcore;
pub mod mssa;
pub mod options;
pub mod profiler;
pub mod runtime;
pub mod sym;

pub use options::*;
pub use sym::{read_uleb128_u32_slice, tarjan_sccs};
