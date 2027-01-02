//! Bidirectional type checking of Idris 2 definitions against their declared types
//! (ADR 0057).
//!
//! The checker reads the body of every top-level definition, implementation method and
//! default method, and records for the lowering what only types decide: which record a
//! field projection or update belongs to, which dictionary a method call or a constrained
//! function takes. Expressions it cannot type get `Ty::Undetermined` and are lowered as
//! before; a decision that needs a type it could not determine is an error.

use super::dependent::{clause_variable, refine, settled};
use super::dpair::{dpair, open};
use super::hole::{self, Hole, HoleValue};
use super::implicits::{self, ImplicitKind, ImplicitParam};
use super::number;
use super::strings::{StrPart, is_multi_line, str_lit_parts};
use super::tables::{
    CtorArgs, FnType, HIDDEN_VAR, IfaceInfo, RecArg, Tables, impl_defs, impl_header, impl_symbol,
    map_record_ctor_args, simple_name, tuple_ty, ty_to_constraint,
};
use super::with::{self, WithClause};
use super::{
    ClauseArg, LowerCtx, OpTree, Resolved, clean_idr_name, extract_clause_lhs,
    extract_clause_lhs_from_ca, negated, negative_literal, split_op_expr_base, split_prefix,
    split_qualified,
};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{
    Constraint, Dict, Literal, Quantity, ResolveError, Subst, Ty, resolve_in, resolve_named, unify,
};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::rc::Rc;

pub(super) mod lazy;

use lazy::{LazyState, Place, core, lazy, operand_place};

/// The methods of `Num` and its relatives that the lowering computes for a known type.
const ARITHMETIC: [&str; 8] = ["+", "-", "*", "/", "div", "mod", "negate", "abs"];

const COMPARISONS: [&str; 6] = ["==", "/=", "<", "<=", ">", ">="];

/// The built-in names that have a lowering and no type here.
const UNTYPED: [&str; 20] = [
    "insert",
    "void",
    "believe_me",
    "prim__believe_me",
    "weakenNeutral",
    "uninhabited",
    "absurd",
    "absurdity",
    "irrelevantEq",
    "cong",
    "prim__arraySet",
    "terminal",
    "many",
    "parse",
    "empty",
    "the",
    "isWindows",
    "<|>",
    "=",
    "~=~",
];

/// Branch-local index refinement from GADT pattern matching (ADR 0116).
#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub(super) struct BranchRefinement {
    pub subst: BTreeMap<usize, Ty>,
    pub extra_bindings: BTreeMap<String, Ty>,
}

/// A resolved runtime value argument for a parent implementation's value context (ADR 0449).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ValueArg {
    /// Pass the enclosing implementation's value context parameter directly.
    Direct(usize),
    /// Apply a single visible `%hint` function (with its dictionaries) to one direct parameter.
    HintCall {
        sym: String,
        dicts: Vec<Dict>,
        arg: usize,
    },
}

/// A resolved parent dictionary together with its value context arguments (ADR 0449).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SuperDict {
    pub dict: Dict,
    pub value_args: Vec<ValueArg>,
}

/// What the lowering does at a node, keyed by the node's start offset.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Decision {
    /// A projection of the field of the record type `record`.
    Field { record: String },
    /// A method of an interface, taken from `dict`.
    Method {
        iface: String,
        index: usize,
        dict: Dict,
    },
    /// A `do` in `IO`, whose actions run in order.
    Sequence,
    /// A function with constraints: the dictionaries it takes first.
    Dicts(Vec<Dict>),
    /// Parent dictionaries of an implementation, with resolved value contexts (ADR 0449).
    Supers(Vec<SuperDict>),
    /// A verified subset term admitted for an expression-position `%runElab` (ADR 0440).
    ElabTerm(super::elab_evidence::ElabTerm),
    /// A record update of the record type `record`.
    Update { record: String },
    /// A list literal of another type than `List`: the symbols and tags of its `Nil` and `::`.
    ListOf {
        nil: (String, u32),
        cons: (String, u32),
    },
    /// A list literal of the type named here, which has no `Nil` and `::`.
    NoList(String),
    /// A user-defined postfix projection function `(.f)` with its dictionaries.
    PostfixFn { sym: String, dicts: Vec<Dict> },
}

/// The types the lowering computes differently on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Prim {
    Double,
    String,
    Char,
    Integer,
    Nat,
    /// `Int` and the integers with their width in the name.
    Fixed {
        bits: u32,
        signed: bool,
    },
}

/// The type of the amount of a shift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Amount {
    Number(Prim),
    Fin,
}

/// What an integer literal stands for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum NumberAs {
    Prim(Prim),
    /// A `Fin` with the number of its `FS`.
    Fin,
    /// `fromInteger` of an implementation of `Num`.
    Method {
        iface: String,
        index: usize,
        dict: Dict,
    },
}

/// What the lowering takes from the checker.
#[derive(Clone, Debug, Default)]
pub(super) struct Decisions {
    names: BTreeMap<usize, Decision>,
    /// The type of an expression, by the start and the end of its node.
    exprs: BTreeMap<(usize, usize), Prim>,
    /// The operand type of an operator and the argument and result types of a `cast`, by the
    /// start of the name.
    operands: BTreeMap<usize, (Option<Prim>, Option<Prim>)>,
    /// The two types of `operands` in words, when they are known, by the start of the name.
    words: BTreeMap<usize, [Option<String>; 2]>,
    /// The methods that are the primitive operation of the machine integers, booleans,
    /// characters and `Double`, by the start of the name.
    primitive: BTreeSet<usize>,
    /// The names whose operand is a `List`, by their start.
    lists: BTreeSet<usize>,
    /// The names whose result (or element type) is a `List`, by their start.
    result_lists: BTreeSet<usize>,
    /// The names that are a method although a `namespace` of the file has a function of the same
    /// name, by their start.
    methods: BTreeSet<usize>,
    /// The types of the amounts of the shifts, by the start of the name.
    amounts: BTreeMap<usize, Amount>,
    /// The integer literals by their start, or why the literal stands for nothing.
    literals: BTreeMap<usize, Result<NumberAs, String>>,
    /// The steps between a lazy value and its value that the program does not write.
    implied: BTreeMap<(usize, usize), lazy::Implied>,
    /// The integer literals whose type is the `data Nat` that the prelude itself declares.
    data_nats: BTreeSet<usize>,
    /// The values of `_` and `%search`, by the start of the atom.
    holes: BTreeMap<usize, HoleValue>,
    /// Indices of `%runElab` evidence manifest entries consumed during checking (ADR 0440).
    consumed_elab: BTreeSet<usize>,
    /// Local functions whose declared or inferred result type is `IO` or `HasIO` (ADR 0334).
    io_local_fns: BTreeSet<usize>,
    /// Pattern wildcard variable names (`%wild_<offset>`) referenced by decided holes (ADR 0336).
    pub(super) used_wilds: BTreeSet<String>,
    /// Solved values for omitted eligible runtime implicit arguments, by `(call_key, imp_idx)` (ADR 0336).
    pub(super) call_implicits: BTreeMap<(usize, usize), HoleValue>,
    /// Checked synthetic `default` expressions, by `(call_key, imp_idx)` (ADR 0336).
    pub(super) default_exprs: BTreeMap<(usize, usize), CstNode>,
    /// Needed-implicits for local functions (`where` / `let`), keyed by first clause/binder offset (ADR 0336).
    pub(super) local_fn_implicits: BTreeMap<usize, (Vec<ImplicitParam>, Vec<bool>)>,
    /// Trailing eligible implicit parameters kept when passing a function as a value (ADR 0336 Stage 4).
    pub(super) kept_fn_implicits: BTreeMap<usize, Vec<ImplicitParam>>,
    /// Implicit parameters and explicit arity for a local `Binding::Val` with function type (ADR 0336 Stage 4).
    pub(super) local_val_implicits: BTreeMap<usize, (Vec<ImplicitParam>, usize)>,
}

impl Decisions {
    /// What the integer literal at `n` stands for, or why it stands for nothing.
    pub(super) fn literal(&self, n: &CstNode) -> Result<NumberAs, String> {
        self.literals.get(&key(n)).cloned().unwrap_or_else(|| {
            let text = n.collect_text();
            Err(format!("cannot determine the type for `{}`", text.trim()))
        })
    }

    pub(super) fn implied_at(&self, at: (usize, usize)) -> Option<lazy::Implied> {
        self.implied.get(&at).copied()
    }

    pub(super) fn implied(&self, n: &CstNode) -> Option<lazy::Implied> {
        self.implied_at(extent(n))
    }

    pub(super) fn hole(&self, n: &CstNode) -> Option<&HoleValue> {
        self.holes.get(&key(n))
    }

    /// Whether the literal at `n` stands for `Z` and `S`.
    pub(super) fn is_data_nat(&self, n: &CstNode) -> bool {
        self.data_nats.contains(&key(n))
    }

    pub(super) fn amount(&self, n: &CstNode) -> Option<Amount> {
        self.amounts.get(&key(n)).copied()
    }

    fn insert(&mut self, key: usize, d: Decision) {
        self.names.insert(key, d);
    }

    pub(super) fn name(&self, n: &CstNode) -> Option<&Decision> {
        self.names.get(&key(n))
    }

    /// Whether the name at `n` is a method and not the function that its `namespace` declares.
    pub(super) fn is_method(&self, n: &CstNode) -> bool {
        self.methods.contains(&key(n))
    }

    /// Whether the operand of the function named at `n` is a `List`.
    pub(super) fn is_list(&self, n: &CstNode) -> bool {
        self.lists.contains(&key(n))
    }

    /// Whether the result (or element type) of the function named at `n` is a `List`.
    pub(super) fn is_result_list(&self, n: &CstNode) -> bool {
        self.result_lists.contains(&key(n))
    }

    pub(super) fn expr(&self, n: &CstNode) -> Option<Prim> {
        self.exprs.get(&extent(n)).copied()
    }

    /// The message for the operator or function `name` at `n` when it has no lowering for the
    /// type of its operand.
    pub(super) fn unsupported(&self, n: &CstNode, name: &str) -> Option<String> {
        if self.primitive.contains(&key(n)) {
            return None;
        }
        Some(match self.words.get(&key(n)) {
            Some([Some(ty), _]) if name == "interpolate" => {
                let ty = ty.trim_start_matches("the type variable ");
                format!("no implementation of `Interpolation` for {ty}")
            }
            Some([Some(from), Some(to)]) if name == "cast" => {
                format!("`cast` from {from} to {to} is not supported")
            }
            Some([Some(ty), _]) if name != "cast" => {
                format!("`{name}` is not supported for {ty}")
            }
            _ => format!("cannot determine the type for `{name}`"),
        })
    }

    pub(super) fn operands(&self, n: &CstNode) -> (Option<Prim>, Option<Prim>) {
        self.operands.get(&key(n)).copied().unwrap_or_default()
    }

    pub(super) fn is_io_local_fn(&self, n: &CstNode) -> bool {
        self.io_local_fns.contains(&key(n))
    }
}

/// The type of the method `index` of the interface `info` with fresh arguments for the
/// parameters of the interface, and these arguments.
fn method_type(tc: &mut Tc, info: &IfaceInfo, index: usize) -> (Ty, Vec<Ty>) {
    let map: BTreeMap<String, Ty> = info
        .iface
        .params
        .iter()
        .map(|p| (p.clone(), tc.fresh()))
        .collect();
    let args = info.iface.params.iter().map(|p| map[p].clone()).collect();
    let mty = info.iface.methods[index].1.subst_vars(&map);
    (tc.instantiate(&FnType::plain(mty)).0, args)
}

impl LowerCtx {
    fn instantiate_method_type(
        &mut self,
        tc: &mut Tc,
        nm: &CstNode,
        info: &IfaceInfo,
        index: usize,
        all_args: &[&CstNode],
        env: &Env,
    ) -> Result<(Ty, Vec<Ty>), String> {
        let imps = info
            .method_implicits
            .get(index)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let want_imps = tc
            .expected_fn_tys
            .get(&key(nm))
            .cloned()
            .filter(|_| all_args.is_empty())
            .map(|w| {
                let norm = normalize_ty(&tc.t, &tc.s.apply(&w));
                implicits::extract_fn_implicits(&norm, &[])
            })
            .unwrap_or_default();
        if imps.is_empty() && want_imps.is_empty() {
            return Ok(method_type(tc, info, index));
        }
        let map: BTreeMap<String, Ty> = info
            .iface
            .params
            .iter()
            .map(|p| (p.clone(), tc.fresh()))
            .collect();
        let args = info.iface.params.iter().map(|p| map[p].clone()).collect();
        let mty = info.iface.methods[index].1.subst_vars(&map);
        let need = vec![true; imps.len()];
        let (ty, _) = self.instantiate_fn_call_with_wanted(
            tc,
            nm,
            imps,
            &need,
            &FnType::plain(mty),
            &[],
            all_args,
            env,
            &want_imps,
        )?;
        Ok((ty, args))
    }
}

fn extent(n: &CstNode) -> (usize, usize) {
    (n.span.start.offset, n.span.end.offset)
}

#[derive(Clone, Debug)]
pub(super) enum Local {
    Mono(Ty),
    Poly(FnType),
    /// A parameter of a function whose type applies type functions. Its type can keep such an
    /// application until an alternative of a `case` decides it.
    ///
    /// The variable, if any, is the one that stands for the value in the types.
    Dependent(Ty, Option<String>),
}

pub(super) type Env = BTreeMap<String, Local>;

#[derive(Clone, Debug)]
enum Pending {
    Field {
        key: usize,
        pos: (usize, usize),
        field: String,
        arg: Ty,
        result: Ty,
        extra_givens: Vec<(Constraint, Option<String>)>,
    },
    Update {
        key: usize,
        pos: (usize, usize),
        fields: Vec<String>,
        arg: Ty,
    },
    /// The value of the type `pair` is a dependent pair of values of the types `first` and
    /// `second`.
    DPair {
        pos: (usize, usize),
        pair: Ty,
        /// The value of the first part, if it is `_`.
        value: Ty,
        first: Ty,
        second: Ty,
        /// The parts of an expression, which can need a `Delay` or a `Force` (ADR 0298).
        parts: Option<Box<[CstNode; 2]>>,
    },
    /// The type `result` of the first or the second part of `arg`, a pair or a dependent pair.
    Part {
        key: usize,
        first: bool,
        arg: Ty,
        result: Ty,
    },
    Method {
        key: usize,
        pos: (usize, usize),
        name: String,
        iface: String,
        index: usize,
        args: Vec<Ty>,
        named: Option<String>,
        extra_givens: Vec<(Constraint, Option<String>)>,
    },
    Call {
        key: usize,
        pos: (usize, usize),
        name: String,
        constraints: Vec<Constraint>,
        named: Vec<Option<String>>,
        extra_givens: Vec<(Constraint, Option<String>)>,
    },
    Supers {
        key: usize,
        pos: (usize, usize),
        constraints: Vec<Constraint>,
        using_names: Vec<String>,
        value_contexts: Vec<(usize, Ty)>,
    },
}

type StrLitMeta = (
    usize,
    (usize, usize),
    u32,
    Vec<(Constraint, Option<String>)>,
);

/// A name that is both a function of another `namespace` of the file and a method: the type of
/// the use chooses one of them, as in Idris 2.
#[derive(Clone)]
struct Overload {
    key: usize,
    pos: (usize, usize),
    name: String,
    ty: Ty,
    /// The function.
    sym: String,
    /// The method: its interface and its index there.
    method: (String, usize),
    named: Vec<Option<String>>,
    extra_givens: Vec<(Constraint, Option<String>)>,
}

/// An integer literal.
#[derive(Clone)]
struct NumberLit {
    key: usize,
    pos: (usize, usize),
    text: String,
    ty: Ty,
    extra_givens: Vec<(Constraint, Option<String>)>,
}

/// One omitted (or `default`) eligible implicit argument slot at a function call site (ADR 0336).
#[derive(Clone)]
struct CallImplicitCheck {
    call_key: usize,
    imp_idx: usize,
    dom: Ty,
    meta: Ty,
    kind: ImplicitKind,
    explicit_given: bool,
    needed: bool,
    env: Env,
    erased_locals: BTreeSet<String>,
    local_ids: BTreeMap<String, usize>,
    shown_ids: BTreeMap<String, usize>,
    left_params: Vec<(String, Ty)>,
}

/// The state of checking one definition.
#[derive(Clone)]
struct Tc {
    holes: Vec<Hole>,
    /// The types of the list literals, with the numbers of their elements.
    list_lengths: Vec<(Ty, usize)>,
    /// The containers of the lists after a `::` and of the lists it makes, until one is known.
    conses: Vec<(Ty, Ty)>,
    /// The lengths of the vectors after a `::` and of the vectors it makes.
    longer: Vec<(Ty, Ty)>,
    /// The types of the operands of `++`, which have one type even where they are vectors.
    appended: Vec<Ty>,
    /// The implicit arguments of the clauses so far, which have no type and no value.
    implicits: BTreeSet<String>,
    overloads: Vec<Overload>,
    /// The overloaded names that are the method, by their start.
    methods: BTreeSet<usize>,
    s: Subst,
    givens: Vec<Constraint>,
    base_givens: usize,
    given_names: Vec<Option<String>>,
    given_vars: Vec<String>,
    pending: Vec<Pending>,
    literals: Vec<NumberLit>,
    /// The types that met a type that is not known. What they leave open stays unknown, too.
    unknown: Vec<Ty>,
    amounts: Vec<(usize, Ty)>,
    list_metas: Vec<u32>,
    /// The list literals and their types.
    list_lits: Vec<(usize, Ty)>,
    str_lit_metas: Vec<StrLitMeta>,
    decided: Vec<(usize, Decision)>,
    exprs: Vec<((usize, usize), Ty)>,
    operands: Vec<(usize, Ty, Ty)>,
    t: Rc<Tables>,
    gadt_refined: bool,
    is_stdlib: bool,
    lazy: LazyState,
    /// Lexical binding positions (CST start offsets) of visible locals (ADR 0440 I2).
    local_ids: BTreeMap<String, usize>,
    /// Names of erased (quantity-0) local bindings in scope (ADR 0440 I2).
    erased_locals: BTreeSet<String>,
    /// Indices of `%runElab` evidence entries consumed in this check unit (ADR 0440).
    consumed_elab: BTreeSet<usize>,
    /// Local functions `(node_start, fn_ty)` to check for `IO` return type at `tc_finish` (ADR 0334).
    local_fns: Vec<(usize, FnType)>,
    /// Type variable names constrained by `HasIO` in the current function (ADR 0334).
    has_io_vars: BTreeSet<String>,
    /// Whether the current function/binding has multiplicity `0` (ADR 0336).
    zero_fn: bool,
    /// Origin binding offset for each `shown` variable name (ADR 0336 `I7`).
    shown_ids: BTreeMap<String, usize>,
    /// Omitted eligible implicit call arguments to reify / default-check at `tc_finish` (ADR 0336).
    call_implicits: Vec<CallImplicitCheck>,
    /// Eligible and needed implicits of visible local `where`/`let` functions (ADR 0336).
    local_imp_map: BTreeMap<String, (usize, Vec<ImplicitParam>, Vec<bool>)>,
    /// Accumulated per-local-fn-offset `(imps, needed)` to drain into `Decisions` at `tc_finish`.
    local_fn_implicits: BTreeMap<usize, (Vec<ImplicitParam>, Vec<bool>)>,
    /// Trailing eligible implicits kept for function values, drained into `Decisions` (ADR 0336).
    kept_fn_implicits: BTreeMap<usize, Vec<ImplicitParam>>,
    /// Local `Binding::Val` calls whose type has eligible implicits (ADR 0336).
    local_val_implicits: BTreeMap<usize, (Vec<ImplicitParam>, usize)>,
    /// Expected types at checked expression nodes (keyed by `key(core(node))`) for Stage 4 fn values.
    expected_fn_tys: BTreeMap<usize, Ty>,
}

impl Tc {
    fn new(t: Rc<Tables>, givens: Vec<Constraint>, is_stdlib: bool) -> Self {
        let base_givens = givens.len();
        Self {
            s: Subst::new(),
            given_names: vec![None; base_givens],
            given_vars: Vec::new(),
            givens,
            base_givens,
            pending: Vec::new(),
            literals: Vec::new(),
            unknown: Vec::new(),
            amounts: Vec::new(),
            holes: Vec::new(),
            list_lengths: Vec::new(),
            conses: Vec::new(),
            longer: Vec::new(),
            appended: Vec::new(),
            implicits: BTreeSet::new(),
            overloads: Vec::new(),
            methods: BTreeSet::new(),
            list_metas: Vec::new(),
            list_lits: Vec::new(),
            str_lit_metas: Vec::new(),
            decided: Vec::new(),
            exprs: Vec::new(),
            operands: Vec::new(),
            t,
            gadt_refined: false,
            is_stdlib,
            lazy: LazyState::default(),
            local_ids: BTreeMap::new(),
            erased_locals: BTreeSet::new(),
            consumed_elab: BTreeSet::new(),
            local_fns: Vec::new(),
            has_io_vars: BTreeSet::new(),
            zero_fn: false,
            shown_ids: BTreeMap::new(),
            call_implicits: Vec::new(),
            local_imp_map: BTreeMap::new(),
            local_fn_implicits: BTreeMap::new(),
            kept_fn_implicits: BTreeMap::new(),
            local_val_implicits: BTreeMap::new(),
            expected_fn_tys: BTreeMap::new(),
        }
    }

    fn clone_subst_only(&self) -> Self {
        Self {
            s: self.s.clone(),
            givens: Vec::new(),
            base_givens: 0,
            given_names: Vec::new(),
            given_vars: Vec::new(),
            pending: Vec::new(),
            literals: Vec::new(),
            unknown: Vec::new(),
            amounts: Vec::new(),
            holes: Vec::new(),
            list_lengths: Vec::new(),
            conses: Vec::new(),
            longer: Vec::new(),
            appended: Vec::new(),
            implicits: BTreeSet::new(),
            overloads: Vec::new(),
            methods: BTreeSet::new(),
            list_metas: Vec::new(),
            list_lits: Vec::new(),
            str_lit_metas: Vec::new(),
            decided: Vec::new(),
            exprs: Vec::new(),
            operands: Vec::new(),
            t: self.t.clone(),
            gadt_refined: false,
            is_stdlib: self.is_stdlib,
            lazy: LazyState::default(),
            local_ids: BTreeMap::new(),
            erased_locals: BTreeSet::new(),
            consumed_elab: BTreeSet::new(),
            local_fns: Vec::new(),
            has_io_vars: self.has_io_vars.clone(),
            zero_fn: self.zero_fn,
            shown_ids: BTreeMap::new(),
            call_implicits: Vec::new(),
            local_imp_map: self.local_imp_map.clone(),
            local_fn_implicits: BTreeMap::new(),
            kept_fn_implicits: BTreeMap::new(),
            local_val_implicits: BTreeMap::new(),
            expected_fn_tys: BTreeMap::new(),
        }
    }

    fn peel_vect_lengths(&mut self) {
        for (ty, n) in std::mem::take(&mut self.list_lengths) {
            let ty = self.s.apply(&ty);
            let (head, args) = ty.spine();
            if matches!(head, Ty::Con(c) if c == "Vect")
                && let [length, _] = &args[..]
            {
                let mut cur = self.s.apply(length);
                let mut rem = n;
                while let Ty::App(ref s, ref next) = cur.clone()
                    && matches!(&**s, Ty::Con(c) | Ty::Var(c) if c == "S")
                    && rem > 0
                {
                    rem -= 1;
                    cur = self.s.apply(next);
                }
                if let Ty::Meta(_) = cur
                    && let Ok(val) = i64::try_from(rem)
                {
                    let _ = unify(&mut self.s, &cur, &Ty::Lit(Literal::Int(val)));
                }
            }
        }
    }

    fn extra_givens(&self) -> Vec<(Constraint, Option<String>)> {
        self.givens[self.base_givens..]
            .iter()
            .cloned()
            .zip(self.given_names[self.base_givens..].iter().cloned())
            .collect()
    }

    fn push_pat_dict(&mut self, c: Constraint, name: Option<String>, pat_var: String) {
        self.givens.push(c);
        self.given_names.push(name);
        self.given_vars.push(pat_var);
    }

    fn truncate_pat_dicts(&mut self, givens_len: usize, vars_len: usize) {
        self.givens.truncate(givens_len);
        self.given_names.truncate(givens_len);
        self.given_vars.truncate(vars_len);
    }

    fn fresh(&mut self) -> Ty {
        self.s.fresh()
    }

    /// The type of the integer literal `node`, which is not known yet.
    fn lit(&mut self, node: &CstNode) -> Ty {
        let ty = self.s.fresh();
        self.literals.push(NumberLit {
            key: key(node),
            pos: pos(node),
            text: node.collect_text().trim().to_owned(),
            ty: ty.clone(),
            extra_givens: self.extra_givens(),
        });
        ty
    }

    /// Remember the parts of `a` that meet an unknown part of `b`, and the other way around.
    fn note_unknown(&mut self, a: &Ty, b: &Ty) {
        match (self.s.shallow(a), self.s.shallow(b)) {
            (Ty::Undetermined, t) | (t, Ty::Undetermined) => {
                if t.has_metas() {
                    self.unknown.push(t);
                }
            }
            (Ty::App(f, x), Ty::App(g, y)) => {
                self.note_unknown(&f, &g);
                self.note_unknown(&x, &y);
            }
            (
                Ty::Pi { dom, cod, .. },
                Ty::Pi {
                    dom: dom2,
                    cod: cod2,
                    ..
                },
            ) => {
                self.note_unknown(&dom, &dom2);
                self.note_unknown(&cod, &cod2);
            }
            _ => {}
        }
    }

    /// Give the integer literals whose type nothing decides the type `Integer`, as in Idris 2.
    fn default_literals(&mut self) {
        let mut unknown = BTreeSet::new();
        for ty in &self.unknown {
            metas_of(&self.s.apply(ty), &mut unknown);
        }
        for lit in self.literals.clone() {
            if let Ty::Meta(m) = self.s.shallow(&lit.ty)
                && !unknown.contains(&m)
            {
                let _ = unify(&mut self.s, &Ty::Meta(m), &Ty::con("Integer"));
            }
        }
    }

    fn str_lit(&mut self, node: &CstNode) -> Ty {
        let m = self.s.fresh();
        if let Ty::Meta(x) = m {
            self.str_lit_metas
                .push((key(node), pos(node), x, self.extra_givens()));
        }
        m
    }

    fn is_str_meta(&self, ty: &Ty) -> bool {
        matches!(self.s.shallow(ty), Ty::Meta(m) if self.str_lit_metas.iter().any(|(_, _, id, _)| *id == m))
    }

    /// `f a`, where `f` is a fresh container (List, Vect n, ...) that defaults to List.
    fn listy(&mut self, elem: Ty) -> Ty {
        let f = self.s.fresh();
        if let Ty::Meta(x) = f {
            self.list_metas.push(x);
        }
        Ty::app(f, elem)
    }

    /// The types of the list after a `::` and of the list it makes, of elements of the type
    /// `elem`. They have the same container, except that vectors differ in the length.
    fn cons_types(&mut self, elem: &Ty) -> (Ty, Ty) {
        let (tail, whole) = (self.listy(elem.clone()), self.listy(elem.clone()));
        if let (Ty::App(f, _), Ty::App(g, _)) = (&tail, &whole) {
            self.conses.push(((**f).clone(), (**g).clone()));
        }
        (tail, whole)
    }

    fn link_conses(&mut self) {
        if self.conses.is_empty() {
            return;
        }
        loop {
            let before = self.conses.len();
            for (tail, whole) in std::mem::take(&mut self.conses) {
                let known = [&tail, &whole].map(|t| self.s.shallow(t));
                if known.iter().all(|t| matches!(t, Ty::Meta(_))) {
                    self.conses.push((tail, whole));
                } else if known.iter().any(is_vector) {
                    let lengths = [&tail, &whole].map(|t| {
                        let n = self.s.fresh();
                        let _ = unify(&mut self.s, t, &Ty::app(Ty::con("Vect"), n.clone()));
                        n
                    });
                    let [short, long] = lengths;
                    self.longer.push((short, long));
                } else {
                    let _ = unify(&mut self.s, &tail, &whole);
                }
            }
            if self.conses.len() == before {
                break;
            }
        }
        self.link_lengths();
    }

    /// Give a length that is not known yet the value that the vector one element shorter or
    /// longer has.
    fn link_lengths(&mut self) {
        loop {
            let before = self.longer.len();
            for (short, long) in std::mem::take(&mut self.longer) {
                let (a, b) = (self.s.shallow(&short), self.s.shallow(&long));
                match (&a, &b) {
                    (Ty::Meta(_), Ty::Meta(_)) => self.longer.push((short, long)),
                    (Ty::Meta(_), _) => {
                        let _ = unify(&mut self.s, &a, &hole::predecessor(&b));
                    }
                    (_, Ty::Meta(_)) => {
                        let _ = unify(&mut self.s, &b, &hole::successor(&a));
                    }
                    (_, Ty::App(s, inner))
                        if matches!(&**s, Ty::Con(c) | Ty::Var(c) if c == "S")
                            && matches!(a, Ty::Lit(Literal::Int(v)) if v > 0) =>
                    {
                        if let Ty::Lit(Literal::Int(v)) = a {
                            let _ = unify(&mut self.s, inner, &Ty::Lit(Literal::Int(v - 1)));
                        }
                    }
                    _ => {}
                }
            }
            if self.longer.len() == before {
                break;
            }
        }
    }

    fn check_ty_at(&mut self, node: &CstNode, expected: &Ty, actual: &Ty) -> Result<(), String> {
        let mut exp = self.s.shallow(expected);
        let mut act = self.s.shallow(actual);
        let strip_ineligible = |s: &Subst, mut t: Ty| {
            while let Ty::Pi {
                implicit: true,
                name,
                quantity,
                dom,
                cod,
            } = t.clone()
            {
                if implicits::is_eligible_implicit(name.as_deref(), quantity, &dom) {
                    break;
                }
                t = s.shallow(&cod);
            }
            t
        };
        let has_implicit_pi = |t: &Ty| {
            fn go(t: &Ty) -> bool {
                match t {
                    Ty::Pi { implicit: true, .. } => true,
                    Ty::Pi { dom, cod, .. } => go(dom) || go(cod),
                    _ => false,
                }
            }
            go(t)
        };
        exp = strip_ineligible(&self.s, exp);
        act = strip_ineligible(&self.s, act);
        if let (
            Ty::Pi {
                implicit: false,
                name: e_name,
                dom: e_dom,
                cod: e_cod,
                ..
            },
            Ty::Pi {
                implicit: false,
                name: a_name,
                dom: a_dom,
                cod: a_cod,
                ..
            },
        ) = (&exp, &act)
            && (has_implicit_pi(e_dom) || has_implicit_pi(a_dom))
        {
            self.check_ty_at(node, e_dom, a_dom)?;
            let a_cod = match (e_name, a_name) {
                (Some(en), Some(an)) if en != an => {
                    a_cod.subst_vars(&BTreeMap::from([(an.clone(), Ty::var(en))]))
                }
                _ => (**a_cod).clone(),
            };
            return self.check_ty_at(node, e_cod, &a_cod);
        }
        if !matches!(exp, Ty::Pi { implicit: true, .. }) {
            act = self.skip_implicits(act);
            return self.supply(node, &exp, &act);
        }
        if !matches!(act, Ty::Pi { implicit: true, .. }) {
            while let Ty::Pi {
                implicit: true,
                cod,
                ..
            } = exp
            {
                exp = self.s.shallow(&cod);
            }
            return self.supply(node, &exp, &act);
        }
        if let (
            Ty::Pi {
                implicit: true,
                name: e_name,
                dom: e_dom,
                cod: e_cod,
                ..
            },
            Ty::Pi {
                implicit: true,
                name: a_name,
                dom: a_dom,
                cod: a_cod,
                ..
            },
        ) = (&exp, &act)
        {
            self.unify_at(node, e_dom, a_dom)?;
            let a_cod = match (e_name, a_name) {
                (Some(en), Some(an)) if en != an => {
                    a_cod.subst_vars(&BTreeMap::from([(an.clone(), Ty::var(en))]))
                }
                _ => (**a_cod).clone(),
            };
            return self.check_ty_at(node, e_cod, &a_cod);
        }
        self.unify_at(node, expected, actual)
    }

    fn unify_at(&mut self, node: &CstNode, expected: &Ty, actual: &Ty) -> Result<(), String> {
        self.unify_pos(pos(node), expected, actual)
    }

    fn unify_pos(&mut self, at: (usize, usize), expected: &Ty, actual: &Ty) -> Result<(), String> {
        self.link_conses();
        let mut norm = NormState::new();
        let e_norm = normalize_ty_with(&self.t, &self.s.apply(expected), &mut norm);
        let a_norm = normalize_ty_with(&self.t, &self.s.apply(actual), &mut norm);
        self.note_unknown(&e_norm, &a_norm);
        if unify(&mut self.s, &e_norm, &a_norm).is_ok()
            || unify_idris_nat(&mut self.s, &e_norm, &a_norm)
        {
            self.link_conses();
            return Ok(());
        }
        let e = normalize_ty_with(&self.t, &self.s.apply(&e_norm), &mut norm);
        let a = normalize_ty_with(&self.t, &self.s.apply(&a_norm), &mut norm);
        if same_shape_ignoring_qual(&self.t, &e, &a) || e.to_string() == a.to_string() {
            unify_matching_args(&mut self.s, &e, &a);
            self.link_conses();
            return Ok(());
        }
        if is_eq_compatible(&e, &a) {
            unify_matching_args(&mut self.s, &e, &a);
            self.link_conses();
            return Ok(());
        }
        if has_unevaluated_type(&e)
            || has_unevaluated_type(&a)
            || (self.gadt_refined && (has_var(&e) || has_var(&a) || same_head_con(&e, &a)))
        {
            unify_matching_args(&mut self.s, &e, &a);
            self.link_conses();
            return Ok(());
        }
        if self.is_stdlib
            && (is_stdlib_overloaded_pair(&e, &a)
                || (same_head_con(&e, &a)
                    && (has_var(&e) || has_var(&a) || has_cons_con(&e) || has_cons_con(&a))))
        {
            unify_matching_args(&mut self.s, &e, &a);
            self.link_conses();
            return Ok(());
        }
        Err(format!(
            "{}:{}: type mismatch: expected `{}`, found `{}`",
            at.0, at.1, e, a
        ))
    }

    /// Whether `ty`, the type of a value to match in a module of the standard library, is not
    /// known, as when the module that gives the type is not among the inputs.
    fn is_unseen(&self, ty: &Ty) -> bool {
        self.is_stdlib && matches!(self.s.shallow(ty), Ty::Undetermined | Ty::Meta(_))
    }

    fn push_hole(&mut self, atom: &CstNode, ty: Ty, value: Ty, erased: bool, env: &Env) {
        self.holes.push(Hole {
            key: key(atom),
            pos: pos(atom),
            search: atom.child_rule("Underscore").is_none(),
            ty,
            value,
            erased: erased || self.zero_fn,
            env: env.clone(),
            erased_locals: self.erased_locals.clone(),
            local_ids: self.local_ids.clone(),
            shown_ids: self.shown_ids.clone(),
            givens: self.extra_givens(),
        });
    }

    /// The primitive type `ty` stands for.
    fn prim(&self, ty: &Ty) -> Option<Prim> {
        let Ty::Con(c) = self.s.shallow(ty) else {
            return None;
        };
        Prim::named(&self.con_name(&Ty::Con(c))?)
    }

    /// The name of the type `ty` when it is a type without arguments.
    fn con_name(&self, ty: &Ty) -> Option<String> {
        let Ty::Con(c) = self.s.shallow(ty) else {
            return None;
        };
        if Prim::named(&c).is_some() {
            return Some(c);
        }
        match normalize_ty(&self.t, &Ty::Con(c)) {
            Ty::Con(c) => Some(c),
            _ => None,
        }
    }

