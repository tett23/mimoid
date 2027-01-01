//! The Koka standard library compiled from the embedded Koka sources (ADR 0058).
//!
//! The sources of koka-lang/koka `6ae3355` (`lib/std`, Apache License 2.0, see
//! `languages/koka/lib/NOTICE`) are embedded in the executable. A program gets the modules it
//! imports, transitively, and `std/core`, which every module outside `std/core` imports
//! implicitly; a module an input defines is taken from the input instead (`I4`). A library
//! module is parsed once per process, when a program first needs it.

use mimoid_lang_common::names::{
    ExportedName, LiteralValue, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind,
    TypeMemberExport,
};
use mimoid_lang_common::peghs::{CstNode, Pos, Span};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The embedded modules: the module path and the source.
pub(crate) const EMBEDDED: &[(&str, &str)] = &[
    ("std/core", include_str!("../lib/std/core.kk")),
    ("std/core/bool", include_str!("../lib/std/core/bool.kk")),
    ("std/core/bslice", include_str!("../lib/std/core/bslice.kk")),
    ("std/core/bytes", include_str!("../lib/std/core/bytes.kk")),
    ("std/core/char", include_str!("../lib/std/core/char.kk")),
    (
        "std/core/console",
        include_str!("../lib/std/core/console.kk"),
    ),
    ("std/core/debug", include_str!("../lib/std/core/debug.kk")),
    (
        "std/core/delayed",
        include_str!("../lib/std/core/delayed.kk"),
    ),
    ("std/core/either", include_str!("../lib/std/core/either.kk")),
    ("std/core/exn", include_str!("../lib/std/core/exn.kk")),
    ("std/core/hnd", include_str!("../lib/std/core/hnd.kk")),
    ("std/core/int", include_str!("../lib/std/core/int.kk")),
    ("std/core/lazy", include_str!("../lib/std/core/lazy.kk")),
    ("std/core/list", include_str!("../lib/std/core/list.kk")),
    ("std/core/maybe", include_str!("../lib/std/core/maybe.kk")),
    ("std/core/maybe2", include_str!("../lib/std/core/maybe2.kk")),
    ("std/core/order", include_str!("../lib/std/core/order.kk")),
    ("std/core/result", include_str!("../lib/std/core/result.kk")),
    ("std/core/show", include_str!("../lib/std/core/show.kk")),
    ("std/core/sslice", include_str!("../lib/std/core/sslice.kk")),
    ("std/core/string", include_str!("../lib/std/core/string.kk")),
    ("std/core/tuple", include_str!("../lib/std/core/tuple.kk")),
    ("std/core/types", include_str!("../lib/std/core/types.kk")),
    ("std/core/undiv", include_str!("../lib/std/core/undiv.kk")),
    ("std/core/unsafe", include_str!("../lib/std/core/unsafe.kk")),
    ("std/core/vector", include_str!("../lib/std/core/vector.kk")),
    ("std/data/array", include_str!("../lib/std/data/array.kk")),
    ("std/data/dict", include_str!("../lib/std/data/dict.kk")),
    ("std/data/imap", include_str!("../lib/std/data/imap.kk")),
    ("std/data/iset", include_str!("../lib/std/data/iset.kk")),
    ("std/data/map", include_str!("../lib/std/data/map.kk")),
    ("std/data/set", include_str!("../lib/std/data/set.kk")),
    ("std/num/ddouble", include_str!("../lib/std/num/ddouble.kk")),
    ("std/num/decimal", include_str!("../lib/std/num/decimal.kk")),
    ("std/num/float64", include_str!("../lib/std/num/float64.kk")),
    ("std/num/int32", include_str!("../lib/std/num/int32.kk")),
    ("std/num/int64", include_str!("../lib/std/num/int64.kk")),
    ("std/num/random", include_str!("../lib/std/num/random.kk")),
    ("std/os/dir", include_str!("../lib/std/os/dir.kk")),
    ("std/os/env", include_str!("../lib/std/os/env.kk")),
    ("std/os/file", include_str!("../lib/std/os/file.kk")),
    ("std/os/flags", include_str!("../lib/std/os/flags.kk")),
    ("std/os/null", include_str!("../lib/std/os/null.kk")),
    ("std/os/path", include_str!("../lib/std/os/path.kk")),
    ("std/os/process", include_str!("../lib/std/os/process.kk")),
    ("std/os/readline", include_str!("../lib/std/os/readline.kk")),
    ("std/os/task", include_str!("../lib/std/os/task.kk")),
    ("std/text/parse", include_str!("../lib/std/text/parse.kk")),
    ("std/time", include_str!("../lib/std/time.kk")),
    ("std/time/astro", include_str!("../lib/std/time/astro.kk")),
    (
        "std/time/calendar",
        include_str!("../lib/std/time/calendar.kk"),
    ),
    (
        "std/time/calendars",
        include_str!("../lib/std/time/calendars.kk"),
    ),
    ("std/time/chrono", include_str!("../lib/std/time/chrono.kk")),
    ("std/time/date", include_str!("../lib/std/time/date.kk")),
    (
        "std/time/download",
        include_str!("../lib/std/time/download.kk"),
    ),
    (
        "std/time/duration",
        include_str!("../lib/std/time/duration.kk"),
    ),
    ("std/time/format", include_str!("../lib/std/time/format.kk")),
    (
        "std/time/instant",
        include_str!("../lib/std/time/instant.kk"),
    ),
    ("std/time/locale", include_str!("../lib/std/time/locale.kk")),
    ("std/time/parse", include_str!("../lib/std/time/parse.kk")),
    ("std/time/time", include_str!("../lib/std/time/time.kk")),
    ("std/time/timer", include_str!("../lib/std/time/timer.kk")),
    (
        "std/time/timestamp",
        include_str!("../lib/std/time/timestamp.kk"),
    ),
    ("std/time/utc", include_str!("../lib/std/time/utc.kk")),
];

