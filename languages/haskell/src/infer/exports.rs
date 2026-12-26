//! What a module exports: its export list, resolved in its scope (ADR 0226).

use super::{
    CtorInfo, Infer, ModIface, ModSrc, PatSynInfo, R, TypeEntity, ValInfo, ValKind, at_place,
    export_set, is_class, is_library, listed_exports, name_of, place, same_val, split_fun, text,
    type_entity_id,
};
use super::{ExportItemSpec, SubSpec, is_conname};
use crate::types::{base_of, split_qual};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The scope that derived instances use. No source can name it.
const DERIVE_SCOPE: &str = "MimoidDerive.";

/// The entities in scope under any name, qualified or not, by the unqualified name.
struct InScope<'a> {
    values: BTreeMap<&'a str, Vec<&'a Arc<ValInfo>>>,
    ctors: BTreeMap<&'a str, Vec<&'a Arc<CtorInfo>>>,
    pat_syns: BTreeMap<&'a str, Vec<&'a PatSynInfo>>,
}

fn by_base_name<T>(scope: &BTreeMap<String, Vec<T>>) -> BTreeMap<&str, Vec<&T>> {
    let mut out: BTreeMap<&str, Vec<&T>> = BTreeMap::new();
    for (k, vs) in scope {
        if !k.starts_with(DERIVE_SCOPE) {
            out.entry(base_of(k)).or_default().extend(vs);
        }
    }
    out
}

fn same_ctor(a: &Arc<CtorInfo>, b: &Arc<CtorInfo>) -> bool {
    a.name == b.name && a.module == b.module && a.type_name == b.type_name
}

fn same_pat_syn(a: &PatSynInfo, b: &PatSynInfo) -> bool {
    a.name == b.name && a.module == b.module
}

fn conflict<T>(name: &str) -> R<T> {
    Err(format!("conflicting exports for '{name}'"))
}

/// The constructor that GHC gives a base library type and mimoid implements itself.
fn builtin_ctor(module: &str, ty: &str) -> Option<&'static str> {
    match (module, ty) {
        ("GHC.Exts", "Int") => Some("I#"),
        ("GHC.Exts", "Word") => Some("W#"),
        ("GHC.Exts", "Char") => Some("C#"),
        ("GHC.Exts", "Double") => Some("D#"),
        ("GHC.Exts", "Float") => Some("F#"),
        ("Data.ByteString.Internal", "ByteString") => Some("BS"),
        _ => None,
    }
}

/// The exports of a base library module that only the base library sees, because GHC does not
/// export them from that module (ADR 0197).
fn library_only(module: &str) -> &'static [&'static str] {
    match module {
        "Data.ByteString.Internal" => &[
            "Bytes",
            "BytesSlice",
            "createBytes",
            "createSlice",
            "pokeBytes",
            "copyRaw",
            "copySlice",
            "slice",
            "sameBytes",
            "compareSlices",
            "getByte",
            "setByte",
            "fillSlice",
            "createTrimmed",
            "readBounded",
            "readDigits",
            "toHostBytes",
            "fromHostBytes",
            "fromForeign",
            "fromBytes",
            "toBytes",
            "length",
            "unsafeIndex",
        ],
        "Data.ByteString.Builder.Internal" => &[
            "BEmpty",
            "BByte",
            "BWord16BE",
            "BWord32BE",
            "BWord64BE",
            "BSmall",
            "BBytes",
            "BAppend",
            "BStep",
            "charUtf8",
            "stringUtf8",
        ],
        "Data.Text.Array" => &["arrayOfBytes", "byteAt", "bytesOfArray"],
        "Data.Text.Encoding" => &[
            "decodeUtf8Pieces",
            "skipIncomplete",
            "builderLength",
            "stateBytes",
            "UtfKind",
            "character",
        ],
        "Data.Text.Internal" => &[
            "lengthBytes",
            "packChunk",
            "unpackOnto",
            "concatTexts",
            "decodeAt",
            "encodeChar",
            "fromUtf8Bytes",
            "intercalateTexts",
            "singleton",
            "slice",
            "unlinesTexts",
            "utf8Bytes",
        ],
        "Data.Text.Lazy.Builder" => &["number"],
        "Control.Exception" => IO_ERROR_TYPE,
        "System.IO.Error" => &IO_ERROR_TYPE[1..],
        "Control.Monad.State.Strict" => &["mapM", "mapM_", "when"],
        "Control.Monad.ST.Unsafe" => &["ST", "runST"],
        "Data.Array.Byte" => &["byteArrayFromList", "indexByteArray", "sizeofByteArray"],
        "Data.ByteString.Char8" => &["StrictByteString"],
        "Data.ByteString.Lazy.Char8" => &["LazyByteString"],
        "Foreign" | "Foreign.ForeignPtr" => &["unsafeForeignPtrToPtr"],
        "GHC.Exts" => &[
            "addrToInt#",
            "emptySlots#",
            "ffiUncaught#",
            "prim'latin1Bytes",
            "rawAddr#",
            "withinBytes#",
        ],
        "GHC.ForeignPtr" => &["FinalizedForeignPtr", "touchAddr#"],
        "GHC.IO.Encoding" => &["Prim'TextEncoding"],
        "Numeric" => &["intToDigit"],
        _ => &[],
    }
}