    /// Instantiate a declared type: its free variables and leading implicit binders become
    /// fresh metavariables.
    fn instantiate(&mut self, f: &FnType) -> (Ty, Vec<Constraint>) {
        self.instantiate_keeping(f, &[])
    }

    /// `instantiate`, keeping the variables `keep` as they are. A binder whose name a
    /// constraint mentions (`(0 t : Type)` with `Show t`, ADR 0062) is instantiated like a
    /// free variable, so that the constraint follows the argument's type.
    fn instantiate_keeping(&mut self, f: &FnType, keep: &[String]) -> (Ty, Vec<Constraint>) {
        let mut cvars = Vec::new();
        for c in &f.constraints {
            for a in &c.args {
                a.free_vars(&mut cvars);
            }
        }
        let fty = unbind(&f.ty, &cvars);
        let mut vars = Vec::new();
        fty.free_vars(&mut vars);
        for v in cvars {
            if !vars.contains(&v) {
                vars.push(v);
            }
        }
        let f = &FnType {
            ty: fty,
            constraints: f.constraints.clone(),
        };
        let map: BTreeMap<String, Ty> = vars
            .into_iter()
            .filter(|v| !keep.contains(v))
            .map(|v| (v, self.s.fresh()))
            .collect();
        for (v, meta) in &map {
            if v.starts_with(HIDDEN_VAR) {
                self.unknown.push(meta.clone());
            }
        }
        let ty = self.skip_implicits(f.ty.subst_vars(&map));
        let cs = f
            .constraints
            .iter()
            .map(|c| Constraint {
                iface: c.iface.clone(),
                args: c.args.iter().map(|a| a.subst_vars(&map)).collect(),
            })
            .collect();
        (ty, cs)
    }

    /// Instantiate leading implicit binders with fresh metavariables.
    fn skip_implicits(&mut self, mut ty: Ty) -> Ty {
        loop {
            match self.s.shallow(&ty) {
                Ty::Pi {
                    implicit: true,
                    name,
                    cod,
                    ..
                } => {
                    ty = match name {
                        Some(n) => {
                            let m = self.s.fresh();
                            cod.subst_vars(&BTreeMap::from([(n, m)]))
                        }
                        None => *cod,
                    };
                }
                other => return other,
            }
        }
    }

    /// Split a function type for one explicit argument: `(dom, cod)`. A dependent binder
    /// is replaced by `Undetermined` in the codomain.
    fn split_arrow(&mut self, ty: &Ty) -> (Ty, Ty) {
        let ty = normalize_ty(&self.t, &self.s.apply(ty));
        let ty = self.skip_implicits(ty);
        match ty {
            Ty::Pi { name, dom, cod, .. } => {
                let cod = match name {
                    Some(n) => {
                        forget_applied(&cod.subst_vars(&BTreeMap::from([(n, Ty::Undetermined)])))
                    }
                    None => *cod,
                };
                (*dom, cod)
            }
            Ty::Meta(_) => {
                let d = self.s.fresh();
                let c = self.s.fresh();
                let _ = unify(&mut self.s, &ty, &Ty::arrow(d.clone(), c.clone()));
                (d, c)
            }
            _ => (Ty::Undetermined, Ty::Undetermined),
        }
    }
}

/// The head types of an implementation with its variables replaced by fresh
/// metavariables of `s`.
fn freshen(s: &mut Subst, head: &[Ty]) -> Vec<Ty> {
    let mut vars = Vec::new();
    for h in head {
        h.free_vars(&mut vars);
    }
    let map: BTreeMap<String, Ty> = vars.into_iter().map(|v| (v, s.fresh())).collect();
    head.iter().map(|h| h.subst_vars(&map)).collect()
}

