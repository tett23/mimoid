//! The OCaml standard library compiled from the embedded OCaml sources (ADR 0064).
//!
//! The sources of ocaml/ocaml `5.5.2` (`stdlib/`, GNU LGPL 2.1 with the OCaml linking
//! exception, see `languages/ocaml/lib/NOTICE`) are embedded in the executable. A program gets
//! the modules it names, transitively, and `Stdlib`, which every module opens implicitly; a
//! module an input defines is taken from the input instead (`I4`). The syntax tree of a
//! library module, made ahead of time (ADR 0484), is read once per process, when a program
//! first needs its bodies.

use crate::library::library_trees;
use mimoid_lang_common::labels::{LabelType, ParamLabel, Space};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind,
};
use mimoid_lang_common::peghs::CstNode;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

/// Minimal `Format` module for mimoid (ADR 0089).
/// Formatting functions with static `format4` strings (`fprintf`, `printf`, `eprintf`, `sprintf`,
/// `asprintf`, `ksprintf`, `kasprintf`) are lowered by name in `lower_builtin_call`.
const FORMAT_ML: &str = r#"
type formatter = Std | Err | Str | Buf of Buffer.t

let _str_buf = ref ""

let std_formatter = Std
let err_formatter = Err
let str_formatter = Str
let formatter_of_buffer buf = Buf buf

let flush_str_formatter () = let s = !_str_buf in _str_buf := ""; s
let pp_print_flush _ppf () = ()

let _pp_str s = _str_buf := !_str_buf ^ s

let pp_print_string ppf s =
  match ppf with
  | Str -> _pp_str s
  | Std -> print_string s
  | Err -> prerr_string s
  | Buf b -> Buffer.add_string b s

let pp_print_int ppf n = pp_print_string ppf (string_of_int n)
let pp_print_float ppf f = pp_print_string ppf (string_of_float f)
let pp_print_char ppf c = pp_print_string ppf (String.make 1 c)
let pp_print_bool ppf b = pp_print_string ppf (if b then "true" else "false")
let pp_print_newline ppf () = pp_print_string ppf "\n"
let pp_print_space ppf () = pp_print_string ppf " "
let pp_print_break ppf nspaces _offset =
  if nspaces > 0 then pp_print_string ppf (String.make nspaces ' ')
let pp_print_cut ppf () = pp_print_break ppf 0 0
let pp_force_newline ppf () = pp_print_string ppf "\n"

let pp_open_box _ppf _d = ()
let pp_open_hbox _ppf () = ()
let pp_open_vbox _ppf _d = ()
let pp_open_hvbox _ppf _d = ()
let pp_open_hovbox _ppf _d = ()
let pp_close_box _ppf () = ()

let open_box d = pp_open_box std_formatter d
let open_hbox () = pp_open_hbox std_formatter ()
let open_vbox d = pp_open_vbox std_formatter d
let open_hvbox d = pp_open_hvbox std_formatter d
let open_hovbox d = pp_open_hovbox std_formatter d
let close_box () = pp_close_box std_formatter ()

let pp_print_list ?(pp_sep = fun _ () -> ()) pp_v ppf xs =
  let rec go xs =
    match xs with
    | [] -> ()
    | [v] -> pp_v ppf v
    | v :: vs ->
      pp_v ppf v;
      pp_sep ppf ();
      go vs in
  go xs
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
    (PRINTF, include_str!("mimoid_printf.ml")),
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

/// The texts that have a tree (ADR 0484), by the name of the module.
pub fn library_texts() -> impl Iterator<Item = (&'static str, &'static str)> {
    EMBEDDED.iter().copied()
}

/// The module every module opens implicitly.
pub(crate) const STDLIB: &str = "Stdlib";

/// The conversions of the formats of `Printf` and `Format` (ADR 0256). The lowering of a format
/// and the primitives `PRINTF_PRIMITIVES` call its functions.
pub(crate) const PRINTF: &str = "Mimoid_printf";

