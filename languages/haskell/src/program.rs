//! Whole-program type checking: user modules plus the embedded base library (ADR 0049).
//!
//! The modules a program imports are loaded from the user's inputs or from the base
//! library under `languages/haskell/lib/`, which is embedded in the binary. Modules are
//! inferred in import order, so that each one is checked against the interfaces of the
//! modules it imports.

use crate::base_tree::library_tree;
use crate::derive::standalone;
use crate::extensions::{
    ExtensionSet, HaskellExtensionScope, check_scopes, prepare_library, prepare_library_with,
    prepare_source_for, syntax_error_hint,
};
use crate::ffi::HaskellFfi;
use crate::infer::families::map_equalities;
use crate::infer::{ModIface, TYPEABLE, TypeEntity, TypeInfo, ValInfo, ValKind};
use crate::infer::{
    ModSrc, ModuleEnv, Program, fundeps::dependent_classes, imports_of, infer_module,
    is_hidden_in_prelude, main_binder, name_of, top_decls,
};
use crate::lower::{
    EXCEPTION_MODULE, LITERAL_MODULE, has_long_string, parse_preprocessed,
    parse_preprocessed_with_parser,
};
use crate::packages::{HaskellPackage, check_packages, paths_module, unknown_module};
use crate::resolve::{Resolver, Unresolved, is_closed};
use crate::types::{FunDep, HaskellFamilyInstance, InstInfo, Overlap, Pred, Scheme, Ty, base_of};
use mimoid::TargetTriple;
use mimoid::frontend_ir::{FrontendCoreModule, InlineHint};
use mimoid_lang_common::cli::{SourceText, ToSourceText, with_compile_stack, with_source_path};
use mimoid_lang_common::names::symbol;
use mimoid_lang_common::peghs::CstNode;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Policy controlling which Haskell language subset is accepted for user modules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HaskellSubsetPolicy {
    /// Standard mimoid-hs mode (allows supported extensions such as `OverloadedStrings`).
    #[default]
    Standard,
    /// Strict Haskell 2010 mode: rejects `{-# LANGUAGE ... #-}` pragmas and `foreign import`.
    StrictHaskell2010,
}

/// Polymorphic signature of an exported Haskell function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellExportSig {
    pub name: String,
    pub core_symbol: String,
    pub arity: usize,
    pub scheme: Scheme,
}

/// Signature of an exported Haskell data constructor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellCtorSig {
    pub name: String,
    pub arity: usize,
    pub fields: Vec<String>,
    pub scheme: Scheme,
    /// Whether the constructor has type variables or a context of its own. Its values hold
    /// dictionaries before the fields, so only Haskell code can make them or take them apart
    /// (ADR 0183).
    pub is_existential: bool,
}

/// Exported algebraic data type metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellDataSig {
    pub name: String,
    pub qualified_name: String,
    pub arity: usize,
    /// The constructors that the module exports, in declaration order.
    pub constructors: Vec<HaskellCtorSig>,
    /// Names of all constructors in the declaration, exported or not, in declaration order
    /// (ADR 0179). A caller must not let its users write a name that `constructors` lacks.
    pub declared_constructors: Vec<String>,
    /// Values are those of the constructor's only field, without a cell (ADR 0186).
    pub is_newtype: bool,
}

impl HaskellDataSig {
    /// Whether the module does not export some constructor of the declaration.
    pub fn has_hidden_constructors(&self) -> bool {
        self.declared_constructors
            .iter()
            .any(|name| self.constructors.iter().all(|c| c.name != *name))
    }
}

/// A class instance `context => class head1 head2 ...` of any module of the program
/// (ADR 0166, ADR 0221). `heads` and `context` use `Gen(0..ngen)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellInstanceSig {
    /// The class, qualified by the module that declares it (ADR 0180).
    pub class: String,
    /// The module that declares the instance.
    pub module: String,
    pub ngen: u32,
    /// One type for each parameter of the class.
    pub heads: Vec<Ty>,
    pub context: Vec<Pred>,
    /// The `t1 ~ t2` constraints of the declaration (ADR 0221).
    pub equalities: Vec<(Ty, Ty)>,
    pub overlap: Overlap,
    /// The function from the dictionaries of `context` to the dictionary.
    pub core_symbol: String,
}

/// How to build a dictionary: `core_symbol` applied to the dictionaries `args`, each in a
/// thunk (ADR 0166).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellDict {
    pub core_symbol: String,
    pub args: Vec<HaskellDict>,
}

/// Why `HaskellInterface::resolve_instance` found no dictionary (ADR 0166).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HaskellDictError {
    /// No instance satisfies this constraint.
    NoInstance(Pred),
    /// The type of this constraint, which the caller passed, has type variables.
    OpenType(Pred),
    /// Solving this constraint, which the caller passed, goes too deep or comes back to a
    /// constraint that it is solving.
    TooDeep(Pred),
    /// The instance chosen for this constraint lost its dictionary to the drop of ADR 0178;
    /// `HaskellCompileOptions::keep_all_instances` keeps it (ADR 0240).
    Dropped(Pred),
    /// More than one instance applies to this constraint, and none is the most specific.
    Overlapping(Pred),
}

/// Polymorphic module interface extracted from `TypeInfo` / `ModIface` (ADR 0118).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellInterface {
    pub module_name: String,
    pub exports: Vec<HaskellExportSig>,
    pub data_types: Vec<HaskellDataSig>,
    /// The instances whose dictionary is defined in `core`, in the order of `instance_table`
    /// (ADR 0240).
    pub instances: Vec<HaskellInstanceSig>,
    /// Every instance of the program, in the order in which type inference tries them.
    pub(crate) instance_table: Vec<HaskellInstanceSig>,
    /// The type instances of the program (ADR 0221).
    pub family_instances: Vec<HaskellFamilyInstance>,
    /// Only for `resolve_instance`: the classes that have functional dependencies (ADR 0210).
    pub class_fundeps: BTreeMap<String, Vec<FunDep>>,
    /// Only for `resolve_instance`: the superclasses of the classes that reach a class in
    /// `class_fundeps` through superclasses. The class parameters are `Gen(0)`, `Gen(1)`, ….
    pub class_supers: BTreeMap<String, Vec<Pred>>,
}

impl HaskellInterface {
    /// The dictionary that type inference chooses for `class args`. `class` is the qualified
    /// name, as in the `preds` of a scheme: `Prelude.Eq`, not `Eq`. `args` has one type for
    /// each parameter of the class. The types have no type variables and no type synonyms, and
    /// name data types as `HaskellDataSig::qualified_name` does.
    pub fn resolve_instance(
        &self,
        class: &str,
        args: &[Ty],
    ) -> Result<HaskellDict, HaskellDictError> {
        let wanted = Pred {
            class: class.to_owned(),
            args: args.to_vec(),
        };
        if !args.iter().all(is_closed) {
            return Err(HaskellDictError::OpenType(wanted));
        }
        let mut chosen = Vec::new();
        let dict = Resolver::new(self)
            .resolve(wanted.map(normalize_external_ty), &mut chosen)
            .map_err(|e| match e {
                Unresolved::NoInstance(p) => HaskellDictError::NoInstance(p),
                Unresolved::Overlapping(p) => HaskellDictError::Overlapping(p),
                Unresolved::Limit => HaskellDictError::TooDeep(wanted.clone()),
            })?;
        // ADR 0240: `chosen` lists the tree with parents first, in the order of the contexts.
        let kept: BTreeSet<&str> = self
            .instances
            .iter()
            .map(|i| i.core_symbol.as_str())
            .collect();
        match chosen
            .into_iter()
            .find(|(_, inst)| !kept.contains(inst.core_symbol.as_str()))
        {
            Some((p, _)) => Err(HaskellDictError::Dropped(p)),
            None => Ok(dict),
        }
    }
}

/// Combined output of Haskell compilation: polymorphic interface and lowered `FrontendCoreModule`.
#[derive(Clone, Debug, PartialEq)]
pub struct HaskellCompileOutput {
    pub interface: HaskellInterface,
    pub core: FrontendCoreModule,
    /// The C side of the `foreign` declarations (ADR 0184). `None` without any.
    pub ffi: Option<HaskellFfi>,
}

/// Pre-injected external symbol signature for two-pass mutual recursion (ADR 0118).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellExternalSymbol {
    /// Module name from which the external symbol is imported (e.g., `"EmetHost"` or `"Prelude"`).
    pub module_name: String,
    /// Unqualified Haskell identifier name.
    pub name: String,
    /// Target symbol name emitted in `FrontendCoreModule` calls.
    pub core_symbol: String,
    /// Polymorphic or monomorphic Haskell type scheme.
    /// Its predicates name classes by their qualified names (`Prelude.Eq`, ADR 0180).
    pub scheme: Scheme,
}

/// Compilation options for `compile_program_with_options`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HaskellCompileOptions {
    pub policy: HaskellSubsetPolicy,
    pub external_symbols: Vec<HaskellExternalSymbol>,
    /// Extensions for the sources the caller gives, not for the base library (ADR 0189).
    pub extensions: Vec<HaskellExtensionScope>,
    /// Names CPP defines in every source the caller gives, with their values (ADR 0189).
    pub cpp_defines: Vec<(String, String)>,
    /// The packages whose `Paths_` modules the frontend makes when a source imports them (ADR 0215).
    pub packages: Vec<HaskellPackage>,
    /// Source search directories given by `-i` (ADR 0468).
    pub include_dirs: Vec<PathBuf>,
    /// Keep the dictionary of every instance, even in a build whose entry defines `main`
    /// (ADR 0240).
    pub keep_all_instances: bool,
    /// The target whose names CPP defines. `None` is this computer (ADR 0183).
    pub target: Option<TargetTriple>,
}

