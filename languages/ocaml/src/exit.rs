//! How a program ends: the exit code, and the message of an exception that nobody catches
//! (ADR 0279).

use crate::externs::{EXIT, OPEN_OUT, PREDEF_EXCEPTIONS, PUT_STDERR, predef_exception};
use crate::files::{DO_AT_EXIT, module_of};
use crate::lower::{again, builtin_ctors, flat_items, module_externs, nested_structs, tuple_key};
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHostEffect,
    FrontendValType, PrimOp,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::ir::{
    Fresh, app, case_expr, host_call, if_else, int, let_in, make_mimoid_entry, make_module, prim,
    rt_host_effect, simple_fn, str_lit, try_catch, unit, var,
};
use mimoid_lang_common::names::{ModulePath, generated_symbol, qualified_symbol};
use mimoid_lang_common::peghs::CstNode;
use std::collections::BTreeSet;

/// The exit code for the exception that ended the program, after its message.
const UNCAUGHT: &str = "ocaml_uncaught";
/// The normal end of the program: the functions of `at_exit`, then the exit code 0.
const END: &str = "ocaml_end";
/// Run the functions of `at_exit`, and write the message.
const FATAL: &str = "ocaml_fatal";
/// The function that holds the [`facts`] of a file until [`add_functions`] takes it out.
pub(crate) const FACTS: &str = "ending_facts";
/// The channel of the standard error, in the library.
const STDERR: &str = "Stdlib__stderr";
/// The fallback formatter in `stdlib/printexc.ml` (replaces its `Obj.*`-based body).
const PRINTEXC_TO_STRING_DEFAULT: &str = "Printexc__to_string_default";

/// What the message of an exception shows (`runtime/printexc.c`).
struct ExceptionShape {
    printed: String,
    symbol: String,
    tag: u32,
    args: Vec<ArgShape>,
    /// The arguments are in a tuple, which is the only field.
    tuple: bool,
}

#[derive(Clone, Copy)]
enum ArgShape {
    Int,
    Bool,
    Str,
    Other,
}

/// The entry: its value is the exit code.
pub(crate) fn entry(init: &str) -> FrontendFunc {
    let mut entry = make_mimoid_entry(init);
    entry.body = try_catch(
        let_in("_init", app(init, Vec::new()), app(END, Vec::new())),
        "_uncaught",
        app(UNCAUGHT, vec![var("_uncaught")]),
    );
    entry
}

/// What [`add_functions`] needs to know of the source `cst` of the module `path`, one item in a
/// line: the source is gone when the whole program is put together (ADR 0073).
pub(crate) fn facts(
    path: &ModulePath,
    cst: &CstNode,
    symbol_of: &dyn Fn(&str) -> String,
) -> Option<FrontendExpr> {
    let mut lines = Vec::new();
    if module_externs(path, cst)
        .iter()
        .any(|(_, x)| x.prim == OPEN_OUT)
    {
        lines.push(OPEN_OUT.to_owned());
    }
    declared(path, cst.child_rule("Structure"), symbol_of, &mut lines);
    (!lines.is_empty()).then(|| str_lit(lines.join("\n")))
}

