//! `deriving (Eq, Ord, Show)`: instance declarations generated as Haskell source and
//! appended to the module (ADR 0049).
//!
//! The generated code names the Prelude through the qualifier `MimoidDerive`, which the
//! inference brings into scope in every module, so that it works whatever the module
//! imports.

use crate::lower::{CborParserFn, parse_module, parse_module_with_parser};
use mimoid_lang_common::peghs::CstNode;

const P: &str = "MimoidDerive.";

struct DataShape {
    name: String,
    params: Vec<String>,
    ctors: Vec<(String, usize, Vec<String>)>,
}

fn text(n: &CstNode) -> String {
    n.collect_text().trim().to_owned()
}

fn shape(dd: &CstNode) -> Option<DataShape> {
    let name = text(dd.child_rule("ConId")?);
    let params = dd
        .child_rules("TyParam")
        .iter()
        .filter_map(|p| p.child_rule("VarId").map(text))
        .collect();
    let ctors = dd
        .child_rules("ConDef")
        .iter()
        .filter_map(|cd| {
            let c = text(cd.child_rule("ConId")?);
            let fds = cd.child_rules("FieldDecl");
            if fds.is_empty() {
                Some((c, cd.child_rules("ArgType").len(), Vec::new()))
            } else {
                let fields: Vec<String> = fds
                    .iter()
                    .flat_map(|fd| fd.child_rules("VarId"))
                    .map(text)
                    .collect();
                Some((c, fields.len(), fields))
            }
        })
        .collect();
    Some(DataShape {
        name,
        params,
        ctors,
    })
}

fn head(s: &DataShape, class: &str) -> String {
    let ctx: Vec<String> = s.params.iter().map(|p| format!("{P}{class} {p}")).collect();
    let ty = if s.params.is_empty() {
        s.name.clone()
    } else {
        format!("({} {})", s.name, s.params.join(" "))
    };
    if ctx.is_empty() {
        format!("instance {P}{class} {ty} where\n")
    } else {
        format!("instance ({}) => {P}{class} {ty} where\n", ctx.join(", "))
    }
}

fn pat(c: &str, n: usize, v: &str) -> String {
    if n == 0 {
        c.to_owned()
    } else {
        let vs: Vec<String> = (0..n).map(|i| format!("{v}{i}")).collect();
        format!("({c} {})", vs.join(" "))
    }
}

fn derive_eq(s: &DataShape) -> String {
    let mut out = head(s, "Eq");
    for (c, n, _) in &s.ctors {
        let body = if *n == 0 {
            format!("{P}True")
        } else {
            (0..*n)
                .map(|i| format!("(a{i} {P}== b{i})"))
                .collect::<Vec<_>>()
                .join(&format!(" {P}&& "))
        };
        out.push_str(&format!(
            "  (==) {} {} = {body}\n",
            pat(c, *n, "a"),
            pat(c, *n, "b")
        ));
    }
    if s.ctors.len() > 1 {
        out.push_str(&format!("  (==) _ _ = {P}False\n"));
    }
    out
}

fn derive_ord(s: &DataShape) -> String {
    let mut out = head(s, "Ord");
    for (c, n, _) in &s.ctors {
        let body = if *n == 0 {
            format!("{P}EQ")
        } else {
            (0..*n)
                .map(|i| format!("{P}compare a{i} b{i}"))
                .collect::<Vec<_>>()
                .join(&format!(" {P}<> "))
        };
        out.push_str(&format!(
            "  compare {} {} = {body}\n",
            pat(c, *n, "a"),
            pat(c, *n, "b")
        ));
    }
    if s.ctors.len() > 1 {
        out.push_str(&format!(
            "  compare x y = {P}compare (mimoidConIndex x) (mimoidConIndex y)\n    where\n"
        ));
        for (i, (c, n, _)) in s.ctors.iter().enumerate() {
            let wild = if *n == 0 {
                c.clone()
            } else {
                format!("({c}{})", " _".repeat(*n))
            };
            out.push_str(&format!("      mimoidConIndex {wild} = {i}\n"));
        }
    }
    out
}

fn derive_show(s: &DataShape) -> String {
    let mut out = head(s, "Show");
    for (c, n, fields) in &s.ctors {
        if *n == 0 {
            out.push_str(&format!("  showsPrec _ {c} = {P}showString \"{c}\"\n"));
        } else if !fields.is_empty() {
            let parts: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, f)| format!("{P}showString \"{f} = \" {P}. {P}showsPrec 0 a{i}"))
                .collect();
            out.push_str(&format!(
                "  showsPrec d {} = {P}showParen (d {P}>= 11) ({P}showString \"{c} {{\" {P}. {} {P}. {P}showChar '}}')\n",
                pat(c, *n, "a"),
                parts.join(&format!(" {P}. {P}showString \", \" {P}. "))
            ));
        } else {
            let parts: Vec<String> = (0..*n).map(|i| format!("{P}showsPrec 11 a{i}")).collect();
            out.push_str(&format!(
                "  showsPrec d {} = {P}showParen (d {P}>= 11) ({P}showString \"{c} \" {P}. {})\n",
                pat(c, *n, "a"),
                parts.join(&format!(" {P}. {P}showChar ' ' {P}. "))
            ));
        }
    }
    out
}

