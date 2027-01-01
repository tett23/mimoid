//! Expand closed polymorphic variant type patterns (ADR 0385 and ADR 0397).

use super::*;

pub(super) type VariantTags = BTreeMap<String, usize>;

enum RowField {
    Tag(String, usize),
    Include(String),
}

fn atomic_type(core: &CstNode) -> Option<&CstNode> {
    let core = only_rule(core)?;
    let function = only_rule(core)?;
    let tuple = only_rule(function).filter(|n| n.kind == "TupleType")?;
    let atom = only_rule(tuple).filter(|n| n.kind == "AtomicType")?;
    only_rule(atom)
}

fn include_type(inner: &CstNode) -> Option<RowField> {
    if inner.kind != "TypeLongident" || inner.child_rule("ModExtLongident").is_some() {
        return None;
    }
    let name = inner.collect_text().trim().to_owned();
    (!name.contains('.')).then_some(RowField::Include(name))
}

fn tag_field(field: &CstNode) -> Option<RowField> {
    let arity = field.child_rules("CoreTypeNoAttr").len();
    if arity > 1 || field.child_rule("Amp").is_some() {
        return None;
    }
    let label = field.child_rule("Tag")?.collect_text();
    let label = label.trim().trim_start_matches('`').trim_start().to_owned();
    Some(RowField::Tag(label, arity))
}

fn type_row(declaration: &CstNode) -> Option<Vec<RowField>> {
    let kind = declaration
        .child_rule("TypeKind")?
        .child_rule("NonEmptyTypeKind")?;
    let core = only_rule(kind).filter(|n| n.kind == "CoreType")?;
    let inner = atomic_type(core)?;
    if inner.kind == "TypeLongident" {
        return Some(vec![include_type(inner)?]);
    }
    let row = only_rule(inner).filter(|n| n.kind == "DelimitedTypeLocalOpen")?;
    row.child_rule("LB")?;
    let mut fields = row
        .child_rules("TagField")
        .into_iter()
        .map(tag_field)
        .collect::<Option<Vec<_>>>()?;
    let rows = row.child_rules("RowField").into_iter().chain(
        row.child_rule("RowFieldList")
            .into_iter()
            .flat_map(|tail| tail.child_rules("RowField")),
    );
    for field in rows {
        let inner = only_rule(field)?;
        fields.push(if inner.kind == "TagField" {
            tag_field(inner)?
        } else {
            include_type(atomic_type(inner)?)?
        });
    }
    Some(fields)
}

fn insert_tag(tags: &mut VariantTags, tag: String, arity: usize) -> Option<()> {
    match tags.entry(tag) {
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(arity);
            Some(())
        }
        std::collections::btree_map::Entry::Occupied(entry) => {
            (*entry.get() == arity).then_some(())
        }
    }
}

struct RowResolver<'a> {
    ctx: &'a LowerCtx,
    rows: BTreeMap<String, Option<Vec<RowField>>>,
    /// A provisional unknown entry also marks a declaration currently being expanded.
    resolved: BTreeMap<String, Option<VariantTags>>,
    recursive: bool,
}

impl RowResolver<'_> {
    fn resolve(&mut self, name: &str) -> Option<VariantTags> {
        if let Some(tags) = self.resolved.get(name) {
            return tags.clone();
        }
        self.resolved.insert(name.to_owned(), None);
        // Move this row out so recursive expansion can use the other rows.
        let fields = self.rows.get_mut(name)?.take()?;
        let tags = self.expand(fields);
        self.resolved.insert(name.to_owned(), tags.clone());
        tags
    }

    fn expand(&mut self, fields: Vec<RowField>) -> Option<VariantTags> {
        let mut tags = VariantTags::new();
        for field in fields {
            match field {
                RowField::Tag(label, arity) => insert_tag(&mut tags, label, arity)?,
                RowField::Include(name) => {
                    let included = if self.recursive && self.rows.contains_key(&name) {
                        self.resolve(&name)?
                    } else {
                        self.ctx.visible_variant_type(&name)?
                    };
                    for (label, arity) in included {
                        insert_tag(&mut tags, label, arity)?;
                    }
                }
            }
        }
        Some(tags)
    }
}

impl LowerCtx {
    fn visible_variant_type(&self, name: &str) -> Option<VariantTags> {
        self.frames
            .iter()
            .rev()
            .find_map(|frame| frame.variant_types.get(name))
            .cloned()
            .flatten()
    }

    pub(super) fn note_variant_types(&mut self, decls: &CstNode) {
        let rows: BTreeMap<_, _> = std::iter::once(decls)
            .chain(decls.child_rules("AndTypeDecl"))
            .filter_map(|decl| {
                let name = decl.child_rule("Lid")?.collect_text().trim().to_owned();
                Some((name, type_row(decl)))
            })
            .collect();
        let names: Vec<_> = rows.keys().cloned().collect();
        let mut resolver = RowResolver {
            ctx: self,
            rows,
            resolved: BTreeMap::new(),
            recursive: !decls.has_token("nonrec"),
        };
        for name in names {
            resolver.resolve(&name);
        }
        let bindings = resolver.resolved;
        Arc::make_mut(&mut self.frames)
            .last_mut()
            .expect("lowering always has a module frame")
            .variant_types
            .extend(bindings);
    }

    pub(super) fn lower_variant_type_pattern(&mut self, node: &CstNode) -> Pat {
        let tags = node
            .child_rule("TypeLongident")
            .and_then(|name| self.visible_variant_type(name.collect_text().trim()));
        let Some(tags) = tags else {
            return self.unknown_pat("polymorphic variant", node);
        };
        tags.into_iter()
            .map(|(label, arity)| {
                let (ctor, tag) = self.named_variant_constructor(&label, arity);
                Pat::Con {
                    ctor,
                    tag,
                    args: vec![Pat::Wild; arity],
                }
            })
            .reduce(|a, b| Pat::Or(Box::new(a), Box::new(b)))
            .unwrap_or_else(|| self.unknown_pat("polymorphic variant", node))
    }
}
