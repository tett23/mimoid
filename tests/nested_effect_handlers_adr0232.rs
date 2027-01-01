//! ADR 0232: nested effect handlers, checked against an interpreter of the mCore input.
//!
//! The interpreter computes `Handle` and `Perform` directly as a value or an operation with the
//! rest of the computation. It shares no code with the compiler.

#[path = "support/busy_exe.rs"]
mod busy_exe;

use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, HandlerKind,
    InlineHint, IntKind, MCORE_IR_SCHEMA_VERSION, PrimOp,
};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

type E = FrontendExpr;

// --- expression builders ---

fn var(n: &str) -> E {
    E::Var(n.to_owned())
}
fn int(n: i64) -> E {
    E::IntLit(n)
}
fn prim(op: PrimOp, a: E, b: E) -> E {
    E::Prim {
        op,
        kind: IntKind::Unresolved,
        args: vec![a, b],
    }
}
fn add(a: E, b: E) -> E {
    prim(PrimOp::Add, a, b)
}
fn mul(a: E, b: i64) -> E {
    prim(PrimOp::Mul, a, int(b))
}
fn eq(a: E, b: i64) -> E {
    prim(PrimOp::Eq, a, int(b))
}
fn pred(n: &str) -> E {
    prim(PrimOp::Sub, var(n), int(1))
}
fn app(f: &str, args: Vec<E>) -> E {
    E::App {
        func: f.to_owned(),
        args,
        is_tail: false,
    }
}
fn if_(c: E, t: E, e: E) -> E {
    E::If {
        cond: Box::new(c),
        then_br: Box::new(t),
        else_br: Box::new(e),
    }
}
fn let_(n: &str, v: E, b: E) -> E {
    E::Let {
        name: n.to_owned(),
        purity: None,
        value: Box::new(v),
        body: Box::new(b),
    }
}
fn join(n: &str, params: &[&str], body: E, cont: E) -> E {
    E::Join {
        name: n.to_owned(),
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        body: Box::new(body),
        cont: Box::new(cont),
    }
}
fn jump(n: &str, args: Vec<E>) -> E {
    E::Jump {
        name: n.to_owned(),
        args,
    }
}
fn clo(f: &str, captures: Vec<E>) -> E {
    E::Closure {
        func: f.to_owned(),
        captures,
    }
}
fn call(f: E, args: Vec<E>) -> E {
    E::CallClosure {
        closure: Box::new(f),
        args,
        is_tail: false,
    }
}
fn perf(op: &str, arg: E) -> E {
    E::Perform {
        eff: Some(op.split('.').next().expect("effect").to_owned()),
        op: op.to_owned(),
        effect_key: None,
        args: vec![arg],
    }
}
fn resume(e: E) -> E {
    E::Resume(Box::new(e))
}
fn throw(e: E) -> E {
    E::Throw(Box::new(e))
}
fn try_(body: E, name: &str, handler: E) -> E {
    E::TryCatch {
        body: Box::new(body),
        catch_var: name.to_owned(),
        handler: Box::new(handler),
    }
}
fn has_resume(e: &E) -> bool {
    let mut found = matches!(e, E::Resume(_));
    let mut copy = e.clone();
    each_child(&mut copy, &mut |c| found |= has_resume(c));
    found
}
/// A clause with the kind that a frontend gives it.
fn clause(op: &str, param: &str, body: E) -> FrontendHandler {
    let kind = match &body {
        E::Resume(arg) if !has_resume(arg) => HandlerKind::TailResumptive,
        b if has_resume(b) => HandlerKind::GeneralCont,
        _ => HandlerKind::Abortive,
    };
    FrontendHandler {
        op: op.to_owned(),
        effect_match: None,
        params: vec![param.to_owned()],
        kind,
        body,
    }
}
fn handle(body: E, ret: Option<(&str, E)>, handlers: Vec<FrontendHandler>) -> E {
    E::Handle {
        body: Box::new(body),
        handlers,
        ret: ret.map(|(v, b)| (v.to_owned(), Box::new(b))),
    }
}
/// `handle body with { op n -> clause }`
fn with(body: E, op: &str, clause_body: E) -> E {
    handle(body, None, vec![clause(op, "n", clause_body)])
}
fn nil() -> E {
    E::MakeCon {
        tag: 0,
        ctor_name: "Nil".to_owned(),
        fields: Vec::new(),
    }
}
fn cons(h: E, t: E) -> E {
    E::MakeCon {
        tag: 1,
        ctor_name: "Cons".to_owned(),
        fields: vec![h, t],
    }
}
fn uncons(scrutinee: E, h: &str, t: &str, body: E, default: E) -> E {
    E::Case {
        scrutinee: Box::new(scrutinee),
        alts: vec![FrontendAlt {
            tag: 1,
            ctor_name: "Cons".to_owned(),
            bindings: vec![h.to_owned(), t.to_owned()],
            body,
        }],
        default: Some(Box::new(default)),
    }
}

fn func(name: &str, params: &[&str], body: E) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: false,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Unknown; params.len()],
        ret_type: if name == "map" {
            ValType::Unknown
        } else {
            ValType::Scalar
        },
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}
fn public(mut f: FrontendFunc) -> FrontendFunc {
    f.is_pub = true;
    f
}

fn module_of(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

/// Visits the direct children of an expression built in this file.
fn each_child(e: &mut E, f: &mut impl FnMut(&mut E)) {
    match e {
        E::Let { value, body, .. } => {
            f(value);
            f(body);
        }
        E::Join { body, cont, .. } => {
            f(body);
            f(cont);
        }
        E::If {
            cond,
            then_br,
            else_br,
        } => {
            f(cond);
            f(then_br);
            f(else_br);
        }
        E::Jump { args, .. }
        | E::Prim { args, .. }
        | E::MakeCon { fields: args, .. }
        | E::App { args, .. }
        | E::Closure { captures: args, .. }
        | E::Perform { args, .. } => args.iter_mut().for_each(f),
        E::CallClosure { closure, args, .. } => {
            f(closure);
            args.iter_mut().for_each(f);
        }
        E::Case {
            scrutinee,
            alts,
            default,
        } => {
            f(scrutinee);
            alts.iter_mut().for_each(|a| f(&mut a.body));
            if let Some(d) = default {
                f(d);
            }
        }
        E::Handle {
            body,
            handlers,
            ret,
        } => {
            f(body);
            handlers.iter_mut().for_each(|h| f(&mut h.body));
            if let Some((_, r)) = ret {
                f(r);
            }
        }
        E::TryCatch { body, handler, .. } => {
            f(body);
            f(handler);
        }
        E::Resume(a) | E::Throw(a) => f(a),
        E::Var(_) | E::IntLit(_) | E::UnitLit => {}
        other => panic!("not built here: {other:?}"),
    }
}

// --- interpreter ---

type K<'a> = Rc<dyn Fn(Val<'a>) -> Comp<'a> + 'a>;
type Env<'a> = Rc<BTreeMap<String, Val<'a>>>;

