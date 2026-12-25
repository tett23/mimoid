//! GHC extensions: who turns them on, and what mimoid does with each (ADR 0189).
//!
//! A source's extensions come from its language edition, then the names the caller gives,
//! then the pragmas at its top, in this order. The library modules follow only their own
//! pragmas.

use crate::cpp;
use mimoid::TargetTriple;
use mimoid_lang_common::cli::{SourceText, host_target};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// The extensions the caller gives to the sources under a path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HaskellExtensionScope {
    /// A file or a directory. `None` matches every source the caller gives.
    pub path: Option<PathBuf>,
    /// Names as in `LANGUAGE` pragmas: editions, extensions and their `No` forms, in order.
    pub names: Vec<String>,
}

/// What mimoid does with an extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionSupport {
    /// The same source means something else with the extension on and off.
    Semantic,
    /// The syntax is read whether the extension is on or off.
    Syntax,
    /// The declaration is accepted; a source that uses the extension is an error.
    RejectUse,
    /// The declaration is an error, because the results could differ from GHC silently.
    RejectDeclaration,
}

/// One extension of GHC 9.10.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionInfo {
    pub name: &'static str,
    pub support: ExtensionSupport,
    /// The extensions that turning this one on turns on or off, as in GHC.
    pub implies: &'static [(&'static str, bool)],
}

const fn ext(name: &'static str, support: ExtensionSupport) -> ExtensionInfo {
    ExtensionInfo {
        name,
        support,
        implies: &[],
    }
}

const fn implying(
    name: &'static str,
    support: ExtensionSupport,
    implies: &'static [(&'static str, bool)],
) -> ExtensionInfo {
    ExtensionInfo {
        name,
        support,
        implies,
    }
}

use ExtensionSupport::{RejectDeclaration, RejectUse, Semantic, Syntax};

