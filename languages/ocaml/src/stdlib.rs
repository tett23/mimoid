//! The OCaml standard library compiled from the embedded OCaml sources (ADR 0064).
//!
//! The sources of ocaml/ocaml `5.5.2` (`stdlib/`, GNU LGPL 2.1 with the OCaml linking
//! exception, see `languages/ocaml/lib/NOTICE`) are embedded in the executable. A program gets
//! the modules it names, transitively, and `Stdlib`, which every module opens implicitly; a
//! module an input defines is taken from the input instead (`I4`). A library module is parsed
//! once per process, when a program first needs it.

use mimoid_lang_common::names::{ModuleInterface, ModulePath, NameEnv};
use mimoid_lang_common::peghs::CstNode;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

/// Minimal `Format` module for mimoid (ADR 0089).
/// Formatting functions with static `format4` strings (`fprintf`, `printf`, `eprintf`, `sprintf`,
/// `asprintf`, `ksprintf`, `kasprintf`) are lowered by name in `lower_builtin_call`.
const FORMAT_ML: &str = r#"
type formatter = Std | Err | Str

type _fmt_eff =
  | Fmt_append of string
  | Fmt_flush

let std_formatter = Std
let err_formatter = Err
let str_formatter = Str

let flush_str_formatter () = perform Fmt_flush

let _pp_str s = perform (Fmt_append s)

let pp_print_string ppf s =
  match ppf with
  | Str -> _pp_str s
  | Std -> print_string s
  | Err -> print_string s

let pp_print_int ppf n = pp_print_string ppf (string_of_int n)
let pp_print_float ppf f = pp_print_string ppf (string_of_int (int_of_float f))
let pp_print_char ppf c = pp_print_string ppf (String.make 1 c)
let pp_print_bool ppf b = pp_print_string ppf (if b then "true" else "false")
let pp_print_newline ppf () = pp_print_string ppf "\n"
let pp_print_space ppf () = pp_print_string ppf " "
let pp_force_newline ppf () = pp_print_string ppf "\n"

let rec _pp_print_list_sep pp_sep pp_v ppf xs =
  match xs with
  | [] -> ()
  | [v] -> pp_v ppf v
  | v :: vs ->
    pp_v ppf v;
    pp_sep ppf ();
    _pp_print_list_sep pp_sep pp_v ppf vs

let rec pp_print_list pp_v ppf xs =
  match xs with
  | [] -> ()
  | v :: vs ->
    pp_v ppf v;
    pp_print_list pp_v ppf vs
"#;

