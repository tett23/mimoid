use mimoid_ocaml::dune_modules::DuneModules;
use std::path::Path;

const LAYOUT: &str = concat!(
    "unit\tpure\tMessage\tsrc/pure/message.ml\n",
    "unit\tserver\tMessage\tsrc/server/message.ml\n",
    "unit\tplain\tClock\tsrc/plain/clock.ml\n",
    "export\tDream_pure.Message\tpure\tMessage\n",
    "export\tDream_server.Message\tserver\tMessage\n",
    "export\tClock\tplain\tClock\n",
    "local\tpure\tMessage\tMessage\n",
    "local\tserver\tMessage\tMessage\n",
);

#[test]
fn root_adr0372_i2_i3_i5_scopes_wrapped_and_unwrapped_units() {
    let layout = DuneModules::parse(LAYOUT).unwrap();
    let pure = Path::new("src/pure/message.ml");
    let server = Path::new("src/server/message.ml");
    assert_eq!(layout.resolve(None, "Dream_pure.Message"), Some(pure));
    assert_eq!(layout.resolve(None, "Dream_server.Message"), Some(server));
    assert_eq!(layout.resolve(Some("pure"), "Message"), Some(pure));
    assert_eq!(layout.resolve(Some("server"), "Message"), Some(server));
    assert_eq!(layout.resolve(None, "Message"), None);
    assert_eq!(
        layout.resolve(None, "Clock"),
        Some(Path::new("src/plain/clock.ml"))
    );
}

#[test]
fn root_adr0372_i4_rejects_conflicting_or_missing_units() {
    let conflict = format!("{LAYOUT}export\tDream_pure.Message\tserver\tMessage\n");
    assert!(
        DuneModules::parse(&conflict)
            .unwrap_err()
            .contains("Dream_pure.Message")
    );
    let missing = format!("{LAYOUT}local\tserver\tUnavailable\tMissing\n");
    assert!(
        DuneModules::parse(&missing)
            .unwrap_err()
            .contains("server.Missing")
    );
}

#[test]
fn root_adr0372_i1_compiler_uses_module_layout() {
    use mimoid_lang_common::cli::{SourceText, with_compile_stack};
    use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;

    let layout = DuneModules::parse(&format!(
        "{LAYOUT}depends\tserver\tMessage\tpure\tMessage\n"
    ))
    .unwrap();
    let sources = [
        SourceText::utf8(
            "main.ml",
            "let () = print_int (Dream_server.Message.value ~n:2); print_int Clock.now",
        ),
        SourceText::utf8(
            "src/server/message.ml",
            "let value ~n = Dream_pure.Message.next ~n",
        ),
        SourceText::utf8(
            "src/pure/message.ml",
            "let () = print_string \"once \"\nlet next ~n = n + 3",
        ),
        SourceText::utf8("src/plain/clock.ml", "let now = 7"),
    ];
    let output = with_compile_stack(|| layout.compile(Path::new(""), &sources, &[])).unwrap();
    assert_e2e_without_and_with_optimization(&output, "once 57");
}