#[derive(Clone)]
enum Val<'a> {
    Int(i64),
    Unit,
    Con(u32, Vec<Val<'a>>),
    Clo(&'a str, Vec<Val<'a>>),
    Cont(K<'a>),
    Join(&'a [String], &'a E, Env<'a>),
}

/// A value, an exception, or an operation with the rest of the computation.
enum Comp<'a> {
    Done(Val<'a>),
    Throw(Val<'a>),
    Op(&'a str, Vec<Val<'a>>, K<'a>),
}

fn bind<'a>(m: Comp<'a>, k: K<'a>) -> Comp<'a> {
    match m {
        Comp::Done(v) => k(v),
        Comp::Throw(v) => Comp::Throw(v),
        Comp::Op(op, args, c) => Comp::Op(op, args, Rc::new(move |v| bind(c(v), k.clone()))),
    }
}

fn extend<'a>(env: &Env<'a>, new: impl IntoIterator<Item = (String, Val<'a>)>) -> Env<'a> {
    let mut map = (**env).clone();
    map.extend(new);
    Rc::new(map)
}

#[derive(Clone, Copy)]
struct Interp<'a> {
    funcs: &'a [FrontendFunc],
}

impl<'a> Interp<'a> {
    fn all(self, es: &'a [E], env: Env<'a>, done: Vec<Val<'a>>, k: ArgsK<'a>) -> Comp<'a> {
        let Some((first, rest)) = es.split_first() else {
            return k(done);
        };
        bind(
            self.eval(first, &env),
            Rc::new(move |v| {
                let mut done = done.clone();
                done.push(v);
                self.all(rest, env.clone(), done, k.clone())
            }),
        )
    }

    fn call(self, name: &str, args: Vec<Val<'a>>) -> Comp<'a> {
        let f = self
            .funcs
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("no function {name}"));
        assert_eq!(f.params.len(), args.len(), "arity of {name}");
        self.eval(
            &f.body,
            &Rc::new(f.params.iter().cloned().zip(args).collect()),
        )
    }

    fn handle(
        self,
        m: Comp<'a>,
        hs: &'a [FrontendHandler],
        ret: Option<&'a (String, Box<E>)>,
        env: Env<'a>,
    ) -> Comp<'a> {
        match (m, ret) {
            (Comp::Done(v), None) => Comp::Done(v),
            (Comp::Throw(v), _) => Comp::Throw(v),
            (Comp::Done(v), Some((name, body))) => {
                self.eval(body, &extend(&env, [(name.clone(), v)]))
            }
            (Comp::Op(op, args, c), _) => {
                let outer = env.clone();
                let k: K<'a> = Rc::new(move |v| self.handle(c(v), hs, ret, env.clone()));
                match hs.iter().find(|h| h.op == op) {
                    None => Comp::Op(op, args, k),
                    Some(h) => {
                        let params = h.params.iter().cloned().zip(args);
                        let k = [("resume".to_owned(), Val::Cont(k))];
                        self.eval(&h.body, &extend(&outer, params.chain(k)))
                    }
                }
            }
        }
    }

    fn catch(self, m: Comp<'a>, name: &'a str, handler: &'a E, env: Env<'a>) -> Comp<'a> {
        match m {
            Comp::Done(v) => Comp::Done(v),
            Comp::Throw(v) => self.eval(handler, &extend(&env, [(name.to_owned(), v)])),
            Comp::Op(op, args, c) => Comp::Op(
                op,
                args,
                Rc::new(move |v| self.catch(c(v), name, handler, env.clone())),
            ),
        }
    }

    fn eval(self, e: &'a E, env: &Env<'a>) -> Comp<'a> {
        let env = env.clone();
        match e {
            E::Var(n) => Comp::Done(env[n].clone()),
            E::IntLit(n) => Comp::Done(Val::Int(*n)),
            E::UnitLit => Comp::Done(Val::Unit),
            E::Let {
                name, value, body, ..
            } => bind(
                self.eval(value, &env),
                Rc::new(move |v| self.eval(body, &extend(&env, [(name.clone(), v)]))),
            ),
            E::Join {
                name,
                params,
                body,
                cont,
            } => {
                let j = Val::Join(params, body, env.clone());
                self.eval(cont, &extend(&env, [(format!("join {name}"), j)]))
            }
            E::Jump { name, args } => {
                let Val::Join(params, body, home) = env[&format!("join {name}")].clone() else {
                    panic!("{name} is not a join")
                };
                self.all(
                    args,
                    env,
                    Vec::new(),
                    Rc::new(move |vs| {
                        self.eval(body, &extend(&home, params.iter().cloned().zip(vs)))
                    }),
                )
            }
            E::If {
                cond,
                then_br,
                else_br,
            } => bind(
                self.eval(cond, &env),
                Rc::new(move |v| {
                    let taken = if number(&v) != 0 { then_br } else { else_br };
                    self.eval(taken, &env)
                }),
            ),
            E::Prim { op, args, .. } => self.all(
                args,
                env,
                Vec::new(),
                Rc::new(move |vs| {
                    let (a, b) = (number(&vs[0]), number(&vs[1]));
                    Comp::Done(Val::Int(match op {
                        PrimOp::Add => a.wrapping_add(b),
                        PrimOp::Sub => a.wrapping_sub(b),
                        PrimOp::Mul => a.wrapping_mul(b),
                        PrimOp::Mod => a % b,
                        PrimOp::Eq => i64::from(a == b),
                        PrimOp::Lt => i64::from(a < b),
                        other => panic!("not used here: {other:?}"),
                    }))
                }),
            ),
            E::MakeCon { tag, fields, .. } => self.all(
                fields,
                env,
                Vec::new(),
                Rc::new(move |vs| Comp::Done(Val::Con(*tag, vs))),
            ),
            E::Case {
                scrutinee,
                alts,
                default,
            } => bind(
                self.eval(scrutinee, &env),
                Rc::new(move |v| {
                    let Val::Con(tag, fields) = v else {
                        panic!("case of a value that is not a constructor")
                    };
                    match alts.iter().find(|a| a.tag == tag) {
                        Some(a) => self.eval(
                            &a.body,
                            &extend(&env, a.bindings.iter().cloned().zip(fields)),
                        ),
                        None => self.eval(default.as_ref().expect("default"), &env),
                    }
                }),
            ),
            E::App { func, args, .. } => self.all(
                args,
                env,
                Vec::new(),
                Rc::new(move |vs| self.call(func, vs)),
            ),
            E::Closure { func, captures } => self.all(
                captures,
                env,
                Vec::new(),
                Rc::new(move |vs| Comp::Done(Val::Clo(func, vs))),
            ),
            E::CallClosure { closure, args, .. } => bind(
                self.eval(closure, &env),
                Rc::new(move |f| {
                    let Val::Clo(func, captures) = f else {
                        panic!("call of a value that is not a closure")
                    };
                    self.all(
                        args,
                        env.clone(),
                        Vec::new(),
                        Rc::new(move |vs| self.call(func, [captures.clone(), vs].concat())),
                    )
                }),
            ),
            E::Perform { op, args, .. } => self.all(
                args,
                env,
                Vec::new(),
                Rc::new(move |vs| Comp::Op(op, vs, Rc::new(Comp::Done))),
            ),
            E::Handle {
                body,
                handlers,
                ret,
            } => self.handle(self.eval(body, &env), handlers, ret.as_ref(), env),
            E::Throw(e) => bind(self.eval(e, &env), Rc::new(Comp::Throw)),
            E::TryCatch {
                body,
                catch_var,
                handler,
            } => self.catch(self.eval(body, &env), catch_var, handler, env),
            E::Resume(arg) => {
                let Val::Cont(k) = env["resume"].clone() else {
                    panic!("resume is not bound")
                };
                bind(self.eval(arg, &env), k)
            }
            other => panic!("not used here: {other:?}"),
        }
    }
}