/// Determining parameters (ADR 0062 `I5`, `I6`): a pending constraint of an interface with
/// determining parameters chooses its implementation by the types at those positions only,
/// and takes the types at the other positions from it. A given constraint with the same
/// types there is chosen first. Two implementations that fit are ambiguous where the
/// constraint is used.
fn improve_determining(tc: &mut Tc) -> Result<(), String> {
    let t = tc.t.clone();
    let items: Vec<((usize, usize), Constraint)> = tc
        .pending
        .iter()
        .flat_map(|p| match p {
            Pending::Method {
                pos,
                iface,
                args,
                named: None,
                ..
            } => vec![(
                *pos,
                Constraint {
                    iface: iface.clone(),
                    args: args.clone(),
                },
            )],
            Pending::Call {
                pos,
                constraints,
                named,
                ..
            } => constraints
                .iter()
                .enumerate()
                .filter(|(i, _)| named.get(*i).cloned().flatten().is_none())
                .map(|(_, c)| (*pos, c.clone()))
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    for (pos, c) in items {
        let Some(info) = t.ifaces.get(&c.iface) else {
            continue;
        };
        let det: BTreeSet<usize> = info.determining.iter().copied().collect();
        if det.is_empty() {
            continue;
        }
        let args: Vec<Ty> = c.args.iter().map(|a| tc.s.apply(a)).collect();
        let det_args: Vec<&Ty> = args
            .iter()
            .enumerate()
            .filter(|(i, _)| det.contains(i))
            .map(|(_, a)| a)
            .collect();
        if det_args.len() != det.len()
            || det_args
                .iter()
                .any(|a| a.has_metas() || a.has_undetermined())
        {
            continue;
        }
        let given = tc
            .givens
            .iter()
            .find(|g| {
                g.iface == c.iface
                    && det
                        .iter()
                        .all(|&i| g.args.get(i).map(|x| tc.s.apply(x)).as_ref() == args.get(i))
            })
            .cloned();
        if let Some(g) = given {
            for (a, b) in args.iter().zip(&g.args) {
                let _ = unify(&mut tc.s, a, b);
            }
            continue;
        }
        let fits: Vec<_> = t
            .instances
            .iter()
            .filter(|i| i.named.is_none() && i.iface == c.iface)
            .filter(|i| {
                let mut s2 = tc.s.clone();
                let head = freshen(&mut s2, &i.head);
                head.len() == args.len()
                    && det
                        .iter()
                        .all(|&k| unify(&mut s2, &head[k], &args[k]).is_ok())
            })
            .collect();
        match fits.as_slice() {
            [] => {}
            [one] => {
                let head = freshen(&mut tc.s, &one.head);
                for (h, a) in head.iter().zip(&args) {
                    let _ = unify(&mut tc.s, h, a);
                }
            }
            _ => {
                let short = c.iface.rsplit('.').next().unwrap_or(&c.iface);
                let tys: Vec<String> = det_args.iter().map(ToString::to_string).collect();
                return Err(format!(
                    "{}:{}: ambiguous implementation of `{short}` for `{}`",
                    pos.0,
                    pos.1,
                    tys.join(" ")
                ));
            }
        }
    }
    Ok(())
}

/// `ty` with the binders named in `names` made anonymous.
fn unbind(ty: &Ty, names: &[String]) -> Ty {
    match ty {
        Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } => Ty::Pi {
            name: name.clone().filter(|n| !names.contains(n)),
            implicit: *implicit,
            quantity: *quantity,
            dom: Box::new(unbind(dom, names)),
            cod: Box::new(unbind(cod, names)),
        },
        other => other.clone(),
    }
}

/// `f` without the leading binders that hold the first `k` explicit arguments, and the
/// names those binders bound.
fn drop_explicit(f: &FnType, k: usize) -> (FnType, Vec<String>) {
    let mut ty = f.ty.clone();
    let mut names = Vec::new();
    let mut left = k;
    while left > 0 {
        let Ty::Pi {
            name,
            implicit,
            cod,
            ..
        } = ty
        else {
            break;
        };
        names.extend(name);
        if !implicit {
            left -= 1;
        }
        ty = *cod;
    }
    (
        FnType {
            ty,
            constraints: f.constraints.clone(),
        },
        names,
    )
}

fn metas_of(ty: &Ty, out: &mut BTreeSet<u32>) {
    match ty {
        Ty::Meta(m) => {
            out.insert(*m);
        }
        Ty::App(f, x) => {
            metas_of(f, out);
            metas_of(x, out);
        }
        Ty::Pi { dom, cod, .. } => {
            metas_of(dom, out);
            metas_of(cod, out);
        }
        _ => {}
    }
}

fn pos(n: &CstNode) -> (usize, usize) {
    (n.span.start.line, n.span.start.column)
}

fn key(n: &CstNode) -> usize {
    n.span.start.offset
}

fn int() -> Ty {
    Ty::con("Int")
}

fn string() -> Ty {
    Ty::con("String")
}

fn bool_ty() -> Ty {
    Ty::con("Bool")
}

/// The name of the head constructor of `ty`, without its module.
fn last_name(ty: &Ty) -> Option<&str> {
    ty.head_con().and_then(|c| c.rsplit('.').next())
}

/// Whether `f`'s result type (after all `Pi` binders) is `IO t` or `io t` for a `HasIO io`
/// parameter (ADR 0334).
pub(super) fn declared_returns_io(t: &Tables, f: &FnType) -> bool {
    fn_returns_io(t, None, f)
}

fn collect_has_io_vars(t: &Tables, f: &FnType) -> BTreeSet<String> {
    let is_has_io = |iface: &str| iface.rsplit('.').next() == Some("HasIO");
    let mut vars: BTreeSet<String> = f
        .constraints
        .iter()
        .filter(|c| is_has_io(&c.iface))
        .filter_map(|c| match c.args.as_slice() {
            [Ty::Var(v)] => Some(v.clone()),
            _ => None,
        })
        .collect();
    let mut cur = f.ty.clone();
    loop {
        let next = normalize_ty(t, &cur);
        match next {
            Ty::Pi {
                implicit, dom, cod, ..
            } => {
                if implicit {
                    let (head, args) = dom.spine();
                    if let (Ty::Con(c), [Ty::Var(v)]) = (head, args.as_slice())
                        && is_has_io(c)
                    {
                        vars.insert((*v).clone());
                    }
                }
                cur = *cod;
            }
            _ => break,
        }
    }
    vars
}

fn fn_returns_io(t: &Tables, s: Option<&Subst>, f: &FnType) -> bool {
    let has_io_vars = collect_has_io_vars(t, f);
    let mut cur = f.ty.clone();
    loop {
        let next = normalize_ty(t, &cur);
        match next {
            Ty::Pi { cod, .. } => cur = *cod,
            _ => break,
        }
    }
    let applied = match s {
        Some(sub) => sub.apply(&cur),
        None => cur,
    };
    let res = normalize_ty(t, &applied);
    match res.spine() {
        (Ty::Con(c), args) => c.rsplit('.').next() == Some("IO") && !args.is_empty(),
        (Ty::Var(v), args) => !args.is_empty() && has_io_vars.contains(v),
        _ => false,
    }
}

/// Whether the actions of a `do` in `monad` run in order with nothing between them: in `IO`,
/// in `Elab`, which only the compiler runs, and in the `io` of `HasIO io`, an interface that
/// is not in the tables, so that no given constraint is about its variable.
fn runs_in_order(monad: &Ty, tc: &Tc, extra: &[(Constraint, Option<String>)]) -> bool {
    match monad {
        Ty::Var(v) => {
            tc.has_io_vars.contains(v)
                || !tc.givens[..tc.base_givens]
                    .iter()
                    .chain(extra.iter().map(|(g, _)| g))
                    .any(|g| g.args.contains(monad))
                || tc.givens[..tc.base_givens]
                    .iter()
                    .chain(extra.iter().map(|(g, _)| g))
                    .any(|g| g.iface.rsplit('.').next() == Some("HasIO") && g.args.contains(monad))
        }
        m => matches!(last_name(m), Some("IO" | "Elab")),
    }
}

fn io(t: Ty) -> Ty {
    Ty::app(Ty::con("IO"), t)
}

/// The fields of a `(.f)` or `(.f.g)` section name.
fn section_fields(raw: &str) -> Option<Vec<String>> {
    let t = raw.trim();
    let inner = t.strip_prefix('(')?.strip_suffix(')')?.trim();
    let inner = inner.strip_prefix('.')?;
    let fs: Vec<String> = inner.split('.').map(|f| f.trim().to_owned()).collect();
    fs.iter().all(|f| !f.is_empty()).then_some(fs)
}

impl LowerCtx {
    /// Check every definition of the program and record the lowering's decisions.
    pub(super) fn check_program(
        &mut self,
        top_decls: &[(ModulePath, &CstNode)],
    ) -> Result<Decisions, String> {
        self.local_dicts.clear();
        let mut decisions = Decisions::default();
        let t = self.tables.clone();
        let mut idx = 0;
        let mut impl_index = 0;
        while idx < top_decls.len() {
            let (ns, td) = &top_decls[idx];
            self.cur_ns = ns.clone();
            if let Some(def) = td.child_rule("Definition")
                && let Some(lhs) = extract_clause_lhs(def, &self.fixities)
            {
                let head = lhs.head;
                let mut group = vec![def];
                idx += 1;
                while idx < top_decls.len() {
                    let (ns2, td2) = &top_decls[idx];
                    if ns2 == ns
                        && let Some(def2) = td2.child_rule("Definition")
                        && extract_clause_lhs(def2, &self.fixities).is_some_and(|l| l.head == head)
                    {
                        group.push(def2);
                        idx += 1;
                    } else {
                        break;
                    }
                }
                let sym = qualified_symbol(ns, &head);
                let fty = t.fn_types.get(&sym).cloned();
                let is_type_def = t.type_defs.contains_key(&(ns.clone(), head.clone()))
                    || t.type_list_defs
                        .get(&(ns.clone(), head.clone()))
                        .is_some_and(|d| d.body_ty.is_some());
                if !is_type_def {
                    let givens = fty
                        .as_ref()
                        .map(|f| f.constraints.clone())
                        .unwrap_or_default();
                    let mut tc = Tc::new(
                        t.clone(),
                        givens,
                        super::is_stdlib_module(&self.module_path),
                    );
                    if let Some(ref f) = fty {
                        tc.has_io_vars = collect_has_io_vars(&t, f);
                    }
                    tc.zero_fn = t.zero_fns.contains(&sym);
                    // The block parameters are in scope in the clauses (ADR 0062).
                    self.enter_blocks(&sym);
                    let dependent = t.dependent_types.get(&sym);
                    let (ty, env) = block_scope(fty.map(|f| f.ty), &self.cur_params());
                    let checked: Result<(), String> = group
                        .iter()
                        .try_for_each(|c| self.tc_clause(&mut tc, c, ty.clone(), dependent, &env))
                        .and_then(|()| self.tc_finish(&mut tc, &mut decisions));
                    self.cur_blocks.clear();
                    checked?;
                }
                continue;
            }
            if let Some(idecl) = td.child_rule("ImplDecl") {
                self.tc_impl(idecl, ns, impl_index, &mut decisions)?;
                impl_index += 1;
            } else if let Some(id) = td.child_rule("IfaceDecl") {
                self.tc_iface_defaults(id, ns, &mut decisions)?;
            }
            idx += 1;
        }
        self.cur_ns = self.module_path.clone();
        if let Some(ctx) = &self.elab_evidence {
            ctx.verify_all_consumed(&decisions.consumed_elab)?;
        }
        Ok(decisions)
    }

    fn tc_impl(
        &mut self,
        idecl: &CstNode,
        ns: &ModulePath,
        index: usize,
        decisions: &mut Decisions,
    ) -> Result<(), String> {
        let t = self.tables.clone();
        let Some(h) = impl_header(idecl) else {
            return Ok(());
        };
        let sym = impl_symbol(ns, index, h.named.as_deref());
        let Some(inst) = t.instances.iter().find(|i| i.symbol == sym).cloned() else {
            return Ok(());
        };
        let Some(info) = t.ifaces.get(&inst.iface).cloned() else {
            return Ok(());
        };
        let binds: BTreeMap<String, Ty> = info
            .iface
            .params
            .iter()
            .cloned()
            .zip(inst.head.clone())
            .collect();
        let impl_vcs = t.impl_value_contexts.get(&sym).cloned().unwrap_or_default();
        let vc_env_types: Vec<(usize, Ty)> = impl_vcs
            .iter()
            .enumerate()
            .filter_map(|(i, vc)| {
                let ty = normalize_ty(&t, &vc.ty.subst_vars(&binds));
                (!matches!(ty, Ty::Undetermined | Ty::Meta(_)) && ty != Ty::Con("Type".to_owned()))
                    .then_some((i, ty))
            })
            .collect();
        // The parent dictionaries.
        let mut tc = Tc::new(
            t.clone(),
            inst.context.clone(),
            super::is_stdlib_module(&self.module_path),
        );
        tc.pending.push(Pending::Supers {
            key: key(idecl),
            pos: pos(idecl),
            constraints: info
                .iface
                .supers
                .iter()
                .map(|c| Constraint {
                    iface: c.iface.clone(),
                    args: c.args.iter().map(|a| a.subst_vars(&binds)).collect(),
                })
                .collect(),
            using_names: h.using_names.clone(),
            value_contexts: vc_env_types,
        });
        self.tc_finish(&mut tc, decisions)?;
        let mut method_env = Env::new();
        for vc in &impl_vcs {
            if let Some(name) = &vc.name {
                method_env.insert(name.clone(), Local::Mono(vc.ty.subst_vars(&binds)));
            }
        }
        for (m, clauses) in impl_defs(h.body, &self.fixities) {
            let Some((_, mty)) = info.iface.methods.iter().find(|(n, _)| *n == m) else {
                return Err(format!(
                    "{}:{}: `{m}` is not a method of `{}`",
                    clauses[0].span.start.line, clauses[0].span.start.column, info.iface.name
                ));
            };
            let mut tc = Tc::new(
                t.clone(),
                inst.context.clone(),
                super::is_stdlib_module(&self.module_path),
            );
            let ty = mty.subst_vars(&binds);
            for c in &clauses {
                self.tc_clause(&mut tc, c, Some(ty.clone()), None, &method_env)?;
            }
            self.tc_finish(&mut tc, decisions)?;
        }
        Ok(())
    }

    fn tc_iface_defaults(
        &mut self,
        id: &CstNode,
        ns: &ModulePath,
        decisions: &mut Decisions,
    ) -> Result<(), String> {
        let t = self.tables.clone();
        let Some(name) = id
            .child_rule("IfaceBody")
            .and_then(|b| b.child_rule("Name"))
            .map(clean_idr_name)
        else {
            return Ok(());
        };
        let Some(info) = t
            .iface_names
            .get(&(ns.clone(), name))
            .and_then(|q| t.ifaces.get(q))
            .cloned()
        else {
            return Ok(());
        };
        let (_, defs) = super::tables::iface_items(id);
        let given = Constraint {
            iface: info.iface.name.clone(),
            args: info.iface.params.iter().map(|p| Ty::var(p)).collect(),
        };
        for def in defs {
            let Some(lhs) = extract_clause_lhs(def, &self.fixities) else {
                continue;
            };
            let Some((_, mty)) = info.iface.methods.iter().find(|(n, _)| *n == lhs.head) else {
                continue;
            };
            let mut tc = Tc::new(
                t.clone(),
                vec![given.clone()],
                super::is_stdlib_module(&self.module_path),
            );
            self.tc_clause(&mut tc, def, Some(mty.clone()), None, &Env::new())?;
            self.tc_finish(&mut tc, decisions)?;
        }
        Ok(())
    }

    /// Choose the overloaded names of which only one meaning fits the types known so far.
    /// Whether one was chosen.
    fn settle_overloads(&mut self, tc: &mut Tc) -> Result<bool, String> {
        let mut chosen = false;
        for o in std::mem::take(&mut tc.overloads) {
            let f = tc.t.fn_types.get(&o.sym).cloned();
            let info = tc.t.ifaces.get(&o.method.0).cloned();
            let (Some(f), Some(info)) = (f, info) else {
                continue;
            };
            let fits = |tc: &mut Tc, ty: &Ty| {
                let before = tc.s.clone();
                let fits = unify(&mut tc.s, &o.ty, ty).is_ok();
                if !fits {
                    tc.s = before;
                }
                fits
            };
            let before = tc.s.clone();
            let (method, args) = method_type(tc, &info, o.method.1);
            let mut as_method = fits(tc, &method);
            let args_now: Vec<Ty> = args.iter().map(|a| tc.s.apply(a)).collect();
            if as_method && !args_now.iter().any(Ty::has_metas) {
                // A type without an implementation is not the one of the method.
                let c = Constraint {
                    iface: o.method.0.clone(),
                    args: args_now,
                };
                let interfaces = tc.t.interfaces();
                as_method = self
                    .tc_resolve(tc, &interfaces, &c, None, o.pos, &o.name, &o.extra_givens)
                    .is_ok();
            }
            let with_method = std::mem::replace(&mut tc.s, before.clone());
            let (function, constraints) = tc.instantiate(&f);
            let as_function = fits(tc, &function);
            match (as_method, as_function) {
                (true, false) => {
                    tc.s = with_method;
                    tc.methods.insert(o.key);
                    tc.pending.push(Pending::Method {
                        key: o.key,
                        pos: o.pos,
                        name: o.name,
                        iface: o.method.0,
                        index: o.method.1,
                        args,
                        named: o.named.into_iter().next().flatten(),
                        extra_givens: o.extra_givens,
                    });
                    chosen = true;
                }
                (false, true) => {
                    if !constraints.is_empty() {
                        tc.pending.push(Pending::Call {
                            key: o.key,
                            pos: o.pos,
                            name: o.name,
                            constraints,
                            named: o.named,
                            extra_givens: o.extra_givens,
                        });
                    }
                    chosen = true;
                }
                (true, true) => {
                    tc.s = before;
                    tc.overloads.push(o);
                }
                (false, false) => {
                    tc.s = before;
                    return Err(format!(
                        "{}:{}: no meaning of `{}` has the type `{}`",
                        o.pos.0,
                        o.pos.1,
                        o.name,
                        tc.s.apply(&o.ty)
                    ));
                }
            }
        }
        Ok(chosen)
    }

    /// The function `raw` of a `namespace` of this file that does not enclose the current one.
    fn function_of_another_namespace(&self, nm: &CstNode, raw: &str) -> Option<String> {
        let found: Vec<&ModulePath> = self
            .file_modules
            .iter()
            .filter(|m| self.mod_fns.contains_key(&((*m).clone(), raw.to_owned())))
            .collect();
        if found.len() != 1 || self.cur_ns.ancestors().any(|a| a == *found[0]) {
            return None;
        }
        match self.module_name(found[0], raw) {
            Some(Resolved::Fn { sym, .. }) if self.shared_params(&sym).is_empty() => Some(sym),
            _ => None,
        }
        .filter(|_| nm.kind == "Name")
    }

    /// Settle the pending decisions of one definition: default literal and list types,
    /// choose records, then resolve the constraints.
    fn tc_finish(&mut self, tc: &mut Tc, decisions: &mut Decisions) -> Result<(), String> {
        loop {
            let chosen = self.settle_overloads(tc)?;
            let before = tc.pending.len();
            let pending = std::mem::take(&mut tc.pending);
            for p in pending {
                let record = p.is_structural();
                if !record || !self.try_settle_record(tc, &p, false)? {
                    tc.pending.push(p);
                }
            }
            if tc.pending.len() == before && !chosen && !tc.settle_lazy()? {
                // The type of a pair that nothing else decides comes from its parts.
                let undecided = |p: &Pending| matches!(p, Pending::DPair { .. });
                let Some(i) = tc.pending.iter().position(undecided) else {
                    break;
                };
                let p = tc.pending.remove(i);
                self.try_settle_record(tc, &p, true)?;
            }
        }
        decisions.methods.append(&mut tc.methods);
        if let Some(o) = tc.overloads.first() {
            return Err(format!(
                "{}:{}: ambiguous name `{}` (a method of `{}` and a function of a `namespace`)",
                o.pos.0, o.pos.1, o.name, o.method.0
            ));
        }
        tc.link_conses();
        for m in tc.list_metas.clone() {
            if matches!(tc.s.shallow(&Ty::Meta(m)), Ty::Meta(_)) {
                let _ = unify(&mut tc.s, &Ty::Meta(m), &Ty::con("List"));
            }
        }
        tc.link_conses();
        tc.default_literals();
        improve_determining(tc)?;
        let mut pending = std::mem::take(&mut tc.pending);
        for p in &pending {
            if p.is_structural() {
                self.try_settle_record(tc, p, true)?;
            }
        }
        self.decide_list_lits(tc);
        // Check `default` expressions for needed implicit call arguments that were not given
        // and not solved by unification (ADR 0336).
        loop {
            tc.peel_vect_lengths();
            tc.link_lengths();
            let mut added_default = false;
            let checks = tc.call_implicits.clone();
            for c in checks {
                if c.explicit_given
                    || !c.needed
                    || decisions
                        .default_exprs
                        .contains_key(&(c.call_key, c.imp_idx))
                {
                    continue;
                }
                let ImplicitKind::Default(ref default_src) = c.kind else {
                    continue;
                };
                let dom = normalize_ty(&tc.t, &tc.s.apply(&c.dom));
                let val = tc.s.apply(&c.meta);
                let already_solved = hole::written_value(
                    &val,
                    tc.prim(&dom),
                    &c.env,
                    &c.erased_locals,
                    &c.local_ids,
                    &c.shown_ids,
                    &tc.t,
                )
                .is_some();
                if already_solved {
                    continue;
                }
                let shift = 1_000_000_000 + (decisions.default_exprs.len() + 1) * 1_000_000;
                if let Some(te) = implicits::parse_default_expr(default_src, shift) {
                    let mut def_env = c.env.clone();
                    for (pname, pty) in &c.left_params {
                        def_env.insert(pname.clone(), Local::Mono(tc.s.apply(pty)));
                    }
                    self.tc_check(tc, &te, &dom, &def_env)?;
                    decisions.default_exprs.insert((c.call_key, c.imp_idx), te);
                    added_default = true;
                }
            }
            if !added_default {
                break;
            }
            loop {
                let chosen = self.settle_overloads(tc)?;
                let before = tc.pending.len();
                let pending = std::mem::take(&mut tc.pending);
                for p in pending {
                    let record = p.is_structural();
                    if !record || !self.try_settle_record(tc, &p, false)? {
                        tc.pending.push(p);
                    }
                }
                if tc.pending.len() == before && !chosen && !tc.settle_lazy()? {
                    break;
                }
            }
            tc.default_literals();
            improve_determining(tc)?;
            self.decide_list_lits(tc);
        }
        for p in std::mem::take(&mut tc.pending) {
            if p.is_structural() {
                self.try_settle_record(tc, &p, true)?;
            }
            pending.push(p);
        }
        self.decide_holes(tc, decisions);
        decisions
            .local_fn_implicits
            .extend(std::mem::take(&mut tc.local_fn_implicits));
        decisions
            .kept_fn_implicits
            .extend(std::mem::take(&mut tc.kept_fn_implicits));
        decisions
            .local_val_implicits
            .extend(std::mem::take(&mut tc.local_val_implicits));
        decisions.names.extend(std::mem::take(&mut tc.decided));
        for (fn_key, fn_ty) in std::mem::take(&mut tc.local_fns) {
            if fn_returns_io(&tc.t, Some(&tc.s), &fn_ty) {
                decisions.io_local_fns.insert(fn_key);
            }
        }
        let interfaces = tc.t.interfaces();
        let str_metas = std::mem::take(&mut tc.str_lit_metas);
        let fs_iface = self.lookup_iface("FromString", &tc.t);
        for (sl_key, sl_pos, m, extra_givens) in str_metas {
            let t_app = tc.s.apply(&Ty::Meta(m));
            if matches!(t_app, Ty::Meta(x) if x == m)
                || t_app.has_metas()
                || t_app.has_undetermined()
            {
                let _ = unify(&mut tc.s, &Ty::Meta(m), &string());
            } else if t_app != string()
                && let Some(ref fs_i) = fs_iface
            {
                let c = Constraint {
                    iface: fs_i.clone(),
                    args: vec![t_app.clone()],
                };
                let dict = match self.tc_resolve(
                    tc,
                    &interfaces,
                    &c,
                    None,
                    sl_pos,
                    "fromString",
                    &extra_givens,
                ) {
                    Ok(d) => d,
                    Err(e) => {
                        if matches!(
                            &t_app,
                            Ty::Con(cn)
                                if matches!(
                                    cn.as_str(),
                                    "Int"
                                        | "Integer"
                                        | "Double"
                                        | "Char"
                                        | "Bool"
                                        | "Bits8"
                                        | "Bits16"
                                        | "Bits32"
                                        | "Bits64"
                                )
                        ) {
                            if !super::is_stdlib_module(&self.module_path) {
                                return Err(format!(
                                    "{}:{}: type mismatch: expected `{t_app}`, found `String`",
                                    sl_pos.0, sl_pos.1
                                ));
                            }
                            continue;
                        }
                        if !super::is_stdlib_module(&self.module_path) {
                            return Err(e);
                        }
                        continue;
                    }
                };
                decisions.insert(
                    sl_key,
                    Decision::Method {
                        iface: fs_i.clone(),
                        index: 0,
                        dict,
                    },
                );
            }
        }
        for p in pending {
            match p {
                Pending::Method {
                    key,
                    pos,
                    name,
                    iface,
                    index,
                    args,
                    named,
                    extra_givens,
                } => {
                    let c = Constraint {
                        iface: iface.clone(),
                        args,
                    };
                    let is_do = name == "do";
                    if is_do && runs_in_order(&tc.s.apply(&c.args[0]), tc, &extra_givens) {
                        decisions.insert(key, Decision::Sequence);
                        continue;
                    }
                    if named.is_none()
                        && tc.t.builtin_ifaces.contains(&iface)
                        && self.is_direct(tc, &iface, &name, &c.args[0])
                    {
                        decisions.primitive.insert(key);
                        continue;
                    }
                    match self.tc_resolve(
                        tc,
                        &interfaces,
                        &c,
                        named.as_deref(),
                        pos,
                        &name,
                        &extra_givens,
                    ) {
                        Ok(dict) => {
                            // `pure` in `IO` and `map` of a list have their own lowering.
                            let is_prim_builtin = matches!(
                                &dict,
                                Dict::Instance { symbol, .. } if matches!(
                                    (symbol.as_str(), name.as_str()),
                                    ("__bi_Applicative_IO", "pure") | ("__bi_Functor_List", "map")
                                )
                            );
                            if !is_prim_builtin {
                                decisions.insert(key, Decision::Method { iface, index, dict });
                            } else {
                                decisions.primitive.insert(key);
                            }
                        }
                        // The lowering reports the `do` that has no decision.
                        Err(_) if is_do => {}
                        Err(e)
                            if matches!(
                                name.as_str(),
                                "map" | "pure" | "<*>" | ">>=" | "<$>" | "$>" | "<$"
                            ) && !super::is_stdlib_module(&self.module_path)
                                && last_name(&tc.s.apply(&c.args[0]))
                                    .is_some_and(|m| !matches!(m, "IO" | "Elab" | "Grammar")) =>
                        {
                            return Err(e);
                        }
                        Err(_)
                            if tc.t.builtin_ifaces.contains(&iface)
                                && (matches!(
                                    name.as_str(),
                                    "show"
                                        | "print"
                                        | "printLn"
                                        | "map"
                                        | "pure"
                                        | "<*>"
                                        | ">>="
                                        | "<$>"
                                        | "$>"
                                        | "<$"
                                ) || COMPARISONS.contains(&name.as_str())
                                    || ARITHMETIC.contains(&name.as_str())) => {}
                        Err(e) => {
                            if !super::is_stdlib_module(&self.module_path) {
                                return Err(e);
                            }
                        }
                    }
                }
                Pending::Call {
                    key,
                    pos,
                    name,
                    constraints,
                    named,
                    extra_givens,
                } => {
                    let mut ds = Vec::new();
                    let mut ok = true;
                    for (i, c) in constraints.iter().enumerate() {
                        let n = named.get(i).cloned().flatten();
                        match self.tc_resolve(
                            tc,
                            &interfaces,
                            c,
                            n.as_deref(),
                            pos,
                            &name,
                            &extra_givens,
                        ) {
                            Ok(d) => ds.push(d),
                            Err(e) => {
                                if super::is_stdlib_module(&self.module_path) {
                                    ok = false;
                                    break;
                                }
                                return Err(e);
                            }
                        }
                    }
                    if ok {
                        decisions.insert(key, Decision::Dicts(ds));
                    }
                }
                Pending::Supers {
                    key,
                    pos,
                    constraints,
                    using_names,
                    value_contexts,
                } => {
                    let mut ds = Vec::new();
                    let mut ok = true;
                    for c in &constraints {
                        let resolved = using_names.iter().find_map(|n| {
                            self.tc_resolve(tc, &interfaces, c, Some(n), pos, &c.iface, &[])
                                .ok()
                        });
                        let d = match resolved {
                            Some(d) => d,
                            None => {
                                match self.tc_resolve(tc, &interfaces, c, None, pos, &c.iface, &[])
                                {
                                    Ok(d) => d,
                                    Err(e) => {
                                        if super::is_stdlib_module(&self.module_path) {
                                            ok = false;
                                            break;
                                        }
                                        return Err(e);
                                    }
                                }
                            }
                        };
                        let value_args = match self.resolve_super_value_args(
                            tc,
                            &interfaces,
                            &d,
                            c,
                            &value_contexts,
                            pos,
                        ) {
                            Ok(args) => args,
                            Err(e) => {
                                if super::is_stdlib_module(&self.module_path) {
                                    ok = false;
                                    break;
                                }
                                return Err(e);
                            }
                        };
                        ds.push(SuperDict {
                            dict: d,
                            value_args,
                        });
                    }
                    if ok {
                        let has_vc = ds.iter().any(|s| !s.value_args.is_empty());
                        let decision = if has_vc {
                            Decision::Supers(ds)
                        } else {
                            Decision::Dicts(ds.into_iter().map(|s| s.dict).collect())
                        };
                        decisions.insert(key, decision);
                    }
                }
                Pending::Field { .. }
                | Pending::Update { .. }
                | Pending::DPair { .. }
                | Pending::Part { .. } => {}
            }
        }
        decisions
            .consumed_elab
            .extend(std::mem::take(&mut tc.consumed_elab));
        tc.record_steps(decisions);
        for (at, ty) in std::mem::take(&mut tc.exprs) {
            if let Some(p) = tc.prim(&ty) {
                decisions.exprs.insert(at, p);
            }
        }
        self.decide_literals(tc, &interfaces, decisions)?;
        for (at, ty) in std::mem::take(&mut tc.amounts) {
            let amount = match tc.prim(&ty) {
                Some(p) => Some(Amount::Number(p)),
                None => (last_name(&tc.s.apply(&ty)) == Some("Fin")).then_some(Amount::Fin),
            };
            if let Some(amount) = amount {
                decisions.amounts.insert(at, amount);
            }
        }
        for (at, l, r) in std::mem::take(&mut tc.operands) {
            decisions.operands.insert(at, (tc.prim(&l), tc.prim(&r)));
            let operand = normalize_ty(&tc.t, &tc.s.apply(&l));
            if matches!(operand.spine().0, Ty::Con(c) if c == "List") {
                decisions.lists.insert(at);
            }
            let result = normalize_ty(&tc.t, &tc.s.apply(&r));
            if matches!(result.spine().0, Ty::Con(c) if c == "List") {
                decisions.result_lists.insert(at);
            }
            let words = [l, r].map(|ty| {
                let ty = tc.s.apply(&ty);
                match (ty.spine().0, &ty) {
                    (Ty::Undetermined | Ty::Meta(_), _) => None,
                    (_, Ty::Var(v)) => Some(format!("the type variable `{v}`")),
                    _ => Some(format!("`{ty}`")),
                }
            });
            decisions.words.insert(at, words);
        }
        Ok(())
    }

    /// Whether the method `name` of the built-in interface `iface` is a primitive operation for
    /// the type `ty`.
    fn is_direct(&self, tc: &Tc, iface: &str, name: &str, ty: &Ty) -> bool {
        let Some(con) = tc.con_name(ty) else {
            return false;
        };
        match iface {
            "Num" | "Neg" | "Abs" | "Fractional" | "Integral" => {
                ARITHMETIC.contains(&name)
                    && number::TYPES.contains(&con.as_str())
                    && number::implements(iface, &con, self.imports.stdlib.contains("Data.Nat"))
            }
            // `compare`, `max` and `min` have no other lowering.
            "Eq" | "Ord" => {
                COMPARISONS.contains(&name)
                    && con != "String"
                    && (Prim::named(&con).is_some() || con == "Bool")
            }
            // The text of a `String` is itself.
            "Interpolation" => con == "String",
            "Show" => {
                matches!(Prim::named(&con), Some(Prim::Fixed { bits, signed }) if signed || bits < 64)
            }
            _ => false,
        }
    }

    /// Decide what the integer literals stand for.
    fn decide_literals(
        &mut self,
        tc: &mut Tc,
        interfaces: &BTreeMap<String, mimoid_lang_common::types::Interface>,
        decisions: &mut Decisions,
    ) -> Result<(), String> {
        for lit in std::mem::take(&mut tc.literals) {
            let ty = normalize_ty(&tc.t, &tc.s.apply(&lit.ty));
            let found = match (tc.prim(&ty), ty.spine()) {
                (Some(Prim::String | Prim::Char), _) => {
                    Err(format!("no implementation of `Num` for `{ty}`"))
                }
                (Some(p), _) => Ok(NumberAs::Prim(p)),
                (None, (Ty::Con(c), args)) if c == "Fin" => match args[..] {
                    [Ty::Lit(Literal::Int(n))]
                        if lit.text.parse::<i64>().is_ok_and(|k| k >= *n) =>
                    {
                        Err(format!("`{}` is not a value of `{ty}`", lit.text))
                    }
                    _ => Ok(NumberAs::Fin),
                },
                (None, (Ty::Meta(_) | Ty::Undetermined, _)) => {
                    Err(format!("cannot determine the type for `{}`", lit.text))
                }
                _ => self.literal_method(tc, interfaces, &ty, &lit),
            };
            // The lowering refuses a literal without a type, after it looked at the names.
            if let Err(message) = &found
                && !matches!(ty.spine().0, Ty::Meta(_) | Ty::Undetermined)
                && !super::is_stdlib_module(&self.module_path)
            {
                return Err(format!("{}:{}: {message}", lit.pos.0, lit.pos.1));
            }
            if let Ty::Con(c) = ty.spine().0
                && super::is_stdlib_module(&self.module_path)
                && tc.t.data_defs.get(c).is_some_and(|d| {
                    let ctors: Vec<&str> = d.ctors.iter().map(|c| c.name.as_str()).collect();
                    ctors == ["Z", "S"]
                })
            {
                decisions.data_nats.insert(lit.key);
            }
            decisions.literals.insert(lit.key, found);
        }
        Ok(())
    }

    /// `fromInteger` for the literal `lit` of the type `ty`.
    fn literal_method(
        &self,
        tc: &Tc,
        interfaces: &BTreeMap<String, mimoid_lang_common::types::Interface>,
        ty: &Ty,
        lit: &NumberLit,
    ) -> Result<NumberAs, String> {
        let none = || format!("no implementation of `Num` for `{ty}`");
        let (iface, index) =
            tc.t.methods
                .get("fromInteger")
                .and_then(|ms| ms.first())
                .cloned()
                .ok_or_else(none)?;
        let c = Constraint {
            iface: iface.clone(),
            args: vec![ty.clone()],
        };
        self.tc_resolve(
            tc,
            interfaces,
            &c,
            None,
            lit.pos,
            "fromInteger",
            &lit.extra_givens,
        )
        .map(|dict| NumberAs::Method { iface, index, dict })
        .map_err(|_| none())
    }

    #[allow(clippy::too_many_arguments)]
    fn tc_resolve(
        &self,
        tc: &Tc,
        interfaces: &BTreeMap<String, mimoid_lang_common::types::Interface>,
        c: &Constraint,
        named: Option<&str>,
        (line, col): (usize, usize),
        name: &str,
        extra_givens: &[(Constraint, Option<String>)],
    ) -> Result<Dict, String> {
        let mut all_givens = tc.givens[..tc.base_givens].to_vec();
        all_givens.extend(extra_givens.iter().map(|(g, _)| g.clone()));
        if let Some(n) = named {
            let applied_c = Constraint {
                iface: c.iface.clone(),
                args: c.args.iter().map(|a| tc.s.apply(a)).collect(),
            };
            for (idx, (g, gn)) in extra_givens.iter().enumerate() {
                if gn.as_deref() == Some(n) {
                    let applied_g = Constraint {
                        iface: g.iface.clone(),
                        args: g.args.iter().map(|a| tc.s.apply(a)).collect(),
                    };
                    if applied_g == applied_c {
                        return Ok(Dict::Param(tc.base_givens + idx));
                    }
                }
            }
        }
        let r = match named {
            Some(n) => resolve_named(&tc.t.instances, interfaces, &all_givens, &tc.s, n, c),
            None => resolve_in(&tc.t.instances, interfaces, &all_givens, &tc.s, c),
        };
        if r.is_err() && named.is_none() && c.args.len() == 1 {
            let iface_short = c.iface.rsplit('.').next().unwrap_or(&c.iface);
            if matches!(iface_short, "Functor" | "Applicative" | "Monad") {
                let arg0 = tc.s.apply(&c.args[0]);
                if let Ty::Var(ref v) = arg0
                    && (tc.has_io_vars.contains(v)
                        || all_givens.iter().any(|g| {
                            g.iface.rsplit('.').next() == Some("HasIO")
                                && g.args.first().map(|a| tc.s.apply(a)) == Some(arg0.clone())
                        }))
                {
                    return Ok(Dict::Instance {
                        symbol: format!("__bi_{iface_short}_IO"),
                        args: Vec::new(),
                    });
                }
            }
        }
        r.map_err(|e| match e {
            ResolveError::NoInstance(c) => {
                let iface = c.iface.rsplit('.').next().unwrap_or(&c.iface).to_owned();
                let tys: Vec<String> = c.args.iter().map(ToString::to_string).collect();
                format!(
                    "{line}:{col}: no implementation of `{iface}` for `{}`",
                    tys.join(" ")
                )
            }
            ResolveError::Undetermined(_) => {
                format!("{line}:{col}: cannot determine the type for `{name}`")
            }
            ResolveError::UnknownNamed(n) => {
                format!("{line}:{col}: no implementation named `{n}`")
            }
        })
    }

    /// Resolve non-interface value contexts required by a parent implementation (ADR 0449).
    /// Direct runtime value matches take priority over `%hint` lookup (I2); `%hint` lookup
    /// requires a unique visible function with exactly one explicit runtime argument (I1, I3, I4).
    fn resolve_super_value_args(
        &self,
        tc: &Tc,
        interfaces: &BTreeMap<String, mimoid_lang_common::types::Interface>,
        dict: &Dict,
        constraint: &Constraint,
        vc_env: &[(usize, Ty)],
        pos: (usize, usize),
    ) -> Result<Vec<ValueArg>, String> {
        let Dict::Instance { symbol, .. } = dict else {
            return Ok(Vec::new());
        };
        let Some(vcs) = tc.t.impl_value_contexts.get(symbol) else {
            return Ok(Vec::new());
        };
        let Some(parent_inst) = tc.t.instances.iter().find(|i| i.symbol == *symbol) else {
            return Ok(Vec::new());
        };
        let mut parent_binds = BTreeMap::new();
        for (pat, arg) in parent_inst.head.iter().zip(&constraint.args) {
            let p_norm = normalize_ty(&tc.t, pat);
            let a_norm = normalize_ty(&tc.t, &tc.s.apply(arg));
            match_type_pattern(&p_norm, &a_norm, &mut parent_binds);
        }
        let mut out = Vec::with_capacity(vcs.len());
        for vc in vcs {
            let need = normalize_ty(&tc.t, &tc.s.apply(&vc.ty.subst_vars(&parent_binds)));
            // (a) Direct runtime value match first (ADR 0449 I2).
            let direct_hits: Vec<usize> = vc_env
                .iter()
                .filter_map(|(idx, vty)| {
                    let vn = normalize_ty(&tc.t, vty);
                    (vn == need || same_shape_ignoring_qual(&tc.t, &vn, &need)).then_some(*idx)
                })
                .collect();
            if let [idx] = direct_hits.as_slice() {
                out.push(ValueArg::Direct(*idx));
                continue;
            }
            if direct_hits.len() > 1 {
                return Err(format!(
                    "{}:{}: ambiguous value context `{need}` for parent `{}`",
                    pos.0, pos.1, constraint.iface
                ));
            }
            // (b) Single visible `%hint` function with exactly one explicit runtime argument.
            let mut candidates = Vec::new();
            for hsym in &tc.t.hints {
                let Some(fty) = tc.t.fn_types.get(hsym) else {
                    continue;
                };
                let mut trial = tc.clone();
                let (inst_ty, constraints) = trial.instantiate(fty);
                let Some((arg_ty, ret_ty)) = single_runtime_arg_fn(&inst_ty) else {
                    continue;
                };
                let ret_norm = normalize_ty(&trial.t, &trial.s.apply(&ret_ty));
                if unify(&mut trial.s, &ret_norm, &need).is_err() {
                    continue;
                }
                let arg_norm = normalize_ty(&trial.t, &trial.s.apply(&arg_ty));
                for (idx, vty) in vc_env {
                    let mut vtrial = trial.clone();
                    let vn = normalize_ty(&vtrial.t, vty);
                    if unify(&mut vtrial.s, &arg_norm, &vn).is_err() {
                        continue;
                    }
                    let dicts: Result<Vec<Dict>, String> = constraints
                        .iter()
                        .map(|hc| self.tc_resolve(&vtrial, interfaces, hc, None, pos, hsym, &[]))
                        .collect();
                    if let Ok(dicts) = dicts {
                        candidates.push(ValueArg::HintCall {
                            sym: hsym.clone(),
                            dicts,
                            arg: *idx,
                        });
                    }
                }
            }
            match candidates.as_slice() {
                [only] => out.push(only.clone()),
                [] => {
                    return Err(format!(
                        "{}:{}: cannot determine value context `{need}` for parent `{}`",
                        pos.0, pos.1, constraint.iface
                    ));
                }
                _ => {
                    return Err(format!(
                        "{}:{}: ambiguous `%hint` candidates for value context `{need}` of parent `{}`",
                        pos.0, pos.1, constraint.iface
                    ));
                }
            }
        }
        Ok(out)
    }

    fn postfix_fn_candidates(&self, t: &Tables, field: &str) -> Vec<(String, FnType)> {
        let dot_name = format!(".{field}");
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for m in self
            .cur_ns
            .ancestors()
            .take_while(|m| self.file_modules.contains(m))
            .chain(self.file_modules.iter().cloned())
        {
            if let Some((sym, _, _)) = self.mod_fns.get(&(m, dot_name.clone()))
                && seen.insert(sym.clone())
                && let Some(fty) = t.fn_types.get(sym)
            {
                out.push((sym.clone(), fty.clone()));
            }
        }
        for m in self.imported_modules() {
            let Some(names) = self.names.names(&m) else {
                continue;
            };
            for n in names.iter().filter(|n| {
                n.public
                    && n.name == dot_name
                    && !matches!(
                        n.kind,
                        mimoid_lang_common::names::NameKind::Constructor { .. }
                    )
            }) {
                if seen.insert(n.symbol.clone())
                    && let Some(fty) = t.fn_types.get(&n.symbol)
                {
                    out.push((n.symbol.clone(), fty.clone()));
                }
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn try_settle_postfix_fn(
        &self,
        tc: &mut Tc,
        key: usize,
        pos: (usize, usize),
        field: &str,
        arg: &Ty,
        result: &Ty,
        extra_givens: &[(Constraint, Option<String>)],
        last: bool,
    ) -> Result<bool, String> {
        let cands = self.postfix_fn_candidates(&tc.t, field);
        if cands.is_empty() {
            if last {
                if super::is_stdlib_module(&self.module_path) {
                    return Ok(true);
                }
                return Err(format!(
                    "{}:{}: cannot determine the type for `{field}`",
                    pos.0, pos.1
                ));
            }
            return Ok(false);
        }
        let arg_applied = tc.s.apply(arg);
        if !last && cands.len() > 1 && (arg_applied.has_metas() || arg_applied.has_undetermined()) {
            return Ok(false);
        }
        let mut matched = Vec::new();
        for (sym, fty) in &cands {
            let mut tc_try = tc.clone_subst_only();
            let (inst_ty, cs) = tc_try.instantiate(fty);
            let mut cur = inst_ty;
            let mask = super::classes::erasure_mask_of(&fty.ty).unwrap_or_default();
            for &erased in &mask {
                let (d, c) = tc_try.split_arrow(&cur);
                if !erased {
                    let mut s_try = tc_try.s.clone();
                    if unify(&mut s_try, arg, &d).is_ok() {
                        matched.push((sym.clone(), fty.clone(), cs));
                    }
                    break;
                }
                cur = c;
            }
            if mask.is_empty() {
                let (d, _) = tc_try.split_arrow(&cur);
                let mut s_try = tc_try.s.clone();
                if unify(&mut s_try, arg, &d).is_ok() {
                    matched.push((sym.clone(), fty.clone(), Vec::new()));
                }
            }
        }
        if matched.len() == 1 {
            let (sym, fty, _) = matched.into_iter().next().unwrap();
            let (inst_ty, cs) = tc.instantiate(&fty);
            if !last && !cs.is_empty() {
                return Ok(false);
            }
            let mask = super::classes::erasure_mask_of(&fty.ty).unwrap_or_default();
            let mut cur = inst_ty;
            let mut first_dom = Ty::Undetermined;
            let mut ret_ty = Ty::Undetermined;
            if mask.is_empty() {
                let (d, c) = tc.split_arrow(&cur);
                first_dom = d;
                ret_ty = c;
            } else {
                for &erased in &mask {
                    let (d, c) = tc.split_arrow(&cur);
                    if !erased {
                        first_dom = d;
                        ret_ty = c;
                        break;
                    }
                    cur = c;
                }
            }
            let _ = unify(&mut tc.s, arg, &first_dom);
            let _ = unify(&mut tc.s, result, &ret_ty);
            let interfaces = tc.t.interfaces();
            let mut dicts = Vec::with_capacity(cs.len());
            for c in &cs {
                match self.tc_resolve(tc, &interfaces, c, None, pos, field, extra_givens) {
                    Ok(d) => dicts.push(d),
                    Err(e) => {
                        if super::is_stdlib_module(&self.module_path) {
                            return Ok(true);
                        }
                        return Err(e);
                    }
                }
            }
            tc.decided.push((key, Decision::PostfixFn { sym, dicts }));
            return Ok(true);
        }
        if last {
            if super::is_stdlib_module(&self.module_path) {
                return Ok(true);
            }
            return Err(format!(
                "{}:{}: cannot determine the type for `{field}`",
                pos.0, pos.1
            ));
        }
        Ok(false)
    }

    /// Choose the record of a pending projection or update; with `last`, an undetermined
    /// choice is an error. Returns whether `p` is settled (or not a record decision).
    fn try_settle_record(&mut self, tc: &mut Tc, p: &Pending, last: bool) -> Result<bool, String> {
        match p {
            Pending::Field {
                key,
                pos,
                field,
                arg,
                result,
                extra_givens,
            } => {
                if matches!(field.as_str(), "fst" | "snd")
                    && !tc.t.records.contains_key("DPair")
                    && let Some((a, b)) = dpair_types(tc, arg, &Ty::Undetermined)
                {
                    let part = if field == "fst" { a } else { b };
                    let _ = unify(&mut tc.s, result, &part);
                    tc.decided.push((
                        *key,
                        Decision::Field {
                            record: "DPair".to_owned(),
                        },
                    ));
                    return Ok(true);
                }
                let has_postfix = !self.postfix_fn_candidates(&tc.t, field).is_empty();
                let Some(rec) = choose_record(tc, arg, std::slice::from_ref(field), has_postfix)
                else {
                    return self.try_settle_postfix_fn(
                        tc,
                        *key,
                        *pos,
                        field,
                        arg,
                        result,
                        extra_givens,
                        last,
                    );
                };
                let fty = self.instantiate_field(tc, &rec, field, arg);
                let _ = unify(&mut tc.s, result, &fty);
                tc.decided.push((*key, Decision::Field { record: rec }));
                Ok(true)
            }
            Pending::Update {
                key,
                pos,
                fields,
                arg,
            } => {
                let Some(rec) = choose_record(tc, arg, fields, false) else {
                    if last {
                        if super::is_stdlib_module(&self.module_path) {
                            return Ok(true);
                        }
                        return Err(format!(
                            "{}:{}: cannot determine the type for `{}`",
                            pos.0,
                            pos.1,
                            fields.first().cloned().unwrap_or_default()
                        ));
                    }
                    return Ok(false);
                };
                if let Some(r) = tc.t.records.get(&rec).cloned() {
                    let map: BTreeMap<String, Ty> =
                        r.params.iter().map(|p| (p.clone(), tc.fresh())).collect();
                    let _ = unify(&mut tc.s, arg, &r.ty().subst_vars(&map));
                }
                tc.decided.push((*key, Decision::Update { record: rec }));
                Ok(true)
            }
            Pending::DPair {
                pos,
                pair,
                value,
                first,
                second,
                parts,
            } => {
                let (a, b) = match normalize_ty(&tc.t, &tc.s.apply(pair)).spine() {
                    (Ty::Meta(_), _) if !last => return Ok(false),
                    (Ty::Undetermined, _) => (Ty::Undetermined, Ty::Undetermined),
                    _ => match dpair_types(tc, pair, value) {
                        Some(parts) => parts,
                        None => {
                            let built = dpair(first.clone(), second.clone());
                            tc.unify_pos(*pos, pair, &built)?;
                            return Ok(true);
                        }
                    },
                };
                match parts.as_deref() {
                    Some([x, y]) => {
                        tc.supply(x, &a, first)?;
                        tc.supply(y, &b, second)?;
                    }
                    None => {
                        tc.unify_pos(*pos, &a, first)?;
                        tc.unify_pos(*pos, &b, second)?;
                    }
                }
                Ok(true)
            }
            Pending::Part {
                key,
                first,
                arg,
                result,
            } => {
                let found = normalize_ty(&tc.t, &tc.s.apply(arg));
                let (part, record) = match found.spine() {
                    (Ty::Meta(_), _) if !last => return Ok(false),
                    (Ty::Undetermined, _) => (Ty::Undetermined, None),
                    _ => match dpair_types(tc, arg, &Ty::Undetermined) {
                        Some((a, b)) => (if *first { a } else { b }, Some("DPair")),
                        None => {
                            let (a, b) = (tc.fresh(), tc.fresh());
                            let pair = Ty::apps(Ty::con("Pair"), vec![a.clone(), b.clone()]);
                            match unify(&mut tc.s, &found, &pair) {
                                Ok(()) => (if *first { a } else { b }, Some("Pair")),
                                Err(_) => (Ty::Undetermined, None),
                            }
                        }
                    },
                };
                tc.note_unknown(result, &part);
                let _ = unify(&mut tc.s, result, &part);
                if let Some(record) = record {
                    let record = record.to_owned();
                    tc.decided.push((*key, Decision::Field { record }));
                }
                Ok(true)
            }
            Pending::Method { .. } | Pending::Supers { .. } | Pending::Call { .. } => Ok(true),
        }
    }

    /// Settle `p` now if the types that it needs are known.
    fn settle_or_defer(&mut self, tc: &mut Tc, p: Pending) -> Result<(), String> {
        if !self.try_settle_record(tc, &p, false)? {
            tc.pending.push(p);
        }
        Ok(())
    }

    /// The type of the dependent pair of `a` and `b` at `n`.
    fn tc_dpair(
        &mut self,
        tc: &mut Tc,
        n: &CstNode,
        [a, b]: [&CstNode; 2],
        env: &Env,
    ) -> Result<Ty, String> {
        if b.kind != "ArgExpr" && self.is_dpair_type(a, |x| env.contains_key(x)) {
            return Ok(Ty::con("Type"));
        }
        if let Some(pair) = tc.wanted_value(n)
            && let Some((x, y)) = dpair_types(tc, &pair, &Ty::Undetermined)
        {
            tc.want(a, &x);
            tc.want(b, &y);
        }
        let mut value = Ty::Undetermined;
        let first = match hole::hole_atom(a) {
            Some(atom) => {
                let ty = tc.fresh();
                value = tc.fresh();
                tc.push_hole(atom, ty.clone(), value.clone(), false, env);
                ty
            }
            None => self.tc_infer(tc, a, env)?,
        };
        let second = match self.dpair_parts(b) {
            Some(parts) if b.kind == "NestedDPair" => self.tc_dpair(tc, b, parts, env)?,
            _ => self.tc_infer(tc, b, env)?,
        };
        let pair = tc.fresh();
        tc.pending.push(Pending::DPair {
            pos: pos(n),
            pair: pair.clone(),
            value,
            first,
            second,
            parts: Some(Box::new([a.clone(), b.clone()])),
        });
        Ok(pair)
    }

    /// The type of `fst` or `snd` at `nm` for an argument of the type `arg`.
    fn tc_part(&mut self, tc: &mut Tc, nm: &CstNode, raw: &str, arg: Ty) -> Result<Ty, String> {
        let result = tc.fresh();
        let part = Pending::Part {
            key: key(nm),
            first: raw == "fst",
            arg,
            result: result.clone(),
        };
        self.settle_or_defer(tc, part)?;
        Ok(result)
    }

    /// Unify `arg` with record `rec` (fresh parameters) and return the type of `field`.
    fn instantiate_field(&mut self, tc: &mut Tc, rec: &str, field: &str, arg: &Ty) -> Ty {
        let Some(r) = tc.t.records.get(rec).cloned() else {
            return Ty::Undetermined;
        };
        let map: BTreeMap<String, Ty> = r.params.iter().map(|p| (p.clone(), tc.fresh())).collect();
        let _ = unify(&mut tc.s, arg, &r.ty().subst_vars(&map));
        r.fields
            .iter()
            .find(|(n, _)| n == field)
            .map_or(Ty::Undetermined, |(_, t)| t.subst_vars(&map))
    }

    /// A projection of `field` from a value of type `arg` at `node`: decided now when the
    /// record is known, else pending. Returns the type of the field.
    fn tc_field(&mut self, tc: &mut Tc, node: &CstNode, field: &str, arg: Ty) -> Ty {
        let result = tc.fresh();
        let p = Pending::Field {
            key: key(node),
            pos: pos(node),
            field: field.to_owned(),
            arg,
            result: result.clone(),
            extra_givens: tc.extra_givens(),
        };
        if !matches!(self.try_settle_record(tc, &p, false), Ok(true)) {
            tc.pending.push(p);
        }
        result
    }

    // ----- clauses and local definitions -----

    fn tc_clause_arg(&mut self, tc: &mut Tc, arg: &ClauseArg<'_>, expected: &Ty, env: &mut Env) {
        match arg {
            ClauseArg::Brace(ba) => {
                bind_all(ba, env);
                tc.gadt_refined = true;
            }
            ClauseArg::Node(n) => {
                self.tc_pat(tc, n, expected, env);
            }
            ClauseArg::Infix {
                op,
                op_node,
                lhs,
                rhs,
            } => {
                let (d1, d2) = self.tc_pat_infix_pair(tc, op_node, op, expected);
                self.tc_clause_arg(tc, lhs, &d1, env);
                self.tc_clause_arg(tc, rhs, &d2, env);
            }
        }
    }

    /// Check one clause `f p1 ... pn = rhs` against the declared type `ty` (None:
    /// undeclared). `dependent` is the declared type with its applications of type functions,
    /// if it has any.
    fn tc_clause(
        &mut self,
        tc: &mut Tc,
        def: &CstNode,
        ty: Option<Ty>,
        dependent: Option<&Ty>,
        env: &Env,
    ) -> Result<(), String> {
        let Some(ca) = def.child_rule("ClauseAt") else {
            return Ok(());
        };
        let clause = WithClause::outermost(ca);
        self.tc_clause_at(tc, clause, &[], ty, dependent, env)
    }

    /// Check a clause that has `pats`, patterns of the types beside them, after `|`.
    fn tc_clause_at(
        &mut self,
        tc: &mut Tc,
        clause: WithClause<'_>,
        pats: &[(&CstNode, Ty)],
        ty: Option<Ty>,
        dependent: Option<&Ty>,
        outer_env: &Env,
    ) -> Result<(), String> {
        let ca = clause.at;
        let Some(rhs) = clause.rhs() else {
            return Ok(());
        };
        let declared = ty.clone();
        let prev_gadt = tc.gadt_refined;
        let prev_g = tc.givens.len();
        let prev_gv = tc.given_vars.len();
        let prev_ids = tc.local_ids.clone();
        let prev_erased = tc.erased_locals.clone();
        let prev_shown = tc.shown_ids.clone();
        let prev_local_imp = tc.local_imp_map.clone();
        tc.gadt_refined = false;
        let mut env = outer_env.clone();
        if let Some(ref t) = ty {
            let fvs = super::erased::auto_bound(t);
            tc.implicits.extend(fvs.iter().cloned());
            for fv in fvs {
                env.entry(fv).or_insert(Local::Mono(Ty::Undetermined));
            }
        }
        let mut forced = Vec::new();
        let mut links = Vec::new();
        let mut lhs_params: Vec<(Option<String>, Ty)> = Vec::new();
        let mut cur = ty.unwrap_or(Ty::Undetermined);
        let lhs_parsed = extract_clause_lhs_from_ca(clause.lhs, &self.fixities);
        let brace_map = lhs_parsed
            .as_ref()
            .map(implicits::lhs_brace_map)
            .unwrap_or_default();
        let mut pos_braces: Vec<&CstNode> = Vec::new();
        if let Some(lhs) = &lhs_parsed {
            for arg in &lhs.args {
                if let ClauseArg::Brace(ba) = arg
                    && ba.collect_text().trim_start().starts_with("@{")
                    && let Some(te) = ba.child_rule("TypeExpr")
                {
                    pos_braces.push(te);
                }
            }
        }
        let mut matched_braces: BTreeSet<String> = BTreeSet::new();
        let mut auto_idx = 0usize;
        let clause_bid = clause.lhs.span.start.offset;
        let bind_implicit_pi = |this: &mut Self,
                                tc: &mut Tc,
                                env: &mut Env,
                                links: &mut Vec<(String, String)>,
                                matched_braces: &mut BTreeSet<String>,
                                auto_idx: &mut usize,
                                name: Option<String>,
                                quantity: Quantity,
                                dom: Ty,
                                cod: Ty|
         -> Ty {
            if let Some(n) = name {
                let eligible = implicits::is_eligible_implicit(Some(&n), quantity, &dom);
                match brace_map.get(&n) {
                    Some(Some(pat_te)) => {
                        matched_braces.insert(n.clone());
                        let refined = if mentions(&cod, &n) {
                            if clause_variable(pat_te).is_none() {
                                tc.gadt_refined = true;
                            }
                            match this.shown_value(tc, pat_te, env, links) {
                                Ty::Undetermined => cod,
                                value => cod.subst_vars(&BTreeMap::from([(n.clone(), value)])),
                            }
                        } else {
                            cod
                        };
                        this.tc_pat(tc, pat_te, &dom, env);
                        if !eligible {
                            for v in super::erased::variables(pat_te) {
                                tc.erased_locals.insert(v);
                            }
                        }
                        return refined;
                    }
                    Some(None) => {
                        matched_braces.insert(n.clone());
                    }
                    None => {}
                }
                if eligible {
                    tc.erased_locals.remove(&n);
                    tc.local_ids.insert(n.clone(), clause_bid);
                    tc.shown_ids.insert(n.clone(), clause_bid);
                    env.insert(n.clone(), Local::Dependent(dom, Some(n)));
                } else {
                    env.entry(n.clone()).or_insert(Local::Mono(dom.clone()));
                    if quantity == Quantity::Zero || hole::is_kind(&dom) {
                        tc.erased_locals.insert(n);
                    }
                }
            } else if implicits::is_eligible_implicit(None, quantity, &dom) {
                let idx = *auto_idx;
                *auto_idx += 1;
                if let Some(pat_te) = pos_braces.get(idx) {
                    this.tc_pat(tc, pat_te, &dom, env);
                }
                let n = format!("%auto_{idx}");
                tc.erased_locals.remove(&n);
                tc.local_ids.insert(n.clone(), clause_bid);
                tc.shown_ids.insert(n.clone(), clause_bid);
                env.insert(n, Local::Mono(dom));
            }
            cod
        };
        // Rigid: leading implicit binders of the declared type stay variables or match `{n = pat}`.
        while let Ty::Pi {
            implicit: true,
            name,
            quantity,
            dom,
            cod,
        } = cur
        {
            cur = bind_implicit_pi(
                self,
                tc,
                &mut env,
                &mut links,
                &mut matched_braces,
                &mut auto_idx,
                name,
                quantity,
                *dom,
                *cod,
            );
        }
        if let Some(lhs) = &lhs_parsed {
            let mut pos_idx = 0usize;
            for arg in &lhs.args {
                if let ClauseArg::Brace(ba) = arg {
                    let is_pos = ba.collect_text().trim_start().starts_with("@{");
                    let unmatched_pos = is_pos && {
                        let i = pos_idx;
                        pos_idx += 1;
                        i >= auto_idx
                    };
                    let unmatched = ba.child_rules("NamedArg").into_iter().any(|na| {
                        na.child_rule("SimpleNamedArg")
                            .is_some_and(|s| !matched_braces.contains(s.collect_text().trim()))
                    });
                    if unmatched || unmatched_pos {
                        self.tc_clause_arg(tc, arg, &Ty::Undetermined, &mut env);
                    }
                    continue;
                }
                while let Ty::Pi {
                    implicit: true,
                    name,
                    quantity,
                    dom,
                    cod,
                } = cur.clone()
                {
                    cur = bind_implicit_pi(
                        self,
                        tc,
                        &mut env,
                        &mut links,
                        &mut matched_braces,
                        &mut auto_idx,
                        name,
                        quantity,
                        *dom,
                        *cod,
                    );
                }
                let (dom, cod) = match cur.clone() {
                    Ty::Pi { name, dom, cod, .. } => {
                        let cod = match (&name, arg) {
                            (Some(n), ClauseArg::Node(p))
                                if mentions(&cod, n)
                                    && !(hole::is_kind(&dom) && p.collect_text().trim() == "_") =>
                            {
                                if clause_variable(p).is_none() {
                                    tc.gadt_refined = true;
                                }
                                match self.shown_value(tc, p, &env, &mut links) {
                                    Ty::Undetermined => *cod,
                                    value => cod.subst_vars(&BTreeMap::from([(n.clone(), value)])),
                                }
                            }
                            _ => *cod,
                        };
                        (*dom, cod)
                    }
                    _ => (Ty::Undetermined, Ty::Undetermined),
                };
                let param_name = match arg {
                    ClauseArg::Node(n) => clause_variable(n),
                    _ => None,
                };
                lhs_params.push((param_name, dom.clone()));
                match arg {
                    ClauseArg::Node(n) if !pats.is_empty() && self.is_forced(n) => {
                        forced.push((*n, dom));
                    }
                    _ => {
                        let before =
                            std::mem::replace(&mut self.values_after_bar, !pats.is_empty());
                        self.tc_clause_arg(tc, arg, &dom, &mut env);
                        self.values_after_bar = before;
                    }
                }
                cur = cod;
            }
        }
        while let Ty::Pi {
            implicit: true,
            cod,
            ..
        } = cur.clone()
        {
            cur = *cod;
        }
        for (p, ty) in pats {
            self.tc_pat(tc, p, ty, &mut env);
        }
        for (n, ty) in forced {
            self.tc_check(tc, n, &ty, &env)?;
        }
        if let Some(sig) = dependent
            && let Some(lhs) = extract_clause_lhs_from_ca(clause.lhs, &self.fixities)
        {
            let t = tc.t.clone();
            let body = rhs.child_rule("TypeExpr");
            if let Some(ty) = self.dependent_params(&t, sig, &lhs.args, body, &mut env) {
                cur = ty;
            }
        }
        link(&mut env, links, &tc.local_ids, &mut tc.shown_ids);
        if tc.given_vars.len() > prev_gv {
            self.local_dicts
                .insert(ca.span.start.offset, tc.given_vars[prev_gv..].to_vec());
        }
        if rhs.child_rule("WithStart").is_some() {
            let res = self.tc_with(
                tc,
                clause,
                &lhs_params,
                pats,
                (declared, dependent),
                (outer_env, &env),
            );
            tc.truncate_pat_dicts(prev_g, prev_gv);
            tc.gadt_refined = prev_gadt;
            tc.local_ids = prev_ids;
            tc.erased_locals = prev_erased;
            tc.shown_ids = prev_shown;
            tc.local_imp_map = prev_local_imp;
            return res;
        }
        if rhs.child_rule("TypeExpr").is_none() {
            tc.truncate_pat_dicts(prev_g, prev_gv);
            tc.gadt_refined = prev_gadt;
            tc.local_ids = prev_ids;
            tc.erased_locals = prev_erased;
            tc.shown_ids = prev_shown;
            tc.local_imp_map = prev_local_imp;
            return Ok(());
        }
        if let Some(wb) = rhs.child_rule("WhereBlock")
            && let Some(blk) = wb
                .child_rule("BlockAfter")
                .or_else(|| wb.find_first("Block"))
        {
            env = self.tc_local_block(tc, blk, &env)?;
        }
        let res = if let Some(te) = rhs.child_rule("TypeExpr") {
            self.tc_check(tc, te, &cur, &env)
        } else {
            Ok(())
        };
        tc.truncate_pat_dicts(prev_g, prev_gv);
        tc.gadt_refined = prev_gadt;
        tc.local_ids = prev_ids;
        tc.erased_locals = prev_erased;
        tc.shown_ids = prev_shown;
        tc.local_imp_map = prev_local_imp;
        res
    }

    /// Check the clauses of the `with` of `clause`, a clause of a function of the type `ty`.
    /// `env` is the environment around the function, and that of the right side of `clause`.
    fn tc_with(
        &mut self,
        tc: &mut Tc,
        clause: WithClause<'_>,
        lhs_params: &[(Option<String>, Ty)],
        pats: &[(&CstNode, Ty)],
        (ty, dependent): (Option<Ty>, Option<&Ty>),
        (outer_env, env): (&Env, &Env),
    ) -> Result<(), String> {
        let Some(rhs) = clause.rhs() else {
            return Ok(());
        };
        let problems = with::problems(rhs);
        let mut prob_env = env.clone();
        for (name, _) in lhs_params {
            if let Some(v) = name
                && let Some(Local::Mono(t)) = prob_env.get(v).cloned()
            {
                prob_env.insert(v.clone(), Local::Dependent(t, Some(v.clone())));
            }
        }
        let mut tys: Vec<Ty> = pats.iter().map(|(_, ty)| ty.clone()).collect();
        for p in &problems {
            tys.push(self.tc_simpler(tc, p, &prob_env)?);
        }
        let mut inner_env = outer_env.clone();
        for proof in problems.iter().filter_map(|p| with::proof_name(p)) {
            inner_env.insert(proof, Local::Mono(Ty::Undetermined));
        }
        let lhs = extract_clause_lhs_from_ca(clause.lhs, &self.fixities);
        if let Some(lhs) = &lhs {
            let mut with_ty = Ty::arrows(tys.clone(), Ty::con("Unit"));
            for (name, dom) in lhs_params.iter().rev() {
                with_ty = Ty::Pi {
                    name: name.clone(),
                    implicit: false,
                    quantity: Quantity::Many,
                    dom: Box::new(dom.clone()),
                    cod: Box::new(with_ty),
                };
            }
            let values = FnType::plain(with_ty);
            inner_env.insert(with::with_key(&lhs.head, tys.len()), Local::Poly(values));
        }
        let names = match (dependent, &lhs) {
            (Some(sig), Some(lhs)) => Self::clause_parameters(sig, &lhs.args),
            _ => BTreeMap::new(),
        };
        let around: Vec<&CstNode> = pats.iter().map(|(p, _)| *p).collect();
        for (inner, inner_pats) in clause.inner(&around) {
            let refined = dependent.map(|sig| {
                let mut t = (*tc.t).clone();
                t.keep_type_fns = true;
                let new = &inner_pats[pats.len().min(inner_pats.len())..];
                problems.iter().zip(new).fold(sig.clone(), |sig, (e, r)| {
                    self.with_refined(&t, &sig, e, r, &names)
                })
            });
            // The variables of the outer clause in the types of the values, as the inner clause
            // names them.
            let mut map = BTreeMap::new();
            if let (Some(outer), Some(inner)) =
                (&lhs, extract_clause_lhs_from_ca(inner.lhs, &self.fixities))
            {
                for (o, i) in outer.args.iter().zip(&inner.args) {
                    if let (ClauseArg::Node(o), ClauseArg::Node(i)) = (o, i)
                        && let Some(x) = clause_variable(o)
                        && Some(&x) != clause_variable(i).as_ref()
                    {
                        let t = tc.t.clone();
                        map.insert(x, self.pattern_index(i, &t));
                    }
                }
            }
            let tys = tys.iter().map(|ty| tc.s.apply(ty).subst_vars(&map));
            let inner_pats: Vec<_> = inner_pats.into_iter().zip(tys).collect();
            self.tc_clause_at(
                tc,
                inner,
                &inner_pats,
                ty.clone(),
                refined.as_ref(),
                &inner_env,
            )?;
        }
        Ok(())
    }

    /// Local declarations (`where`, `let` blocks): claims, then definitions.
    fn tc_local_block(&mut self, tc: &mut Tc, blk: &CstNode, env: &Env) -> Result<Env, String> {
        let mut env = env.clone();
        let tds: Vec<&CstNode> = if blk.kind == "TopDecl" {
            vec![blk]
        } else {
            blk.child_rules("TopDecl")
        };
        let t = tc.t.clone();
        let mut claims: BTreeMap<String, FnType> = BTreeMap::new();
        let mut claim_kinds: BTreeMap<String, Vec<(String, ImplicitKind)>> = BTreeMap::new();
        let mut zero_claims: BTreeSet<String> = BTreeSet::new();
        for td in &tds {
            if let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let te = tyd.child_rule("TypeExpr");
                let f = self.read_fn_type(te, &t);
                let kinds = implicits::read_implicit_kinds(te);
                let is_zero = super::erased::is_zero(lc);
                for nm in tyd.child_rules("Name") {
                    let name = clean_idr_name(nm);
                    if is_zero {
                        zero_claims.insert(name.clone());
                    }
                    claim_kinds.insert(name.clone(), kinds.clone());
                    claims.insert(name, f.clone());
                }
            }
        }
        let mut groups: Vec<(String, Vec<&CstNode>)> = Vec::new();
        for td in &tds {
            if let Some(def) = td.child_rule("Definition")
                && let Some(lhs) = extract_clause_lhs(def, &self.fixities)
            {
                let head = lhs.head;
                match groups.last_mut() {
                    Some((h, g)) if *h == head => g.push(def),
                    _ => groups.push((head, vec![def])),
                }
            }
        }
        let local_sig_info: BTreeMap<String, implicits::LocalSigInfo> = claims
            .iter()
            .map(|(n, f)| {
                let kinds = claim_kinds.get(n).cloned().unwrap_or_default();
                let is_zero = tc.zero_fn || zero_claims.contains(n);
                (n.clone(), (f.ty.clone(), kinds, is_zero))
            })
            .collect();
        let solved_imps = implicits::solve_local_implicits(
            &t,
            &self.file_modules,
            &self.cur_ns,
            &self.imports,
            &local_sig_info,
            &groups,
        );
        for (head, group) in &groups {
            if let Some((imps, needed)) = solved_imps.get(head) {
                let off = group[0].span.start.offset;
                tc.local_fn_implicits
                    .insert(off, (imps.clone(), needed.clone()));
                tc.local_imp_map
                    .insert(head.clone(), (off, imps.clone(), needed.clone()));
            }
        }
        // A definition without a claim has one type, which its clauses and its uses decide.
        let mut inferred: BTreeMap<String, Ty> = BTreeMap::new();
        for (head, group) in &groups {
            if !claims.contains_key(head)
                && let Some(lhs) = extract_clause_lhs(group[0], &self.fixities)
            {
                let explicit = lhs
                    .args
                    .iter()
                    .filter(|a| !matches!(a, super::ClauseArg::Brace(_)))
                    .count();
                let params = (0..explicit).map(|_| tc.fresh()).collect();
                let ty = Ty::arrows(params, tc.fresh());
                inferred.insert(head.clone(), ty);
            }
        }
        for (head, _) in &groups {
            let local = match claims.get(head) {
                Some(f) => Local::Poly(f.clone()),
                None => Local::Mono(inferred[head].clone()),
            };
            env.insert(head.clone(), local);
        }
        for (head, group) in &groups {
            let fn_ty = claims
                .get(head)
                .cloned()
                .unwrap_or_else(|| FnType::plain(inferred[head].clone()));
            tc.local_fns.push((key(group[0]), fn_ty.clone()));
            let prev_has_io = tc.has_io_vars.clone();
            let prev_zero = tc.zero_fn;
            tc.zero_fn = prev_zero || zero_claims.contains(head);
            tc.has_io_vars.extend(collect_has_io_vars(&t, &fn_ty));
            let ty = Some(fn_ty.ty);
            for c in group {
                self.tc_clause(tc, c, ty.clone(), None, &env)?;
            }
            tc.zero_fn = prev_zero;
            tc.has_io_vars = prev_has_io;
        }
        Ok(env)
    }

    // ----- patterns -----

    fn tc_pat_infix_pair(
        &mut self,
        tc: &mut Tc,
        op_node: &CstNode,
        op: &str,
        expected: &Ty,
    ) -> (Ty, Ty) {
        let norm_expected = normalize_ty(&tc.t, &tc.s.apply(expected));
        self.choose_ctor_named(tc, op_node, op, &norm_expected);
        if let Some((sym, _)) = self.resolve_pat_ctor(op_node, op).ok().flatten()
            && let Some(cty) = tc.t.ctor_types.get(&sym).cloned()
        {
            let cty = tc.instantiate(&cty).0;
            let (d1, c1) = tc.split_arrow(&cty);
            let (d2, res) = tc.split_arrow(&c1);
            if unify(&mut tc.s, &norm_expected, &res).is_err() {
                tc.gadt_refined = true;
            }
            return (
                normalize_ty(&tc.t, &tc.s.apply(&d1)),
                normalize_ty(&tc.t, &tc.s.apply(&d2)),
            );
        }
        match op {
            "::" => {
                let elem = tc.fresh();
                let (tail, whole) = tc.cons_types(&elem);
                if unify(&mut tc.s, expected, &whole).is_err() {
                    tc.gadt_refined = true;
                }
                tc.link_conses();
                (elem, tail)
            }
            "," | "#" | "**" => {
                let a = tc.fresh();
                let b = tc.fresh();
                let pair = Ty::apps(Ty::con("Pair"), vec![a.clone(), b.clone()]);
                if unify(&mut tc.s, expected, &pair).is_err() {
                    tc.gadt_refined = true;
                }
                (a, b)
            }
            _ => (Ty::Undetermined, Ty::Undetermined),
        }
    }

    fn tc_pat_op_tree(&mut self, tc: &mut Tc, tree: &OpTree<'_>, expected: &Ty, env: &mut Env) {
        match tree {
            OpTree::Atom(n) => self.tc_pat(tc, n, expected, env),
            OpTree::Prefix { operand, .. } => self.tc_pat_op_tree(tc, operand, expected, env),
            OpTree::BinOp {
                op,
                op_node,
                lhs,
                rhs,
            } => {
                let (d1, d2) = self.tc_pat_infix_pair(tc, op_node, op, expected);
                self.tc_pat_op_tree(tc, lhs, &d1, env);
                self.tc_pat_op_tree(tc, rhs, &d2, env);
            }
        }
    }

    fn tc_pat_record_ctor(
        &mut self,
        tc: &mut Tc,
        pat_off: usize,
        r: &super::tables::RecordInfo,
        args: &[&CstNode],
        expected: &Ty,
        env: &mut Env,
    ) {
        let map: BTreeMap<String, Ty> = r.params.iter().map(|p| (p.clone(), tc.fresh())).collect();
        let rty = r.ty().subst_vars(&map);
        if unify(&mut tc.s, expected, &rty).is_err() {
            tc.gadt_refined = true;
        }
        let Ok(CtorArgs { slots, erased, .. }) = map_record_ctor_args(r, args) else {
            for a in args {
                bind_all(a, env);
            }
            return;
        };
        let mut map = r.with_erased(map, || tc.fresh());
        for e in erased {
            self.tc_pat(tc, e, &Ty::Undetermined, env);
        }
        let mut links = Vec::new();
        let t = tc.t.clone();
        for (i, slot) in slots.into_iter().enumerate() {
            let fty = r.fields[i].1.subst_vars(&map);
            if let Some(RecArg::Expr(e)) = &slot {
                let value = self.shown_value(tc, e, env, &mut links);
                if value != Ty::Undetermined {
                    map.insert(r.fields[i].0.clone(), value);
                }
            }
            let is_auto = r.field_metas[i].auto;
            match slot {
                Some(RecArg::Expr(e)) => {
                    if is_auto
                        && let Some(c) = ty_to_constraint(&fty, &t)
                        && let Some(dn) = simple_name(e)
                    {
                        let dname = clean_idr_name(dn);
                        tc.push_pat_dict(c, Some(dname.clone()), dname);
                    }
                    self.tc_pat(tc, e, &fty, env);
                }
                Some(RecArg::Shorthand(sna)) => {
                    let fname = clean_idr_name(sna);
                    if is_auto && let Some(c) = ty_to_constraint(&fty, &t) {
                        tc.push_pat_dict(c, Some(fname.clone()), fname.clone());
                    }
                    tc.erased_locals.remove(&fname);
                    tc.local_ids.insert(fname.clone(), sna.span.start.offset);
                    tc.shown_ids.insert(fname.clone(), sna.span.start.offset);
                    env.insert(fname.clone(), Local::Dependent(fty, Some(fname.clone())));
                    map.insert(r.fields[i].0.clone(), Ty::var(&fname));
                }
                Some(RecArg::Dict(de)) => {
                    if is_auto
                        && let Some(c) = ty_to_constraint(&fty, &t)
                        && let Some(dn) = de
                            .find_first("Name")
                            .or_else(|| (de.kind == "Name").then_some(de))
                    {
                        let dname = clean_idr_name(dn);
                        tc.push_pat_dict(c, Some(dname.clone()), dname);
                    }
                    self.tc_pat(tc, de, &fty, env);
                }
                None => {
                    if is_auto && let Some(c) = ty_to_constraint(&fty, &t) {
                        tc.push_pat_dict(c, None, format!("__ad_{pat_off}_{i}"));
                    }
                }
            }
        }
        link(env, links, &tc.local_ids, &mut tc.shown_ids);
    }

    /// Bind the variables of a pattern, typed by `expected` where the pattern's
    /// constructors are known; otherwise `Undetermined`.
    /// Choose the module of `raw` at `nm` by the types of the arguments `vals` when several modules
    /// define it.
    fn choose_module(
        &mut self,
        tc: &mut Tc,
        nm: &CstNode,
        raw: &str,
        vals: &[&CstNode],
        env: &Env,
    ) {
        if vals.is_empty()
            || split_qualified(raw).is_some()
            || self
                .typed_modules
                .borrow()
                .contains_key(&nm.span.start.offset)
        {
            return;
        }
        let modules = self.modules_with(raw);
        if modules.len() < 2 {
            return;
        }
        let before = tc.clone();
        let args: Result<Vec<Ty>, String> =
            vals.iter().map(|v| self.tc_infer(tc, v, env)).collect();
        let Ok(args) = args else {
            *tc = before;
            return;
        };
        let known = tc.s.clone();
        let mut fitting = Vec::new();
        for m in modules {
            let f = match self.module_name(&m, raw) {
                Some(Resolved::Fn { sym, .. }) => tc.t.fn_types.get(&sym).cloned(),
                Some(Resolved::Ctor { sym, .. }) => tc.t.ctor_types.get(&sym).cloned(),
                _ => None,
            };
            let Some(f) = f else { continue };
            let mut ty = tc.instantiate(&f).0;
            let fits = args.iter().all(|a| {
                let (dom, cod) = tc.split_arrow(&ty);
                ty = cod;
                let dom = normalize_ty(&tc.t, &tc.s.apply(&dom));
                let a = normalize_ty(&tc.t, &tc.s.apply(a));
                unify(&mut tc.s, &dom, &a).is_ok()
            });
            tc.s = known.clone();
            if fits {
                fitting.push(m);
            }
        }
        *tc = before;
        if let [m] = &fitting[..] {
            self.typed_modules
                .borrow_mut()
                .insert(nm.span.start.offset, m.clone());
        }
    }

    /// Take the constructor `nm` of the type `expected` when another type has a constructor of the
    /// same name.
    fn choose_ctor(&mut self, tc: &Tc, nm: &CstNode, expected: &Ty) {
        let raw = clean_idr_name(nm);
        self.choose_ctor_named(tc, nm, &raw, expected);
    }

    fn choose_ctor_named(&mut self, tc: &Tc, nm: &CstNode, raw: &str, expected: &Ty) {
        let ty = normalize_ty(&tc.t, &tc.s.apply(expected));
        let (Ty::Con(name), None) = (ty.spine().0, split_qualified(raw)) else {
            return;
        };
        let chosen = match (name.as_str(), raw) {
            ("List", "::") => Some(("Cons".to_owned(), super::TAG_CONS)),
            ("List", "Nil") => Some(("Nil".to_owned(), super::TAG_NIL)),
            _ => tc.t.data_defs.get(name).and_then(|d| {
                let c = d.ctors.iter().find(|c| c.name == raw)?;
                Some((c.sym.clone(), c.tag))
            }),
        };
        let Some(chosen) = chosen else {
            return;
        };
        if !matches!(self.resolve_pat_ctor(nm, raw), Ok(Some((sym, _))) if sym == chosen.0) {
            self.typed_ctors
                .borrow_mut()
                .insert(nm.span.start.offset, chosen);
        }
    }

    fn tc_dpair_pat(
        &mut self,
        tc: &mut Tc,
        node: &CstNode,
        [a, b]: [&CstNode; 2],
        expected: &Ty,
        env: &mut Env,
    ) {
        let (first, second) = (tc.fresh(), tc.fresh());
        let mut links = Vec::new();
        let value = self.shown_value(tc, a, env, &mut links);
        if value != Ty::Undetermined {
            tc.gadt_refined = true;
        }
        let p = Pending::DPair {
            pos: pos(node),
            pair: expected.clone(),
            value,
            first: first.clone(),
            second: second.clone(),
            parts: None,
        };
        if self.settle_or_defer(tc, p).is_err() {
            tc.gadt_refined = true;
        }
        self.tc_pat(tc, a, &first, env);
        self.tc_pat(tc, b, &second, env);
        link(env, links, &tc.local_ids, &mut tc.shown_ids);
    }

    /// What the pattern `p` shows of the value it matches, for the types that mention the value.
    /// `links` gets the variables of `p` and those that stand for them in the types, which differ
    /// where `env` has another variable of the same name.
    fn shown_value(
        &mut self,
        tc: &mut Tc,
        p: &CstNode,
        env: &Env,
        links: &mut Vec<(String, String)>,
    ) -> Ty {
        let t = tc.t.clone();
        let value = self.pattern_index(p, &t);
        let mut vars = Vec::new();
        value.free_vars(&mut vars);
        let mut map = BTreeMap::new();
        for v in vars {
            if v.starts_with(|c: char| c.is_uppercase()) {
                continue;
            }
            let shown = if env.contains_key(&v) {
                format!("{v}%{}", p.span.start.offset)
            } else {
                v.clone()
            };
            map.insert(v.clone(), Ty::var(&shown));
            links.push((v, shown));
        }
        value.subst_vars(&map)
    }

    fn tc_pat(&mut self, tc: &mut Tc, node: &CstNode, expected: &Ty, env: &mut Env) {
        if self.values_after_bar
            && matches!(node.kind.as_str(), "OpExpr" | "OpExprBase" | "AppExpr")
            && self.is_forced(node)
        {
            return;
        }
        match node.kind.as_str() {
            "NestedDPair" => {
                if let Some(parts) = self.dpair_parts(node) {
                    self.tc_dpair_pat(tc, node, parts, expected, env);
                }
            }
            "SimpleExpr" => match node.child_rule("SimplerExpr") {
                Some(s) if node.child_rule("PostfixProj").is_none() => {
                    self.tc_pat(tc, s, expected, env);
                }
                _ => bind_all(node, env),
            },
            "OpExpr" => match node.child_rule("OpExprBase") {
                Some(b) => self.tc_pat(tc, b, expected, env),
                None => bind_all(node, env),
            },
            "Expr" | "TypeExpr" => match node
                .child_rule("OpExpr")
                .or_else(|| node.child_rule("Expr"))
            {
                Some(o) => self.tc_pat(tc, o, expected, env),
                None => bind_all(node, env),
            },
            "OpExprBase" => {
                if node.child_rule("OpTail").is_none() {
                    if let Some(ae) = node.child_rule("AppExpr") {
                        self.tc_pat(tc, ae, expected, env);
                    } else {
                        bind_all(node, env);
                    }
                } else if let Some(tree) = split_op_expr_base(node, &self.fixities) {
                    self.tc_pat_op_tree(tc, &tree, expected, env);
                } else {
                    bind_all(node, env);
                }
            }
            "AppExpr" => {
                if let Some(tree) =
                    negated(node).and_then(|n| split_prefix(node, n, &self.fixities))
                {
                    return self.tc_pat_op_tree(tc, &tree, expected, env);
                }
                if let Some(le) = node.child_rule("LazyExpr")
                    && super::lazy_word(le) == "Delay"
                    && let Some(p) = le.child_rule("SimpleExpr")
                {
                    let ty = tc.fresh();
                    if unify(&mut tc.s, expected, &lazy(ty.clone())).is_err() {
                        tc.gadt_refined = true;
                    }
                    return self.tc_pat(tc, p, &ty, env);
                }
                let Some(se) = node.child_rule("SimpleExpr") else {
                    return bind_all(node, env);
                };
                if let Some(parts) = self.dpair_parts(node)
                    && parts[0].kind == "ArgExpr"
                {
                    return self.tc_dpair_pat(tc, node, parts, expected, env);
                }
                let all_args = node.child_rules("ArgExpr");
                if all_args.is_empty() {
                    return self.tc_pat(tc, se, expected, env);
                }
                if let Some(nm) = simple_name(se) {
                    self.choose_ctor(tc, nm, expected);
                }
                if let Some(nm) = simple_name(se)
                    && let Ok(Some((sym, _))) = self.resolve_pat_ctor(nm, &clean_idr_name(nm))
                    && let Some(rname) = tc.t.record_ctors.get(&sym).cloned()
                    && let Some(r) = tc.t.records.get(&rname).cloned()
                {
                    return self.tc_pat_record_ctor(
                        tc,
                        node.span.start.offset,
                        &r,
                        &all_args,
                        expected,
                        env,
                    );
                }
                let mut brace_nodes: Vec<&CstNode> = Vec::new();
                let mut args: Vec<&CstNode> = Vec::new();
                for a in all_args {
                    if let Some(ba) = a.child_rule("BraceArgs") {
                        brace_nodes.push(ba);
                        tc.gadt_refined = true;
                    } else if let Some(se_arg) = a.child_rule("SimpleExpr") {
                        args.push(se_arg);
                    }
                }
                let mut brace_map: BTreeMap<String, (usize, Option<&CstNode>)> = BTreeMap::new();
                for ba in &brace_nodes {
                    for na in ba.child_rules("NamedArg") {
                        if let Some(sna) = na.child_rule("SimpleNamedArg") {
                            brace_map.insert(
                                sna.collect_text().trim().to_owned(),
                                (sna.span.start.offset, na.child_rule("TypeExpr")),
                            );
                        }
                    }
                }
                if args.is_empty() && brace_nodes.is_empty() {
                    return self.tc_pat(tc, se, expected, env);
                }
                let Some(cty) = self.pat_ctor_type(tc, se) else {
                    return bind_all(node, env);
                };
                // The type may come from a module that is not among the inputs, and then `se` may
                // be another constructor than the one that this file sees.
                let unseen = tc.is_unseen(expected)
                    && !simple_name(se).is_some_and(|nm| {
                        matches!(
                            clean_idr_name(nm).as_str(),
                            "Left" | "Right" | "Just" | "Nothing"
                        )
                    });
                let mut cur = if unseen { Ty::Undetermined } else { cty };
                let mut matched_braces = BTreeSet::new();
                let mut doms = Vec::new();
                let mut links = Vec::new();
                let mut bind_ctor_implicits =
                    |this: &mut Self,
                     tc: &mut Tc,
                     env: &mut Env,
                     links: &mut Vec<(String, String)>,
                     cur: &mut Ty| {
                        while let Ty::Pi {
                            implicit: true,
                            name,
                            quantity,
                            dom,
                            cod,
                        } = cur.clone()
                        {
                            let Some(n) = name else {
                                *cur = *cod;
                                continue;
                            };
                            let eligible =
                                implicits::is_eligible_implicit(Some(&n), quantity, &dom);
                            let refined = match brace_map.get(&n) {
                                Some(&(_off, Some(pat_te))) => {
                                    matched_braces.insert(n.clone());
                                    let out = if mentions(&cod, &n) {
                                        tc.gadt_refined = true;
                                        match this.shown_value(tc, pat_te, env, links) {
                                            Ty::Undetermined => *cod,
                                            value => cod
                                                .subst_vars(&BTreeMap::from([(n.clone(), value)])),
                                        }
                                    } else {
                                        *cod
                                    };
                                    this.tc_pat(tc, pat_te, &dom, env);
                                    if !eligible {
                                        for v in super::erased::variables(pat_te) {
                                            tc.erased_locals.insert(v);
                                        }
                                    }
                                    out
                                }
                                Some(&(off, None)) => {
                                    matched_braces.insert(n.clone());
                                    if eligible {
                                        tc.erased_locals.remove(&n);
                                        tc.local_ids.insert(n.clone(), off);
                                        tc.shown_ids.insert(n.clone(), off);
                                        env.insert(n.clone(), Local::Dependent(*dom, Some(n)));
                                    } else {
                                        env.insert(n.clone(), Local::Mono(*dom));
                                        tc.erased_locals.insert(n);
                                    }
                                    *cod
                                }
                                None => *cod,
                            };
                            *cur = refined;
                        }
                    };
                bind_ctor_implicits(self, tc, env, &mut links, &mut cur);
                for a in &args {
                    bind_ctor_implicits(self, tc, env, &mut links, &mut cur);
                    if let Ty::Pi {
                        name: Some(n),
                        dom,
                        cod,
                        ..
                    } = cur.clone()
                        && mentions(&cod, &n)
                    {
                        let value = self.shown_value(tc, a, env, &mut links);
                        doms.push(*dom);
                        cur = forget_applied(&cod.subst_vars(&BTreeMap::from([(n, value)])));
                        tc.gadt_refined = true;
                        continue;
                    }
                    let (d, c) = tc.split_arrow(&cur);
                    doms.push(d);
                    cur = c;
                }
                bind_ctor_implicits(self, tc, env, &mut links, &mut cur);
                for ba in brace_nodes {
                    let has_unmatched = ba.child_rules("NamedArg").into_iter().any(|na| {
                        na.child_rule("SimpleNamedArg")
                            .is_some_and(|s| !matched_braces.contains(s.collect_text().trim()))
                    });
                    if has_unmatched {
                        bind_all(ba, env);
                    }
                }
                let norm_expected = normalize_ty(&tc.t, &tc.s.apply(expected));
                if let Some(ref_ctx) = refine_gadt_branch(&mut tc.s, &norm_expected, &cur) {
                    if !ref_ctx.subst.is_empty() {
                        tc.gadt_refined = true;
                    }
                } else {
                    tc.gadt_refined = true;
                }
                for (a, d) in args.into_iter().zip(doms) {
                    self.tc_pat(tc, a, &d, env);
                }
                link(env, links, &tc.local_ids, &mut tc.shown_ids);
            }
            "SimplerExpr" => {
                if let Some(un) = node.child_rule("UserName")
                    && let Some(inner) = node.child_rule("SimpleExpr")
                {
                    let name = un.collect_text().trim().to_owned();
                    env.insert(name, Local::Mono(expected.clone()));
                    self.tc_pat(tc, inner, expected, env);
                    return;
                }
                if node.child_rule("StrLit").is_some() {
                    if unify(&mut tc.s, expected, &string()).is_err() {
                        tc.gadt_refined = true;
                    }
                    return;
                }
                if let Some(a) = node.child_rule("Atom") {
                    if let Some(c) = a.child_rule("Constant") {
                        let lt = constant_ty(tc, c);
                        if unify(&mut tc.s, expected, &lt).is_err() {
                            tc.gadt_refined = true;
                        }
                        return;
                    }
                    if let Some(nm) = a.child_rule("Name") {
                        let raw = clean_idr_name(nm);
                        self.choose_ctor(tc, nm, expected);
                        let resolved_ctor = self.resolve_pat_ctor(nm, &raw).ok().flatten();
                        if let Some((ref sym, _)) = resolved_ctor
                            && let Some(rname) = tc.t.record_ctors.get(sym).cloned()
                            && let Some(r) = tc.t.records.get(&rname).cloned()
                        {
                            return self.tc_pat_record_ctor(
                                tc,
                                node.span.start.offset,
                                &r,
                                &[],
                                expected,
                                env,
                            );
                        }
                        let is_ctor = split_qualified(&raw).is_some()
                            || raw.starts_with(|c: char| c.is_ascii_uppercase())
                            || resolved_ctor.is_some();
                        if is_ctor {
                            if tc.is_unseen(expected) {
                                return;
                            }
                            if let Some(cty) = self.pat_ctor_type(tc, node) {
                                let norm_expected = normalize_ty(&tc.t, &tc.s.apply(expected));
                                if let Some(ref_ctx) =
                                    refine_gadt_branch(&mut tc.s, &norm_expected, &cty)
                                {
                                    if !ref_ctx.subst.is_empty() {
                                        tc.gadt_refined = true;
                                    }
                                } else {
                                    tc.gadt_refined = true;
                                }
                            }
                        } else {
                            tc.local_ids.insert(raw.clone(), nm.span.start.offset);
                            tc.erased_locals.remove(&raw);
                            env.insert(raw, Local::Mono(expected.clone()));
                        }
                        return;
                    }
                    if let Some(u) = a.child_rule("Underscore")
                        && !hole::is_kind(expected)
                    {
                        let wild = format!("%wild_{}", u.span.start.offset);
                        tc.local_ids.insert(wild.clone(), u.span.start.offset);
                        tc.erased_locals.remove(&wild);
                        env.insert(wild.clone(), Local::Dependent(expected.clone(), Some(wild)));
                    }
                    return;
                }
                if let Some(be) = node.child_rule("BracketedExpr") {
                    // `(-1)`
                    if let Some(tree) =
                        negated(be).and_then(|n| split_prefix(be, n, &self.fixities))
                    {
                        return self.tc_pat_op_tree(tc, &tree, expected, env);
                    }
                    if be.has_token("**")
                        && let Some(parts) = self.dpair_parts(be)
                    {
                        return self.tc_dpair_pat(tc, be, parts, expected, env);
                    }
                    let mut items: Vec<&CstNode> = be.child_rules("TypeExpr");
                    if let Some(net) = be
                        .child_rule("Tuple")
                        .and_then(|t| t.child_rule("NonEmptyTuple"))
                        .or_else(|| be.child_rule("NonEmptyTuple"))
                    {
                        items.extend(net.child_rules("TypeExpr"));
                    }
                    if items.len() == 1 {
                        return self.tc_pat(tc, items[0], expected, env);
                    }
                    let tys: Vec<Ty> = items.iter().map(|_| tc.fresh()).collect();
                    let norm_expected = normalize_ty(&tc.t, &tc.s.apply(expected));
                    if unify(&mut tc.s, &norm_expected, &tuple_ty(tys.clone())).is_err() {
                        tc.gadt_refined = true;
                    }
                    for (i, t) in items.iter().zip(tys) {
                        self.tc_pat(tc, i, &t, env);
                    }
                    return;
                }
                if let Some(le) = node.child_rule("SnocListExpr") {
                    let elem = tc.fresh();
                    let lst = self.snoc_list(tc, le, elem.clone());
                    if unify(&mut tc.s, expected, &lst).is_err() {
                        tc.gadt_refined = true;
                    }
                    for e in le.child_rules("Expr") {
                        self.tc_pat(tc, e, &elem, env);
                    }
                    return;
                }
                if let Some(le) = node.child_rule("ListExpr") {
                    let norm_exp = normalize_ty(&tc.t, &tc.s.apply(expected));
                    if let Ty::Con(name) = &norm_exp
                        && name != "List"
                        && let Some(ctors) = self.nullary_list_ctors(tc, name)
                    {
                        tc.decided.push((
                            key(node),
                            Decision::ListOf {
                                nil: ctors.nil,
                                cons: ctors.cons,
                            },
                        ));
                        for e in le.child_rules("Expr") {
                            self.tc_pat(tc, e, &ctors.elem_ty, env);
                        }
                        return;
                    }
                    let elem = tc.fresh();
                    let lst = tc.listy(elem.clone());
                    tc.list_lits.push((key(node), lst.clone()));
                    if unify(&mut tc.s, expected, &lst).is_err() {
                        tc.gadt_refined = true;
                    }
                    for e in le.child_rules("Expr") {
                        self.tc_pat(tc, e, &elem, env);
                    }
                    return;
                }
                bind_all(node, env);
            }
            _ => bind_all(node, env),
        }
    }

    /// The type of a `[< ... ]` with elements of type `elem`: that of `:<`, as `at` sees it.
    fn snoc_list(&mut self, tc: &mut Tc, at: &CstNode, elem: Ty) -> Ty {
        let Some(f) = self
            .resolve_pat_ctor(at, ":<")
            .ok()
            .flatten()
            .and_then(|(sym, _)| tc.t.ctor_types.get(&sym).cloned())
        else {
            return Ty::Undetermined;
        };
        let (ty, _) = tc.instantiate(&f);
        let (list, rest) = tc.split_arrow(&ty);
        let (last, result) = tc.split_arrow(&rest);
        let _ = unify(&mut tc.s, &last, &elem);
        let _ = unify(&mut tc.s, &list, &result);
        result
    }

    /// The instantiated type of the constructor a pattern head names, if known.
    fn pat_ctor_type(&mut self, tc: &mut Tc, se: &CstNode) -> Option<Ty> {
        let nm = se.find_first("Name")?;
        let raw = clean_idr_name(nm);
        let r = self.resolve_pat_ctor(nm, &raw).ok()??;
        let f =
            tc.t.ctor_types
                .get(&r.0)
                .cloned()
                .or_else(|| builtin_ctor_type(&r.0))?;
        Some(self.inst_listy(tc, &r.0, &f))
    }

    /// The values of `_` and `%search`. One without a value is an error of the lowering, which
    /// knows whether anything reads it.
    fn decide_holes(&mut self, tc: &mut Tc, decisions: &mut Decisions) {
        let interfaces = tc.t.interfaces();
        tc.peel_vect_lengths();
        tc.link_lengths();
        tc.longer.clear();
        let appended = std::mem::take(&mut tc.appended);
        let lengths_mixed = appended.iter().any(|ty| vector(&tc.s, ty).is_some());
        for h in std::mem::take(&mut tc.holes) {
            let ty = normalize_ty(&tc.t, &tc.s.apply(&h.ty));
            let value = if h.erased || hole::is_kind(&ty) {
                Some(HoleValue::Empty)
            } else if hole::is_equality(&ty) {
                Some(HoleValue::Refl)
            } else if !h.search {
                // The operands of a `++` of vectors that was read before its operands got their
                // types share one length.
                let value = tc.s.apply(&h.value);
                (!lengths_mixed)
                    .then(|| {
                        hole::written_value(
                            &value,
                            tc.prim(&ty),
                            &h.env,
                            &h.erased_locals,
                            &h.local_ids,
                            &h.shown_ids,
                            &tc.t,
                        )
                    })
                    .flatten()
            } else if let Some(c) = ty_to_constraint(&ty, &tc.t) {
                self.tc_resolve(tc, &interfaces, &c, None, h.pos, "%search", &h.givens)
                    .ok()
                    .map(HoleValue::Dict)
            } else {
                auto_search(
                    tc,
                    &ty,
                    &h.env,
                    &h.erased_locals,
                    &h.local_ids,
                    &h.shown_ids,
                )
            };
            if let Some(value) = value {
                value.collect_wilds(&mut decisions.used_wilds);
                decisions.holes.insert(h.key, value);
            }
        }
        for c in std::mem::take(&mut tc.call_implicits) {
            if c.explicit_given
                || decisions
                    .default_exprs
                    .contains_key(&(c.call_key, c.imp_idx))
            {
                continue;
            }
            let ty = normalize_ty(&tc.t, &tc.s.apply(&c.dom));
            let value = tc.s.apply(&c.meta);
            let hv = hole::written_value(
                &value,
                tc.prim(&ty),
                &c.env,
                &c.erased_locals,
                &c.local_ids,
                &c.shown_ids,
                &tc.t,
            )
            .or_else(|| {
                (c.kind == ImplicitKind::Auto).then(|| {
                    auto_search(
                        tc,
                        &ty,
                        &c.env,
                        &c.erased_locals,
                        &c.local_ids,
                        &c.shown_ids,
                    )
                })?
            });
            if let Some(hv) = hv {
                hv.collect_wilds(&mut decisions.used_wilds);
                decisions.call_implicits.insert((c.call_key, c.imp_idx), hv);
            }
        }
    }

    /// The constructors of the list literals whose type is not `List`: those named `Nil` and `::`
    /// of the type, as in Idris 2.
    fn decide_list_lits(&mut self, tc: &mut Tc) {
        for (key, ty) in std::mem::take(&mut tc.list_lits) {
            let mut head = normalize_ty(&tc.t, &tc.s.apply(&ty));
            while let Ty::App(f, _) = head {
                head = *f;
            }
            let Ty::Con(name) = head else { continue };
            let Some(data) = tc.t.data_defs.get(&name).filter(|_| name != "List") else {
                continue;
            };
            let ctor = |n: &str, arity: usize| {
                data.ctors
                    .iter()
                    .find(|c| c.name == n && c.arg_tys.len() == arity)
                    .map(|c| (c.sym.clone(), c.tag))
            };
            let decision = match (ctor("Nil", 0), ctor("::", 2)) {
                (Some(nil), Some(cons)) => Decision::ListOf { nil, cons },
                _ => Decision::NoList(name),
            };
            tc.decided.push((key, decision));
        }
    }

    /// Constructors for a nullary user-defined type that declares `Nil` and `(::)` (so list
    /// literals like `[]` and `[x]` can be checked against it without a `f a` container meta).
    fn nullary_list_ctors(&self, tc: &mut Tc, name: &str) -> Option<NullaryListCtors> {
        let data = tc.t.data_defs.get(name)?;
        let nil = data
            .ctors
            .iter()
            .find(|c| c.name == "Nil" && c.arg_tys.is_empty())
            .map(|c| (c.sym.clone(), c.tag))?;
        let cons_ctor = data
            .ctors
            .iter()
            .find(|c| c.name == "::" && c.arg_tys.len() == 2)?;
        let cons = (cons_ctor.sym.clone(), cons_ctor.tag);
        let elem_ty = match tc.t.ctor_types.get(&cons.0).cloned() {
            Some(f) => {
                let (ty, _) = tc.instantiate(&f);
                tc.split_arrow(&ty).0
            }
            None => Ty::Undetermined,
        };
        Some(NullaryListCtors { nil, cons, elem_ty })
    }

    fn tc_nullary_list(
        &mut self,
        tc: &mut Tc,
        syntax: &CstNode,
        list: &CstNode,
        expected: &Ty,
        env: &Env,
    ) -> Result<bool, String> {
        let norm_exp = normalize_ty(&tc.t, &tc.s.apply(expected));
        let Ty::Con(name) = norm_exp else {
            return Ok(false);
        };
        if name == "List" {
            return Ok(false);
        }
        let Some(ctors) = self.nullary_list_ctors(tc, &name) else {
            return Ok(false);
        };
        for entry in list.child_rules("Expr") {
            let elem_ty = normalize_ty(&tc.t, &tc.s.apply(&ctors.elem_ty));
            self.tc_check(tc, entry, &elem_ty, env)?;
        }
        tc.decided.push((
            key(syntax),
            Decision::ListOf {
                nil: ctors.nil,
                cons: ctors.cons,
            },
        ));
        Ok(true)
    }

    /// Checks each cell against the index of the expected container at that position
    /// (root ADR 0116, root ADR 0457).
    fn tc_indexed_list(
        &mut self,
        tc: &mut Tc,
        syntax: &CstNode,
        list: &CstNode,
        expected: &Ty,
        env: &Env,
    ) -> Result<bool, String> {
        let expected = normalize_ty(&tc.t, &tc.s.apply(expected));
        let (Ty::Con(head), indices) = expected.spine() else {
            return Ok(false);
        };
        if !indices
            .iter()
            .any(|index| matches!(index.head_con(), Some("::" | "Nil")))
        {
            return Ok(false);
        }
        let Some((owner, _)) = head.rsplit_once('.') else {
            return Ok(false);
        };
        let Some(data) = tc.t.data_defs.get(head) else {
            return Ok(false);
        };
        let constructor = |name, arity| {
            let ctor = data
                .ctors
                .iter()
                .find(|ctor| ctor.name == name && ctor.arg_tys.len() == arity)?;
            let signature = tc.t.ctor_types.get(&ctor.sym)?;
            signature
                .constraints
                .is_empty()
                .then(|| ((ctor.sym.clone(), ctor.tag), signature.clone()))
        };
        let (Some((nil, nil_ty)), Some((cons, cons_ty))) =
            (constructor("Nil", 0), constructor("::", 2))
        else {
            return Ok(false);
        };
        let owner_mod = ModulePath::from_dotted(owner);
        for (name, (symbol, _)) in [("Nil", &nil), ("::", &cons)] {
            if !matches!(
                self.module_ctor(&owner_mod, name),
                Some((sym, _, _)) if sym == *symbol
            ) {
                return Ok(false);
            }
        }

        let mut tail = expected;
        for entry in list.child_rules("Expr") {
            let (signature, _) = tc.instantiate(&cons_ty);
            let (item, remaining_and_result) = tc.split_arrow(&signature);
            let (remaining, result) = tc.split_arrow(&remaining_and_result);
            tc.unify_at(entry, &tail, &result)?;
            let item = normalize_ty(&tc.t, &tc.s.apply(&item));
            self.tc_check(tc, entry, &item, env)?;
            tail = remaining;
        }
        let (signature, _) = tc.instantiate(&nil_ty);
        tc.unify_at(list, &tail, &signature)?;
        tc.decided
            .push((key(syntax), Decision::ListOf { nil, cons }));
        Ok(true)
    }

    /// Instantiate a constructor type; `Nil`/`Cons` get a defaulting container.
    fn inst_listy(&mut self, tc: &mut Tc, sym: &str, f: &FnType) -> Ty {
        match sym {
            "Nil" => {
                let e = tc.fresh();
                let nil = tc.listy(e);
                tc.list_lengths.push((nil.clone(), 0));
                nil
            }
            "Cons" => {
                let e = tc.fresh();
                let (tail, whole) = tc.cons_types(&e);
                Ty::arrows(vec![e, tail], whole)
            }
            _ => tc.instantiate(f).0,
        }
    }

    // ----- expressions -----

    fn tc_type_tuple(
        &mut self,
        tc: &mut Tc,
        node: &CstNode,
        expected: &Ty,
        env: &Env,
    ) -> Result<bool, String> {
        if tc.s.apply(expected) != Ty::con("Type") {
            return Ok(false);
        }
        let core_node = core(node);
        if core_node.child_rule("PostfixProj").is_some() {
            return Ok(false);
        }
        let Some(sre) = core_node.child_rule("SimplerExpr") else {
            return Ok(false);
        };
        let Some(be) = sre.child_rule("BracketedExpr") else {
            return Ok(false);
        };
        if be.child_rule("DPairType").is_some()
            || be.has_token("**")
            || be.child_rule("IOperator").is_some()
            || be.child_rule("Expr").is_some()
        {
            return Ok(false);
        }
        let mut items: Vec<&CstNode> = be.child_rules("TypeExpr");
        if let Some(net) = be
            .child_rule("Tuple")
            .and_then(|t| t.child_rule("NonEmptyTuple"))
            .or_else(|| be.child_rule("NonEmptyTuple"))
        {
            items.extend(net.child_rules("TypeExpr"));
        }
        if items.len() < 2 {
            return Ok(false);
        }
        for item in items {
            self.tc_check(tc, item, expected, env)?;
        }
        tc.exprs.push((extent(node), expected.clone()));
        Ok(true)
    }

    fn tc_check(
        &mut self,
        tc: &mut Tc,
        node: &CstNode,
        expected: &Ty,
        env: &Env,
    ) -> Result<(), String> {
        let exp_key = key(core(node));
        let prev_exp = tc.expected_fn_tys.insert(exp_key, expected.clone());
        let res = self.tc_check_inner(tc, node, expected, env);
        match prev_exp {
            Some(old) => {
                tc.expected_fn_tys.insert(exp_key, old);
            }
            None => {
                tc.expected_fn_tys.remove(&exp_key);
            }
        }
        res
    }

    fn tc_check_inner(
        &mut self,
        tc: &mut Tc,
        node: &CstNode,
        expected: &Ty,
        env: &Env,
    ) -> Result<(), String> {
        tc.want(node, expected);
        if self.tc_type_tuple(tc, node, expected, env)? {
            return Ok(());
        }
        if let Some(sre) = core(node).child_rule("SimplerExpr")
            && let Some(list) = sre.child_rule("ListExpr")
            && super::plain_list(sre).is_some()
            && (self.tc_indexed_list(tc, sre, list, expected, env)?
                || self.tc_nullary_list(tc, sre, list, expected, env)?)
        {
            tc.exprs.push((extent(node), expected.clone()));
            return Ok(());
        }
        let inner = core(node);
        if inner.kind == "OpExprBase"
            && let Some(tree) = split_op_expr_base(inner, &self.fixities)
            && matches!(&tree, OpTree::BinOp { op, .. } if op == "::")
        {
            if let Some(want) = tc.wanted(inner) {
                tc.want_elements(&tree, &want);
            }
            let actual = self.tc_op_tree_expected(tc, &tree, Some(expected), env)?;
            tc.exprs.push((extent(inner), actual.clone()));
            if !std::ptr::eq(inner, node) {
                tc.exprs.push((extent(node), actual.clone()));
            }
            return tc.check_ty_at(node, expected, &actual);
        }
        let actual = self.tc_infer(tc, node, env)?;
        tc.check_ty_at(node, expected, &actual)
    }

    fn tc_infer(&mut self, tc: &mut Tc, node: &CstNode, env: &Env) -> Result<Ty, String> {
        let ty = self.tc_infer_node(tc, node, env)?;
        tc.exprs.push((extent(node), ty.clone()));
        Ok(ty)
    }

    fn tc_infer_node(&mut self, tc: &mut Tc, node: &CstNode, env: &Env) -> Result<Ty, String> {
        match node.kind.as_str() {
            "TypeExpr" => {
                if let Some(e) = node.child_rule("Expr") {
                    if node.child_rule("BindSymbol").is_some() {
                        // A type in expression position (`the (List Int) ...` is handled by
                        // the caller); a function type is a value of `Type`.
                        return Ok(Ty::Undetermined);
                    }
                    return self.tc_infer(tc, e, env);
                }
                if let Some(b) = node.child_rule("Binder")
                    && let Some(lam) = b.child_rule("Lam")
                {
                    return self.tc_lam(tc, lam, env);
                }
                Ok(Ty::Undetermined)
            }
            "Expr" => {
                if let Some(l) = node.child_rule("Let") {
                    return self.tc_let(tc, l, env);
                }
                if let Some(r) = node.child_rule("Rewrite")
                    && let Some(body) = r.child_rule("TypeExpr")
                {
                    // The equality changes the type of the body in a way that is not checked.
                    self.tc_infer(tc, body, env)?;
                    return Ok(Ty::Undetermined);
                }
                if super::elab_evidence::is_run_elab_expr(node) {
                    return self.tc_run_elab_expr(tc, node, env);
                }
                match node.child_rule("OpExpr") {
                    Some(oe) => self.tc_infer(tc, oe, env),
                    None => Ok(Ty::Undetermined),
                }
            }
            "OpExpr" => match node.child_rule("OpExprBase") {
                Some(b) => self.tc_op_chain(tc, b, env),
                None => Ok(Ty::Undetermined),
            },
            "AppExpr" => self.tc_app_expr(tc, node, env),
            "ArgExpr" => match node.child_rule("SimpleExpr") {
                Some(se) => self.tc_infer(tc, se, env),
                None => Ok(Ty::Undetermined),
            },
            "SimpleExpr" => self.tc_simple_expr(tc, node, env),
            _ => Ok(Ty::Undetermined),
        }
    }

    fn tc_run_elab_expr(&mut self, tc: &mut Tc, node: &CstNode, env: &Env) -> Result<Ty, String> {
        let Some(ctx) = self.elab_evidence.clone() else {
            return Err(super::unsupported_expression(super::form(node)));
        };
        let (idx, entry) = ctx.verify_entry_for_node(node, &tc.local_ids, &tc.erased_locals)?;
        let expected_ty = normalize_ty(&tc.t, &entry.ty);
        // Check all declared global refs are visible before checking the term.
        for gsym in &entry.global_refs {
            let Some((m, name)) = split_qualified(gsym) else {
                return Err(format!(
                    "{}:{}: `%runElab` evidence global `{gsym}` must be qualified",
                    node.span.start.line, node.span.start.column
                ));
            };
            let mp = ModulePath::from_dotted(m);
            if self.module_fn(&mp, name).is_none() && self.module_ctor(&mp, name).is_none() {
                return Err(format!(
                    "{}:{}: `%runElab` evidence references unavailable global `{gsym}`",
                    node.span.start.line, node.span.start.column
                ));
            }
        }
        let mut inner_env = env.clone();
        let actual_ty = self.tc_elab_term(tc, node, &entry.term, &mut inner_env)?;
        tc.unify_at(node, &expected_ty, &actual_ty)?;
        tc.consumed_elab.insert(idx);
        tc.decided
            .push((key(node), Decision::ElabTerm(entry.term.clone())));
        Ok(expected_ty)
    }

    fn tc_elab_term(
        &mut self,
        tc: &mut Tc,
        at: &CstNode,
        term: &super::elab_evidence::ElabTerm,
        env: &mut Env,
    ) -> Result<Ty, String> {
        use super::elab_evidence::ElabTerm;
        let line = at.span.start.line;
        let col = at.span.start.column;
        match term {
            ElabTerm::Int(_) => Ok(Ty::con("Int")),
            ElabTerm::Nat(_) => Ok(Ty::con("Nat")),
            ElabTerm::Bool(_) => Ok(bool_ty()),
            ElabTerm::Str(_) => Ok(string()),
            ElabTerm::Unit => Ok(Ty::con("Unit")),
            ElabTerm::Local { name, .. } => match env.get(name) {
                Some(Local::Mono(t) | Local::Dependent(t, _)) => Ok(normalize_ty(&tc.t, t)),
                Some(Local::Poly(f)) => {
                    let f = f.clone();
                    let inst = tc.instantiate(&f).0;
                    Ok(normalize_ty(&tc.t, &inst))
                }
                None => Err(format!(
                    "{line}:{col}: `%runElab` evidence references unbound local `{name}`"
                )),
            },
            ElabTerm::Global(sym) => {
                let (m, name) = split_qualified(sym).ok_or_else(|| {
                    format!("{line}:{col}: `%runElab` evidence global `{sym}` must be qualified")
                })?;
                let mp = ModulePath::from_dotted(m);
                if let Some(Resolved::Fn { sym: fsym, .. }) = self.module_fn(&mp, name) {
                    if let Some(f) = tc.t.fn_types.get(&fsym).cloned() {
                        let inst = tc.instantiate(&f).0;
                        return Ok(normalize_ty(&tc.t, &inst));
                    }
                    return Ok(Ty::Undetermined);
                }
                if let Some((csym, _, 0)) = self.module_ctor(&mp, name)
                    && let Some(f) = tc.t.ctor_types.get(&csym).cloned()
                {
                    let inst = tc.instantiate(&f).0;
                    return Ok(normalize_ty(&tc.t, &inst));
                }
                Err(format!(
                    "{line}:{col}: `%runElab` evidence references unavailable global `{sym}`"
                ))
            }
            ElabTerm::Ctor { sym, args } => {
                let (m, name) = split_qualified(sym).ok_or_else(|| {
                    format!(
                        "{line}:{col}: `%runElab` evidence constructor `{sym}` must be qualified"
                    )
                })?;
                let mp = ModulePath::from_dotted(m);
                let (csym, _, arity) = self.module_ctor(&mp, name).ok_or_else(|| {
                    format!("{line}:{col}: `%runElab` evidence references unavailable constructor `{sym}`")
                })?;
                if args.len() != arity {
                    return Err(format!(
                        "{line}:{col}: `%runElab` constructor `{sym}` expects {arity} args, got {}",
                        args.len()
                    ));
                }
                let f = tc.t.ctor_types.get(&csym).cloned().ok_or_else(|| {
                    format!("{line}:{col}: missing type for `%runElab` constructor `{sym}`")
                })?;
                let mut cur = tc.instantiate(&f).0;
                for arg in args {
                    let (dom, cod) = tc.split_arrow(&cur);
                    let aty = self.tc_elab_term(tc, at, arg, env)?;
                    tc.unify_at(at, &dom, &aty)?;
                    cur = cod;
                }
                Ok(normalize_ty(&tc.t, &tc.s.apply(&cur)))
            }
            ElabTerm::App { func, args } => {
                let mut cur = self.tc_elab_term(tc, at, func, env)?;
                for arg in args {
                    let (dom, cod) = tc.split_arrow(&cur);
                    let aty = self.tc_elab_term(tc, at, arg, env)?;
                    tc.unify_at(at, &dom, &aty)?;
                    cur = cod;
                }
                Ok(normalize_ty(&tc.t, &tc.s.apply(&cur)))
            }
            ElabTerm::Let {
                name, value, body, ..
            } => {
                let vty = self.tc_elab_term(tc, at, value, env)?;
                let mut inner = env.clone();
                inner.insert(name.clone(), Local::Mono(vty));
                self.tc_elab_term(tc, at, body, &mut inner)
            }
            ElabTerm::Lam { param, body, .. } => {
                let pty = tc.fresh();
                let mut inner = env.clone();
                inner.insert(param.clone(), Local::Mono(pty.clone()));
                let rty = self.tc_elab_term(tc, at, body, &mut inner)?;
                Ok(Ty::arrow(pty, rty))
            }
            ElabTerm::List(items) => {
                let elem = tc.fresh();
                for item in items {
                    let it = self.tc_elab_term(tc, at, item, env)?;
                    tc.unify_at(at, &elem, &it)?;
                }
                Ok(Ty::app(Ty::con("List"), tc.s.apply(&elem)))
            }
        }
    }

    fn tc_let(&mut self, tc: &mut Tc, l: &CstNode, env: &Env) -> Result<Ty, String> {
        let mut env = env.clone();
        let prev_ids = tc.local_ids.clone();
        let prev_erased = tc.erased_locals.clone();
        let prev_local_imp = tc.local_imp_map.clone();
        let result = tc.wanted(l).unwrap_or_else(|| tc.fresh());
        if let Some(nb) = l.child_rule("NonEmptyBlock") {
            env = self.tc_let_blocks(tc, &nb.find_all("LetBlock"), &result, &env)?;
        }
        let Some(te) = l.child_rule("TypeExpr") else {
            tc.local_ids = prev_ids;
            tc.erased_locals = prev_erased;
            tc.local_imp_map = prev_local_imp;
            return Ok(Ty::Undetermined);
        };
        let r = self.tc_check(tc, te, &result, &env);
        tc.local_ids = prev_ids;
        tc.erased_locals = prev_erased;
        tc.local_imp_map = prev_local_imp;
        r?;
        Ok(result)
    }

    /// The names that the blocks bind. The alternatives of a binding give `result`, the type of
    /// the whole `let` or `do`.
    fn tc_let_blocks(
        &mut self,
        tc: &mut Tc,
        lbs: &[&CstNode],
        result: &Ty,
        env: &Env,
    ) -> Result<Env, String> {
        let mut env = env.clone();
        let t = tc.t.clone();
        let mut claims: BTreeMap<String, FnType> = BTreeMap::new();
        let mut claim_kinds: BTreeMap<String, Vec<(String, ImplicitKind)>> = BTreeMap::new();
        let mut zero_claims: BTreeSet<String> = BTreeSet::new();
        for lb in lbs {
            if let Some(td) = lb.child_rule("TopDecl")
                && let Some(lc) = td.child_rule("LocalClaim")
                && let Some(tyd) = lc.child_rule("TyDecls")
            {
                let te = tyd.child_rule("TypeExpr");
                let f = self.read_fn_type(te, &t);
                let kinds = implicits::read_implicit_kinds(te);
                let is_zero = super::erased::is_zero(lc);
                for nm in tyd.child_rules("Name") {
                    let name = clean_idr_name(nm);
                    if is_zero {
                        zero_claims.insert(name.clone());
                    }
                    claim_kinds.insert(name.clone(), kinds.clone());
                    claims.insert(name, f.clone());
                }
            }
        }
        for lb in lbs {
            if let Some(binder) = lb.child_rule("LetBinder") {
                let Some(lhs) = binder.child_rule("Expr") else {
                    continue;
                };
                let tes = binder.child_rules("TypeExpr");
                let Some(rhs) = tes.last() else {
                    continue;
                };
                if let Some((head, _)) = super::extract_let_fn_head(lhs) {
                    // `let f x = e`: a local function, typed by its claim or by its uses.
                    let app = lhs
                        .child_rule("OpExpr")
                        .and_then(|o| o.child_rule("OpExprBase"))
                        .and_then(|o| o.child_rule("AppExpr"));
                    let (local, mut cur, fn_ty) = if let Some(f) = claims.get(&head) {
                        let kinds = claim_kinds.get(&head).cloned().unwrap_or_default();
                        let imps = implicits::extract_fn_implicits(&f.ty, &kinds);
                        let is_zero = tc.zero_fn
                            || super::erased::is_zero(binder)
                            || zero_claims.contains(&head);
                        let need = if is_zero {
                            vec![false; imps.len()]
                        } else {
                            let mut n = vec![false; imps.len()];
                            let mut rhs_names = BTreeSet::new();
                            for nm in rhs.find_all("Name") {
                                rhs_names.insert(clean_idr_name(nm));
                            }
                            for (i, imp) in imps.iter().enumerate() {
                                if rhs_names.contains(&imp.name) {
                                    n[i] = true;
                                }
                            }
                            n
                        };
                        if !imps.is_empty() {
                            let off = binder.span.start.offset;
                            tc.local_fn_implicits
                                .insert(off, (imps.clone(), need.clone()));
                            tc.local_imp_map.insert(head.clone(), (off, imps, need));
                        }
                        (Local::Poly(f.clone()), f.ty.clone(), f.clone())
                    } else {
                        let args = app.map_or(0, |ae| {
                            ae.child_rules("ArgExpr")
                                .iter()
                                .filter(|a| a.child_rule("SimpleExpr").is_some())
                                .count()
                        });
                        let params = (0..args).map(|_| tc.fresh()).collect();
                        let ty = Ty::arrows(params, tc.fresh());
                        (Local::Mono(ty.clone()), ty.clone(), FnType::plain(ty))
                    };
                    let prev_has_io = tc.has_io_vars.clone();
                    let prev_zero = tc.zero_fn;
                    tc.zero_fn =
                        prev_zero || super::erased::is_zero(binder) || zero_claims.contains(&head);
                    tc.has_io_vars.extend(collect_has_io_vars(&t, &fn_ty));
                    tc.local_fns.push((key(binder), fn_ty));
                    let mut inner = env.clone();
                    inner.insert(head.clone(), local.clone());
                    if let Some(ae) = app {
                        for a in ae.child_rules("ArgExpr") {
                            let (d, c) = match cur.clone() {
                                Ty::Pi {
                                    implicit: false,
                                    dom,
                                    cod,
                                    name: None,
                                    ..
                                } => (*dom, *cod),
                                _ => (Ty::Undetermined, Ty::Undetermined),
                            };
                            if let Some(se) = a.child_rule("SimpleExpr") {
                                self.tc_pat(tc, se, &d, &mut inner);
                            }
                            cur = c;
                        }
                    }
                    self.tc_check(tc, rhs, &cur, &inner)?;
                    tc.zero_fn = prev_zero;
                    tc.has_io_vars = prev_has_io;
                    env.insert(head, local);
                    continue;
                }
                let ann = (tes.len() > 1)
                    .then(|| self.read_ty(tes[0], &t))
                    .or_else(|| {
                        clause_variable(lhs)
                            .and_then(|n| claims.get(&n))
                            .map(|f| f.ty.clone())
                    });
                let was_erased = super::erased::is_zero(binder);
                let prev_zero = tc.zero_fn;
                tc.zero_fn = prev_zero || was_erased;
                let rty = match &ann {
                    Some(ann) if self.tc_type_tuple(tc, rhs, ann, &env)? => ann.clone(),
                    _ => {
                        if let Some(ann) = &ann {
                            tc.want(rhs, ann);
                        }
                        let mut rty = self.tc_infer(tc, rhs, &env)?;
                        if let Some(ann) = ann {
                            tc.supply(rhs, &ann, &rty)?;
                            rty = tc.wanted(core(rhs)).unwrap_or(rty);
                        }
                        rty
                    }
                };
                self.tc_case_alts(tc, &super::alternatives(binder), (&rty, None), result, &env)?;
                tc.zero_fn = prev_zero;
                let prev_ids = tc.local_ids.clone();
                self.tc_pat(tc, lhs, &rty, &mut env);
                if was_erased {
                    for k in tc.local_ids.keys() {
                        if prev_ids.get(k) != tc.local_ids.get(k) {
                            tc.erased_locals.insert(k.clone());
                        }
                    }
                }
            } else if lb.child_rule("TopDecl").is_some() {
                env = self.tc_local_block(tc, lb, &env)?;
            }
        }
        Ok(env)
    }

    fn tc_lam(&mut self, tc: &mut Tc, lam: &CstNode, env: &Env) -> Result<Ty, String> {
        if let Some(nb) = lam.child_rule("NonEmptyBlock") {
            let (arg, res) = match tc.wanted_value(lam) {
                Some(Ty::Pi { dom, cod, .. }) => (*dom, *cod),
                _ => (tc.fresh(), tc.fresh()),
            };
            self.tc_case_alts(tc, &nb.find_all("CaseAlt"), (&arg, None), &res, env)?;
            return Ok(Ty::arrow(arg, res));
        }
        let (Some(bl), Some(te)) = (lam.child_rule("BindList"), lam.child_rule("TypeExpr")) else {
            return Ok(Ty::Undetermined);
        };
        let mut env = env.clone();
        let prev_ids = tc.local_ids.clone();
        let prev_erased = tc.erased_locals.clone();
        let mut params = Vec::new();
        let mut want = tc.wanted_value(lam);
        for bi in bl.child_rules("BindItem") {
            let mut p = tc.fresh();
            want = match want {
                Some(Ty::Pi { dom, cod, .. }) => {
                    p = *dom;
                    Some(*cod)
                }
                _ => None,
            };
            if let Some(se) = bi.child_rule("SimpleExpr") {
                self.tc_pat(tc, se, &p, &mut env);
                if let Some(annotation) = bi.child_rule("OpExpr") {
                    let t = tc.t.clone();
                    let ann = self.read_ty(annotation, &t);
                    tc.unify_at(se, &ann, &p)?;
                }
            }
            params.push(p);
        }
        let body = match want {
            Some(want) => {
                self.tc_check(tc, te, &want, &env)?;
                want
            }
            None => self.tc_infer(tc, te, &env)?,
        };
        tc.local_ids = prev_ids;
        tc.erased_locals = prev_erased;
        Ok(Ty::arrows(params, body))
    }

    fn tc_case_alts(
        &mut self,
        tc: &mut Tc,
        alts: &[&CstNode],
        scrut: (&Ty, Option<&CstNode>),
        result: &Ty,
        env: &Env,
    ) -> Result<(), String> {
        let (scrut, scrut_node) = scrut;
        // An alternative of `case x of` gives a parameter `x` its pattern as the value.
        let parameter = scrut_node
            .and_then(clause_variable)
            .filter(|x| matches!(env.get(x), Some(Local::Dependent(..))));
        for alt in alts {
            let prev_gadt = tc.gadt_refined;
            let prev_g = tc.givens.len();
            let prev_gv = tc.given_vars.len();
            let mut env2 = env.clone();
            if let Some(p) = alt.child_rule("OpExpr") {
                if let Some(x) = &parameter {
                    let t = tc.t.clone();
                    let value = self.pattern_value(p, &t);
                    refine(&t, &mut env2, x, &value);
                }
                self.tc_pat(tc, p, scrut, &mut env2);
            }
            if tc.given_vars.len() > prev_gv {
                self.local_dicts
                    .insert(alt.span.start.offset, tc.given_vars[prev_gv..].to_vec());
            }
            let res = if let Some(te) = alt
                .child_rule("CaseRHS")
                .and_then(|r| r.child_rule("TypeExpr"))
            {
                self.tc_check(tc, te, result, &env2)
            } else {
                Ok(())
            };
            tc.truncate_pat_dicts(prev_g, prev_gv);
            tc.gadt_refined = prev_gadt;
            res?;
        }
        Ok(())
    }

    /// An operator chain, folded with the lowering's precedences.
    fn tc_op_chain(&mut self, tc: &mut Tc, oeb: &CstNode, env: &Env) -> Result<Ty, String> {
        let Some(tree) = split_op_expr_base(oeb, &self.fixities) else {
            return Ok(Ty::Undetermined);
        };
        if let Some(want) = tc.wanted(oeb) {
            tc.want_elements(&tree, &want);
        }
        self.tc_op_tree(tc, &tree, env)
    }

    fn tc_op_tree(&mut self, tc: &mut Tc, tree: &OpTree<'_>, env: &Env) -> Result<Ty, String> {
        self.tc_op_tree_expected(tc, tree, None, env)
    }

    fn tc_op_tree_expected(
        &mut self,
        tc: &mut Tc,
        tree: &OpTree<'_>,
        expected: Option<&Ty>,
        env: &Env,
    ) -> Result<Ty, String> {
        match tree {
            OpTree::Atom(n) => match expected {
                Some(exp) => {
                    self.tc_check(tc, n, exp, env)?;
                    Ok(exp.clone())
                }
                None => self.tc_infer(tc, n, env),
            },
            OpTree::Prefix { op, .. } if op.collect_text().trim() != "-" => Ok(Ty::Undetermined),
            OpTree::Prefix { op, operand, .. } => self.tc_negation(tc, op, operand, env),
            OpTree::BinOp {
                op,
                op_node,
                lhs,
                rhs,
            } => {
                let mut lt = self.tc_op_tree(tc, lhs, env)?;
                let rhs_expected = if op == "::" {
                    expected.filter(|exp| {
                        let norm = normalize_ty(&tc.t, &tc.s.apply(exp));
                        let (head, args) = norm.spine();
                        matches!(head, Ty::Con(c) if c == "List" || args.is_empty())
                    })
                } else {
                    None
                };
                let mut rt = self.tc_op_tree_expected(tc, rhs, rhs_expected, env)?;
                let at = [operand_place(lhs), operand_place(rhs)];
                if op == "::" {
                    lt = tc.element(op_node, lhs, lt)?;
                } else if self.is_strict_op(tc, op_node, op) {
                    lt = tc.forced_at(at[0], lt);
                    rt = tc.forced_at(at[1], rt);
                }
                let res = self.op_ty(
                    tc,
                    op_node,
                    op,
                    [(&lt, Some(at[0])), (&rt, Some(at[1]))],
                    expected,
                    env,
                )?;
                tc.operands.push((key(op_node), lt, res.clone()));
                Ok(res)
            }
        }
    }

    fn tc_app_expr(&mut self, tc: &mut Tc, ae: &CstNode, env: &Env) -> Result<Ty, String> {
        if let Some(le) = ae.child_rule("LazyExpr") {
            return self.tc_lazy_expr(tc, ae, le, env);
        }
        if let Some(c) = ae.child_rule("Case") {
            let scrut = match c.child_rule("Expr") {
                Some(e) => {
                    let t = self.tc_infer(tc, e, env)?;
                    tc.skip_implicits(t)
                }
                None => Ty::Undetermined,
            };
            let res = tc.wanted(c).unwrap_or_else(|| tc.fresh());
            if let Some(b) = c.child_rule("Block") {
                self.tc_case_alts(
                    tc,
                    &b.find_all("CaseAlt"),
                    (&scrut, c.child_rule("Expr")),
                    &res,
                    env,
                )?;
            }
            return Ok(res);
        }
        if let Some(db) = ae.child_rule("DoBlock") {
            return self.tc_do(tc, db, env);
        }
        if let Some(lam) = ae.child_rule("Lam") {
            return self.tc_lam(tc, lam, env);
        }
        if let Some(ife) = ae.child_rule("If") {
            if let Some(c) = ife.child_rule("Expr") {
                self.tc_check(tc, c, &bool_ty(), env)?;
            }
            let res = tc.wanted(ife).unwrap_or_else(|| tc.fresh());
            for te in ife.child_rules("TypeExpr") {
                self.tc_check(tc, te, &res, env)?;
            }
            return Ok(res);
        }
        if let Some(tree) = negated(ae).and_then(|n| split_prefix(ae, n, &self.fixities)) {
            return self.tc_op_tree(tc, &tree, env);
        }
        let Some(se) = ae.child_rule("SimpleExpr") else {
            return Ok(Ty::Undetermined);
        };
        let args: Vec<&CstNode> = ae.child_rules("ArgExpr");
        if args.is_empty() {
            return self.tc_simple_expr(tc, se, env);
        }
        // `{ f := v } r`: a record update applied to its record.
        if let Some(rec) = se
            .child_rule("SimplerExpr")
            .and_then(|s| s.child_rule("Record"))
            .filter(|_| se.child_rule("PostfixProj").is_none())
        {
            let mut vals: Vec<&CstNode> = Vec::new();
            for a in &args {
                if a.child_rule("SimpleExpr").is_some() {
                    vals.push(a);
                }
            }
            let Some((first, rest)) = vals.split_first() else {
                return Ok(Ty::Undetermined);
            };
            let rty = self.tc_infer(tc, first, env)?;
            let rty = tc.forced(first, rty);
            let res = self.tc_update(tc, rec, rty, env)?;
            return self.tc_apply_rest(tc, res, rest, env);
        }
        let named: Vec<Option<String>> = args
            .iter()
            .filter_map(|a| a.child_rule("BraceArgs"))
            .filter(|b| b.collect_text().trim_start().starts_with("@{"))
            .map(|b| {
                Some(
                    b.collect_text()
                        .trim()
                        .trim_start_matches("@{")
                        .trim_end_matches('}')
                        .trim()
                        .to_owned(),
                )
                .filter(|name| name != "%search")
            })
            .collect();
        let vals: Vec<&CstNode> = args
            .iter()
            .copied()
            .filter(|a| a.child_rule("SimpleExpr").is_some())
            .collect();
        let after_bars = with::bars(ae);
        let mut with_fn: Option<FnType> = None;
        if !after_bars.is_empty() {
            let head = simple_name(se).map(clean_idr_name).unwrap_or_default();
            let Some(Local::Poly(f)) = env.get(&with::with_key(&head, after_bars.len())).cloned()
            else {
                return Err(with::no_enclosing_with(ae, &head));
            };
            with_fn = Some(f);
        }
        if let Some(parts) = self.dpair_parts(ae)
            && parts[0].kind == "ArgExpr"
        {
            return self.tc_dpair(tc, ae, parts, env);
        }
        if let Some(nm) = simple_name(se) {
            let raw = clean_idr_name(nm);
            if !env.contains_key(&raw) {
                self.choose_module(tc, nm, &raw, &vals, env);
                // `cast {to = T} x`, where `from` may be given too.
                if raw == "cast"
                    && !vals.is_empty()
                    && matches!(
                        self.resolve(nm, &raw, &BTreeMap::new()),
                        Ok(Resolved::Builtin(_))
                    )
                {
                    let (from, to) = (tc.fresh(), tc.fresh());
                    let t = tc.t.clone();
                    for given in args.iter().flat_map(|a| a.find_all("NamedArg")) {
                        let (Some(n), Some(te)) = (
                            given.child_rule("SimpleNamedArg"),
                            given.child_rule("TypeExpr"),
                        ) else {
                            continue;
                        };
                        let param = match n.collect_text().trim() {
                            "from" => &from,
                            "to" => &to,
                            _ => continue,
                        };
                        let ty = self.read_ty(te, &t);
                        tc.unify_at(te, param, &ty)?;
                    }
                    self.tc_check(tc, vals[0], &from, env)?;
                    tc.operands.push((key(nm), from, to.clone()));
                    return self.tc_apply_rest(tc, to, &vals[1..], env);
                }
                if matches!(raw.as_str(), "fst" | "snd")
                    && !vals.is_empty()
                    && matches!(
                        self.resolve(nm, &raw, &BTreeMap::new()),
                        Ok(Resolved::Builtin(_))
                    )
                {
                    let arg = self.tc_infer(tc, vals[0], env)?;
                    let arg = tc.forced(vals[0], arg);
                    let part = self.tc_part(tc, nm, &raw, arg)?;
                    return self.tc_apply_rest(tc, part, &vals[1..], env);
                }
                // The keys are compared as integers.
                if raw == "insert"
                    && vals.len() == 3
                    && matches!(
                        self.resolve(nm, &raw, &BTreeMap::new()),
                        Ok(Resolved::Builtin(_))
                    )
                {
                    let k = self.tc_infer(tc, vals[0], env)?;
                    self.tc_infer(tc, vals[1], env)?;
                    let map = self.tc_infer(tc, vals[2], env)?;
                    tc.operands.push((key(nm), k, map.clone()));
                    return Ok(map);
                }
                if raw == "the"
                    && vals.len() >= 2
                    && matches!(
                        self.resolve(nm, &raw, &BTreeMap::new()),
                        Ok(Resolved::Builtin(_))
                    )
                {
                    let t = tc.t.clone();
                    let ty = self.read_ty(vals[0], &t);
                    self.tc_check(tc, vals[1], &ty, env)?;
                    return self.tc_apply_rest(tc, ty, &vals[2..], env);
                }
                if let Ok(Resolved::Ctor { sym, .. }) = self.resolve(nm, &raw, &BTreeMap::new())
                    && let Some(rname) = tc.t.record_ctors.get(&sym).cloned()
                    && let Some(r) = tc.t.records.get(&rname).cloned()
                {
                    let CtorArgs {
                        slots,
                        extra,
                        missing,
                        ..
                    } = map_record_ctor_args(&r, &args)?;
                    let map: BTreeMap<String, Ty> =
                        r.params.iter().map(|p| (p.clone(), tc.fresh())).collect();
                    let rty = r.ty().subst_vars(&map);
                    tc.meet_wanted(ae, &rty, 0);
                    let mut constraints = Vec::new();
                    let mut named_dicts = Vec::new();
                    let mut map = r.with_erased(map, || tc.fresh());
                    let mut missing_explicit = Vec::new();
                    let mut missing = missing.into_iter().peekable();
                    let t = tc.t.clone();
                    for (i, slot) in slots.into_iter().enumerate() {
                        while missing.next_if(|&before| before <= i).is_some() {
                            missing_explicit.push(Ty::Undetermined);
                        }
                        let fty = r.fields[i].1.subst_vars(&map);
                        match slot {
                            Some(RecArg::Expr(e)) => {
                                let mut value = Ty::Undetermined;
                                if let Some(atom) = hole::hole_atom(e) {
                                    value = tc.fresh();
                                    tc.push_hole(atom, fty, value.clone(), false, env);
                                } else {
                                    self.tc_check(tc, e, &fty, env)?;
                                    let ev = self.expr_type_value(e, &t, env);
                                    if !ev.has_undetermined() {
                                        value = ev;
                                    }
                                }
                                map.insert(r.fields[i].0.clone(), value);
                            }
                            Some(RecArg::Shorthand(sna)) => {
                                let fname = clean_idr_name(sna);
                                if let Some(l) = env.get(&fname) {
                                    let actual = match l.clone() {
                                        Local::Mono(mt) => mt,
                                        Local::Dependent(dt, shown) => {
                                            if let Some(s) = shown {
                                                map.insert(r.fields[i].0.clone(), Ty::var(&s));
                                            }
                                            settled(&tc.t, &dt)
                                        }
                                        Local::Poly(pf) => tc.instantiate(&pf).0,
                                    };
                                    tc.check_ty_at(sna, &fty, &actual)?;
                                }
                            }
                            Some(RecArg::Dict(de)) => {
                                if r.field_metas[i].auto
                                    && let Some(c) = ty_to_constraint(&fty, &t)
                                {
                                    let dn = simple_name(de)
                                        .or_else(|| (de.kind == "Name").then_some(de))
                                        .map(clean_idr_name)
                                        .or_else(|| {
                                            let txt = de.collect_text();
                                            let tr = txt.trim();
                                            (!tr.is_empty() && !tr.contains(' '))
                                                .then(|| tr.to_owned())
                                        });
                                    let is_local_var =
                                        dn.as_ref().is_some_and(|n| env.contains_key(n));
                                    if is_local_var {
                                        self.tc_check(tc, de, &fty, env)?;
                                    } else {
                                        constraints.push(c);
                                        named_dicts.push(dn);
                                    }
                                } else {
                                    self.tc_check(tc, de, &fty, env)?;
                                }
                            }
                            None => {
                                if r.field_metas[i].auto {
                                    if let Some(c) = ty_to_constraint(&fty, &t) {
                                        constraints.push(c);
                                        named_dicts.push(None);
                                    } else {
                                        let meta = tc.fresh();
                                        map.insert(r.fields[i].0.clone(), meta.clone());
                                        if !tc.zero_fn
                                            && !hole::is_kind(&fty)
                                            && !hole::is_equality(&fty)
                                        {
                                            tc.call_implicits.push(CallImplicitCheck {
                                                call_key: key(nm),
                                                imp_idx: i,
                                                dom: fty,
                                                meta,
                                                kind: ImplicitKind::Auto,
                                                explicit_given: false,
                                                needed: true,
                                                env: env.clone(),
                                                erased_locals: tc.erased_locals.clone(),
                                                local_ids: tc.local_ids.clone(),
                                                shown_ids: tc.shown_ids.clone(),
                                                left_params: Vec::new(),
                                            });
                                        }
                                    }
                                } else if r.field_metas[i].implicit {
                                    let meta = tc.fresh();
                                    map.insert(r.fields[i].0.clone(), meta.clone());
                                    if !tc.zero_fn
                                        && !hole::is_kind(&fty)
                                        && !hole::is_equality(&fty)
                                    {
                                        tc.call_implicits.push(CallImplicitCheck {
                                            call_key: key(nm),
                                            imp_idx: i,
                                            dom: fty,
                                            meta,
                                            kind: ImplicitKind::Plain,
                                            explicit_given: false,
                                            needed: true,
                                            env: env.clone(),
                                            erased_locals: tc.erased_locals.clone(),
                                            local_ids: tc.local_ids.clone(),
                                            shown_ids: tc.shown_ids.clone(),
                                            left_params: Vec::new(),
                                        });
                                    }
                                } else {
                                    missing_explicit.push(fty);
                                }
                            }
                        }
                    }
                    if !constraints.is_empty() {
                        tc.pending.push(Pending::Call {
                            key: key(nm),
                            pos: pos(nm),
                            name: raw,
                            constraints,
                            named: named_dicts,
                            extra_givens: tc.extra_givens(),
                        });
                    }
                    missing_explicit.extend(missing.map(|_| Ty::Undetermined));
                    let ret = Ty::arrows(missing_explicit, rty);
                    return self.tc_apply_rest(tc, ret, &extra, env);
                }
                if let Some(rec_field) = self.field_head(tc, nm, &raw) {
                    let (rec, field) = rec_field;
                    let Some((first, rest)) = vals.split_first() else {
                        return Ok(Ty::Undetermined);
                    };
                    let aty = self.tc_infer(tc, first, env)?;
                    let aty = tc.forced(first, aty);
                    let fty = match rec {
                        Some(r) => {
                            tc.decided
                                .push((key(nm), Decision::Field { record: r.clone() }));
                            self.instantiate_field(tc, &r, &field, &aty)
                        }
                        None => self.tc_field(tc, nm, &field, aty),
                    };
                    return self.tc_apply_rest(tc, fty, rest, env);
                }
            }
            let mut hty = self.tc_name_with_args(tc, nm, &raw, env, named, &vals, &args)?;
            if let Some(Pending::Method {
                key: pending_key,
                iface,
                args: margs,
                ..
            }) = tc.pending.last()
                && *pending_key == key(nm)
                && let Some(info) = tc.t.ifaces.get(iface).cloned()
            {
                let margs = margs.clone();
                let t = tc.t.clone();
                for given in args
                    .iter()
                    .filter_map(|a| a.child_rule("BraceArgs"))
                    .filter(|b| !b.collect_text().trim_start().starts_with("@{"))
                    .flat_map(|b| b.find_all("NamedArg"))
                {
                    let (Some(n), Some(te)) = (
                        given.child_rule("SimpleNamedArg"),
                        given.child_rule("TypeExpr"),
                    ) else {
                        continue;
                    };
                    let pname = n.collect_text();
                    let pname = pname.trim();
                    if let Some(i) = info.iface.params.iter().position(|p| p == pname)
                        && let Some(marg) = margs.get(i)
                    {
                        let ty = self.read_ty(te, &t);
                        tc.unify_at(te, marg, &ty)?;
                    }
                }
            }
            hty = tc.forced(se, hty);
            tc.meet_wanted(ae, &hty, vals.len());
            let out = self.tc_apply_rest(tc, hty, &vals, env)?;
            if let Some(f) = with_fn {
                let mut values = tc.instantiate(&f).0;
                let total_pis = std::iter::successors(Some(&values), |ty| match ty {
                    Ty::Pi { cod, .. } => Some(cod),
                    _ => None,
                })
                .count()
                .saturating_sub(1);
                let explicit_count = total_pis.saturating_sub(after_bars.len());
                for val in vals.iter().take(explicit_count) {
                    if let Ty::Pi {
                        name: Some(n),
                        dom,
                        cod,
                        ..
                    } = tc.skip_implicits(values.clone())
                    {
                        let arg_val = if let Some(atom) = hole::hole_atom(val)
                            && let Some(h) = tc.holes.iter().rfind(|h| h.key == key(atom))
                        {
                            h.value.clone()
                        } else if let Some(v) = clause_variable(val)
                            && let Some(Local::Dependent(_, Some(shown))) = env.get(&v)
                        {
                            let _ = dom;
                            Ty::var(shown)
                        } else {
                            Ty::Undetermined
                        };
                        values = if matches!(arg_val, Ty::Undetermined) {
                            forget_applied(
                                &cod.subst_vars(&BTreeMap::from([(n, Ty::Undetermined)])),
                            )
                        } else {
                            cod.subst_vars(&BTreeMap::from([(n, arg_val)]))
                        };
                    } else {
                        let (_, cod) = tc.split_arrow(&values);
                        values = cod;
                    }
                }
                for v in after_bars {
                    let (dom, cod) = tc.split_arrow(&values);
                    self.tc_check(tc, v, &dom, env)?;
                    values = cod;
                }
            }
            return Ok(out);
        }
        let hty = self.tc_simple_expr(tc, se, env)?;
        let hty = tc.forced(se, hty);
        self.tc_apply_rest(tc, hty, &vals, env)
    }

    /// `Delay e` and `Force e`. `Lazy t` and `Inf t` are types.
    fn tc_lazy_expr(
        &mut self,
        tc: &mut Tc,
        ae: &CstNode,
        le: &CstNode,
        env: &Env,
    ) -> Result<Ty, String> {
        let Some(e) = le.child_rule("SimpleExpr") else {
            return Ok(Ty::Undetermined);
        };
        match super::lazy_word(le) {
            "Delay" => {
                let ty = tc.fresh();
                if let Some(want) = tc.wanted(ae) {
                    tc.unify_at(ae, &want, &lazy(ty.clone()))?;
                }
                self.tc_check(tc, e, &ty, env)?;
                Ok(lazy(ty))
            }
            "Force" => {
                let ty = self.tc_infer(tc, e, env)?;
                let value = tc.fresh();
                tc.unify_at(e, &lazy(value.clone()), &ty)?;
                Ok(value)
            }
            _ => Ok(Ty::Undetermined),
        }
    }

    /// `- operand`, where `op` is the minus sign: `negate operand`, or a negative literal.
    fn tc_negation(
        &mut self,
        tc: &mut Tc,
        op: &CstNode,
        operand: &OpTree<'_>,
        env: &Env,
    ) -> Result<Ty, String> {
        let ty = self.tc_op_tree(tc, operand, env)?;
        let ty = tc.forced_at(operand_place(operand), ty);
        if negative_literal(operand).is_some() {
            return Ok(ty);
        }
        tc.operands.push((key(op), ty.clone(), ty.clone()));
        if let Some(iface) = self.lookup_iface("Neg", &tc.t)
            && tc.t.builtin_ifaces.contains(&iface)
        {
            tc.pending.push(Pending::Method {
                key: key(op),
                pos: pos(op),
                name: "negate".to_owned(),
                iface,
                index: 0,
                args: vec![ty.clone()],
                named: None,
                extra_givens: tc.extra_givens(),
            });
        }
        Ok(ty)
    }

    fn tc_apply_rest(
        &mut self,
        tc: &mut Tc,
        mut fty: Ty,
        args: &[&CstNode],
        env: &Env,
    ) -> Result<Ty, String> {
        for a in args {
            if let Some(atom) = hole::hole_atom(a)
                && let Ty::Pi {
                    name,
                    quantity,
                    dom,
                    cod,
                    ..
                } = tc.skip_implicits(fty.clone())
            {
                let value = tc.fresh();
                fty = match name {
                    Some(n) => cod.subst_vars(&BTreeMap::from([(n, value.clone())])),
                    None => *cod,
                };
                tc.push_hole(atom, *dom, value, quantity == Quantity::Zero, env);
                continue;
            }
            // An explicit type argument or tracked dependent variable decides later types.
            if let Ty::Pi {
                name: Some(n),
                dom,
                cod,
                ..
            } = tc.skip_implicits(fty.clone())
            {
                if tc.s.apply(&dom) == Ty::con("Type") {
                    let t = tc.t.clone();
                    let arg = self.read_ty(a, &t);
                    fty = cod.subst_vars(&BTreeMap::from([(n, arg)]));
                    continue;
                }
                if mentions(&cod, &n)
                    && let Some(v) = clause_variable(a)
                    && let Some(Local::Dependent(_, Some(shown))) = env.get(&v).cloned()
                {
                    self.tc_check(tc, a, &dom, env)?;
                    fty = cod.subst_vars(&BTreeMap::from([(n, Ty::var(&shown))]));
                    continue;
                }
            }
            let (d, c) = tc.split_arrow(&fty);
            self.tc_check(tc, a, &d, env)?;
            fty = c;
        }
        Ok(fty)
    }

    /// A record update `{ f := v, g $= h }` applied to a value of type `rty`.
    fn tc_update(&mut self, tc: &mut Tc, rec: &CstNode, rty: Ty, env: &Env) -> Result<Ty, String> {
        let fus = rec.child_rules("FieldUpdate");
        let mut fields = Vec::new();
        for fu in &fus {
            if fu.child_rule("PostfixProj").is_some() || fu.has_token("->") {
                return Err(format!(
                    "{}:{}: unsupported nested record update",
                    fu.span.start.line, fu.span.start.column
                ));
            }
            if let Some(n) = fu.child_rule("Name") {
                fields.push(clean_idr_name(n));
            }
        }
        let p = Pending::Update {
            key: key(rec),
            pos: pos(rec),
            fields: fields.clone(),
            arg: rty.clone(),
        };
        let record = if self.try_settle_record(tc, &p, false)? {
            tc.decided.iter().rev().find_map(|(k, x)| match x {
                Decision::Update { record } if *k == key(rec) => Some(record.clone()),
                _ => None,
            })
        } else {
            tc.pending.push(p);
            None
        };
        for (fu, f) in fus.iter().zip(&fields) {
            let fty = match &record {
                Some(r) => self.instantiate_field(tc, r, f, &rty),
                None => Ty::Undetermined,
            };
            let Some(te) = fu.child_rule("TypeExpr") else {
                continue;
            };
            if fu.has_token("$=") {
                self.tc_check(tc, te, &Ty::arrow(fty.clone(), fty), env)?;
            } else {
                self.tc_check(tc, te, &fty, env)?;
            }
        }
        Ok(rty)
    }

    /// The type `m a` of a `do`. Each action is in the monad `m`, whose `>>=` joins them.
    fn tc_do(&mut self, tc: &mut Tc, db: &CstNode, env: &Env) -> Result<Ty, String> {
        let acts = db
            .child_rule("Block")
            .map(|b| b.find_all("DoAct"))
            .unwrap_or_default();
        let monad = tc.fresh();
        let value = tc.fresh();
        let result = Ty::app(monad.clone(), value.clone());
        let mut env = env.clone();
        for (i, act) in acts.iter().enumerate() {
            if let Some(nb) = act.child_rule("NonEmptyBlock") {
                env = self.tc_let_blocks(tc, &nb.find_all("LetBlock"), &result, &env)?;
                continue;
            }
            let exprs = act.child_rules("Expr");
            let Some(e) = exprs.last() else {
                continue;
            };
            let bind = act.has_token("<-");
            if !bind
                && i + 1 == acts.len()
                && let Some(want) = tc.wanted_value(db)
            {
                tc.want(e, &want);
            }
            let ty = self.tc_infer(tc, e, &env)?;
            let ty = tc.forced(e, ty);
            let mut elem = if !bind && i + 1 == acts.len() {
                value.clone()
            } else {
                tc.fresh()
            };
            // `Grammar` has its own `>>=`, whose actions differ in an index.
            let known = normalize_ty(&tc.t, &tc.s.apply(&ty));
            if matches!(known.spine().0, Ty::Undetermined) || last_name(&known) == Some("Grammar") {
                elem = match known {
                    Ty::App(_, a) => *a,
                    _ => Ty::Undetermined,
                };
            } else {
                tc.unify_at(e, &Ty::app(monad.clone(), elem.clone()), &ty)?;
            }
            if !bind {
                continue;
            }
            if let Some(te) = act.child_rule("TypeExpr") {
                let t = tc.t.clone();
                let ann = self.read_ty(te, &t);
                tc.unify_at(e, &ann, &elem)?;
            }
            self.tc_case_alts(tc, &super::alternatives(act), (&elem, None), &result, &env)?;
            if let Some(dbn) = act.child_rule("DoBindName") {
                let n = dbn.collect_text().trim().to_owned();
                if n != "_" {
                    env.insert(n, Local::Mono(elem));
                }
            } else if exprs.len() > 1 {
                self.tc_pat(tc, exprs[0], &elem, &mut env);
            }
        }
        if let Some(iface) = self.lookup_iface("Monad", &tc.t.clone())
            && let Some(index) =
                tc.t.ifaces
                    .get(&iface)
                    .and_then(|i| i.iface.methods.iter().position(|(n, _)| n == ">>="))
        {
            tc.pending.push(Pending::Method {
                key: key(db),
                pos: pos(db),
                name: "do".to_owned(),
                iface,
                index,
                args: vec![monad],
                named: None,
                extra_givens: tc.extra_givens(),
            });
        }
        Ok(result)
    }

    /// `e`, `e.f.g`.
    fn tc_simple_expr(&mut self, tc: &mut Tc, se: &CstNode, env: &Env) -> Result<Ty, String> {
        let mut ty = match se.child_rule("SimplerExpr") {
            Some(s) => {
                let ty = self.tc_simpler(tc, s, env)?;
                if se.child_rule("PostfixProj").is_some() {
                    tc.forced(s, ty)
                } else {
                    ty
                }
            }
            None => Ty::Undetermined,
        };
        for pp in se.child_rules("PostfixProj") {
            let f = pp.collect_text().trim().trim_start_matches('.').to_owned();
            ty = self.tc_field(tc, pp, &f, ty);
        }
        Ok(ty)
    }

    fn tc_simpler(&mut self, tc: &mut Tc, sre: &CstNode, env: &Env) -> Result<Ty, String> {
        if let Some(sl) = sre.child_rule("StrLit") {
            let mut values = false;
            for part in str_lit_parts(sl)? {
                if let StrPart::Value(at, e) = part {
                    let ty = self.tc_infer(tc, e, env)?;
                    let ty = tc.forced(e, ty);
                    tc.operands.push((key(at), ty.clone(), string()));
                    if let Some((iface, index)) =
                        tc.t.methods
                            .get("interpolate")
                            .and_then(|ms| {
                                ms.iter()
                                    .find(|(i, _)| !tc.t.builtin_ifaces.contains(i))
                                    .or_else(|| ms.first())
                            })
                            .cloned()
                    {
                        tc.pending.push(Pending::Method {
                            key: key(at),
                            pos: pos(at),
                            name: "interpolate".to_owned(),
                            iface,
                            index,
                            args: vec![ty],
                            named: None,
                            extra_givens: tc.extra_givens(),
                        });
                    }
                    values = true;
                }
            }
            // Only a literal without values, or on several lines, is read by `fromString`.
            return Ok(if values && !is_multi_line(sl) {
                string()
            } else {
                tc.str_lit(sl)
            });
        }
        if let Some(lam) = sre.child_rule("Lam") {
            return self.tc_lam(tc, lam, env);
        }
        if let Some(rec) = sre.child_rule("Record") {
            let r = tc.fresh();
            let res = self.tc_update(tc, rec, r.clone(), env)?;
            return Ok(Ty::arrow(r, res));
        }
        if let Some(be) = sre.child_rule("BracketedExpr") {
            // `(- e)` is a negation, not a section.
            if let Some(tree) = negated(be).and_then(|n| split_prefix(be, n, &self.fixities)) {
                return self.tc_op_tree(tc, &tree, env);
            }
            if be.child_rule("DPairType").is_some() {
                return Ok(Ty::con("Type"));
            }
            if be.has_token("**")
                && let Some(parts) = self.dpair_parts(be)
            {
                return self.tc_dpair(tc, be, parts, env);
            }
            if let Some(e) = be.child_rule("Expr") {
                let Some(op) = be.child_rule("IOperator") else {
                    self.tc_infer(tc, e, env)?;
                    return Ok(Ty::Undetermined);
                };
                let sym = op.collect_text().trim().to_owned();
                let mut operand = self.tc_infer(tc, e, env)?;
                let sym = sym.trim_matches('`').trim();
                if self.is_strict_op(tc, op, sym) {
                    operand = tc.forced(e, operand);
                }
                let l = tc.fresh();
                let res = self.op_ty(
                    tc,
                    op,
                    sym,
                    [(&l, None), (&operand, Some(extent(core(e))))],
                    None,
                    env,
                )?;
                tc.operands.push((key(op), l.clone(), res.clone()));
                return Ok(Ty::arrow(l, res));
            }
            let mut items: Vec<&CstNode> = be.child_rules("TypeExpr");
            if let Some(net) = be
                .child_rule("Tuple")
                .and_then(|t| t.child_rule("NonEmptyTuple"))
                .or_else(|| be.child_rule("NonEmptyTuple"))
            {
                items.extend(net.child_rules("TypeExpr"));
            }
            if let Some(op) = be.child_rule("IOperator")
                && let [item] = items[..]
            {
                // `(x +)`
                let mut l = self.tc_infer(tc, item, env)?;
                let r = tc.fresh();
                let sym = op.collect_text().trim().trim_matches('`').trim().to_owned();
                if self.is_strict_op(tc, op, &sym) {
                    l = tc.forced(item, l);
                }
                let res = self.op_ty(
                    tc,
                    op,
                    &sym,
                    [(&l, Some(extent(core(item)))), (&r, None)],
                    None,
                    env,
                )?;
                tc.operands.push((key(op), l, res.clone()));
                return Ok(Ty::arrow(r, res));
            }
            let mut tys = Vec::new();
            let mut want = tc.wanted_value(sre).filter(|_| items.len() > 1);
            for (k, i) in items.iter().enumerate() {
                let part = match want.take() {
                    Some(rest) if k + 1 == items.len() => Some(rest),
                    Some(pair) if last_name(&pair) == Some("Pair") => match pair.spine().1[..] {
                        [a, b] => {
                            want = Some(b.clone());
                            Some(a.clone())
                        }
                        _ => None,
                    },
                    _ => None,
                };
                tys.push(match part {
                    Some(ty) => {
                        self.tc_check(tc, i, &ty, env)?;
                        ty
                    }
                    None => {
                        let ty = self.tc_infer(tc, i, env)?;
                        if items.len() > 1 {
                            tc.forced(i, ty)
                        } else {
                            ty
                        }
                    }
                });
            }
            return Ok(tuple_ty(tys));
        }
        if let Some(le) = sre.child_rule("SnocListExpr") {
            let elem = tc.fresh();
            for e in le.child_rules("Expr") {
                self.tc_check(tc, e, &elem, env)?;
            }
            return Ok(self.snoc_list(tc, le, elem));
        }
        if let Some(le) = sre.child_rule("ListExpr") {
            let elem = match tc.wanted_value(sre) {
                Some(Ty::App(_, elem)) => *elem,
                _ => tc.fresh(),
            };
            for e in le.child_rules("Expr") {
                self.tc_check(tc, e, &elem, env)?;
            }
            let lst = tc.listy(elem);
            if super::plain_list(sre).is_some() {
                let n = le.child_rules("Expr").len();
                tc.list_lengths.push((lst.clone(), n));
                tc.list_lits.push((key(sre), lst.clone()));
            }
            return Ok(lst);
        }
        if let Some(a) = sre.child_rule("Atom") {
            if hole::is_hole(a) {
                let (ty, value) = (tc.fresh(), tc.fresh());
                tc.push_hole(a, ty.clone(), value, false, env);
                return Ok(ty);
            }
            if let Some(c) = a.child_rule("Constant") {
                return Ok(constant_ty(tc, c));
            }
            if let Some(nm) = a.child_rule("Name") {
                let raw = clean_idr_name(nm);
                let txt = nm.collect_text();
                if let Some(fs) = section_fields(&txt) {
                    // `(.f)`: a projection function.
                    let arg = tc.fresh();
                    let mut cur = arg.clone();
                    if fs.len() == 1 {
                        cur = self.tc_field(tc, nm, &fs[0], cur);
                    } else {
                        cur = Ty::Undetermined;
                    }
                    return Ok(Ty::arrow(arg, cur));
                }
                if !env.contains_key(&raw)
                    && let Some((rec, field)) = self.field_head(tc, nm, &raw)
                {
                    let arg = tc.fresh();
                    let res = match rec {
                        Some(r) => {
                            tc.decided
                                .push((key(nm), Decision::Field { record: r.clone() }));
                            self.instantiate_field(tc, &r, &field, &arg)
                        }
                        None => self.tc_field(tc, nm, &field, arg.clone()),
                    };
                    return Ok(Ty::arrow(arg, res));
                }
                return self.tc_name(tc, nm, &raw, env, Vec::new());
            }
        }
        Ok(Ty::Undetermined)
    }

    /// A name that is a record field: `f` (record chosen by type, `None`) or `R.f`.
    fn field_head(
        &mut self,
        tc: &Tc,
        _nm: &CstNode,
        raw: &str,
    ) -> Option<(Option<String>, String)> {
        if let Some((q, f)) = split_qualified(raw) {
            let t = tc.t.clone();
            let rec = self.lookup_type(q, &t)?;
            let r = t.records.get(&rec)?;
            r.field_index(f)?;
            return Some((Some(rec), f.to_owned()));
        }
        let cands = tc.t.fields.get(raw)?;
        if cands.is_empty() {
            return None;
        }
        // A top-level function of this file with the same name wins.
        if self
            .file_modules
            .iter()
            .any(|m| self.mod_fns.contains_key(&(m.clone(), raw.to_owned())))
        {
            return None;
        }
        Some((None, raw.to_owned()))
    }

    /// The type of a name in an expression; records pending method and constraint
    /// decisions.
    #[allow(clippy::too_many_arguments)]
    fn instantiate_fn_call(
        &mut self,
        tc: &mut Tc,
        nm: &CstNode,
        imps: &[ImplicitParam],
        needed: &[bool],
        f: &FnType,
        keep: &[String],
        all_args: &[&CstNode],
        env: &Env,
    ) -> Result<(Ty, Vec<Constraint>), String> {
        self.instantiate_fn_call_with_wanted(tc, nm, imps, needed, f, keep, all_args, env, &[])
    }

    #[allow(clippy::too_many_arguments)]
    fn instantiate_fn_call_with_wanted(
        &mut self,
        tc: &mut Tc,
        nm: &CstNode,
        imps: &[ImplicitParam],
        needed: &[bool],
        f: &FnType,
        keep: &[String],
        all_args: &[&CstNode],
        env: &Env,
        wanted_imps: &[ImplicitParam],
    ) -> Result<(Ty, Vec<Constraint>), String> {
        let mut cvars = Vec::new();
        for c in &f.constraints {
            for a in &c.args {
                a.free_vars(&mut cvars);
            }
        }
        let fty = unbind(&f.ty, &cvars);
        let mut vars = Vec::new();
        fty.free_vars(&mut vars);
        for v in &cvars {
            if !vars.contains(v) {
                vars.push(v.clone());
            }
        }
        let map: BTreeMap<String, Ty> = vars
            .into_iter()
            .filter(|v| !keep.contains(v))
            .map(|v| (v, tc.s.fresh()))
            .collect();
        for (v, meta) in &map {
            if v.starts_with(HIDDEN_VAR) {
                tc.unknown.push(meta.clone());
            }
        }
        let cs = f
            .constraints
            .iter()
            .map(|c| Constraint {
                iface: c.iface.clone(),
                args: c.args.iter().map(|a| a.subst_vars(&map)).collect(),
            })
            .collect();
        let (named_braces, pos_braces) = implicits::extract_brace_args(all_args);
        let t = tc.t.clone();
        let call_key = key(nm);
        let keep_from = if !wanted_imps.is_empty() && wanted_imps.len() <= imps.len() {
            let from = imps.len() - wanted_imps.len();
            let none_given_in_tail = imps[from..]
                .iter()
                .all(|imp| !named_braces.iter().any(|(n, _)| n == &imp.name))
                && pos_braces.is_empty();
            if none_given_in_tail {
                tc.kept_fn_implicits.insert(call_key, wanted_imps.to_vec());
                Some(from)
            } else {
                None
            }
        } else {
            None
        };
        let mut imp_idx = 0usize;
        let mut exp_idx = 0usize;
        let mut pos_brace_idx = 0usize;
        let mut left_params: Vec<(String, Ty)> = Vec::new();
        let vals: Vec<&CstNode> = all_args
            .iter()
            .copied()
            .filter(|a| a.child_rule("SimpleExpr").is_some())
            .collect();
        #[allow(clippy::too_many_arguments)]
        fn inst_spine(
            this: &mut LowerCtx,
            tc: &mut Tc,
            t: &Tables,
            call_key: usize,
            nm: &CstNode,
            imps: &[ImplicitParam],
            needed: &[bool],
            named_braces: &[(String, Option<&CstNode>)],
            pos_braces: &[&CstNode],
            vals: &[&CstNode],
            env: &Env,
            keep_from: Option<usize>,
            imp_idx: &mut usize,
            exp_idx: &mut usize,
            pos_brace_idx: &mut usize,
            left_params: &mut Vec<(String, Ty)>,
            ty: Ty,
            subst: &BTreeMap<String, Ty>,
        ) -> Result<Ty, String> {
            match ty {
                Ty::Pi {
                    name,
                    implicit: true,
                    quantity,
                    dom,
                    cod,
                } => {
                    if implicits::is_eligible_implicit(name.as_deref(), quantity, &dom) {
                        if let Some(kf) = keep_from
                            && *imp_idx >= kf
                        {
                            return Ok(Ty::Pi {
                                name,
                                implicit: true,
                                quantity,
                                dom,
                                cod,
                            }
                            .subst_vars(subst));
                        }
                        let dom_inst = dom.subst_vars(subst);
                        let meta = tc.s.fresh();
                        let idx = *imp_idx;
                        *imp_idx += 1;
                        if let Some(imp) = imps.get(idx) {
                            let explicit_given = if let Some((_, opt_te)) =
                                named_braces.iter().find(|(n, _)| n == &imp.name)
                            {
                                match opt_te {
                                    Some(te) => {
                                        this.tc_check(tc, te, &dom_inst, env)?;
                                        let pval = if let Some(atom) = hole::hole_atom(te) {
                                            tc.holes
                                                .iter()
                                                .rfind(|h| h.key == key(atom))
                                                .map(|h| h.value.clone())
                                                .unwrap_or(Ty::Undetermined)
                                        } else {
                                            this.expr_type_value(te, t, env)
                                        };
                                        if !pval.has_undetermined() {
                                            let _ = unify(&mut tc.s, &meta, &pval);
                                        }
                                    }
                                    None => {
                                        let pty =
                                            this.tc_name(tc, nm, &imp.name, env, Vec::new())?;
                                        let _ = unify(&mut tc.s, &dom_inst, &pty);
                                        if let Some(Local::Dependent(_, Some(shown))) =
                                            env.get(&imp.name)
                                        {
                                            let _ = unify(&mut tc.s, &meta, &Ty::var(shown));
                                        }
                                    }
                                }
                                true
                            } else if imp.kind == ImplicitKind::Auto
                                && *pos_brace_idx < pos_braces.len()
                            {
                                let te = pos_braces[*pos_brace_idx];
                                *pos_brace_idx += 1;
                                this.tc_check(tc, te, &dom_inst, env)?;
                                let pval = if let Some(atom) = hole::hole_atom(te) {
                                    tc.holes
                                        .iter()
                                        .rfind(|h| h.key == key(atom))
                                        .map(|h| h.value.clone())
                                        .unwrap_or(Ty::Undetermined)
                                } else {
                                    this.expr_type_value(te, t, env)
                                };
                                if !pval.has_undetermined() {
                                    let _ = unify(&mut tc.s, &meta, &pval);
                                }
                                true
                            } else {
                                false
                            };
                            let has_later_default = imps[idx + 1..]
                                .iter()
                                .any(|later| matches!(later.kind, ImplicitKind::Default(_)));
                            let needed_here = needed.get(idx).copied().unwrap_or(false);
                            if !explicit_given && !tc.zero_fn && (needed_here || has_later_default)
                            {
                                tc.call_implicits.push(CallImplicitCheck {
                                    call_key,
                                    imp_idx: idx,
                                    dom: dom_inst.clone(),
                                    meta: meta.clone(),
                                    kind: imp.kind.clone(),
                                    explicit_given,
                                    needed: needed_here,
                                    env: env.clone(),
                                    erased_locals: tc.erased_locals.clone(),
                                    local_ids: tc.local_ids.clone(),
                                    shown_ids: tc.shown_ids.clone(),
                                    left_params: left_params.clone(),
                                });
                            }
                            left_params.push((imp.name.clone(), dom_inst));
                        }
                        let mut inner = subst.clone();
                        if let Some(n) = name {
                            inner.insert(n, meta);
                        }
                        return inst_spine(
                            this,
                            tc,
                            t,
                            call_key,
                            nm,
                            imps,
                            needed,
                            named_braces,
                            pos_braces,
                            vals,
                            env,
                            keep_from,
                            imp_idx,
                            exp_idx,
                            pos_brace_idx,
                            left_params,
                            *cod,
                            &inner,
                        );
                    }
                    let meta = tc.s.fresh();
                    let mut inner = subst.clone();
                    if let Some(n) = name {
                        inner.insert(n, meta);
                    }
                    inst_spine(
                        this,
                        tc,
                        t,
                        call_key,
                        nm,
                        imps,
                        needed,
                        named_braces,
                        pos_braces,
                        vals,
                        env,
                        keep_from,
                        imp_idx,
                        exp_idx,
                        pos_brace_idx,
                        left_params,
                        *cod,
                        &inner,
                    )
                }
                Ty::Pi {
                    name,
                    implicit: false,
                    quantity,
                    dom,
                    cod,
                } => {
                    let dom_inst = dom.subst_vars(subst);
                    if let Some(ref n) = name {
                        left_params.push((n.clone(), dom_inst.clone()));
                    }
                    let pos = *exp_idx;
                    *exp_idx += 1;
                    let mut inner = subst.clone();
                    if let Some(ref n) = name {
                        inner.remove(n);
                        if mentions(&cod, n)
                            && let Some(arg_node) = vals.get(pos)
                        {
                            let val = this.expr_type_value(arg_node, t, env);
                            if !val.has_undetermined() {
                                inner.insert(n.clone(), val);
                            }
                        }
                    }
                    let cod_inst = inst_spine(
                        this,
                        tc,
                        t,
                        call_key,
                        nm,
                        imps,
                        needed,
                        named_braces,
                        pos_braces,
                        vals,
                        env,
                        None,
                        imp_idx,
                        exp_idx,
                        pos_brace_idx,
                        left_params,
                        *cod,
                        &inner,
                    )?;
                    Ok(Ty::Pi {
                        name,
                        implicit: false,
                        quantity,
                        dom: Box::new(dom_inst),
                        cod: Box::new(cod_inst),
                    })
                }
                other => Ok(other.subst_vars(subst)),
            }
        }
        let ty = inst_spine(
            self,
            tc,
            &t,
            call_key,
            nm,
            imps,
            needed,
            &named_braces,
            &pos_braces,
            &vals,
            env,
            keep_from,
            &mut imp_idx,
            &mut exp_idx,
            &mut pos_brace_idx,
            &mut left_params,
            fty,
            &map,
        )?;
        Ok((ty, cs))
    }

    fn tc_name(
        &mut self,
        tc: &mut Tc,
        nm: &CstNode,
        raw: &str,
        env: &Env,
        named: Vec<Option<String>>,
    ) -> Result<Ty, String> {
        self.tc_name_with_args(tc, nm, raw, env, named, &[], &[])
    }

    #[allow(clippy::too_many_arguments)]
    fn tc_name_with_args(
        &mut self,
        tc: &mut Tc,
        nm: &CstNode,
        raw: &str,
        env: &Env,
        named: Vec<Option<String>>,
        vals: &[&CstNode],
        all_args: &[&CstNode],
    ) -> Result<Ty, String> {
        let want_imps = || {
            if !vals.is_empty() {
                return Vec::new();
            }
            tc.expected_fn_tys
                .get(&key(nm))
                .map(|w| {
                    let norm = normalize_ty(&tc.t, &tc.s.apply(w));
                    implicits::extract_fn_implicits(&norm, &[])
                })
                .unwrap_or_default()
        };
        if let Some(l) = env.get(raw) {
            return match l.clone() {
                Local::Mono(t) | Local::Dependent(t, _) => {
                    let t = if matches!(l, Local::Dependent(..)) {
                        settled(&tc.t, &t)
                    } else {
                        t
                    };
                    let imps = implicits::extract_fn_implicits(&t, &[]);
                    if imps.is_empty() {
                        Ok(t)
                    } else {
                        let wimps = want_imps();
                        let need = vec![true; imps.len()];
                        if wimps.is_empty() || wimps.len() > imps.len() {
                            let exp_ar = super::classes::explicit_arity(&t);
                            tc.local_val_implicits
                                .insert(key(nm), (imps.clone(), exp_ar));
                        }
                        self.instantiate_fn_call_with_wanted(
                            tc,
                            nm,
                            &imps,
                            &need,
                            &FnType::plain(t),
                            &[],
                            all_args,
                            env,
                            &wimps,
                        )
                        .map(|(ty, _)| ty)
                    }
                }
                Local::Poly(f) => {
                    if let Some((_, imps, need)) = tc.local_imp_map.get(raw).cloned() {
                        let wimps = want_imps();
                        let (ty, _) = self.instantiate_fn_call_with_wanted(
                            tc,
                            nm,
                            &imps,
                            &need,
                            &f,
                            &[],
                            all_args,
                            env,
                            &wimps,
                        )?;
                        Ok(ty)
                    } else {
                        Ok(tc.instantiate(&f).0)
                    }
                }
            };
        }
        if split_qualified(raw).is_none()
            && let Some(sym) = self.function_of_another_namespace(nm, raw)
            && tc.t.fn_types.contains_key(&sym)
            && let Some(method) = tc.t.methods.get(raw).and_then(|ms| ms.first()).cloned()
            && tc.t.ifaces.contains_key(&method.0)
        {
            let ty = tc.fresh();
            tc.overloads.push(Overload {
                key: key(nm),
                pos: pos(nm),
                name: raw.to_owned(),
                ty: ty.clone(),
                sym,
                method,
                named,
                extra_givens: tc.extra_givens(),
            });
            return Ok(ty);
        }
        let has_user_fn = self
            .file_modules
            .iter()
            .any(|m| self.mod_fns.contains_key(&(m.clone(), raw.to_owned())))
            || matches!(
                self.resolve(nm, raw, &BTreeMap::new()),
                Ok(Resolved::Fn { .. })
            );
        if split_qualified(raw).is_none()
            && let Some(ms) = tc.t.methods.get(raw).cloned()
            && let Some((iface, index)) = ms
                .iter()
                .find(|(i, _)| !tc.t.builtin_ifaces.contains(i))
                .or_else(|| ms.first())
                .cloned()
            && !(has_user_fn && tc.t.builtin_ifaces.contains(&iface))
            && !self
                .file_modules
                .iter()
                .any(|m| self.mod_fns.contains_key(&(m.clone(), raw.to_owned())))
        {
            let Some(info) = tc.t.ifaces.get(&iface).cloned() else {
                return Ok(Ty::Undetermined);
            };
            let (ty, args) = self.instantiate_method_type(tc, nm, &info, index, all_args, env)?;
            if ARITHMETIC.contains(&raw) || COMPARISONS.contains(&raw) {
                tc.operands
                    .push((key(nm), args[0].clone(), args[0].clone()));
            }
            tc.pending.push(Pending::Method {
                key: key(nm),
                pos: pos(nm),
                name: raw.to_owned(),
                iface,
                index,
                args,
                named: named.into_iter().next().flatten(),
                extra_givens: tc.extra_givens(),
            });
            return Ok(ty);
        }
        // A name without a meaning is an error of the lowering, or stops the program.
        let Ok(r) = self.resolve(nm, raw, &BTreeMap::new()) else {
            return Ok(tc.fresh());
        };
        Ok(match r {
            Resolved::Fn { sym, .. } => match tc.t.fn_types.get(&sym).cloned() {
                Some(mut f) => {
                    let dep_sig = tc.t.dependent_types.get(&sym).cloned();
                    if let Some(sig) = dep_sig.filter(|_| !vals.is_empty()) {
                        f.ty = sig;
                    }
                    // Inside a `parameters` block, the block parameters are already passed
                    // and stay the caller's (ADR 0062).
                    let k = self.shared_params(&sym).len();
                    let (f, keep) = drop_explicit(&f, k);
                    let imps = tc.t.fn_implicits.get(&sym).cloned().unwrap_or_default();
                    let need =
                        tc.t.fn_needed_implicits
                            .get(&sym)
                            .cloned()
                            .unwrap_or_default();
                    let wimps = want_imps();
                    let (mut ty, cs) = self.instantiate_fn_call_with_wanted(
                        tc, nm, &imps, &need, &f, &keep, all_args, env, &wimps,
                    )?;
                    if !vals.is_empty() && tc.t.dependent_types.contains_key(&sym) {
                        let t = tc.t.clone();
                        ty = self.applied_type(&t, &ty, vals, env);
                    }
                    if !cs.is_empty() {
                        tc.pending.push(Pending::Call {
                            key: key(nm),
                            pos: pos(nm),
                            name: raw.to_owned(),
                            constraints: cs,
                            named,
                            extra_givens: tc.extra_givens(),
                        });
                    }
                    ty
                }
                None => Ty::Undetermined,
            },
            Resolved::Ctor { sym, .. } => {
                match tc
                    .t
                    .ctor_types
                    .get(&sym)
                    .cloned()
                    .or_else(|| builtin_ctor_type(&sym))
                {
                    Some(f) => {
                        let imps = tc.t.ctor_implicits.get(&sym).cloned().unwrap_or_default();
                        if imps.is_empty()
                            && (all_args.is_empty() || matches!(sym.as_str(), "Nil" | "Cons"))
                        {
                            self.inst_listy(tc, &sym, &f)
                        } else {
                            let need = vec![true; imps.len()];
                            self.instantiate_fn_call(tc, nm, &imps, &need, &f, &[], all_args, env)?
                                .0
                        }
                    }
                    None => Ty::Undetermined,
                }
            }
            Resolved::Builtin(b) if matches!(b.as_str(), "fst" | "snd") => {
                let arg = tc.fresh();
                let part = self.tc_part(tc, nm, &b, arg.clone())?;
                Ty::arrow(arg, part)
            }
            Resolved::Builtin(b) => {
                let mut ty = builtin_ty(tc, &b);
                if matches!(ty, Ty::Undetermined) && !UNTYPED.contains(&b.as_str()) {
                    ty = tc.fresh();
                }
                if matches!(b.as_str(), "printLn" | "print" | "showArg")
                    && let Some(iface) = self.lookup_iface("Show", &tc.t)
                    && let Some(index) =
                        tc.t.ifaces[&iface].iface.methods.iter().position(|(n, _)| {
                            n == if b == "showArg" { "showPrec" } else { "show" }
                        })
                {
                    let (arg, _) = tc.split_arrow(&ty);
                    tc.pending.push(Pending::Method {
                        key: key(nm),
                        pos: pos(nm),
                        name: b.clone(),
                        iface,
                        index,
                        args: vec![arg],
                        named: None,
                        extra_givens: tc.extra_givens(),
                    });
                }
                if b == "elemIndex" {
                    let is_vect = matches!(
                        nm.collect_text().trim(),
                        "Data.Vect.elemIndex" | "Vect.elemIndex"
                    ) || (self.imports.stdlib.contains("Data.Vect")
                        && !self.imports.stdlib.contains("Data.List"));
                    let elem = tc.fresh();
                    let (container, idx_ty) = if is_vect {
                        let n = tc.fresh();
                        (
                            Ty::apps(Ty::con("Vect"), vec![n.clone(), elem.clone()]),
                            Ty::app(Ty::con("Fin"), n),
                        )
                    } else {
                        (Ty::app(Ty::con("List"), elem.clone()), Ty::con("Nat"))
                    };
                    ty = Ty::arrows(
                        vec![elem.clone(), container],
                        Ty::app(Ty::con("Maybe"), idx_ty),
                    );
                    if let Some(iface) = self.lookup_iface("Eq", &tc.t)
                        && let Some(index) = tc.t.ifaces[&iface]
                            .iface
                            .methods
                            .iter()
                            .position(|(n, _)| n == "==")
                    {
                        tc.pending.push(Pending::Method {
                            key: key(nm),
                            pos: pos(nm),
                            name: b.clone(),
                            iface,
                            index,
                            args: vec![elem],
                            named: None,
                            extra_givens: tc.extra_givens(),
                        });
                    }
                }
                if matches!(
                    b.as_str(),
                    "cast"
                        | "length"
                        | "concat"
                        | "reverse"
                        | "toUpper"
                        | "toLower"
                        | "xor"
                        | ".&."
                        | ".|."
                        | "shiftL"
                        | "shiftR"
                        | "++"
                ) || ARITHMETIC.contains(&b.as_str())
                {
                    let (from, to) = tc.split_arrow(&ty);
                    if matches!(b.as_str(), "shiftL" | "shiftR") {
                        let (amount, _) = tc.split_arrow(&to);
                        tc.amounts.push((key(nm), amount));
                    }
                    tc.operands.push((key(nm), from, to));
                }
                ty
            }
            Resolved::Local(_) => Ty::Undetermined,
        })
    }

    /// When a user-defined `(::)` constructor is in scope, return `true` if the operands or
    /// expected type fit only the built-in `List`/`Vect` `(::)` constructor.
    fn prefer_builtin_cons(
        &self,
        tc: &Tc,
        user_ctor: &FnType,
        l: &Ty,
        r: &Ty,
        expected: Option<&Ty>,
    ) -> bool {
        let user_fits = {
            let mut probe = tc.clone_subst_only();
            let ty = probe.instantiate(user_ctor).0;
            let (d1, c1) = probe.split_arrow(&ty);
            let (d2, res) = probe.split_arrow(&c1);
            let res = probe.skip_implicits(res);
            unify(&mut probe.s, &d1, l).is_ok()
                && unify(&mut probe.s, &d2, r).is_ok()
                && expected.is_none_or(|exp| unify(&mut probe.s, exp, &res).is_ok())
        };
        if user_fits {
            return false;
        }
        let mut probe = tc.clone_subst_only();
        let exp_ok = expected.is_none_or(|exp| {
            let exp = normalize_ty(&probe.t, &probe.s.apply(exp));
            match exp.spine().0 {
                Ty::Con(c) => matches!(c.as_str(), "List" | "Vect"),
                _ => true,
            }
        });
        let r_norm = normalize_ty(&probe.t, &probe.s.apply(r));
        let r_ok = match r_norm.spine().0 {
            Ty::Con(c) => matches!(c.as_str(), "List" | "Vect"),
            _ => true,
        };
        let elem_ok = match r_norm {
            Ty::App(ref f, ref elem) if matches!(f.spine().0, Ty::Con(c) if c == "List" || c == "Vect") => {
                unify(&mut probe.s, elem, l).is_ok()
            }
            _ => true,
        };
        exp_ok && r_ok && elem_ok
    }

    fn op_ty(
        &mut self,
        tc: &mut Tc,
        op_node: &CstNode,
        op: &str,
        sides: [(&Ty, Option<Place>); 2],
        expected: Option<&Ty>,
        env: &Env,
    ) -> Result<Ty, String> {
        let [(l, l_at), (r, r_at)] = sides;
        let at = [l_at, r_at];
        let rn = op_node;
        // The operand that a section leaves out has no place.
        let supply = |tc: &mut Tc, i: usize, expected: &Ty, actual: &Ty| match at[i] {
            Some(at) => tc.supply_at(rn, at, expected, actual),
            None => tc.unify_at(rn, expected, actual),
        };
        let is_str_append = op == "++"
            && (tc.is_string(l) || tc.is_string(r) || (tc.is_str_meta(l) && tc.is_str_meta(r)));
        if !is_str_append && let Ok(resolved) = self.resolve(op_node, op, &BTreeMap::new()) {
            match resolved {
                Resolved::Ctor { sym, .. } => {
                    if let Some(f) = tc.t.ctor_types.get(&sym).cloned() {
                        if op == "::" && self.prefer_builtin_cons(tc, &f, l, r, expected) {
                            self.typed_ctors.borrow_mut().insert(
                                op_node.span.start.offset,
                                ("Cons".to_owned(), super::TAG_CONS),
                            );
                            let (tail, whole) = tc.cons_types(l);
                            supply(tc, 1, &tail, r)?;
                            tc.link_conses();
                            return Ok(whole);
                        }
                        let ctor_imps = tc.t.ctor_implicits.get(&sym).cloned().unwrap_or_default();
                        let ty = if ctor_imps.is_empty() {
                            self.inst_listy(tc, &sym, &f)
                        } else {
                            let need = vec![true; ctor_imps.len()];
                            self.instantiate_fn_call(
                                tc,
                                op_node,
                                &ctor_imps,
                                &need,
                                &f,
                                &[],
                                &[],
                                env,
                            )?
                            .0
                        };
                        let (d1, c1) = tc.split_arrow(&ty);
                        let (d2, res) = tc.split_arrow(&c1);
                        let res = if op == "::" {
                            tc.skip_implicits(res)
                        } else {
                            res
                        };
                        supply(tc, 0, &d1, l)?;
                        supply(tc, 1, &d2, r)?;
                        return Ok(res);
                    }
                }
                Resolved::Fn { sym, .. } => {
                    if let Some(f) = tc.t.fn_types.get(&sym).cloned() {
                        let k = self.shared_params(&sym).len();
                        let (f, keep) = drop_explicit(&f, k);
                        let imps = tc.t.fn_implicits.get(&sym).cloned().unwrap_or_default();
                        let need =
                            tc.t.fn_needed_implicits
                                .get(&sym)
                                .cloned()
                                .unwrap_or_default();
                        let (ty, cs) = self.instantiate_fn_call(
                            tc,
                            op_node,
                            &imps,
                            &need,
                            &f,
                            &keep,
                            &[],
                            env,
                        )?;
                        if !cs.is_empty() {
                            tc.pending.push(Pending::Call {
                                key: key(op_node),
                                pos: pos(op_node),
                                name: op.to_owned(),
                                constraints: cs,
                                named: Vec::new(),
                                extra_givens: tc.extra_givens(),
                            });
                        }
                        let (d1, c1) = tc.split_arrow(&ty);
                        let (d2, res) = tc.split_arrow(&c1);
                        supply(tc, 0, &d1, l)?;
                        supply(tc, 1, &d2, r)?;
                        return Ok(res);
                    }
                }
                Resolved::Local(_) | Resolved::Builtin(_) => {}
            }
        }
        if !matches!(op, "++" | "&&" | "||" | "::" | "$")
            && let Some(ms) = tc.t.methods.get(op).cloned()
            && let Some((iface, index)) = ms
                .iter()
                .find(|(i, _)| !tc.t.builtin_ifaces.contains(i))
                .or_else(|| ms.first())
                .cloned()
            && let Some(info) = tc.t.ifaces.get(&iface).cloned()
        {
            let arithmetic = ARITHMETIC.contains(&op) && tc.t.builtin_ifaces.contains(&iface);
            if arithmetic || COMPARISONS.contains(&op) {
                tc.unify_at(rn, l, r)?;
                let mut args: Vec<Ty> = vec![l.clone()];
                while args.len() < info.iface.params.len() {
                    args.push(tc.fresh());
                }
                tc.pending.push(Pending::Method {
                    key: key(op_node),
                    pos: pos(op_node),
                    name: op.to_owned(),
                    iface,
                    index,
                    args,
                    named: None,
                    extra_givens: tc.extra_givens(),
                });
                return Ok(if arithmetic { l.clone() } else { bool_ty() });
            }
            let (ty, args) = self.instantiate_method_type(tc, op_node, &info, index, &[], env)?;
            tc.pending.push(Pending::Method {
                key: key(op_node),
                pos: pos(op_node),
                name: op.to_owned(),
                iface,
                index,
                args,
                named: None,
                extra_givens: tc.extra_givens(),
            });
            let (d1, c1) = tc.split_arrow(&ty);
            let (d2, res) = tc.split_arrow(&c1);
            supply(tc, 0, &d1, l)?;
            supply(tc, 1, &d2, r)?;
            return Ok(res);
        }
        match op {
            "++" => {
                if let (Some((_, a)), Some((_, b))) = (vector(&tc.s, l), vector(&tc.s, r)) {
                    tc.unify_at(rn, &a, &b)?;
                    let length = tc.fresh();
                    return Ok(Ty::apps(Ty::con("Vect"), vec![length, a]));
                }
                tc.unify_at(rn, l, r)?;
                tc.appended.push(l.clone());
                Ok(l.clone())
            }
            "+" | "-" | "*" | "/" | "mod" | "div" => {
                tc.unify_at(rn, l, r)?;
                Ok(l.clone())
            }
            ".&." | ".|." | "xor" => {
                tc.unify_at(rn, l, r)?;
                Ok(l.clone())
            }
            "shiftL" | "shiftR" => {
                tc.amounts.push((key(op_node), r.clone()));
                Ok(l.clone())
            }
            "." => {
                let (b, c) = tc.split_arrow(l);
                let (a, b2) = tc.split_arrow(r);
                // The name of a side may stand for several definitions, of which one was taken.
                Ok(match unify(&mut tc.s, &b, &b2) {
                    Ok(_) => Ty::arrow(a, c),
                    Err(_) => Ty::Undetermined,
                })
            }
            "==" | "/=" | "<" | "<=" | ">" | ">=" => {
                tc.unify_at(rn, l, r)?;
                Ok(bool_ty())
            }
            "&&" | "||" => {
                tc.unify_at(rn, &bool_ty(), l)?;
                tc.unify_at(rn, &bool_ty(), r)?;
                Ok(bool_ty())
            }
            "::" => {
                let (tail, whole) = tc.cons_types(l);
                supply(tc, 1, &tail, r)?;
                tc.link_conses();
                Ok(whole)
            }
            "$" => {
                let (d, c) = tc.split_arrow(l);
                supply(tc, 1, &d, r)?;
                Ok(c)
            }
            "<$>" => {
                if let Some(ms) = tc.t.methods.get("map").cloned()
                    && let Some((iface, index)) = ms
                        .iter()
                        .find(|(i, _)| i == "Functor")
                        .or_else(|| ms.first())
                        .cloned()
                    && let Some(info) = tc.t.ifaces.get(&iface).cloned()
                {
                    let (ty, args) = method_type(tc, &info, index);
                    tc.pending.push(Pending::Method {
                        key: key(op_node),
                        pos: pos(op_node),
                        name: "<$>".to_owned(),
                        iface,
                        index,
                        args,
                        named: None,
                        extra_givens: tc.extra_givens(),
                    });
                    let (d1, c1) = tc.split_arrow(&ty);
                    let (d2, res) = tc.split_arrow(&c1);
                    supply(tc, 0, &d1, l)?;
                    supply(tc, 1, &d2, r)?;
                    return Ok(res);
                }
                let a = tc.fresh();
                let b = tc.fresh();
                let f = tc.fresh();
                supply(tc, 0, &Ty::arrow(a.clone(), b.clone()), l)?;
                supply(tc, 1, &Ty::app(f.clone(), a), r)?;
                Ok(Ty::app(f, b))
            }
            "$>" | "<$" => {
                if let Some(ms) = tc.t.methods.get("map").cloned()
                    && let Some((iface, index)) = ms
                        .iter()
                        .find(|(i, _)| i == "Functor")
                        .or_else(|| ms.first())
                        .cloned()
                    && let Some(info) = tc.t.ifaces.get(&iface).cloned()
                {
                    let (ty, args) = method_type(tc, &info, index);
                    tc.pending.push(Pending::Method {
                        key: key(op_node),
                        pos: pos(op_node),
                        name: op.to_owned(),
                        iface,
                        index,
                        args,
                        named: None,
                        extra_givens: tc.extra_givens(),
                    });
                    let (d1, c1) = tc.split_arrow(&ty);
                    let (d2, res) = tc.split_arrow(&c1);
                    let (_from, to) = tc.split_arrow(&d1);
                    if op == "$>" {
                        supply(tc, 0, &d2, l)?;
                        supply(tc, 1, &to, r)?;
                    } else {
                        supply(tc, 0, &to, l)?;
                        supply(tc, 1, &d2, r)?;
                    }
                    return Ok(res);
                }
                let a = tc.fresh();
                let b = tc.fresh();
                let f = tc.fresh();
                if op == "$>" {
                    supply(tc, 0, &Ty::app(f.clone(), a), l)?;
                    supply(tc, 1, &b, r)?;
                    Ok(Ty::app(f, b))
                } else {
                    supply(tc, 0, &a, l)?;
                    supply(tc, 1, &Ty::app(f.clone(), b), r)?;
                    Ok(Ty::app(f, a))
                }
            }
            "<>>" => {
                let a = tc.fresh();
                let list = Ty::app(Ty::con("List"), a.clone());
                let snoc = Ty::app(Ty::con("SnocList"), a);
                supply(tc, 0, &snoc, l)?;
                supply(tc, 1, &list, r)?;
                Ok(list)
            }
            "on" => {
                let (b, c) = tc.split_arrow(l);
                let (b2, c) = tc.split_arrow(&c);
                let (a, b3) = tc.split_arrow(r);
                let _ = unify(&mut tc.s, &b, &b2);
                let _ = unify(&mut tc.s, &b, &b3);
                Ok(Ty::arrows(vec![a.clone(), a], c))
            }
            _ => Ok(Ty::Undetermined),
        }
    }
}

/// The declared type of a definition in `parameters` blocks without the binders of the
/// block parameters `params`, which are bound in the returned environment instead.
fn block_scope(ty: Option<Ty>, params: &[String]) -> (Option<Ty>, Env) {
    let mut env = Env::new();
    let Some(mut cur) = ty else {
        for p in params {
            env.insert(p.clone(), Local::Mono(Ty::Undetermined));
        }
        return (None, env);
    };
    let mut left = params.len();
    while left > 0 {
        let Ty::Pi {
            name,
            implicit,
            dom,
            cod,
            ..
        } = cur
        else {
            break;
        };
        if !implicit {
            if let Some(n) = name {
                env.insert(n, Local::Mono(*dom));
            }
            left -= 1;
        }
        cur = *cod;
    }
    (Some(cur), env)
}

/// Bind every lowercase name in a pattern that the checker does not model.
fn bind_all(node: &CstNode, env: &mut Env) {
    for nm in node.find_all("Name") {
        let raw = clean_idr_name(nm);
        if raw.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && !raw.contains('.') {
            env.insert(raw, Local::Mono(Ty::Undetermined));
        }
    }
    if node.kind == "Name" {
        let raw = clean_idr_name(node);
        env.insert(raw, Local::Mono(Ty::Undetermined));
    }
}

fn constant_ty(tc: &mut Tc, c: &CstNode) -> Ty {
    if c.child_rule("PrimType").is_some() {
        return Ty::con("Type");
    }
    let txt = c.collect_text();
    let txt = txt.trim();
    if txt.starts_with('\'') {
        return Ty::con("Char");
    }
    if txt.contains('.') && txt.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        return Ty::con("Double");
    }
    if txt.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        return tc.lit(c);
    }
    Ty::Undetermined
}

pub(super) fn builtin_ctor_type(sym: &str) -> Option<FnType> {
    let a = || Ty::var("a");
    let b = || Ty::var("b");
    let ty = match sym {
        "Nil" | "Cons" => Ty::Undetermined,
        "_Tuple2" => Ty::arrows(vec![a(), b()], Ty::apps(Ty::con("Pair"), vec![a(), b()])),
        "Just" => Ty::arrow(a(), Ty::app(Ty::con("Maybe"), a())),
        "Nothing" => Ty::app(Ty::con("Maybe"), a()),
        "Left" => Ty::arrow(a(), Ty::apps(Ty::con("Either"), vec![a(), b()])),
        "Right" => Ty::arrow(b(), Ty::apps(Ty::con("Either"), vec![a(), b()])),
        "True" | "False" => bool_ty(),
        "MkBounds" => Ty::arrows(vec![int(); 4], Ty::con("Bounds")),
        "MkBounded" => Ty::arrows(
            vec![a(), bool_ty(), Ty::con("Bounds")],
            Ty::app(Ty::con("WithBounds"), a()),
        ),
        _ => return None,
    };
    Some(FnType::plain(ty))
}

/// `ty`, where an application of an undetermined type is undetermined as a whole.
fn forget_applied(ty: &Ty) -> Ty {
    match ty {
        Ty::App(f, x) => match forget_applied(f) {
            Ty::Undetermined => Ty::Undetermined,
            f => Ty::app(f, forget_applied(x)),
        },
        Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } => Ty::Pi {
            name: name.clone(),
            implicit: *implicit,
            quantity: *quantity,
            dom: Box::new(forget_applied(dom)),
            cod: Box::new(forget_applied(cod)),
        },
        ty => ty.clone(),
    }
}

