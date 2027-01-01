//! `foreign import` and `foreign export` (ADR 0184): the declarations, the types that can be
//! passed to C, and the C that passes them.
//!
//! An import becomes a host effect whose name is also the name of a generated C function.
//! That function takes the arguments as 64-bit integers, converts them to C types, and calls
//! the C function. A pointer takes two of them, a byte array and an offset, so that the array
//! is alive for the whole call.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use mimoid_lang_common::peghs::CstNode;

use crate::infer::{Program, text, top_decls};
use crate::types::Ty;

/// The C side of a program with `foreign` declarations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HaskellFfi {
    /// The C translation units to compile and link with the artifact, with their names.
    pub c_sources: Vec<(String, String)>,
    pub imports: Vec<ForeignImport>,
    pub exports: Vec<ForeignExport>,
    /// The first declaration outside the library, for messages: `foreign import c_open`.
    pub first_decl: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignImport {
    /// The name in `host_effects`, and of the generated C function.
    pub op: String,
    pub entity: ForeignEntity,
    pub params: Vec<CAbiType>,
    pub result: Option<CAbiType>,
}

impl ForeignImport {
    /// Whether it calls [`FFI_RUNTIME_C`], which does not touch the saved `errno`.
    fn is_runtime(&self) -> bool {
        matches!(&self.entity, ForeignEntity::Call { name } if name.starts_with("mimoid_ffi_"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForeignEntity {
    Call {
        name: String,
    },
    CapiCall {
        header: Option<String>,
        name: String,
    },
    CapiValue {
        header: Option<String>,
        name: String,
    },
    Address {
        header: Option<String>,
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignExport {
    pub c_name: String,
    pub core_symbol: String,
    pub params: Vec<CAbiType>,
    pub result: Option<CAbiType>,
}

/// C types as spelled in the generated source, e.g. `size_t` or `const char *`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CAbiType {
    pub spelling: String,
    pub class: CAbiClass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CAbiClass {
    Signed,
    Unsigned,
    Float32,
    Float64,
    Pointer,
    Bool,
    /// A Haskell value of any type, which only the runtime of the library takes.
    Value,
}

/// The runtime that the library modules call when a program has `foreign` declarations.
pub const FFI_RUNTIME_C: &str = include_str!("ffi_runtime.c");

/// The name CPP defines in the library when the program has `foreign` declarations.
pub const FFI_CPP_NAME: &str = "MIMOID_FFI";

// ---------------------------------------------------------------------------
// Declarations
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImportDecl<'a> {
    pub name: String,
    pub entity: ForeignEntity,
    /// The declaration uses `capi`, so its C includes the header.
    pub capi: bool,
    pub ty: &'a CstNode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExportDecl<'a> {
    pub name: String,
    pub c_name: String,
    pub ty: &'a CstNode,
}

pub(crate) fn has_foreign_decls(root: &CstNode) -> bool {
    top_decls(root)
        .iter()
        .any(|td| td.child_rule("ForeignDecl").is_some())
}

fn foreign_rules<'a>(root: &'a CstNode, rule: &str) -> Vec<&'a CstNode> {
    top_decls(root)
        .into_iter()
        .filter_map(|td| td.child_rule("ForeignDecl")?.child_rule(rule))
        .collect()
}

fn unsupported(kind: &str, what: &str) -> String {
    format!("foreign {kind} \"{what}\" is not supported (ADR 0184)")
}

fn check_call_conv(d: &CstNode, kind: &str) -> Result<String, String> {
    let conv = d.child_rule("CallConv").map(text).unwrap_or_default();
    match (kind, conv.as_str()) {
        (_, "ccall") | ("import", "capi") => Ok(conv),
        _ => Err(unsupported(kind, &conv)),
    }
}

/// The declared name, the entity string if there is one, and the type.
fn parts<'a>(d: &'a CstNode, kind: &str) -> Result<(String, Option<String>, &'a CstNode), String> {
    let name = d
        .child_rule("VarName")
        .map(text)
        .ok_or_else(|| format!("bad foreign {kind}"))?;
    let entity = d
        .child_rule("StrLit")
        .map(|s| text(s).trim_matches('"').trim().to_owned())
        .filter(|s| !s.is_empty());
    let ty = d
        .child_rule("TypeExpr")
        .ok_or_else(|| format!("foreign {kind} {name}: no type"))?;
    Ok((name, entity, ty))
}

pub(crate) fn import_decls(root: &CstNode) -> Result<Vec<ImportDecl<'_>>, String> {
    foreign_rules(root, "ForeignImport")
        .into_iter()
        .map(|d| {
            let conv = check_call_conv(d, "import")?;
            let (name, entity, ty) = parts(d, "import")?;
            let entity = entity.unwrap_or_else(|| name.clone());
            let capi = conv == "capi";
            let entity = parse_entity(&entity, &name, capi)?;
            Ok(ImportDecl {
                name,
                entity,
                capi,
                ty,
            })
        })
        .collect()
}

fn is_c_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `[static] [header.h] [value] [&][name]`
fn parse_entity(entity: &str, hs_name: &str, capi: bool) -> Result<ForeignEntity, String> {
    if matches!(entity, "wrapper" | "dynamic") {
        return Err(unsupported("import", entity));
    }
    let spaced = entity.replace('&', " & ");
    let mut words = spaced.split_whitespace().peekable();
    words.next_if_eq(&"static");
    let header = words.next_if(|w| w.ends_with(".h")).map(str::to_owned);
    let value = capi && words.next_if_eq(&"value").is_some();
    let address = words.next_if_eq(&"&").is_some();
    let name = words.next().unwrap_or(hs_name).to_owned();
    if words.next().is_some() || !is_c_name(&name) || (value && address) {
        return Err(format!(
            "foreign import {hs_name}: bad entity string \"{entity}\""
        ));
    }
    Ok(if address {
        ForeignEntity::Address { header, name }
    } else if value {
        ForeignEntity::CapiValue { header, name }
    } else if capi {
        ForeignEntity::CapiCall { header, name }
    } else {
        ForeignEntity::Call { name }
    })
}

pub(crate) fn export_decls(root: &CstNode) -> Result<Vec<ExportDecl<'_>>, String> {
    foreign_rules(root, "ForeignExport")
        .into_iter()
        .map(|d| {
            check_call_conv(d, "export")?;
            let (name, entity, ty) = parts(d, "export")?;
            let c_name = entity.unwrap_or_else(|| name.clone());
            if !is_c_name(&c_name) {
                return Err(format!(
                    "foreign export {name}: bad entity string \"{c_name}\""
                ));
            }
            Ok(ExportDecl { name, c_name, ty })
        })
        .collect()
}

pub(crate) const EXPORT_PREFIX: &str = "prim'export'";

/// The Haskell name that holds an exported function at its exported type. A user cannot
/// write it: [`crate::lower::check_reserved_names`] runs before it is added.
pub(crate) fn export_binding(c_name: &str) -> String {
    format!("{EXPORT_PREFIX}{c_name}")
}

/// The tokens of `node`, with a space after each.
fn spaced_tokens(node: &CstNode, out: &mut String) {
    if node.is_token {
        out.push_str(node.text.trim());
        out.push(' ');
    }
    for c in &node.children {
        spaced_tokens(c, out);
    }
}

/// Haskell source that gives every exported function a binding at its exported type, so that
/// the type inference checks the type and picks the instances.
pub(crate) fn export_bindings(root: &CstNode) -> Result<String, String> {
    let mut out = String::new();
    let mut names = BTreeSet::new();
    for d in export_decls(root)? {
        let binding = export_binding(&d.c_name);
        if !names.insert(binding.clone()) {
            return Err(format!("foreign export {} is defined twice", d.c_name));
        }
        let mut ty = String::new();
        spaced_tokens(d.ty, &mut ty);
        let _ = writeln!(out, "{binding} :: {ty}\n{binding} = {}", d.name);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// A Haskell type that can be passed to C.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Marshal {
    pub c: CAbiType,
    /// The newtype constructors around the value, from the outside.
    pub newtypes: Vec<(String, String)>,
}

/// The types with a representation of their own. The names are those of [`Ty::Con`].
fn base_type(name: &str) -> Option<(&'static str, CAbiClass)> {
    use CAbiClass::{Bool, Float32, Float64, Pointer, Signed, Unsigned};
    Some(match name {
        "Prelude.Int" | "Int" | "GHC.Exts.Int#" | "GHC.Int.Int64" => ("int64_t", Signed),
        "GHC.Int.Int8" => ("int8_t", Signed),
        "GHC.Int.Int16" => ("int16_t", Signed),
        "GHC.Int.Int32" => ("int32_t", Signed),
        "Prelude.Word" | "Word" | "GHC.Exts.Word#" | "GHC.Word.Word64" => ("uint64_t", Unsigned),
        "GHC.Word.Word8" => ("uint8_t", Unsigned),
        "GHC.Word.Word16" => ("uint16_t", Unsigned),
        "GHC.Word.Word32" => ("uint32_t", Unsigned),
        "Prelude.Double" | "Double" => ("double", Float64),
        "Prelude.Float" | "Float" => ("float", Float32),
        "Prelude.Bool" | "Bool" => ("uint8_t", Bool),
        "GHC.Exts.Addr#" => ("void *", Pointer),
        "GHC.Exts.Any" => ("int64_t", CAbiClass::Value),
        _ => return None,
    })
}

/// The C type of a library type, where it differs from the type inside its constructor.
fn c_spelling(name: &str) -> Option<&'static str> {
    if name == "GHC.Internal.CInt.CInt" {
        return Some("int");
    }
    Some(match name.strip_prefix("Foreign.C.Types.")? {
        "CChar" => "char",
        "CSChar" => "signed char",
        "CUChar" => "unsigned char",
        "CShort" => "short",
        "CUShort" => "unsigned short",
        "CInt" => "int",
        "CUInt" => "unsigned int",
        "CLong" => "long",
        "CULong" => "unsigned long",
        "CLLong" => "long long",
        "CULLong" => "unsigned long long",
        "CSize" => "size_t",
        "CPtrdiff" => "ptrdiff_t",
        "CWchar" => "wchar_t",
        "CBool" => "_Bool",
        "CIntPtr" => "intptr_t",
        "CUIntPtr" => "uintptr_t",
        _ => return None,
    })
}

/// How `ty` is passed to C. `None` for a type that cannot be passed.
pub(crate) fn marshal(prog: &Program, ty: &Ty) -> Option<Marshal> {
    let mut newtypes = Vec::new();
    let mut spelling: Option<String> = None;
    let mut cur = ty.clone();
    loop {
        let (head, args) = cur.spine();
        let Ty::Con(name) = head else { return None };
        if spelling.is_none() {
            spelling = c_spelling(name)
                .map(str::to_owned)
                .or_else(|| pointer_spelling(prog, name, &args));
        }
        if let Some((base, class)) = base_type(name) {
            return Some(Marshal {
                c: CAbiType {
                    spelling: spelling.unwrap_or_else(|| base.to_owned()),
                    class,
                },
                newtypes,
            });
        }
        let ci = prog
            .ctors
            .values()
            .find(|c| c.is_newtype && c.type_name == *name)?;
        let args: Vec<Ty> = args.into_iter().cloned().collect();
        let (inner, _) = split_arrow(&ci.scheme.ty)?;
        let inner = inner.map_gen(&|g| args.get(g as usize).cloned().unwrap_or(Ty::Gen(g)));
        newtypes.push((ci.module.clone(), ci.name.clone()));
        // A newtype that contains itself never reaches a base type.
        if newtypes.len() > 64 {
            return None;
        }
        cur = inner;
    }
}

fn pointer_spelling(prog: &Program, name: &str, args: &[&Ty]) -> Option<String> {
    let konst = match name {
        "GHC.Exts.Ptr" => "",
        "Foreign.C.ConstPtr.ConstPtr" => "const ",
        _ => return None,
    };
    let target = args
        .first()
        .and_then(|t| marshal(prog, t))
        .map_or_else(|| "void".to_owned(), |m| m.c.spelling);
    // `const` goes after a pointer and before anything else.
    let (left, sep) = match (konst.is_empty(), target.ends_with('*')) {
        (true, _) => (String::new(), ""),
        (false, true) => return Some(format!("{target} const *")),
        (false, false) => (konst.to_owned(), ""),
    };
    let space = if target.ends_with('*') { "" } else { " " };
    Some(format!("{left}{sep}{target}{space}*"))
}

fn split_arrow(ty: &Ty) -> Option<(&Ty, &Ty)> {
    if let Ty::App(f, res) = ty
        && let Ty::App(arr, arg) = f.as_ref()
        && matches!(arr.as_ref(), Ty::Con(c) if c == "->" || c == "Prelude.->")
    {
        return Some((arg, res));
    }
    None
}

/// The number of arguments of a declaration.
pub(crate) fn arity(ty: &Ty) -> usize {
    std::iter::successors(split_arrow(ty), |(_, res)| split_arrow(res)).count()
}

/// The type of a declaration, as C sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Signature {
    pub params: Vec<Marshal>,
    pub io: bool,
    pub result: Option<Marshal>,
}

