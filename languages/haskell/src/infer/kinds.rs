//! Type operators, the kind `*`, and the literals and constructors of `DataKinds` in types
//! (ADR 0183, 0221). Kinds are read and not checked.

use super::families::{EQUAL, equality};
use super::{R, TyConv, TypeEntity, base_of, split_qual, text};
use crate::types::{
    Assoc, Dict, Fixity, FixityKey, OpFixity, Pred, Ty, fixity_of, fold_ops, tapps, tcon,
};
use mimoid_lang_common::ir::unescape_haskell_string;
use mimoid_lang_common::peghs::CstNode;

/// The class of the strings in types. The solver makes its dictionaries.
pub(crate) const KNOWN_SYMBOL: &str = "GHC.TypeLits.KnownSymbol";
/// The class of the numbers in types. The solver makes its dictionaries, too.
pub(crate) const KNOWN_NAT: &str = "GHC.TypeLits.KnownNat";
/// The class of the characters in types.
const KNOWN_CHAR: &str = "GHC.TypeLits.KnownChar";
/// The classes that take no instances in the source.
pub(super) const KNOWN_CLASSES: [&str; 3] = [KNOWN_SYMBOL, KNOWN_NAT, KNOWN_CHAR];

/// The type constructor that the string `s` is in a type: the string as Haskell shows it.
fn symbol_type(s: &[u32]) -> String {
    let mut out = "\"".to_owned();
    let mut after_number = false;
    for &c in s {
        match char::from_u32(c).filter(|c| matches!(c, ' '..='~')) {
            Some(c) => {
                if after_number && c.is_ascii_digit() {
                    out.push_str("\\&");
                }
                if matches!(c, '"' | '\\') {
                    out.push('\\');
                }
                out.push(c);
            }
            None => out.push_str(&format!("\\{c}")),
        }
        after_number = !matches!(c, 0x20..=0x7E);
    }
    out.push('"');
    out
}

/// The dictionary for the constraint `p` on a string or a number in a type.
pub(super) fn known_literal(p: &Pred) -> Option<Dict> {
    match &p.args[..] {
        [Ty::Con(c)] if p.class == KNOWN_SYMBOL => {
            let inner = c.strip_prefix('"')?.strip_suffix('"')?;
            unescape_haskell_string(inner).ok().map(Dict::Symbol)
        }
        [Ty::Con(c)] if p.class == KNOWN_NAT => c
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| Dict::Natural(c.clone())),
        _ => None,
    }
}

/// The type constructor that the number `raw` is in a type: its decimal digits.
fn natural_type(raw: &str) -> R<String> {
    let raw = raw.replace('_', "").to_ascii_lowercase();
    let (base, digits) = [("0x", 16), ("0o", 8), ("0b", 2)]
        .iter()
        .find_map(|(prefix, base)| Some((*base, raw.strip_prefix(prefix)?)))
        .unwrap_or((10, &raw));
    // The decimal digits, the last one first.
    let mut out = vec![0u32];
    for c in digits.chars() {
        let mut carry = c
            .to_digit(base)
            .ok_or_else(|| format!("'{raw}' is not a natural number in a type"))?;
        for d in &mut out {
            carry += *d * base;
            *d = carry % 10;
            carry /= 10;
        }
        while carry > 0 {
            out.push(carry % 10);
            carry /= 10;
        }
    }
    while out.len() > 1 && out.last() == Some(&0) {
        out.pop();
    }
    Ok(out.iter().rev().map(u32::to_string).collect())
}

/// The operands of type operators, by their fixities.
enum TypeTree<'a> {
    /// A type constructor or variable and its arguments.
    Atoms(Vec<&'a CstNode>),
    Op(String, Box<TypeTree<'a>>, Box<TypeTree<'a>>),
}