type ArgsK<'a> = Rc<dyn Fn(Vec<Val<'a>>) -> Comp<'a> + 'a>;

fn number(v: &Val<'_>) -> i64 {
    match v {
        Val::Int(n) => *n,
        _ => panic!("expected a number"),
    }
}

// --- programs ---

#[derive(Clone)]
struct Prog {
    label: String,
    funcs: Vec<FrontendFunc>,
    main: E,
}

fn prog(label: &str, funcs: Vec<FrontendFunc>, main: E) -> Prog {
    Prog {
        label: label.to_owned(),
        funcs,
        main,
    }
}

fn interpret(p: &Prog) -> i64 {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(1 << 28)
            .spawn_scoped(s, || {
                let interp = Interp { funcs: &p.funcs };
                match interp.eval(&p.main, &Rc::new(BTreeMap::new())) {
                    Comp::Done(v) => number(&v),
                    Comp::Throw(_) => panic!("{}: an exception", p.label),
                    Comp::Op(op, ..) => panic!("{}: no handler for {op}", p.label),
                }
            })
            .expect("spawn")
            .join()
            .expect("interpret")
    })
}

/// Gives the functions and the operations of one program their own names.
fn rename(e: &mut E, suffix: &str) {
    match e {
        E::App { func: name, .. } | E::Closure { func: name, .. } | E::Perform { op: name, .. } => {
            name.push_str(suffix);
        }
        E::Handle { handlers, .. } => handlers.iter_mut().for_each(|h| h.op.push_str(suffix)),
        _ => {}
    }
    each_child(e, &mut |c| rename(c, suffix));
}

/// One module that runs every program. `main` returns the number of programs that gave the
/// expected value before the first wrong one.
fn pack(programs: &[(Prog, i64)]) -> FrontendCoreModule {
    let mut funcs = Vec::new();
    let mut main = int(programs.len() as i64);
    for (i, (p, expected)) in programs.iter().enumerate().rev() {
        let suffix = format!("_{i}");
        for f in &p.funcs {
            let mut f = f.clone();
            f.name.push_str(&suffix);
            rename(&mut f.body, &suffix);
            funcs.push(f);
        }
        let mut body = p.main.clone();
        rename(&mut body, &suffix);
        let name = format!("program_{i}");
        funcs.push(func(&name, &[], body));
        main = if_(eq(app(&name, vec![]), *expected), main, int(i as i64));
    }
    funcs.push(public(func("main", &[], main)));
    module_of(funcs)
}

// --- running ---

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0232_{}_{seq}_{name}",
        std::process::id()
    ))
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