fn erased_arg(dom: Ty, cod: Ty) -> Ty {
    Ty::Pi {
        name: None,
        implicit: false,
        quantity: Quantity::Zero,
        dom: Box::new(dom),
        cod: Box::new(cod),
    }
}

/// The type of a function that takes a type first, which it does not read, and then is of the type
/// `cod`.
fn erased_type(cod: Ty) -> Ty {
    erased_arg(Ty::con("Type"), cod)
}

fn builtin_ty(tc: &mut Tc, b: &str) -> Ty {
    let a = tc.fresh();
    match b {
        "True" | "False" => bool_ty(),
        "show" => Ty::arrow(a, string()),
        "putStrLn" | "putStr" => Ty::arrow(string(), io(Ty::con("Unit"))),
        "printLn" | "print" => Ty::arrow(a, io(Ty::con("Unit"))),
        "pure" => {
            let f = tc.fresh();
            Ty::arrow(a.clone(), Ty::app(f, a))
        }
        "primIO" | "fromPrim" => {
            let f = tc.fresh();
            Ty::arrow(Ty::app(Ty::con("PrimIO"), a.clone()), Ty::app(f, a))
        }
        "unsafePerformIO" => Ty::arrow(io(a.clone()), a),
        "finToNat" => {
            let n = tc.fresh();
            Ty::arrow(Ty::app(Ty::con("Fin"), n), Ty::con("Nat"))
        }
        "finToInteger" => {
            let n = tc.fresh();
            Ty::arrow(Ty::app(Ty::con("Fin"), n), Ty::con("Integer"))
        }
        "integerToNat" => Ty::arrow(Ty::con("Integer"), Ty::con("Nat")),
        "strUncons" => Ty::arrow(
            string(),
            Ty::app(
                Ty::con("Maybe"),
                Ty::apps(Ty::con("Pair"), vec![Ty::con("Char"), string()]),
            ),
        ),
        "not" => Ty::arrow(bool_ty(), bool_ty()),
        "showParens" => Ty::arrows(vec![bool_ty(), string()], string()),
        "showCon" => Ty::arrows(vec![Ty::con("Prec"), string(), string()], string()),
        "showArg" => Ty::arrow(a, string()),
        "concat" => Ty::arrow(Ty::app(Ty::con("List"), a.clone()), a),
        "+" | "-" | "*" | "/" | "div" | "mod" => Ty::arrows(vec![a.clone(), a.clone()], a),
        "abs" | "negate" | "id" => Ty::arrow(a.clone(), a),
        "delay" => Ty::arrow(a.clone(), lazy(a)),
        "force" => Ty::arrow(lazy(a.clone()), a),
        "prim__believe_me" => {
            let value = Ty::arrow(a, tc.fresh());
            erased_type(erased_type(value))
        }
        "coerceEq" => erased_arg(tc.fresh(), tc.fresh()),
        "weakenNNeutral" => erased_arg(
            Ty::con("Nat"),
            Ty::arrow(Ty::app(Ty::con("Fin"), tc.fresh()), tc.fresh()),
        ),
        "prim__crash" => erased_type(Ty::arrow(string(), a)),
        // A `String` or a `List`, which the lowering tells apart by the operand.
        "length" => Ty::arrow(a, Ty::con("Nat")),
        "strIndex" => Ty::arrows(vec![string(), int()], Ty::con("Char")),
        "prim__strLength" => Ty::arrow(string(), int()),
        "prim__strHead" | "strHead" => Ty::arrow(string(), Ty::con("Char")),
        "strTail" => Ty::arrow(string(), string()),
        "strCons" => Ty::arrows(vec![Ty::con("Char"), string()], string()),
        "strSubstr" => Ty::arrows(vec![int(), int(), string()], string()),
        "substr" => Ty::arrows(vec![Ty::con("Nat"), Ty::con("Nat"), string()], string()),
        "unpack" | "fastUnpack" => Ty::arrow(string(), Ty::app(Ty::con("List"), Ty::con("Char"))),
        "pack" | "fastPack" => Ty::arrow(Ty::app(Ty::con("List"), Ty::con("Char")), string()),
        "fastConcat" => Ty::arrow(Ty::app(Ty::con("List"), string()), string()),
        "singleton" => Ty::arrow(Ty::con("Char"), string()),
        "chr" => Ty::arrow(int(), Ty::con("Char")),
        // The lowering tells the functions for the types apart by the operand.
        "reverse" | "toUpper" | "toLower" => Ty::arrow(a.clone(), a),
        "isSpace" | "isDigit" => Ty::arrow(Ty::con("Char"), bool_ty()),
        "ord" => Ty::arrow(Ty::con("Char"), int()),
        "const" => {
            let b2 = tc.fresh();
            Ty::arrows(vec![a.clone(), b2], a)
        }
        "foldl" => {
            let (e, f) = (tc.fresh(), tc.fresh());
            Ty::arrows(
                vec![
                    Ty::arrows(vec![a.clone(), e.clone()], a.clone()),
                    a.clone(),
                    Ty::app(f, e),
                ],
                a,
            )
        }
        "xor" | ".&." | ".|." => Ty::arrows(vec![a.clone(), a.clone()], a),
        "shiftL" | "shiftR" => {
            let amount = tc.fresh();
            Ty::arrows(vec![a.clone(), amount], a)
        }
        "prim__add_Integer" | "prim__sub_Integer" | "prim__mul_Integer" => {
            let integer = || Ty::con("Integer");
            Ty::arrows(vec![integer(), integer()], integer())
        }
        "minus" => {
            let nat = || Ty::con("Nat");
            Ty::arrows(vec![nat(), nat()], nat())
        }
        "newIORef" | "readIORef" | "modifyIORef" => {
            let f = tc.fresh();
            let of = |ty| Ty::app(f, ty);
            let r = Ty::app(Ty::con("IORef"), a.clone());
            match b {
                "newIORef" => Ty::arrow(a, of(r)),
                "readIORef" => Ty::arrow(r, of(a)),
                _ => Ty::arrows(vec![r, Ty::arrow(a.clone(), a)], of(Ty::con("Unit"))),
            }
        }
        "newArray" | "readArray" | "writeArray" => {
            let f = tc.fresh();
            let of = |ty| Ty::app(f, ty);
            let array = Ty::app(Ty::con("IOArray"), a.clone());
            match b {
                "newArray" => Ty::arrow(int(), of(array)),
                "readArray" => Ty::arrows(vec![array, int()], of(Ty::app(Ty::con("Maybe"), a))),
                _ => Ty::arrows(vec![array, int(), a], of(bool_ty())),
            }
        }
        "newBuffer" => {
            let f = tc.fresh();
            let buffer = Ty::app(Ty::con("Maybe"), Ty::con("Buffer"));
            Ty::arrow(int(), Ty::app(f, buffer))
        }
        "setBits8" => Ty::arrows(
            vec![Ty::Undetermined, int(), Ty::con("Bits8")],
            io(Ty::con("Unit")),
        ),
        "getBits8" => Ty::arrows(vec![Ty::Undetermined, int()], io(Ty::con("Bits8"))),
        "sqrt"
        | "prim__doubleSqrt"
        | "floor"
        | "prim__doubleFloor"
        | "ceiling"
        | "prim__doubleCeiling" => Ty::arrow(Ty::con("Double"), Ty::con("Double")),
        "pow" | "prim__doublePow" => Ty::arrows(
            vec![Ty::con("Double"), Ty::con("Double")],
            Ty::con("Double"),
        ),
        "pi" => Ty::con("Double"),
        "++" => Ty::arrows(vec![a.clone(), a.clone()], a),
        "padLeft" => Ty::arrows(vec![Ty::con("Nat"), Ty::con("Char"), string()], string()),
        "intersperse" => {
            let list = Ty::app(Ty::con("List"), a.clone());
            Ty::arrows(vec![a, list.clone()], list)
        }
        "fromList" => {
            let n = tc.fresh();
            Ty::arrow(
                Ty::app(Ty::con("List"), a.clone()),
                Ty::apps(Ty::con("Vect"), vec![n, a]),
            )
        }
        "<>>" => {
            let list = Ty::app(Ty::con("List"), a.clone());
            let snoc = Ty::app(Ty::con("SnocList"), a);
            Ty::arrows(vec![snoc, list.clone()], list)
        }
        "on" => {
            let (b2, c) = (tc.fresh(), tc.fresh());
            Ty::arrows(
                vec![
                    Ty::arrows(vec![b2.clone(), b2.clone()], c.clone()),
                    Ty::arrow(a.clone(), b2),
                    a.clone(),
                    a,
                ],
                c,
            )
        }
        "cast" => {
            let to = tc.fresh();
            Ty::arrow(a, to)
        }
        "map" => {
            let b2 = tc.fresh();
            let f = tc.fresh();
            Ty::arrows(
                vec![Ty::arrow(a.clone(), b2.clone()), Ty::app(f.clone(), a)],
                Ty::app(f, b2),
            )
        }
        _ => Ty::Undetermined,
    }
}

