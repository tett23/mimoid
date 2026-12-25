//! The keys of the types (ADR 0324). `Box` and `Box<'T>` are two types, so the key of a type is
//! its name with the number of its parameters: `Box` and ``Box`1``.

use super::scopes::Usage;
use super::{LowerCtx, atomic_base_ident, atomic_simple_path, dot_target_name, error_at};
use mimoid_lang_common::names::{ExportedName, ModulePath, NameKind};
use mimoid_lang_common::peghs::CstNode;
use std::collections::BTreeSet;

pub(crate) fn type_key(name: &str, params: usize) -> String {
    match params {
        0 => name.to_owned(),
        n => format!("{name}`{n}"),
    }
}

/// The name in the key of a type.
pub(crate) fn plain_name(key: &str) -> &str {
    key.split('`').next().unwrap_or(key)
}

/// The name of the case `case` of the last type `name` that has it. It is for patterns only.
pub(crate) fn pattern_case(name: &str, case: &str) -> String {
    format!("{name}`.{case}")
}

/// `text` without the numbers of parameters in the keys of types, for messages.
pub(crate) fn without_counts(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let follows_name = out
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '\'');
        if c == '`' && follows_name && chars.peek().is_some_and(char::is_ascii_digit) {
            while chars.next_if(char::is_ascii_digit).is_some() {}
        } else {
            out.push(c);
        }
    }
    out
}

/// The type parameters of the declaration of a type with the name `head`.
pub(crate) fn type_parameters(head: &CstNode) -> Vec<String> {
    let mut own: Vec<String> = Vec::new();
    for v in head.find_all("Typar") {
        let v = v.collect_text();
        let v = v.trim().trim_start_matches(['\'', '^']);
        if !own.iter().any(|o| o == v) {
            own.push(v.to_owned());
        }
    }
    own
}

/// The name of the type `head` declares, with its modules, but without its parameters.
fn declared_name(head: &CstNode) -> Option<String> {
    let name = head
        .child_rule("LongIdentNoSp")
        .or_else(|| head.child_rule("LongIdent"))?;
    Some(name.collect_text().trim().to_owned())
}

/// The key of the type that a declaration with the name `head` declares or extends.
pub(crate) fn declared_key(head: &CstNode) -> Option<String> {
    let name = declared_name(head)?;
    let name = name.rsplit('.').next()?.trim();
    (!name.is_empty()).then(|| type_key(name, type_parameters(head).len()))
}

/// The number of the parts between commas in `text`, outside the brackets in it.
fn count_parts(text: &str) -> usize {
    let mut depth = 0;
    let mut commas = 0;
    let mut before = ' ';
    for c in text.chars() {
        match c {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' if before == '-' => {}
            '>' | ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => commas += 1,
            _ => {}
        }
        before = c;
    }
    commas + 1
}

/// The key of the type that `text` writes, with the modules before its name: ``M.Box`1`` for
/// `M.Box<int>` and `int M.Box`.
pub(crate) fn written_key(text: &str) -> String {
    let text = text.trim();
    let (path, params) = match text.split_once('<') {
        Some((path, rest)) if text.ends_with('>') => {
            (path, count_parts(rest.strip_suffix('>').unwrap_or(rest)))
        }
        _ => match text.rsplit_once(char::is_whitespace) {
            Some((args, path)) => {
                let args = args.trim();
                let inner = args.strip_prefix('(').and_then(|a| a.strip_suffix(')'));
                (path, inner.map_or(1, count_parts))
            }
            None => (text, 0),
        },
    };
    let path: Vec<&str> = path.split('.').map(str::trim).collect();
    type_key(&path.join("."), params)
}

fn written_count(args: &CstNode) -> usize {
    args.child_rule("TypeArgList")
        .map_or(0, |list| list.child_rules("TypeArg").len())
}

impl LowerCtx {
    /// The modules whose names need no qualifier, or the module `qualifier`.
    fn modules_in_scope(&self, qualifier: &[String]) -> Vec<ModulePath> {
        if qualifier.is_empty() {
            std::iter::once(self.module_path.clone())
                .chain(self.module_path.ancestors())
                .chain([ModulePath::default()])
                .flat_map(|m| {
                    let opened = self.auto_opened(&m);
                    std::iter::once(m).chain(opened)
                })
                .chain(self.opens.iter().cloned())
                .collect()
        } else {
            let module = self.resolve_module_ref(qualifier, false);
            module.into_iter().collect()
        }
    }

    /// The numbers of parameters of the types `name` in scope, or of those of the module
    /// `qualifier`.
    pub(super) fn type_counts(&self, qualifier: &[String], name: &str) -> BTreeSet<usize> {
        let count = |key: &String| match key.strip_prefix(name)? {
            "" => Some(0),
            rest => rest.strip_prefix('`')?.parse().ok(),
        };
        let of_module = |m: &ModulePath| -> Vec<usize> {
            if *m == self.module_path {
                self.type_infos.keys().filter_map(count).collect()
            } else {
                let entry = self.env.modules.get(m);
                let types = entry.into_iter().flat_map(|e| e.type_infos.keys());
                types.filter_map(count).collect()
            }
        };
        let modules = self.modules_in_scope(qualifier);
        modules.iter().flat_map(of_module).collect()
    }