/// The base library: module name and source.
pub const BASE_LIBRARY: &[(&str, &str)] = &[
    ("Prelude", include_str!("../lib/Prelude.hs")),
    ("GHC.Clock", include_str!("../lib/GHC/Clock.hs")),
    (
        "Control.Applicative",
        include_str!("../lib/Control/Applicative.hs"),
    ),
    (
        "Control.Applicative.Backwards",
        include_str!("../lib/Control/Applicative/Backwards.hs"),
    ),
    (
        "Control.Applicative.Lift",
        include_str!("../lib/Control/Applicative/Lift.hs"),
    ),
    ("Control.Arrow", include_str!("../lib/Control/Arrow.hs")),
    (
        "Control.Category",
        include_str!("../lib/Control/Category.hs"),
    ),
    ("Control.DeepSeq", include_str!("../lib/Control/DeepSeq.hs")),
    (
        "Control.DeepSeq.Internal",
        include_str!("../lib/Control/DeepSeq/Internal.hs"),
    ),
    (
        "Control.DeepSeq.ByteString",
        include_str!("../lib/Control/DeepSeq/ByteString.hs"),
    ),
    (
        "Control.DeepSeq.CTypes",
        include_str!("../lib/Control/DeepSeq/CTypes.hs"),
    ),
    (
        "Control.DeepSeq.Complex",
        include_str!("../lib/Control/DeepSeq/Complex.hs"),
    ),
    (
        "Control.DeepSeq.Fixed",
        include_str!("../lib/Control/DeepSeq/Fixed.hs"),
    ),
    (
        "Control.DeepSeq.Graph",
        include_str!("../lib/Control/DeepSeq/Graph.hs"),
    ),
    (
        "Control.DeepSeq.IntMap",
        include_str!("../lib/Control/DeepSeq/IntMap.hs"),
    ),
    (
        "Control.DeepSeq.IntSet",
        include_str!("../lib/Control/DeepSeq/IntSet.hs"),
    ),
    (
        "Control.DeepSeq.LazyByteString",
        include_str!("../lib/Control/DeepSeq/LazyByteString.hs"),
    ),
    (
        "Control.DeepSeq.LazyText",
        include_str!("../lib/Control/DeepSeq/LazyText.hs"),
    ),
    (
        "Control.DeepSeq.Map",
        include_str!("../lib/Control/DeepSeq/Map.hs"),
    ),
    (
        "Control.DeepSeq.Sequence",
        include_str!("../lib/Control/DeepSeq/Sequence.hs"),
    ),
    (
        "Control.DeepSeq.Set",
        include_str!("../lib/Control/DeepSeq/Set.hs"),
    ),
    (
        "Control.DeepSeq.Text",
        include_str!("../lib/Control/DeepSeq/Text.hs"),
    ),
    (
        "Control.DeepSeq.Tree",
        include_str!("../lib/Control/DeepSeq/Tree.hs"),
    ),
    (
        "Control.DeepSeq.Vector",
        include_str!("../lib/Control/DeepSeq/Vector.hs"),
    ),
    (
        "Control.Concurrent",
        include_str!("../lib/Control/Concurrent.hs"),
    ),
    (
        "Control.Concurrent.MVar",
        include_str!("../lib/Control/Concurrent/MVar.hs"),
    ),
    (
        "Control.Concurrent.STM",
        include_str!("../lib/Control/Concurrent/STM.hs"),
    ),
    (
        "Control.Concurrent.STM.TChan",
        include_str!("../lib/Control/Concurrent/STM/TChan.hs"),
    ),
    (
        "Control.Concurrent.STM.TMVar",
        include_str!("../lib/Control/Concurrent/STM/TMVar.hs"),
    ),
    (
        "Control.Concurrent.STM.TQueue",
        include_str!("../lib/Control/Concurrent/STM/TQueue.hs"),
    ),
    (
        "Control.Concurrent.STM.TVar",
        include_str!("../lib/Control/Concurrent/STM/TVar.hs"),
    ),
    (
        "Control.Exception",
        include_str!("../lib/Control/Exception.hs"),
    ),
    ("Control.Monad", include_str!("../lib/Control/Monad.hs")),
    (
        "Control.Monad.Fail",
        include_str!("../lib/Control/Monad/Fail.hs"),
    ),
    (
        "Control.Monad.Fix",
        include_str!("../lib/Control/Monad/Fix.hs"),
    ),
    (
        "Control.Monad.IO.Class",
        include_str!("../lib/Control/Monad/IO/Class.hs"),
    ),
    (
        "Control.Monad.ST",
        include_str!("../lib/Control/Monad/ST.hs"),
    ),
    (
        "Control.Monad.ST.Unsafe",
        include_str!("../lib/Control/Monad/ST/Unsafe.hs"),
    ),
    (
        "Control.Monad.Accum",
        include_str!("../lib/Control/Monad/Accum.hs"),
    ),
    (
        "Control.Monad.Cont",
        include_str!("../lib/Control/Monad/Cont.hs"),
    ),
    (
        "Control.Monad.Cont.Class",
        include_str!("../lib/Control/Monad/Cont/Class.hs"),
    ),
    (
        "Control.Monad.Error.Class",
        include_str!("../lib/Control/Monad/Error/Class.hs"),
    ),
    (
        "Control.Monad.Except",
        include_str!("../lib/Control/Monad/Except.hs"),
    ),
    (
        "Control.Monad.Identity",
        include_str!("../lib/Control/Monad/Identity.hs"),
    ),
    (
        "Control.Monad.RWS",
        include_str!("../lib/Control/Monad/RWS.hs"),
    ),
    (
        "Control.Monad.RWS.CPS",
        include_str!("../lib/Control/Monad/RWS/CPS.hs"),
    ),
    (
        "Control.Monad.RWS.Class",
        include_str!("../lib/Control/Monad/RWS/Class.hs"),
    ),
    (
        "Control.Monad.RWS.Lazy",
        include_str!("../lib/Control/Monad/RWS/Lazy.hs"),
    ),
    (
        "Control.Monad.RWS.Strict",
        include_str!("../lib/Control/Monad/RWS/Strict.hs"),
    ),
    (
        "Control.Monad.Reader",
        include_str!("../lib/Control/Monad/Reader.hs"),
    ),
    (
        "Control.Monad.Reader.Class",
        include_str!("../lib/Control/Monad/Reader/Class.hs"),
    ),
    (
        "Control.Monad.Select",
        include_str!("../lib/Control/Monad/Select.hs"),
    ),
    (
        "Control.Monad.State",
        include_str!("../lib/Control/Monad/State.hs"),
    ),
    (
        "Control.Monad.State.Class",
        include_str!("../lib/Control/Monad/State/Class.hs"),
    ),
    (
        "Control.Monad.State.Lazy",
        include_str!("../lib/Control/Monad/State/Lazy.hs"),
    ),
    (
        "Control.Monad.Trans",
        include_str!("../lib/Control/Monad/Trans.hs"),
    ),
    (
        "Control.Monad.Writer",
        include_str!("../lib/Control/Monad/Writer.hs"),
    ),
    (
        "Control.Monad.Writer.CPS",
        include_str!("../lib/Control/Monad/Writer/CPS.hs"),
    ),
    (
        "Control.Monad.Writer.Class",
        include_str!("../lib/Control/Monad/Writer/Class.hs"),
    ),
    (
        "Control.Monad.Writer.Lazy",
        include_str!("../lib/Control/Monad/Writer/Lazy.hs"),
    ),
    (
        "Control.Monad.Writer.Strict",
        include_str!("../lib/Control/Monad/Writer/Strict.hs"),
    ),
    (
        "Control.Monad.STM",
        include_str!("../lib/Control/Monad/STM.hs"),
    ),
    (
        "Control.Monad.State.Strict",
        include_str!("../lib/Control/Monad/State/Strict.hs"),
    ),
    (
        "Control.Monad.Signatures",
        include_str!("../lib/Control/Monad/Signatures.hs"),
    ),
    (
        "Control.Monad.Trans.Accum",
        include_str!("../lib/Control/Monad/Trans/Accum.hs"),
    ),
    (
        "Control.Monad.Trans.Class",
        include_str!("../lib/Control/Monad/Trans/Class.hs"),
    ),
    (
        "Control.Monad.Trans.Cont",
        include_str!("../lib/Control/Monad/Trans/Cont.hs"),
    ),
    (
        "Control.Monad.Trans.Except",
        include_str!("../lib/Control/Monad/Trans/Except.hs"),
    ),
    (
        "Control.Monad.Trans.Identity",
        include_str!("../lib/Control/Monad/Trans/Identity.hs"),
    ),
    (
        "Control.Monad.Trans.Maybe",
        include_str!("../lib/Control/Monad/Trans/Maybe.hs"),
    ),
    (
        "Control.Monad.Trans.RWS",
        include_str!("../lib/Control/Monad/Trans/RWS.hs"),
    ),
    (
        "Control.Monad.Trans.RWS.CPS",
        include_str!("../lib/Control/Monad/Trans/RWS/CPS.hs"),
    ),
    (
        "Control.Monad.Trans.RWS.Lazy",
        include_str!("../lib/Control/Monad/Trans/RWS/Lazy.hs"),
    ),
    (
        "Control.Monad.Trans.RWS.Strict",
        include_str!("../lib/Control/Monad/Trans/RWS/Strict.hs"),
    ),
    (
        "Control.Monad.Trans.Reader",
        include_str!("../lib/Control/Monad/Trans/Reader.hs"),
    ),
    (
        "Control.Monad.Trans.Select",
        include_str!("../lib/Control/Monad/Trans/Select.hs"),
    ),
    (
        "Control.Monad.Trans.State",
        include_str!("../lib/Control/Monad/Trans/State.hs"),
    ),
    (
        "Control.Monad.Trans.State.Lazy",
        include_str!("../lib/Control/Monad/Trans/State/Lazy.hs"),
    ),
    (
        "Control.Monad.Trans.State.Strict",
        include_str!("../lib/Control/Monad/Trans/State/Strict.hs"),
    ),
    (
        "Control.Monad.Trans.Writer",
        include_str!("../lib/Control/Monad/Trans/Writer.hs"),
    ),
    (
        "Control.Monad.Trans.Writer.CPS",
        include_str!("../lib/Control/Monad/Trans/Writer/CPS.hs"),
    ),
    (
        "Control.Monad.Trans.Writer.Lazy",
        include_str!("../lib/Control/Monad/Trans/Writer/Lazy.hs"),
    ),
    (
        "Control.Monad.Trans.Writer.Strict",
        include_str!("../lib/Control/Monad/Trans/Writer/Strict.hs"),
    ),
    (
        "Control.Monad.Zip",
        include_str!("../lib/Control/Monad/Zip.hs"),
    ),
    ("Data.Array", include_str!("../lib/Data/Array.hs")),
    ("Data.Array.Base", include_str!("../lib/Data/Array/Base.hs")),
    ("Data.Array.Byte", include_str!("../lib/Data/Array/Byte.hs")),
    (
        "Data.Array.IArray",
        include_str!("../lib/Data/Array/IArray.hs"),
    ),
    ("Data.Array.IO", include_str!("../lib/Data/Array/IO.hs")),
    (
        "Data.Array.IO.Internals",
        include_str!("../lib/Data/Array/IO/Internals.hs"),
    ),
    (
        "Data.Array.IO.Safe",
        include_str!("../lib/Data/Array/IO/Safe.hs"),
    ),
    (
        "Data.Array.MArray",
        include_str!("../lib/Data/Array/MArray.hs"),
    ),
    (
        "Data.Array.MArray.Safe",
        include_str!("../lib/Data/Array/MArray/Safe.hs"),
    ),
    ("Data.Array.ST", include_str!("../lib/Data/Array/ST.hs")),
    (
        "Data.Array.ST.Safe",
        include_str!("../lib/Data/Array/ST/Safe.hs"),
    ),
    (
        "Data.Array.Unboxed",
        include_str!("../lib/Data/Array/Unboxed.hs"),
    ),
    (
        "Data.Array.Unsafe",
        include_str!("../lib/Data/Array/Unsafe.hs"),
    ),
    ("Data.Bifoldable", include_str!("../lib/Data/Bifoldable.hs")),
    (
        "Data.Bifoldable1",
        include_str!("../lib/Data/Bifoldable1.hs"),
    ),
    ("Data.Bifunctor", include_str!("../lib/Data/Bifunctor.hs")),
    (
        "Data.Bitraversable",
        include_str!("../lib/Data/Bitraversable.hs"),
    ),
    ("Data.Bits", include_str!("../lib/Data/Bits.hs")),
    ("Data.Bool", include_str!("../lib/Data/Bool.hs")),
    ("Data.ByteString", include_str!("../lib/Data/ByteString.hs")),
    (
        "Data.ByteString.Builder",
        include_str!("../lib/Data/ByteString/Builder.hs"),
    ),
    (
        "Data.ByteString.Builder.Internal",
        include_str!("../lib/Data/ByteString/Builder/Internal.hs"),
    ),
    (
        "Data.ByteString.Char8",
        include_str!("../lib/Data/ByteString/Char8.hs"),
    ),
    (
        "Data.ByteString.Internal",
        include_str!("../lib/Data/ByteString/Internal.hs"),
    ),
    (
        "Data.ByteString.Lazy",
        include_str!("../lib/Data/ByteString/Lazy.hs"),
    ),
    (
        "Data.ByteString.Lazy.Char8",
        include_str!("../lib/Data/ByteString/Lazy/Char8.hs"),
    ),
    (
        "Data.ByteString.Lazy.Internal",
        include_str!("../lib/Data/ByteString/Lazy/Internal.hs"),
    ),
    (
        "Data.ByteString.Short",
        include_str!("../lib/Data/ByteString/Short.hs"),
    ),
    (
        "Data.ByteString.Unsafe",
        include_str!("../lib/Data/ByteString/Unsafe.hs"),
    ),
    ("Data.Char", include_str!("../lib/Data/Char.hs")),
    ("Data.Coerce", include_str!("../lib/Data/Coerce.hs")),
    ("Data.Binary", include_str!("../lib/Data/Binary.hs")),
    (
        "Data.Binary.Builder",
        include_str!("../lib/Data/Binary/Builder.hs"),
    ),
    (
        "Data.Binary.Class",
        include_str!("../lib/Data/Binary/Class.hs"),
    ),
    (
        "Data.Binary.FloatCast",
        include_str!("../lib/Data/Binary/FloatCast.hs"),
    ),
    ("Data.Binary.Get", include_str!("../lib/Data/Binary/Get.hs")),
    (
        "Data.Binary.Get.Internal",
        include_str!("../lib/Data/Binary/Get/Internal.hs"),
    ),
    ("Data.Binary.Put", include_str!("../lib/Data/Binary/Put.hs")),
    ("Data.Fixed", include_str!("../lib/Data/Fixed.hs")),
    ("Data.Format", include_str!("../lib/Data/Format.hs")),
    ("Data.Time", include_str!("../lib/Data/Time.hs")),
    (
        "Data.Time.Calendar",
        include_str!("../lib/Data/Time/Calendar.hs"),
    ),
    (
        "Data.Time.Calendar.CalendarDiffDays",
        include_str!("../lib/Data/Time/Calendar/CalendarDiffDays.hs"),
    ),
    (
        "Data.Time.Calendar.Days",
        include_str!("../lib/Data/Time/Calendar/Days.hs"),
    ),
    (
        "Data.Time.Calendar.Easter",
        include_str!("../lib/Data/Time/Calendar/Easter.hs"),
    ),
    (
        "Data.Time.Calendar.Gregorian",
        include_str!("../lib/Data/Time/Calendar/Gregorian.hs"),
    ),
    (
        "Data.Time.Calendar.Julian",
        include_str!("../lib/Data/Time/Calendar/Julian.hs"),
    ),
    (
        "Data.Time.Calendar.JulianYearDay",
        include_str!("../lib/Data/Time/Calendar/JulianYearDay.hs"),
    ),
    (
        "Data.Time.Calendar.Month",
        include_str!("../lib/Data/Time/Calendar/Month.hs"),
    ),
    (
        "Data.Time.Calendar.MonthDay",
        include_str!("../lib/Data/Time/Calendar/MonthDay.hs"),
    ),
    (
        "Data.Time.Calendar.OrdinalDate",
        include_str!("../lib/Data/Time/Calendar/OrdinalDate.hs"),
    ),
    (
        "Data.Time.Calendar.Private",
        include_str!("../lib/Data/Time/Calendar/Private.hs"),
    ),
    (
        "Data.Time.Calendar.Quarter",
        include_str!("../lib/Data/Time/Calendar/Quarter.hs"),
    ),
    (
        "Data.Time.Calendar.Types",
        include_str!("../lib/Data/Time/Calendar/Types.hs"),
    ),
    (
        "Data.Time.Calendar.Week",
        include_str!("../lib/Data/Time/Calendar/Week.hs"),
    ),
    (
        "Data.Time.Calendar.WeekDate",
        include_str!("../lib/Data/Time/Calendar/WeekDate.hs"),
    ),
    ("Data.Time.Clock", include_str!("../lib/Data/Time/Clock.hs")),
    (
        "Data.Time.Clock.Internal.AbsoluteTime",
        include_str!("../lib/Data/Time/Clock/Internal/AbsoluteTime.hs"),
    ),
    (
        "Data.Time.Clock.Internal.DiffTime",
        include_str!("../lib/Data/Time/Clock/Internal/DiffTime.hs"),
    ),
    (
        "Data.Time.Clock.Internal.NominalDiffTime",
        include_str!("../lib/Data/Time/Clock/Internal/NominalDiffTime.hs"),
    ),
    (
        "Data.Time.Clock.Internal.POSIXTime",
        include_str!("../lib/Data/Time/Clock/Internal/POSIXTime.hs"),
    ),
    (
        "Data.Time.Clock.Internal.SystemTime",
        include_str!("../lib/Data/Time/Clock/Internal/SystemTime.hs"),
    ),
    (
        "Data.Time.Clock.Internal.UniversalTime",
        include_str!("../lib/Data/Time/Clock/Internal/UniversalTime.hs"),
    ),
    (
        "Data.Time.Clock.Internal.UTCDiff",
        include_str!("../lib/Data/Time/Clock/Internal/UTCDiff.hs"),
    ),
    (
        "Data.Time.Clock.Internal.UTCTime",
        include_str!("../lib/Data/Time/Clock/Internal/UTCTime.hs"),
    ),
    (
        "Data.Time.Clock.POSIX",
        include_str!("../lib/Data/Time/Clock/POSIX.hs"),
    ),
    (
        "Data.Time.Clock.System",
        include_str!("../lib/Data/Time/Clock/System.hs"),
    ),
    (
        "Data.Time.Clock.TAI",
        include_str!("../lib/Data/Time/Clock/TAI.hs"),
    ),
    (
        "Data.Time.Format",
        include_str!("../lib/Data/Time/Format.hs"),
    ),
    (
        "Data.Time.Format.Format.Class",
        include_str!("../lib/Data/Time/Format/Format/Class.hs"),
    ),
    (
        "Data.Time.Format.Format.Instances",
        include_str!("../lib/Data/Time/Format/Format/Instances.hs"),
    ),
    (
        "Data.Time.Format.Internal",
        include_str!("../lib/Data/Time/Format/Internal.hs"),
    ),
    (
        "Data.Time.Format.ISO8601",
        include_str!("../lib/Data/Time/Format/ISO8601.hs"),
    ),
    (
        "Data.Time.Format.Locale",
        include_str!("../lib/Data/Time/Format/Locale.hs"),
    ),
    (
        "Data.Time.Format.Parse",
        include_str!("../lib/Data/Time/Format/Parse.hs"),
    ),
    (
        "Data.Time.Format.Parse.Class",
        include_str!("../lib/Data/Time/Format/Parse/Class.hs"),
    ),
    (
        "Data.Time.Format.Parse.Instances",
        include_str!("../lib/Data/Time/Format/Parse/Instances.hs"),
    ),
    (
        "Data.Time.LocalTime",
        include_str!("../lib/Data/Time/LocalTime.hs"),
    ),
    (
        "Data.Time.LocalTime.Internal.CalendarDiffTime",
        include_str!("../lib/Data/Time/LocalTime/Internal/CalendarDiffTime.hs"),
    ),
    (
        "Data.Time.LocalTime.Internal.LocalTime",
        include_str!("../lib/Data/Time/LocalTime/Internal/LocalTime.hs"),
    ),
    (
        "Data.Time.LocalTime.Internal.TimeOfDay",
        include_str!("../lib/Data/Time/LocalTime/Internal/TimeOfDay.hs"),
    ),
    (
        "Data.Time.LocalTime.Internal.TimeZone",
        include_str!("../lib/Data/Time/LocalTime/Internal/TimeZone.hs"),
    ),
    (
        "Data.Time.LocalTime.Internal.ZonedTime",
        include_str!("../lib/Data/Time/LocalTime/Internal/ZonedTime.hs"),
    ),
    ("Data.Complex", include_str!("../lib/Data/Complex.hs")),
    (
        "Data.Containers.ListUtils",
        include_str!("../lib/Data/Containers/ListUtils.hs"),
    ),
    ("Data.Either", include_str!("../lib/Data/Either.hs")),
    ("Data.Eq", include_str!("../lib/Data/Eq.hs")),
    ("Data.Foldable", include_str!("../lib/Data/Foldable.hs")),
    ("Data.Foldable1", include_str!("../lib/Data/Foldable1.hs")),
    ("Data.Function", include_str!("../lib/Data/Function.hs")),
    ("Data.Functor", include_str!("../lib/Data/Functor.hs")),
    (
        "Data.Functor.Classes",
        include_str!("../lib/Data/Functor/Classes.hs"),
    ),
    (
        "Data.Functor.Compose",
        include_str!("../lib/Data/Functor/Compose.hs"),
    ),
    (
        "Data.Functor.Const",
        include_str!("../lib/Data/Functor/Const.hs"),
    ),
    (
        "Data.Functor.Identity",
        include_str!("../lib/Data/Functor/Identity.hs"),
    ),
    (
        "Data.Functor.Constant",
        include_str!("../lib/Data/Functor/Constant.hs"),
    ),
    (
        "Data.Functor.Contravariant",
        include_str!("../lib/Data/Functor/Contravariant.hs"),
    ),
    (
        "Data.Functor.Reverse",
        include_str!("../lib/Data/Functor/Reverse.hs"),
    ),
    (
        "Data.Functor.Product",
        include_str!("../lib/Data/Functor/Product.hs"),
    ),
    (
        "Data.Functor.Sum",
        include_str!("../lib/Data/Functor/Sum.hs"),
    ),
    ("Data.Graph", include_str!("../lib/Data/Graph.hs")),
    ("Data.IORef", include_str!("../lib/Data/IORef.hs")),
    ("Data.Int", include_str!("../lib/Data/Int.hs")),
    ("Data.IntMap", include_str!("../lib/Data/IntMap.hs")),
    (
        "Data.IntMap.Internal",
        include_str!("../lib/Data/IntMap/Internal.hs"),
    ),
    (
        "Data.IntMap.Lazy",
        include_str!("../lib/Data/IntMap/Lazy.hs"),
    ),
    (
        "Data.IntMap.Merge.Lazy",
        include_str!("../lib/Data/IntMap/Merge/Lazy.hs"),
    ),
    (
        "Data.IntMap.Merge.Strict",
        include_str!("../lib/Data/IntMap/Merge/Strict.hs"),
    ),
    (
        "Data.IntMap.Strict",
        include_str!("../lib/Data/IntMap/Strict.hs"),
    ),
    (
        "Data.IntMap.Strict.Internal",
        include_str!("../lib/Data/IntMap/Strict/Internal.hs"),
    ),
    ("Data.IntSet", include_str!("../lib/Data/IntSet.hs")),
    (
        "Data.IntSet.Internal",
        include_str!("../lib/Data/IntSet/Internal.hs"),
    ),
    ("Data.Ix", include_str!("../lib/Data/Ix.hs")),
    ("Data.Kind", include_str!("../lib/Data/Kind.hs")),
    ("Data.List", include_str!("../lib/Data/List.hs")),
    (
        "Data.List.NonEmpty",
        include_str!("../lib/Data/List/NonEmpty.hs"),
    ),
    ("Data.Map", include_str!("../lib/Data/Map.hs")),
    (
        "Data.Map.Internal",
        include_str!("../lib/Data/Map/Internal.hs"),
    ),
    (
        "Data.Map.Internal.Debug",
        include_str!("../lib/Data/Map/Internal/Debug.hs"),
    ),
    ("Data.Map.Lazy", include_str!("../lib/Data/Map/Lazy.hs")),
    (
        "Data.Map.Merge.Lazy",
        include_str!("../lib/Data/Map/Merge/Lazy.hs"),
    ),
    (
        "Data.Map.Merge.Strict",
        include_str!("../lib/Data/Map/Merge/Strict.hs"),
    ),
    ("Data.Map.Strict", include_str!("../lib/Data/Map/Strict.hs")),
    (
        "Data.Map.Strict.Internal",
        include_str!("../lib/Data/Map/Strict/Internal.hs"),
    ),
    ("Data.Maybe", include_str!("../lib/Data/Maybe.hs")),
    ("Data.Monoid", include_str!("../lib/Data/Monoid.hs")),
    ("Data.Ord", include_str!("../lib/Data/Ord.hs")),
    ("Data.Proxy", include_str!("../lib/Data/Proxy.hs")),
    ("Data.Ratio", include_str!("../lib/Data/Ratio.hs")),
    ("Data.STRef", include_str!("../lib/Data/STRef.hs")),
    ("Data.Semigroup", include_str!("../lib/Data/Semigroup.hs")),
    ("Data.Sequence", include_str!("../lib/Data/Sequence.hs")),
    (
        "Data.Sequence.Internal",
        include_str!("../lib/Data/Sequence/Internal.hs"),
    ),
    (
        "Data.Sequence.Internal.Sorting",
        include_str!("../lib/Data/Sequence/Internal/Sorting.hs"),
    ),
    ("Data.Set", include_str!("../lib/Data/Set.hs")),
    (
        "Data.Set.Internal",
        include_str!("../lib/Data/Set/Internal.hs"),
    ),
    ("Data.String", include_str!("../lib/Data/String.hs")),
    ("Data.Text", include_str!("../lib/Data/Text.hs")),
    ("Data.Text.Array", include_str!("../lib/Data/Text/Array.hs")),
    (
        "Data.Text.Encoding",
        include_str!("../lib/Data/Text/Encoding.hs"),
    ),
    (
        "Data.Text.Encoding.Error",
        include_str!("../lib/Data/Text/Encoding/Error.hs"),
    ),
    (
        "Data.Text.Foreign",
        include_str!("../lib/Data/Text/Foreign.hs"),
    ),
    ("Data.Text.IO", include_str!("../lib/Data/Text/IO.hs")),
    (
        "Data.Text.Internal",
        include_str!("../lib/Data/Text/Internal.hs"),
    ),
    (
        "Data.Text.Internal.CaseMapping",
        include_str!("../lib/Data/Text/Internal/CaseMapping.hs"),
    ),
    (
        "Data.Text.Internal.Lazy",
        include_str!("../lib/Data/Text/Internal/Lazy.hs"),
    ),
    ("Data.Text.Lazy", include_str!("../lib/Data/Text/Lazy.hs")),
    (
        "Data.Text.Lazy.Builder",
        include_str!("../lib/Data/Text/Lazy/Builder.hs"),
    ),
    (
        "Data.Text.Lazy.Builder.Int",
        include_str!("../lib/Data/Text/Lazy/Builder/Int.hs"),
    ),
    (
        "Data.Text.Lazy.Builder.RealFloat",
        include_str!("../lib/Data/Text/Lazy/Builder/RealFloat.hs"),
    ),
    (
        "Data.Text.Lazy.Encoding",
        include_str!("../lib/Data/Text/Lazy/Encoding.hs"),
    ),
    (
        "Data.Text.Lazy.IO",
        include_str!("../lib/Data/Text/Lazy/IO.hs"),
    ),
    (
        "Data.Text.Lazy.Read",
        include_str!("../lib/Data/Text/Lazy/Read.hs"),
    ),
    ("Data.Text.Read", include_str!("../lib/Data/Text/Read.hs")),
    (
        "Data.Text.Unsafe",
        include_str!("../lib/Data/Text/Unsafe.hs"),
    ),
    (
        "Data.Traversable",
        include_str!("../lib/Data/Traversable.hs"),
    ),
    ("Data.Tree", include_str!("../lib/Data/Tree.hs")),
    ("Data.Tuple", include_str!("../lib/Data/Tuple.hs")),
    ("Data.Typeable", include_str!("../lib/Data/Typeable.hs")),
    ("Data.Data", include_str!("../lib/Data/Data.hs")),
    ("Data.Vector", include_str!("../lib/Data/Vector.hs")),
    ("Data.Version", include_str!("../lib/Data/Version.hs")),
    ("Data.Void", include_str!("../lib/Data/Void.hs")),
    ("Data.Word", include_str!("../lib/Data/Word.hs")),
    ("Debug.Trace", include_str!("../lib/Debug/Trace.hs")),
    (
        "Foreign.Marshal.Alloc",
        include_str!("../lib/Foreign/Marshal/Alloc.hs"),
    ),
    (
        "Foreign.Marshal.Utils",
        include_str!("../lib/Foreign/Marshal/Utils.hs"),
    ),
    (
        "Data.ByteString.CString",
        include_str!("../lib/Data/ByteString/CString.hs"),
    ),
    ("Foreign", include_str!("../lib/Foreign.hs")),
    ("Foreign.C", include_str!("../lib/Foreign/C.hs")),
    (
        "Foreign.C.ConstPtr",
        include_str!("../lib/Foreign/C/ConstPtr.hs"),
    ),
    ("Foreign.C.Error", include_str!("../lib/Foreign/C/Error.hs")),
    (
        "Foreign.C.String",
        include_str!("../lib/Foreign/C/String.hs"),
    ),
    ("Foreign.C.Types", include_str!("../lib/Foreign/C/Types.hs")),
    (
        "Foreign.ForeignPtr",
        include_str!("../lib/Foreign/ForeignPtr.hs"),
    ),
    (
        "Foreign.Marshal.Array",
        include_str!("../lib/Foreign/Marshal/Array.hs"),
    ),
    (
        "Foreign.StablePtr",
        include_str!("../lib/Foreign/StablePtr.hs"),
    ),
    ("Foreign.Ptr", include_str!("../lib/Foreign/Ptr.hs")),
    (
        "Foreign.Storable",
        include_str!("../lib/Foreign/Storable.hs"),
    ),
    ("GHC.Arr", include_str!("../lib/GHC/Arr.hs")),
    ("GHC.IOArray", include_str!("../lib/GHC/IOArray.hs")),
    (
        "GHC.Internal.Base",
        include_str!("../lib/GHC/Internal/Base.hs"),
    ),
    (
        "GHC.Internal.Control.Arrow",
        include_str!("../lib/GHC/Internal/Control/Arrow.hs"),
    ),
    (
        "GHC.Internal.Data.Semigroup.Internal",
        include_str!("../lib/GHC/Internal/Data/Semigroup/Internal.hs"),
    ),
    ("GHC.Err", include_str!("../lib/GHC/Err.hs")),
    ("GHC.Exts", include_str!("../lib/GHC/Exts.hs")),
    ("GHC.Int", include_str!("../lib/GHC/Int.hs")),
    ("GHC.Word", include_str!("../lib/GHC/Word.hs")),
    ("GHC.Float", include_str!("../lib/GHC/Float.hs")),
    ("GHC.Num", include_str!("../lib/GHC/Num.hs")),
    ("GHC.Generics", include_str!("../lib/GHC/Generics.hs")),
    (
        "GHC.Internal.Read.Generics",
        include_str!("../lib/GHC/Internal/Read/Generics.hs"),
    ),
    (
        "GHC.Internal.Read.Graph",
        include_str!("../lib/GHC/Internal/Read/Graph.hs"),
    ),
    (
        "GHC.Internal.Read.IntMap",
        include_str!("../lib/GHC/Internal/Read/IntMap.hs"),
    ),
    (
        "GHC.Internal.Read.IntSet",
        include_str!("../lib/GHC/Internal/Read/IntSet.hs"),
    ),
    ("GHC.ForeignPtr", include_str!("../lib/GHC/ForeignPtr.hs")),
    ("GHC.Foreign", include_str!("../lib/GHC/Foreign.hs")),
    ("GHC.IO", include_str!("../lib/GHC/IO.hs")),
    (
        "GHC.Internal.Exception",
        include_str!("../lib/GHC/Internal/Exception.hs"),
    ),
    (
        "GHC.Internal.FixedWidth",
        include_str!("../lib/GHC/Internal/FixedWidth.hs"),
    ),
    (
        "GHC.Internal.FloatBits",
        include_str!("../lib/GHC/Internal/FloatBits.hs"),
    ),
    (
        "GHC.Internal.Handle",
        include_str!("../lib/GHC/Internal/Handle.hs"),
    ),
    (
        "GHC.Internal.Conc",
        include_str!("../lib/GHC/Internal/Conc.hs"),
    ),
    (
        "GHC.Internal.STM",
        include_str!("../lib/GHC/Internal/STM.hs"),
    ),
    (
        "GHC.Internal.Posix",
        include_str!("../lib/GHC/Internal/Posix.hs"),
    ),
    (
        "GHC.Internal.Path",
        include_str!("../lib/GHC/Internal/Path.hs"),
    ),
    ("GHC.Internal.IO", include_str!("../lib/GHC/Internal/IO.hs")),
    (
        "GHC.Internal.Mtl.Accum.Cont",
        include_str!("../lib/GHC/Internal/Mtl/Accum/Cont.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.Except",
        include_str!("../lib/GHC/Internal/Mtl/Accum/Except.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.Identity",
        include_str!("../lib/GHC/Internal/Mtl/Accum/Identity.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.Maybe",
        include_str!("../lib/GHC/Internal/Mtl/Accum/Maybe.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.RWS.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Accum/RWS/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.RWS.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Accum/RWS/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.RWS.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Accum/RWS/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.Reader",
        include_str!("../lib/GHC/Internal/Mtl/Accum/Reader.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.Select",
        include_str!("../lib/GHC/Internal/Mtl/Accum/Select.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.State.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Accum/State/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.State.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Accum/State/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.Writer.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Accum/Writer/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.Writer.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Accum/Writer/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Accum.Writer.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Accum/Writer/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.Accum",
        include_str!("../lib/GHC/Internal/Mtl/Cont/Accum.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.Except",
        include_str!("../lib/GHC/Internal/Mtl/Cont/Except.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.Identity",
        include_str!("../lib/GHC/Internal/Mtl/Cont/Identity.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.Maybe",
        include_str!("../lib/GHC/Internal/Mtl/Cont/Maybe.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.RWS.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Cont/RWS/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.RWS.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Cont/RWS/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.RWS.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Cont/RWS/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.Reader",
        include_str!("../lib/GHC/Internal/Mtl/Cont/Reader.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.State.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Cont/State/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.State.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Cont/State/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.Writer.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Cont/Writer/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.Writer.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Cont/Writer/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Cont.Writer.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Cont/Writer/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.Accum",
        include_str!("../lib/GHC/Internal/Mtl/Error/Accum.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.Identity",
        include_str!("../lib/GHC/Internal/Mtl/Error/Identity.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.Maybe",
        include_str!("../lib/GHC/Internal/Mtl/Error/Maybe.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.RWS.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Error/RWS/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.RWS.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Error/RWS/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.RWS.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Error/RWS/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.Reader",
        include_str!("../lib/GHC/Internal/Mtl/Error/Reader.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.State.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Error/State/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.State.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Error/State/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.Writer.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Error/Writer/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.Writer.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Error/Writer/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Error.Writer.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Error/Writer/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.RWS.Except",
        include_str!("../lib/GHC/Internal/Mtl/RWS/Except.hs"),
    ),
    (
        "GHC.Internal.Mtl.RWS.Identity",
        include_str!("../lib/GHC/Internal/Mtl/RWS/Identity.hs"),
    ),
    (
        "GHC.Internal.Mtl.RWS.Maybe",
        include_str!("../lib/GHC/Internal/Mtl/RWS/Maybe.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.Accum",
        include_str!("../lib/GHC/Internal/Mtl/Reader/Accum.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.Cont",
        include_str!("../lib/GHC/Internal/Mtl/Reader/Cont.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.Except",
        include_str!("../lib/GHC/Internal/Mtl/Reader/Except.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.Identity",
        include_str!("../lib/GHC/Internal/Mtl/Reader/Identity.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.Maybe",
        include_str!("../lib/GHC/Internal/Mtl/Reader/Maybe.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.RWS.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Reader/RWS/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.RWS.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Reader/RWS/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.RWS.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Reader/RWS/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.Select",
        include_str!("../lib/GHC/Internal/Mtl/Reader/Select.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.State.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Reader/State/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.State.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Reader/State/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.Writer.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Reader/Writer/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.Writer.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Reader/Writer/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Reader.Writer.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Reader/Writer/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.Accum",
        include_str!("../lib/GHC/Internal/Mtl/Select/Accum.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.Cont",
        include_str!("../lib/GHC/Internal/Mtl/Select/Cont.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.Except",
        include_str!("../lib/GHC/Internal/Mtl/Select/Except.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.Identity",
        include_str!("../lib/GHC/Internal/Mtl/Select/Identity.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.Maybe",
        include_str!("../lib/GHC/Internal/Mtl/Select/Maybe.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.RWS.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Select/RWS/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.RWS.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Select/RWS/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.RWS.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Select/RWS/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.Reader",
        include_str!("../lib/GHC/Internal/Mtl/Select/Reader.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.State.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Select/State/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.State.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Select/State/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.Writer.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Select/Writer/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.Writer.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Select/Writer/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Select.Writer.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Select/Writer/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Accum",
        include_str!("../lib/GHC/Internal/Mtl/State/Accum.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Cont",
        include_str!("../lib/GHC/Internal/Mtl/State/Cont.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Except",
        include_str!("../lib/GHC/Internal/Mtl/State/Except.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Identity",
        include_str!("../lib/GHC/Internal/Mtl/State/Identity.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Maybe",
        include_str!("../lib/GHC/Internal/Mtl/State/Maybe.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.RWS.CPS",
        include_str!("../lib/GHC/Internal/Mtl/State/RWS/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.RWS.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/State/RWS/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.RWS.Strict",
        include_str!("../lib/GHC/Internal/Mtl/State/RWS/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Reader",
        include_str!("../lib/GHC/Internal/Mtl/State/Reader.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Select",
        include_str!("../lib/GHC/Internal/Mtl/State/Select.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Writer.CPS",
        include_str!("../lib/GHC/Internal/Mtl/State/Writer/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Writer.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/State/Writer/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.State.Writer.Strict",
        include_str!("../lib/GHC/Internal/Mtl/State/Writer/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.Accum",
        include_str!("../lib/GHC/Internal/Mtl/Writer/Accum.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.Except",
        include_str!("../lib/GHC/Internal/Mtl/Writer/Except.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.Identity",
        include_str!("../lib/GHC/Internal/Mtl/Writer/Identity.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.Maybe",
        include_str!("../lib/GHC/Internal/Mtl/Writer/Maybe.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.RWS.CPS",
        include_str!("../lib/GHC/Internal/Mtl/Writer/RWS/CPS.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.RWS.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Writer/RWS/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.RWS.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Writer/RWS/Strict.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.Reader",
        include_str!("../lib/GHC/Internal/Mtl/Writer/Reader.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.State.Lazy",
        include_str!("../lib/GHC/Internal/Mtl/Writer/State/Lazy.hs"),
    ),
    (
        "GHC.Internal.Mtl.Writer.State.Strict",
        include_str!("../lib/GHC/Internal/Mtl/Writer/State/Strict.hs"),
    ),
    (
        "GHC.Internal.Read",
        include_str!("../lib/GHC/Internal/Read.hs"),
    ),
    (
        "GHC.Internal.Read.Applicative",
        include_str!("../lib/GHC/Internal/Read/Applicative.hs"),
    ),
    (
        "GHC.Internal.Read.ByteString",
        include_str!("../lib/GHC/Internal/Read/ByteString.hs"),
    ),
    (
        "GHC.Internal.Read.Complex",
        include_str!("../lib/GHC/Internal/Read/Complex.hs"),
    ),
    (
        "GHC.Internal.Read.DataSemigroup",
        include_str!("../lib/GHC/Internal/Read/DataSemigroup.hs"),
    ),
    (
        "GHC.Internal.Read.Array",
        include_str!("../lib/GHC/Internal/Read/Array.hs"),
    ),
    (
        "GHC.Internal.Read.UArray",
        include_str!("../lib/GHC/Internal/Read/UArray.hs"),
    ),
    (
        "GHC.Internal.Read.Directory",
        include_str!("../lib/GHC/Internal/Read/Directory.hs"),
    ),
    (
        "GHC.Internal.Read.LazyByteString",
        include_str!("../lib/GHC/Internal/Read/LazyByteString.hs"),
    ),
    (
        "GHC.Internal.Read.LazyText",
        include_str!("../lib/GHC/Internal/Read/LazyText.hs"),
    ),
    (
        "GHC.Internal.Read.Map",
        include_str!("../lib/GHC/Internal/Read/Map.hs"),
    ),
    (
        "GHC.Internal.Read.Monoid",
        include_str!("../lib/GHC/Internal/Read/Monoid.hs"),
    ),
    (
        "GHC.Internal.Read.Semigroup",
        include_str!("../lib/GHC/Internal/Read/Semigroup.hs"),
    ),
    (
        "GHC.Internal.Read.Sequence",
        include_str!("../lib/GHC/Internal/Read/Sequence.hs"),
    ),
    (
        "GHC.Internal.Read.Set",
        include_str!("../lib/GHC/Internal/Read/Set.hs"),
    ),
    (
        "GHC.Internal.Read.ShortByteString",
        include_str!("../lib/GHC/Internal/Read/ShortByteString.hs"),
    ),
    (
        "GHC.Internal.Read.Text",
        include_str!("../lib/GHC/Internal/Read/Text.hs"),
    ),
    (
        "GHC.Internal.Read.Tree",
        include_str!("../lib/GHC/Internal/Read/Tree.hs"),
    ),
    (
        "GHC.Internal.Read.Version",
        include_str!("../lib/GHC/Internal/Read/Version.hs"),
    ),
    ("GHC.Read", include_str!("../lib/GHC/Read.hs")),
    (
        "GHC.Internal.CInt",
        include_str!("../lib/GHC/Internal/CInt.hs"),
    ),
    (
        "GHC.Internal.IOError",
        include_str!("../lib/GHC/Internal/IOError.hs"),
    ),
    (
        "GHC.Internal.Ptr",
        include_str!("../lib/GHC/Internal/Ptr.hs"),
    ),
    ("GHC.Num.Integer", include_str!("../lib/GHC/Num/Integer.hs")),
    ("GHC.IO.Encoding", include_str!("../lib/GHC/IO/Encoding.hs")),
    (
        "GHC.IO.Exception",
        include_str!("../lib/GHC/IO/Exception.hs"),
    ),
    ("GHC.Ix", include_str!("../lib/GHC/Ix.hs")),
    ("GHC.Prim", include_str!("../lib/GHC/Prim.hs")),
    ("GHC.ST", include_str!("../lib/GHC/ST.hs")),
    ("GHC.Stack", include_str!("../lib/GHC/Stack.hs")),
    ("GHC.TypeLits", include_str!("../lib/GHC/TypeLits.hs")),
    ("GHC.IsList", include_str!("../lib/GHC/IsList.hs")),
    (
        "GHC.Unicode.Tables",
        include_str!("../lib/GHC/Unicode/Tables.hs"),
    ),
    ("GHC.StaticPtr", include_str!("../lib/GHC/StaticPtr.hs")),
    (
        "GHC.StaticPtr.Internal",
        include_str!("../lib/GHC/StaticPtr/Internal.hs"),
    ),
    (LITERAL_MODULE, include_str!("../lib/Mimoid/Literal.hs")),
    ("Numeric", include_str!("../lib/Numeric.hs")),
    ("Numeric.Natural", include_str!("../lib/Numeric/Natural.hs")),
    (
        "System.Directory",
        include_str!("../lib/System/Directory.hs"),
    ),
    (
        "System.Posix.Types",
        include_str!("../lib/System/Posix/Types.hs"),
    ),
    (
        "System.Posix.Directory",
        include_str!("../lib/System/Posix/Directory.hs"),
    ),
    (
        "System.Environment",
        include_str!("../lib/System/Environment.hs"),
    ),
    ("System.Exit", include_str!("../lib/System/Exit.hs")),
    ("System.FilePath", include_str!("../lib/System/FilePath.hs")),
    (
        "System.FilePath.Posix",
        include_str!("../lib/System/FilePath/Posix.hs"),
    ),
    (
        "System.FilePath.Windows",
        include_str!("../lib/System/FilePath/Windows.hs"),
    ),
    ("System.IO", include_str!("../lib/System/IO.hs")),
    ("System.IO.Error", include_str!("../lib/System/IO/Error.hs")),
    (
        "System.IO.Unsafe",
        include_str!("../lib/System/IO/Unsafe.hs"),
    ),
    ("System.Process", include_str!("../lib/System/Process.hs")),
    ("System.Timeout", include_str!("../lib/System/Timeout.hs")),
    ("Text.Printf", include_str!("../lib/Text/Printf.hs")),
    (
        "Text.ParserCombinators.ReadP",
        include_str!("../lib/Text/ParserCombinators/ReadP.hs"),
    ),
    (
        "Text.ParserCombinators.ReadPrec",
        include_str!("../lib/Text/ParserCombinators/ReadPrec.hs"),
    ),
    ("Text.Read", include_str!("../lib/Text/Read.hs")),
    ("Text.Read.Lex", include_str!("../lib/Text/Read/Lex.hs")),
    ("Text.Show", include_str!("../lib/Text/Show.hs")),
    ("Unsafe.Coerce", include_str!("../lib/Unsafe/Coerce.hs")),
    (
        "Utils.Containers.Internal.BitQueue",
        include_str!("../lib/Utils/Containers/Internal/BitQueue.hs"),
    ),
    (
        "Utils.Containers.Internal.BitUtil",
        include_str!("../lib/Utils/Containers/Internal/BitUtil.hs"),
    ),
    (
        "Utils.Containers.Internal.Coercions",
        include_str!("../lib/Utils/Containers/Internal/Coercions.hs"),
    ),
    (
        "Utils.Containers.Internal.Prelude",
        include_str!("../lib/Utils/Containers/Internal/Prelude.hs"),
    ),
    (
        "Utils.Containers.Internal.PtrEquality",
        include_str!("../lib/Utils/Containers/Internal/PtrEquality.hs"),
    ),
    (
        "Utils.Containers.Internal.State",
        include_str!("../lib/Utils/Containers/Internal/State.hs"),
    ),
    (
        "Utils.Containers.Internal.StrictMaybe",
        include_str!("../lib/Utils/Containers/Internal/StrictMaybe.hs"),
    ),
    (
        "Utils.Containers.Internal.StrictPair",
        include_str!("../lib/Utils/Containers/Internal/StrictPair.hs"),
    ),
];

struct Loaded {
    name: String,
    stem: String,
    root: CstNode,
    /// The path as the caller gave it. `None` for a module of the base library.
    path: Option<PathBuf>,
    inline_hints: BTreeMap<String, InlineHint>,
    /// The methods the `MIMOID_REQUIRED` pragmas of a base library module name.
    required: BTreeSet<String>,
    /// Whether the module needs [`READ_MODULE`].
    may_read: bool,
    /// Whether the module needs [`LITERAL_MODULE`].
    has_long_string: bool,
}

/// The methods named by `{-# MIMOID_REQUIRED put, get #-}` in the classes of a base library
/// module: an instance without a definition of them is an error (ADR 0207, ADR 0211).
/// The pragma is not read in the sources of the caller.
fn collect_required_methods(source: &str) -> BTreeSet<String> {
    source
        .split("{-# MIMOID_REQUIRED ")
        .skip(1)
        .filter_map(|rest| rest.split_once("#-}"))
        .flat_map(|(names, _)| names.split(','))
        .map(|n| n.trim().to_owned())
        .collect()
}

impl Loaded {
    const fn is_lib(&self) -> bool {
        self.path.is_none()
    }

    fn name_error(&self, e: &str) -> String {
        name_module_error(&self.name, self.path.as_deref(), e)
    }
}

/// The error `e` of a module, with the file of the module, or with the name of the module when
/// it is in the base library (ADR 0290), or `<Paths_x>` for a module that the frontend made
/// (ADR 0215). Only the callers that go through the modules one by
/// one use this, so an error gets one name.
pub(crate) fn name_module_error(module: &str, path: Option<&Path>, e: &str) -> String {
    match path {
        Some(path) => with_source_path(path, e),
        None if module.starts_with("Paths_") => {
            with_source_path(Path::new(&format!("<{module}>")), e)
        }
        None => format!("in the base library module {module}: {e}"),
    }
}

pub(crate) fn module_name(root: &CstNode) -> String {
    root.child_rule("ModId")
        .map_or_else(|| "Main".to_owned(), |m| m.collect_text().trim().to_owned())
}

/// Collects `{-# INLINE ... #-}`, `{-# INLINABLE ... #-}`, and `{-# NOINLINE ... #-}` pragmas
/// from a Haskell source file, mapping each identifier to its `InlineHint`.
pub fn collect_inline_pragmas(source: &str) -> BTreeMap<String, InlineHint> {
    let mut hints = BTreeMap::new();
    for range in pragmas(source) {
        parse_inline_pragma_body(source[range].trim(), &mut hints);
    }
    hints
}

/// Where the texts between `{-#` and `#-}` are in a Haskell source file.
pub(crate) fn pragmas(source: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        if i + 1 < len && bytes[i] == b'-' && bytes[i + 1] == b'-' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < len && bytes[i] == b'{' && bytes[i + 1] == b'-' {
            if i + 2 < len && bytes[i + 2] == b'#' {
                let pragma_start = i + 3;
                if let Some(rel_end) = source[pragma_start..].find("#-}") {
                    found.push(pragma_start..pragma_start + rel_end);
                    i = pragma_start + rel_end + 3;
                    continue;
                }
            }
            let mut depth = 1usize;
            i += 2;
            while i + 1 < len && depth > 0 {
                if bytes[i] == b'{' && bytes[i + 1] == b'-' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'-' && bytes[i + 1] == b'}' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                i = len;
            }
            continue;
        }
        if bytes[i] == b'"' {
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        i += 1;
    }

    found
}

fn parse_inline_pragma_body(pragma: &str, hints: &mut BTreeMap<String, InlineHint>) {
    let mut parts = pragma.splitn(2, char::is_whitespace);
    let Some(kw) = parts.next() else {
        return;
    };
    let hint = if kw.eq_ignore_ascii_case("INLINE") {
        InlineHint::Always
    } else if kw.eq_ignore_ascii_case("INLINABLE") || kw.eq_ignore_ascii_case("INLINEABLE") {
        InlineHint::Inlinable
    } else if kw.eq_ignore_ascii_case("NOINLINE") || kw.eq_ignore_ascii_case("NOTINLINE") {
        InlineHint::Never
    } else {
        return;
    };
    let mut rest = parts.next().unwrap_or("").trim();
    if rest.len() >= 7
        && rest[..7].eq_ignore_ascii_case("CONLIKE")
        && rest[7..]
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || c == '[')
    {
        rest = rest[7..].trim();
    }
    if rest.starts_with('[')
        && let Some(end_bracket) = rest.find(']')
    {
        rest = rest[end_bracket + 1..].trim();
    }
    for token in rest.split(|c: char| c.is_whitespace() || c == ',') {
        let ident = token.trim();
        if ident.is_empty() {
            continue;
        }
        let ident = ident
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(ident)
            .trim();
        if !ident.is_empty() {
            hints.insert(ident.to_owned(), hint);
        }
    }
}

/// A module after type inference: the CST with its derived instances, and what
/// inference recorded on it.
pub struct Analyzed {
    pub name: String,
    pub sym: String,
    pub is_lib: bool,
    /// The path as the caller gave it. `None` for a module of the base library.
    pub path: Option<PathBuf>,
    pub is_entry: bool,
    pub root: CstNode,
    pub info: TypeInfo,
    pub inline_hints: BTreeMap<String, InlineHint>,
    /// What the bodies need that are inferred at their first use (ADR 0283).
    pub env: Option<RefCell<ModuleEnv>>,
}

/// Type-checks the user sources with the base library modules they import, in import
/// order, and returns the inference results of each module.
pub fn check_program<I: ToSourceText>(files: &[I]) -> Result<Vec<(String, TypeInfo)>, String> {
    let (_, mods) = analyze_program(files)?;
    Ok(mods.into_iter().map(|m| (m.name, m.info)).collect())
}

/// Validates that a user Haskell source conforms to `StrictHaskell2010` (no `{-# LANGUAGE ... #-}`
/// pragmas and no `foreign import` FFI declarations).
pub fn validate_strict_haskell2010(source: &str) -> Result<(), String> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut prev_word = String::new();
    let mut prev_was_ident_char = false;

    while i < len {
        // Line comment `-- ...`
        if i + 1 < len && bytes[i] == b'-' && bytes[i + 1] == b'-' {
            prev_word.clear();
            prev_was_ident_char = false;
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment or pragma `{- ... -}` / `{-# ... #-}`
        if i + 1 < len && bytes[i] == b'{' && bytes[i + 1] == b'-' {
            prev_word.clear();
            prev_was_ident_char = false;
            if i + 2 < len && bytes[i + 2] == b'#' {
                let pragma_start = i + 3;
                if let Some(rel_end) = source[pragma_start..].find("#-}") {
                    let pragma = &source[pragma_start..pragma_start + rel_end];
                    let first_word = pragma
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                        .find(|w| !w.is_empty());
                    if first_word.is_some_and(|w| w.eq_ignore_ascii_case("LANGUAGE")) {
                        return Err(format!(
                            "StrictHaskell2010 rejects GHC LANGUAGE pragma: {{-#{}#-}}",
                            pragma.trim()
                        ));
                    }
                    i = pragma_start + rel_end + 3;
                    continue;
                }
            }
            let mut depth = 1usize;
            i += 2;
            while i + 1 < len && depth > 0 {
                if bytes[i] == b'{' && bytes[i + 1] == b'-' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'-' && bytes[i + 1] == b'}' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                i = len;
            }
            continue;
        }
        // String literal
        if bytes[i] == b'"' {
            prev_word.clear();
            prev_was_ident_char = false;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Char literal (when `'` is not a prime suffix on an identifier)
        if bytes[i] == b'\'' && !prev_was_ident_char {
            prev_word.clear();
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                } else if bytes[i] == b'\'' {
                    i += 1;
                    break;
                } else if bytes[i] == b'\n' {
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Identifier / keyword token
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            i += 1;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'\'')
            {
                i += 1;
            }
            let word = &source[start..i];
            if prev_word == "foreign" && word == "import" {
                return Err("StrictHaskell2010 rejects FFI declaration 'foreign import'".to_owned());
            }
            prev_word.clear();
            prev_word.push_str(word);
            prev_was_ident_char = true;
            continue;
        }
        if bytes[i].is_ascii_alphanumeric() {
            prev_was_ident_char = true;
            prev_word.clear();
            i += 1;
            continue;
        }
        if !bytes[i].is_ascii_whitespace() {
            prev_word.clear();
        }
        prev_was_ident_char = false;
        i += 1;
    }
    Ok(())
}

/// Type-checks the program and keeps what the lowering needs: the program-wide
/// declarations and the modules in import order.
pub fn analyze_program<I: ToSourceText>(files: &[I]) -> Result<(Program, Vec<Analyzed>), String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    analyze_sources(&sources, &HaskellCompileOptions::default())
}

fn normalize_external_ty(ty: &crate::types::Ty) -> crate::types::Ty {
    use crate::types::Ty;
    match ty {
        Ty::Con(c) if !c.contains('.') => match c.as_str() {
            "Int" | "Double" | "Float" | "Char" | "Bool" | "Integer" | "Ordering" | "IO"
            | "Maybe" | "Either" | "Word" => Ty::Con(format!("Prelude.{c}")),
            "String" => crate::types::list(Ty::Con("Prelude.Char".to_owned())),
            _ => ty.clone(),
        },
        Ty::App(f, a) => Ty::App(
            Box::new(normalize_external_ty(f)),
            Box::new(normalize_external_ty(a)),
        ),
        Ty::Forall(q) => q.map(&normalize_external_ty),
        _ => ty.clone(),
    }
}

fn normalize_external_scheme(scheme: &Scheme) -> Scheme {
    Scheme {
        ngen: scheme.ngen,
        preds: scheme
            .preds
            .iter()
            .map(|p| p.map(normalize_external_ty))
            .collect(),
        equalities: map_equalities(&scheme.equalities, normalize_external_ty),
        ty: normalize_external_ty(&scheme.ty),
    }
}

fn inject_external_symbols(
    ifaces: &mut BTreeMap<String, ModIface>,
    symbols: &[HaskellExternalSymbol],
    only_prelude: bool,
) {
    for sym in symbols {
        let mod_name = if sym.module_name.is_empty() {
            "Prelude"
        } else {
            sym.module_name.as_str()
        };
        if (mod_name == "Prelude") != only_prelude {
            continue;
        }
        let iface = ifaces
            .entry(mod_name.to_owned())
            .or_insert_with(|| ModIface {
                name: mod_name.to_owned(),
                ..ModIface::default()
            });
        let scheme = normalize_external_scheme(&sym.scheme);
        let arity = scheme.ty.arity();
        iface.values.insert(
            sym.name.clone(),
            Arc::new(ValInfo {
                name: sym.name.clone(),
                module: mod_name.to_owned(),
                scheme,
                kind: ValKind::Fn {
                    sym: sym.core_symbol.clone(),
                    arity,
                },
            }),
        );
    }
}

struct LoadedProgram {
    loaded: Vec<Loaded>,
    ext: BTreeMap<String, ExtensionSet>,
    external_modules: BTreeSet<String>,
}

/// Parses text that CPP has already gone through.
type ParseModuleFn<'a> = dyn FnMut(&str) -> Result<CstNode, String> + 'a;

/// The library modules that only work with `MIMOID_FFI`. A program that imports one has the
/// library of a program with `foreign` declarations (ADR 0184).
const FFI_LIBRARY: &[&str] = &[
    "Foreign",
    "Foreign.C.ConstPtr",
    "Foreign.C.Error",
    "Foreign.C.String",
    "Foreign.C.Types",
    "Foreign.ForeignPtr",
    "Foreign.Marshal.Array",
    "Foreign.StablePtr",
    "GHC.Foreign",
];

/// The names that library modules have only with `MIMOID_FFI`. A module that imports one of the
/// modules and says one of its names has the same effect as an import of `FFI_LIBRARY`.
const FFI_NAMES: &[(&str, &[&str])] = &[
    ("Data.ByteString", FFI_BYTES),
    ("Data.ByteString.Char8", FFI_BYTES),
    ("Data.ByteString.Short", FFI_BYTES),
    (
        "Data.ByteString.Unsafe",
        &[
            "unsafePackCString",
            "unsafePackMallocCString",
            "unsafeUseAsCString",
        ],
    ),
    ("Foreign.Marshal.Alloc", &["finalizerFree"]),
    ("Foreign.Marshal.Utils", &["maybePeek", "maybeWith"]),
    (
        "Foreign.Ptr",
        &[
            "FunPtr",
            "IntPtr",
            "WordPtr",
            "alignPtr",
            "castFunPtr",
            "castFunPtrToPtr",
            "castPtrToFunPtr",
            "intPtrToPtr",
            "nullFunPtr",
            "ptrToIntPtr",
            "ptrToWordPtr",
            "wordPtrToPtr",
        ],
    ),
];

const FFI_BYTES: &[&str] = &[
    "packCString",
    "packCStringLen",
    "useAsCString",
    "useAsCStringLen",
];

/// Whether the module says a name of [`FFI_NAMES`], with or without a qualifier.
fn says_ffi_name(root: &CstNode) -> bool {
    fn says(n: &CstNode, names: &[&str]) -> bool {
        if n.children.is_empty() {
            return n
                .text
                .split_whitespace()
                .any(|t| names.contains(&t.rsplit('.').next().unwrap_or(t)));
        }
        n.children.iter().any(|c| says(c, names))
    }
    let imports = imports_of(root);
    let names: Vec<&str> = FFI_NAMES
        .iter()
        .filter(|(module, _)| imports.iter().any(|m| m == module))
        .flat_map(|(_, names)| *names)
        .copied()
        .collect();
    !names.is_empty() && says(root, &names)
}

/// The modules that hold only the `NFData` instances for the types of a module, each after that
/// module. A program loads one when it loads both that module and `Control.DeepSeq.Internal`, so
/// the programs that do not name `NFData` pay nothing for them (ADR 0211).
const DEEPSEQ_INSTANCES: &[(&str, &str)] = &[
    ("Data.ByteString.Internal", "Control.DeepSeq.ByteString"),
    (
        "Data.ByteString.Lazy.Internal",
        "Control.DeepSeq.LazyByteString",
    ),
    ("Data.Complex", "Control.DeepSeq.Complex"),
    ("Data.Fixed", "Control.DeepSeq.Fixed"),
    ("Data.Graph", "Control.DeepSeq.Graph"),
    ("Data.IntMap.Internal", "Control.DeepSeq.IntMap"),
    ("Data.IntSet.Internal", "Control.DeepSeq.IntSet"),
    ("Data.Map.Internal", "Control.DeepSeq.Map"),
    ("Data.Sequence.Internal", "Control.DeepSeq.Sequence"),
    ("Data.Set.Internal", "Control.DeepSeq.Set"),
    ("Data.Tree", "Control.DeepSeq.Tree"),
    ("Data.Text.Internal", "Control.DeepSeq.Text"),
    ("Data.Text.Internal.Lazy", "Control.DeepSeq.LazyText"),
    ("Data.Vector", "Control.DeepSeq.Vector"),
    ("Foreign.C.Types", "Control.DeepSeq.CTypes"),
];

/// The instances of `Read` for types that programs also use without reading them (ADR 0197). They
/// come with [`READ_MODULE`].
const READ_INSTANCES: &[(&str, &str)] = &[
    ("Control.Applicative", "GHC.Internal.Read.Applicative"),
    ("Data.Array.Base", "GHC.Internal.Read.UArray"),
    ("Data.ByteString.Internal", "GHC.Internal.Read.ByteString"),
    (
        "Data.ByteString.Lazy.Internal",
        "GHC.Internal.Read.LazyByteString",
    ),
    ("Data.ByteString.Short", "GHC.Internal.Read.ShortByteString"),
    ("Data.Complex", "GHC.Internal.Read.Complex"),
    ("Data.Graph", "GHC.Internal.Read.Graph"),
    ("Data.IntMap.Internal", "GHC.Internal.Read.IntMap"),
    ("Data.IntSet.Internal", "GHC.Internal.Read.IntSet"),
    ("Data.Map.Internal", "GHC.Internal.Read.Map"),
    ("Data.Monoid", "GHC.Internal.Read.Monoid"),
    ("Data.Semigroup", "GHC.Internal.Read.DataSemigroup"),
    ("Data.Sequence.Internal", "GHC.Internal.Read.Sequence"),
    ("Data.Set.Internal", "GHC.Internal.Read.Set"),
    ("Data.Text.Internal", "GHC.Internal.Read.Text"),
    ("Data.Text.Lazy", "GHC.Internal.Read.LazyText"),
    ("Data.Tree", "GHC.Internal.Read.Tree"),
    ("Data.Version", "GHC.Internal.Read.Version"),
    ("GHC.Arr", "GHC.Internal.Read.Array"),
    ("System.Directory", "GHC.Internal.Read.Directory"),
    (GENERICS, "GHC.Internal.Read.Generics"),
    (
        "GHC.Internal.Data.Semigroup.Internal",
        "GHC.Internal.Read.Semigroup",
    ),
];

/// The class `Read` with its functions, and the instances that are not in the Prelude.
pub(crate) const READ_MODULE: &str = "GHC.Read";

/// The class `Generic` (ADR 0221).
pub(crate) const GENERICS: &str = "GHC.Generics";

/// What [`READ_MODULE`] exports, and what the derived instances of `Read` use.
pub(crate) const READ_INTERNAL: &str = "GHC.Internal.Read";

/// Whether the source of the caller may read a value. An instance of `Read` is only needed for a
/// constraint, which comes from one of these names: in the module itself, or in a module of the
/// caller that it imports. `Text.Read` and `GHC.Read` have `Read` in their own names. A program
/// without them does not load the instances.
fn may_read(source: &str) -> bool {
    const NAMES: &[&str] = &[
        "Read",
        "Read1",
        "Read2",
        "lex",
        "read",
        "readIO",
        "readList",
        "readLn",
        "readParen",
        "reads",
    ];
    // Those of the class, and of Data.Functor.Classes.
    const PREFIXES: &[&str] = &[
        "liftRead",
        "readBinary",
        "readPrec",
        "readUnary",
        "readsBinary",
        "readsPrec",
        "readsUnary",
    ];
    source
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '\'')
        .any(|word| NAMES.contains(&word) || PREFIXES.iter().any(|p| word.starts_with(p)))
}

/// The modules of the classes that have modules of instances, and those modules, each after the
/// module of its type.
const INSTANCE_TABLES: &[(&str, &[(&str, &str)])] = &[
    ("Control.DeepSeq.Internal", DEEPSEQ_INSTANCES),
    (READ_MODULE, READ_INSTANCES),
    (
        "Control.Monad.State.Class",
        &[
            (
                "Control.Monad.Trans.RWS.CPS",
                "GHC.Internal.Mtl.State.RWS.CPS",
            ),
            (
                "Control.Monad.Trans.RWS.Lazy",
                "GHC.Internal.Mtl.State.RWS.Lazy",
            ),
            (
                "Control.Monad.Trans.RWS.Strict",
                "GHC.Internal.Mtl.State.RWS.Strict",
            ),
            ("Control.Monad.Trans.Cont", "GHC.Internal.Mtl.State.Cont"),
            (
                "Control.Monad.Trans.Except",
                "GHC.Internal.Mtl.State.Except",
            ),
            (
                "Control.Monad.Trans.Identity",
                "GHC.Internal.Mtl.State.Identity",
            ),
            ("Control.Monad.Trans.Maybe", "GHC.Internal.Mtl.State.Maybe"),
            (
                "Control.Monad.Trans.Reader",
                "GHC.Internal.Mtl.State.Reader",
            ),
            (
                "Control.Monad.Trans.Writer.CPS",
                "GHC.Internal.Mtl.State.Writer.CPS",
            ),
            (
                "Control.Monad.Trans.Writer.Lazy",
                "GHC.Internal.Mtl.State.Writer.Lazy",
            ),
            (
                "Control.Monad.Trans.Writer.Strict",
                "GHC.Internal.Mtl.State.Writer.Strict",
            ),
            ("Control.Monad.Trans.Accum", "GHC.Internal.Mtl.State.Accum"),
            (
                "Control.Monad.Trans.Select",
                "GHC.Internal.Mtl.State.Select",
            ),
        ],
    ),
    (
        "Control.Monad.Reader.Class",
        &[
            (
                "Control.Monad.Trans.RWS.CPS",
                "GHC.Internal.Mtl.Reader.RWS.CPS",
            ),
            (
                "Control.Monad.Trans.RWS.Lazy",
                "GHC.Internal.Mtl.Reader.RWS.Lazy",
            ),
            (
                "Control.Monad.Trans.RWS.Strict",
                "GHC.Internal.Mtl.Reader.RWS.Strict",
            ),
            ("Control.Monad.Trans.Cont", "GHC.Internal.Mtl.Reader.Cont"),
            (
                "Control.Monad.Trans.Except",
                "GHC.Internal.Mtl.Reader.Except",
            ),
            (
                "Control.Monad.Trans.Identity",
                "GHC.Internal.Mtl.Reader.Identity",
            ),
            ("Control.Monad.Trans.Maybe", "GHC.Internal.Mtl.Reader.Maybe"),
            (
                "Control.Monad.Trans.State.Lazy",
                "GHC.Internal.Mtl.Reader.State.Lazy",
            ),
            (
                "Control.Monad.Trans.State.Strict",
                "GHC.Internal.Mtl.Reader.State.Strict",
            ),
            (
                "Control.Monad.Trans.Writer.CPS",
                "GHC.Internal.Mtl.Reader.Writer.CPS",
            ),
            (
                "Control.Monad.Trans.Writer.Lazy",
                "GHC.Internal.Mtl.Reader.Writer.Lazy",
            ),
            (
                "Control.Monad.Trans.Writer.Strict",
                "GHC.Internal.Mtl.Reader.Writer.Strict",
            ),
            ("Control.Monad.Trans.Accum", "GHC.Internal.Mtl.Reader.Accum"),
            (
                "Control.Monad.Trans.Select",
                "GHC.Internal.Mtl.Reader.Select",
            ),
        ],
    ),
    (
        "Control.Monad.Writer.Class",
        &[
            (
                "Control.Monad.Trans.RWS.CPS",
                "GHC.Internal.Mtl.Writer.RWS.CPS",
            ),
            (
                "Control.Monad.Trans.RWS.Lazy",
                "GHC.Internal.Mtl.Writer.RWS.Lazy",
            ),
            (
                "Control.Monad.Trans.RWS.Strict",
                "GHC.Internal.Mtl.Writer.RWS.Strict",
            ),
            (
                "Control.Monad.Trans.Except",
                "GHC.Internal.Mtl.Writer.Except",
            ),
            (
                "Control.Monad.Trans.Identity",
                "GHC.Internal.Mtl.Writer.Identity",
            ),
            ("Control.Monad.Trans.Maybe", "GHC.Internal.Mtl.Writer.Maybe"),
            (
                "Control.Monad.Trans.Reader",
                "GHC.Internal.Mtl.Writer.Reader",
            ),
            (
                "Control.Monad.Trans.State.Lazy",
                "GHC.Internal.Mtl.Writer.State.Lazy",
            ),
            (
                "Control.Monad.Trans.State.Strict",
                "GHC.Internal.Mtl.Writer.State.Strict",
            ),
            ("Control.Monad.Trans.Accum", "GHC.Internal.Mtl.Writer.Accum"),
        ],
    ),
    (
        "Control.Monad.Error.Class",
        &[
            (
                "Control.Monad.Trans.Identity",
                "GHC.Internal.Mtl.Error.Identity",
            ),
            ("Control.Monad.Trans.Maybe", "GHC.Internal.Mtl.Error.Maybe"),
            (
                "Control.Monad.Trans.Reader",
                "GHC.Internal.Mtl.Error.Reader",
            ),
            (
                "Control.Monad.Trans.RWS.Lazy",
                "GHC.Internal.Mtl.Error.RWS.Lazy",
            ),
            (
                "Control.Monad.Trans.RWS.Strict",
                "GHC.Internal.Mtl.Error.RWS.Strict",
            ),
            (
                "Control.Monad.Trans.State.Lazy",
                "GHC.Internal.Mtl.Error.State.Lazy",
            ),
            (
                "Control.Monad.Trans.State.Strict",
                "GHC.Internal.Mtl.Error.State.Strict",
            ),
            (
                "Control.Monad.Trans.Writer.Lazy",
                "GHC.Internal.Mtl.Error.Writer.Lazy",
            ),
            (
                "Control.Monad.Trans.Writer.Strict",
                "GHC.Internal.Mtl.Error.Writer.Strict",
            ),
            (
                "Control.Monad.Trans.RWS.CPS",
                "GHC.Internal.Mtl.Error.RWS.CPS",
            ),
            (
                "Control.Monad.Trans.Writer.CPS",
                "GHC.Internal.Mtl.Error.Writer.CPS",
            ),
            ("Control.Monad.Trans.Accum", "GHC.Internal.Mtl.Error.Accum"),
        ],
    ),
    (
        "Control.Monad.Cont.Class",
        &[
            ("Control.Monad.Trans.Except", "GHC.Internal.Mtl.Cont.Except"),
            (
                "Control.Monad.Trans.Identity",
                "GHC.Internal.Mtl.Cont.Identity",
            ),
            ("Control.Monad.Trans.Maybe", "GHC.Internal.Mtl.Cont.Maybe"),
            ("Control.Monad.Trans.Reader", "GHC.Internal.Mtl.Cont.Reader"),
            (
                "Control.Monad.Trans.RWS.Lazy",
                "GHC.Internal.Mtl.Cont.RWS.Lazy",
            ),
            (
                "Control.Monad.Trans.RWS.Strict",
                "GHC.Internal.Mtl.Cont.RWS.Strict",
            ),
            (
                "Control.Monad.Trans.State.Lazy",
                "GHC.Internal.Mtl.Cont.State.Lazy",
            ),
            (
                "Control.Monad.Trans.State.Strict",
                "GHC.Internal.Mtl.Cont.State.Strict",
            ),
            (
                "Control.Monad.Trans.Writer.Lazy",
                "GHC.Internal.Mtl.Cont.Writer.Lazy",
            ),
            (
                "Control.Monad.Trans.Writer.Strict",
                "GHC.Internal.Mtl.Cont.Writer.Strict",
            ),
            (
                "Control.Monad.Trans.RWS.CPS",
                "GHC.Internal.Mtl.Cont.RWS.CPS",
            ),
            (
                "Control.Monad.Trans.Writer.CPS",
                "GHC.Internal.Mtl.Cont.Writer.CPS",
            ),
            ("Control.Monad.Trans.Accum", "GHC.Internal.Mtl.Cont.Accum"),
        ],
    ),
    (
        "Control.Monad.RWS.Class",
        &[
            ("Control.Monad.Trans.Except", "GHC.Internal.Mtl.RWS.Except"),
            (
                "Control.Monad.Trans.Identity",
                "GHC.Internal.Mtl.RWS.Identity",
            ),
            ("Control.Monad.Trans.Maybe", "GHC.Internal.Mtl.RWS.Maybe"),
        ],
    ),
    (
        "Control.Monad.Accum",
        &[
            ("Control.Monad.Trans.Maybe", "GHC.Internal.Mtl.Accum.Maybe"),
            ("Control.Monad.Trans.Cont", "GHC.Internal.Mtl.Accum.Cont"),
            (
                "Control.Monad.Trans.Except",
                "GHC.Internal.Mtl.Accum.Except",
            ),
            (
                "Control.Monad.Trans.Identity",
                "GHC.Internal.Mtl.Accum.Identity",
            ),
            (
                "Control.Monad.Trans.RWS.CPS",
                "GHC.Internal.Mtl.Accum.RWS.CPS",
            ),
            (
                "Control.Monad.Trans.RWS.Lazy",
                "GHC.Internal.Mtl.Accum.RWS.Lazy",
            ),
            (
                "Control.Monad.Trans.RWS.Strict",
                "GHC.Internal.Mtl.Accum.RWS.Strict",
            ),
            (
                "Control.Monad.Trans.Reader",
                "GHC.Internal.Mtl.Accum.Reader",
            ),
            (
                "Control.Monad.Trans.Select",
                "GHC.Internal.Mtl.Accum.Select",
            ),
            (
                "Control.Monad.Trans.State.Lazy",
                "GHC.Internal.Mtl.Accum.State.Lazy",
            ),
            (
                "Control.Monad.Trans.State.Strict",
                "GHC.Internal.Mtl.Accum.State.Strict",
            ),
            (
                "Control.Monad.Trans.Writer.CPS",
                "GHC.Internal.Mtl.Accum.Writer.CPS",
            ),
            (
                "Control.Monad.Trans.Writer.Lazy",
                "GHC.Internal.Mtl.Accum.Writer.Lazy",
            ),
            (
                "Control.Monad.Trans.Writer.Strict",
                "GHC.Internal.Mtl.Accum.Writer.Strict",
            ),
        ],
    ),
    (
        "Control.Monad.Select",
        &[
            ("Control.Monad.Trans.Maybe", "GHC.Internal.Mtl.Select.Maybe"),
            ("Control.Monad.Trans.Cont", "GHC.Internal.Mtl.Select.Cont"),
            (
                "Control.Monad.Trans.Except",
                "GHC.Internal.Mtl.Select.Except",
            ),
            (
                "Control.Monad.Trans.Identity",
                "GHC.Internal.Mtl.Select.Identity",
            ),
            (
                "Control.Monad.Trans.Reader",
                "GHC.Internal.Mtl.Select.Reader",
            ),
            (
                "Control.Monad.Trans.State.Lazy",
                "GHC.Internal.Mtl.Select.State.Lazy",
            ),
            (
                "Control.Monad.Trans.State.Strict",
                "GHC.Internal.Mtl.Select.State.Strict",
            ),
            (
                "Control.Monad.Trans.Writer.CPS",
                "GHC.Internal.Mtl.Select.Writer.CPS",
            ),
            (
                "Control.Monad.Trans.Writer.Lazy",
                "GHC.Internal.Mtl.Select.Writer.Lazy",
            ),
            (
                "Control.Monad.Trans.Writer.Strict",
                "GHC.Internal.Mtl.Select.Writer.Strict",
            ),
            (
                "Control.Monad.Trans.RWS.CPS",
                "GHC.Internal.Mtl.Select.RWS.CPS",
            ),
            (
                "Control.Monad.Trans.RWS.Lazy",
                "GHC.Internal.Mtl.Select.RWS.Lazy",
            ),
            (
                "Control.Monad.Trans.RWS.Strict",
                "GHC.Internal.Mtl.Select.RWS.Strict",
            ),
            ("Control.Monad.Trans.Accum", "GHC.Internal.Mtl.Select.Accum"),
        ],
    ),
];

/// The modules of [`INSTANCE_TABLES`] that go with the loaded modules.
fn instance_modules(loaded: &[Loaded]) -> impl Iterator<Item = &'static str> {
    let has = |m: &str| loaded.iter().any(|l| l.name == m);
    INSTANCE_TABLES
        .iter()
        .filter(move |(class, _)| has(class))
        .flat_map(|(_, table)| *table)
        .filter(move |(ty, _)| has(ty))
        .map(|(_, m)| *m)
}

/// The modules of instances that each library module needs before it. It can use an instance if
/// its imports lead to both the class and the type. The modules that a module of instances
/// itself imports come before that module, so they do not wait for it.
fn library_instances(loaded: &[Loaded]) -> BTreeMap<&str, Vec<&'static str>> {
    let imports: BTreeMap<&str, Vec<String>> = loaded
        .iter()
        .map(|l| (l.name.as_str(), imports_of(&l.root)))
        .collect();
    let reach = |start: &str| {
        let mut seen = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(m) = stack.pop() {
            for next in imports.get(m).into_iter().flatten() {
                if seen.insert(next.as_str()) {
                    stack.push(next);
                }
            }
        }
        seen
    };
    let present: Vec<_> = instance_modules(loaded).map(|m| (m, reach(m))).collect();
    if present.is_empty() {
        return BTreeMap::new();
    }
    let mut out = BTreeMap::new();
    for l in loaded.iter().filter(|l| l.is_lib()) {
        let below = reach(&l.name);
        let own = INSTANCE_TABLES.iter().find_map(|(class, table)| {
            table
                .iter()
                .find_map(|(ty, m)| (*m == l.name).then_some((*class, *ty)))
        });
        let needed: Vec<&'static str> = INSTANCE_TABLES
            .iter()
            .filter(|(class, _)| below.contains(class))
            .flat_map(|(_, table)| *table)
            .filter(|(ty, instances)| {
                below.contains(ty)
                    && *instances != l.name
                    && present.iter().any(|(m, inst_below)| {
                        m == instances
                            && !inst_below.contains(l.name.as_str())
                            && !own.is_some_and(|(oc, ot)| {
                                inst_below.contains(oc) && inst_below.contains(ot)
                            })
                    })
            })
            .map(|(_, instances)| *instances)
            .collect();
        if !needed.is_empty() {
            out.insert(l.name.as_str(), needed);
        }
    }
    out
}

fn load_transitive_library_imports(
    loaded: &mut Vec<Loaded>,
    ext: &mut BTreeMap<String, ExtensionSet>,
    external_modules: &BTreeSet<String>,
    options: &HaskellCompileOptions,
    parse_fn: &mut ParseModuleFn<'_>,
) -> Result<(), String> {
    // The names of modules, each with the index of a module that needs it.
    let mut queue: Vec<(String, usize)> = loaded
        .iter()
        .enumerate()
        .flat_map(|(i, l)| imports_of(&l.root).into_iter().map(move |m| (m, i)))
        .collect();
    // The failures of a program throw the exceptions of one module (ADR 0190), and the other
    // has the output of the Prelude (ADR 0196).
    queue.push((EXCEPTION_MODULE.to_owned(), 0));
    queue.push((IO_MODULE.to_owned(), 0));
    let ffi = loaded
        .iter()
        .any(|l| crate::ffi::has_foreign_decls(&l.root) || says_ffi_name(&l.root))
        || queue.iter().any(|(m, _)| FFI_LIBRARY.contains(&m.as_str()));
    if ext.values().any(|e| e.is_on("OverloadedStrings")) {
        queue.push(("Data.String".to_owned(), 0));
    }
    if let Some(i) = loaded.iter().position(|l| l.may_read) {
        queue.push((READ_MODULE.to_owned(), i));
    }
    queue.extend(
        ext.values()
            .flat_map(crate::sugar::implied_modules)
            .map(|m| (m.to_owned(), 0)),
    );
    if let Some(i) = loaded.iter().position(|l| l.has_long_string) {
        queue.push((LITERAL_MODULE.to_owned(), i));
    }
    if ffi {
        queue.push(("GHC.Exts".to_owned(), 0));
    }
    let mut deepseq_internal: Option<(String, usize)> = None;
    loop {
        let Some((m, importer)) = queue.pop().or_else(|| deepseq_internal.take()) else {
            queue.extend(
                instance_modules(loaded)
                    .filter(|m| loaded.iter().all(|l| l.name != *m))
                    .map(|m| (m.to_owned(), 0)),
            );
            if queue.is_empty() {
                break;
            }
            continue;
        };
        if loaded.iter().any(|l| l.name == m) {
            continue;
        }
        if m == "Control.DeepSeq.Internal" && !queue.is_empty() {
            deepseq_internal = Some((m, importer));
            continue;
        }
        if let Some((_, src)) = BASE_LIBRARY.iter().find(|(n, _)| *n == m) {
            let generics =
                m == "Control.DeepSeq.Internal" && loaded.iter().any(|l| l.name == GENERICS);
            let prepared = prepare_library_with(src, ffi, generics)
                .map_err(|e| format!("in the base library module {m}: {e}"))?;
            let root = library_tree(&m, ffi, &prepared.text, parse_fn)
                .map_err(|e| format!("in the base library module {m}: {e}"))?;
            let root = crate::derive::add_derived_instances(root, &prepared.extensions, parse_fn)
                .map_err(|e| format!("in the base library module {m}: {e}"))?;
            let required = collect_required_methods(&prepared.text);
            ext.insert(m.clone(), prepared.extensions);
            let inline_hints = collect_inline_pragmas(src);
            queue.extend(imports_of(&root).into_iter().map(|m| (m, loaded.len())));
            let has_long_string = has_long_string(&root);
            if has_long_string {
                queue.push((LITERAL_MODULE.to_owned(), loaded.len()));
            }
            loaded.push(Loaded {
                may_read: false,
                name: m.clone(),
                stem: m.clone(),
                root,
                path: None,
                inline_hints,
                required,
                has_long_string,
            });
        } else if external_modules.contains(&m) {
            continue;
        } else if let Some(src) = paths_module(&options.packages, &m) {
            let in_paths = |e: String| name_module_error(&m, None, &e);
            let prepared = prepare_library(&src, false).map_err(in_paths)?;
            let root = parse_fn(&prepared.text).map_err(in_paths)?;
            queue.extend(imports_of(&root).into_iter().map(|m| (m, loaded.len())));
            ext.insert(m.clone(), prepared.extensions);
            loaded.push(Loaded {
                may_read: false,
                name: m.clone(),
                stem: m,
                has_long_string: false,
                root,
                path: None,
                inline_hints: BTreeMap::new(),
                required: BTreeSet::new(),
            });
        } else if load_included_module(&m, options, loaded, ext, &mut queue, parse_fn)? {
            continue;
        } else {
            return Err(loaded[importer].name_error(&unknown_module(&m)));
        }
    }
    Ok(())
}

fn load_base_library_module(
    module_name: &str,
    options: &HaskellCompileOptions,
    parse_fn: &mut ParseModuleFn<'_>,
) -> Result<LoadedProgram, String> {
    let Some((_, src)) = BASE_LIBRARY.iter().find(|(n, _)| *n == module_name) else {
        return Err(format!("unknown base library module '{module_name}'"));
    };
    let prepared = prepare_library(src, false)
        .map_err(|e| format!("in the base library module {module_name}: {e}"))?;
    let root = library_tree(module_name, false, &prepared.text, parse_fn)
        .map_err(|e| format!("in the base library module {module_name}: {e}"))?;
    let root = crate::derive::add_derived_instances(root, &prepared.extensions, parse_fn)
        .map_err(|e| format!("in the base library module {module_name}: {e}"))?;
    let required = collect_required_methods(&prepared.text);
    let mut ext: BTreeMap<String, ExtensionSet> = BTreeMap::new();
    ext.insert(module_name.to_owned(), prepared.extensions);
    let inline_hints = collect_inline_pragmas(src);
    let mut loaded = vec![Loaded {
        may_read: false,
        name: module_name.to_owned(),
        stem: module_name.to_owned(),
        has_long_string: has_long_string(&root),
        root,
        path: None,
        inline_hints,
        required,
    }];
    let external_modules: BTreeSet<String> = options
        .external_symbols
        .iter()
        .map(|s| {
            if s.module_name.is_empty() {
                "Prelude".to_owned()
            } else {
                s.module_name.clone()
            }
        })
        .collect();
    load_transitive_library_imports(
        &mut loaded,
        &mut ext,
        &external_modules,
        &HaskellCompileOptions::default(),
        parse_fn,
    )?;
    add_standalone_instances(&mut loaded, &ext, parse_fn)?;
    Ok(LoadedProgram {
        loaded,
        ext,
        external_modules,
    })
}

fn load_sources(
    files: &[SourceText],
    options: &HaskellCompileOptions,
    parse_fn: &mut ParseModuleFn<'_>,
) -> Result<LoadedProgram, String> {
    let mut loaded: Vec<Loaded> = Vec::new();
    let mut ext: BTreeMap<String, ExtensionSet> = BTreeMap::new();
    if options.policy == HaskellSubsetPolicy::StrictHaskell2010 && !options.extensions.is_empty() {
        return Err("StrictHaskell2010 rejects GHC extensions given by the caller".to_owned());
    }
    check_scopes(&options.extensions)?;
    check_packages(&options.packages)?;
    for src in files {
        if options.policy == HaskellSubsetPolicy::StrictHaskell2010 {
            validate_strict_haskell2010(&src.text).map_err(|e| with_source_path(&src.path, &e))?;
        }
        let prepared = prepare_source_for(
            src,
            &options.extensions,
            &options.cpp_defines,
            options.target,
        )
        .map_err(|e| with_source_path(&src.path, &e))?;
        let mut root = parse_fn(&prepared.text).map_err(|e| {
            let hint = syntax_error_hint(&prepared.extensions);
            with_source_path(&src.path, &format!("{e}{hint}"))
        })?;
        crate::lower::check_reserved_names(&root).map_err(|e| with_source_path(&src.path, &e))?;
        crate::sugar::rewrite(&mut root, &prepared.extensions)
            .map_err(|e| with_source_path(&src.path, &e))?;
        let root = crate::derive::add_derived_instances(root, &prepared.extensions, parse_fn)
            .map_err(|e| with_source_path(&src.path, &e))?;
        let stem = src
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Main")
            .to_owned();
        let name = module_name(&root);
        if loaded.iter().any(|l| l.name == name) {
            let e = format!("module '{name}' is given twice");
            return Err(with_source_path(&src.path, &e));
        }
        ext.insert(name.clone(), prepared.extensions);
        let inline_hints = collect_inline_pragmas(&src.text);
        loaded.push(Loaded {
            may_read: may_read(&prepared.text),
            name,
            stem,
            has_long_string: has_long_string(&root),
            root,
            path: Some(src.path.clone()),
            inline_hints,
            required: BTreeSet::new(),
        });
    }
    let external_modules: BTreeSet<String> = options
        .external_symbols
        .iter()
        .map(|s| {
            if s.module_name.is_empty() {
                "Prelude".to_owned()
            } else {
                s.module_name.clone()
            }
        })
        .collect();
    load_transitive_library_imports(&mut loaded, &mut ext, &external_modules, options, parse_fn)?;
    add_standalone_instances(&mut loaded, &ext, parse_fn)?;
    Ok(LoadedProgram {
        loaded,
        ext,
        external_modules,
    })
}

/// Puts an instance in the place of each standalone `deriving`. The type can be in another
/// module, so all of them are loaded (ADR 0221).
fn add_standalone_instances(
    loaded: &mut [Loaded],
    ext: &BTreeMap<String, ExtensionSet>,
    parse_fn: &mut ParseModuleFn<'_>,
) -> Result<(), String> {
    for i in 0..loaded.len() {
        if !standalone::has_standalone(&loaded[i].root) {
            continue;
        }
        let empty_ext = ExtensionSet::default();
        let modules = loaded
            .iter()
            .map(|l| {
                let module = standalone::Module {
                    root: &l.root,
                    extensions: ext.get(&l.name).unwrap_or(&empty_ext),
                };
                (l.name.as_str(), module)
            })
            .collect();
        let l = &loaded[i];
        let root = standalone::add_standalone_instances(&l.name, &modules, parse_fn)
            .map_err(|e| l.name_error(&e))?;
        loaded[i].root = root;
    }
    Ok(())
}

fn analyze_sources(
    files: &[SourceText],
    options: &HaskellCompileOptions,
) -> Result<(Program, Vec<Analyzed>), String> {
    let lp = load_sources(files, options, &mut parse_preprocessed)?;
    analyze_loaded(lp, options, false)
}

fn module_rel_path(module: &str) -> PathBuf {
    let mut rel = PathBuf::new();
    for part in module.split('.') {
        rel.push(part);
    }
    rel.set_extension("hs");
    rel
}

fn load_included_module(
    module: &str,
    options: &HaskellCompileOptions,
    loaded: &mut Vec<Loaded>,
    ext: &mut BTreeMap<String, ExtensionSet>,
    queue: &mut Vec<(String, usize)>,
    parse_fn: &mut ParseModuleFn<'_>,
) -> Result<bool, String> {
    let rel = module_rel_path(module);
    let Some(path) = options
        .include_dirs
        .iter()
        .map(|dir| dir.join(&rel))
        .find(|candidate| candidate.is_file())
    else {
        return Ok(false);
    };
    let src = SourceText::read(&path)?;
    if options.policy == HaskellSubsetPolicy::StrictHaskell2010 {
        validate_strict_haskell2010(&src.text).map_err(|e| with_source_path(&src.path, &e))?;
    }
    let prepared = prepare_source_for(
        &src,
        &options.extensions,
        &options.cpp_defines,
        options.target,
    )
    .map_err(|e| with_source_path(&src.path, &e))?;
    let mut root = parse_fn(&prepared.text).map_err(|e| {
        let hint = syntax_error_hint(&prepared.extensions);
        with_source_path(&src.path, &format!("{e}{hint}"))
    })?;
    crate::lower::check_reserved_names(&root).map_err(|e| with_source_path(&src.path, &e))?;
    crate::sugar::rewrite(&mut root, &prepared.extensions)
        .map_err(|e| with_source_path(&src.path, &e))?;
    let root = crate::derive::add_derived_instances(
        root,
        prepared.extensions.is_on("StrictData"),
        parse_fn,
    )
    .map_err(|e| with_source_path(&src.path, &e))?;
    let declared = module_name(&root);
    if declared != module {
        let e = format!("module name mismatch: file declares '{declared}' instead of '{module}'");
        return Err(with_source_path(&src.path, &e));
    }
    let stem = src
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Main")
        .to_owned();
    let idx = loaded.len();
    queue.extend(imports_of(&root).into_iter().map(|imp| (imp, idx)));
    if prepared.extensions.is_on("OverloadedStrings") {
        queue.push(("Data.String".to_owned(), idx));
    }
    let module_may_read = may_read(&prepared.text);
    if module_may_read {
        queue.push((READ_MODULE.to_owned(), idx));
    }
    queue.extend(
        crate::sugar::implied_modules(&prepared.extensions).map(|imp| (imp.to_owned(), idx)),
    );
    let long_string = has_long_string(&root);
    if long_string {
        queue.push((LITERAL_MODULE.to_owned(), idx));
    }
    if crate::ffi::has_foreign_decls(&root) || says_ffi_name(&root) {
        queue.push(("GHC.Exts".to_owned(), idx));
    }
    ext.insert(module.to_owned(), prepared.extensions);
    let inline_hints = collect_inline_pragmas(&src.text);
    loaded.push(Loaded {
        may_read: module_may_read,
        name: module.to_owned(),
        stem,
        has_long_string: long_string,
        root,
        path: Some(src.path),
        inline_hints,
        required: BTreeSet::new(),
    });
    Ok(true)
}

/// With `only_used`, the bodies of the base library that have known types wait for the lowering,
/// which infers those that the program uses (ADR 0283).
fn analyze_loaded(
    lp: LoadedProgram,
    options: &HaskellCompileOptions,
    only_used: bool,
) -> Result<(Program, Vec<Analyzed>), String> {
    let LoadedProgram {
        loaded,
        ext,
        external_modules,
    } = lp;
    let order = topo_order(&loaded, &ext, &external_modules)?;
    let mut prog = Program::default();
    inject_external_symbols(&mut prog.ifaces, &options.external_symbols, false);
    let mut loaded: Vec<Option<Loaded>> = loaded.into_iter().map(Some).collect();
    let mut mods = Vec::new();
    for i in order {
        let l = loaded[i].take().ok_or("a module is ordered twice")?;
        let name = if l.root.child_rule("ModId").is_some() {
            &l.name
        } else {
            &l.stem
        };
        let sym = symbol(name.split('.'));
        let m = ModSrc {
            name: l.name.clone(),
            sym: sym.clone(),
            root: &l.root,
            is_lib: l.is_lib(),
            extensions: ext.get(&l.name).cloned().unwrap_or_default(),
            required: &l.required,
        };
        let (ti, env) = infer_module(&mut prog, &m, only_used && l.is_lib() && i != 0)
            .map_err(|e| l.name_error(&e))?;
        if l.name == "Prelude" {
            inject_external_symbols(&mut prog.ifaces, &options.external_symbols, true);
        }
        if l.name == EXCEPTION_MODULE {
            show_in_prelude(
                &mut prog.ifaces,
                EXCEPTION_MODULE,
                &["ioError", "userError"],
            );
        }
        if l.name == IO_MODULE {
            show_in_prelude(&mut prog.ifaces, IO_MODULE, PRELUDE_IO);
        }
        if l.name == READ_INTERNAL {
            show_in_prelude(&mut prog.ifaces, READ_INTERNAL, &["lex", "readParen"]);
            show_in_prelude(&mut prog.ifaces, READ_INTERNAL, READ_IO);
        }
        if l.name == READ_INTERNAL || l.name == SYSTEM_IO {
            show_in(&mut prog.ifaces, READ_INTERNAL, READ_IO, SYSTEM_IO);
        }
        mods.push(Analyzed {
            is_lib: l.is_lib(),
            name: l.name,
            sym,
            path: l.path.clone(),
            is_entry: i == 0,
            root: l.root,
            info: ti,
            inline_hints: l.inline_hints,
            env: env.map(RefCell::new),
        });
    }
    let parts: Vec<_> = mods
        .iter()
        .map(|m: &Analyzed| (m.name.as_str(), &m.root, &m.info))
        .collect();
    crate::infer::assign_class_symbols(&mut prog, &parts);
    Ok((prog, mods))
}

/// Makes `names` of `module` visible from the Prelude, which the module itself uses (ADR 0190,
/// ADR 0196).
fn show_in_prelude(ifaces: &mut BTreeMap<String, ModIface>, module: &str, names: &[&str]) {
    show_in(ifaces, module, names, "Prelude");
}

/// Makes `names` of `module` visible from `into`, if both are there.
fn show_in(ifaces: &mut BTreeMap<String, ModIface>, module: &str, names: &[&str], into: &str) {
    let values: Vec<Arc<ValInfo>> = names
        .iter()
        .filter_map(|n| ifaces.get(module)?.values.get(*n).cloned())
        .collect();
    if let Some(iface) = ifaces.get_mut(into) {
        iface
            .values
            .extend(values.into_iter().map(|v| (v.name.clone(), v)));
    }
}

/// Input and output, with exceptions for the failures (ADR 0196).
const IO_MODULE: &str = "GHC.Internal.IO";

/// The functions of the Prelude that [`IO_MODULE`] has.
const PRELUDE_IO: &[&str] = &[
    "putStr",
    "putStrLn",
    "print",
    "readFile",
    "writeFile",
    "appendFile",
    "putChar",
    "getChar",
    "getLine",
    "getContents",
    "interact",
];

const SYSTEM_IO: &str = "System.IO";

/// The functions of [`READ_INTERNAL`] that the Prelude and [`SYSTEM_IO`] export. A program that
/// reads no value does not load them (ADR 0197).
const READ_IO: &[&str] = &["readIO", "readLn"];

/// The modules that `GHC.Internal.Exception` needs. Every other module comes after it.
const BEFORE_EXCEPTIONS: &[&str] = &[
    "GHC.Prim",
    "Prelude",
    "GHC.Internal.Handle",
    "GHC.Int",
    "GHC.Internal.CInt",
    EXCEPTION_MODULE,
];

/// The modules that [`IO_MODULE`] needs in addition. Every other module comes after it.
const BEFORE_IO: &[&str] = &["GHC.Internal.IOError", "GHC.IO.Encoding", IO_MODULE];

/// The modules `l` needs before it. A string literal under `OverloadedStrings` uses the
/// instances of `IsString`, which are visible whatever the module imports. So are the loaded
/// `instances`, those of `Control.DeepSeq` and of `Read`. A long string uses the functions of [`LITERAL_MODULE`] (ADR 0219).
fn dependencies(
    l: &Loaded,
    ext: &BTreeMap<String, ExtensionSet>,
    instances: &[&str],
) -> Vec<String> {
    let mut out = imports_of(&l.root);
    let name = l.name.as_str();
    if BEFORE_IO.contains(&name) {
        out.push(EXCEPTION_MODULE.to_owned());
    } else if !BEFORE_EXCEPTIONS.contains(&name) {
        out.push(IO_MODULE.to_owned());
    }
    if !l.is_lib() {
        out.extend(instances.iter().map(|m| (*m).to_owned()));
    }
    if !l.is_lib()
        && ext
            .get(&l.name)
            .is_some_and(|e| e.is_on("OverloadedStrings"))
    {
        out.push("Data.String".to_owned());
    }
    if let Some(e) = ext.get(&l.name).filter(|_| !l.is_lib()) {
        out.extend(crate::sugar::implied_modules(e).map(str::to_owned));
    }
    if l.has_long_string {
        out.push(LITERAL_MODULE.to_owned());
    }
    out
}

fn topo_order(
    loaded: &[Loaded],
    ext: &BTreeMap<String, ExtensionSet>,
    external_modules: &BTreeSet<String>,
) -> Result<Vec<usize>, String> {
    let index: BTreeMap<&str, usize> = loaded
        .iter()
        .enumerate()
        .map(|(i, l)| (l.name.as_str(), i))
        .collect();
    let mut instances: Vec<&str> = instance_modules(loaded).collect();
    if index.contains_key(READ_MODULE) {
        instances.push(READ_MODULE);
    }
    let library = library_instances(loaded);
    let modules: Vec<(&str, Vec<String>)> = loaded
        .iter()
        .map(|l| {
            let mut needed = dependencies(l, ext, &instances);
            if let Some(more) = library.get(l.name.as_str()) {
                needed.extend(more.iter().map(|m| (*m).to_owned()));
            }
            (l.name.as_str(), needed)
        })
        .collect();
    let mut done = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    let mut out = Vec::new();
    /// An error comes with the index of the module that it is in.
    fn visit(
        i: usize,
        modules: &[(&str, Vec<String>)],
        index: &BTreeMap<&str, usize>,
        external_modules: &BTreeSet<String>,
        done: &mut BTreeSet<usize>,
        visiting: &mut BTreeSet<usize>,
        out: &mut Vec<usize>,
    ) -> Result<(), (usize, String)> {
        if done.contains(&i) {
            return Ok(());
        }
        if !visiting.insert(i) {
            return Err((i, format!("import cycle through module '{}'", modules[i].0)));
        }
        for m in &modules[i].1 {
            if let Some(&j) = index.get(m.as_str()) {
                visit(j, modules, index, external_modules, done, visiting, out)?;
            } else if !external_modules.contains(m) {
                return Err((i, unknown_module(m)));
            }
        }
        visiting.remove(&i);
        done.insert(i);
        out.push(i);
        Ok(())
    }
    for i in 0..loaded.len() {
        visit(
            i,
            &modules,
            &index,
            external_modules,
            &mut done,
            &mut visiting,
            &mut out,
        )
        .map_err(|(i, e)| loaded[i].name_error(&e))?;
    }
    Ok(out)
}

/// Type-checks the user sources together with the base library modules they import,
/// then lowers the whole program, directed by the inferred types, into one module whose
/// entry is the first source's `main`. Parsing and lowering run on a thread with a large
/// stack (ADR 0059).
pub fn compile_program<I: ToSourceText>(
    files: &[I],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    with_compile_stack(|| compile_sources(&sources))
}

/// Compiles user Haskell sources into `FrontendCoreModule`, restricting exports when `exports` is non-empty.
pub fn compile_program_with_exports<I: ToSourceText>(
    files: &[I],
    exports: &[String],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    with_compile_stack(|| {
        compile_sources_with_exports(&sources, exports, &HaskellCompileOptions::default())
    })
}

/// [`compile_program_with_exports`] with the options of the caller (ADR 0189).
pub fn compile_program_with_exports_and_options<I: ToSourceText>(
    files: &[I],
    exports: &[String],
    options: &HaskellCompileOptions,
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    with_compile_stack(|| compile_sources_with_exports(&sources, exports, options))
}

/// [`compile_program_with_exports_and_options`], with the interface and the C side of the
/// `foreign` declarations (ADR 0184).
pub fn compile_program_to_output<I: ToSourceText>(
    files: &[I],
    exports: &[String],
    options: &HaskellCompileOptions,
) -> Result<HaskellCompileOutput, String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    with_compile_stack(|| compile_whole_program(&sources, exports, options))
}

/// Type-checks and lowers Haskell sources with the given subset policy and external
/// symbol injections, returning both the polymorphic `HaskellInterface` and `FrontendCoreModule`.
pub fn compile_program_with_options<I: ToSourceText>(
    files: &[I],
    options: &HaskellCompileOptions,
) -> Result<HaskellCompileOutput, String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    let options = options.clone();
    with_compile_stack(move || compile_sources_with_options(&sources, &options))
}

/// Type-checks and lowers Haskell sources using an external CBOR CST `parser` hook
/// (`(HASKELL_GRAMMAR, source) -> CBOR bytes`), without requiring `libpeghs` (ADR 0119).
#[allow(clippy::type_complexity)]
pub fn compile_program_with_parser_and_options<I: ToSourceText>(
    files: &[I],
    options: &HaskellCompileOptions,
    parser: &crate::lower::CborParserFn,
) -> Result<HaskellCompileOutput, String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    let loaded = load_sources(&sources, options, &mut |text| {
        parse_preprocessed_with_parser(text, parser)
    })?;
    let options = options.clone();
    with_compile_stack(move || compile_loaded_with_options(loaded, &options))
}

/// Compiles a named module from the embedded `BASE_LIBRARY` together with its transitive
/// `BASE_LIBRARY` imports with `is_lib: true` (ADR 0140), skipping `validate_strict_haskell2010`
/// and `check_reserved_names` while leaving user-source APIs strict.
#[allow(clippy::type_complexity)]
pub fn compile_base_library_module_with_parser_and_options(
    module_name: &str,
    options: &HaskellCompileOptions,
    parser: &crate::lower::CborParserFn,
) -> Result<HaskellCompileOutput, String> {
    let loaded = load_base_library_module(module_name, options, &mut |text| {
        parse_preprocessed_with_parser(text, parser)
    })?;
    let options = options.clone();
    with_compile_stack(move || compile_loaded_with_options(loaded, &options))
}

fn build_haskell_interface(prog: &Program, module_name: &str) -> HaskellInterface {
    let is_typeable = |i: &&InstInfo| i.class == TYPEABLE;
    let written = prog.instances.iter().filter(|i| !is_typeable(i));
    let instances = written
        .chain(prog.instances.iter().filter(is_typeable))
        .map(|i| HaskellInstanceSig {
            class: i.class.clone(),
            module: i.module.clone(),
            ngen: i.ngen,
            heads: i.heads.clone(),
            context: i.context.clone(),
            equalities: i.equalities.clone(),
            overlap: i.overlap,
            core_symbol: i.sym.clone(),
        })
        .collect();
    let family_instances = prog.family_instances.values().flatten().cloned().collect();
    let class_fundeps = prog
        .classes
        .values()
        .filter(|c| !c.fundeps.is_empty())
        .map(|c| (c.name.clone(), c.fundeps.clone()))
        .collect();
    let dependent = dependent_classes(prog.classes.values());
    let class_supers = prog
        .classes
        .values()
        .filter(|c| c.supers.iter().any(|s| dependent.contains(&s.class)))
        .map(|c| (c.name.clone(), c.supers.clone()))
        .collect();
    let shown = prog.ifaces.get(module_name).cloned().map(|mut i| {
        i.hide_library_only();
        i
    });
    let Some(iface) = shown else {
        return HaskellInterface {
            module_name: module_name.to_owned(),
            exports: Vec::new(),
            data_types: Vec::new(),
            instance_table: instances,
            instances: Vec::new(),
            family_instances,
            class_fundeps,
            class_supers,
        };
    };
    let exports = iface
        .values
        .iter()
        .filter_map(|(name, info)| match &info.kind {
            ValKind::Fn { sym, arity } => Some(HaskellExportSig {
                name: name.clone(),
                core_symbol: sym.clone(),
                arity: *arity,
                scheme: info.scheme.clone(),
            }),
            _ => None,
        })
        .collect();
    let data_types = iface
        .types
        .iter()
        .filter(|(name, _)| module_name != "Prelude" || !is_hidden_in_prelude(name))
        .filter_map(|(name, entity)| match entity {
            TypeEntity::Data { qual, arity, ctors } => {
                let is_newtype = ctors
                    .iter()
                    .filter_map(|cname| iface.ctors.get(cname))
                    .any(|c| c.is_newtype);
                let constructors = ctors
                    .iter()
                    .filter_map(|cname| {
                        // Another type can have an exported constructor of the same name.
                        let c = iface.ctors.get(cname).filter(|c| c.type_name == *qual)?;
                        Some(HaskellCtorSig {
                            name: c.name.clone(),
                            arity: c.arity,
                            fields: c.fields.clone(),
                            scheme: c.scheme.clone(),
                            is_existential: c.is_existential(),
                        })
                    })
                    .collect();
                Some(HaskellDataSig {
                    name: name.clone(),
                    qualified_name: qual.clone(),
                    arity: *arity,
                    constructors,
                    declared_constructors: ctors.clone(),
                    is_newtype,
                })
            }
            _ => None,
        })
        .collect();
    HaskellInterface {
        module_name: module_name.to_owned(),
        exports,
        data_types,
        family_instances,
        instance_table: instances,
        instances: Vec::new(),
        class_fundeps,
        class_supers,
    }
}

fn compile_sources(
    files: &[SourceText],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_sources_with_exports(files, &[], &HaskellCompileOptions::default())
}

fn compile_sources_with_exports(
    files: &[SourceText],
    exports: &[String],
    options: &HaskellCompileOptions,
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    Ok(vec![compile_whole_program(files, exports, options)?.core])
}

fn compile_whole_program(
    files: &[SourceText],
    exports: &[String],
    options: &HaskellCompileOptions,
) -> Result<HaskellCompileOutput, String> {
    let lp = load_sources(files, options, &mut parse_preprocessed)?;
    compile_loaded_with_options_and_exports(lp, options, exports, true)
}

fn compile_sources_with_options(
    files: &[SourceText],
    options: &HaskellCompileOptions,
) -> Result<HaskellCompileOutput, String> {
    let lp = load_sources(files, options, &mut parse_preprocessed)?;
    compile_loaded_with_options(lp, options)
}

fn compile_loaded_with_options(
    lp: LoadedProgram,
    options: &HaskellCompileOptions,
) -> Result<HaskellCompileOutput, String> {
    compile_loaded_with_options_and_exports(lp, options, &[], false)
}

fn compile_loaded_with_options_and_exports(
    lp: LoadedProgram,
    options: &HaskellCompileOptions,
    exports: &[String],
    for_host: bool,
) -> Result<HaskellCompileOutput, String> {
    // Without a function to start from, a caller can use every function.
    let only_used = !exports.is_empty() || lp.loaded.first().is_some_and(|l| has_main(&l.root));
    Ok(compile_bodies(lp, options, exports, only_used, for_host)?.0)
}

fn has_main(root: &CstNode) -> bool {
    let exports_main = || {
        let items = root
            .child_rule("ExportList")
            .map(|l| l.child_rules("ExportItem"));
        let names = items
            .into_iter()
            .flatten()
            .filter_map(|i| i.child_rule("QName"));
        names.map(name_of).any(|n| base_of(&n) == "main")
    };
    top_decls(root).iter().any(|td| main_binder(td).is_some())
        || module_name(root) == "Main" && exports_main()
}

/// For the tests of ADR 0283 and ADR 0318: compiles with every body of the base library if
/// `all`, and also returns the names of its functions that were made at their first use.
/// The files after the first count as modules of the base library.
#[doc(hidden)]
pub fn compile_with_bodies<I: ToSourceText>(
    files: &[I],
    options: &HaskellCompileOptions,
    all: bool,
) -> Result<(HaskellCompileOutput, Vec<String>), String> {
    let sources: Vec<SourceText> = files.iter().map(ToSourceText::to_source_text).collect();
    with_compile_stack(|| {
        let mut lp = load_sources(&sources, options, &mut parse_preprocessed)?;
        for l in lp.loaded.iter_mut().take(sources.len()).skip(1) {
            l.path = None;
        }
        compile_bodies(lp, options, &[], !all, false)
    })
}

fn compile_bodies(
    lp: LoadedProgram,
    options: &HaskellCompileOptions,
    exports: &[String],
    only_used: bool,
    for_host: bool,
) -> Result<(HaskellCompileOutput, Vec<String>), String> {
    let (prog, mods) = analyze_loaded(lp, options, only_used)?;
    let entry_name = mods
        .iter()
        .find(|m| m.is_entry)
        .map(|m| m.name.clone())
        .ok_or_else(|| "no entry Haskell module provided".to_owned())?;
    let mut interface = build_haskell_interface(&prog, &entry_name);
    let lms: Vec<crate::lower::LowerModule> = mods
        .iter()
        .map(|m| crate::lower::LowerModule {
            name: &m.name,
            sym: &m.sym,
            is_lib: m.is_lib,
            path: m.path.as_deref(),
            is_entry: m.is_entry,
            root: &m.root,
            info: &m.info,
            inline_hints: &m.inline_hints,
            env: m.env.as_ref(),
        })
        .collect();
    let (core, ffi, lowered) = crate::lower::lower_used_program(
        &prog,
        &lms,
        exports,
        options.keep_all_instances,
        for_host,
    )?;
    // ADR 0240: list only the instances whose dictionary the drop of ADR 0178 left.
    let defined: BTreeSet<&str> = core.funcs.iter().map(|f| f.name.as_str()).collect();
    interface.instances = interface
        .instance_table
        .iter()
        .filter(|i| defined.contains(i.core_symbol.as_str()))
        .cloned()
        .collect();
    let output = HaskellCompileOutput {
        interface,
        core,
        ffi,
    };
    Ok((output, lowered))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Pred, Ty, list, tcon};

    fn sig(class: &str, ngen: u32, head: Ty, context: Vec<Pred>, sym: &str) -> HaskellInstanceSig {
        HaskellInstanceSig {
            class: class.to_owned(),
            module: "T".to_owned(),
            ngen,
            heads: vec![head],
            context,
            equalities: Vec::new(),
            overlap: Overlap::None,
            core_symbol: sym.to_owned(),
        }
    }

    fn pred(class: &str, ty: Ty) -> Pred {
        Pred::new(class, ty)
    }

    /// An interface whose `instances` are the instances of `table` that `kept` names.
    fn interface(table: Vec<HaskellInstanceSig>, kept: &[&str]) -> HaskellInterface {
        HaskellInterface {
            module_name: "T".to_owned(),
            exports: Vec::new(),
            data_types: Vec::new(),
            instances: table
                .iter()
                .filter(|i| kept.contains(&i.core_symbol.as_str()))
                .cloned()
                .collect(),
            instance_table: table,
            family_instances: Vec::new(),
            class_fundeps: BTreeMap::new(),
            class_supers: BTreeMap::new(),
        }
    }

    fn int() -> Ty {
        tcon("Prelude.Int")
    }

    /// One program imports every module, so that each is compiled once.
    #[test]
    fn adr0179_a2_base_library_constructors_belong_to_their_types() {
        let imports: String = BASE_LIBRARY
            .iter()
            .map(|(name, _)| format!("import qualified {name}\n"))
            .collect();
        let source =
            format!("module Main where\nimport Prelude\n{imports}main :: IO ()\nmain = pure ()\n");
        let options = HaskellCompileOptions::default();
        let files = [SourceText::utf8("Main.hs", source)];
        let prog = with_compile_stack(move || {
            let loaded = load_sources(&files, &options, &mut parse_preprocessed)?;
            Ok(analyze_loaded(loaded, &options, false)?.0)
        })
        .expect("the base library");
        let mut hidden = Vec::new();
        for (module, _) in BASE_LIBRARY {
            let mut iface = prog.ifaces.get(*module).expect(module).clone();
            iface.hide_library_only();
            let exported = &iface.ctors;
            for data in build_haskell_interface(&prog, module).data_types {
                let place = format!("{module}: {}", data.qualified_name);
                let names: Vec<&String> = data.constructors.iter().map(|c| &c.name).collect();
                let expected: Vec<&String> = data
                    .declared_constructors
                    .iter()
                    .filter(|name| {
                        exported
                            .get(*name)
                            .is_some_and(|c| c.type_name == data.qualified_name)
                    })
                    .collect();
                assert_eq!(names, expected, "{place}");
                for c in &data.constructors {
                    let mut result = &c.scheme.ty;
                    while let Some((_, to)) = result.as_fun() {
                        result = to;
                    }
                    while let Ty::App(f, _) = result {
                        result = f;
                    }
                    assert_eq!(*result, tcon(&data.qualified_name), "{place}: {}", c.name);
                }
                if data.has_hidden_constructors() {
                    hidden.push(place);
                }
            }
        }
        // An abstract type of the containers library.
        assert!(
            hidden.contains(&"Data.Map: Data.Map.Internal.Map".to_owned()),
            "{hidden:?}"
        );
    }

    #[test]
    fn adr0240_i5_dropped_specific_instance_is_not_replaced_by_general() {
        let specific = HaskellInstanceSig {
            overlap: Overlap::Overlapping,
            ..sig("T.C", 0, list(int()), Vec::new(), "c_list_int")
        };
        let general = sig("T.C", 1, list(Ty::Gen(0)), Vec::new(), "c_list_a");
        let i = interface(vec![specific, general], &["c_list_a"]);
        assert_eq!(
            i.resolve_instance("T.C", &[list(int())]),
            Err(HaskellDictError::Dropped(pred("T.C", list(int()))))
        );
    }

    #[test]
    fn adr0240_i5_dropped_reports_the_parent_first() {
        let table = || {
            vec![
                sig(
                    "T.D",
                    1,
                    list(Ty::Gen(0)),
                    vec![pred("T.D", Ty::Gen(0))],
                    "d_list",
                ),
                sig("T.D", 0, int(), Vec::new(), "d_int"),
            ]
        };
        assert_eq!(
            interface(table(), &[]).resolve_instance("T.D", &[list(int())]),
            Err(HaskellDictError::Dropped(pred("T.D", list(int()))))
        );
        assert_eq!(
            interface(table(), &["d_list"]).resolve_instance("T.D", &[list(int())]),
            Err(HaskellDictError::Dropped(pred("T.D", int())))
        );
        assert_eq!(
            interface(table(), &["d_list", "d_int"]).resolve_instance("T.D", &[list(int())]),
            Ok(HaskellDict {
                core_symbol: "d_list".to_owned(),
                args: vec![HaskellDict {
                    core_symbol: "d_int".to_owned(),
                    args: Vec::new(),
                }],
            })
        );
    }
}