fn is_vector(container: &Ty) -> bool {
    matches!(container, Ty::App(f, _) if **f == Ty::con("Vect"))
}

/// The length and the type of the elements, if `ty` is the type of a vector.
fn vector(s: &Subst, ty: &Ty) -> Option<(Ty, Ty)> {
    let ty = s.apply(ty);
    match ty.spine() {
        (Ty::Con(c), args) if c == "Vect" && args.len() == 2 => {
            Some((args[0].clone(), args[1].clone()))
        }
        _ => None,
    }
}

/// Whether the variable `name` occurs in `ty`.
fn mentions(ty: &Ty, name: &str) -> bool {
    let mut vars = Vec::new();
    ty.free_vars(&mut vars);
    vars.iter().any(|v| v == name)
}

/// Note the variables that stand in the types for the values of variables of `env`.
fn link(
    env: &mut Env,
    links: Vec<(String, String)>,
    local_ids: &BTreeMap<String, usize>,
    shown_ids: &mut BTreeMap<String, usize>,
) {
    for (x, shown) in links {
        if let Some(Local::Mono(ty) | Local::Dependent(ty, _)) = env.get(&x).cloned() {
            if let Some(&id) = local_ids.get(&x) {
                shown_ids.insert(shown.clone(), id);
            }
            env.insert(x, Local::Dependent(ty, Some(shown)));
        }
    }
}