/// `what` is the declaration for the message, such as `foreign import c_open`. Only the
/// library passes Haskell values.
pub(crate) fn signature(
    prog: &Program,
    ty: &Ty,
    what: &str,
    is_lib: bool,
) -> Result<Signature, String> {
    let pass = |t: &Ty| {
        let m = marshal(prog, t).filter(|m| is_lib || m.c.class != CAbiClass::Value);
        m.ok_or_else(|| {
            let shown = crate::infer::display_ty(t);
            format!("{what}: type {shown} cannot be passed to C (ADR 0184)")
        })
    };
    let mut params = Vec::new();
    let mut cur = ty;
    while let Some((arg, res)) = split_arrow(cur) {
        params.push(pass(arg)?);
        cur = res;
    }
    let (head, args) = cur.spine();
    let io = matches!(head, Ty::Con(c) if c == "IO" || c == "Prelude.IO");
    if let (true, [inner]) = (io, args.as_slice()) {
        cur = inner;
    }
    let result = match cur {
        Ty::Con(c) if c == "()" => None,
        t => Some(pass(t)?),
    };
    Ok(Signature { params, io, result })
}

// ---------------------------------------------------------------------------
// C
// ---------------------------------------------------------------------------

const C_PRELUDE: &str = "\
#include <stddef.h>
#include <stdint.h>
extern int mimoid_ffi_enter(void);
extern void mimoid_ffi_leave(int depth);
static inline void *mimoid_ffi_ptr(int64_t bytes, int64_t offset) {
    const uint8_t *cell = (const uint8_t *)(uintptr_t)bytes;
    if (*(const uint32_t *)(cell + 8) == 0) return (void *)(uintptr_t)offset;
    return (void *)(cell + 16 + offset);
}
static inline double mimoid_ffi_double(int64_t bits) {
    union { int64_t i; double d; } u;
    u.i = bits;
    return u.d;
}
static inline int64_t mimoid_ffi_bits(double d) {
    union { int64_t i; double d; } u;
    u.d = d;
    return u.i;
}
";