fn run_with_timeout(mut cmd: Command) -> Output {
    let mut child = busy_exe::spawn(cmd.stdout(Stdio::piped()).stderr(Stdio::piped()));
    let start = Instant::now();
    loop {
        if child.try_wait().expect("poll child").is_some() {
            return child.wait_with_output().expect("collect output");
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            panic!("did not finish within 60 seconds");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The native target whose executables run on this host, if any.
fn host_native_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

fn run_exe(artifact: &[u8], target: TargetTriple, what: &str) -> Option<String> {
    let wasm = target == TargetTriple::Wasm32Wasip1;
    let wasmtime = if wasm {
        Some(find_tool("wasmtime")?)
    } else {
        None
    };
    let path = temp_file(if wasm { "m.wasm" } else { "m" });
    fs::write(&path, artifact).expect("write");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let cmd = match wasmtime {
        Some(wt) => {
            let mut cmd = Command::new(wt);
            cmd.arg("run").arg(&path);
            cmd
        }
        None => Command::new(&path),
    };
    let run = run_with_timeout(cmd);
    let _ = fs::remove_file(&path);
    assert!(
        run.status.success(),
        "{what}: {:?} {}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    Some(String::from_utf8_lossy(&run.stdout).trim().to_owned())
}

/// Runs the programs with and without the optimizer, for Wasm and this host.
fn assert_values(programs: &[(Prog, i64)]) {
    for (n, part) in programs.chunks(40).enumerate() {
        let module = pack(part);
        for optimize in [true, false] {
            for target in [Some(TargetTriple::Wasm32Wasip1), host_native_target()]
                .into_iter()
                .flatten()
            {
                let what = format!(
                    "part {n} ({} to {}) {target:?} optimize={optimize}",
                    part[0].0.label,
                    part[part.len() - 1].0.label
                );
                let opts = CompileOptions {
                    target,
                    optimize,
                    emit: EmitKind::Exe,
                    ..CompileOptions::default()
                };
                let out = compile_frontend_core(&module, &opts)
                    .unwrap_or_else(|e| panic!("{what}: {e:?}"));
                let Some(got) = run_exe(&out.artifact, target, &what) else {
                    continue;
                };
                let right: usize = got.parse().unwrap_or_else(|_| panic!("{what}: {got}"));
                assert!(
                    right == part.len(),
                    "{what}: {} is not {}: {:?}",
                    part[right].0.label,
                    part[right].1,
                    part[right].0.main
                );
            }
        }
    }
}

/// Checks the interpreter against values computed by hand, then the compiler.
fn assert_known(programs: Vec<(Prog, i64)>) {
    for (p, expected) in &programs {
        assert_eq!(interpret(p), *expected, "interpreter: {}", p.label);
    }
    assert_values(&programs);
}

fn assert_interpreted(programs: Vec<Prog>) {
    let programs: Vec<_> = programs
        .into_iter()
        .map(|p| {
            let v = interpret(&p);
            (p, v)
        })
        .collect();
    assert_values(&programs);
}

fn mcore(p: &Prog, optimize: bool) -> String {
    let mut funcs = p.funcs.clone();
    funcs.push(public(func("main", &[], p.main.clone())));
    let opts = CompileOptions {
        optimize,
        emit_ir_dumps: true,
        ..CompileOptions::default()
    };
    compile_frontend_core(&module_of(funcs), &opts)
        .unwrap_or_else(|e| panic!("{}: {e:?}", p.label))
        .mcore_ir
}

/// The text of one function in an mCore dump.
fn function<'a>(dump: &'a str, name: &str) -> &'a str {
    dump.split("fn ")
        .find(|f| f.starts_with(&format!("{name}(")))
        .unwrap_or_else(|| panic!("no {name} in {dump}"))
}

// --- library functions of the programs ---

fn map_fn() -> FrontendFunc {
    func(
        "map",
        &["f", "xs"],
        uncons(
            var("xs"),
            "h",
            "t",
            cons(
                call(var("f"), vec![var("h")]),
                app("map", vec![var("f"), var("t")]),
            ),
            nil(),
        ),
    )
}
fn sum_fn() -> FrontendFunc {
    func(
        "sum",
        &["xs"],
        uncons(
            var("xs"),
            "h",
            "t",
            add(var("h"), app("sum", vec![var("t")])),
            int(0),
        ),
    )
}
fn sum_map(f: E, a: E, b: E) -> E {
    app("sum", vec![app("map", vec![f, cons(a, cons(b, nil()))])])
}
/// `loop n s = if n == 0 then s else loop (n - 1) (perform B.b s)`
fn loop_fn() -> FrontendFunc {
    func(
        "loop",
        &["n", "s"],
        if_(
            eq(var("n"), 0),
            var("s"),
            app("loop", vec![pred("n"), perf("B.b", var("s"))]),
        ),
    )
}
/// A loop of 1,000 turns in a handler that adds one in each turn.
fn handled_loop() -> E {
    with(
        app("loop", vec![int(1_000), int(0)]),
        "B.b",
        resume(add(var("n"), int(1))),
    )
}
/// `both x = perform A.a x + perform B.b x`
fn both_fn() -> FrontendFunc {
    func(
        "both",
        &["x"],
        add(perf("A.a", var("x")), perf("B.b", var("x"))),
    )
}
/// `(resume (n * 10)) + 1`
fn general() -> E {
    add(resume(mul(var("n"), 10)), int(1))
}

// --- tests ---

/// The rows of "起きる条件" in the ADR that do not call closures.
fn failing_conditions() -> Vec<(Prog, i64)> {
    let tick = |n| perf("Count.tick", int(n));
    vec![
        (
            prog(
                "context",
                vec![],
                with(
                    with(
                        add(tick(1), perf("Say.say", int(2))),
                        "Count.tick",
                        add(resume(var("n")), int(1)),
                    ),
                    "Say.say",
                    resume(mul(var("n"), 10)),
                ),
            ),
            22,
        ),
        (
            prog(
                "return clause performs",
                vec![],
                with(
                    handle(
                        tick(1),
                        Some(("x", add(var("x"), tick(1000)))),
                        vec![clause(
                            "Count.tick",
                            "n",
                            add(resume(add(var("n"), int(100))), int(1)),
                        )],
                    ),
                    "Count.tick",
                    resume(add(var("n"), int(1))),
                ),
            ),
            1103,
        ),
        (
            prog(
                "clause performs its own operation",
                vec![],
                with(
                    with(
                        add(perf("A.a", int(1)), perf("A.a", int(2))),
                        "A.a",
                        resume(perf("A.a", var("n"))),
                    ),
                    "A.a",
                    general(),
                ),
            ),
            32,
        ),
        (
            prog(
                "clause of a called function performs",
                vec![both_fn()],
                with(
                    with(
                        app("both", vec![int(1)]),
                        "A.a",
                        resume(perf("B.b", var("n"))),
                    ),
                    "B.b",
                    general(),
                ),
            ),
            22,
        ),
        (
            prog(
                "clause resumes in two of three branches",
                vec![],
                with(
                    perf("A.a", int(7)),
                    "A.a",
                    join(
                        "third",
                        &["m"],
                        resume(var("m")),
                        if_(
                            eq(var("n"), 1),
                            int(0),
                            if_(
                                eq(var("n"), 7),
                                add(resume(int(2)), int(1)),
                                jump("third", vec![var("n")]),
                            ),
                        ),
                    ),
                ),
            ),
            3,
        ),
    ]
}

#[test]
fn adr0232_i1_nested_handlers_reach_the_right_clause() {
    let a = |n| perf("A.a", int(n));
    let b = |n| perf("B.b", int(n));
    let plus = |k| resume(add(var("n"), int(k)));
    let times = || resume(mul(var("n"), 10));
    let mut rows = failing_conditions();
    rows.extend([
        (
            prog(
                "inner handler, then outer",
                vec![],
                with(add(with(a(1), "A.a", plus(1)), a(1)), "A.a", times()),
            ),
            12,
        ),
        (
            prog(
                "perform after resume",
                vec![],
                with(
                    with(a(1), "A.a", add(plus(1), perf("A.a", var("n")))),
                    "A.a",
                    times(),
                ),
            ),
            12,
        ),
        (
            prog(
                "perform in the argument of resume",
                vec![],
                with(
                    with(a(1), "A.a", add(resume(perf("B.b", var("n"))), int(1))),
                    "B.b",
                    add(times(), int(2)),
                ),
            ),
            13,
        ),
        (
            prog(
                "inlined clause leaves the inner handler alone",
                vec![func("f", &["x"], add(perf("B.b", var("x")), int(1)))],
                with(
                    add(with(b(1), "B.b", plus(100)), app("f", vec![int(1)])),
                    "B.b",
                    plus(10),
                ),
            ),
            113,
        ),
    ]);
    assert_known(rows);

    let branches = |n| {
        prog(
            &format!("three kinds of branches at {n}"),
            vec![],
            with(
                add(a(n), int(5)),
                "A.a",
                if_(
                    eq(var("n"), 0),
                    resume(int(20)),
                    if_(
                        eq(var("n"), 1),
                        add(resume(int(30)), int(1)),
                        mul(var("n"), 100),
                    ),
                ),
            ),
        )
    };
    let loop_in_general = prog(
        "a function that yields calls the loop",
        vec![
            loop_fn(),
            func(
                "outer",
                &["x"],
                add(perf("A.a", var("x")), app("loop", vec![int(100), var("x")])),
            ),
        ],
        with(
            with(app("outer", vec![int(1)]), "A.a", general()),
            "B.b",
            plus(1),
        ),
    );
    let loop_in_two_handlers = prog(
        "the loop reaches a clause that performs a general operation",
        vec![loop_fn()],
        add(
            with(
                with(
                    app("loop", vec![int(100), int(0)]),
                    "B.b",
                    resume(perf("A.a", var("n"))),
                ),
                "A.a",
                add(plus(2), int(1)),
            ),
            handled_loop(),
        ),
    );
    assert_interpreted(vec![
        branches(0),
        branches(1),
        branches(2),
        loop_in_general,
        loop_in_two_handlers,
    ]);
}

/// The catch of a `try` covers the rest of its body after an operation, but not the rest of
/// its handler.
#[test]
fn adr0232_i1_exceptions_leave_their_handler() {
    let a = |e| perf("A.a", e);
    // Each operation adds 1000 to the result, so that the values count them.
    let counted = |body| with(body, "A.a", add(resume(mul(var("n"), 10)), int(1000)));
    let rethrow = func(
        "rethrow",
        &["n"],
        try_(
            throw(var("n")),
            "e",
            let_("x", a(var("e")), throw(add(var("x"), int(1)))),
        ),
    );
    let finally = func(
        "finally",
        &["fin", "action"],
        let_(
            "r",
            try_(
                call(var("action"), vec![int(0)]),
                "e",
                let_("_", call(var("fin"), vec![int(1)]), throw(var("e"))),
            ),
            let_("_", call(var("fin"), vec![int(2)]), var("r")),
        ),
    );
    let fin = func("fin", &["n"], a(var("n")));
    let fails = func("fails", &["n"], throw(add(a(var("n")), int(5))));
    let returns = func("returns", &["n"], add(a(var("n")), int(5)));
    let finally_with = |action| app("finally", vec![clo("fin", vec![]), clo(action, vec![])]);
    let finally_funcs = |action: &FrontendFunc| vec![finally.clone(), fin.clone(), action.clone()];
    let again = func(
        "again",
        &["n"],
        with(a(var("n")), "A.a", add(a(add(var("n"), int(1))), int(3))),
    );
    assert_known(vec![
        (
            prog(
                "rethrow after an operation",
                vec![rethrow.clone()],
                counted(try_(
                    app("rethrow", vec![int(1)]),
                    "e",
                    add(var("e"), int(7)),
                )),
            ),
            1018,
        ),
        (
            prog(
                "rethrow to a handler with an operation",
                vec![rethrow.clone()],
                counted(try_(
                    try_(
                        app("rethrow", vec![int(1)]),
                        "e",
                        let_("x", a(var("e")), throw(add(var("x"), int(2)))),
                    ),
                    "e",
                    add(a(var("e")), int(3)),
                )),
            ),
            4123,
        ),
        (
            prog(
                "finally after an exception",
                finally_funcs(&fails),
                counted(try_(finally_with("fails"), "e", add(var("e"), int(7)))),
            ),
            2012,
        ),
        (
            prog(
                "finally after a value",
                finally_funcs(&returns),
                counted(try_(finally_with("returns"), "e", int(7))),
            ),
            2005,
        ),
        (
            prog(
                "rethrow through a nested handler",
                vec![rethrow],
                counted(try_(
                    with(app("rethrow", vec![int(1)]), "B.b", resume(var("n"))),
                    "e",
                    a(var("e")),
                )),
            ),
            2110,
        ),
        (
            prog(
                "a clause performs its own operation again",
                vec![again.clone()],
                counted(app("again", vec![int(1)])),
            ),
            1023,
        ),
        (
            prog(
                "a clause performs its own operation again under a catch",
                vec![again],
                counted(try_(
                    let_("x", app("again", vec![int(1)]), throw(var("x"))),
                    "e",
                    a(var("e")),
                )),
            ),
            2230,
        ),
    ]);
}

#[test]
fn adr0232_i1_clause_that_resumes_twice_stays_an_error() {
    let p = with(
        perf("A.a", int(1)),
        "A.a",
        add(resume(var("n")), resume(var("n"))),
    );
    for optimize in [true, false] {
        let opts = CompileOptions {
            optimize,
            ..CompileOptions::default()
        };
        let m = module_of(vec![public(func("main", &[], p.clone()))]);
        let err = compile_frontend_core(&m, &opts).expect_err("two resumes on one path");
        let text = format!("{err:?}");
        assert!(
            text.contains("unlowered algebraic effect handle/resume"),
            "{text}"
        );
    }
}

#[test]
fn adr0232_i2_closure_calls_mix_pure_and_effectful_functions() {
    let id = || func("id", &["y"], var("y"));
    let inc = || func("inc", &["y"], add(var("y"), int(1)));
    let performs = |name, op| func(name, &["y"], perf(op, var("y")));
    let nt = func(
        "nt",
        &["f", "x"],
        with(
            call(var("f"), vec![var("x")]),
            "A.a",
            add(resume(add(var("n"), int(2))), int(3)),
        ),
    );
    let notes = func(
        "notes",
        &["action"],
        handle(
            call(var("action"), vec![E::UnitLit]),
            Some(("r", int(0))),
            vec![clause(
                "Log.note",
                "n",
                add(var("n"), mul(resume(E::UnitLit), 10)),
            )],
        ),
    );
    // ap h k x = if k == 0 then handle (h x) with { B.b n -> resume (n + 100) } else ap h (k-1) x
    let ap = func(
        "ap",
        &["h", "k", "x"],
        if_(
            eq(var("k"), 0),
            with(
                call(var("h"), vec![var("x")]),
                "B.b",
                resume(add(var("n"), int(100))),
            ),
            app("ap", vec![var("h"), pred("k"), var("x")]),
        ),
    );
    assert_known(vec![
        (
            prog(
                "one function calls a pure and an effectful closure",
                vec![id(), performs("pa", "A.a"), nt],
                add(
                    app("nt", vec![clo("id", vec![]), int(3)]),
                    app("nt", vec![clo("pa", vec![]), int(1)]),
                ),
            ),
            9,
        ),
        (
            prog(
                "map with a pure and an effectful closure",
                vec![inc(), performs("pa", "A.a"), map_fn(), sum_fn()],
                add(
                    sum_map(clo("inc", vec![]), int(1), int(2)),
                    with(sum_map(clo("pa", vec![]), int(1), int(2)), "A.a", general()),
                ),
            ),
            37,
        ),
        (
            prog(
                "a clause that adds to ten times the rest",
                vec![
                    func("done", &["u", "v"], var("v")),
                    func(
                        "noted",
                        &["n"],
                        app("done", vec![perf("Log.note", var("n")), var("n")]),
                    ),
                    func("go", &["u"], app("noted", vec![int(1)])),
                    notes,
                ],
                app("notes", vec![clo("go", vec![])]),
            ),
            1,
        ),
        (
            prog(
                "a closure finds the handler around its call",
                vec![performs("pb", "B.b"), ap],
                with(
                    add(
                        app("ap", vec![clo("pb", vec![]), int(2), int(1)]),
                        perf("B.b", int(1)),
                    ),
                    "B.b",
                    resume(add(var("n"), int(10))),
                ),
            ),
            112,
        ),
    ]);
}

#[test]
fn adr0232_i2_general_handler_can_apply_no_arguments() {
    let p = prog(
        "zero- and one-argument applications share a general handler",
        vec![func("one", &["x"], perf("A.a", var("x")))],
        with(
            let_(
                "partial",
                call(clo("one", vec![]), vec![]),
                call(var("partial"), vec![int(3)]),
            ),
            "A.a",
            general(),
        ),
    );
    assert_values(&[(p, 31)]);
}

/// A closure reaches its call through a closure, a list, an operation, an answer or an exception.
/// `pa` makes the closures around it return the bounce form.
#[test]
fn closures_that_no_named_call_passes_on_return_their_values() {
    let eight = || func("eight", &["u"], int(8));
    let run = || func("run", &["f"], call(var("f"), vec![E::UnitLit]));
    let run_n = || call(var("n"), vec![E::UnitLit]);
    // Each program holds only the functions that it calls, so a handler receives every operation.
    let cases = [
        (
            "a closure",
            vec![
                eight(),
                run(),
                func("pass", &["g"], call(var("g"), vec![clo("eight", vec![])])),
            ],
            app("pass", vec![clo("run", vec![])]),
        ),
        (
            "a list",
            vec![eight(), run(), map_fn(), sum_fn()],
            app(
                "sum",
                vec![app(
                    "map",
                    vec![clo("run", vec![]), cons(clo("eight", vec![]), nil())],
                )],
            ),
        ),
        (
            "an operation",
            vec![
                eight(),
                func("send", &["u"], perf("C.c", clo("eight", vec![]))),
            ],
            with(app("send", vec![E::UnitLit]), "C.c", resume(run_n())),
        ),
        (
            "an answer",
            vec![
                eight(),
                func(
                    "ask",
                    &["u"],
                    call(perf("D.d", E::UnitLit), vec![E::UnitLit]),
                ),
            ],
            with(
                app("ask", vec![E::UnitLit]),
                "D.d",
                resume(clo("eight", vec![])),
            ),
        ),
        (
            "an answer that is called outside the handler",
            vec![
                eight(),
                FrontendFunc {
                    ret_type: ValType::Unknown,
                    ..func("ask", &["u"], perf("D.d", var("u")))
                },
            ],
            call(
                with(
                    app("ask", vec![E::UnitLit]),
                    "D.d",
                    resume(clo("eight", vec![])),
                ),
                vec![E::UnitLit],
            ),
        ),
        (
            "an exception",
            vec![eight(), func("fail", &["u"], throw(clo("eight", vec![])))],
            try_(app("fail", vec![E::UnitLit]), "n", run_n()),
        ),
    ];
    assert_known(
        cases
            .into_iter()
            .map(|(label, mut funcs, body)| {
                funcs.push(func("pa", &["y"], perf("A.a", var("y"))));
                funcs.push(func("one", &["h"], call(var("h"), vec![int(1)])));
                let mixed = with(
                    add(body, app("one", vec![clo("pa", vec![])])),
                    "A.a",
                    add(resume(var("n")), int(0)),
                );
                (prog(label, funcs, mixed), 9)
            })
            .collect(),
    );
}

#[test]
fn adr0232_i3_clause_variables_keep_their_binding() {
    // Every binder is `n`: a parameter, two clauses, two `let`s, and a join parameter.
    let body = add(
        let_("n", int(3), perf("A.a", add(var("n"), int(1)))),
        let_(
            "n",
            perf("B.b", var("n")),
            add(perf("A.a", var("n")), var("n")),
        ),
    );
    let named = |outer_general: bool| {
        let clause_b = let_("n", mul(var("n"), 3), resume(var("n")));
        let nest = with(
            with(
                body.clone(),
                "A.a",
                join(
                    "j",
                    &["n"],
                    add(resume(var("n")), var("n")),
                    if_(
                        eq(var("n"), 4),
                        jump("j", vec![add(var("n"), int(50))]),
                        resume(perf("B.b", var("n"))),
                    ),
                ),
            ),
            "B.b",
            if outer_general {
                add(clause_b, var("n"))
            } else {
                clause_b
            },
        );
        prog(
            &format!("one name, outer clause general: {outer_general}"),
            vec![func("f", &["n"], add(nest, var("n")))],
            app("f", vec![int(2)]),
        )
    };
    assert_interpreted(vec![named(true), named(false)]);
}

/// A recursive call that is not in tail position, next to a call whose argument holds a `case`
/// with guards. The CPS conversion must leave the join in the argument alone.
fn guarded_case() -> FrontendCoreModule {
    let guards = join(
        "fall",
        &[],
        var("k"),
        if_(
            eq(prim(PrimOp::Mod, var("n"), int(3)), 0),
            jump("fall", vec![]),
            if_(
                eq(prim(PrimOp::Mod, var("n"), int(2)), 0),
                jump("fall", vec![]),
                int(1),
            ),
        ),
    );
    let mut g = func("g", &["x"], mul(var("x"), 2));
    g.inline_hint = InlineHint::Never;
    let f = func(
        "f",
        &["n", "k"],
        if_(
            eq(var("n"), 0),
            int(0),
            add(app("g", vec![guards]), app("f", vec![pred("n"), var("k")])),
        ),
    );
    module_of(vec![
        g,
        f,
        public(func("main", &[], app("f", vec![int(12), int(10)]))),
    ])
}

/// The 64-bit FNV-1a hash.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn adr0232_i4_i5_unchanged_lowering() {
    let tail_loop = prog("tail loop", vec![loop_fn()], handled_loop());
    for optimize in [true, false] {
        let dump = mcore(&tail_loop, optimize);
        assert!(!dump.contains("__EffYield"), "{dump}");
        assert!(dump.contains("__EvidenceVec"), "{dump}");
    }

    // This ADR left the lengths and hashes as they were (main at aab83c97). ADR 0264 then changed
    // them: a trampoline keeps its cells in one fixed place.
    // A change to the code generators changes them; the numbers of joins must stay. ADR 0209 adds
    // the exported `__mimoid_collect_cycles`, 30 bytes, to every Wasm library.
    let golden = [
        (
            TargetTriple::Aarch64AppleDarwin,
            true,
            0,
            11_759,
            1_632_880_892_735_967_654,
        ),
        (
            TargetTriple::Aarch64AppleDarwin,
            false,
            0,
            12_359,
            1_150_822_219_180_240_841,
        ),
        (
            TargetTriple::X86_64UnknownLinuxGnu,
            true,
            0,
            14_096,
            1_241_392_596_207_668_049,
        ),
        (
            TargetTriple::X86_64UnknownLinuxGnu,
            false,
            0,
            14_704,
            7_772_536_172_614_659_620,
        ),
        (
            TargetTriple::Wasm32Wasip1,
            true,
            0,
            6_705,
            1_418_545_318_653_415_780,
        ),
        (
            TargetTriple::Wasm32Wasip1,
            false,
            0,
            7_392,
            1_881_931_273_538_527_495,
        ),
    ];
    let mut got = Vec::new();
    for target in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::Wasm32Wasip1,
    ] {
        for optimize in [true, false] {
            let opts = CompileOptions {
                target,
                optimize,
                // An executable also holds the size of its first arena, which a test build can change.
                emit: EmitKind::Obj,
                emit_ir_dumps: true,
                ..CompileOptions::default()
            };
            let out = compile_frontend_core(&guarded_case(), &opts).expect("compile");
            got.push((
                target,
                optimize,
                out.mcore_ir.matches("fn __tr_join_").count(),
                out.artifact.len(),
                fnv1a(&out.artifact),
            ));
        }
    }
    assert_eq!(got, golden);
}