/// The module whose modules are other ones, with labels in their signatures.
pub(crate) const MORE_LABELS: &str = "MoreLabels";

/// The primitives that call the functions of `PRINTF`.
const PRINTF_PRIMITIVES: [&str; 7] = [
    "\"caml_format_float\"",
    "\"caml_hexstring_of_float\"",
    "\"caml_int_of_string\"",
    "\"caml_int32_of_string\"",
    "\"caml_int64_of_string\"",
    "\"caml_nativeint_of_string\"",
    "\"caml_float_of_string\"",
];

/// The input index the names of library module `i` are generated with.
pub(crate) fn input_index(i: usize) -> usize {
    10_000 + i
}

/// Whether `input_index` belongs to a library module.
pub(crate) fn is_library_index(input_index: usize) -> bool {
    input_index >= 10_000
}

/// Maximum number of worker threads spawned by `load` (ADR 0114).
#[allow(dead_code)]
pub(crate) const MAX_LOAD_WORKERS: usize = 4;

/// Pre-parsed metadata for one embedded library module (ADR 0114).
pub(crate) struct LibMeta {
    pub(crate) iface: ModuleInterface,
    pub(crate) externs: Vec<(String, crate::lower::ExternInfo)>,
}

/// Static pre-parsed metadata cache for `EMBEDDED` (`ModuleInterface` + `ExternInfo`).
const STDLIB_META_BYTES: &[u8] = include_bytes!("stdlib_meta.bin");

/// The number of the format of `stdlib_meta.bin`, at its start. Format 2 has the fields of
/// records (ADR 0287). Format 3 has the types that the `.mli` files declare, as far as labels need
/// them (ADR 0314). Format 4 has the constructors of types, and the fields of records in the order
/// of their names (ADR 0311).
const META_FORMAT: u32 = 4;

fn read_u8(bytes: &[u8], pos: &mut usize) -> Option<u8> {
    let b = *bytes.get(*pos)?;
    *pos += 1;
    Some(b)
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    let slice: [u8; 4] = bytes.get(*pos..end)?.try_into().ok()?;
    *pos = end;
    Some(u32::from_le_bytes(slice))
}

fn read_str(bytes: &[u8], pos: &mut usize) -> Option<String> {
    let len = read_u32(bytes, pos)? as usize;
    let end = pos.checked_add(len)?;
    let s = std::str::from_utf8(bytes.get(*pos..end)?).ok()?.to_owned();
    *pos = end;
    Some(s)
}

fn read_module_path(bytes: &[u8], pos: &mut usize) -> Option<ModulePath> {
    let n = read_u32(bytes, pos)? as usize;
    let mut parts = Vec::with_capacity(n);
    for _ in 0..n {
        parts.push(read_str(bytes, pos)?);
    }
    Some(ModulePath(parts))
}

/// The types of the names of one module.
fn read_labels(bytes: &[u8], pos: &mut usize) -> Option<BTreeMap<String, LabelType>> {
    let count = read_u32(bytes, pos)?;
    let entry = |_| Some((read_str(bytes, pos)?, read_label_type(bytes, pos)?));
    (0..count).map(entry).collect()
}

fn read_label_type(bytes: &[u8], pos: &mut usize) -> Option<LabelType> {
    Some(match read_u8(bytes, pos)? {
        0 => LabelType::Unknown,
        1 => LabelType::Var,
        2 => LabelType::Data,
        3 => {
            let mut params = Vec::new();
            for _ in 0..read_u32(bytes, pos)? {
                params.push((read_label(bytes, pos)?, read_label_type(bytes, pos)?));
            }
            LabelType::Fn(params, Box::new(read_label_type(bytes, pos)?))
        }
        4 => {
            let space = match read_u8(bytes, pos)? {
                0 => Space::Value,
                1 => Space::Symbol,
                2 => Space::Type,
                3 => Space::Field,
                _ => return None,
            };
            let mut from = Vec::new();
            for _ in 0..read_u32(bytes, pos)? {
                from.push(read_module_path(bytes, pos)?);
            }
            LabelType::Name {
                space,
                from,
                name: read_str(bytes, pos)?,
                or: Box::new(read_label_type(bytes, pos)?),
            }
        }
        5 => {
            let function = Box::new(read_label_type(bytes, pos)?);
            let mut args = Vec::new();
            for _ in 0..read_u32(bytes, pos)? {
                args.push(read_label(bytes, pos)?);
            }
            LabelType::Applied(function, args)
        }
        6 => LabelType::Tuple(read_u32(bytes, pos)? as usize),
        _ => return None,
    })
}