/// The embedded modules: the module name and the source.
pub(crate) const EMBEDDED: &[(&str, &str)] = &[
    ("Arg", include_str!("../lib/stdlib/arg.ml")),
    ("Array", include_str!("../lib/stdlib/array.ml")),
    ("ArrayLabels", include_str!("../lib/stdlib/arrayLabels.ml")),
    ("Atomic", include_str!("../lib/stdlib/atomic.ml")),
    ("Bigarray", include_str!("../lib/stdlib/bigarray.ml")),
    ("Bool", include_str!("../lib/stdlib/bool.ml")),
    ("Buffer", include_str!("../lib/stdlib/buffer.ml")),
    ("Bytes", include_str!("../lib/stdlib/bytes.ml")),
    ("BytesLabels", include_str!("../lib/stdlib/bytesLabels.ml")),
    ("Callback", include_str!("../lib/stdlib/callback.ml")),
    (
        "CamlinternalFormatBasics",
        include_str!("../lib/stdlib/camlinternalFormatBasics.ml"),
    ),
    (
        "CamlinternalLazy",
        include_str!("../lib/stdlib/camlinternalLazy.ml"),
    ),
    ("Char", include_str!("../lib/stdlib/char.ml")),
    ("Complex", include_str!("../lib/stdlib/complex.ml")),
    ("Condition", include_str!("../lib/stdlib/condition.ml")),
    ("Digest", include_str!("../lib/stdlib/digest.ml")),
    ("Domain", include_str!("../lib/stdlib/domain.ml")),
    ("Either", include_str!("../lib/stdlib/either.ml")),
    ("Ephemeron", include_str!("../lib/stdlib/ephemeron.ml")),
    ("Filename", include_str!("../lib/stdlib/filename.ml")),
    ("Float", include_str!("../lib/stdlib/float.ml")),
    ("Format", FORMAT_ML),
    ("Fun", include_str!("../lib/stdlib/fun.ml")),
    ("Gc", include_str!("../lib/stdlib/gc.ml")),
    ("Hashtbl", include_str!("../lib/stdlib/hashtbl.ml")),
    ("Iarray", include_str!("../lib/stdlib/iarray.ml")),
    ("In_channel", include_str!("../lib/stdlib/in_channel.ml")),
    ("Int", include_str!("../lib/stdlib/int.ml")),
    ("Int32", include_str!("../lib/stdlib/int32.ml")),
    ("Int64", include_str!("../lib/stdlib/int64.ml")),
    ("Lazy", include_str!("../lib/stdlib/lazy.ml")),
    ("Lexing", include_str!("../lib/stdlib/lexing.ml")),
    ("List", include_str!("../lib/stdlib/list.ml")),
    ("ListLabels", include_str!("../lib/stdlib/listLabels.ml")),
    ("Map", include_str!("../lib/stdlib/map.ml")),
    ("Marshal", include_str!("../lib/stdlib/marshal.ml")),
    ("MoreLabels", include_str!("../lib/stdlib/moreLabels.ml")),
    ("Mutex", include_str!("../lib/stdlib/mutex.ml")),
    ("Nativeint", include_str!("../lib/stdlib/nativeint.ml")),
    ("Obj", include_str!("../lib/stdlib/obj.ml")),
    ("Option", include_str!("../lib/stdlib/option.ml")),
    ("Out_channel", include_str!("../lib/stdlib/out_channel.ml")),
    ("Pair", include_str!("../lib/stdlib/pair.ml")),
    ("Parsing", include_str!("../lib/stdlib/parsing.ml")),
    ("Printexc", include_str!("../lib/stdlib/printexc.ml")),
    ("Queue", include_str!("../lib/stdlib/queue.ml")),
    ("Random", include_str!("../lib/stdlib/random.ml")),
    ("Repr", include_str!("../lib/stdlib/repr.ml")),
    ("Result", include_str!("../lib/stdlib/result.ml")),
    ("Seq", include_str!("../lib/stdlib/seq.ml")),
    ("Set", include_str!("../lib/stdlib/set.ml")),
    ("Stack", include_str!("../lib/stdlib/stack.ml")),
    ("StdLabels", include_str!("../lib/stdlib/stdLabels.ml")),
    ("Stdlib", include_str!("../lib/stdlib/stdlib.ml")),
    ("String", include_str!("../lib/stdlib/string.ml")),
    (
        "StringLabels",
        include_str!("../lib/stdlib/stringLabels.ml"),
    ),
    ("Sys", include_str!("../lib/stdlib/sys.ml")),
    ("Type", include_str!("../lib/stdlib/type.ml")),
    ("Uchar", include_str!("../lib/stdlib/uchar.ml")),
    ("Unit", include_str!("../lib/stdlib/unit.ml")),
    ("Weak", include_str!("../lib/stdlib/weak.ml")),
];

/// The module every module opens implicitly.
pub(crate) const STDLIB: &str = "Stdlib";

/// The input index the names of library module `i` are generated with.
pub(crate) fn input_index(i: usize) -> usize {
    10_000 + i
}

/// Whether `input_index` belongs to a library module.
pub(crate) fn is_library_index(input_index: usize) -> bool {
    input_index >= 10_000
}

/// One parsed library module.
pub(crate) struct LibModule {
    pub(crate) index: usize,
    pub(crate) path: ModulePath,
    pub(crate) file: String,
    pub(crate) cst: CstNode,
    pub(crate) iface: ModuleInterface,
    /// The `external`s of the module and its nested modules, by symbol.
    pub(crate) externs: Vec<(String, crate::lower::ExternInfo)>,
}

type Slot = OnceLock<Result<LibModule, String>>;

fn slots() -> &'static [Slot] {
    static SLOTS: OnceLock<Vec<Slot>> = OnceLock::new();
    SLOTS.get_or_init(|| EMBEDDED.iter().map(|_| OnceLock::new()).collect())
}

/// The index of the embedded module named `name`.
pub(crate) fn find_name(name: &str) -> Option<usize> {
    EMBEDDED.iter().position(|(p, _)| *p == name)
}

/// The index of the embedded module `path` (a top-level module).
pub(crate) fn find(path: &ModulePath) -> Option<usize> {
    match path.0.as_slice() {
        [name] => find_name(name),
        _ => None,
    }
}

/// The file name of library module `i`, as errors name it.
fn file_name(i: usize) -> String {
    let name = EMBEDDED[i].0;
    let mut chars = name.chars();
    let stem = match chars.next() {
        Some(c) => format!("{}{}", c.to_lowercase(), chars.as_str()),
        None => String::new(),
    };
    format!("stdlib/{stem}.ml")
}