const MAX_AUTO_DEPTH: usize = 50;

enum AutoRes {
    Zero,
    One(HoleValue, Subst),
    Many,
}

fn combine_auto(acc: &mut AutoRes, hv: HoleValue, s: Subst) -> bool {
    match acc {
        AutoRes::Zero => {
            *acc = AutoRes::One(hv, s);
            false
        }
        AutoRes::One(_, _) | AutoRes::Many => {
            *acc = AutoRes::Many;
            true
        }
    }
}

fn is_synthetic_auto_stub(d: &super::tables::DataInfo) -> bool {
    !d.name.contains('.')
        && matches!(
            d.name.as_str(),
            "Fin"
                | "LTE"
                | "NonEmpty"
                | "DPair"
                | "Exists"
                | "Dec"
                | "Reflects"
                | "Equal"
                | "File"
                | "IORes"
        )
        && d.ctors.iter().all(|c| c.sym == c.name)
}

fn lookup_auto_data<'a>(t: &'a Tables, head: &str) -> Option<&'a super::tables::DataInfo> {
    if let Some(d) = t.data_defs.get(head) {
        return (!is_synthetic_auto_stub(d)).then_some(d);
    }
    let short = head.rsplit('.').next().unwrap_or(head);
    let mut matches = t
        .data_defs
        .values()
        .filter(|d| !is_synthetic_auto_stub(d) && d.name.rsplit('.').next() == Some(short));
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