#[test]
fn adr0232_i6_tail_loops_keep_evidence() {
    let one = |op| perf(op, int(1));
    let b_plus = |body| with(body, "B.b", resume(add(var("n"), int(1))));
    let a_general = |body| with(body, "A.a", general());
    let loop_call = || app("loop", vec![int(1_000), int(0)]);
    let rows = vec![
        prog(
            "a function performs both operations in another handler",
            vec![loop_fn(), both_fn()],
            add(b_plus(a_general(app("both", vec![int(1)]))), handled_loop()),
        ),
        prog(
            "the same handler as the loop",
            vec![loop_fn(), both_fn()],
            b_plus(add(a_general(app("both", vec![int(1)])), loop_call())),
        ),
        prog(
            "the handler of the loop in a function that yields",
            vec![
                loop_fn(),
                func("q", &["x"], add(perf("A.a", var("x")), handled_loop())),
            ],
            a_general(app("q", vec![int(1)])),
        ),
        prog(
            "the clause of another handler performs a general operation",
            vec![loop_fn()],
            add(
                a_general(with(one("B.b"), "B.b", resume(perf("A.a", var("n"))))),
                handled_loop(),
            ),
        ),
    ];
    for p in &rows {
        for optimize in [true, false] {
            let dump = mcore(p, optimize);
            let f = function(&dump, "loop");
            let what = format!("{} optimize={optimize}: {f}", p.label);
            assert!(f.starts_with("loop(__ev_vec"), "{what}");
            assert!(!f.contains("__EffYield"), "{what}");
        }
    }
    assert_interpreted(rows);
}