impl TyConv<'_, '_> {
    /// The operators of the type application `ta` and their operands. Nothing if it has none.
    fn type_tree<'a>(&self, ta: &'a CstNode) -> R<Option<TypeTree<'a>>> {
        let single = [ta];
        let parts: Vec<&CstNode> = match ta.child_rule("TypeOpApp") {
            Some(ops) => ops.children.iter().collect(),
            None => single.to_vec(),
        };
        let mut terms: Vec<Vec<&CstNode>> = vec![Vec::new()];
        let mut ops: Vec<String> = Vec::new();
        let star_is_op = !self.inf.extensions.is_on("StarIsType");
        for p in parts {
            if p.kind == "TypeOp" {
                ops.push(type_op_name(p));
                terms.push(Vec::new());
                continue;
            }
            let atoms = p.child_rules("TypeAtom");
            let count = atoms.len();
            for (i, a) in atoms.into_iter().enumerate() {
                if star_is_op && count > 1 && a.child_rule("TypeStar").is_some() {
                    if i == 0 || i + 1 == count {
                        return Err("the type operator '*' needs a type on each side".to_owned());
                    }
                    ops.push("*".to_owned());
                    terms.push(Vec::new());
                } else if let Some(t) = terms.last_mut() {
                    t.push(a);
                }
            }
        }
        if ops.is_empty() {
            return Ok(None);
        }
        let fixities = ops
            .iter()
            .map(|o| {
                let (prec, assoc) = self.type_fixity(o);
                OpFixity {
                    name: o.clone(),
                    prec,
                    assoc,
                }
            })
            .collect::<Vec<_>>();
        let terms = terms.into_iter().map(TypeTree::Atoms).collect();
        fold_ops(terms, &fixities, &mut |l, i, r| {
            Ok(TypeTree::Op(ops[i].clone(), Box::new(l), Box::new(r)))
        })
        .map(Some)
    }

    /// The operator that the type application `ta` applies last, or nothing if it has none.
    pub(super) fn last_operator(&self, ta: &CstNode) -> R<Option<String>> {
        Ok(match self.type_tree(ta)? {
            Some(TypeTree::Op(op, ..)) => Some(op),
            _ => None,
        })
    }

    /// The fixity of the type operator `op`: that of the declaration for its name in the module
    /// of the type.
    fn type_fixity(&self, op: &str) -> Fixity {
        if op == EQUAL {
            return (4, Assoc::Non);
        }
        let qual = match self.inf.lookup_type(op) {
            Ok(
                TypeEntity::Data { qual, .. }
                | TypeEntity::Synonym { qual, .. }
                | TypeEntity::Class { qual }
                | TypeEntity::Family { qual, .. },
            ) => qual,
            Err(_) => match self.constructor(op.trim_start_matches('\'')) {
                Ok((module, name)) => format!("{module}.{name}"),
                Err(_) => return (9, Assoc::Left),
            },
        };
        let module = split_qual(&qual).map_or("", |(m, _)| m).to_owned();
        let key = FixityKey::Global(module, base_of(&qual).to_owned());
        fixity_of(&self.inf.prog.fixities, &key)
    }

    fn tree_type(&mut self, t: &TypeTree) -> R<Ty> {
        match t {
            TypeTree::Atoms(atoms) => self.atoms_type(atoms),
            TypeTree::Op(op, l, r) => {
                let args = vec![self.tree_type(l)?, self.tree_type(r)?];
                self.no_quantified(&args)?;
                self.named_type(op, args)
            }
        }
    }

    /// The type constructor or the type variable `name` at `args`.
    pub(super) fn named_type(&mut self, name: &str, args: Vec<Ty>) -> R<Ty> {
        if name == EQUAL {
            return Err(format!(
                "the equality '{}' can only be a constraint",
                super::display_pred(&Pred {
                    class: name.to_owned(),
                    args
                })
            ));
        }
        if base_of(name).starts_with(|c: char| c.is_ascii_lowercase() || c == '_') {
            return Ok(tapps(self.var(name)?, args));
        }
        if let Some(ctor) = name.strip_prefix('\'') {
            return Ok(tapps(self.promoted(ctor)?, args));
        }
        self.con_app(name, args)
    }

    /// The type application `ta` with type operators, or nothing if it has none.
    pub(super) fn operator_type(&mut self, ta: &CstNode) -> R<Option<Ty>> {
        match self.type_tree(ta)? {
            Some(t) => self.tree_type(&t).map(Some),
            None => Ok(None),
        }
    }

    /// The constraint `ta` whose class is an operator among others, or nothing if it has none.
    pub(super) fn operator_constraint(&mut self, ta: &CstNode) -> R<Option<Pred>> {
        let Some(tree) = self.type_tree(ta)? else {
            return Ok(None);
        };
        let TypeTree::Op(op, l, r) = tree else {
            return Err("bad constraint".to_owned());
        };
        let (a, b) = (self.tree_type(&l)?, self.tree_type(&r)?);
        if op == EQUAL {
            return Ok(Some(equality(a, b)));
        }
        let class = self.inf.lookup_class(&op)?;
        self.inf.check_class_args(ta, &class, 2, &text(ta))?;
        Ok(Some(Pred {
            class,
            args: vec![a, b],
        }))
    }

    /// The type that an atom of a kind or of `DataKinds` is, or nothing for another atom.
    pub(super) fn kind_atom(&mut self, at: &CstNode) -> R<Option<Ty>> {
        if at.child_rule("TypeStar").is_some() {
            if !self.inf.extensions.is_on("StarIsType") {
                return self.con_app("*", Vec::new()).map(Some);
            }
            return Ok(Some(tcon("Data.Kind.Type")));
        }
        if let Some(s) = at.child_rule("StrLit") {
            return Ok(Some(tcon(&symbol_type(&crate::lower::str_lit_text(s)?))));
        }
        if let Some(n) = at.child_rule("IntLit") {
            return Ok(Some(tcon(&natural_type(&text(n))?)));
        }
        match at
            .child_rule("PromotedCon")
            .and_then(|p| p.child_rule("QConId"))
        {
            Some(c) => self.promoted(&text(c)).map(Some),
            None => Ok(None),
        }
    }

    /// The constructor `raw` as a type.
    pub(super) fn promoted(&self, raw: &str) -> R<Ty> {
        let (module, name) = self.constructor(raw)?;
        Ok(tcon(&format!("{module}.'{name}")))
    }

    /// The module and the name of the constructor `raw`. Synonyms and families are read before
    /// `lookup_ctor` knows the constructors of the module.
    fn constructor(&self, raw: &str) -> R<(String, String)> {
        if self.inf.own_ctors.contains(raw) {
            return Ok((self.inf.module.clone(), raw.to_owned()));
        }
        let c = self.inf.lookup_ctor(raw)?;
        Ok((c.module.clone(), c.name.clone()))
    }
}

/// The name of a `TypeOp`: an operator, or a name between backticks.
pub(crate) fn type_op_name(op: &CstNode) -> String {
    text(op).trim_matches('`').trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_have_one_name_for_each_value() {
        for (raw, name) in [
            ("0", "0"),
            ("007", "7"),
            ("0xff", "255"),
            ("0b1_0", "2"),
            (
                "340282366920938463463374607431768211456",
                "340282366920938463463374607431768211456",
            ),
            (
                "0x100000000000000000000000000000000",
                "340282366920938463463374607431768211456",
            ),
        ] {
            assert_eq!(natural_type(raw).as_deref(), Ok(name));
        }
        for s in ["", "a.b", "\"\\", "\u{e9}1", "\n\u{1f600}x"] {
            let s: Vec<u32> = s.chars().map(u32::from).collect();
            let p = Pred::new(KNOWN_SYMBOL, tcon(&symbol_type(&s)));
            assert_eq!(known_literal(&p), Some(Dict::Symbol(s)));
        }
        assert_eq!(symbol_type(&[0xE9, 0x31]), "\"\\233\\&1\"");
    }
}
