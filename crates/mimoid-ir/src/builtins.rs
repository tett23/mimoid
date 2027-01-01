use std::collections::BTreeMap;

mod backend;
pub use backend::{
    ASSUME_FAIL_BUILTIN, BACKEND_BUILTINS, DIVISION_BY_ZERO_BUILTIN, FIXED_WIDTH_OVERFLOW_BUILTIN,
    INTEGER_OUT_OF_RANGE_BUILTIN, INVALID_CHAR_BUILTIN, MATCH_FAIL_BUILTIN,
    NUMERIC_OVERFLOW_BUILTIN, REINTERPRET_BUILTIN, UNSUPPORTED_BUILTIN, is_backend_builtin,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ValType {
    Scalar,
    HeapPtr,
    SmallInt,
    TaggedImm63,
    HostOpaque,
    Float64,
    Bytes,
    Simd128,
    Simd256,
    /// Internal identity witness for a polymorphic effect instance (root ADR 0456).
    EffectWitness,
    Unknown,
}

impl ValType {
    /// Returns `true` if a value of this type may reference a Perceus heap node at runtime.
    #[must_use]
    pub const fn may_be_heap_ptr(self) -> bool {
        matches!(
            self,
            Self::HeapPtr
                | Self::SmallInt
                | Self::HostOpaque
                | Self::Bytes
                | Self::EffectWitness
                | Self::Unknown
        )
    }

    /// Returns `true` if a constructor field of this type should be traced in `ptr_mask`.
    #[must_use]
    pub const fn trace_in_ptr_mask(self) -> bool {
        matches!(
            self,
            Self::HeapPtr
                | Self::SmallInt
                | Self::HostOpaque
                | Self::Bytes
                | Self::EffectWitness
                | Self::Unknown
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtorInfo {
    pub tag: u32,
    pub arity: usize,
    pub field_names: Vec<String>,
    pub field_types: Vec<ValType>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinKind {
    Div,
    Stub,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinFnInfo {
    pub arity: usize,
    pub kind: BuiltinKind,
}

pub fn insert_ctor(
    m: &mut BTreeMap<String, CtorInfo>,
    qualified: Option<&str>,
    name: &str,
    tag: u32,
    fields: &[&str],
    types: &[ValType],
) {
    debug_assert_eq!(fields.len(), types.len());
    let info = CtorInfo {
        tag,
        arity: fields.len(),
        field_names: fields.iter().map(|s| (*s).to_owned()).collect(),
        field_types: types.to_vec(),
    };
    if let Some(q) = qualified {
        m.insert(format!("{q}.{name}"), info.clone());
    }
    m.entry(name.to_owned()).or_insert(info);
}

pub fn default_ctors() -> BTreeMap<String, CtorInfo> {
    let mut m = BTreeMap::new();

    let reg_plain = |m: &mut BTreeMap<String, CtorInfo>, name: &str, tag: u32, fields: &[&str]| {
        let types = vec![ValType::Unknown; fields.len()];
        insert_ctor(m, None, name, tag, fields, &types);
    };

    // Language-neutral core primitives
    reg_plain(&mut m, "False", 0, &[]);
    reg_plain(&mut m, "True", 1, &[]);
    reg_plain(&mut m, "Unit", 0, &[]);
    reg_plain(&mut m, "Nil", 0, &[]);
    insert_ctor(
        &mut m,
        None,
        "Cons",
        1,
        &["head", "tail"],
        &[ValType::Unknown, ValType::HeapPtr],
    );
    reg_plain(&mut m, "Nothing", 0, &[]);
    insert_ctor(&mut m, None, "Just", 1, &["value"], &[ValType::Unknown]);
    insert_ctor(&mut m, None, "Left", 0, &["left"], &[ValType::Unknown]);
    insert_ctor(&mut m, None, "Right", 1, &["right"], &[ValType::Unknown]);

    m
}

pub fn default_builtins() -> BTreeMap<String, BuiltinFnInfo> {
    let mut m = BTreeMap::new();
    m.insert(
        "div".to_owned(),
        BuiltinFnInfo {
            arity: 2,
            kind: BuiltinKind::Div,
        },
    );
    m
}
