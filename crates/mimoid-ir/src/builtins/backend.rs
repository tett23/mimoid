//! Builtins the code generators implement (root ADR 0163).
//!
//! Kept apart from `builtins.rs`, which holds only language-neutral core primitives
//! (root ADR 0011).

/// `(name, argument count)` pairs that every code generator lowers. mSSA lowering rejects any
/// other `BuiltinCall` (root ADR 0163).
pub const BACKEND_BUILTINS: &[(&str, usize)] = &[
    ("List.length", 1),
    ("List.reverse", 1),
    ("List.range", 2),
    ("List.isEmpty", 1),
    ("String.length", 1),
    ("__match_fail", 0),
    ("__assume_fail", 0),
];

/// Returns `true` when `(name, arity)` is listed in [`BACKEND_BUILTINS`].
#[must_use]
pub fn is_backend_builtin(name: &str, arity: usize) -> bool {
    BACKEND_BUILTINS
        .iter()
        .any(|&(n, a)| n == name && a == arity)
}

/// Builtin reached when no pattern matches; stops the program (root ADR 0163).
pub const MATCH_FAIL_BUILTIN: &str = "__match_fail";
/// Builtin reached when an `assume` condition is false; stops the program (root ADR 0163).
pub const ASSUME_FAIL_BUILTIN: &str = "__assume_fail";