/// Every extension of `ghc-9.10.3 --supported-extensions`, except editions, aliases and the
/// Safe Haskell modes.
pub const EXTENSIONS: &[ExtensionInfo] = &[
    ext("AllowAmbiguousTypes", Semantic),
    ext("AlternativeLayoutRule", RejectDeclaration),
    ext("AlternativeLayoutRuleTransitional", RejectDeclaration),
    ext("ApplicativeDo", RejectDeclaration),
    ext("Arrows", RejectUse),
    implying(
        "AutoDeriveTypeable",
        Syntax,
        &[("DeriveDataTypeable", true)],
    ),
    ext("BangPatterns", Syntax),
    ext("BinaryLiterals", Syntax),
    ext("BlockArguments", Syntax),
    ext("CApiFFI", Syntax),
    ext("CPP", Semantic),
    ext("CUSKs", Syntax),
    ext("ConstrainedClassMethods", Syntax),
    ext("ConstraintKinds", Syntax),
    ext("DataKinds", Syntax),
    ext("DatatypeContexts", Syntax),
    ext("DeepSubsumption", Syntax),
    ext("DefaultSignatures", Syntax),
    ext("DeriveAnyClass", RejectUse),
    ext("DeriveDataTypeable", RejectUse),
    ext("DeriveFoldable", Syntax),
    ext("DeriveFunctor", Syntax),
    ext("DeriveGeneric", Syntax),
    ext("DeriveLift", RejectUse),
    implying(
        "DeriveTraversable",
        Syntax,
        &[("DeriveFunctor", true), ("DeriveFoldable", true)],
    ),
    ext("DerivingStrategies", Syntax),
    implying("DerivingVia", RejectUse, &[("DerivingStrategies", true)]),
    ext("DisambiguateRecordFields", Syntax),
    ext("DoAndIfThenElse", Syntax),
    implying(
        "DuplicateRecordFields",
        Syntax,
        &[("DisambiguateRecordFields", true)],
    ),
    ext("EmptyCase", Syntax),
    ext("EmptyDataDecls", Syntax),
    ext("EmptyDataDeriving", Syntax),
    implying(
        "ExistentialQuantification",
        Syntax,
        &[("ExplicitForAll", true)],
    ),
    ext("ExplicitForAll", Syntax),
    ext("ExplicitNamespaces", Syntax),
    ext("ExtendedDefaultRules", RejectDeclaration),
    ext("ExtendedLiterals", RejectUse),
    ext("FieldSelectors", Syntax),
    ext("FlexibleContexts", Syntax),
    implying(
        "FlexibleInstances",
        Syntax,
        &[("TypeSynonymInstances", true)],
    ),
    ext("ForeignFunctionInterface", Syntax),
    implying(
        "FunctionalDependencies",
        Syntax,
        &[("MultiParamTypeClasses", true)],
    ),
    ext("GADTSyntax", Syntax),
    implying(
        "GADTs",
        RejectUse,
        &[("GADTSyntax", true), ("MonoLocalBinds", true)],
    ),
    ext("GHCForeignImportPrim", RejectUse),
    ext("GeneralizedNewtypeDeriving", Syntax),
    ext("HexFloatLiterals", Syntax),
    ext("ImplicitParams", RejectUse),
    ext("ImplicitPrelude", Syntax),
    ext("ImportQualifiedPost", Syntax),
    implying("ImpredicativeTypes", RejectUse, &[("RankNTypes", true)]),
    ext("IncoherentInstances", RejectUse),
    ext("InstanceSigs", Syntax),
    ext("InterruptibleFFI", Syntax),
    implying(
        "JavaScriptFFI",
        RejectDeclaration,
        &[("InterruptibleFFI", true)],
    ),
    ext("KindSignatures", Syntax),
    ext("LambdaCase", Syntax),
    ext("LexicalNegation", RejectDeclaration),
    implying(
        "LiberalTypeSynonyms",
        RejectUse,
        &[("ExplicitForAll", true)],
    ),
    implying("LinearTypes", RejectUse, &[("MonoLocalBinds", true)]),
    ext("ListTuplePuns", Syntax),
    ext("MagicHash", Syntax),
    ext("MonadComprehensions", RejectDeclaration),
    ext("MonoLocalBinds", Semantic),
    ext("MonomorphismRestriction", Semantic),
    implying(
        "MultiParamTypeClasses",
        Syntax,
        &[("ConstrainedClassMethods", true)],
    ),
    ext("MultiWayIf", Syntax),
    ext("NPlusKPatterns", RejectUse),
    ext("NamedFieldPuns", Syntax),
    ext("NamedWildCards", RejectUse),
    ext("NegativeLiterals", RejectDeclaration),
    ext("NondecreasingIndentation", Syntax),
    ext("NullaryTypeClasses", Syntax),
    ext("NumDecimals", RejectDeclaration),
    ext("NumericUnderscores", Syntax),
    ext("OverlappingInstances", RejectUse),
    ext("OverloadedLabels", RejectDeclaration),
    ext("OverloadedLists", Semantic),
    ext("OverloadedRecordDot", RejectDeclaration),
    ext("OverloadedRecordUpdate", RejectDeclaration),
    ext("OverloadedStrings", Semantic),
    ext("PackageImports", RejectUse),
    implying("ParallelArrays", RejectUse, &[("ParallelListComp", true)]),
    ext("ParallelListComp", RejectUse),
    ext("PartialTypeSignatures", RejectUse),
    ext("PatternGuards", Syntax),
    ext("PatternSynonyms", Syntax),
    implying("PolyKinds", Syntax, &[("KindSignatures", true)]),
    ext("PostfixOperators", Syntax),
    ext("QualifiedDo", RejectUse),
    implying(
        "QuantifiedConstraints",
        RejectUse,
        &[("ExplicitForAll", true)],
    ),
    ext("QuasiQuotes", RejectUse),
    implying("RankNTypes", Syntax, &[("ExplicitForAll", true)]),
    implying(
        "RebindableSyntax",
        RejectDeclaration,
        &[("ImplicitPrelude", false)],
    ),
    implying(
        "RecordWildCards",
        Syntax,
        &[("DisambiguateRecordFields", true)],
    ),
    ext("RecursiveDo", RejectUse),
    ext("RelaxedLayout", RejectDeclaration),
    ext("RelaxedPolyRec", Syntax),
    ext("RequiredTypeArguments", RejectUse),
    ext("RoleAnnotations", Syntax),
    implying("ScopedTypeVariables", Syntax, &[("ExplicitForAll", true)]),
    ext("StandaloneDeriving", Syntax),
    implying("StandaloneKindSignatures", Syntax, &[("CUSKs", false)]),
    ext("StarIsType", Semantic),
    ext("StaticPointers", Semantic),
    implying("Strict", Semantic, &[("StrictData", true)]),
    ext("StrictData", Semantic),
    implying(
        "TemplateHaskell",
        RejectUse,
        &[("TemplateHaskellQuotes", true)],
    ),
    ext("TemplateHaskellQuotes", RejectUse),
    ext("TraditionalRecordSyntax", Syntax),
    ext("TransformListComp", RejectUse),
    ext("TupleSections", Syntax),
    ext("TypeAbstractions", RejectUse),
    ext("TypeApplications", Syntax),
    ext("TypeData", RejectUse),
    implying(
        "TypeFamilies",
        Syntax,
        &[
            ("MonoLocalBinds", true),
            ("KindSignatures", true),
            ("ExplicitNamespaces", true),
        ],
    ),
    implying(
        "TypeFamilyDependencies",
        RejectUse,
        &[("TypeFamilies", true)],
    ),
    implying(
        "TypeInType",
        Syntax,
        &[
            ("DataKinds", true),
            ("PolyKinds", true),
            ("KindSignatures", true),
        ],
    ),
    implying("TypeOperators", Syntax, &[("ExplicitNamespaces", true)]),
    ext("TypeSynonymInstances", Syntax),
    ext("UnboxedSums", Syntax),
    implying("UnboxedTuples", Syntax, &[("UnboxedSums", true)]),
    ext("UndecidableInstances", Semantic),
    ext("UndecidableSuperClasses", Syntax),
    ext("UnicodeSyntax", RejectUse),
    implying(
        "UnliftedDatatypes",
        RejectUse,
        &[("DataKinds", true), ("StandaloneKindSignatures", true)],
    ),
    ext("UnliftedFFITypes", RejectUse),
    ext("UnliftedNewtypes", Syntax),
    ext("ViewPatterns", Syntax),
];