/// Add the functions that [`entry`] and the output primitives call.
pub(crate) fn add_functions(sources: &[SourceText], mods: &mut Vec<FrontendCoreModule>) {
    let mut facts = Vec::new();
    for (i, (src, m)) in sources.iter().zip(mods.iter_mut()).enumerate() {
        let name = generated_symbol(&module_of(src), i, FACTS);
        if let Some(at) = m.funcs.iter().position(|f| f.name == name)
            && let FrontendExpr::StrLit(text) = &m.funcs.remove(at).body
        {
            facts.extend(text.lines().map(|line| (i, line.to_owned())));
        }
    }
    let defines = |name: &str| mods.iter().any(|m| m.funcs.iter().any(|f| f.name == name));
    // `stderr` is the only channel 2 of a program that opens no descriptor itself.
    let writes = defines(STDERR) || facts.iter().any(|(_, line)| line == OPEN_OUT);
    let at_exit = if defines(DO_AT_EXIT) {
        app(DO_AT_EXIT, vec![unit()])
    } else {
        unit()
    };
    let shapes = shapes(&facts, mods);
    patch_printexc(mods, &shapes);
    let body = if writes { to_stderr("s") } else { unit() };
    let put = simple_fn(PUT_STDERR, false, vec!["s".to_owned()], body);
    let mut output = make_module("ocaml", builtin_ctors(), vec![put]);
    let mut ending = make_module("ocaml", builtin_ctors(), ending(&shapes, &at_exit));
    ending.host_effects.push(write_effect());
    if writes {
        output.host_effects.push(write_effect());
    }
    mods.extend([ending, output]);
}

/// Take the entry out of a library.
pub(crate) fn remove_entry(mods: &mut Vec<FrontendCoreModule>) {
    mods.retain(|m| m.funcs.iter().all(|f| f.name != UNCAUGHT));
    for m in mods {
        m.funcs.retain(|f| f.name != "mimoid_entry");
    }
}

/// The effect that writes the bytes of a string to a descriptor.
fn write_effect() -> FrontendHostEffect {
    let params = [
        FrontendValType::Scalar,
        FrontendValType::HeapPtr,
        FrontendValType::Scalar,
    ];
    rt_host_effect("rt_hput_bytes", &params)
}

fn to_stderr(s: &str) -> FrontendExpr {
    let len = prim(PrimOp::BytesLen, vec![var(s)]);
    let write = host_call(None, "rt_hput_bytes", vec![int(2), var(s), len]);
    let_in("_w", write, unit())
}

fn shape_case(
    param: &str,
    shapes: &[ExceptionShape],
    mut format: impl FnMut(&ExceptionShape, &[String]) -> FrontendExpr,
    fallback: FrontendExpr,
    initial: Vec<FrontendAlt>,
) -> FrontendExpr {
    let mut fresh = Fresh::with_prefix("_x");
    let mut alts = initial;
    for shape in shapes {
        let bindings: Vec<String> = (0..if shape.tuple { 1 } else { shape.args.len() })
            .map(|_| fresh.fresh("a"))
            .collect();
        let body = if shape.tuple {
            let fields: Vec<String> = shape.args.iter().map(|_| fresh.fresh("t")).collect();
            let (tag, ctor_name) = tuple_key(fields.len());
            let alt = FrontendAlt {
                tag,
                ctor_name,
                body: format(shape, &fields),
                bindings: fields,
            };
            case_expr(var(&bindings[0]), vec![alt], None)
        } else {
            format(shape, &bindings)
        };
        alts.push(FrontendAlt {
            tag: shape.tag,
            ctor_name: shape.symbol.clone(),
            bindings,
            body,
        });
    }
    case_expr(var(param), alts, Some(fallback))
}

fn loc_message(args: &[String], span: i64, message: &str) -> FrontendExpr {
    let append = |a, b| prim(PrimOp::Append, vec![a, b]);
    let line = prim(PrimOp::IntToStr, vec![var(&args[1])]);
    let start = prim(PrimOp::IntToStr, vec![var(&args[2])]);
    let end = prim(
        PrimOp::IntToStr,
        vec![prim(PrimOp::Add, vec![var(&args[2]), int(span)])],
    );
    [
        str_lit("File \""),
        var(&args[0]),
        str_lit("\", line "),
        line,
        str_lit(", characters "),
        start,
        str_lit("-"),
        end,
        str_lit(format!(": {message}")),
    ]
    .into_iter()
    .rev()
    .reduce(|rest, part| append(part, rest))
    .unwrap_or_else(|| str_lit(""))
}