/// The three lines of `starts-with` in `std/text/parse`, whose `parse` resumes `pick` twice.
const STARTS_WITH: &str = "  match s.slice.parse(p)
    ParseOk(x,rest) -> Just((x,rest))
    _               -> Nothing
";

/// `starts-with` without a second `resume` (ADR 0327, A4). The parser has no other effect, so
/// running it again from the start with the answers of the earlier `pick`s does what the second
/// `resume` does. `taken` has the answers of a run, the last one first; after a failure, the last
/// `True` becomes `False`. The code has as many lines as the code it replaces.
const STARTS_WITH_AGAIN: &str = "  mimoid/starts-with(s, p, [])


";
const STARTS_WITH_HELPERS: &str = "

fun mimoid/starts-with( s : string, p : () -> parse a, picks : list<bool> ) : div maybe<(a,sslice)>
  var input := s.slice
  var todo := picks
  var taken : list<bool> := []
  val found = handle p
    return(x) Just((x,input))
    fun current-input() input
    final ctl fail(msg) Nothing
    fun satisfy(pred)
      match pred(input)
        Just((x,cap)) -> { input := cap; Just(x) }
        Nothing       -> Nothing
    fun pick()
      val answer = match todo { Cons(b,rest) -> { todo := rest; b }; Nil -> True }
      taken := Cons(answer,taken)
      answer
  match found
    Just(x) -> Just(x)
    Nothing -> match taken.drop-while(fn(b) !b)
      Nil          -> Nothing
      Cons(_,rest) -> mimoid/starts-with(s, p, Cons(False,rest).reverse)
";

/// The source of the embedded module `i` as the lowering reads it.
fn source(i: usize) -> String {
    let (name, text) = EMBEDDED[i];
    if name != "std/text/parse" {
        return text.to_owned();
    }
    assert!(text.contains(STARTS_WITH), "`starts-with` of `{name}`");
    text.replacen(STARTS_WITH, STARTS_WITH_AGAIN, 1) + STARTS_WITH_HELPERS
}

/// The module every module outside `std/core` imports implicitly.
pub(crate) const CORE: &str = "std/core";

/// The input index the names of library module `i` are generated with.
pub(crate) fn input_index(i: usize) -> usize {
    10_000 + i
}

/// One parsed library module.
pub(crate) struct LibModule {
    pub(crate) index: usize,
    pub(crate) path: ModulePath,
    pub(crate) cst: CstNode,
    pub(crate) iface: ModuleInterface,
}

type Slot = OnceLock<Result<LibModule, String>>;

fn slots() -> &'static [Slot] {
    static SLOTS: OnceLock<Vec<Slot>> = OnceLock::new();
    SLOTS.get_or_init(|| EMBEDDED.iter().map(|_| OnceLock::new()).collect())
}

/// The index of the embedded module `path`.
pub(crate) fn find(path: &ModulePath) -> Option<usize> {
    let want = path.0.join("/");
    EMBEDDED.iter().position(|(p, _)| *p == want)
}

fn cache_dir() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let meta = std::fs::metadata(&exe).ok()?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "mimoid-koka-stdlib-v1-{}-{mtime}-{}",
            meta.len(),
            EMBEDDED.len()
        ));
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    })
    .as_ref()
}

struct BinWriter(Vec<u8>);

