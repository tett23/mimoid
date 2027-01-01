//! Stock Data derivation (ADR 0341).

use super::{P, Stock, head, pat};
use std::fmt::Write as _;

pub(super) fn derive(t: &Stock<'_>) -> Result<String, String> {
    let shape = t.shape;
    if shape.ctors.is_empty() {
        return Err("deriving Data for an empty type is not supported".to_owned());
    }
    if shape.hash_shows.iter().flatten().any(Option::is_some) {
        return Err("deriving Data for unboxed fields is not supported".to_owned());
    }

    let mut code = head(shape, "Data");
    let descriptor = "descriptor";
    let mut constructors = Vec::new();
    let mut unfold = String::new();
    let mut to_constr = String::new();
    for (i, (name, arity, fields)) in shape.ctors.iter().enumerate() {
        let index = i + 1;
        let pattern = pat(name, *arity, "x");
        let fold = (0..*arity).fold(format!("z {name}"), |acc, field| {
            format!("k ({acc}) x{field}")
        });
        writeln!(code, "  gfoldl k z {pattern} = {fold}").unwrap();
        let unfold_expr = (0..*arity).fold(format!("z {name}"), |acc, _| format!("k ({acc})"));
        writeln!(unfold, "    {index} -> {unfold_expr}").unwrap();
        writeln!(
            to_constr,
            "  toConstr value@{} = {P}indexConstr ({P}dataTypeOf value) {index}",
            pat(name, *arity, "_field")
        )
        .unwrap();
        let source_name = name
            .strip_prefix('(')
            .and_then(|n| n.strip_suffix(')'))
            .unwrap_or(name);
        let fixity = if shape.infix[i].is_some() {
            "Infix"
        } else {
            "Prefix"
        };
        constructors.push(format!(
            "{P}mkConstrTag {descriptor} {source_name:?} {index} {fields:?} {P}{fixity}"
        ));
    }

    writeln!(code, "  gunfold k z c = case {P}constrIndex c of").unwrap();
    code.push_str(&unfold);
    writeln!(
        code,
        "    _ -> {P}error \"gunfold: invalid constructor index\""
    )
    .unwrap();
    code.push_str(&to_constr);
    let qualified_name = format!("{}.{}", t.module, shape.name);
    writeln!(
        code,
        "  dataTypeOf _ = let {descriptor} = {P}mkDataType {qualified_name:?} [{}] in {descriptor}",
        constructors.join(", ")
    )
    .unwrap();
    Ok(code)
}
