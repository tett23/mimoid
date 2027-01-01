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

    /// The programs and proofs that `formal/mcore/examples` has.
    fn examples(name: &str) -> Self {
        let dir = Self::new(name);
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/mcore/examples");
        for f in fs::read_dir(from).unwrap() {
            let f = f.unwrap();
            fs::copy(f.path(), dir.0.join(f.file_name())).unwrap();
        }
        dir
    }

    fn compile(&self, args: &[&str]) -> (bool, String) {
        let out = (Command::new(env!("CARGO_BIN_EXE_mimoid-hs")).args(args))
            .current_dir(&self.0)
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stderr).unwrap())
    }

    fn run(&self, cmd: &mut Command) -> String {
        let out = cmd.current_dir(&self.0).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{text}{errors}");
        text
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn adr0471_a1_a2_totals_are_proved_and_a_subtraction_is_not() {
    let d = Dir::examples("totals");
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
        if ["Goal.lean", "Check.lean", "Mimoid/Lib.lean"]
            .iter()
            .any(|p| path.ends_with(p))
        {
            continue;
        }
        let to = dir.0.join(&path);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(&to, text).unwrap();
        let mut cmd = Command::new(lean);
        cmd.env("LEAN_PATH", &dir.0).args(["-R", ".", "-o"]);
        dir.run(cmd.arg(path.with_extension("olean")).arg(&path));
    }
}

/// I15: where the interpreter gives a value, the programs with and without the optimizer print
/// the same one.
#[test]
fn adr0471_i15_interpreter_and_compiled_programs_agree() {
    let bin = std::env::var_os("MIMOID_LEAN_BIN").expect("MIMOID_LEAN_BIN is set");
    let lean = Path::new(&bin).join("lean");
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