#[test]
fn adr0232_i7_heap_is_released() {
    let Some(node) = find_tool("node") else {
        return;
    };
    let branchy = if_(
        eq(var("n"), -1),
        int(0),
        let_("r", resume(add(var("n"), int(1))), var("r")),
    );
    let yields = |body| with(body, "B.b", branchy.clone());
    let nested = |body| with(yields(body), "A.a", add(resume(var("n")), int(1)));
    let two = func(
        "two",
        &["n", "s"],
        if_(
            eq(var("n"), 0),
            var("s"),
            app("two", vec![pred("n"), perf("B.b", perf("A.a", var("s")))]),
        ),
    );
    let rows = [
        prog(
            "a loop that yields",
            vec![loop_fn()],
            yields(app("loop", vec![int(1_000), int(0)])),
        ),
        prog(
            "a loop in two handlers",
            vec![two],
            nested(app("two", vec![int(1_000), int(0)])),
        ),
    ];
    for p in rows {
        let expected = interpret(&p);
        let mut funcs = p.funcs.clone();
        funcs.push(public(func("check", &[], p.main.clone())));
        for optimize in [true, false] {
            let opts = CompileOptions {
                target: TargetTriple::Wasm32UnknownUnknown,
                emit: EmitKind::StaticLib,
                optimize,
                ..CompileOptions::for_embedding()
            };
            let out = compile_frontend_core(&module_of(funcs.clone()), &opts).expect("compile");
            let path = temp_file("heap.wasm");
            fs::write(&path, &out.wasm).expect("write");
            let js = "const e = new WebAssembly.Instance(new WebAssembly.Module(\
                      require('fs').readFileSync(process.argv[1]))).exports;\
                      const a = e.__mimoid_heap_in_use(); const r = e.check();\
                      console.log(`${r} ${e.__mimoid_heap_in_use() - a}`)";
            let mut cmd = Command::new(&node);
            cmd.arg("-e").arg(js).arg(&path);
            let run = run_with_timeout(cmd);
            let _ = fs::remove_file(&path);
            assert_eq!(
                String::from_utf8_lossy(&run.stdout).trim(),
                format!("{expected} 0"),
                "{} optimize={optimize} {}",
                p.label,
                String::from_utf8_lossy(&run.stderr)
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Tail,
    General,
    Abort,
}
const KINDS: [Kind; 3] = [Kind::Tail, Kind::General, Kind::Abort];
/// What a clause does with its variable: nothing, `perform A.a`, or `perform B.b`.
const USES: [Option<&str>; 3] = [None, Some("A.a"), Some("B.b")];

fn used(what: Option<&str>, name: &str) -> E {
    match what {
        Some(op) => perf(op, var(name)),
        None => var(name),
    }
}

fn small_nest(
    body: E,
    (inner, inner_use, ret): (Kind, Option<&str>, Option<&str>),
    outer: Kind,
    (middle, middle_use): (Kind, Option<&str>),
) -> E {
    let level = |body, op, n, kind, what: Option<&str>, ret: Option<&str>| {
        let arg = match what {
            Some(_) => used(what, n),
            None => add(var(n), int(3)),
        };
        let clause_body = match kind {
            Kind::Tail => resume(arg),
            Kind::General => add(resume(arg), int(100)),
            Kind::Abort => arg,
        };
        handle(
            body,
            Some(("r", used(ret, "r"))),
            vec![clause(op, n, clause_body)],
        )
    };
    let first = level(body, "A.a", "n", inner, inner_use, ret);
    let second = level(first, "B.b", "m", middle, middle_use, None);
    level(second, "A.a", "n", outer, None, None)
}

#[test]
fn adr0232_i1_every_small_nest() {
    let lit = |n| app("i", vec![int(n)]);
    let a = |e| perf("A.a", e);
    let b = |e| perf("B.b", e);
    let bodies = [
        ("two", add(a(lit(1)), a(lit(2)))),
        ("both", add(a(lit(1)), b(lit(2)))),
        ("nested", a(b(lit(1)))),
        ("call", app("both", vec![lit(1)])),
        ("map", sum_map(clo("pa", vec![]), lit(1), lit(2))),
    ];
    let mut identity = func("i", &["x"], var("x"));
    identity.inline_hint = InlineHint::Never;
    let library = [
        identity,
        both_fn(),
        func("pa", &["y"], a(var("y"))),
        map_fn(),
        sum_fn(),
    ];
    let outers = [Kind::Tail, Kind::General];
    let mut programs = Vec::new();
    for (name, body) in &bodies {
        for inner in KINDS {
            for (inner_use, ret) in USES.iter().flat_map(|u| USES.map(|r| (*u, r))) {
                for (outer, middle) in outers.iter().flat_map(|o| outers.map(|m| (*o, m))) {
                    for middle_use in [None, Some("A.a")] {
                        let main = small_nest(
                            body.clone(),
                            (inner, inner_use, ret),
                            outer,
                            (middle, middle_use),
                        );
                        programs.push(reachable(prog(
                            &format!(
                                "{name} {inner:?} {inner_use:?} {ret:?} {middle:?} {middle_use:?} {outer:?}"
                            ),
                            library.to_vec(),
                            main,
                        )));
                    }
                }
            }
        }
    }
    assert_eq!(programs.len(), 1080);
    assert_interpreted(programs);
}

/// Drops the functions that `main` does not reach. Without the optimizer, an unused function that
/// performs an operation is a compile error.
fn reachable(mut p: Prog) -> Prog {
    fn names(e: &E, out: &mut Vec<String>) {
        if let E::App { func, .. } | E::Closure { func, .. } = e {
            out.push(func.clone());
        }
        each_child(&mut e.clone(), &mut |c| names(c, out));
    }
    let mut seen = BTreeSet::new();
    let mut todo = Vec::new();
    names(&p.main, &mut todo);
    while let Some(name) = todo.pop() {
        if seen.insert(name.clone()) {
            let f = p.funcs.iter().find(|f| f.name == name).expect("function");
            names(&f.body, &mut todo);
        }
    }
    p.funcs.retain(|f| seen.contains(&f.name));
    p
}

/// Splitmix64.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n
    }
    fn pick<T: Clone>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len() as u64) as usize].clone()
    }
}

