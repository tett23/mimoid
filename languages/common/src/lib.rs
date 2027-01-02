//! Shared `libpeghs` (`peg-hs v0.1.0-rc10`) FFI, zero-dep CST helpers,
//! `FrontendCoreModule` builders, and CLI/harness runner for `languages/`.

pub mod ast_kit;
/// Test support shared with the root workspace.
#[doc(hidden)]
#[path = "../../../tests/support/busy_exe.rs"]
pub mod busy_exe;
pub mod cli;
pub mod early_return;
pub mod escape;
pub mod exact;
pub mod float_text;
pub mod harness;
pub mod hex_float;
pub mod infer;
pub mod ir;
pub mod labels;
pub mod lazy_value;
pub mod library_tree;
/// Test support shared with the root workspace.
#[doc(hidden)]
#[path = "../../../tests/support/memory_limit.rs"]
pub mod memory_limit;
pub mod names;
pub mod peghs;
pub mod read_number;
pub mod shortest;
pub mod single;
pub mod types;
pub mod utf16;
pub mod utf8;
pub mod width;