/// A prototype made from Haskell types has `char *` where C has `const char *`.
const NO_BUILTIN_WARNINGS: &str = "\
#if defined(__clang__)
#pragma clang diagnostic ignored \"-Wincompatible-library-redeclaration\"
#elif defined(__GNUC__)
#pragma GCC diagnostic ignored \"-Wbuiltin-declaration-mismatch\"
#endif
";

/// The number of 64-bit integers an argument takes.
const fn slots(c: CAbiClass) -> usize {
    match c {
        CAbiClass::Pointer => 2,
        _ => 1,
    }
}

/// The C expression of the argument in `argv[i]`.
fn from_slot(ty: &CAbiType, i: usize) -> String {
    let t = &ty.spelling;
    match ty.class {
        CAbiClass::Signed | CAbiClass::Unsigned | CAbiClass::Bool | CAbiClass::Value => {
            format!("({t})argv[{i}]")
        }
        CAbiClass::Float32 | CAbiClass::Float64 => format!("({t})mimoid_ffi_double(argv[{i}])"),
        CAbiClass::Pointer => format!("mimoid_ffi_ptr(argv[{i}], argv[{}])", i + 1),
    }
}

/// The 64-bit integer for the C value `e`.
fn to_slot(ty: &CAbiType, e: &str) -> String {
    let t = &ty.spelling;
    match ty.class {
        CAbiClass::Signed | CAbiClass::Value => format!("(int64_t)({t})({e})"),
        CAbiClass::Unsigned => format!("(int64_t)(uint64_t)({t})({e})"),
        CAbiClass::Bool => format!("(({e}) ? 1 : 0)"),
        CAbiClass::Float32 | CAbiClass::Float64 => {
            format!("mimoid_ffi_bits((double)({t})({e}))")
        }
        CAbiClass::Pointer => format!("(int64_t)(uintptr_t)({e})"),
    }
}