struct AutoCtorArg {
    implicit: bool,
    is_auto: bool,
    runtime: bool,
    dom: Ty,
    meta: Ty,
}

fn auto_search_rec(
    tc: &mut Tc,
    ty: &Ty,
    env: &Env,
    erased_locals: &BTreeSet<String>,
    local_ids: &BTreeMap<String, usize>,
    shown_ids: &BTreeMap<String, usize>,
    depth: usize,
) -> AutoRes {
    if depth >= MAX_AUTO_DEPTH {
        return AutoRes::Zero;
    }
    let target = normalize_ty(&tc.t, &tc.s.apply(ty));
    if target.has_undetermined() || matches!(target, Ty::Meta(_)) || hole::is_kind(&target) {
        return AutoRes::Zero;
    }
    if hole::is_equality(&target) {
        return AutoRes::One(HoleValue::Refl, tc.s.clone());
    }
    let mut acc = AutoRes::Zero;

    // 1. Unique local value in scope (respecting erasure).
    for (x, local) in env {
        if erased_locals.contains(x) {
            continue;
        }
        let (Local::Mono(t) | Local::Dependent(t, _)) = local else {
            continue;
        };
        let t_norm = normalize_ty(&tc.t, &tc.s.apply(t));
        if t_norm == Ty::Undetermined
            || matches!(t_norm, Ty::Meta(_))
            || hole::is_kind(&t_norm)
            || hole::is_equality(&t_norm)
        {
            continue;
        }
        let saved = tc.s.clone();
        let fits = unify(&mut tc.s, &t_norm, &target).is_ok();
        let unified = std::mem::replace(&mut tc.s, saved);
        if fits && combine_auto(&mut acc, HoleValue::Variable(x.clone()), unified) {
            return AutoRes::Many;
        }
    }
    if !matches!(acc, AutoRes::Zero) {
        return acc;
    }

    // 2. Constructors of `target`'s head type (recursive proof search up to depth 50).
    let (t_head, t_args) = target.spine();
    let target = if let (Ty::Con(s), [arg]) = (t_head, t_args.as_slice())
        && s.rsplit('.').next() == Some("So")
        && eval_const_bool(arg) == Some(true)
    {
        let true_ty = lookup_auto_data(&tc.t, s)
            .and_then(|d| d.ctors.first())
            .and_then(|c| tc.t.ctor_types.get(&c.sym))
            .and_then(|f| {
                let (_, res) = f.ty.spine();
                let _ = res;
                let mut cur = &f.ty;
                while let Ty::Pi { cod, .. } = cur {
                    cur = cod;
                }
                let (_, r_args) = cur.spine();
                r_args.first().map(|t| (*t).clone())
            })
            .unwrap_or_else(|| Ty::con("True"));
        Ty::app(Ty::Con(s.clone()), true_ty)
    } else {
        target
    };
    let Some(head) = target.head_con() else {
        return acc;
    };
    if let (Ty::Con(s), [arg]) = (target.spine().0, target.spine().1.as_slice())
        && s.rsplit('.').next() == Some("So")
        && eval_const_bool(arg) == Some(true)
        && lookup_auto_data(&tc.t, s).is_none()
        && combine_auto(
            &mut acc,
            HoleValue::Con {
                name: "Oh".to_owned(),
                args: Vec::new(),
            },
            tc.s.clone(),
        )
    {
        return AutoRes::Many;
    }
    if let (Ty::Con(s), [lhs, rhs]) = (target.spine().0, target.spine().1.as_slice())
        && let clean_s = s.trim_matches('`')
        && let short = clean_s.rsplit('.').next().unwrap_or(clean_s)
        && matches!(short, "LT" | "LTE")
        && lookup_auto_data(&tc.t, clean_s).is_none()
        && let (Some(a), Some(b)) = (const_nat_val(lhs), const_nat_val(rhs))
    {
        let (holds, steps) = if short == "LT" {
            (a < b, a + 1)
        } else {
            (a <= b, a)
        };
        if holds && steps < MAX_AUTO_DEPTH as u64 {
            let mut hv = HoleValue::Con {
                name: "LTEZero".to_owned(),
                args: Vec::new(),
            };
            for _ in 0..steps {
                hv = HoleValue::Con {
                    name: "LTESucc".to_owned(),
                    args: vec![hv],
                };
            }
            if combine_auto(&mut acc, hv, tc.s.clone()) {
                return AutoRes::Many;
            }
            return acc;
        }
        return AutoRes::Zero;
    }
    let Some(data) = lookup_auto_data(&tc.t, head).cloned() else {
        return acc;
    };
    for ctor in &data.ctors {
        let Some(f) = tc.t.ctor_types.get(&ctor.sym).cloned() else {
            continue;
        };
        if !f.constraints.is_empty() {
            continue;
        }
        let cimps =
            tc.t.ctor_implicits
                .get(&ctor.sym)
                .cloned()
                .unwrap_or_default();
        let saved_outer = tc.s.clone();
        let mut free = Vec::new();
        f.ty.free_vars(&mut free);
        let mut var_map: BTreeMap<String, Ty> =
            free.into_iter().map(|v| (v, tc.s.fresh())).collect();
        let mut cur = f.ty;
        let mut params = Vec::new();
        let mut imp_idx = 0usize;
        while let Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } = cur
        {
            let dom_inst = dom.subst_vars(&var_map);
            let meta = tc.s.fresh();
            let runtime = if implicit {
                implicits::is_eligible_implicit(name.as_deref(), quantity, &dom_inst)
            } else {
                quantity != Quantity::Zero
                    && !hole::is_kind(&dom_inst)
                    && !hole::is_equality(&dom_inst)
            };
            let is_auto = if implicit && runtime {
                let a = name.is_none()
                    || cimps
                        .get(imp_idx)
                        .is_some_and(|p| p.kind == ImplicitKind::Auto);
                imp_idx += 1;
                a
            } else {
                false
            };
            if let Some(n) = name {
                var_map.insert(n, meta.clone());
            }
            params.push(AutoCtorArg {
                implicit,
                is_auto,
                runtime,
                dom: dom_inst,
                meta,
            });
            cur = *cod;
        }
        let ret_inst = cur.subst_vars(&var_map);
        if !unify_idris_nat(&mut tc.s, &ret_inst, &target) {
            tc.s = saved_outer;
            continue;
        }
        let mut solved_vals: Vec<Option<HoleValue>> = vec![None; params.len()];
        let mut failed = false;
        let mut ambiguous = false;
        for (idx, p) in params.iter().enumerate() {
            if !p.runtime || (p.implicit && !p.is_auto) {
                continue;
            }
            let dom_now = normalize_ty(&tc.t, &tc.s.apply(&p.dom));
            let val_now = tc.s.apply(&p.meta);
            if !matches!(val_now, Ty::Meta(_))
                && let Some(hv) = hole::written_value(
                    &val_now,
                    tc.prim(&dom_now),
                    env,
                    erased_locals,
                    local_ids,
                    shown_ids,
                    &tc.t,
                )
            {
                solved_vals[idx] = Some(hv);
                continue;
            }
            match auto_search_rec(
                tc,
                &dom_now,
                env,
                erased_locals,
                local_ids,
                shown_ids,
                depth + 1,
            ) {
                AutoRes::Zero => {
                    failed = true;
                    break;
                }
                AutoRes::Many => {
                    ambiguous = true;
                    break;
                }
                AutoRes::One(hv, next_s) => {
                    tc.s = next_s;
                    solved_vals[idx] = Some(hv);
                }
            }
        }
        if ambiguous {
            tc.s = saved_outer;
            return AutoRes::Many;
        }
        if !failed {
            for (idx, p) in params.iter().enumerate() {
                if p.runtime && p.implicit && !p.is_auto {
                    let dom_now = normalize_ty(&tc.t, &tc.s.apply(&p.dom));
                    let val_now = tc.s.apply(&p.meta);
                    match hole::written_value(
                        &val_now,
                        tc.prim(&dom_now),
                        env,
                        erased_locals,
                        local_ids,
                        shown_ids,
                        &tc.t,
                    ) {
                        Some(hv) => solved_vals[idx] = Some(hv),
                        None => {
                            failed = true;
                            break;
                        }
                    }
                }
            }
        }
        if !failed {
            let mut runtime_args = Vec::new();
            for (p, v) in params.iter().zip(&solved_vals) {
                if p.runtime && p.implicit {
                    runtime_args.push(v.clone().unwrap());
                }
            }
            for (p, v) in params.iter().zip(&solved_vals) {
                if p.runtime && !p.implicit {
                    runtime_args.push(v.clone().unwrap());
                }
            }
            let unified_ctor = std::mem::replace(&mut tc.s, saved_outer);
            if combine_auto(
                &mut acc,
                HoleValue::Con {
                    name: ctor.sym.clone(),
                    args: runtime_args,
                },
                unified_ctor,
            ) {
                return AutoRes::Many;
            }
        } else {
            tc.s = saved_outer;
        }
    }
    acc
}