impl BinWriter {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn usize(&mut self, v: usize) {
        self.0.extend_from_slice(&(v as u64).to_le_bytes());
    }
    fn str(&mut self, s: &str) {
        self.usize(s.len());
        self.0.extend_from_slice(s.as_bytes());
    }
    fn opt_str(&mut self, s: &Option<String>) {
        match s {
            Some(v) => {
                self.u8(1);
                self.str(v);
            }
            None => self.u8(0),
        }
    }
    fn pos(&mut self, p: Pos) {
        self.usize(p.offset);
        self.usize(p.line);
        self.usize(p.column);
    }
    fn cst(&mut self, n: &CstNode) {
        self.bool(n.is_token);
        self.str(&n.kind);
        self.opt_str(&n.label);
        self.str(&n.text);
        self.pos(n.span.start);
        self.pos(n.span.end);
        self.usize(n.children.len());
        for c in &n.children {
            self.cst(c);
        }
    }
    fn mod_path(&mut self, p: &ModulePath) {
        self.usize(p.0.len());
        for seg in &p.0 {
            self.str(seg);
        }
    }
    fn iface(&mut self, iface: &ModuleInterface) {
        self.usize(iface.input_index);
        self.usize(iface.modules.len());
        for m in &iface.modules {
            self.mod_path(&m.path);
            self.usize(m.names.len());
            for n in &m.names {
                self.str(&n.name);
                self.str(&n.symbol);
                match n.kind {
                    NameKind::Function { arity } => {
                        self.u8(0);
                        self.usize(arity);
                    }
                    NameKind::Value => self.u8(1),
                    NameKind::Constructor { tag, arity } => {
                        self.u8(2);
                        self.u32(tag);
                        self.usize(arity);
                    }
                    NameKind::Module => self.u8(3),
                    // Only OCaml lists fields.
                    NameKind::Field { .. } => unreachable!("a record field of Koka"),
                }
                self.bool(n.public);
            }
            self.usize(m.includes.len());
            for inc in &m.includes {
                self.mod_path(inc);
            }
            self.bool(m.auto_open);
            self.bool(m.suffix_includes);
        }
    }
}

struct BinReader<'a>(&'a [u8]);

impl<'a> BinReader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn bool(&mut self) -> Option<bool> {
        Some(self.u8()? != 0)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn usize(&mut self) -> Option<usize> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?) as usize)
    }
    fn str(&mut self) -> Option<String> {
        let len = self.usize()?;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes).ok().map(ToOwned::to_owned)
    }
    fn opt_str(&mut self) -> Option<Option<String>> {
        match self.u8()? {
            0 => Some(None),
            1 => Some(Some(self.str()?)),
            _ => None,
        }
    }
    fn pos(&mut self) -> Option<Pos> {
        Some(Pos {
            offset: self.usize()?,
            line: self.usize()?,
            column: self.usize()?,
        })
    }
    fn cst(&mut self) -> Option<CstNode> {
        let is_token = self.bool()?;
        let kind = self.str()?;
        let label = self.opt_str()?;
        let text = self.str()?;
        let start = self.pos()?;
        let end = self.pos()?;
        let len = self.usize()?;
        let mut children = Vec::with_capacity(len.min(1024));
        for _ in 0..len {
            children.push(self.cst()?);
        }
        Some(CstNode {
            is_token,
            kind,
            label,
            text,
            span: Span { start, end },
            children,
        })
    }
    fn mod_path(&mut self) -> Option<ModulePath> {
        let len = self.usize()?;
        let mut out = Vec::with_capacity(len.min(64));
        for _ in 0..len {
            out.push(self.str()?);
        }
        Some(ModulePath(out))
    }
    fn iface(&mut self) -> Option<ModuleInterface> {
        let input_index = self.usize()?;
        let mlen = self.usize()?;
        let mut modules = Vec::with_capacity(mlen.min(64));
        for _ in 0..mlen {
            let path = self.mod_path()?;
            let nlen = self.usize()?;
            let mut names = Vec::with_capacity(nlen.min(1024));
            for _ in 0..nlen {
                let name = self.str()?;
                let symbol = self.str()?;
                let kind = match self.u8()? {
                    0 => NameKind::Function {
                        arity: self.usize()?,
                    },
                    1 => NameKind::Value,
                    2 => NameKind::Constructor {
                        tag: self.u32()?,
                        arity: self.usize()?,
                    },
                    3 => NameKind::Module,
                    _ => return None,
                };
                let public = self.bool()?;
                names.push(ExportedName {
                    name,
                    symbol,
                    kind,
                    public,
                });
            }
            let ilen = self.usize()?;
            let mut includes = Vec::with_capacity(ilen.min(64));
            for _ in 0..ilen {
                includes.push(self.mod_path()?);
            }
            let auto_open = self.bool()?;
            let suffix_includes = self.bool()?;
            modules.push(ModuleEntry {
                path,
                names,
                includes,
                auto_open,
                signature_public: None,
                literals: BTreeMap::<String, LiteralValue>::new(),
                type_infos: BTreeMap::<String, TypeMemberExport>::new(),
                ret_types: BTreeMap::new(),
                suffix_includes,
                labels: BTreeMap::new(),
                interface_values: None,
            });
        }
        Some(ModuleInterface {
            input_index,
            modules,
        })
    }
}

