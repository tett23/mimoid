use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

#[test]
fn adr0366_i1_i3_a1_inherits_readable_members() {
    let source = r#"module Main
type IBase =
    abstract Value : int
type IDerived =
    inherit IBase
    abstract Other : int
type C() =
    interface IDerived with
        member _.Value = 3
        member _.Other = 4
let x = C() :> IDerived
let b = x :> IBase
printfn "%d %d" (x.Value + x.Other) b.Value
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "7 3\n");
}

#[test]
fn adr0366_i1_i2_a2_resolves_source_interfaces() {
    let library = r#"module Interfaces
type IBase<'a> =
    abstract Value : 'a
type ILeft =
    inherit IBase<int>
type IRight =
    inherit IBase<int>
type IJoin =
    inherit ILeft
    inherit IRight
"#;
    let main = r#"module Main
open Interfaces
let x = { new IJoin with member _.Value = 5 }
printfn "%d" x.Value
"#;
    let modules = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.fs"), main),
            (Path::new("Interfaces.fs"), library),
        ],
    )
    .expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "5\n");
}

#[test]
fn adr0366_i1_a2_matches_same_name_by_arity() {
    let source = r#"module Main
type I =
    abstract A : int
type I<'T> =
    inherit I
    abstract B : 'T
let x = { new I<int> with
            member _.A = 2
            member _.B = 3 }
printfn "%d %d" x.A x.B
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "2 3\n");
}

#[test]
fn adr0366_i1_i3_inherits_an_interface_without_members() {
    let source = r#"module Main
type IMark = interface end
type IInner =
    inherit IMark
type INamed =
    inherit IInner
    abstract Name : string
type C() =
    interface IInner
type D() =
    interface INamed with
        member _.Name = "d"
let c = C() :> IInner
let m = c :> IMark
let d = D() :> INamed
let o = { new INamed with member _.Name = "o" }
let marks = [ m; d :> IMark; o :> IMark; C() :> IMark ]
printfn "%d %s %s" (List.length marks) d.Name o.Name
printfn "%b %b" (isNull (box m)) (isNull (box c))
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "4 d o\nfalse false\n");
}

#[test]
fn adr0366_i2_deduplicates_an_interface_without_members() {
    let library = "namespace Views\ntype IElement = interface end\n";
    let main = r#"module Main
open Views
type ILeft =
    inherit IElement
    abstract Left : int
type IRight =
    inherit IElement
type IJoin =
    inherit ILeft
    inherit IRight
let x = { new IJoin with member _.Left = 5 }
let y = x :> ILeft
printfn "%d %d" x.Left y.Left
"#;
    let inputs = [
        (Path::new("Main.fs"), main),
        (Path::new("Views.fs"), library),
    ];
    let modules = compile_program(&FRONTEND, &inputs).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "5 5\n");
}

#[test]
fn adr0366_i4_reports_invalid_inheritance() {
    let cases = [
        (
            "module Main\ntype IB =\n    inherit IMissing\n",
            "Main.fs:2:6: unsupported interface `IMissing`",
        ),
        (
            "module Main\ntype IA =\n    inherit IB\nand IB =\n    inherit IA\n",
            "Main.fs:2:6: cyclic interface inheritance of `IA`",
        ),
        (
            "module Main\ntype W = class inherit Missing end\n",
            "Main.fs:2:16: unsupported member of a type: a base class",
        ),
        (
            "module Main\ntype IA = interface end\ntype W = class inherit IA end\n",
            "Main.fs:3:16: unsupported member of a type: a base class",
        ),
        (
            "module Main\ntype I =\n    abstract F : int\ntype C() =\n    interface I\n",
            "Main.fs:5:5: missing interface member `F`",
        ),
    ];
    for (source, expected) in cases {
        let error = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
            .expect_err("the inheritance is invalid");
        assert!(error.contains(expected), "{source}\n{error}");
    }
}

#[test]
fn adr0366_a3_a_class_without_constructors_inherits_a_class() {
    let source = r#"module Main
type Args = class end
type WheelArgs = class inherit Args end
type Base() =
    member _.X = 1
type Opaque =
    class
        inherit Base
    end
let size (_: WheelArgs) (_: Opaque) = Base().X
printfn "%d" (Base().X + 1)
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "2\n");
}

#[test]
fn adr0366_i3_passes_a_class_where_an_interface_is_wanted() {
    let source = r#"module Main
type IBase =
    abstract F : int -> int
type IDerived =
    inherit IBase
    abstract G : int -> int
type C() =
    interface IDerived with
        member _.F x = x + 1
        member _.G x = x * 2
let h (i: IBase) = i.F 1
let callDerived (i: IDerived) = h i + i.G 3
let items : IBase list = [ C(); { new IBase with member _.F x = x + 10 } ]
printfn "%d %d %d" (h (C())) (callDerived (C())) (List.sumBy (fun (x: IBase) -> x.F 5) items)
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "2 8 21\n");
}