/// The effects that a place may perform.
type Row = Vec<&'static str>;

struct Gen {
    rng: Rng,
    /// Every binder takes one of three names.
    reuse_names: bool,
    /// Every clause is tail-resumptive and most calls pass a closure.
    closures: bool,
    fresh: usize,
    handles: usize,
    funcs: Vec<FrontendFunc>,
    rows: Vec<(String, Row)>,
}

impl Gen {
    fn name(&mut self) -> String {
        if self.reuse_names {
            return self.rng.pick(&["x", "n", "m"]).to_owned();
        }
        self.fresh += 1;
        format!("v{}", self.fresh)
    }

    fn leaf(&mut self, env: &[String]) -> E {
        if !env.is_empty() && self.rng.below(3) > 0 {
            return var(&self.rng.pick(env));
        }
        let n = int(self.rng.below(9) as i64);
        if self.rng.below(2) == 0 {
            app("i", vec![n])
        } else {
            n
        }
    }

    fn bound(env: &[String], name: &str) -> Vec<String> {
        let mut env = env.to_vec();
        if !env.iter().any(|v| v == name) {
            env.push(name.to_owned());
        }
        env
    }

    /// `effect` handled around a body, with a clause for each of its two operations.
    fn handled(&mut self, depth: u32, env: &[String], row: &Row) -> E {
        self.handles += 1;
        let effect = self.rng.pick(&["A", "B"]);
        let mut inner = row.clone();
        if !inner.contains(&effect) {
            inner.push(effect);
        }
        let body = self.expr(depth - 1, env, &inner);
        let r = self.name();
        let ret = self.expr(depth.saturating_sub(2), &Self::bound(env, &r), row);
        let handlers = ["a", "g"]
            .map(|op| {
                let n = self.name();
                let env = Self::bound(env, &n);
                let arg = self.expr(depth.saturating_sub(2), &env, row);
                let kind = if self.closures { 0 } else { self.rng.below(5) };
                let body = match kind {
                    0 | 1 => resume(arg),
                    2 => add(resume(arg), self.expr(depth.saturating_sub(2), &env, row)),
                    3 => arg,
                    _ => {
                        self.fresh += 1;
                        let k = format!("k{}", self.fresh);
                        join(
                            &k,
                            &["p"],
                            resume(add(var("p"), var(&n))),
                            if_(
                                prim(PrimOp::Lt, var(&n), int(3)),
                                jump(&k, vec![arg]),
                                if_(
                                    prim(PrimOp::Lt, var(&n), int(6)),
                                    add(resume(var(&n)), int(7)),
                                    var(&n),
                                ),
                            ),
                        )
                    }
                };
                clause(&format!("{effect}.{op}"), &n, body)
            })
            .into();
        handle(body, Some((&r, ret)), handlers)
    }

