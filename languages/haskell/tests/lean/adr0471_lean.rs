//! Root ADR 0471: proofs about Haskell programs, and the interpreter of `formal/mcore` against
//! compiled programs. `scripts/ci/check-mcore-proofs.sh` turns this on and sets
//! `MIMOID_LEAN_BIN`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_proof::{ProofList, lean_files};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("adr0471-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// The programs and proofs that `from` of `formal/mcore` has.
    fn examples(name: &str, from: &str) -> Self {
        let dir = Self::new(name);
        let formal = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/mcore");
        copy_all(&formal.join(from), &dir.0);
        dir
    }

    fn compile(&self, args: &[&str]) -> (bool, String) {
        let out = (Command::new(env!("CARGO_BIN_EXE_mimoid-hs")).args(args))
            .current_dir(&self.0)
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stderr).unwrap())
    }

    /// Compiles the file of a Lean module. A warning is an error.
    fn lean(&self, lean: &Path, file: &Path) {
        let mut cmd = Command::new(lean);
        cmd.env("LEAN_PATH", &self.0)
            .args(["-DwarningAsError=true", "-R", ".", "-o"]);
        self.run(cmd.arg(file.with_extension("olean")).arg(file));
    }

    fn run(&self, cmd: &mut Command) -> String {
        let out = cmd.current_dir(&self.0).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{text}{errors}");
        text
    }
}

