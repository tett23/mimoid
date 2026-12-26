use std::path::Path;

use mimoid::frontend_ir::FrontendValType;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;

#[test]
fn root_adr0363_i3_a3_environment_effect_declaration() {
    let source = r#"module std/os/path

extern xhomedir() : io string
  c "kk_os_home_dir"

pub fun homedir() : io string
  xhomedir()
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("path.kk"), source)]).unwrap();
    let module = modules
        .iter()
        .find(|module| {
            module
                .funcs
                .iter()
                .any(|f| f.name == "std__os__path__xhomedir")
        })
        .expect("source module defining xhomedir");
    let effect = module
        .host_effects
        .iter()
        .find(|effect| effect.op == "rt_env_into")
        .expect("environment operation declaration");
    assert_eq!(
        effect.params,
        [
            FrontendValType::HeapPtr,
            FrontendValType::HeapPtr,
            FrontendValType::Scalar
        ]
    );
}