fn read_label(bytes: &[u8], pos: &mut usize) -> Option<ParamLabel> {
    Some(match read_u8(bytes, pos)? {
        0 => ParamLabel::Plain,
        1 => ParamLabel::Labelled(read_str(bytes, pos)?),
        2 => ParamLabel::Optional(read_str(bytes, pos)?),
        _ => return None,
    })
}

fn decode_meta_table(bytes: &[u8]) -> Option<Vec<LibMeta>> {
    if bytes.is_empty() {
        return None;
    }
    let mut pos = 0;
    if read_u32(bytes, &mut pos)? != META_FORMAT {
        return None;
    }
    let count = read_u32(bytes, &mut pos)? as usize;
    if count != EMBEDDED.len() {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let m_count = read_u32(bytes, &mut pos)? as usize;
        let mut modules = Vec::with_capacity(m_count);
        for _ in 0..m_count {
            let path = read_module_path(bytes, &mut pos)?;
            let name_count = read_u32(bytes, &mut pos)? as usize;
            let mut names = Vec::with_capacity(name_count);
            for _ in 0..name_count {
                let name = read_str(bytes, &mut pos)?;
                let symbol = read_str(bytes, &mut pos)?;
                let kind = match read_u8(bytes, &mut pos)? {
                    0 => NameKind::Function {
                        arity: read_u32(bytes, &mut pos)? as usize,
                    },
                    1 => NameKind::Value,
                    2 => NameKind::Constructor {
                        tag: read_u32(bytes, &mut pos)?,
                        arity: read_u32(bytes, &mut pos)? as usize,
                    },
                    3 => NameKind::Module,
                    4 => NameKind::Field {
                        tag: read_u32(bytes, &mut pos)?,
                        arity: read_u32(bytes, &mut pos)? as usize,
                        index: read_u32(bytes, &mut pos)? as usize,
                        mutable: read_u8(bytes, &mut pos)? != 0,
                        decl: read_u32(bytes, &mut pos)? as usize,
                    },
                    _ => return None,
                };
                let public = read_u8(bytes, &mut pos)? != 0;
                names.push(ExportedName {
                    name,
                    symbol,
                    kind,
                    public,
                });
            }
            let inc_count = read_u32(bytes, &mut pos)? as usize;
            let mut includes = Vec::with_capacity(inc_count);
            for _ in 0..inc_count {
                includes.push(read_module_path(bytes, &mut pos)?);
            }
            let mut entry = ModuleEntry::new(path, names);
            entry.includes = includes;
            entry.labels = read_labels(bytes, &mut pos)?;
            modules.push(entry);
        }
        let ext_count = read_u32(bytes, &mut pos)? as usize;
        let mut externs = Vec::with_capacity(ext_count);
        for _ in 0..ext_count {
            let sym = read_str(bytes, &mut pos)?;
            let prim = read_str(bytes, &mut pos)?;
            let arity = read_u32(bytes, &mut pos)? as usize;
            let ret_float = read_u8(bytes, &mut pos)? != 0;
            externs.push((
                sym,
                crate::lower::ExternInfo {
                    prim,
                    arity,
                    ret_float,
                },
            ));
        }
        out.push(LibMeta {
            iface: ModuleInterface {
                input_index: input_index(i),
                modules,
            },
            externs,
        });
    }
    (pos == bytes.len()).then_some(out)
}