fn prototype_params(params: &[CAbiType]) -> String {
    if params.is_empty() {
        "void".to_owned()
    } else {
        let ts: Vec<&str> = params.iter().map(|p| p.spelling.as_str()).collect();
        ts.join(", ")
    }
}

fn result_spelling(result: Option<&CAbiType>) -> &str {
    result.map_or("void", |r| r.spelling.as_str())
}

fn import_function(imp: &ForeignImport) -> String {
    let mut args = Vec::new();
    let mut slot = 0;
    for p in &imp.params {
        args.push(from_slot(p, slot));
        slot += slots(p.class);
    }
    let call = |f: &str| format!("{f}({})", args.join(", "));
    let value = match &imp.entity {
        ForeignEntity::Call { name } | ForeignEntity::CapiCall { name, .. } => call(name),
        ForeignEntity::CapiValue { name, .. } => name.clone(),
        ForeignEntity::Address { name, .. } => format!("&{name}"),
    };
    let body = match &imp.result {
        None => format!("    {value};\n    int64_t result = 0;\n"),
        Some(r) => format!("    int64_t result = {};\n", to_slot(r, &value)),
    };
    if imp.is_runtime() {
        return format!(
            "int64_t {}(const int64_t *argv) {{\n    (void)argv;\n{body}    return result;\n}}\n",
            imp.op
        );
    }
    format!(
        "int64_t {}(const int64_t *argv) {{\n    (void)argv;\n    \
         int depth = mimoid_ffi_enter();\n{body}    mimoid_ffi_leave(depth);\n    \
         return result;\n}}\n",
        imp.op
    )
}

