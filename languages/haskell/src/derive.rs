//! `deriving (Eq, Ord, Show, Read)`: instance declarations generated as Haskell source and
//! appended to the module (ADR 0049).
//!
//! The generated code names the Prelude through the qualifier `MimoidDerive`, which the
//! inference brings into scope in every module, so that it works whatever the module
//! imports.

mod data;
mod functor;
mod generic;
pub(crate) mod standalone;

pub(crate) use functor::DERIVED_CONTEXT;

use crate::extensions::ExtensionSet;
use crate::infer::declared_fixities;
use crate::lower::{CborParserFn, parse_module, parse_module_with_parser};
use crate::normalize::INFIX_CON;
use crate::types::{Fixity, base_of};
use mimoid_lang_common::peghs::{CstNode, Pos, Span};
use std::collections::{BTreeMap, BTreeSet};

/// The qualifier of the names of the library in derived code.
pub(crate) const P: &str = "MimoidDerive.";

/// Marks the body of an instance from a standalone `deriving` (ADR 0221).
pub(crate) const STANDALONE: &str = "StandaloneDeriving";

/// Marks the body of an instance that has the methods of the type inside the newtype (ADR 0221).
pub(crate) const VIA_NEWTYPE: &str = "ViaNewtype";

/// Marks the body of an instance generated with `DeriveAnyClass` (ADR 0467).
pub(crate) const VIA_ANYCLASS: &str = "ViaAnyClass";

struct DataShape {
    name: String,
    params: Vec<String>,
    /// Each constructor and field as the source writes it before its arguments: an operator
    /// is in parentheses.
    ctors: Vec<(String, usize, Vec<String>)>,
    /// The fixity of each constructor that is declared infix.
    infix: Vec<Option<u8>>,
    /// For the fields of each constructor, the function that shows a field of an unboxed type.
    hash_shows: Vec<Vec<Option<&'static str>>>,
    /// The types of the fields, for the context of an instance of a type with parameters.
    field_types: Vec<String>,
}

/// The function of the Prelude that shows a value of the type constructor `con`, if that is
/// unboxed (ADR 0204).
fn hash_show(con: &str) -> Option<&'static str> {
    Some(match base_of(con) {
        "Int#" => "prim'showsIntHash",
        "Word#" => "prim'showsWordHash",
        "Char#" => "prim'showsCharHash",
        "Double#" => "prim'showsDoubleHash",
        "Float#" => "prim'showsFloatHash",
        _ => return None,
    })
}

fn text(n: &CstNode) -> String {
    n.collect_text().trim().to_owned()
}

/// `:+` as `(:+)`.
fn prefix_name(n: &CstNode) -> String {
    let name = text(n);
    if name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        name
    } else {
        format!("({name})")
    }
}

fn shape(
    dd: &CstNode,
    fixities: &BTreeMap<String, Fixity>,
    synonyms: &functor::Synonyms<'_>,
) -> Option<DataShape> {
    let name = prefix_name(dd.child_rule("ConId")?);
    let params: Vec<String> = dd
        .child_rules("TyParam")
        .iter()
        .filter_map(|p| p.child_rule("VarId").map(text))
        .collect();
    let ctors = dd
        .child_rules("ConDef")
        .iter()
        .filter_map(|cd| {
            let c = prefix_name(cd.child_rule("ConId")?);
            let fds = cd.child_rules("FieldDecl");
            if fds.is_empty() {
                Some((c, cd.child_rules("ArgType").len(), Vec::new()))
            } else {
                let fields: Vec<String> = fds
                    .iter()
                    .flat_map(|fd| fd.child_rules("VarId"))
                    .map(prefix_name)
                    .collect();
                Some((c, fields.len(), fields))
            }
        })
        .collect();
    let infix = dd
        .child_rules("ConDef")
        .iter()
        .map(|cd| {
            cd.child_rule(INFIX_CON)?;
            let fixity = fixities.get(&text(cd.child_rule("ConId")?));
            Some(fixity.map_or(9, |(prec, _)| *prec))
        })
        .collect();
    let hash_shows = dd
        .child_rules("ConDef")
        .iter()
        .map(|cd| {
            functor::field_constructors(cd, synonyms)
                .into_iter()
                .map(|con| hash_show(&con?))
                .collect()
        })
        .collect();
    let mut field_types = functor::field_sources(dd, &params, synonyms);
    field_types.retain(|t| hash_show(t).is_none());
    Some(DataShape {
        name,
        field_types,
        params,
        ctors,
        infix,
        hash_shows,
    })
}