/// Other names of the same extensions, as in GHC.
pub const ALIASES: &[(&str, &str)] = &[
    ("DoRec", "RecursiveDo"),
    ("GeneralisedNewtypeDeriving", "GeneralizedNewtypeDeriving"),
    ("PatternSignatures", "ScopedTypeVariables"),
    ("PolymorphicComponents", "RankNTypes"),
    ("Rank2Types", "RankNTypes"),
    ("RecordPuns", "NamedFieldPuns"),
];

/// The language editions and the extensions each one turns on.
pub const EDITIONS: &[(&str, &[&str])] = &[
    (
        "Haskell98",
        &[
            "CUSKs",
            "DatatypeContexts",
            "DeepSubsumption",
            "FieldSelectors",
            "ImplicitPrelude",
            "ListTuplePuns",
            "MonomorphismRestriction",
            "NPlusKPatterns",
            "NondecreasingIndentation",
            "StarIsType",
            "TraditionalRecordSyntax",
        ],
    ),
    (
        "Haskell2010",
        &[
            "CUSKs",
            "DatatypeContexts",
            "DeepSubsumption",
            "DoAndIfThenElse",
            "EmptyDataDecls",
            "FieldSelectors",
            "ForeignFunctionInterface",
            "ImplicitPrelude",
            "ListTuplePuns",
            "MonomorphismRestriction",
            "PatternGuards",
            "RelaxedPolyRec",
            "StarIsType",
            "TraditionalRecordSyntax",
        ],
    ),
    (
        "GHC2021",
        &[
            "BangPatterns",
            "BinaryLiterals",
            "ConstrainedClassMethods",
            "ConstraintKinds",
            "DeriveDataTypeable",
            "DeriveFoldable",
            "DeriveFunctor",
            "DeriveGeneric",
            "DeriveLift",
            "DeriveTraversable",
            "DoAndIfThenElse",
            "EmptyCase",
            "EmptyDataDecls",
            "EmptyDataDeriving",
            "ExistentialQuantification",
            "ExplicitForAll",
            "FieldSelectors",
            "FlexibleContexts",
            "FlexibleInstances",
            "ForeignFunctionInterface",
            "GADTSyntax",
            "GeneralizedNewtypeDeriving",
            "HexFloatLiterals",
            "ImplicitPrelude",
            "ImportQualifiedPost",
            "InstanceSigs",
            "KindSignatures",
            "ListTuplePuns",
            "MonomorphismRestriction",
            "MultiParamTypeClasses",
            "NamedFieldPuns",
            "NamedWildCards",
            "NumericUnderscores",
            "PatternGuards",
            "PolyKinds",
            "PostfixOperators",
            "RankNTypes",
            "RelaxedPolyRec",
            "ScopedTypeVariables",
            "StandaloneDeriving",
            "StandaloneKindSignatures",
            "StarIsType",
            "TraditionalRecordSyntax",
            "TupleSections",
            "TypeApplications",
            "TypeOperators",
            "TypeSynonymInstances",
        ],
    ),
    (
        "GHC2024",
        &[
            "BangPatterns",
            "BinaryLiterals",
            "ConstrainedClassMethods",
            "ConstraintKinds",
            "DataKinds",
            "DeriveDataTypeable",
            "DeriveFoldable",
            "DeriveFunctor",
            "DeriveGeneric",
            "DeriveLift",
            "DeriveTraversable",
            "DerivingStrategies",
            "DisambiguateRecordFields",
            "DoAndIfThenElse",
            "EmptyCase",
            "EmptyDataDecls",
            "EmptyDataDeriving",
            "ExistentialQuantification",
            "ExplicitForAll",
            "ExplicitNamespaces",
            "FieldSelectors",
            "FlexibleContexts",
            "FlexibleInstances",
            "ForeignFunctionInterface",
            "GADTSyntax",
            "GADTs",
            "GeneralizedNewtypeDeriving",
            "HexFloatLiterals",
            "ImplicitPrelude",
            "ImportQualifiedPost",
            "InstanceSigs",
            "KindSignatures",
            "LambdaCase",
            "ListTuplePuns",
            "MonoLocalBinds",
            "MonomorphismRestriction",
            "MultiParamTypeClasses",
            "NamedFieldPuns",
            "NamedWildCards",
            "NumericUnderscores",
            "PatternGuards",
            "PolyKinds",
            "PostfixOperators",
            "RankNTypes",
            "RelaxedPolyRec",
            "RoleAnnotations",
            "ScopedTypeVariables",
            "StandaloneDeriving",
            "StandaloneKindSignatures",
            "StarIsType",
            "TraditionalRecordSyntax",
            "TupleSections",
            "TypeApplications",
            "TypeOperators",
            "TypeSynonymInstances",
        ],
    ),
];