/// The library module `i`, parsed on first use.
pub(crate) fn module(i: usize) -> Result<&'static LibModule, String> {
    slots()[i]
        .get_or_init(|| {
            let (name, src) = EMBEDDED[i];
            let file = file_name(i);
            let cst = crate::lower::parse(src).map_err(|e| format!("{file}: {e}"))?;
            let iface = crate::lower::collect_interface(Path::new(&file), &cst, input_index(i))
                .map_err(|e| format!("{file}: {e}"))?;
            let path = ModulePath(vec![name.to_owned()]);
            let externs = crate::lower::module_externs(&path, &cst);
            Ok(LibModule {
                index: i,
                path,
                file,
                cst,
                iface,
                externs,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// The capitalized identifier that ends at byte `end` of `src`, if any.
fn word_before(src: &[u8], end: usize) -> Option<&str> {
    let start = src[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_' || *b == b'\''))
        .map_or(0, |p| p + 1);
    let w = std::str::from_utf8(&src[start..end]).ok()?;
    w.starts_with(|c: char| c.is_ascii_uppercase()).then_some(w)
}

/// The embedded modules a source names, read from its text without parsing it: `M.` and
/// `open M`, `include M` and `module N = M` for an `N` other than `M` (`Stdlib` re-exports
/// every module as `module M = M`, which does not make it depend on them).
pub(crate) fn scan_refs(src: &str) -> Vec<usize> {
    let bytes = src.as_bytes();
    let mut out = BTreeSet::new();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'.'
            && let Some(w) = word_before(bytes, i)
            && let Some(k) = find_name(w)
        {
            out.insert(k);
        }
    }
    for line in src.lines() {
        let l = line.trim_start();
        let target = if let Some(rest) = l
            .strip_prefix("open! ")
            .or_else(|| l.strip_prefix("open "))
            .or_else(|| l.strip_prefix("include "))
        {
            Some(rest.trim())
        } else if let Some(rest) = l.strip_prefix("module ") {
            rest.split_once('=').and_then(|(lhs, rhs)| {
                let (lhs, rhs) = (lhs.trim(), rhs.trim());
                (lhs != rhs).then_some(rhs)
            })
        } else {
            None
        };
        let Some(target) = target else {
            continue;
        };
        let name: String = target
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if let Some(k) = find_name(&name) {
            out.insert(k);
        }
    }
    out.into_iter().collect()
}

/// The library modules a program needs: the embedded modules among `roots`, `Stdlib`, and
/// the modules they name, transitively, that `defined` (the modules of the inputs) does not
/// contain, in dependency order where there is one.
pub(crate) fn closure(defined: &dyn Fn(&ModulePath) -> bool, roots: &[ModulePath]) -> Vec<usize> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    let stdlib = ModulePath(vec![STDLIB.to_owned()]);
    visit(defined, &stdlib, &mut seen, &mut order);
    for r in roots {
        visit(defined, r, &mut seen, &mut order);
    }
    order
}

fn visit(
    defined: &dyn Fn(&ModulePath) -> bool,
    path: &ModulePath,
    seen: &mut BTreeSet<usize>,
    order: &mut Vec<usize>,
) {
    if defined(path) {
        return;
    }
    let Some(i) = find(path) else {
        return;
    };
    if !seen.insert(i) {
        return;
    }
    let mut deps = scan_refs(EMBEDDED[i].1);
    if EMBEDDED[i].0 != STDLIB {
        deps.insert(0, find_name(STDLIB).unwrap_or(0));
    }
    for d in deps {
        visit(
            defined,
            &ModulePath(vec![EMBEDDED[d].0.to_owned()]),
            seen,
            order,
        );
    }
    order.push(i);
}

/// Parse the modules `idxs` that are not parsed yet, in parallel.
pub(crate) fn load(idxs: &[usize]) -> Result<Vec<&'static LibModule>, String> {
    let pending: Vec<usize> = idxs
        .iter()
        .copied()
        .filter(|&i| slots()[i].get().is_none())
        .collect();
    if pending.len() > 1 {
        std::thread::scope(|s| {
            for &i in &pending {
                let _ = std::thread::Builder::new()
                    .stack_size(256 * 1024 * 1024)
                    .spawn_scoped(s, move || {
                        let _ = module(i);
                    });
            }
        });
    }
    idxs.iter().map(|&i| module(i)).collect()
}

/// `env` (the names of the inputs) with the library modules the `roots` need, and those
/// modules.
pub(crate) fn with_library(
    env: &NameEnv,
    roots: &[ModulePath],
) -> Result<(NameEnv, Vec<&'static LibModule>), String> {
    let idxs = closure(&|p| env.has_module(p), roots);
    if idxs.is_empty() {
        return Ok((env.clone(), Vec::new()));
    }
    let mods = load(&idxs)?;
    let mut ifaces: Vec<_> = env
        .modules
        .values()
        .map(|e| ModuleInterface {
            input_index: 0,
            modules: vec![e.clone()],
        })
        .collect();
    ifaces.extend(mods.iter().map(|m| m.iface.clone()));
    Ok((NameEnv::from_interfaces(&ifaces), mods))
}