/// Whether the constructor has a context or type variables that the data type does not have.
fn is_existential(cd: &CstNode) -> bool {
    fn vars(n: &CstNode, out: &mut BTreeSet<String>) {
        if n.kind == "TypeAtom"
            && let Some(v) = n.child_rule("VarId")
        {
            out.insert(text(v));
        }
        for c in n.children.iter().filter(|c| !c.is_token) {
            vars(c, out);
        }
    }
    let Some(result) = cd.child_rule("GadtResult") else {
        return cd.child_rule("Context").is_some() || cd.child_rule("Forall").is_some();
    };
    let (mut all, mut known) = (BTreeSet::new(), BTreeSet::new());
    vars(cd, &mut all);
    vars(result, &mut known);
    cd.child_rule("Context").is_some() || all != known
}

/// The type with its parameters.
fn applied(s: &DataShape) -> String {
    if s.params.is_empty() {
        s.name.clone()
    } else {
        format!("({} {})", s.name, s.params.join(" "))
    }
}

/// The first line of an instance. Its context has a constraint for each field and those of the
/// superclasses, which the inference simplifies (ADR 0221). An instance for a type without
/// parameters has no context: a field without an instance is an error in the methods.
fn head(s: &DataShape, class: &str) -> String {
    let ty = applied(s);
    if s.params.is_empty() {
        return format!("instance {P}{class} {ty} where\n");
    }
    let superclass = match class {
        "Ord" => Some("Eq"),
        "Ix" => Some("Ord"),
        _ => None,
    };
    let fields = s.field_types.iter().map(|t| format!("{P}{class} {t}"));
    let supers = superclass.map(|c| format!("{P}{c} {ty}"));
    let context: Vec<String> = fields.chain(supers).collect();
    format!(
        "instance ({}) => {P}{class} {ty} where\n",
        context.join(", ")
    )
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

/// The comparisons decide values with a NaN inside as GHC's do (ADR 0181): those of a newtype
/// are the ones of its field, and `<` of a type with at most three constructors is `compare`.
/// The other types, and those without fields, keep the defaults of the class.
fn derive_ord(s: &DataShape, is_newtype: bool) -> String {
    let mut out = head(s, "Ord");
    if let ([(c, 1, _)], true) = (&s.ctors[..], is_newtype) {
        for op in ["<", "<=", ">", ">="] {
            out.push_str(&format!("  ({op}) ({c} a) ({c} b) = a {P}{op} b\n"));
        }
    } else if s.ctors.len() <= 3 && s.ctors.iter().any(|(_, n, _)| *n > 0) {
        for (c, n, _) in &s.ctors {
            let body = match *n {
                0 => format!("{P}False"),
                n => (0..n - 1)
                    .rev()
                    .fold(format!("a{0} {P}< b{0}", n - 1), |rest, i| {
                        format!("{P}prim'lessThen ({P}compare a{i} b{i}) ({rest})")
                    }),
            };
            out.push_str(&format!(
                "  (<) {} {} = {body}\n",
                pat(c, *n, "a"),
                pat(c, *n, "b")
            ));
        }
        if s.ctors.len() > 1 {
            out.push_str(&format!("  (<) x y = {P}prim'isLess ({P}compare x y)\n"));
        }
        out.push_str(&format!(
            "  (>) x y = y {P}< x\n  (<=) x y = {P}not (y {P}< x)\n  (>=) x y = {P}not (x {P}< y)\n"
        ));
    }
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
    let ctors = s.ctors.iter().zip(&s.infix).zip(&s.hash_shows);
    for (((c, n, fields), infix), hash_shows) in ctors {
        let shown = c.replace('\\', "\\\\");
        let show = |i: usize, prec: u8| match hash_shows[i] {
            Some(f) => format!("{P}{f} a{i}"),
            None => format!("{P}showsPrec {prec} a{i}"),
        };
        if *n == 0 {
            out.push_str(&format!("  showsPrec _ {c} = {P}showString \"{shown}\"\n"));
        } else if let Some(prec) = infix {
            // `(:+)` is written `:+` between its arguments, and `C` in backquotes.
            let op = shown
                .strip_prefix('(')
                .and_then(|o| o.strip_suffix(')'))
                .map_or_else(|| format!("`{shown}`"), str::to_owned);
            let inner = prec + 1;
            out.push_str(&format!(
                "  showsPrec d {} = {P}showParen (d {P}>= {inner}) ({} {P}. {P}showString \" {op} \" {P}. {})\n",
                pat(c, *n, "a"),
                show(0, inner),
                show(1, inner),
            ));
        } else if !fields.is_empty() {
            let parts: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    let f = f.replace('\\', "\\\\");
                    format!("{P}showString \"{f} = \" {P}. {}", show(i, 0))
                })
                .collect();
            out.push_str(&format!(
                "  showsPrec d {} = {P}showParen (d {P}>= 11) ({P}showString \"{shown} {{\" {P}. {} {P}. {P}showChar '}}')\n",
                pat(c, *n, "a"),
                parts.join(&format!(" {P}. {P}showString \", \" {P}. "))
            ));
        } else {
            let parts: Vec<String> = (0..*n).map(|i| show(i, 11)).collect();
            out.push_str(&format!(
                "  showsPrec d {} = {P}showParen (d {P}>= 11) ({P}showString \"{shown} \" {P}. {})\n",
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
    let ty = applied(s);
    let mut out = format!("instance {P}Enum {ty} where\n");
    for (i, (c, _, _)) in s.ctors.iter().enumerate() {
        out.push_str(&format!("  fromEnum {c} = {i}\n"));
    }
    for (i, (c, _, _)) in s.ctors.iter().enumerate() {
        out.push_str(&format!("  toEnum {i} = {c}\n"));
    }
    // The messages of GHC 9.10.3 (ADR 0190, ADR 0297).
    let name = &s.name;
    let last = s.ctors.len() - 1;
    out.push_str(&format!(
        "  toEnum n = {P}error (({P}++) \"toEnum{{{name}}}: tag (\" \
         (({P}++) ({P}show n) \") is outside of enumeration's range (0,{last})\"))\n"
    ));
    let first = &s.ctors[0].0;
    let end = &s.ctors[s.ctors.len() - 1].0;
    out.push_str(&format!(
        "  enumFrom x = {P}enumFromTo x {end}\n  enumFromThen x y = {P}enumFromThenTo x y \
         (if ({P}>=) ({P}fromEnum y) ({P}fromEnum x) then {end} else {first})\n"
    ));
    let moves = [("succ", last, "last", "+ 1"), ("pred", 0, "first", "- 1")];
    for (method, end, which, step) in moves {
        let (end, _, _) = &s.ctors[end];
        let step = step.replacen(['+', '-'], &format!("{P}{}", &step[..1]), 1);
        out.push_str(&format!(
            "  {method} {end} = {P}error \"{method}{{{name}}}: tried to take `{method}' \
             of {which} tag in enumeration\"\n  {method} x = {P}toEnum ({P}fromEnum x {step})\n"
        ));
    }
    Ok(out)
}

fn derive_bounded(s: &DataShape) -> Result<String, String> {
    if let [(c, n @ 1.., _)] = &s.ctors[..] {
        let bound = |m: &str| format!("  {m} = {c}{}\n", format!(" {P}{m}").repeat(*n));
        return Ok(head(s, "Bounded") + &bound("minBound") + &bound("maxBound"));
    }
    if s.ctors.is_empty() || s.ctors.iter().any(|(_, n, _)| *n != 0) {
        return Err(format!(
            "deriving Bounded for '{}' is not supported (ADR 0049)",
            s.name
        ));
    }
    let ty = applied(s);
    let first = &s.ctors.first().unwrap().0;
    let last = &s.ctors.last().unwrap().0;
    Ok(format!(
        "instance {P}Bounded {ty} where\n  minBound = {first}\n  maxBound = {last}\n"
    ))
}

/// The tokens of a constructor before its arguments, as expressions that expect them: an operator is
/// in parentheses, and a name with hashes has a token for each.
fn con_tokens(name: &str) -> Vec<String> {
    let ident = |n: &str| format!("{P}expectP ({P}Ident \"{n}\")");
    let symbol = |n: &str| format!("{P}expectP ({P}Symbol \"{}\")", n.replace('\\', "\\\\"));
    let punc = |n: &str| format!("{P}expectP ({P}Punc \"{n}\")");
    match operator(name) {
        Some(op) => vec![punc("("), symbol(op), punc(")")],
        None => match bare_name(name).strip_suffix('#') {
            Some(n) => vec![ident(n), symbol("#")],
            None => vec![ident(bare_name(name))],
        },
    }
}

/// `:+` of `(:+)`. A name that starts with a letter outside ASCII is in parentheses too.
fn operator(name: &str) -> Option<&str> {
    let op = name.strip_prefix('(')?.strip_suffix(')')?;
    (!op.starts_with(|c: char| c.is_alphabetic() || c == '_')).then_some(op)
}

/// The name without the parentheses of [`prefix_name`].
fn bare_name(name: &str) -> &str {
    name.strip_prefix('(')
        .and_then(|n| n.strip_suffix(')'))
        .unwrap_or(name)
}

/// The instance of `Read`, as `GHC.Tc.Deriv.Generate` of GHC 9.10.3 writes it (ADR 0197). The
/// inference brings the names of `GHC.Internal.Read` into scope for it.
fn derive_read(s: &DataShape) -> Result<String, String> {
    if s.hash_shows.iter().flatten().any(Option::is_some) {
        return Err(format!(
            "cannot derive Read for '{}': a field has an unboxed type",
            s.name
        ));
    }
    let nullary: Vec<&str> = s
        .ctors
        .iter()
        .filter(|(_, n, _)| *n == 0)
        .map(|(c, _, _)| c.as_str())
        .collect();
    let mut alternatives = Vec::new();
    match nullary[..] {
        [] => {}
        [c] => alternatives.push(format!(
            "{} {P}>> {P}return {c}",
            con_tokens(c).join(&format!(" {P}>> "))
        )),
        _ => {
            let names: Vec<String> = nullary
                .iter()
                .map(|c| {
                    let name = bare_name(c).replace('\\', "\\\\");
                    format!("(\"{name}\", {P}return {c})")
                })
                .collect();
            alternatives.push(format!("{P}choose [{}]", names.join(", ")));
        }
    }
    for ((c, n, fields), infix) in s.ctors.iter().zip(&s.infix) {
        if *n == 0 {
            continue;
        }
        let token = |t: &str| format!("{P}expectP ({P}Punc \"{t}\") {P}>> ");
        let argument = |i: usize| format!("{P}step {P}readPrec {P}>>= \\a{i} -> ");
        let prefix = || {
            con_tokens(c)
                .iter()
                .map(|t| format!("{t} {P}>> "))
                .collect::<String>()
        };
        let mut code = String::new();
        let prec = if let Some(prec) = infix {
            code.push_str(&argument(0));
            if let Some(op) = operator(c) {
                let op = op.replace('\\', "\\\\");
                code.push_str(&format!("{P}expectP ({P}Symbol \"{op}\") {P}>> "));
            } else {
                code.push_str(&(token("`") + &prefix() + &token("`")));
            }
            code.push_str(&argument(1));
            *prec
        } else if fields.is_empty() {
            code.push_str(&prefix());
            (0..*n).for_each(|i| code.push_str(&argument(i)));
            10
        } else {
            code.push_str(&(prefix() + &token("{")));
            for (i, f) in fields.iter().enumerate() {
                if i > 0 {
                    code.push_str(&token(","));
                }
                let (read, name) = match (operator(f), f.strip_suffix('#')) {
                    (Some(op), _) => ("readSymField", op.replace('\\', "\\\\")),
                    (None, Some(name)) => ("readFieldHash", name.to_owned()),
                    (None, None) => ("readField", bare_name(f).to_owned()),
                };
                code.push_str(&format!(
                    "{P}{read} \"{name}\" ({P}reset {P}readPrec) {P}>>= \\a{i} -> "
                ));
            }
            code.push_str(&token("}"));
            11
        };
        let args: String = (0..*n).map(|i| format!(" a{i}")).collect();
        code.push_str(&format!("{P}return ({c}{args})"));
        alternatives.push(format!("{P}prec {prec} ({code})"));
    }
    let body = alternatives
        .into_iter()
        .rev()
        .reduce(|rest, a| format!("({P}+++) ({a}) ({rest})"))
        .unwrap_or_else(|| format!("{P}pfail"));
    Ok(format!(
        "{}  readPrec = {P}parens ({body})\n{READ_LISTS}",
        head(s, "Read")
    ))
}

const READ_LISTS: &str = "  readListPrec = MimoidDerive.readListPrecDefault\n  readList = MimoidDerive.readListDefault\n";

/// The instance of `Ix` for an enumeration or a type with one constructor, as in chapter 11 of
/// the Haskell 2010 report. The inference brings the names of `Data.Ix` into scope for it.
fn derive_ix(s: &DataShape, is_newtype: bool) -> Result<String, String> {
    let is_enum = !s.ctors.is_empty() && s.ctors.iter().all(|(_, n, _)| *n == 0);
    let mut out = head(s, "Ix");
    if is_enum {
        let mut positions = String::from("    where\n");
        for (i, (c, _, _)) in s.ctors.iter().enumerate() {
            positions.push_str(&format!("      mimoidConIndex {c} = {i} :: {P}Int\n"));
        }
        let all: Vec<&str> = s.ctors.iter().map(|(c, _, _)| c.as_str()).collect();
        out.push_str(&format!(
            "  range b = {P}filter ({P}inRange b) [{}]\n",
            all.join(", ")
        ));
        out.push_str(&format!(
            "  unsafeIndex (l, _) i = mimoidConIndex i {P}- mimoidConIndex l\n{positions}"
        ));
        out.push_str(&format!(
            "  inRange (l, u) i = mimoidConIndex l {P}<= mimoidConIndex i {P}&& mimoidConIndex i {P}<= mimoidConIndex u\n{positions}"
        ));
    } else if let [(c, n, _)] = s.ctors.as_slice() {
        let bounds = format!("({}, {})", pat(c, *n, "l"), pat(c, *n, "u"));
        let is = pat(c, *n, "i");
        let gens: Vec<String> = (0..*n)
            .map(|k| format!("i{k} <- {P}range (l{k}, u{k})"))
            .collect();
        out.push_str(&format!(
            "  range {bounds} = [{is} | {}]\n",
            gens.join(", ")
        ));
        let index = (1..*n).fold(format!("{P}unsafeIndex (l0, u0) i0"), |acc, k| {
            format!(
                "{P}unsafeIndex (l{k}, u{k}) i{k} {P}+ {P}unsafeRangeSize (l{k}, u{k}) {P}* ({acc})"
            )
        });
        out.push_str(&format!("  unsafeIndex {bounds} {is} = {index}\n"));
        let within: Vec<String> = (0..*n)
            .map(|k| format!("{P}inRange (l{k}, u{k}) i{k}"))
            .collect();
        out.push_str(&format!(
            "  inRange {bounds} {is} = {}\n",
            within.join(&format!(" {P}&& "))
        ));
    } else {
        return Err(format!(
            "deriving Ix for '{}' needs an enumeration or a single constructor",
            s.name
        ));
    }
    // The index of a newtype is that of its field, with its message (ADR 0297).
    out.push_str(&match s.ctors.as_slice() {
        [(c, _, _)] if is_newtype => {
            format!("  index ({c} l, {c} u) ({c} i) = {P}index (l, u) i\n")
        }
        _ => format!(
            "  index b i = if {P}inRange b i then {P}unsafeIndex b i else {P}error \"Error in array index\"\n"
        ),
    });
    Ok(out)
}

/// How an instance is derived.
enum Derived {
    /// The source of the instance.
    Code(String),
    /// The methods are those of the type inside the newtype.
    Newtype,
    /// An empty instance resolved through class defaults / `DefaultSignatures` (ADR 0467).
    AnyClass,
    Nothing,
}

/// What the generators read from the declaration of a type.
struct Stock<'a> {
    dd: &'a CstNode,
    shape: &'a DataShape,
    synonyms: &'a functor::Synonyms<'a>,
    fixities: &'a BTreeMap<String, Fixity>,
    /// The module that declares the type.
    module: &'a str,
    /// Whether the module has `StrictData`.
    strict_data: bool,
    /// Whether the deriving module has `DeriveAnyClass`.
    derive_any_class: bool,
    /// The arguments of the type in the head of a standalone declaration.
    args: Option<Vec<String>>,
}

const STOCK_CLASSES: &[&str] = &[
    "Bounded",
    "Data",
    "Enum",
    "Eq",
    "Foldable",
    "Functor",
    "Generic",
    "Generic1",
    "Ix",
    "Lift",
    "Ord",
    "Read",
    "Show",
    "Traversable",
    "Typeable",
];

/// Whether `deriving` with `strategy` takes the methods of the class `class`, an unqualified
/// name, from the type inside a newtype. The classes of which GHC does the same in another way
/// have code of their own. When `DeriveAnyClass` is on, non-stock classes choose `anyclass`
/// over `newtype` unless `newtype` strategy is explicit (ADR 0467).
pub(crate) fn uses_newtype(class: &str, strategy: Option<&str>, derive_any_class: bool) -> bool {
    const OWN_CODE: &[&str] = &[
        "Data",
        "Foldable",
        "Functor",
        "Generic",
        "Generic1",
        "Lift",
        "Read",
        "Show",
        "Traversable",
        "Typeable",
    ];
    match strategy {
        Some(s) => s == "newtype",
        None => !OWN_CODE.contains(&class) && (!derive_any_class || STOCK_CLASSES.contains(&class)),
    }
}

/// The instance of the class `class`, an unqualified name.
fn derive(class: &str, strategy: Option<&str>, t: &Stock<'_>) -> Result<Derived, String> {
    let s = t.shape;
    let is_newtype = t.dd.kind == "NewtypeDecl";
    match strategy {
        Some("anyclass") => {
            if !t.derive_any_class {
                return Err(format!(
                    "deriving anyclass for '{}' is not supported (enable DeriveAnyClass)",
                    s.name
                ));
            }
            return Ok(Derived::AnyClass);
        }
        Some("newtype") if !is_newtype => {
            return Err(format!(
                "deriving newtype is only valid on newtype ('{}')",
                s.name
            ));
        }
        _ => {}
    }
    match class {
        "Lift" => {
            return Err(
                "deriving Lift needs TemplateHaskell, which is not supported (ADR 0221)".to_owned(),
            );
        }
        "Generic1" if strategy == Some("newtype") => {
            return Err(format!(
                "deriving {class} is not supported (ADR 0221) with newtype strategy"
            ));
        }
        _ => {}
    }
    if is_newtype && uses_newtype(class, strategy, t.derive_any_class) {
        return Ok(Derived::Newtype);
    }
    Ok(Derived::Code(match class {
        "Eq" => derive_eq(s),
        "Ord" => derive_ord(s, is_newtype),
        "Show" => derive_show(s),
        "Read" => derive_read(s)?,
        "Enum" => derive_enum(s)?,
        "Bounded" => derive_bounded(s)?,
        "Ix" => derive_ix(s, is_newtype)?,
        "Functor" | "Foldable" | "Traversable" => functor::derive(class, t.dd, s, t.synonyms)?,
        "Generic" => generic::derive(t, false)?,
        "Generic1" => generic::derive(t, true)?,
        "Data" => data::derive(t)?,
        // Every type has the instance (ADR 0190).
        "Typeable" => return Ok(Derived::Nothing),
        other => {
            if strategy.is_none() && t.derive_any_class {
                return Ok(Derived::AnyClass);
            }
            return Err(format!(
                "deriving {other} for '{}' is not supported (ADR 0049)",
                s.name
            ));
        }
    }))
}

/// A node without text, which marks the node that it is in.
fn rule_node(kind: &str, span: Span) -> CstNode {
    CstNode {
        is_token: false,
        kind: kind.to_owned(),
        label: None,
        text: String::new(),
        span,
        children: Vec::new(),
    }
}

/// Names the context of a derived instance, which is not simple yet.
fn mark_context(d: &mut CstNode) {
    for body in d.children.iter_mut().flat_map(|c| &mut c.children) {
        if body.child_rule("QConId").is_none() {
            continue;
        }
        for c in body.children.iter_mut().filter(|c| !c.is_token) {
            if c.kind == "Context" {
                DERIVED_CONTEXT.clone_into(&mut c.kind);
            }
        }
    }
}

/// Marks the body of the instance `d` with `markers`.
fn mark_body(d: &mut CstNode, markers: &[&str]) {
    for body in d.children.iter_mut().flat_map(|c| &mut c.children) {
        if body.kind == "InstBody" {
            for marker in markers {
                body.children.push(rule_node(marker, body.span));
            }
        }
    }
}

/// The classes of a `deriving` clause, each with its arguments before the type.
pub(crate) fn derived_classes(dv: &CstNode) -> Vec<(&CstNode, Vec<&CstNode>)> {
    let mut out: Vec<(&CstNode, Vec<&CstNode>)> = Vec::new();
    for c in dv.children.iter().filter(|c| !c.is_token) {
        match (c.kind.as_str(), out.last_mut()) {
            ("QConId", _) => out.push((c, Vec::new())),
            ("TypeAtom", Some((_, args))) => args.push(c),
            _ => {}
        }
    }
    out
}

/// Errors in the generated `n` are reported at `at`. The offsets, which tell the nodes apart,
/// stay.
fn place_at(n: &mut CstNode, at: Pos) {
    for p in [&mut n.span.start, &mut n.span.end] {
        (p.line, p.column) = (at.line, at.column);
    }
    for c in &mut n.children {
        place_at(c, at);
    }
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
    add_derived_instances(root.clone(), &ExtensionSet::default(), parse_fn)
}

/// [`derived_instances_with`] without a copy of the module.
pub(crate) fn add_derived_instances(
    mut root: CstNode,
    extensions: &ExtensionSet,
    parse_fn: &mut dyn FnMut(&str) -> Result<CstNode, String>,
) -> Result<CstNode, String> {
    let strict_data = extensions.is_on("StrictData");
    let derive_any_class = extensions.is_on("DeriveAnyClass");
    let decls = crate::infer::top_decls(&root);
    let fixities: BTreeMap<String, Fixity> = declared_fixities(&decls).into_iter().collect();
    let module = crate::program::module_name(&root);
    let synonyms = functor::synonyms(&decls);
    let mut src = String::new();
    // The first line of the code of each class, with the place of the class in the source.
    let mut places: Vec<(usize, Pos)> = Vec::new();
    // The indexes in `places` of the instances with the methods of the type inside a newtype.
    let mut via_newtype = BTreeSet::new();
    // The indexes in `places` of the instances generated with `DeriveAnyClass`.
    let mut via_anyclass = BTreeSet::new();
    for td in decls {
        let Some(dd) = td
            .child_rule("DataDecl")
            .or_else(|| td.child_rule("NewtypeDecl"))
        else {
            continue;
        };
        let dvs = dd.child_rules("Deriving");
        if dvs.is_empty() {
            continue;
        }
        let s = shape(dd, &fixities, &synonyms).ok_or("bad data declaration")?;
        let constrained_ctor = dd
            .child_rules("ConDef")
            .into_iter()
            .find(|cd| is_existential(cd));
        let stock = Stock {
            dd,
            shape: &s,
            synonyms: &synonyms,
            fixities: &fixities,
            module: &module,
            strict_data,
            derive_any_class,
            args: None,
        };
        for dv in dvs {
            let strategy = dv.child_rule("DerivingStrategy").map(text);
            for (c, args) in derived_classes(dv) {
                let class = text(c);
                let derived = derive(base_of(&class), strategy.as_deref(), &stock)?;
                if let Some(cd) = constrained_ctor
                    && !matches!(derived, Derived::Nothing | Derived::AnyClass)
                {
                    return Err(format!(
                        "cannot derive an instance for '{}': the constructor '{}' has type variables or a context of its own",
                        s.name,
                        cd.child_rule("ConId").map(text).unwrap_or_default()
                    ));
                }
                let code = match derived {
                    Derived::Code(code) => code,
                    Derived::Newtype => {
                        via_newtype.insert(places.len());
                        let args: String = args.iter().map(|a| format!(" {}", text(a))).collect();
                        format!("instance {class}{args} {}\n", applied(&s))
                    }
                    Derived::AnyClass => {
                        via_anyclass.insert(places.len());
                        let args: String = args.iter().map(|a| format!(" {}", text(a))).collect();
                        format!("instance {class}{args} {}\n", applied(&s))
                    }
                    Derived::Nothing => continue,
                };
                if !args.is_empty()
                    && !via_newtype.contains(&places.len())
                    && !via_anyclass.contains(&places.len())
                {
                    return Err(format!("the class '{class}' has only one argument"));
                }
                places.push((src.lines().count() + 1, c.span.start));
                src.push_str(&code);
            }
        }
    }
    // Each exported function has a line for its type and one for its value.
    let exports = src.lines().count() + 1;
    for (i, d) in crate::ffi::export_decls(&root)?.iter().enumerate() {
        places.push((exports + 2 * i, d.ty.span.start));
    }
    src.push_str(&crate::ffi::export_bindings(&root)?);
    if src.is_empty() {
        return Ok(root);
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
                .map(|mut d| {
                    let line = d.span.start.line;
                    let class = places.iter().rposition(|(first, _)| *first <= line);
                    if let Some(i) = class {
                        place_at(&mut d, places[i].1);
                    }
                    mark_context(&mut d);
                    if class.is_some_and(|i| via_newtype.contains(&i)) {
                        mark_body(&mut d, &[DERIVED_CONTEXT, VIA_NEWTYPE]);
                    } else if class.is_some_and(|i| via_anyclass.contains(&i)) {
                        mark_body(&mut d, &[DERIVED_CONTEXT, VIA_ANYCLASS]);
                    }
                    d
                })
                .collect()
        })
        .unwrap_or_default();
    match root
        .children
        .iter_mut()
        .find(|c| !c.is_token && c.kind == "Block")
    {
        Some(b) => b.children.extend(gen_decls),
        None => return Err("derived instances need a module body".to_owned()),
    }
    Ok(root)
}