/// The type of `ioe_type` and its constructors, which GHC exports from `GHC.IO.Exception`.
const IO_ERROR_TYPE: &[&str] = &[
    "IOErrorType",
    "AlreadyExistsError",
    "AlreadyInUseError",
    "DoesNotExistError",
    "EOFError",
    "FullError",
    "IllegalOperation",
    "InappropriateType",
    "InvalidArgument",
    "OtherError",
    "PermissionError",
    "ResourceVanished",
    "UnsatisfiedConstraints",
    "UnsupportedOperation",
    "UserError",
];

/// The names of the Prelude that its export list does not have (ADR 0197).
fn prelude_library_only(iface: &ModIface, root: &CstNode) -> BTreeSet<String> {
    let mut public = BTreeSet::new();
    for item in listed_exports(root).unwrap_or_default() {
        if let ExportItemSpec::Entity(name, subs, _) = item {
            public.insert(name);
            public.extend(subs.into_iter().flat_map(|s| s.names));
        }
    }
    let own = iface.values.keys().chain(iface.types.keys());
    own.chain(iface.ctors.keys())
        .filter(|n| !public.contains(*n))
        .cloned()
        .collect()
}

fn add_name(names: &mut Vec<String>, name: &str) {
    if !names.iter().any(|n| n == name) {
        names.push(name.to_owned());
    }
}