fn printexc_text(shape: &ExceptionShape, args: &[String]) -> FrontendExpr {
    match shape.symbol.as_str() {
        "Out_of_memory" => str_lit("Out of memory"),
        "Stack_overflow" => str_lit("Stack overflow"),
        "Match_failure" if args.len() == 3 => loc_message(args, 5, "Pattern matching failed"),
        "Assert_failure" if args.len() == 3 => loc_message(args, 6, "Assertion failed"),
        "Undefined_recursive_module" if args.len() == 3 => {
            loc_message(args, 6, "Undefined recursive module")
        }
        _ => shape.text(args),
    }
}

/// Replace `Printexc.to_string_default` (which relies on `Obj.tag`/`Obj.size`/`Obj.field`)
/// with the statically collected exception shapes, preserving `Printexc.register_printer`.
fn patch_printexc(mods: &mut [FrontendCoreModule], shapes: &[ExceptionShape]) {
    for m in mods {
        if let Some(f) = m
            .funcs
            .iter_mut()
            .find(|f| f.name == PRINTEXC_TO_STRING_DEFAULT)
            && let Some(param) = f.params.first().cloned()
        {
            f.body = shape_case(&param, shapes, printexc_text, str_lit("_"), Vec::new());
            return;
        }
    }
}

fn ending(shapes: &[ExceptionShape], at_exit: &FrontendExpr) -> Vec<FrontendFunc> {
    let exit = |code: &str| prim(PrimOp::BitAnd, vec![var(code), int(255)]);
    let exit_alt = |body: FrontendExpr| {
        predef_exception(EXIT).map(|(ctor_name, tag, _)| FrontendAlt {
            tag,
            ctor_name,
            bindings: vec!["n".to_owned()],
            body,
        })
    };
    let fatal = |text: FrontendExpr| app(FATAL, vec![text]);
    let uncaught = shape_case(
        "e",
        shapes,
        |shape, args| fatal(shape.text(args)),
        fatal(str_lit("_")),
        exit_alt(exit("n")).into_iter().collect(),
    );
    // `exit` in a function of `at_exit` ends the program; another exception is ignored
    // (`runtime/printexc.c`, `default_fatal_uncaught_exception`).
    let run = try_catch(
        let_in("_at", at_exit.clone(), int(-1)),
        "e",
        case_expr(
            var("e"),
            exit_alt(exit("n")).into_iter().collect(),
            Some(int(-1)),
        ),
    );
    let append = |a, b| prim(PrimOp::Append, vec![a, b]);
    let line = append(
        str_lit("Fatal error: exception "),
        append(var("text"), str_lit("\n")),
    );
    let message = let_in("s", line, let_in("_w", to_stderr("s"), int(2)));
    let fatal = let_in(
        "code",
        run,
        if_else(
            prim(PrimOp::Eq, vec![var("code"), int(-1)]),
            message,
            var("code"),
        ),
    );
    let end = let_in("_at", at_exit.clone(), int(0));
    vec![
        simple_fn(END, false, Vec::new(), end),
        simple_fn(UNCAUGHT, false, vec!["e".to_owned()], uncaught),
        simple_fn(FATAL, false, vec!["text".to_owned()], fatal),
    ]
}

impl ArgShape {
    fn read(c: char) -> Self {
        match c {
            'i' => Self::Int,
            'b' => Self::Bool,
            's' => Self::Str,
            _ => Self::Other,
        }
    }
}

impl ExceptionShape {
    fn text(&self, args: &[String]) -> FrontendExpr {
        let mut parts = vec![str_lit(&self.printed)];
        for (i, (shape, arg)) in self.args.iter().zip(args).enumerate() {
            let open = if i == 0 { "(" } else { ", " };
            parts.push(str_lit(open));
            match shape {
                ArgShape::Int => parts.push(prim(PrimOp::IntToStr, vec![var(arg)])),
                ArgShape::Bool => parts.push(if_else(var(arg), str_lit("1"), str_lit("0"))),
                ArgShape::Str => parts.extend([str_lit("\""), var(arg), str_lit("\"")]),
                ArgShape::Other => parts.push(str_lit("_")),
            }
        }
        if !self.args.is_empty() {
            parts.push(str_lit(")"));
        }
        parts
            .into_iter()
            .rev()
            .reduce(|rest, part| prim(PrimOp::Append, vec![part, rest]))
            .unwrap_or_else(|| str_lit(""))
    }
}