/// Extensions that are on by default and that mimoid cannot turn off: turning them off is an
/// error. Without `FieldSelectors`, a function may have the name of a field.
const REJECT_OFF: &[&str] = &["FieldSelectors"];

/// The extensions that are on in a source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtensionSet {
    on: BTreeMap<&'static str, Origin>,
}

impl ExtensionSet {
    /// Whether the extension `name` (not an alias) is on.
    #[must_use]
    pub fn is_on(&self, name: &str) -> bool {
        self.on.contains_key(name)
    }

    /// The names of the extensions that are on, sorted.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.on.keys().copied()
    }
}

/// Where a setting comes from, for the messages.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Origin {
    Edition,
    /// Given by the caller; the text is the flag that gives it.
    Given(String),
    /// A pragma of the source, at a line.
    Pragma(usize),
}

impl Origin {
    fn message(&self, msg: &str) -> String {
        match self {
            Self::Edition => msg.to_owned(),
            Self::Given(flag) => format!("{flag}: {msg}"),
            Self::Pragma(line) => format!("{line}: {msg}"),
        }
    }
}

struct Setting {
    name: String,
    origin: Origin,
}

fn info(name: &str) -> Option<&'static ExtensionInfo> {
    let name = ALIASES
        .iter()
        .find(|(alias, _)| *alias == name)
        .map_or(name, |(_, target)| *target);
    EXTENSIONS.iter().find(|e| e.name == name)
}

enum Named {
    Edition(&'static [&'static str]),
    Extension(&'static ExtensionInfo, bool),
    Ignored,
}

/// `Name` turns an extension on and `NoName` turns it off. Names that themselves start
/// with `No` (`NondecreasingIndentation`) are looked up first.
fn lookup(name: &str) -> Option<Named> {
    if let Some((_, exts)) = EDITIONS.iter().find(|(n, _)| *n == name) {
        return Some(Named::Edition(exts));
    }
    if matches!(name, "Safe" | "Trustworthy" | "Unsafe") {
        return Some(Named::Ignored);
    }
    if let Some(i) = info(name) {
        return Some(Named::Extension(i, true));
    }
    name.strip_prefix("No")
        .and_then(info)
        .map(|i| Named::Extension(i, false))
}