fn derive_enum(s: &DataShape) -> Result<String, String> {
    if s.ctors.is_empty() || s.ctors.iter().any(|(_, n, _)| *n != 0) {
        return Err(format!(
            "deriving Enum for '{}' is not supported (ADR 0049)",
            s.name
        ));
    }
    let ty = if s.params.is_empty() {
        s.name.clone()
    } else {
        format!("({} {})", s.name, s.params.join(" "))
    };
    let mut out = format!("instance {P}Enum {ty} where\n");
    for (i, (c, _, _)) in s.ctors.iter().enumerate() {
        out.push_str(&format!("  fromEnum {c} = {i}\n"));
    }
    for (i, (c, _, _)) in s.ctors.iter().enumerate() {
        out.push_str(&format!("  toEnum {i} = {c}\n"));
    }
    out.push_str(&format!(
        "  toEnum _ = {P}error \"toEnum: argument out of range\"\n"
    ));
    Ok(out)
}

fn derive_bounded(s: &DataShape) -> Result<String, String> {
    if s.ctors.is_empty() || s.ctors.iter().any(|(_, n, _)| *n != 0) {
        return Err(format!(
            "deriving Bounded for '{}' is not supported (ADR 0049)",
            s.name
        ));
    }
    let ty = if s.params.is_empty() {
        s.name.clone()
    } else {
        format!("({} {})", s.name, s.params.join(" "))
    };
    let first = &s.ctors.first().unwrap().0;
    let last = &s.ctors.last().unwrap().0;
    Ok(format!(
        "instance {P}Bounded {ty} where\n  minBound = {first}\n  maxBound = {last}\n"
    ))
}

fn shift(n: &mut CstNode, by: usize) {
    n.span.start.offset += by;
    n.span.end.offset += by;
    for c in &mut n.children {
        shift(c, by);
    }
}

/// The module with an instance declaration appended for each derived class.
pub fn derived_instances(root: &CstNode) -> Result<CstNode, String> {
    derived_instances_with(root, &mut parse_module)
}

/// The module with an instance declaration appended for each derived class,
/// parsing generated instance declarations through `parser`.
#[allow(clippy::type_complexity)]
pub fn derived_instances_with_parser(
    root: &CstNode,
    parser: &CborParserFn,
) -> Result<CstNode, String> {
    derived_instances_with(root, &mut |src| parse_module_with_parser(src, None, parser))
}

/// The module with an instance declaration appended for each derived class, and a binding for
/// each `foreign export` (ADR 0184), parsing the generated declarations through `parse_fn`.
pub fn derived_instances_with(
    root: &CstNode,
    parse_fn: &mut dyn FnMut(&str) -> Result<CstNode, String>,
) -> Result<CstNode, String> {
    let decls = crate::infer::top_decls(root);
    let mut src = String::new();
    for td in decls {
        let Some(dd) = td
            .child_rule("DataDecl")
            .or_else(|| td.child_rule("NewtypeDecl"))
        else {
            continue;
        };
        let is_newtype = td.child_rule("NewtypeDecl").is_some();
        let dvs = dd.child_rules("Deriving");
        if dvs.is_empty() {
            continue;
        }
        let s = shape(dd).ok_or("bad data declaration")?;
        for dv in dvs {
            let strat = dv.child_rule("DerivingStrategy").map(text);
            if strat.as_deref() == Some("anyclass") {
                return Err(format!(
                    "deriving anyclass for '{}' is not supported",
                    s.name
                ));
            }
            if strat.as_deref() == Some("newtype") && !is_newtype {
                return Err(format!(
                    "deriving newtype is only valid on newtype ('{}')",
                    s.name
                ));
            }
            for c in dv.child_rules("QConId") {
                let class = text(c);
                let class = crate::types::base_of(&class).to_owned();
                let code = match class.as_str() {
                    "Eq" => derive_eq(&s),
                    "Ord" => derive_ord(&s),
                    "Show" => derive_show(&s),
                    "Enum" => derive_enum(&s)?,
                    "Bounded" => derive_bounded(&s)?,
                    other => {
                        return Err(format!(
                            "deriving {other} for '{}' is not supported (ADR 0049)",
                            s.name
                        ));
                    }
                };
                src.push_str(&code);
            }
        }
    }
    src.push_str(&crate::ffi::export_bindings(root)?);
    let mut out = root.clone();
    if src.is_empty() {
        return Ok(out);
    }
    let mut gen_root = parse_fn(&src).map_err(|e| format!("derived instances: {e}\n{src}"))?;
    shift(&mut gen_root, root.span.end.offset + 1);
    let gen_decls: Vec<CstNode> = gen_root
        .child_rule("Block")
        .map(|b| {
            b.children
                .iter()
                .filter(|c| !c.is_token && c.kind == "TopDecl")
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    match out
        .children
        .iter_mut()
        .find(|c| !c.is_token && c.kind == "Block")
    {
        Some(b) => b.children.extend(gen_decls),
        None => return Err("derived instances need a module body".to_owned()),
    }
    Ok(out)
}