/// The exceptions of the compiler, and the ones that the inputs declare in their modules.
fn shapes(facts: &[(usize, String)], mods: &[FrontendCoreModule]) -> Vec<ExceptionShape> {
    let mut out = Vec::new();
    for (name, arity) in PREDEF_EXCEPTIONS {
        let Some((symbol, tag, _)) = predef_exception(name).filter(|_| *name != EXIT) else {
            continue;
        };
        let tuple = matches!(
            *name,
            "Match_failure" | "Assert_failure" | "Undefined_recursive_module"
        );
        let args = match (tuple, arity) {
            (true, _) => vec![ArgShape::Str, ArgShape::Int, ArgShape::Int],
            (false, 0) => Vec::new(),
            (false, _) => vec![ArgShape::Str],
        };
        out.push(ExceptionShape {
            printed: symbol.clone(),
            symbol,
            tag,
            args,
            tuple,
        });
    }
    for (i, line) in facts {
        let mut parts = line.split('\t');
        let (Some(printed), Some(symbol), Some(args)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let args: Vec<ArgShape> = args.chars().map(ArgShape::read).collect();
        let known = mods[*i].ctors.iter().find(|c| c.name == symbol);
        let tuple = known.is_some_and(|c| c.arity == 1) && args.len() > 1;
        if let Some(ctor) = known.filter(|c| tuple || c.arity == args.len()) {
            out.push(ExceptionShape {
                printed: printed.to_owned(),
                symbol: symbol.to_owned(),
                tag: ctor.tag,
                args,
                tuple,
            });
        }
    }
    out
}

/// The exceptions that a structure declares: the name in the message, the symbol and the shapes
/// of the arguments.
fn declared(
    path: &ModulePath,
    body: Option<&CstNode>,
    symbol_of: &dyn Fn(&str) -> String,
    out: &mut Vec<String>,
) {
    let items = flat_items(body);
    let mut known = BTreeSet::new();
    for si in &items {
        let Some(lsi) = si.child_rule("LocalStructureItem") else {
            continue;
        };
        let extension = lsi.child_rule("StrTypeExtension");
        let added = extension.map(|e| e.child_rules("ExtConstructor"));
        let added = added.into_iter().flatten().filter_map(|c| {
            c.child_rule("ConstrIdent")
                .or_else(|| c.child_rule("ConstructorDecl")?.child_rule("ConstrIdent"))
        });
        let alias = lsi.child_rule("StrExceptionDecl");
        let alias = alias.and_then(|e| e.child_rule("ConstrIdent"));
        for name in added.chain(alias) {
            known.insert(name.collect_text().trim().to_owned());
        }
        let Some(name) = lsi
            .child_rule("SigExceptionDecl")
            .and_then(|e| e.child_rule("ConstrIdent"))
        else {
            continue;
        };
        let name = name.collect_text().trim().to_owned();
        let symbol = if known.insert(name.clone()) {
            qualified_symbol(path, &name)
        } else {
            qualified_symbol(path, &again(&name, lsi.span.start.offset))
        };
        let symbol = symbol_of(&symbol);
        let args: String = si
            .find_first("ConstructorArguments")
            .map(|a| a.child_rules("AtomicType"))
            .unwrap_or_default()
            .iter()
            .map(|t| match t.collect_text().trim() {
                "int" | "char" => 'i',
                "bool" => 'b',
                "string" => 's',
                _ => '_',
            })
            .collect();
        out.push(format!("{}.{name}\t{symbol}\t{args}", path.dotted()));
    }
    for (name, body) in nested_structs(&items) {
        declared(&path.child(&name), body, symbol_of, out);
    }
}