    /// `path` with the key of the type in it, when an expression names a type with parameters
    /// without its arguments: a type without parameters comes first, and then the only one.
    /// The type is before the member or at the end.
    pub(super) fn with_type_key(&self, path: &[String]) -> Option<Vec<String>> {
        self.named_types(path)
            .into_iter()
            .find(|(_, counts)| !counts.is_empty())
            .and_then(|(at, counts)| match counts.first() {
                Some(&n) if n > 0 && counts.len() == 1 => {
                    let mut path = path.to_vec();
                    path[at] = type_key(&path[at], n);
                    Some(path)
                }
                _ => None,
            })
    }

    /// The places of `path` that can name a type, and the numbers of parameters of the types
    /// with that name.
    fn named_types(&self, path: &[String]) -> Vec<(usize, BTreeSet<usize>)> {
        [2, 1]
            .into_iter()
            .filter_map(|back| path.len().checked_sub(back))
            .map(|at| (at, self.type_counts(&path[..at], &path[at])))
            .collect()
    }

    /// The error at `node` for the name `path` of an expression that has no meaning.
    pub(super) fn unresolved(&self, node: &CstNode, path: &[String]) -> String {
        let types = self.named_types(path);
        let found = types.iter().find(|(_, counts)| !counts.is_empty());
        if let Some((at, counts)) = found
            && let Some(first) = counts.first().filter(|&&n| n > 0 && counts.len() > 1)
        {
            let name = path[..=*at].join(".");
            let args = vec!["_"; *first].join(", ");
            let hint = format!("write the type arguments, as in `{name}<{args}>`");
            return error_at(node, &format!("ambiguous type `{name}`: {hint}"));
        }
        if let Some(name) = path.last().filter(|_| self.is_in_two_files(path)) {
            let why = "two files of this module declare it";
            return error_at(node, &format!("ambiguous name `{name}`: {why}"));
        }
        super::unresolved_at(node, &path.join("."))
    }

    /// Whether the last name of `path` is that of two cases, which types of two files declare in
    /// one module.
    pub(super) fn is_in_two_files(&self, path: &[String]) -> bool {
        let Some((name, qualifier)) = path.split_last() else {
            return false;
        };
        let has_two_cases = |module: &ModulePath| {
            let names = self.env.names(module).unwrap_or_default();
            let is_case = |n: &&ExportedName| {
                n.name == *name && matches!(n.kind, NameKind::Constructor { .. })
            };
            let symbols = names.iter().filter(is_case).map(|n| n.symbol.as_str());
            symbols.collect::<BTreeSet<_>>().len() > 1
        };
        // The name before the case can be that of its type.
        let of_type = qualifier.split_last().map(|(_, module)| module);
        std::iter::once(qualifier)
            .chain(of_type)
            .any(|q| self.modules_in_scope(q).iter().any(has_two_cases))
    }

    /// The path `base.a.b` of the names in `postfixes`, which has the key of a type where the
    /// expression writes the arguments of the type.
    pub(crate) fn path_of_names(&self, base: String, postfixes: &[&CstNode]) -> Vec<String> {
        let mut path = vec![base];
        for postfix in postfixes {
            if let Some(target) = postfix.child_rule("DotTarget") {
                path.push(dot_target_name(target));
            } else if let Some(args) = postfix.child_rule("TypeArgsAdj") {
                self.write_count(&mut path, written_count(args));
            }
        }
        path
    }

    /// The path of names that `at` is, with the keys of [`LowerCtx::path_of_names`].
    pub(super) fn simple_path(&self, at: &CstNode) -> Option<Vec<String>> {
        atomic_simple_path(at)?;
        let base = atomic_base_ident(at.child_rule("AtomCore")?)?;
        Some(self.path_of_names(base, &at.child_rules("PostFix")))
    }

    /// Give the last name of `path` the key of the type with `params` parameters, unless it is
    /// the name of a function or a case with type arguments.
    fn write_count(&self, path: &mut [String], params: usize) {
        let Some((name, qualifier)) = path.split_last() else {
            return;
        };
        let counts = self.type_counts(qualifier, name);
        let is_other = || !counts.is_empty() && self.find_name(path, Usage::Expression).is_none();
        if counts.contains(&params) || is_other() {
            let key = type_key(name, params);
            if let Some(last) = path.last_mut() {
                *last = key;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_type_has_the_number_of_its_arguments() {
        for (text, key) in [
            ("Box", "Box"),
            ("Box<int>", "Box`1"),
            ("M.Pair<int, Map<string, int>>", "M.Pair`2"),
            ("Box<int -> int>", "Box`1"),
            ("int Box", "Box`1"),
            ("(int, string) N.Pair", "N.Pair`2"),
            ("Box<_>", "Box`1"),
        ] {
            assert_eq!(written_key(text), key);
        }
    }

    #[test]
    fn a_message_has_no_numbers_of_parameters() {
        let message = "unsupported `string` of the type `N.Box`1 int`: `1`";
        let expected = "unsupported `string` of the type `N.Box int`: `1`";
        assert_eq!(without_counts(message), expected);
    }
}