fn unify_idris_nat(s: &mut Subst, e: &Ty, a: &Ty) -> bool {
    let e = s.apply(e);
    let a = s.apply(a);
    let snap = s.clone();
    if unify(s, &e, &a).is_ok() {
        return true;
    }
    *s = snap.clone();
    fn is_s_of(t: &Ty) -> Option<&Ty> {
        match t {
            Ty::App(f, inner) if matches!(f.as_ref(), Ty::Con(c) if c.rsplit('.').next() == Some("S")) => {
                Some(inner.as_ref())
            }
            _ => None,
        }
    }
    let is_z = |t: &Ty| matches!(t, Ty::Con(c) if c.rsplit('.').next() == Some("Z"));
    let int_val = |t: &Ty| match t {
        Ty::Lit(Literal::Int(n)) => Some(*n),
        _ => None,
    };
    if let Some((inner, n)) = is_s_of(&e)
        .zip(int_val(&a))
        .or_else(|| is_s_of(&a).zip(int_val(&e)))
        && n > 0
    {
        return unify_idris_nat(s, inner, &Ty::Lit(Literal::Int(n - 1)));
    }
    if (is_z(&e) && matches!(a, Ty::Lit(Literal::Int(0))))
        || (is_z(&a) && matches!(e, Ty::Lit(Literal::Int(0))))
    {
        return true;
    }
    match (&e, &a) {
        (Ty::App(f1, a1), Ty::App(f2, a2))
            if unify_idris_nat(s, f1, f2) && unify_idris_nat(s, a1, a2) =>
        {
            return true;
        }
        (
            Ty::Pi {
                implicit: i1,
                dom: d1,
                cod: c1,
                ..
            },
            Ty::Pi {
                implicit: i2,
                dom: d2,
                cod: c2,
                ..
            },
        ) if i1 == i2 && unify_idris_nat(s, d1, d2) && unify_idris_nat(s, c1, c2) => {
            return true;
        }
        _ => {}
    }
    *s = snap;
    false
}

fn const_nat_val(ty: &Ty) -> Option<u64> {
    match ty {
        Ty::Lit(Literal::Int(n)) if *n >= 0 => u64::try_from(*n).ok(),
        Ty::Con(c) if c.rsplit('.').next() == Some("Z") => Some(0),
        Ty::App(s, inner) if matches!(s.as_ref(), Ty::Con(c) if c.rsplit('.').next() == Some("S")) => {
            const_nat_val(inner)?.checked_add(1)
        }
        _ => None,
    }
}

fn eval_const_bool(ty: &Ty) -> Option<bool> {
    fn is_named_sym(ty: &Ty, short: &str) -> bool {
        match ty {
            Ty::Con(c) | Ty::Var(c) => c.rsplit('.').next() == Some(short),
            _ => false,
        }
    }
    fn const_int(ty: &Ty) -> Option<i64> {
        match ty {
            Ty::Lit(Literal::Int(n)) => Some(*n),
            _ => None,
        }
    }
    let (head, args) = ty.spine();
    match (head, args.as_slice()) {
        (head, []) if is_named_sym(head, "True") => Some(true),
        (head, []) if is_named_sym(head, "False") => Some(false),
        (head, [arg]) if is_named_sym(head, "not") => eval_const_bool(arg).map(|b| !b),
        (head, [l, r]) if is_named_sym(head, "&&") => {
            Some(eval_const_bool(l)? && eval_const_bool(r)?)
        }
        (head, [l, r]) if is_named_sym(head, "||") => {
            Some(eval_const_bool(l)? || eval_const_bool(r)?)
        }
        (head, [l, r]) if is_named_sym(head, "==") => {
            if let (Some(a), Some(b)) = (const_int(l), const_int(r)) {
                Some(a == b)
            } else {
                Some(eval_const_bool(l)? == eval_const_bool(r)?)
            }
        }
        (head, [l, r]) if is_named_sym(head, "/=") => {
            if let (Some(a), Some(b)) = (const_int(l), const_int(r)) {
                Some(a != b)
            } else {
                Some(eval_const_bool(l)? != eval_const_bool(r)?)
            }
        }
        (head, [l, r]) if is_named_sym(head, "<") => Some(const_int(l)? < const_int(r)?),
        (head, [l, r]) if is_named_sym(head, "<=") => Some(const_int(l)? <= const_int(r)?),
        (head, [l, r]) if is_named_sym(head, ">") => Some(const_int(l)? > const_int(r)?),
        (head, [l, r]) if is_named_sym(head, ">=") => Some(const_int(l)? >= const_int(r)?),
        _ => None,
    }
}

/// Auto search (locals + constructors up to depth 50) succeeding iff a unique solution exists (ADR 0336).
fn auto_search(
    tc: &mut Tc,
    ty: &Ty,
    env: &Env,
    erased_locals: &BTreeSet<String>,
    local_ids: &BTreeMap<String, usize>,
    shown_ids: &BTreeMap<String, usize>,
) -> Option<HoleValue> {
    match auto_search_rec(tc, ty, env, erased_locals, local_ids, shown_ids, 0) {
        AutoRes::One(hv, next_s) => {
            tc.s = next_s;
            Some(hv)
        }
        AutoRes::Zero | AutoRes::Many => None,
    }
}

impl Pending {
    /// Whether this decides types, and not only how the lowering reads them.
    fn is_structural(&self) -> bool {
        matches!(
            self,
            Pending::Field { .. }
                | Pending::Update { .. }
                | Pending::DPair { .. }
                | Pending::Part { .. }
        )
    }
}

/// The types of the parts of `ty`, if it is known to be a dependent pair, whose first part has the
/// value `value`.
fn dpair_types(tc: &Tc, ty: &Ty, value: &Ty) -> Option<(Ty, Ty)> {
    let ty = normalize_ty(&tc.t, &tc.s.apply(ty));
    match ty.spine() {
        (Ty::Con(c), args) if c == "DPair" => match args[..] {
            [a, b] => Some((a.clone(), forget_applied(&open(b, value)))),
            _ => None,
        },
        _ => None,
    }
}

/// The record among the candidates for `fields` that `arg` has, or the only candidate.
fn choose_record(tc: &Tc, arg: &Ty, fields: &[String], has_postfix: bool) -> Option<String> {
    let has_all = |r: &str| {
        tc.t.records
            .get(r)
            .is_some_and(|ri| fields.iter().all(|f| ri.field_index(f).is_some()))
    };
    if let Some(h) = tc.s.apply(arg).head_con()
        && has_all(h)
    {
        return Some(h.to_owned());
    }
    let cands: Vec<&String> =
        tc.t.fields
            .get(fields.first()?)?
            .iter()
            .filter(|r| has_all(r))
            .collect();
    match (cands.as_slice(), tc.s.apply(arg)) {
        ([only], t)
            if !matches!(
                t.head_con(),
                Some(h)
                    if (tc.t.records.contains_key(h)
                        || (has_postfix && !h.starts_with("%fn:")))
                        && h != *only
            ) =>
        {
            Some((*only).clone())
        }
        _ => None,
    }
}

const MAX_NORMALIZE_STEPS: usize = 64;

struct NormState {
    budget: usize,
    active: BTreeSet<String>,
}

impl NormState {
    fn new() -> Self {
        Self {
            budget: MAX_NORMALIZE_STEPS,
            active: BTreeSet::new(),
        }
    }
}

fn fresh_binder_name(base: &str, avoid: &BTreeSet<String>) -> String {
    (0usize..)
        .map(|i| format!("{base}${i}"))
        .find(|cand| !avoid.contains(cand))
        .unwrap_or_else(|| format!("{base}$fresh"))
}

fn collect_binders(ty: &Ty, out: &mut BTreeSet<String>) {
    match ty {
        Ty::App(f, a) => {
            collect_binders(f, out);
            collect_binders(a, out);
        }
        Ty::Pi { name, dom, cod, .. } => {
            if let Some(n) = name {
                out.insert(n.clone());
            }
            collect_binders(dom, out);
            collect_binders(cod, out);
        }
        _ => {}
    }
}

/// Capture-avoiding parallel variable substitution for alias expansion (ADR 0457 I1).
fn subst_vars_avoiding_capture(ty: &Ty, map: &BTreeMap<String, Ty>) -> Ty {
    if map.is_empty() {
        return ty.clone();
    }
    match ty {
        Ty::Var(v) => map.get(v).cloned().unwrap_or_else(|| ty.clone()),
        Ty::App(f, a) => Ty::app(
            subst_vars_avoiding_capture(f, map),
            subst_vars_avoiding_capture(a, map),
        ),
        Ty::Pi {
            name,
            implicit,
            quantity,
            dom,
            cod,
        } => {
            let dom = subst_vars_avoiding_capture(dom, map);
            let (new_name, new_cod) = match name {
                None => (None, subst_vars_avoiding_capture(cod, map)),
                Some(n) => {
                    let mut inner = map.clone();
                    inner.remove(n);
                    let mut rhs_free = Vec::new();
                    for rhs in inner.values() {
                        rhs.free_vars(&mut rhs_free);
                    }
                    if rhs_free.contains(n) {
                        let mut avoid: BTreeSet<String> = rhs_free.into_iter().collect();
                        let mut cod_free = Vec::new();
                        cod.free_vars(&mut cod_free);
                        avoid.extend(cod_free);
                        avoid.extend(inner.keys().cloned());
                        collect_binders(cod, &mut avoid);
                        let fresh = fresh_binder_name(n, &avoid);
                        inner.insert(n.clone(), Ty::Var(fresh.clone()));
                        (Some(fresh), subst_vars_avoiding_capture(cod, &inner))
                    } else {
                        (Some(n.clone()), subst_vars_avoiding_capture(cod, &inner))
                    }
                }
            };
            Ty::Pi {
                name: new_name,
                implicit: *implicit,
                quantity: *quantity,
                dom: Box::new(dom),
                cod: Box::new(new_cod),
            }
        }
        other => other.clone(),
    }
}

pub(super) fn normalize_ty(t: &Tables, ty: &Ty) -> Ty {
    let mut state = NormState::new();
    normalize_ty_with(t, ty, &mut state)
}

fn normalize_ty_with(t: &Tables, ty: &Ty, state: &mut NormState) -> Ty {
    if state.budget == 0 {
        return ty.clone();
    }
    let (head, args) = ty.spine();
    let norm_args: Vec<Ty> = args
        .iter()
        .map(|a| normalize_ty_with(t, a, state))
        .collect();
    if let Ty::Con(name) = head {
        let short = name.rsplit('.').next().unwrap_or(name.as_str());
        if let Some(def) = t.lookup_type_def_by_canonical(name)
            && let Some(body) = &def.body_ty
        {
            if norm_args.len() >= def.params.len() {
                if state.active.contains(name) || state.budget == 0 {
                    return Ty::apps(Ty::Con(name.clone()), norm_args);
                }
                state.budget -= 1;
                state.active.insert(name.clone());
                let (bound_args, residual) = norm_args.split_at(def.params.len());
                let map: BTreeMap<String, Ty> = def
                    .params
                    .iter()
                    .cloned()
                    .zip(bound_args.iter().cloned())
                    .collect();
                let substituted = subst_vars_avoiding_capture(body, &map);
                let applied = Ty::apps(substituted, residual.to_vec());
                let result = normalize_ty_with(t, &applied, state);
                state.active.remove(name);
                return result;
            }
            return Ty::apps(Ty::Con(name.clone()), norm_args);
        }
        if norm_args.is_empty()
            && let Some(def) = t.lookup_type_list_def_by_canonical(name)
            && let Some(body) = &def.body_ty
        {
            if state.active.contains(name) || state.budget == 0 {
                return Ty::Con(name.clone());
            }
            state.budget -= 1;
            state.active.insert(name.clone());
            let result = normalize_ty_with(t, body, state);
            state.active.remove(name);
            return result;
        }
        if name == super::tables::PRELUDE_ID && !norm_args.is_empty() {
            let arg0 = &norm_args[0];
            if state.budget > 0 && !arg0.has_metas() && !arg0.has_undetermined() {
                state.budget -= 1;
                let applied = Ty::apps(arg0.clone(), norm_args[1..].to_vec());
                return normalize_ty_with(t, &applied, state);
            }
            return Ty::apps(Ty::Con(name.clone()), norm_args);
        }
        if short == "Not" && norm_args.len() == 1 {
            return Ty::arrow(norm_args[0].clone(), Ty::con("Void"));
        }
        if short == "PrimIO"
            && norm_args.len() == 1
            && !t.type_defs.keys().any(|(_, n)| n == "PrimIO")
        {
            return Ty::arrow(
                Ty::Undetermined,
                Ty::app(Ty::con("IORes"), norm_args[0].clone()),
            );
        }
    }
    match ty {
        Ty::App(_, _) => Ty::apps(normalize_ty_with(t, head, state), norm_args),
        Ty::Pi {
            implicit,
            quantity,
            name,
            dom,
            cod,
        } => Ty::Pi {
            implicit: *implicit,
            quantity: *quantity,
            name: name.clone(),
            dom: Box::new(normalize_ty_with(t, dom, state)),
            cod: Box::new(normalize_ty_with(t, cod, state)),
        },
        _ => ty.clone(),
    }
}

fn is_canonical_sensitive(t: &Tables, name: &str) -> bool {
    name == super::tables::PRELUDE_ID
        || t.lookup_type_def_by_canonical(name).is_some()
        || t.lookup_type_list_def_by_canonical(name).is_some()
}

fn same_shape_ignoring_qual(t: &Tables, a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (Ty::Con(x), Ty::Con(y)) => {
            if is_canonical_sensitive(t, x) || is_canonical_sensitive(t, y) {
                return x == y;
            }
            let sx = x.rsplit('.').next().unwrap_or(x);
            let sy = y.rsplit('.').next().unwrap_or(y);
            sx == sy
        }
        (Ty::App(f1, a1), Ty::App(f2, a2)) => {
            same_shape_ignoring_qual(t, f1, f2) && same_shape_ignoring_qual(t, a1, a2)
        }
        (
            Ty::Pi {
                implicit: i1,
                dom: d1,
                cod: c1,
                ..
            },
            Ty::Pi {
                implicit: i2,
                dom: d2,
                cod: c2,
                ..
            },
        ) => i1 == i2 && same_shape_ignoring_qual(t, d1, d2) && same_shape_ignoring_qual(t, c1, c2),
        (Ty::Var(x), Ty::Var(y)) => x == y,
        (Ty::Meta(x), Ty::Meta(y)) => x == y,
        (Ty::Undetermined, _) | (_, Ty::Undetermined) => true,
        _ => false,
    }
}

fn refine_gadt_branch(s: &mut Subst, expected: &Ty, actual: &Ty) -> Option<BranchRefinement> {
    if unify(s, expected, actual).is_ok() {
        return Some(BranchRefinement::default());
    }
    let e = s.apply(expected);
    let a = s.apply(actual);
    let (eh, eargs) = e.spine();
    let (ah, aargs) = a.spine();
    if let (Ty::Con(ec), Ty::Con(ac)) = (eh, ah) {
        let es = ec.rsplit('.').next().unwrap_or(ec);
        let as_ = ac.rsplit('.').next().unwrap_or(ac);
        if es == as_ && eargs.len() == aargs.len() {
            let mut refinement = BranchRefinement::default();
            for (ea, aa) in eargs.iter().zip(aargs.iter()) {
                if unify(s, ea, aa).is_err()
                    && let Ty::Meta(m) = s.apply(ea)
                {
                    refinement.subst.insert(m as usize, (*aa).clone());
                }
            }
            return Some(refinement);
        }
    }
    None
}

fn is_eq_compatible(a: &Ty, b: &Ty) -> bool {
    let eq_name = |t: &Ty| match t.head_con() {
        Some(c) => {
            let s = c.rsplit('.').next().unwrap_or(c);
            matches!(s, "Equal" | "=" | "===" | "~=~")
        }
        None => false,
    };
    if eq_name(a) && eq_name(b) {
        return true;
    }
    match (a, b) {
        (Ty::App(f1, a1), Ty::App(f2, a2)) => is_eq_compatible(f1, f2) && is_eq_compatible(a1, a2),
        _ => false,
    }
}

fn unify_matching_args(s: &mut Subst, e: &Ty, a: &Ty) {
    let (Ty::Con(ec), ea) = e.spine() else {
        return;
    };
    let (Ty::Con(ac), aa) = a.spine() else {
        return;
    };
    let e_short = ec.rsplit('.').next().unwrap_or(ec);
    let a_short = ac.rsplit('.').next().unwrap_or(ac);
    if e_short != a_short || ea.len() != aa.len() {
        return;
    }
    for (ei, ai) in ea.into_iter().zip(aa) {
        let ei = s.apply(ei);
        let ai = s.apply(ai);
        let snap = s.clone();
        if unify(s, &ei, &ai).is_err() {
            *s = snap;
            unify_matching_args(s, &ei, &ai);
        }
    }
}

fn same_head_con(a: &Ty, b: &Ty) -> bool {
    if let (Some(c1), Some(c2)) = (a.head_con(), b.head_con()) {
        let s1 = c1.rsplit('.').next().unwrap_or(c1);
        let s2 = c2.rsplit('.').next().unwrap_or(c2);
        return s1 == s2;
    }
    match (a, b) {
        (Ty::App(f1, a1), Ty::App(f2, a2)) => same_head_con(f1, f2) || same_head_con(a1, a2),
        _ => false,
    }
}

fn is_stdlib_overloaded_pair(e: &Ty, a: &Ty) -> bool {
    let seq_like = |t: &Ty| match t.head_con() {
        Some(c) => {
            let s = c.rsplit('.').next().unwrap_or(c);
            matches!(
                s,
                "List"
                    | "List1"
                    | "Colist"
                    | "Colist1"
                    | "LazyList"
                    | "SnocList"
                    | "Stream"
                    | "Vect"
                    | "All"
                    | "Any"
                    | "AsList"
                    | "FastDerivation"
                    | "Step"
                    | "SortedSet"
                    | "SortedMap"
                    | "App"
                    | "IO"
                    | "Nat"
                    | "Fin"
                    | "AtIndex"
                    | "HasLength"
                    | "FC"
                    | "TTImp"
                    | "Pointwise"
                    | "Elem"
                    | "UnionT"
                    | "View"
                    | "Divides"
                    | "Tree"
                    | "App1Res"
                    | "IsJust"
                    | "IsSucc"
                    | "IsYes"
                    | "So"
                    | "Char"
                    | "String"
                    | "Maybe"
                    | "Either"
                    | "Pair"
                    | "LTE"
                    | "Interleaving"
                    | "."
            )
        }
        None => matches!(t, Ty::Con(_) | Ty::App(_, _) | Ty::Meta(_) | Ty::Var(_)),
    };
    let is_pi_mismatch = matches!((e, a), (Ty::Pi { .. }, _) | (_, Ty::Pi { .. }));
    is_pi_mismatch || (seq_like(e) && seq_like(a))
}

fn is_type_op(name: &str) -> bool {
    !matches!(name, "=" | "===" | "~=~" | "::")
        && name
            .chars()
            .any(|c| !c.is_ascii_alphanumeric() && c != '.' && c != '_' && c != '-')
}

fn has_unevaluated_type(ty: &Ty) -> bool {
    match ty {
        Ty::Con(c) => c.starts_with("%fn:") || is_type_op(c),
        Ty::App(f, a) => {
            matches!(f.spine().0, Ty::Var(_)) || has_unevaluated_type(f) || has_unevaluated_type(a)
        }
        Ty::Pi { dom, cod, .. } => has_unevaluated_type(dom) || has_unevaluated_type(cod),
        _ => false,
    }
}

/// Extract `(arg_ty, ret_ty)` iff `ty` has exactly one explicit runtime (non-zero, non-implicit)
/// parameter (ADR 0449).
fn single_runtime_arg_fn(ty: &Ty) -> Option<(Ty, Ty)> {
    let mut cur = ty;
    let mut runtime_arg = None;
    while let Ty::Pi {
        implicit,
        quantity,
        dom,
        cod,
        ..
    } = cur
    {
        if !implicit && *quantity != Quantity::Zero {
            if runtime_arg.is_some() {
                return None;
            }
            runtime_arg = Some((**dom).clone());
        }
        cur = cod;
    }
    runtime_arg.map(|a| (a, cur.clone()))
}

fn match_type_pattern(pat: &Ty, ty: &Ty, binds: &mut BTreeMap<String, Ty>) -> bool {
    match (pat, ty) {
        (Ty::Var(v), _) => match binds.get(v) {
            Some(prev) => prev == ty,
            None => {
                binds.insert(v.clone(), ty.clone());
                true
            }
        },
        (Ty::Con(a), Ty::Con(b)) => a == b,
        (Ty::Lit(a), Ty::Lit(b)) => a == b,
        (Ty::App(pf, pa), Ty::App(tf, ta)) => {
            match_type_pattern(pf, tf, binds) && match_type_pattern(pa, ta, binds)
        }
        _ => false,
    }
}

struct NullaryListCtors {
    nil: (String, u32),
    cons: (String, u32),
    elem_ty: Ty,
}

fn has_cons_con(ty: &Ty) -> bool {
    match ty {
        Ty::Con(c) => c == "::",
        Ty::App(f, a) => has_cons_con(f) || has_cons_con(a),
        Ty::Pi { dom, cod, .. } => has_cons_con(dom) || has_cons_con(cod),
        _ => false,
    }
}

fn has_var(ty: &Ty) -> bool {
    match ty {
        Ty::Var(_) => true,
        Ty::App(f, a) => has_var(f) || has_var(a),
        Ty::Pi { dom, cod, .. } => has_var(dom) || has_var(cod),
        _ => false,
    }
}

#[cfg(test)]
mod adr0457_unit_tests {
    use super::*;
    use crate::lower::tables::{PRELUDE_ID, TypeDef};

    #[test]
    fn capture_avoiding_subst_renames_shadowing_binder() {
        // `(x : Type) -> a -> x` with `a := Var("x")` must rename binder `x` so argument `x` stays free.
        let body = Ty::Pi {
            name: Some("x".to_owned()),
            implicit: false,
            quantity: Quantity::Many,
            dom: Box::new(Ty::con("Type")),
            cod: Box::new(Ty::arrow(Ty::var("a"), Ty::var("x"))),
        };
        let map = BTreeMap::from([("a".to_owned(), Ty::var("x"))]);
        let res = subst_vars_avoiding_capture(&body, &map);
        match res {
            Ty::Pi {
                name: Some(binder),
                cod,
                ..
            } => {
                assert_ne!(binder, "x", "binder must be alpha-renamed to avoid capture");
                match *cod {
                    Ty::Pi { dom, cod, .. } => {
                        assert_eq!(*dom, Ty::var("x"), "free arg variable must stay `x`");
                        assert_eq!(
                            *cod,
                            Ty::var(&binder),
                            "bound occurrence must follow rename"
                        );
                    }
                    other => panic!("unexpected inner codomain: {other}"),
                }
            }
            other => panic!("unexpected result: {other}"),
        }
    }

    #[test]
    fn normalize_keeps_under_applied_and_applies_residual_args_in_order() {
        let mut t = Tables::default();
        t.type_defs.insert(
            (ModulePath::from_dotted("Main"), "PairAlias".to_owned()),
            TypeDef {
                params: vec!["a".to_owned(), "b".to_owned()],
                body: None,
                body_ty: Some(Ty::apps(Ty::con("Pair"), vec![Ty::var("b"), Ty::var("a")])),
                ns: ModulePath::from_dotted("Main"),
            },
        );
        t.type_defs.insert(
            (ModulePath::from_dotted("Main"), "PointFree".to_owned()),
            TypeDef {
                params: vec![],
                body: None,
                body_ty: Some(Ty::con("Either")),
                ns: ModulePath::from_dotted("Main"),
            },
        );
        // Under-applied alias is preserved unexpanded.
        let under = Ty::app(Ty::con("Main.PairAlias"), Ty::con("Bool"));
        assert_eq!(normalize_ty(&t, &under), under);
        // Point-free alias preserves residual argument order.
        let over = Ty::apps(
            Ty::con("Main.PointFree"),
            vec![Ty::con("Bool"), Ty::con("Nat")],
        );
        assert_eq!(
            normalize_ty(&t, &over),
            Ty::apps(Ty::con("Either"), vec![Ty::con("Bool"), Ty::con("Nat")])
        );
        // Bound args + residual args in order.
        let mixed = Ty::apps(
            Ty::con("Main.PairAlias"),
            vec![Ty::con("Bool"), Ty::con("Nat"), Ty::con("String")],
        );
        assert_eq!(
            normalize_ty(&t, &mixed),
            Ty::apps(
                Ty::con("Pair"),
                vec![Ty::con("Nat"), Ty::con("Bool"), Ty::con("String")]
            )
        );
    }

    #[test]
    fn normalize_stops_on_cycle_and_budget_exhaustion() {
        let mut t = Tables::default();
        t.type_defs.insert(
            (ModulePath::from_dotted("Main"), "A".to_owned()),
            TypeDef {
                params: vec![],
                body: None,
                body_ty: Some(Ty::con("Main.B")),
                ns: ModulePath::from_dotted("Main"),
            },
        );
        t.type_defs.insert(
            (ModulePath::from_dotted("Main"), "B".to_owned()),
            TypeDef {
                params: vec![],
                body: None,
                body_ty: Some(Ty::con("Main.A")),
                ns: ModulePath::from_dotted("Main"),
            },
        );
        assert_eq!(normalize_ty(&t, &Ty::con("Main.A")), Ty::con("Main.A"));

        let mut chain = Tables::default();
        let depth = MAX_NORMALIZE_STEPS + 5;
        for i in 0..depth {
            let next = if i + 1 == depth {
                "Bool".to_owned()
            } else {
                format!("Main.C{}", i + 1)
            };
            chain.type_defs.insert(
                (ModulePath::from_dotted("Main"), format!("C{i}")),
                TypeDef {
                    params: vec![],
                    body: None,
                    body_ty: Some(Ty::con(&next)),
                    ns: ModulePath::from_dotted("Main"),
                },
            );
        }
        let res = normalize_ty(&chain, &Ty::con("Main.C0"));
        assert_eq!(res, Ty::con(&format!("Main.C{MAX_NORMALIZE_STEPS}")));
    }

    #[test]
    fn normalize_reduces_only_determined_prelude_id_and_allows_nested_user_id() {
        let mut t = Tables::default();
        t.type_defs.insert(
            (ModulePath::from_dotted("Main"), "Id".to_owned()),
            TypeDef {
                params: vec!["x".to_owned()],
                body: None,
                body_ty: Some(Ty::var("x")),
                ns: ModulePath::from_dotted("Main"),
            },
        );
        // Nested alias application `Id (Id Bool)` reduces to `Bool`.
        let nested = Ty::app(
            Ty::con("Main.Id"),
            Ty::app(Ty::con("Main.Id"), Ty::con("Bool")),
        );
        assert_eq!(normalize_ty(&t, &nested), Ty::con("Bool"));
        // Determined `Prelude.id Bool` reduces to `Bool`.
        assert_eq!(
            normalize_ty(&t, &Ty::app(Ty::con(PRELUDE_ID), Ty::con("Bool"))),
            Ty::con("Bool")
        );
        // Undetermined meta `Prelude.id ?0` stays unreduced.
        let meta_id = Ty::app(Ty::con(PRELUDE_ID), Ty::Meta(0));
        assert_eq!(normalize_ty(&t, &meta_id), meta_id);
        // Unresolved `Unknown.id Bool` stays unreduced.
        let unknown_id = Ty::app(Ty::con("Unknown.id"), Ty::con("Bool"));
        assert_eq!(normalize_ty(&t, &unknown_id), unknown_id);
    }
}