impl Infer<'_> {
    fn in_scope(&self) -> InScope<'_> {
        let mut values = by_base_name(&self.scope.values);
        for (n, v) in &self.own_top {
            values.entry(n).or_default().push(v);
        }
        InScope {
            values,
            ctors: by_base_name(&self.scope.ctors),
            pat_syns: by_base_name(&self.scope.pat_syns),
        }
    }

    /// The constructors of a data type, in scope or not.
    fn ctors_of(&self, t: &TypeEntity) -> Vec<&Arc<CtorInfo>> {
        let TypeEntity::Data { qual, ctors, .. } = t else {
            return Vec::new();
        };
        let module = split_qual(qual).map_or("", |(m, _)| m);
        ctors
            .iter()
            .filter_map(|c| {
                if module == self.module {
                    let own = self.scope.ctors.get(c)?;
                    own.iter().find(|ci| ci.type_name == *qual)
                } else {
                    self.prog.ctors.get(&(module.to_owned(), c.clone()))
                }
            })
            .collect()
    }

    /// Whether `v` is the selector function of a field of the data type `qual`.
    fn is_field_of(&self, v: &Arc<ValInfo>, qual: &str) -> bool {
        let (args, _) = split_fun(&v.scheme.ty, 1);
        if args.first().and_then(|a| a.head_con()) != Some(qual) {
            return false;
        }
        let has_field = |c: &Arc<CtorInfo>| {
            c.module == v.module && c.type_name == qual && c.fields.contains(&v.name)
        };
        if v.module == self.module {
            self.scope.ctors.values().flatten().any(has_field)
        } else {
            let first = (v.module.clone(), String::new());
            self.prog
                .ctors
                .range(first..)
                .take_while(|((m, _), _)| *m == v.module)
                .any(|(_, c)| has_field(c))
        }
    }

    fn is_field(&self, v: &Arc<ValInfo>) -> bool {
        let (args, _) = split_fun(&v.scheme.ty, 1);
        args.first()
            .and_then(|a| a.head_con())
            .is_some_and(|qual| self.is_field_of(v, qual))
    }

    /// Whether `v` is a field of another type of the module that declares the type `qual`.
    /// The table of values has only the last field of a name.
    fn is_field_beside(&self, v: &Arc<ValInfo>, qual: &str) -> bool {
        split_qual(qual).is_some_and(|(m, _)| m == v.module) && self.is_field(v)
    }

    /// Two types can have a field of the same name (`DuplicateRecordFields`). The table keeps
    /// the later one.
    fn export_value(&self, iface: &mut ModIface, name: &str, v: &Arc<ValInfo>) -> R<()> {
        if let Some(old) = iface.values.get(name)
            && !same_val(old, v)
            && !self.is_field(old)
            && !self.is_field(v)
        {
            return conflict(name);
        }
        iface.values.insert(name.to_owned(), v.clone());
        Ok(())
    }

    fn export_ctor(iface: &mut ModIface, name: &str, c: &Arc<CtorInfo>) -> R<()> {
        if iface.ctors.get(name).is_some_and(|old| !same_ctor(old, c))
            || iface.pat_syns.contains_key(name)
        {
            return conflict(name);
        }
        iface.ctors.insert(name.to_owned(), c.clone());
        Ok(())
    }

    fn export_pat_syn(&self, iface: &mut ModIface, name: &str, p: &PatSynInfo) -> R<()> {
        if iface
            .pat_syns
            .get(name)
            .is_some_and(|old| !same_pat_syn(old, p))
            || iface.ctors.contains_key(name)
        {
            return conflict(name);
        }
        if p.module == self.module
            && let Some(builder) = self.own_top.get(&p.name)
        {
            iface.values.insert(name.to_owned(), builder.clone());
        }
        iface.pat_syns.insert(name.to_owned(), p.clone());
        Ok(())
    }

    fn export_type(
        iface: &mut ModIface,
        name: &str,
        t: &TypeEntity,
        subs: impl IntoIterator<Item = String>,
    ) -> R<()> {
        if iface
            .types
            .get(name)
            .is_some_and(|old| type_entity_id(old) != type_entity_id(t))
        {
            return conflict(name);
        }
        iface.types.insert(name.to_owned(), t.clone());
        let entry = iface.type_subs.entry(name.to_owned()).or_default();
        for s in subs {
            add_name(entry, &s);
        }
        Ok(())
    }

    /// Everything that this module defines.
    fn export_own(&self, iface: &mut ModIface) -> R<()> {
        for (n, v) in &self.own_top {
            self.export_value(iface, n, v)?;
        }
        for (n, ts) in &self.scope.types {
            if split_qual(n).is_some() {
                continue;
            }
            let own = ts.iter().find(|t| match t {
                TypeEntity::Data { qual, .. }
                | TypeEntity::Synonym { qual, .. }
                | TypeEntity::Family { qual, .. } => *qual == format!("{}.{n}", self.module),
                TypeEntity::Class { qual } => self.new_classes.contains_key(qual),
            });
            if let Some(t) = own {
                Self::export_type(iface, n, t, self.own_subs(n))?;
            }
        }
        for c in self.own_ctors() {
            Self::export_ctor(iface, &c.name, c)?;
        }
        for ps in &self.own_pat_syns {
            self.export_pat_syn(iface, &ps.name, ps)?;
        }
        Ok(())
    }

    fn own_ctors(&self) -> impl Iterator<Item = &Arc<CtorInfo>> {
        self.scope
            .ctors
            .iter()
            .filter(|(n, _)| split_qual(n).is_none())
            .flat_map(|(_, cs)| cs)
            .filter(|c| c.module == self.module)
    }

    /// The names that `T(..)` imports from a module that exports all its definitions.
    fn own_subs(&self, tname: &str) -> Vec<String> {
        let mut out = Vec::new();
        for c in self.own_ctors() {
            if base_of(&c.type_name) == tname {
                out.push(c.name.clone());
                out.extend(c.fields.clone());
            }
        }
        for ps in &self.own_pat_syns {
            let (_, res) = split_fun(&ps.scheme.ty, ps.params.len());
            if res.head_con().map(base_of) == Some(tname) {
                out.push(ps.name.clone());
                if ps.is_record {
                    out.extend(ps.params.clone());
                }
            }
        }
        if let Some(ci) = self.new_classes.get(&format!("{}.{tname}", self.module)) {
            out.extend(ci.methods.iter().map(|(n, _)| n.clone()));
            out.extend(self.associated_types(&ci.name).into_iter().map(|(n, _)| n));
        }
        out
    }

    /// `module M`: what is in scope both as `e` and as `M.e`.
    fn export_module(&self, target: &str, iface: &mut ModIface) -> R<()> {
        if target != self.module && !self.imported_quals.contains(target) {
            return Err(format!("unknown exported module '{target}'"));
        }
        if target == self.module {
            self.export_own(iface)?;
        }
        let prefix = format!("{target}.");
        let unqualified = |k: &str| -> Option<String> {
            let unq = k.strip_prefix(&prefix)?;
            split_qual(unq).is_none().then(|| unq.to_owned())
        };
        let value_in_both = |n: &str, v: &Arc<ValInfo>| {
            self.scope
                .values
                .get(n)
                .is_some_and(|vs| vs.iter().any(|u| same_val(u, v)))
        };
        let ctor_in_both = |n: &str, c: &Arc<CtorInfo>| {
            self.scope
                .ctors
                .get(n)
                .is_some_and(|cs| cs.iter().any(|u| same_ctor(u, c)))
        };
        for (k, vs) in &self.scope.values {
            let Some(n) = unqualified(k) else { continue };
            for v in vs.iter().filter(|v| value_in_both(&n, v)) {
                self.export_value(iface, &n, v)?;
            }
        }
        for (k, cs) in &self.scope.ctors {
            let Some(n) = unqualified(k) else { continue };
            for c in cs.iter().filter(|c| ctor_in_both(&n, c)) {
                Self::export_ctor(iface, &n, c)?;
            }
        }
        let pat_syn_in_both = |n: &str, p: &PatSynInfo| {
            let ps = self.scope.pat_syns.get(n);
            ps.is_some_and(|ps| ps.iter().any(|u| same_pat_syn(u, p)))
        };
        for (k, ps) in &self.scope.pat_syns {
            let Some(n) = unqualified(k) else { continue };
            for p in ps.iter().filter(|p| pat_syn_in_both(&n, p)) {
                self.export_pat_syn(iface, &n, p)?;
            }
        }
        // Whether the name `n`, which `module` bundled with a type, is in scope in both ways.
        let bundled_in_both = |n: &str, module: &str| {
            let q = format!("{target}.{n}");
            if is_conname(n) {
                let ps = self.scope.pat_syns.get(&q).into_iter().flatten();
                ps.filter(|p| p.module == module)
                    .any(|p| pat_syn_in_both(n, p))
            } else {
                let vs = self.scope.values.get(&q).into_iter().flatten();
                vs.filter(|v| v.module == module)
                    .any(|v| value_in_both(n, v))
            }
        };
        for (k, ts) in &self.scope.types {
            let Some(n) = unqualified(k) else { continue };
            let Some(unq) = self.scope.types.get(&n) else {
                continue;
            };
            for t in ts {
                if !unq.iter().any(|u| type_entity_id(u) == type_entity_id(t)) {
                    continue;
                }
                let subs = self.type_all_subs(t).into_iter().filter(|s| {
                    let q = format!("{target}.{s}");
                    if is_conname(s) {
                        let cs = self.scope.ctors.get(&q);
                        cs.is_some_and(|cs| cs.iter().any(|c| ctor_in_both(s, c)))
                    } else {
                        let vs = self.scope.values.get(&q);
                        vs.is_some_and(|vs| vs.iter().any(|v| value_in_both(s, v)))
                    }
                });
                let types = match t {
                    TypeEntity::Class { qual } => self.associated_types(qual),
                    _ => Vec::new(),
                };
                let types = types.into_iter().map(|(n, _)| n);
                let subs = subs.chain(types.filter(|n| {
                    let named = |k: &str| self.scope.types.contains_key(k);
                    named(n) && named(&format!("{target}.{n}"))
                }));
                let bundled = self.bundled.get(&type_entity_id(t));
                let bundled: Vec<String> = bundled
                    .into_iter()
                    .flatten()
                    .filter(|(s, module)| bundled_in_both(s, module))
                    .map(|(s, _)| s.clone())
                    .collect();
                Self::export_type(iface, &n, t, subs.chain(bundled.iter().cloned()))?;
                if !bundled.is_empty() {
                    let names = iface.bundled.entry(n.clone()).or_default();
                    for s in &bundled {
                        add_name(names, s);
                    }
                }
            }
        }
        Ok(())
    }

    /// The values that `raw` names. `R.f` in the module `R` is its own `f`.
    pub(super) fn values_named(&self, raw: &str) -> Vec<&Arc<ValInfo>> {
        let own = match split_qual(raw) {
            Some((q, base)) if q == self.module => self.own_value(base),
            Some(_) => None,
            None => self.own_value(raw),
        };
        let mut out: Vec<&Arc<ValInfo>> = own.into_iter().collect();
        for v in self.scope.values.get(raw).into_iter().flatten() {
            if !out.iter().any(|o| same_val(o, v)) {
                out.push(v);
            }
        }
        out
    }

    fn export_entity(
        &self,
        scope: &InScope,
        raw: &str,
        is_type: bool,
        subs: Option<SubSpec>,
        iface: &mut ModIface,
    ) -> R<()> {
        let name = base_of(raw);
        // An unqualified name in two modules picks the first one, as in an expression.
        let one = |found: usize| {
            if found > 1 && split_qual(raw).is_some() {
                return Err(format!("ambiguous exported name '{raw}'"));
            }
            Ok(())
        };
        if !is_type && !is_conname(raw) {
            let vs = self.values_named(raw);
            one(vs.len())?;
            let Some(v) = vs.first() else {
                return Err(format!("exported name '{raw}' is not in scope"));
            };
            return self.export_value(iface, name, v);
        }
        let t = match self.scope.types.get(raw).map(Vec::as_slice) {
            None | Some([]) => {
                return Err(format!("exported name '{raw}' is not in scope"));
            }
            Some(ts) if ts.len() > 1 && ts.iter().any(is_class) => {
                return Err(self.lookup_class(raw).unwrap_err());
            }
            Some(ts) => {
                one(ts.len())?;
                &ts[0]
            }
        };
        let mut chosen = Vec::new();
        if let Some(subs) = subs {
            if let Some(c) = builtin_ctor(&self.module, raw) {
                for ci in self.scope.ctors.get(c).into_iter().flatten().take(1) {
                    Self::export_ctor(iface, c, ci)?;
                }
                chosen.push(c.to_owned());
                // `BytesSlice`, which `library_only` hides.
                if self.module == "Data.ByteString.Internal" {
                    self.export_all_subs(scope, t, iface, &mut chosen)?;
                }
            } else {
                if subs.all {
                    self.export_all_subs(scope, t, iface, &mut chosen)?;
                }
                for s in &subs.names {
                    let mut bundled = Vec::new();
                    if !self.export_sub(scope, raw, t, s, iface, &mut bundled)? {
                        return Err(format!("exported name '{raw}({s})' is not in scope"));
                    }
                    add_name(&mut chosen, base_of(s));
                    for b in bundled {
                        add_name(iface.bundled.entry(name.to_owned()).or_default(), &b);
                    }
                }
            }
        }
        Self::export_type(iface, name, t, chosen)
    }

    /// `T(..)`: the constructors, fields and methods of `t` in scope under any name, and the
    /// pattern synonyms that the module of an import bundled with `t`.
    fn export_all_subs(
        &self,
        scope: &InScope,
        t: &TypeEntity,
        iface: &mut ModIface,
        chosen: &mut Vec<String>,
    ) -> R<()> {
        let ctors = self.ctors_of(t);
        for c in &ctors {
            let found = scope.ctors.get(c.name.as_str());
            if found.is_some_and(|cs| cs.iter().any(|x| same_ctor(x, c))) {
                Self::export_ctor(iface, &c.name, c)?;
                add_name(chosen, &c.name);
            }
        }
        let values = |n: &str| scope.values.get(n).into_iter().flatten().copied();
        if let TypeEntity::Data { qual, .. } = t {
            for f in ctors.iter().flat_map(|c| &c.fields) {
                let field = values(f).find(|v| self.is_field_of(v, qual));
                if let Some(v) = field {
                    self.export_value(iface, f, v)?;
                }
                if field.is_some() || values(f).any(|v| self.is_field_beside(v, qual)) {
                    add_name(chosen, f);
                }
            }
        }
        if let TypeEntity::Class { qual } = t {
            for (m, _) in &self.class_info(qual)?.methods {
                if let Some(v) = values(m).find(|v| is_method_of(v, qual)) {
                    self.export_value(iface, m, v)?;
                    add_name(chosen, m);
                }
            }
            for (n, family) in self.associated_types(qual) {
                Self::export_type(iface, &n, &family, [])?;
                add_name(chosen, &n);
            }
        }
        let base = match t {
            TypeEntity::Data { qual, .. }
            | TypeEntity::Synonym { qual, .. }
            | TypeEntity::Family { qual, .. }
            | TypeEntity::Class { qual } => base_of(qual),
        };
        for (n, module) in self.bundled.get(&type_entity_id(t)).into_iter().flatten() {
            if is_conname(n) {
                let ps = scope.pat_syns.get(n.as_str()).into_iter().flatten();
                let Some(ps) = ps.copied().find(|p| p.module == *module) else {
                    continue;
                };
                self.export_pat_syn(iface, n, ps)?;
            } else {
                let Some(v) = values(n).find(|v| v.module == *module) else {
                    continue;
                };
                self.export_value(iface, n, v)?;
            }
            add_name(chosen, n);
            add_name(iface.bundled.entry(base.to_owned()).or_default(), n);
        }
        Ok(())
    }

    /// `T(s)`. Returns whether `s` is a name of `t` in scope. `bundled` gets the names that
    /// belong to a pattern synonym.
    fn export_sub(
        &self,
        scope: &InScope,
        parent: &str,
        t: &TypeEntity,
        raw: &str,
        iface: &mut ModIface,
        bundled: &mut Vec<String>,
    ) -> R<bool> {
        let name = base_of(raw);
        let qualified = split_qual(raw).is_some();
        // Whether `t` can bundle a pattern synonym: its result has the type `t` or any type.
        let bundles = |p: &PatSynInfo| {
            let (_, res) = split_fun(&p.scheme.ty, p.params.len());
            match (t, res.head_con()) {
                (TypeEntity::Data { .. }, None) => true,
                (TypeEntity::Data { qual, .. }, Some(c)) => c == qual,
                _ => false,
            }
        };
        let cannot_bundle =
            || format!("pattern synonym '{raw}' cannot be exported with '{parent}'");
        if is_conname(raw) {
            if let TypeEntity::Class { qual } = t
                && let Some((_, family)) =
                    self.associated_types(qual).iter().find(|(n, _)| n == name)
            {
                Self::export_type(iface, name, family, [])?;
                return Ok(true);
            }
            let ctors: Vec<&Arc<CtorInfo>> = if qualified {
                self.scope.ctors.get(raw).into_iter().flatten().collect()
            } else {
                scope.ctors.get(name).cloned().unwrap_or_default()
            };
            if let TypeEntity::Data { qual, .. } = t
                && let Some(c) = ctors.iter().find(|c| c.type_name == *qual)
            {
                Self::export_ctor(iface, name, c)?;
                return Ok(true);
            }
            let pat_syns: Vec<&PatSynInfo> = if qualified {
                self.scope.pat_syns.get(raw).into_iter().flatten().collect()
            } else {
                scope.pat_syns.get(name).cloned().unwrap_or_default()
            };
            if pat_syns.is_empty() {
                return Ok(false);
            }
            let p = pat_syns.iter().find(|p| bundles(p));
            self.export_pat_syn(iface, name, p.ok_or_else(cannot_bundle)?)?;
            bundled.push(name.to_owned());
            return Ok(true);
        }
        let values: Vec<&Arc<ValInfo>> = if qualified {
            self.values_named(raw)
        } else {
            scope.values.get(name).cloned().unwrap_or_default()
        };
        let own = values.iter().find(|v| match t {
            TypeEntity::Data { qual, .. } => self.is_field_of(v, qual),
            TypeEntity::Class { qual } => is_method_of(v, qual),
            TypeEntity::Synonym { .. } | TypeEntity::Family { .. } => false,
        });
        if let Some(v) = own {
            self.export_value(iface, name, v)?;
            return Ok(true);
        }
        // `stimes` and `liftA2` are methods in GHC and functions in the library until ADR 0197.
        if is_library(&self.module)
            && matches!(t, TypeEntity::Class { .. })
            && let Some(v) = values.first()
        {
            self.export_value(iface, name, v)?;
            return Ok(true);
        }
        if self
            .ctors_of(t)
            .iter()
            .any(|c| c.fields.iter().any(|f| f == name))
            && matches!(t, TypeEntity::Data { qual, .. }
                if values.iter().any(|v| self.is_field_beside(v, qual)))
        {
            return Ok(true);
        }
        let mut found = false;
        for p in scope.pat_syns.values().flatten() {
            if !p.is_record || !p.params.iter().any(|f| f == name) {
                continue;
            }
            let Some(v) = values.iter().find(|v| v.module == p.module) else {
                continue;
            };
            found = true;
            if bundles(p) {
                self.export_value(iface, name, v)?;
                bundled.push(name.to_owned());
                return Ok(true);
            }
        }
        if found {
            Err(cannot_bundle())
        } else {
            Ok(false)
        }
    }

    /// `pattern P`: a pattern synonym or a constructor, without its type (ADR 0202).
    fn export_pattern(&self, raw: &str, iface: &mut ModIface) -> R<()> {
        let name = base_of(raw);
        if let Some(p) = self.lookup_pat_syn(raw) {
            self.export_pat_syn(iface, name, &p)
        } else if let Some(c) = self.scope.ctors.get(raw).and_then(|cs| cs.first()) {
            Self::export_ctor(iface, name, c)
        } else {
            Err(format!("exported name '{raw}' is not in scope"))
        }
    }

    /// The name and the place of the `main` that this module, which is `Main`, exports without
    /// a definition of its own.
    ///
    /// As in GHC, a module with an own `main` does not export it as `main` when an import brings
    /// another one into scope under that name, and an export list has to have the `main` in scope.
    pub(super) fn exported_main<'a>(&self, root: &'a CstNode) -> R<Option<(String, &'a CstNode)>> {
        let ambiguous = |node: &'a CstNode| {
            let found = self.values_named("main");
            if found.len() < 2 {
                return Ok(());
            }
            let modules: Vec<&str> = found.iter().map(|v| v.module.as_str()).collect();
            let modules = modules.join(", ");
            Err(at_place(
                place(node),
                &format!("ambiguous name 'main': defined in {modules}"),
            ))
        };
        let Some(list) = root.child_rule("ExportList") else {
            // A source without a header is `module Main (main) where`.
            if root.child_rule("ModId").is_some() {
                return Ok(None);
            }
            ambiguous(root)?;
            let imported = self.scope.values.contains_key("main");
            return Ok(imported.then(|| ("main".to_owned(), root)));
        };
        let mut own_module = false;
        for item in list.child_rules("ExportItem") {
            if let Some(target) = item.child_rule("ModId") {
                own_module |= text(target) == self.module;
                let name = format!("{}.main", text(target));
                let named = |n: &str| self.scope.values.get(n).into_iter().flatten();
                if named(&name).any(|v| named("main").any(|u| same_val(u, v))) {
                    return Ok(Some((name, target)));
                }
            } else if let Some(name) = item.child_rule("QName") {
                let raw = name_of(name);
                if raw == "main" {
                    ambiguous(name)?;
                }
                if base_of(&raw) == "main" {
                    return Ok(Some((raw, name)));
                }
            }
        }
        if own_module || self.values_named("main").is_empty() {
            return Ok(None);
        }
        Err(at_place(
            place(list),
            "the module 'Main' does not export its 'main'",
        ))
    }

    pub(super) fn interface(&self, m: &ModSrc) -> R<ModIface> {
        let mut iface = ModIface {
            name: self.module.clone(),
            ..ModIface::default()
        };
        let Some(items) = export_set(m.root) else {
            self.export_own(&mut iface)?;
            if m.is_lib && self.module == "Prelude" {
                iface.library_only = prelude_library_only(&iface, m.root);
            }
            return Ok(iface);
        };
        if m.is_lib {
            let hidden = library_only(&self.module).iter();
            iface.library_only = hidden.map(|&n| n.to_owned()).collect();
        }
        let scope = self.in_scope();
        for item in items {
            match item {
                ExportItemSpec::Module(target) => {
                    self.export_module(&target, &mut iface)?;
                    if m.is_lib
                        && let Some(i) = self.prog.ifaces.get(&target)
                    {
                        iface.library_only.extend(i.library_only.iter().cloned());
                    }
                }
                ExportItemSpec::Pattern(n) => self.export_pattern(&n, &mut iface)?,
                ExportItemSpec::Entity(n, subs, is_type) => {
                    self.export_entity(&scope, &n, is_type, subs, &mut iface)?;
                }
            }
        }
        Ok(iface)
    }
}

fn is_method_of(v: &Arc<ValInfo>, class: &str) -> bool {
    matches!(&v.kind, ValKind::Method { class: c } if c == class)
}