fn unsupported(name: &str) -> String {
    format!("extension {name} is not supported (ADR 0189)")
}

/// Applies the settings in order. Unknown names are skipped when `lenient`.
fn apply(settings: &[Setting], lenient: bool) -> Result<ExtensionSet, String> {
    let mut edition = default_edition();
    let mut changes = Vec::new();
    for s in settings {
        match lookup(&s.name) {
            Some(Named::Edition(exts)) => edition = exts,
            Some(Named::Extension(i, on)) => changes.push((i, on, &s.origin)),
            Some(Named::Ignored) => {}
            None if lenient => {}
            None => {
                return Err(s
                    .origin
                    .message(&format!("Unsupported extension: {}", s.name)));
            }
        }
    }
    let mut on: BTreeMap<&'static str, Origin> =
        edition.iter().map(|e| (*e, Origin::Edition)).collect();
    let mut off: BTreeMap<&'static str, Origin> = BTreeMap::new();
    let mut set = |name: &'static str, enable: bool, origin: &Origin| {
        let (to, from) = if enable {
            (&mut on, &mut off)
        } else {
            (&mut off, &mut on)
        };
        from.remove(name);
        to.insert(name, origin.clone());
    };
    for (i, enable, origin) in changes {
        // As in GHC, an implied extension that is turned on implies others, too.
        let mut pending = vec![(i, enable)];
        while let Some((i, enable)) = pending.pop() {
            set(i.name, enable, origin);
            if enable {
                pending.extend(i.implies.iter().filter_map(|(n, on)| Some((info(n)?, *on))));
            }
        }
    }
    if lenient {
        return Ok(ExtensionSet { on });
    }
    for (name, origin) in &on {
        if info(name).is_some_and(|i| i.support == RejectDeclaration) {
            return Err(origin.message(&unsupported(name)));
        }
    }
    for (name, origin) in &off {
        if REJECT_OFF.contains(name) {
            return Err(origin.message(&unsupported(&format!("No{name}"))));
        }
    }
    Ok(ExtensionSet { on })
}

fn default_edition() -> &'static [&'static str] {
    EDITIONS
        .iter()
        .find(|(n, _)| *n == "GHC2021")
        .map_or(&[], |(_, exts)| exts)
}

/// The components of a path without `.`, so that `./a/src` and `a/src/` are the same.
fn components(path: &Path) -> Vec<Component<'_>> {
    path.components()
        .filter(|c| *c != Component::CurDir)
        .collect()
}

fn given_flag(scope: &HaskellExtensionScope, name: &str) -> String {
    scope.path.as_ref().map_or_else(
        || format!("-X{name}"),
        |p| format!("--extensions-for {}={name}", p.display()),
    )
}

fn given_settings(scope: &HaskellExtensionScope) -> Vec<Setting> {
    scope
        .names
        .iter()
        .map(|name| Setting {
            name: name.clone(),
            origin: Origin::Given(given_flag(scope, name)),
        })
        .collect()
}

/// Checks what the caller gives before any source is read: every name is known, and no two
/// scopes have the same path.
pub fn check_scopes(scopes: &[HaskellExtensionScope]) -> Result<(), String> {
    for (i, scope) in scopes.iter().enumerate() {
        let path = scope.path.as_deref().map(components);
        if scopes[..i]
            .iter()
            .any(|s| s.path.as_deref().map(components) == path)
        {
            return Err(match &scope.path {
                Some(p) => format!("extensions are given twice for '{}'", p.display()),
                None => "extensions are given twice for every source".to_owned(),
            });
        }
        for s in given_settings(scope) {
            if lookup(&s.name).is_none() {
                return Err(s
                    .origin
                    .message(&format!("Unsupported extension: {}", s.name)));
            }
        }
    }
    Ok(())
}

/// The one scope that applies to the source at `path`: the matching one with the longest
/// path.
fn scope_for<'a>(
    scopes: &'a [HaskellExtensionScope],
    path: &Path,
) -> Option<&'a HaskellExtensionScope> {
    let source = components(path);
    scopes
        .iter()
        .filter_map(|s| {
            let prefix = s.path.as_deref().map(components);
            match prefix {
                None => Some((0, s)),
                Some(p) => source.starts_with(&p).then_some((p.len() + 1, s)),
            }
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, s)| s)
}

