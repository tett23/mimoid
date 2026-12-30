use mimoid::TargetTriple;
use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe};
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn count_expr_variants(expr: &FrontendExpr) -> (usize, usize, usize) {
    let mut host_calls = 0;
    let mut performs = 0;
    let mut handles = 0;
    let mut stack = vec![expr];
    while let Some(e) = stack.pop() {
        match e {
            FrontendExpr::HostCall { args, .. } => {
                host_calls += 1;
                stack.extend(args);
            }
            FrontendExpr::Perform { args, .. } => {
                performs += 1;
                stack.extend(args);
            }
            FrontendExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                handles += 1;
                stack.push(body);
                for h in handlers {
                    stack.push(&h.body);
                }
                if let Some((_, r)) = ret {
                    stack.push(r);
                }
            }
            FrontendExpr::Let { value, body, .. }
            | FrontendExpr::LetThunk { value, body, .. }
            | FrontendExpr::Join {
                body, cont: value, ..
            }
            | FrontendExpr::While { cond: value, body }
            | FrontendExpr::TryCatch {
                body: value,
                handler: body,
                ..
            } => {
                stack.push(value);
                stack.push(body);
            }
            FrontendExpr::LetRec { bindings, body } => {
                for b in bindings {
                    stack.push(&b.value);
                }
                stack.push(body);
            }
            FrontendExpr::Force(x)
            | FrontendExpr::Resume(x)
            | FrontendExpr::Throw(x)
            | FrontendExpr::Assume { body: x, .. }
            | FrontendExpr::RecordGet { record: x, .. } => stack.push(x),
            FrontendExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            FrontendExpr::RecordSet { record, value, .. } => {
                stack.push(record);
                stack.push(value);
            }
            FrontendExpr::Prim { args, .. }
            | FrontendExpr::App { args, .. }
            | FrontendExpr::BuiltinCall { args, .. }
            | FrontendExpr::MakeCon { fields: args, .. }
            | FrontendExpr::Closure { captures: args, .. }
            | FrontendExpr::Jump { args, .. } => stack.extend(args),
            FrontendExpr::CallClosure { closure, args, .. } => {
                stack.push(closure);
                stack.extend(args);
            }
            FrontendExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(cond);
                stack.push(then_br);
                stack.push(else_br);
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                stack.push(scrutinee);
                for a in alts {
                    stack.push(&a.body);
                }
                if let Some(d) = default {
                    stack.push(d);
                }
            }
            FrontendExpr::Var(_)
            | FrontendExpr::IntLit(_)
            | FrontendExpr::BoolLit(_)
            | FrontendExpr::StrLit(_)
            | FrontendExpr::HostOpaqueLit { .. }
            | FrontendExpr::BigIntLit { .. }
            | FrontendExpr::FloatLit(_)
            | FrontendExpr::UnitLit
            | FrontendExpr::MakeEffectWitness { .. }
            | FrontendExpr::Erased => {}
        }
    }
    (host_calls, performs, handles)
}

fn count_module_variants(mods: &[FrontendCoreModule]) -> (usize, usize, usize) {
    let mut hc = 0;
    let mut pf = 0;
    let mut hd = 0;
    for m in mods {
        for f in &m.funcs {
            let (a, b, c) = count_expr_variants(&f.body);
            hc += a;
            pf += b;
            hd += c;
        }
    }
    (hc, pf, hd)
}

fn host_native_target() -> TargetTriple {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    }
}

#[test]
fn adr0144_i1_i2_haskell_host_io_emits_host_call_and_runs() {
    let src = r#"
module Main where
import System.Directory (doesFileExist)
main :: IO ()
main = do
  e <- doesFileExist "/nonexistent_mimoid_adr0144_path"
  putStrLn (if e then "yes" else "no")
"#;
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program");
    let (host_calls, performs, handles) = count_module_variants(&mods);
    assert!(
        host_calls >= 2,
        "expected HostCall for rt_hput_bytes and rt_does_file_exist, got {host_calls}"
    );
    assert_eq!(performs, 0, "expected 0 FrontendExpr::Perform");
    assert_eq!(handles, 0, "expected 0 FrontendExpr::Handle");

    let linked = if mods.len() == 1 {
        mods[0].clone()
    } else {
        mimoid::link_frontend_modules(&mods).expect("link")
    };
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp =
        std::env::temp_dir().join(format!("mimoid_adr0144_nat_{}_{}", std::process::id(), seq));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir tmp");
    let exe = tmp.join("bin");
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn_scoped(scope, || {
                compile_to_host_native_exe(&linked, host_native_target(), true, &exe)
                    .expect("compile native exe");
            })
            .expect("spawn")
            .join()
            .unwrap_or_else(|p| std::panic::resume_unwind(p));
    });
    let out = mimoid_lang_common::busy_exe::output(&mut Command::new(&exe));
    let _ = fs::remove_dir_all(&tmp);
    assert!(out.status.success(), "native failed: {:?}", out);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "no\n");
}