fn load_cached_module(i: usize) -> Option<(CstNode, ModuleInterface)> {
    let dir = cache_dir()?;
    let bytes = std::fs::read(dir.join(format!("mod_{i}.bin"))).ok()?;
    let mut r = BinReader(&bytes);
    let cst = r.cst()?;
    let iface = r.iface()?;
    Some((cst, iface))
}

fn store_cached_module(i: usize, cst: &CstNode, iface: &ModuleInterface) {
    let Some(dir) = cache_dir() else { return };
    let mut w = BinWriter(Vec::with_capacity(4096));
    w.cst(cst);
    w.iface(iface);
    let tmp = dir.join(format!("mod_{i}.bin.tmp.{}", std::process::id()));
    if std::fs::write(&tmp, &w.0).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join(format!("mod_{i}.bin")));
    }
}

/// The library module `i`, parsed on first use.
pub(crate) fn module(i: usize) -> Result<&'static LibModule, String> {
    slots()[i]
        .get_or_init(|| {
            let (name, _) = EMBEDDED[i];
            if let Some((cst, iface)) = load_cached_module(i) {
                return Ok(LibModule {
                    index: i,
                    path: ModulePath::from_dotted(name),
                    cst,
                    iface,
                });
            }
            let file = format!("{name}.kk");
            let cst = crate::lower::parse(&source(i)).map_err(|e| format!("{file}: {e}"))?;
            let iface = crate::lower::collect_interface(Path::new(&file), &cst, input_index(i))
                .map_err(|e| format!("{file}: {e}"))?;
            store_cached_module(i, &cst, &iface);
            Ok(LibModule {
                index: i,
                path: ModulePath::from_dotted(name),
                cst,
                iface,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Whether `module` imports `std/core` implicitly.
pub(crate) fn imports_core_implicitly(module: &ModulePath) -> bool {
    !(module.0.len() >= 2 && module.0[0] == "std" && module.0[1] == "core")
}

/// The modules a source imports, read from its `import` lines without parsing it.
pub(crate) fn scan_imports(src: &str) -> Vec<ModulePath> {
    let mut out = Vec::new();
    for line in src.lines() {
        let l = line.trim_start();
        let l = l.strip_prefix("pub ").map_or(l, str::trim_start);
        let Some(rest) = l.strip_prefix("import ") else {
            continue;
        };
        let rest = rest.split("//").next().unwrap_or("");
        let target = rest.rsplit('=').next().unwrap_or(rest).trim();
        let name: String = target
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_'))
            .collect();
        if !name.is_empty() {
            out.push(ModulePath::from_dotted(&name));
        }
    }
    out
}

/// The library modules a program needs: the embedded modules among `roots` and their imports,
/// transitively, that `defined` (the modules of the inputs) does not contain, in dependency
/// order (a module after the modules it imports).
pub(crate) fn closure(defined: &dyn Fn(&ModulePath) -> bool, roots: &[ModulePath]) -> Vec<usize> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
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
    let mut deps = scan_imports(EMBEDDED[i].1);
    if imports_core_implicitly(path) {
        deps.insert(0, ModulePath::from_dotted(CORE));
    }
    for d in &deps {
        visit(defined, d, seen, order);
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
        let workers = std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .min(pending.len());
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..workers {
                let _ = std::thread::Builder::new()
                    .stack_size(256 * 1024 * 1024)
                    .spawn_scoped(s, || {
                        loop {
                            let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(&i) = pending.get(idx) else { break };
                            let _ = module(i);
                        }
                    });
            }
        });
    }
    idxs.iter().map(|&i| module(i)).collect()
}

/// `env` (the names of the inputs) with the library modules the `roots` need, and those
/// modules in dependency order.
pub(crate) fn with_library(
    env: &NameEnv,
    roots: &[ModulePath],
) -> Result<(NameEnv, Vec<&'static LibModule>), String> {
    let idxs = closure(&|p| env.has_module(p), roots);
    if idxs.is_empty() {
        return Ok((env.clone(), Vec::new()));
    }
    let mods = load(&idxs)?;
    let mut ifaces: Vec<ModuleInterface> = env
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
