//! `mimoid-ir`: IR, optimization passes, profiler, and shared compilation options.

pub mod builtins;
pub mod frontend_ir;
pub mod mcore;
pub mod mssa;
pub mod options;
pub mod profiler;
pub mod runtime;
pub mod sym;

pub use options::*;