    /// A closure over the whole scope, or a named function.
    fn closure(&mut self, depth: u32, env: &[String], row: &Row) -> E {
        let named: Vec<String> = self.callable(row);
        if !named.is_empty() && self.rng.below(3) == 0 {
            return clo(&self.rng.pick(&named), vec![]);
        }
        let y = self.name();
        let captures: Vec<String> = env.iter().filter(|v| **v != y).cloned().collect();
        let mut params = captures.clone();
        params.push(y);
        let body = self.expr(depth - 1, &params, row);
        self.fresh += 1;
        let name = format!("lambda{}", self.fresh);
        let params: Vec<&str> = params.iter().map(String::as_str).collect();
        self.funcs.push(func(&name, &params, body));
        clo(&name, captures.iter().map(|v| var(v)).collect())
    }

    fn callable(&self, row: &Row) -> Vec<String> {
        self.rows
            .iter()
            .filter(|(_, r)| r.iter().all(|e| row.contains(e)))
            .map(|(n, _)| n.clone())
            .collect()
    }

    fn higher_order(&mut self, depth: u32, env: &[String], row: &Row) -> E {
        match self.rng.below(4) {
            0 => {
                let f = self.closure(depth, env, row);
                let a = self.leaf(env);
                sum_map(f, a, self.expr(depth - 1, env, row))
            }
            1 => {
                let mut inner = row.clone();
                if !inner.contains(&"A") {
                    inner.push("A");
                }
                let f = self.closure(depth, env, &inner);
                app("handling", vec![f, int(2), self.expr(depth - 1, env, row)])
            }
            _ => {
                let f = self.closure(depth, env, row);
                app("apply", vec![f, int(2), self.expr(depth - 1, env, row)])
            }
        }
    }

    fn expr(&mut self, depth: u32, env: &[String], row: &Row) -> E {
        if depth == 0 {
            return self.leaf(env);
        }
        let d = depth - 1;
        match self.rng.below(12) {
            0 | 1 if !row.is_empty() => {
                let effect = self.rng.pick(row);
                let op = self.rng.pick(&["a", "g"]);
                perf(&format!("{effect}.{op}"), self.expr(d, env, row))
            }
            2 | 3 => add(self.expr(d, env, row), self.expr(d, env, row)),
            4 => {
                let n = self.name();
                let value = self.expr(d, env, row);
                let_(&n, value, self.expr(d, &Self::bound(env, &n), row))
            }
            5 => {
                let n = self.name();
                let value = self.expr(d, env, row);
                let env = Self::bound(env, &n);
                let shared = self.expr(d, &env, row);
                let other = self.expr(d, &env, row);
                self.fresh += 1;
                let s = format!("s{}", self.fresh);
                let_(
                    &n,
                    value,
                    join(
                        &s,
                        &[],
                        shared,
                        if_(
                            prim(PrimOp::Lt, var(&n), int(4)),
                            jump(&s, vec![]),
                            if_(eq(var(&n), 5), jump(&s, vec![]), other),
                        ),
                    ),
                )
            }
            6 => {
                let (h, t) = (self.name(), "rest");
                let cell = if_(
                    prim(PrimOp::Lt, self.leaf(env), int(5)),
                    nil(),
                    cons(self.expr(d, env, row), nil()),
                );
                let some = self.expr(d, &Self::bound(env, &h), row);
                uncons(cell, &h, t, some, self.expr(d, env, row))
            }
            7 if !self.closures => {
                let callable = self.callable(row);
                if callable.is_empty() {
                    return self.leaf(env);
                }
                app(&self.rng.pick(&callable), vec![self.expr(d, env, row)])
            }
            7 | 8 => self.higher_order(depth, env, row),
            _ if self.handles < 12 => self.handled(depth, env, row),
            _ => self.leaf(env),
        }
    }
}

fn random_program(seed: u64, closures: bool) -> Prog {
    let mut g = Gen {
        rng: Rng(seed),
        reuse_names: seed.is_multiple_of(2),
        closures,
        fresh: 0,
        handles: 0,
        funcs: Vec::new(),
        rows: Vec::new(),
    };
    let mut identity = func("i", &["x"], var("x"));
    identity.inline_hint = InlineHint::Never;
    // apply f k x = if k == 0 then f x + 1 else apply f (k - 1) x
    let step = |name: &str, last: E| {
        func(
            name,
            &["f", "k", "x"],
            if_(
                eq(var("k"), 0),
                last,
                app(name, vec![var("f"), pred("k"), var("x")]),
            ),
        )
    };
    let call_f = || call(var("f"), vec![var("x")]);
    g.funcs.extend([
        identity,
        map_fn(),
        sum_fn(),
        step("apply", add(call_f(), int(1))),
        step(
            "handling",
            handle(
                call_f(),
                Some(("r", add(var("r"), int(1)))),
                vec![
                    clause("A.a", "n", resume(add(var("n"), int(2)))),
                    clause("A.g", "n", resume(add(var("n"), int(4)))),
                ],
            ),
        ),
    ]);
    for i in 0..3 {
        let row = g.rng.pick(&[vec!["A"], vec!["B"], vec!["A", "B"], vec![]]);
        let body = g.expr(3, &["x".to_owned()], &row);
        let name = format!("f{i}");
        let mut f = func(&name, &["x"], body);
        f.is_pub = g.rng.below(4) == 0;
        g.funcs.push(f);
        g.rows.push((name, row));
    }
    let main = g.handled(5, &[], &Vec::new());
    reachable(prog(&format!("seed {seed}"), g.funcs, main))
}

#[test]
fn adr0232_i1_random_programs() {
    assert_interpreted((0..400).map(|seed| random_program(seed, false)).collect());
}

#[test]
fn adr0232_i1_random_closures_in_tail_resumptive_handlers() {
    assert_interpreted(
        (1000..1200)
            .map(|seed| random_program(seed, true))
            .collect(),
    );
}
