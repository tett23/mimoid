//! `mimoid-wasm`: WebAssembly and Component Model backend for `mimoid`.

pub mod component;
pub mod wasm;
pub(crate) mod wasm_embed;

pub use mimoid_ir::TailCallMode;