fn meta_table() -> Option<&'static [LibMeta]> {
    static TABLE: OnceLock<Option<Vec<LibMeta>>> = OnceLock::new();
    TABLE
        .get_or_init(|| decode_meta_table(STDLIB_META_BYTES))
        .as_deref()
}

/// Metadata (`ModuleInterface` + `ExternInfo`) for library module `i`, from the static
/// pre-parsed cache when available or by parsing module `i` on demand.
pub(crate) fn meta(i: usize) -> Result<LibMetaRef<'static>, String> {
    if let Some(table) = meta_table()
        && let Some(m) = table.get(i)
    {
        return Ok(LibMetaRef {
            iface: &m.iface,
            externs: &m.externs,
        });
    }
    let m = module(i)?;
    Ok(LibMetaRef {
        iface: &m.iface,
        externs: &m.externs,
    })
}

/// The types that the signature of the functor `path` of the library gives to its result.
pub(crate) fn functor_labels(path: &ModulePath) -> Option<&'static BTreeMap<String, LabelType>> {
    let top = meta_table()?.get(find_name(path.0.first()?)?)?;
    let entry = top.iface.modules.iter().find(|m| m.path == *path)?;
    Some(&entry.labels)
}

pub(crate) struct LibMetaRef<'a> {
    pub(crate) iface: &'a ModuleInterface,
    pub(crate) externs: &'a [(String, crate::lower::ExternInfo)],
}

/// One library module, with its tree.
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

/// The library module `i`, read from its tree on first use.
pub(crate) fn module(i: usize) -> Result<&'static LibModule, String> {
    slots()[i]
        .get_or_init(|| {
            let (name, src) = EMBEDDED[i];
            let file = file_name(i);
            let cst = library_trees()
                .read_or_parse(name, src, &mut crate::lower::parse)
                .map_err(|e| format!("{file}: {e}"))?;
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
    // `Stdlib` declares one, so every program has the names of the module.
    if PRINTF_PRIMITIVES.iter().any(|p| src.contains(p)) {
        out.extend(find_name(PRINTF));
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

/// Read the modules `idxs` that are not read yet, in parallel (capped at `MAX_LOAD_WORKERS`).
#[allow(dead_code)]
pub(crate) fn load(idxs: &[usize]) -> Result<Vec<&'static LibModule>, String> {
    let pending: Vec<usize> = idxs
        .iter()
        .copied()
        .filter(|&i| slots()[i].get().is_none())
        .collect();
    if pending.len() > 1 {
        let workers = pending.len().min(MAX_LOAD_WORKERS);
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..workers {
                let _ = std::thread::Builder::new()
                    .stack_size(256 * 1024 * 1024)
                    .spawn_scoped(s, || {
                        while let Some(&i) =
                            pending.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                        {
                            let _ = module(i);
                        }
                    });
            }
        });
    }
    idxs.iter().map(|&i| module(i)).collect()
}

