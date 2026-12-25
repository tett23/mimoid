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
    ("__numeric_overflow", 0),
    ("__division_by_zero", 0),
    ("__integer_out_of_range", 0),
    ("__fixed_width_overflow", 0),
    ("__invalid_char", 0),
    ("__unsupported", 0),
    ("__reinterpret", 1),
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
/// Builtin reached when an exact integer would exceed the limit; stops the program
/// (root ADR 0170).
pub const NUMERIC_OVERFLOW_BUILTIN: &str = "__numeric_overflow";
/// Builtin reached when a divisor is zero; stops the program (root ADR 0170).
pub const DIVISION_BY_ZERO_BUILTIN: &str = "__division_by_zero";
/// Builtin reached when an exact integer does not fit in 64 bits; stops the program
/// (root ADR 0170).
pub const INTEGER_OUT_OF_RANGE_BUILTIN: &str = "__integer_out_of_range";
/// Builtin reached when a fixed-width integer result does not fit its type; stops the program
/// (root ADR 0170).
pub const FIXED_WIDTH_OVERFLOW_BUILTIN: &str = "__fixed_width_overflow";
/// Builtin reached when a number is not a Unicode scalar value; stops the program
/// (root ADR 0191).
pub const INVALID_CHAR_BUILTIN: &str = "__invalid_char";
/// Builtin reached when the program needs something mimoid does not implement; stops the
/// program even if its value is unused (root ADR 0259).
pub const UNSUPPORTED_BUILTIN: &str = "__unsupported";
/// Builtin that returns its argument as a value of unknown type. The optimizer moves nothing that
/// it knows about the argument past it; the backend copies the value (root ADR 0253).
pub const REINTERPRET_BUILTIN: &str = "__reinterpret";