/// A source after CPP, with its extensions.
pub struct PreparedSource {
    /// The text for the parser, in which [`crate::magic_hash`] has marked some literals.
    pub text: String,
    pub extensions: ExtensionSet,
}

/// [`prepare_source_for`] with the names CPP defines on this computer.
pub fn prepare_source(
    src: &SourceText,
    scopes: &[HaskellExtensionScope],
    cpp_defines: &[(String, String)],
) -> Result<PreparedSource, String> {
    prepare_source_for(src, scopes, cpp_defines, None)
}

/// Decides the extensions of a source the caller gives, and runs CPP when it is on.
/// Errors have no path; those of a pragma or of the text start with their line.
/// `target` decides the names of the system that CPP defines. `None` is this computer.
pub fn prepare_source_for(
    src: &SourceText,
    scopes: &[HaskellExtensionScope],
    cpp_defines: &[(String, String)],
    target: Option<TargetTriple>,
) -> Result<PreparedSource, String> {
    let given = || scope_for(scopes, &src.path).map_or_else(Vec::new, given_settings);
    let mut prepared = prepare(&src.text, Some(&src.path), given, cpp_defines, target)?;
    // GHC skips a pragma that it does not know, so this becomes an ordinary comment (ADR 0201).
    for range in crate::program::pragmas(&prepared.text) {
        if prepared.text[range.clone()]
            .trim_start()
            .starts_with("MIMOID_")
        {
            prepared
                .text
                .replace_range(range.start - 1..range.start, "-");
        }
    }
    Ok(prepared)
}

/// [`prepare_source`] for a library module, which follows only its own pragmas. CPP defines
/// the names of `form` in it.
pub fn prepare_library(source: &str, form: LibraryForm) -> Result<PreparedSource, String> {
    let defines: Vec<_> = form
        .cpp_names()
        .map(|name| (name.to_owned(), "1".to_owned()))
        .collect();
    prepare(source, None, Vec::new, &defines, None)
}

/// The names that CPP defines in the modules of the base library.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LibraryForm(u8);

impl LibraryForm {
    /// No name.
    pub const PLAIN: Self = Self(0);
    /// For the programs that call C (ADR 0184).
    pub const FFI: Self = Self(1);
    /// For the programs that load `GHC.Generics` (ADR 0210).
    pub const GENERICS: Self = Self(2);
    /// For the programs with `STM` (ADR 0251).
    pub const STM: Self = Self(4);
    /// The forms that a module can have a tree for: those with one name at most. No module
    /// looks at two names, so the text of a module in another form is that of one of these.
    pub const WITH_TREES: [Self; 4] = [Self::PLAIN, Self::FFI, Self::GENERICS, Self::STM];

    /// The form with the names of both.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether the form has all the names of `other`.
    #[must_use]
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The names that are defined for the form.
    pub fn cpp_names(self) -> impl Iterator<Item = &'static str> {
        [
            (Self::FFI, crate::ffi::FFI_CPP_NAME),
            (Self::GENERICS, "MIMOID_GHC_GENERICS"),
            (Self::STM, "MIMOID_STM"),
        ]
        .into_iter()
        .filter(move |(form, _)| self.has(*form))
        .map(|(_, name)| name)
    }

    /// What the name of the tree of a module in one of [`Self::WITH_TREES`] ends with, before
    /// `.cst`.
    #[must_use]
    pub fn suffix(self) -> &'static str {
        match self {
            Self::FFI => ".ffi",
            Self::GENERICS => ".generics",
            Self::STM => ".stm",
            _ => "",
        }
    }
}

fn prepare(
    source: &str,
    path: Option<&Path>,
    given: impl Fn() -> Vec<Setting>,
    cpp_defines: &[(String, String)],
    target: Option<TargetTriple>,
) -> Result<PreparedSource, String> {
    let settings = |text: &str| {
        let mut all = given();
        all.extend(header_settings(text));
        all
    };
    // The pragmas inside `#if` count only after CPP, so names are not checked before it.
    let text = if apply(&settings(source), true)?.is_on("CPP") {
        let target = target.unwrap_or_else(host_target);
        cpp::preprocess_with_defines(source, path, cpp_defines, target)?
    } else {
        source.to_owned()
    };
    let extensions = apply(&settings(&text), false)?;
    check_uses(&text, &extensions)?;
    let text = if extensions.is_on("MagicHash") {
        crate::magic_hash::mark(&text)
    } else {
        text
    };
    Ok(PreparedSource { text, extensions })
}