/// The C of the imports of one module, without its headers and prototypes.
fn import_unit(imports: &[&ForeignImport], head: &str) -> String {
    let mut out = format!("{head}{C_PRELUDE}");
    for i in imports {
        out.push_str(&import_function(i));
    }
    out
}

fn capi_unit(imports: &[&ForeignImport]) -> String {
    let mut headers: Vec<&str> = Vec::new();
    for i in imports {
        if let ForeignEntity::CapiCall { header, .. }
        | ForeignEntity::CapiValue { header, .. }
        | ForeignEntity::Address { header, .. } = &i.entity
            && let Some(h) = header
            && !headers.contains(&h.as_str())
        {
            headers.push(h);
        }
    }
    let head: String = headers
        .iter()
        .map(|h| format!("#include \"{h}\"\n"))
        .collect();
    import_unit(imports, &head)
}

fn ccall_unit(imports: &[&ForeignImport]) -> String {
    // Two declarations of one C function may give it different types, so each prototype is
    // in the scope of its own function.
    let mut out = format!("{NO_BUILTIN_WARNINGS}{C_PRELUDE}");
    for i in imports {
        let proto = match &i.entity {
            ForeignEntity::Call { name } => format!(
                "    extern {} {name}({});\n",
                result_spelling(i.result.as_ref()),
                prototype_params(&i.params)
            ),
            ForeignEntity::Address { name, .. } => format!("    extern char {name}[];\n"),
            _ => String::new(),
        };
        out.push_str(&import_function(i).replacen(
            "    (void)argv;\n",
            &format!("    (void)argv;\n{proto}"),
            1,
        ));
    }
    out
}

