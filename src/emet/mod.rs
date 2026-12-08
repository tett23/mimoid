pub mod ast;
pub mod builtins;
pub mod lower;

pub use lower::{
    elaborate_and_optimize, lower_module_to_frontend_core, lower_modules_to_frontend_core,
};