/// Whether the pragmas at the top of `source` turn `CPP` on.
#[must_use]
pub fn pragmas_enable_cpp(source: &str) -> bool {
    apply(&header_settings(source), true).is_ok_and(|s| s.is_on("CPP"))
}

/// The extensions that are on and whose syntax is an error, as a hint for a syntax error.
#[must_use]
pub fn syntax_error_hint(extensions: &ExtensionSet) -> String {
    let names: Vec<&str> = extensions
        .names()
        .filter(|n| info(n).is_some_and(|i| i.support == RejectUse))
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!(
            "\nnote: these extensions are on, and their syntax is not supported (ADR 0189): {}",
            names.join(", ")
        )
    }
}

fn line_at(src: &str, offset: usize) -> usize {
    1 + src.as_bytes()[..offset]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
}

/// The end of the block comment that starts at `start`, nested comments included.
pub(crate) fn block_comment_end(src: &str, start: usize) -> usize {
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut i = start;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"{-") {
            depth += 1;
            i += 2;
        } else if bytes[i..].starts_with(b"-}") {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    bytes.len()
}

pub(crate) fn line_end(src: &str, start: usize) -> usize {
    src[start..].find('\n').map_or(src.len(), |n| start + n)
}

pub(crate) const fn is_op_char(b: u8) -> bool {
    matches!(
        b,
        b'!' | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'*'
            | b'+'
            | b'.'
            | b'/'
            | b'<'
            | b'='
            | b'>'
            | b'?'
            | b'@'
            | b'\\'
            | b'^'
            | b'|'
            | b'-'
            | b'~'
            | b':'
    )
}

/// The length of the line comment start at `i`: two or more dashes that are not part of an
/// operator.
pub(crate) fn is_line_comment(bytes: &[u8], i: usize) -> bool {
    let dashes = bytes[i..].iter().take_while(|b| **b == b'-').count();
    dashes >= 2 && !bytes.get(i + dashes).is_some_and(|b| is_op_char(*b))
}

/// The settings of the pragmas before `module` or the first declaration. Lines that start
/// with `#` (CPP directives before CPP runs, or `#!`) are skipped.
fn header_settings(src: &str) -> Vec<Setting> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = if src.starts_with('\u{feff}') { 3 } else { 0 };
    let mut line_start = true;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            line_start = true;
            i += 1;
        } else if src[i..].starts_with(char::is_whitespace) {
            i += src[i..].chars().next().map_or(1, char::len_utf8);
        } else if bytes[i] == b'#' && line_start {
            i = line_end(src, i);
            while bytes[..i].ends_with(b"\\") && i < bytes.len() {
                i = line_end(src, i + 1);
            }
        } else if is_line_comment(bytes, i) {
            i = line_end(src, i);
        } else if bytes[i..].starts_with(b"{-#") {
            let Some(end) = src[i..].find("#-}").map(|n| i + n) else {
                break;
            };
            pragma_settings(src, i + 3, end, &mut out);
            i = end + 3;
            line_start = false;
        } else if bytes[i..].starts_with(b"{-") {
            i = block_comment_end(src, i);
            line_start = false;
        } else {
            break;
        }
    }
    out
}

fn pragma_settings(src: &str, start: usize, end: usize, out: &mut Vec<Setting>) {
    let mut words = pragma_words(src, start, end).into_iter();
    let Some((_, keyword)) = words.next() else {
        return;
    };
    let flags = keyword.eq_ignore_ascii_case("OPTIONS_GHC");
    if !flags && !keyword.eq_ignore_ascii_case("LANGUAGE") {
        return;
    }
    for (at, word) in words {
        let name = if flags {
            let Some(name) = word.strip_prefix("-X") else {
                continue;
            };
            name
        } else {
            word
        };
        out.push(Setting {
            name: name.to_owned(),
            origin: Origin::Pragma(line_at(src, at)),
        });
    }
}

/// The words of a pragma, split at spaces and commas, without comments.
fn pragma_words(src: &str, start: usize, end: usize) -> Vec<(usize, &str)> {
    let bytes = &src.as_bytes()[..end];
    let is_sep = |c: char| c.is_whitespace() || c == ',';
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        if src[i..end].starts_with(is_sep) {
            i += src[i..].chars().next().map_or(1, char::len_utf8);
        } else if bytes[i..].starts_with(b"{-") {
            i = block_comment_end(src, i).min(end);
        } else if is_line_comment(bytes, i) {
            i = line_end(src, i).min(end);
        } else {
            let len = src[i..end].find(is_sep).unwrap_or(end - i);
            out.push((i, &src[i..i + len]));
            i += len;
        }
    }
    out
}