fn export_unit(exports: &[&ForeignExport]) -> String {
    let mut out = C_PRELUDE.to_owned();
    out.push_str("extern void mimoid_ffi_export_enter(void);\n");
    out.push_str("extern void mimoid_ffi_export_leave(void);\n");
    for e in exports {
        let n = e.params.len();
        let raw = if n == 0 {
            "void".to_owned()
        } else {
            vec!["int64_t"; n].join(", ")
        };
        let _ = writeln!(out, "extern int64_t {}({raw});", e.core_symbol);
        let params = if n == 0 {
            "void".to_owned()
        } else {
            let ps: Vec<String> = e
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| format!("{} a{i}", p.spelling))
                .collect();
            ps.join(", ")
        };
        let args: Vec<String> = e
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| to_slot(p, &format!("a{i}")))
            .collect();
        let ret = match &e.result {
            None => "    (void)result;\n".to_owned(),
            Some(r) => {
                let v = match r.class {
                    CAbiClass::Float32 | CAbiClass::Float64 => "mimoid_ffi_double(result)",
                    CAbiClass::Pointer => "(void *)(uintptr_t)result",
                    _ => "result",
                };
                let cast = if r.class == CAbiClass::Pointer {
                    String::new()
                } else {
                    format!("({})", r.spelling)
                };
                format!("    return {cast}{v};\n")
            }
        };
        let _ = write!(
            out,
            "{} {}({params}) {{\n    mimoid_ffi_export_enter();\n    \
             int64_t result = {}({});\n    mimoid_ffi_export_leave();\n{ret}}}\n",
            result_spelling(e.result.as_ref()),
            e.c_name,
            e.core_symbol,
            args.join(", ")
        );
    }
    out
}

/// A declaration with the module that has it.
pub(crate) struct InModule<T> {
    pub module: String,
    pub item: T,
}

/// Puts the C of the whole program together. `capi` tells which imports use `capi`.
pub(crate) fn build_ffi(
    imports: Vec<(InModule<ForeignImport>, bool)>,
    exports: Vec<InModule<ForeignExport>>,
    first_decl: String,
) -> HaskellFfi {
    let mut units: BTreeMap<(String, &str), String> = BTreeMap::new();
    let mut modules: Vec<&str> = imports.iter().map(|(i, _)| i.module.as_str()).collect();
    modules.extend(exports.iter().map(|e| e.module.as_str()));
    modules.sort_unstable();
    modules.dedup();
    for m in modules {
        let of = |want: bool| -> Vec<&ForeignImport> {
            imports
                .iter()
                .filter(|(i, capi)| i.module == m && *capi == want)
                .map(|(i, _)| &i.item)
                .collect()
        };
        let own: Vec<&ForeignExport> = exports
            .iter()
            .filter(|e| e.module == m)
            .map(|e| &e.item)
            .collect();
        let (capi, ccall) = (of(true), of(false));
        if !capi.is_empty() {
            units.insert((m.to_owned(), "capi"), capi_unit(&capi));
        }
        if !ccall.is_empty() {
            units.insert((m.to_owned(), "ccall"), ccall_unit(&ccall));
        }
        if !own.is_empty() {
            units.insert((m.to_owned(), "export"), export_unit(&own));
        }
    }
    let mut c_sources = vec![("mimoid_ffi.c".to_owned(), FFI_RUNTIME_C.to_owned())];
    c_sources.extend(
        units
            .into_iter()
            .map(|((m, kind), src)| (format!("{m}.{kind}.c"), src)),
    );
    HaskellFfi {
        c_sources,
        imports: imports.into_iter().map(|(i, _)| i.item).collect(),
        exports: exports.into_iter().map(|e| e.item).collect(),
        first_decl,
    }
}