fn copy_all(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for f in fs::read_dir(from).unwrap() {
        let f = f.unwrap();
        let to = to.join(f.file_name());
        match f.path().is_dir() {
            true => copy_all(&f.path(), &to),
            false => drop(fs::copy(f.path(), to).unwrap()),
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn adr0471_a1_a2_totals_are_proved_and_a_subtraction_is_not() {
    let d = Dir::examples("totals", "examples");
    let args = ["Totals.hs", "-o", "totals", "--proofs", "proofs.tsv"];
    let (ok, text) = d.compile(&args);
    assert!(
        ok && text.ends_with("proofs: 3 theorems checked\n"),
        "{text}"
    );
    let printed = d.run(&mut Command::new(d.0.join("totals")));
    assert_eq!(printed, "[4,6,9]\n[14,16,19]\n[14,16,19]\n");

    let source = fs::read_to_string(d.0.join("Totals.hs")).unwrap();
    let changed = source.replace("s + x", "s - x");
    assert_ne!(source, changed);
    fs::write(d.0.join("Totals.hs"), changed).unwrap();
    fs::remove_file(d.0.join("totals")).unwrap();
    let (ok, text) = d.compile(&[&args[..], &["--proof-check", "changed"]].concat());
    assert!(!ok && text.contains("TotalsProof.lean:"), "{text}");
    assert!(!d.0.join("totals").exists());
}

/// I7: `tests/Totals.lean` runs the interpreter on the inputs of ADR 0471 against the model.
#[test]
fn adr0471_i7_interpreter_and_model_of_totals_agree() {
    let d = Dir::examples("model", "examples");
    copy_all(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/mcore/tests"),
        &d.0,
    );
    let (ok, text) = d.compile(&["Totals.hs", "-o", "totals.mcor", "--emit", "mcor"]);
    assert!(ok, "{text}");
    let lean = lean();
    let funcs = ["Main__solve", "Main__movedBy"].map(str::to_owned);
    compile_prog(&d, &lean, "totals.mcor", &funcs);
    for module in ["TotalsSpec", "Totals"] {
        d.lean(&lean, Path::new(&format!("{module}.lean")));
    }
}

const GOLEM: [&str; 7] = [
    "Main.hs",
    "Golem/Layout/NestedKagi.hs",
    "-XGHC2021",
    "-XDeriveAnyClass",
    "-XDerivingStrategies",
    "-XLambdaCase",
    "-XOverloadedStrings",
];
const KAGI_INPUTS: [&str; 20] = [
    "",
    "あ",
    "「あ」",
    "「『あ』」",
    "「「」」",
    "『「」』",
    "」「『",
    "「』」",
    "「「『』あ」」",
    "『」』「」",
    "「「「「",
    "』』」」",
    "「『「『』」』」",
    "「『」』」",
    "\0「\n「\t",
    "abc「def『ghi』jkl」mno",
    "「𠮟『\u{10FFFF}』」",
    "「」「」『「」』",
    "｢「｣」〈『〉』",
    "「あ『い「う」え』お」か「き",
];

/// A7, I15: the functions of golem that `NestedKagiProof.lean` is about. The program passes with
/// its proofs, prints what the interpreter of `formal/mcore` gives, and does not pass when the
/// function pairs the brackets in another way.
#[test]
fn adr0471_a7_short_kagi_of_golem_is_proved() {
    let d = Dir::examples("golem", "examples/golem");
    let mut source = String::from(
        "module Main (main) where\n\nimport Golem.Layout.NestedKagi (shortKagi)\n\n\
         main :: IO ()\nmain = do\n",
    );
    let mut run = RUN_KAGI.to_owned();
    for input in KAGI_INPUTS {
        let codes: Vec<u32> = input.chars().map(u32::from).collect();
        let text: String = codes.iter().map(|c| format!("\\{c}\\&")).collect();
        writeln!(source, "  print (shortKagi \"{text}\")").unwrap();
        writeln!(run, "  line {codes:?}").unwrap();
    }
    fs::write(d.0.join("Main.hs"), source).unwrap();
    fs::write(d.0.join("Run.lean"), run).unwrap();

    let build = |out: &str, flags: &[&str]| d.compile(&[&GOLEM[..], &["-o", out], flags].concat());
    let proofs = |mode| ["--proofs", "proofs.tsv", "--proof-check", mode];
    let (ok, text) = build("fast", &proofs("full"));
    assert!(
        ok && text.ends_with("proofs: 2 theorems checked\n"),
        "{text}"
    );
    let (ok, text) = build("fast", &proofs("changed"));
    assert!(
        ok && text.ends_with("proofs: 2 theorems checked (2 from the cache)\n"),
        "{text}"
    );

    for (out, flags) in [
        ("plain", &["--no-opt"][..]),
        ("all.mcor", &["--emit", "mcor"]),
    ] {
        let (ok, text) = build(out, flags);
        assert!(ok, "{text}");
    }
    let lean = lean();
    let func = "Golem__Layout__NestedKagi__shortKagi".to_owned();
    compile_prog(&d, &lean, "all.mcor", &[func]);
    let mut cmd = Command::new(&lean);
    let model = d.run(cmd.env("LEAN_PATH", &d.0).args(["--run", "Run.lean"]));
    assert_eq!(model.lines().count(), KAGI_INPUTS.len(), "{model}");
    assert!(!model.contains("no value"), "{model}");
    for program in ["fast", "plain"] {
        let printed = d.run(&mut Command::new(d.0.join(program)));
        assert_eq!(printed, model, "{program}");
    }

    let path = d.0.join(GOLEM[1]);
    let source = fs::read_to_string(&path).unwrap();
    let changed = source.replace("('』', '『')", "('』', '「')");
    assert_ne!(source, changed);
    fs::write(path, changed).unwrap();
    let (ok, text) = build("wrong", &proofs("changed"));
    assert!(!ok && text.contains("NestedKagiProof.lean:"), "{text}");
    assert!(!d.0.join("wrong").exists());
}

const RUN_KAGI: &str = "\
import Mimoid.Run
import Prog
open Mimoid
def force (v : Val) : Val := match forceN Prog.program 100000 v with
  | .ok v => v
  | _ => .unit
partial def shown (v : Val) : Option (List String) := match force v with
  | .con 100 [] => some []
  | .con 101 [h, t] => match force h, shown t with
    | .bool b, some bs => some ((if b then \"True\" else \"False\") :: bs)
    | _, _ => none
  | _ => none
def line (codes : List Nat) : IO Unit :=
  let text := codes.foldr (fun c t => Val.con 101 [.raw (.ofNat 64 c), t]) (.con 100 [])
  let call := .call (.force (.app Prog.Golem__Layout__NestedKagi__shortKagi [])) [.var 0]
  IO.println <| match evalN Prog.program 100000 [(0, text)] .nil call with
    | .ok v => ((shown v).map fun bs => \"[\" ++ \",\".intercalate bs ++ \"]\").getD \"no value\"
    | _ => \"no value\"
def main : IO Unit := do
";

/// Numbers that look random (xorshift), the same ones in each run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as usize % n
    }

    fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }

    /// An expression on `a, b :: Int` and `p, q :: Integer`, with the type `Integer` if `exact`.
    fn expr(&mut self, exact: bool, depth: usize) -> String {
        if depth == 0 || self.below(8) == 0 {
            return match (exact, self.below(3)) {
                (true, 0) => self
                    .pick(&[
                        "0",
                        "1",
                        "(-3)",
                        "9223372036854775807",
                        "18446744073709551616",
                    ])
                    .to_owned(),
                (false, 0) => self
                    .pick(&["0", "1", "(-3)", "9223372036854775807"])
                    .to_owned(),
                (true, _) => self.pick(&["p", "q"]).to_owned(),
                (false, _) => self.pick(&["a", "b"]).to_owned(),
            };
        }
        let depth = depth - 1;
        match self.below(8) {
            0..4 => {
                let op = self.pick(&["+", "-", "*"]);
                format!(
                    "({} {op} {})",
                    self.expr(exact, depth),
                    self.expr(exact, depth)
                )
            }
            4 => format!("(negate {})", self.expr(exact, depth)),
            5 => {
                let of = self.below(2) == 0;
                let op = self.pick(&["<", "<=", ">", ">=", "==", "/="]);
                let (l, r) = (self.expr(of, depth), self.expr(of, depth));
                let (t, e) = (self.expr(exact, depth), self.expr(exact, depth));
                format!("(if {l} {op} {r} then {t} else {e})")
            }
            6 => {
                let convert = if exact { "toInteger" } else { "fromInteger" };
                format!("({convert} {})", self.expr(!exact, depth))
            }
            _ => {
                let (name, of) = [("b", false), ("q", true)][self.below(2)];
                let (value, body) = (self.expr(of, depth), self.expr(exact, depth));
                format!("(case {value} of {name} -> {body})")
            }
        }
    }
}

const FUNCS: usize = 60;
const LISTS: [&str; 4] = ["[]", "[a]", "[a, b]", "[b, a, b, a]"];
const INPUTS: [(&str, &str, &str, &str); 5] = [
    ("0", "0", "0", "0"),
    ("9223372036854775807", "1", "9223372036854775807", "1"),
    ("-9223372036854775808", "-1", "-9223372036854775808", "-1"),
    ("-7", "3", "-18446744073709551616", "5"),
    ("4611686018427387904", "2", "4611686018427387904", "-3"),
];

const RUN: &str = "\
import Mimoid.Run
import Prog
open Mimoid
def shown (v : Val) : String := match forceN Prog.program 100000 v with
  | .ok (.raw n) => toString n.toInt
  | .ok (.exact n) => toString n
  | .ok _ => \"no number\"
  | .stuck why => \"no meaning: \" ++ why
  | .more => \"too long\"
def line (f : FnName) (a b p q : Int) : IO Unit :=
  IO.println <| match callN Prog.program 100000 f
      [.raw (.ofInt 64 a), .raw (.ofInt 64 b), .exact p, .exact q] with
    | .ok v => shown v
    | .stuck why => \"no meaning: \" ++ why
    | .more => \"too long\"
def main : IO Unit := do
";

fn lean() -> PathBuf {
    let bin = std::env::var_os("MIMOID_LEAN_BIN").expect("MIMOID_LEAN_BIN is set");
    Path::new(&bin).join("lean")
}

/// The module `Prog` and the modules before it, compiled in `dir`.
fn compile_prog(dir: &Dir, lean: &Path, mcor: &str, funcs: &[String]) {
    fs::write(dir.0.join("S.lean"), "").unwrap();
    fs::write(dir.0.join("P.lean"), "").unwrap();
    let list = format!("lean\t{}\tS.any\tP.any\n", funcs.join(","));
    fs::write(dir.0.join("any.tsv"), list).unwrap();
    let bytes = fs::read(dir.0.join(mcor)).unwrap();
    let module: FrontendCoreModule =
        mimoid::frontend_ir::parse_frontend_core_binary(&bytes).unwrap();
    let list = ProofList::read(&dir.0.join("any.tsv")).unwrap();
    for (path, text) in lean_files(&module, &list).unwrap() {
        if ["Goal.lean", "Check.lean"]
            .iter()
            .any(|p| path.ends_with(p))
        {
            continue;
        }
        let to = dir.0.join(&path);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(&to, text).unwrap();
        dir.lean(lean, &path);
    }
}

/// I15: where the interpreter gives a value, the programs with and without the optimizer print
/// the same one.
#[test]
fn adr0471_i15_interpreter_and_compiled_programs_agree() {
    let lean = lean();
    let d = Dir::new("compare");
    let mut source = String::from(
        "module Main where\n\n\
         total :: Integer -> [Int] -> Integer\n\
         total n [] = n\n\
         total n (x : xs) = total (n + toInteger x) xs\n\n\
         wrapped :: Int -> [Int] -> Int\n\
         wrapped n [] = n\n\
         wrapped n (x : xs) = wrapped (n + x) (map (* 3) xs)\n\n",
    );
    let mut numbers = Numbers(0x0471_0471_0471_0471);
    let mut bodies: Vec<(bool, String)> = (0..FUNCS)
        .map(|i| (i % 2 == 0, numbers.expr(i % 2 == 0, 4)))
        .collect();
    for list in LISTS {
        bodies.push((true, format!("total p {list}")));
        bodies.push((false, format!("wrapped a {list}")));
    }
    for (i, (exact, body)) in bodies.iter().enumerate() {
        let to = if *exact { "Integer" } else { "Int" };
        write!(
            source,
            "f{i} :: Int -> Int -> Integer -> Integer -> {to}\nf{i} a b p q = {body}\n\n"
        )
        .unwrap();
    }
    source.push_str("main :: IO ()\nmain = do\n");
    let mut run = RUN.to_owned();
    for i in 0..bodies.len() {
        for (a, b, p, q) in INPUTS {
            writeln!(source, "  print (f{i} ({a}) ({b}) ({p}) ({q}))").unwrap();
            writeln!(run, "  line Prog.Main__f{i} ({a}) ({b}) ({p}) ({q})").unwrap();
        }
    }
    fs::write(d.0.join("Compare.hs"), &source).unwrap();
    fs::write(d.0.join("Run.lean"), run).unwrap();

    let outputs = [
        ("fast", &[][..]),
        ("plain", &["--no-opt"][..]),
        ("all.mcor", &["--emit", "mcor"][..]),
    ];
    for (out, flags) in outputs {
        let (ok, text) = d.compile(&[&["Compare.hs", "-o", out][..], flags].concat());
        assert!(ok, "{text}");
    }
    let fast = d.run(&mut Command::new(d.0.join("fast")));
    let plain = d.run(&mut Command::new(d.0.join("plain")));
    let funcs: Vec<String> = (0..bodies.len()).map(|i| format!("Main__f{i}")).collect();
    compile_prog(&d, &lean, "all.mcor", &funcs);
    let mut cmd = Command::new(&lean);
    let model = d.run(cmd.env("LEAN_PATH", &d.0).args(["--run", "Run.lean"]));

    let count = bodies.len() * INPUTS.len();
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    let (fast, plain, model) = (lines(&fast), lines(&plain), lines(&model));
    assert_eq!([fast.len(), plain.len(), model.len()], [count; 3]);
    let mut without = Vec::new();
    for (n, want) in model.iter().enumerate() {
        let (i, input) = (n / INPUTS.len(), INPUTS[n % INPUTS.len()]);
        let what = format!("f{i} {input:?} = {}", bodies[i].1);
        if want.parse::<f64>().is_err() {
            without.push(format!("{want}: {what}"));
            continue;
        }
        assert_eq!(&fast[n], want, "with the optimizer: {what}");
        assert_eq!(&plain[n], want, "without the optimizer: {what}");
    }
    let text = without.join("\n");
    eprintln!(
        "{count} inputs, {} without a meaning\n{text}",
        without.len()
    );
    assert!(
        without.len() * 10 <= count,
        "{} of {count}:\n{text}",
        without.len()
    );
}