/// Finds the syntax that would otherwise be read as ordinary Haskell although an extension
/// that is on gives it another meaning, or that deserves a message naming the extension.
fn check_uses(src: &str, extensions: &ExtensionSet) -> Result<(), String> {
    let quotes = if extensions.is_on("TemplateHaskell") {
        Some("TemplateHaskell")
    } else if extensions.is_on("TemplateHaskellQuotes") {
        Some("TemplateHaskellQuotes")
    } else {
        None
    };
    let splices = extensions.is_on("TemplateHaskell");
    let quasi = extensions.is_on("QuasiQuotes");
    if quotes.is_none() && !quasi {
        return Ok(());
    }
    let bytes = src.as_bytes();
    let fail = |at: usize, name: &str| {
        Err(format!(
            "{}: {name} syntax is not supported (ADR 0189)",
            line_at(src, at)
        ))
    };
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if is_line_comment(bytes, i) {
            i = line_end(src, i);
        } else if bytes[i..].starts_with(b"{-") {
            i = block_comment_end(src, i);
        } else if b == b'"' {
            i = string_end(bytes, i);
        } else if b == b'\'' {
            i = char_end(src, i);
        } else if is_ident_byte(b) {
            let len = bytes[i..]
                .iter()
                .take_while(|c| is_ident_byte(**c) || **c == b'\'')
                .count();
            i += len;
        } else if b == b'[' {
            if let Some(name) = quotes
                && is_quote_open(&bytes[i + 1..])
            {
                return fail(i, name);
            }
            if quasi && is_quasi_quote_open(&bytes[i + 1..]) {
                return fail(i, "QuasiQuotes");
            }
            i += 1;
        } else if is_op_char(b) {
            let len = bytes[i..].iter().take_while(|c| is_op_char(**c)).count();
            let prefix = !i
                .checked_sub(1)
                .map(|p| bytes[p])
                .is_some_and(is_closing_byte);
            if splices
                && prefix
                && matches!(&bytes[i..i + len], b"$" | b"$$")
                && bytes
                    .get(i + len)
                    .is_some_and(|c| *c == b'(' || (is_ident_byte(*c) && !c.is_ascii_digit()))
            {
                return fail(i, "TemplateHaskell");
            }
            i += len;
        } else {
            i += 1;
        }
    }
    Ok(())
}

const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// A byte that ends an expression: an operator right after it is not a prefix.
const fn is_closing_byte(b: u8) -> bool {
    is_ident_byte(b) || matches!(b, b'\'' | b'"' | b')' | b']' | b'}')
}

pub(crate) fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// The end of a character literal at `start`, or the next byte when the quote is not one.
pub(crate) fn char_end(src: &str, start: usize) -> usize {
    let rest = &src[start + 1..];
    if let Some(escape) = rest.strip_prefix('\\') {
        let first = escape.chars().next().map_or(0, char::len_utf8);
        return escape[first..]
            .find('\'')
            .map_or(src.len(), |n| start + 2 + first + n + 1);
    }
    let first = rest.chars().next().map_or(0, char::len_utf8);
    if rest[first..].starts_with('\'') {
        start + 1 + first + 1
    } else {
        start + 1
    }
}

/// `[|`, `[||`, `[e|`, `[d|`, `[t|`, `[p|`, after the bracket.
fn is_quote_open(rest: &[u8]) -> bool {
    matches!(rest, [b'|', ..] | [b'e' | b'd' | b't' | b'p', b'|', ..])
}

/// `[name|` with no space, after the bracket. The name may be qualified.
fn is_quasi_quote_open(rest: &[u8]) -> bool {
    let len = rest
        .iter()
        .take_while(|b| is_ident_byte(**b) || matches!(**b, b'\'' | b'.'))
        .count();
    let last = rest[..len].rsplit(|b| *b == b'.').next().unwrap_or(&[]);
    last.first()
        .is_some_and(|b| b.is_ascii_lowercase() || *b == b'_')
        && rest.get(len) == Some(&b'|')
}