/// `env` (the names of the inputs) with the library modules the `roots` need, using the
/// pre-parsed metadata cache without parsing CSTs (ADR 0114).
pub(crate) fn with_library_meta(
    env: &NameEnv,
    roots: &[ModulePath],
) -> Result<(NameEnv, Vec<LibMetaRef<'static>>), String> {
    let idxs = closure(&|p| env.has_module(p), roots);
    if idxs.is_empty() {
        return Ok((env.clone(), Vec::new()));
    }
    let metas: Vec<LibMetaRef<'static>> =
        idxs.iter().map(|&i| meta(i)).collect::<Result<_, _>>()?;
    let mut ifaces: Vec<_> = env
        .modules
        .values()
        .map(|e| ModuleInterface {
            input_index: 0,
            modules: vec![e.clone()],
        })
        .collect();
    ifaces.extend(metas.iter().map(|m| m.iface.clone()));
    Ok((NameEnv::from_interfaces(&ifaces), metas))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimoid_lang_common::cli::with_compile_stack;

    #[test]
    fn stdlib_meta_cache_decodes_all_modules() {
        let table = meta_table().expect("stdlib_meta.bin should decode");
        assert_eq!(table.len(), EMBEDDED.len());
    }

    fn put(out: &mut Vec<u8>, n: usize) {
        out.extend(u32::try_from(n).unwrap().to_le_bytes());
    }

    fn put_str(out: &mut Vec<u8>, s: &str) {
        put(out, s.len());
        out.extend(s.as_bytes());
    }

    fn put_path(out: &mut Vec<u8>, path: &ModulePath) {
        put(out, path.0.len());
        path.0.iter().for_each(|p| put_str(out, p));
    }

    fn put_name(out: &mut Vec<u8>, n: &ExportedName) {
        put_str(out, &n.name);
        put_str(out, &n.symbol);
        match n.kind {
            NameKind::Function { arity } => {
                out.push(0);
                put(out, arity);
            }
            NameKind::Value => out.push(1),
            NameKind::Constructor { tag, arity } => {
                out.push(2);
                put(out, tag as usize);
                put(out, arity);
            }
            NameKind::Module => out.push(3),
            NameKind::Field {
                tag,
                arity,
                index,
                mutable,
                decl,
            } => {
                out.push(4);
                put(out, tag as usize);
                put(out, arity);
                put(out, index);
                out.push(u8::from(mutable));
                put(out, decl);
            }
        }
        out.push(u8::from(n.public));
    }

    fn put_labels(out: &mut Vec<u8>, labels: &BTreeMap<String, LabelType>) {
        put(out, labels.len());
        for (name, ty) in labels {
            put_str(out, name);
            put_label_type(out, ty);
        }
    }

    fn put_label_type(out: &mut Vec<u8>, ty: &LabelType) {
        match ty {
            LabelType::Unknown => out.push(0),
            LabelType::Var => out.push(1),
            LabelType::Data => out.push(2),
            LabelType::Tuple(n) => {
                out.push(6);
                put(out, *n);
            }
            LabelType::Fn(params, end) => {
                out.push(3);
                put(out, params.len());
                for (label, ty) in params {
                    put_label(out, label);
                    put_label_type(out, ty);
                }
                put_label_type(out, end);
            }
            LabelType::Name {
                space,
                from,
                name,
                or,
            } => {
                out.push(4);
                out.push(match space {
                    Space::Value => 0,
                    Space::Symbol => 1,
                    Space::Type => 2,
                    _ => 3,
                });
                put(out, from.len());
                from.iter().for_each(|m| put_path(out, m));
                put_str(out, name);
                put_label_type(out, or);
            }
            LabelType::Applied(function, args) => {
                out.push(5);
                put_label_type(out, function);
                put(out, args.len());
                args.iter().for_each(|l| put_label(out, l));
            }
        }
    }

    fn put_label(out: &mut Vec<u8>, label: &ParamLabel) {
        match label {
            ParamLabel::Plain => out.push(0),
            ParamLabel::Labelled(name) => {
                out.push(1);
                put_str(out, name);
            }
            ParamLabel::Optional(name) => {
                out.push(2);
                put_str(out, name);
            }
        }
    }

    /// The modules of library module `i`, with the types of its `.mli`. The modules that do not
    /// come from OCaml have none.
    fn modules_with_signatures(i: usize) -> Vec<ModuleEntry> {
        let m = module(i).expect("a library module");
        let mut modules = m.iface.modules.clone();
        if ["Format", PRINTF].contains(&EMBEDDED[i].0) {
            // They have no signature, so every type is for the program.
            for labels in modules.iter_mut().map(|e| &mut e.labels) {
                let constructor = Space::Constructor.key("");
                let names: Vec<String> = labels
                    .keys()
                    .filter_map(|k| k.strip_prefix(&constructor))
                    .map(|name| Space::Exposed.key(name))
                    .collect();
                labels.extend(names.into_iter().map(|k| (k, LabelType::Unknown)));
            }
            return modules;
        }
        let file = format!("{}/lib/{}i", env!("CARGO_MANIFEST_DIR"), m.file);
        let text = std::fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("{file}: {e}: run scripts/fetch-lang-libs.sh"));
        let signatures = crate::lower::signature_labels(&m.path, &text, input_index(i))
            .unwrap_or_else(|e| panic!("{file}: {e}"));
        for (path, labels) in signatures {
            if let Some(entry) = modules.iter_mut().find(|e| e.path == path) {
                entry.labels.extend(labels);
            } else if path.0[0] == MORE_LABELS {
                // An alias in the `.ml`, or a functor in one.
                let alias = path.dotted();
                let inner = ModulePath(path.0[1..].to_vec());
                for n in modules.iter_mut().flat_map(|e| &mut e.names) {
                    if matches!(n.kind, NameKind::Module) && n.symbol == inner.dotted() {
                        n.symbol.clone_from(&alias);
                    }
                }
                let mut entry = ModuleEntry::new(path, Vec::new());
                entry.includes.push(inner);
                entry.labels = labels;
                modules.push(entry);
            }
        }
        modules
    }

    fn encode() -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, META_FORMAT as usize);
        put(&mut out, EMBEDDED.len());
        for i in 0..EMBEDDED.len() {
            let m = module(i).expect("a library module");
            let modules = modules_with_signatures(i);
            put(&mut out, modules.len());
            for e in &modules {
                put_path(&mut out, &e.path);
                put(&mut out, e.names.len());
                e.names.iter().for_each(|n| put_name(&mut out, n));
                put(&mut out, e.includes.len());
                e.includes.iter().for_each(|p| put_path(&mut out, p));
                put_labels(&mut out, &e.labels);
            }
            put(&mut out, m.externs.len());
            for (sym, x) in &m.externs {
                put_str(&mut out, sym);
                put_str(&mut out, &x.prim);
                put(&mut out, x.arity);
                out.push(u8::from(x.ret_float));
            }
        }
        out
    }

    /// The table is written by `tests/data/adr0314-labels.py` with `ocamlc` 5.5.2.
    #[test]
    fn adr0314_a3_labels_are_those_of_the_signatures() {
        let table = meta_table().expect("stdlib_meta.bin should decode");
        for line in include_str!("../tests/data/adr0314-labels.txt").lines() {
            let mut words = line.split(' ');
            let path = words.next().unwrap();
            let (module, name) = path.rsplit_once('.').unwrap();
            let module = ModulePath::from_dotted(module);
            let entries = &table[find_name(&module.0[0]).unwrap()].iface.modules;
            let entry = entries.iter().find(|e| e.path == module).unwrap();
            let got = match entry.labels.get(&Space::Value.key(name)) {
                Some(LabelType::Fn(params, _)) => params.iter().map(|(l, _)| l.clone()).collect(),
                Some(_) => Vec::new(),
                None => panic!("{path} has no type"),
            };
            let want: Vec<ParamLabel> = words
                .map(|w| match w.split_at(1) {
                    ("~", name) => ParamLabel::Labelled(name.to_owned()),
                    ("?", name) => ParamLabel::Optional(name.to_owned()),
                    _ => ParamLabel::Plain,
                })
                .collect();
            assert_eq!(got, want, "{path}");
        }
    }

    /// `MIMOID_WRITE_STDLIB_META=1` writes the file again.
    #[test]
    fn stdlib_meta_is_up_to_date() {
        let fresh = with_compile_stack(|| Ok(encode())).unwrap();
        if std::env::var_os("MIMOID_WRITE_STDLIB_META").is_some() {
            let file = concat!(env!("CARGO_MANIFEST_DIR"), "/src/stdlib_meta.bin");
            std::fs::write(file, &fresh).unwrap();
            return;
        }
        assert!(
            fresh == STDLIB_META_BYTES,
            "stdlib_meta.bin is out of date: test with MIMOID_WRITE_STDLIB_META=1"
        );
    }
}
