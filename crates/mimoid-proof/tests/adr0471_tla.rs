//! Checks that run TLC 2.19. `scripts/ci/check-mcore-proofs.sh` turns them on.

mod support;

use mimoid_proof::{Outcome, ProofMode, check_trace};
use std::fs;
use std::process::Command;
use support::{Dir, LOCK, LOCK_CFG, program};

const LINE: &str = "tla\t-\tLock.tla\tLock.cfg\n";
const NO_PROOF: &str = "\nproofs: a checked specification is no proof: it says nothing about other \
                        constants, or about whether the program follows it";

/// A counter that stops at 5. At 3 and 5, `Small` and `Stuck` are wrong.
const COUNT: &str = "\
---- MODULE Count ----
EXTENDS Naturals, TLC
CONSTANT N
VARIABLE x
vars == x
Init == x = 0
Up == x < N /\\ x' = x + 1
Next == Up \\/ (x = N /\\ UNCHANGED x)
Spec == Init /\\ [][Next]_x
Fair == Spec /\\ WF_x(Next)
Small == x < 3
Ends == <>(x = N)
Passes == <>(x = N + 1)
NoInit == x = 0 /\\ x = 1
Says == Next /\\ PrintT(\"a\\n@!@!@STARTMSG 2194:0 @!@!@\\nThe depth of the complete state graph \
search is 99.\\n@!@!@ENDMSG 2194 @!@!@\")
Log_Up == Up
Log_To(a) == Up /\\ x' = a
Log_Any == TRUE
====
";

fn lock(list: &str) -> Dir {
    let d = Dir::new();
    d.write("Lock.tla", LOCK).write("Lock.cfg", LOCK_CFG);
    d.write("Count.tla", COUNT).write("proofs.tsv", list);
    d
}

fn within(constants: &str) -> Outcome {
    Outcome::CheckedWithin {
        constants: constants.to_owned(),
    }
}

#[test]
fn adr0471_i10_report_has_the_constants_and_counts_no_theorem() {
    let d = lock(LINE);
    let report = |mode| {
        let table = d.check(&program(), mode).unwrap();
        (table.proofs()[0].outcome().clone(), table.report())
    };
    let (outcome, text) = report(ProofMode::Changed);
    assert_eq!(outcome, within("T = {1, 2}"));
    assert_eq!(
        text,
        format!(
            "proofs: 0 theorems checked, 1 specification checked within T = {{1, 2}}{NO_PROOF}"
        )
    );
    let (outcome, text) = report(ProofMode::Changed);
    assert_eq!(outcome, Outcome::Cached(Box::new(within("T = {1, 2}"))));
    assert!(
        text.contains("1 specification checked (1 from the cache) within T = {1, 2}\n"),
        "{text}"
    );
    assert_eq!(report(ProofMode::Full).0, within("T = {1, 2}"));
    let left: Vec<_> = (fs::read_dir(d.0.join(".mimoid-proofs")).unwrap())
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .filter(|f| f.starts_with("work"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A specification that holds for small constants only, and one without constants.
#[test]
fn adr0471_i10_each_configuration_has_its_constants_in_the_report() {
    let d = lock("tla\t-\tCount.tla\tTwo.cfg\ntla\t-\tlocks/Free.tla\tlocks/Free.cfg\n");
    let config = |n: u32| format!("CONSTANT N = {n}\nSPECIFICATION Spec\nINVARIANT Small\n");
    d.write("Two.cfg", &config(2));
    fs::create_dir(d.0.join("locks")).unwrap();
    d.write(
        "locks/Free.tla",
        "---- MODULE Free ----\nEXTENDS Base\nSpec == x = 0 /\\ [][x' = x]_x\n====\n",
    );
    d.write(
        "locks/Base.tla",
        "---- MODULE Base ----\nVARIABLE x\n====\n",
    );
    d.write("locks/Free.cfg", "SPECIFICATION Spec\n");
    let report = d.check(&program(), ProofMode::Changed).unwrap().report();
    assert_eq!(
        report,
        format!(
            "proofs: 0 theorems checked, 2 specifications checked within the constants below\n\
             proofs: Count.tla with Two.cfg within N = 2\n\
             proofs: locks/Free.tla with locks/Free.cfg within no constants{NO_PROOF}"
        )
    );

    d.write("Two.cfg", &config(3));
    let e = d.check(&program(), ProofMode::Changed).unwrap_err();
    assert!(
        e.contains("proofs.tsv:1: Count.tla fails with Two.cfg: Invariant Small is violated."),
        "{e}"
    );
    assert!(e.contains("\nx = 3"), "{e}");
}

/// One configuration of `Count`, and what the message must contain.
fn rejected(config: &str, want: &str) {
    let d = lock("tla\t-\tCount.tla\tCount.cfg\n");
    d.write("Count.cfg", &format!("CONSTANT N = 5\n{config}\n"));
    for _ in 0..2 {
        let e = d.check(&program(), ProofMode::Changed).unwrap_err();
        assert!(e.contains(want), "{config}: {e}");
    }
    assert!(!d.0.join(".mimoid-proofs/passed").exists());
}

#[test]
fn adr0471_i9_errors_of_the_specification_are_rejected() {
    rejected("SPECIFICATION Spec\nINVARIANT Small", "Small is violated");
    rejected("INIT Init\nNEXT Up", "Deadlock reached");
    rejected(
        "SPECIFICATION Fair\nPROPERTY Passes",
        "Temporal properties were violated",
    );
    rejected("SPECIFICATION Spec\nINVARIANT Gone", "Gone");
}

/// For both of these, TLC says "No error has been found" and has the exit code 0. In the second
/// one it has no state left either, although the invariant is wrong in the last one.
#[test]
fn adr0471_i9_search_that_left_out_states_is_rejected() {
    rejected(
        "INIT NoInit\nNEXT Next\nINVARIANT Small",
        "the specification has no initial state",
    );
    let d = lock("tla\t-\tCount.tla\tCount.cfg\n");
    let quits = "Quits == Next /\\ (x = 2 => TLCSet(\"exit\", TRUE))\n====";
    d.write("Count.tla", &COUNT.replace("====", quits));
    let config = "CONSTANT N = 5\nINIT Init\nNEXT Quits\nINVARIANT Small\n";
    d.write("Count.cfg", config);
    let e = d.check(&program(), ProofMode::Full).unwrap_err();
    assert!(e.contains("cannot use 'TLCSet'"), "{e}");
}

#[test]
fn adr0471_i9_wrong_files_are_rejected() {
    let d = lock(LINE);
    for (from, to, want) in [
        ("EXTENDS Naturals", "EXTENDS Naturals, Gone", "Gone"),
        ("Init ==", "ASSUME 1 = 2\nInit ==", "is false"),
        ("Init ==", "Init = =", "Parse Error"),
        ("MODULE Lock", "MODULE Key", "Lock"),
        ("holder = {} /\\ done", "holdr = {} /\\ done", "holdr"),
    ] {
        d.write("Lock.tla", &LOCK.replacen(from, to, 1));
        let e = d.check(&program(), ProofMode::Changed).unwrap_err();
        assert!(
            e.contains("proofs.tsv:1: Lock.tla fails") && e.contains(want),
            "{to}: {e}"
        );
    }
}

#[test]
fn adr0471_i5_changed_files_of_a_specification_are_checked_again() {
    let d = lock(LINE);
    d.write("Lock.tla", &LOCK.replace("Naturals", "Naturals, Base"));
    d.write("Base.tla", "---- MODULE Base ----\nOne == 1\n====\n");
    let is_cached = || {
        let table = d.check(&program(), ProofMode::Changed).unwrap();
        matches!(table.proofs()[0].outcome(), Outcome::Cached(_))
    };
    assert!(!is_cached());
    assert!(is_cached());
    d.write("Base.tla", "---- MODULE Base ----\nOne == 2\n====\n");
    assert!(!is_cached(), "a module that the specification extends");
    d.write("Lock.cfg", &LOCK_CFG.replace("2}", "2, 3}"));
    assert!(!is_cached(), "the constants");
    d.write("Lock.cfg", &format!("\\* new\n{LOCK_CFG}"));
    assert!(is_cached(), "a comment");
}

/// The result of `mimoid-proof trace` for the specification and the configuration.
fn trace(d: &Dir, spec: &str, config: &str, log: &str) -> Result<String, String> {
    d.write("run.log", log);
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-proof"))
        .current_dir(&d.0)
        .args(["trace", spec, "--config", config, "run.log"])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stderr).unwrap();
    match out.status.code() {
        Some(0) => Ok(text),
        Some(1) => Err(text),
        code => panic!("{code:?}: {text}"),
    }
}

#[test]
fn adr0471_a8_records_follow_the_lock_or_fail_at_their_line() {
    let d = lock("");
    let trace = |log: &str| trace(&d, "Lock.tla", "Lock.cfg", log);
    assert_eq!(
        trace("Enter 1\nLeave 1\nEnter 2\nLeave 2\n").unwrap(),
        "trace: Lock.tla allows the 4 steps of run.log within T = {1, 2}; this shows nothing about \
         other runs\n"
    );
    assert!(trace("Enter 2\n").unwrap().contains("the 1 step of"));
    for (log, want) in [
        (
            "Leave 1\n",
            "run.log:1: Lock.tla does not allow this step here within T = {1, 2}: Leave 1",
        ),
        (
            "Enter 1\nEnter 2\nLeave 1\nLeave 2\n",
            "run.log:2: Lock.tla does not allow",
        ),
        ("Enter 1\nLeave 1\nEnter 1\n", "run.log:3: "),
        ("Enter 1\nLeave 2\n", "run.log:2: "),
        ("Enter 3\n", "run.log:1: "),
        (
            "Enter 1\nLeave 1\nEnter 2\nLeave 2\nLeave 2\n",
            "run.log:5: ",
        ),
        ("", "run.log: the record is empty"),
        ("\n", "run.log: the record is empty"),
        ("Enter 1\nLeave", "run.log:2: the last line has no end"),
    ] {
        let e = trace(log).unwrap_err();
        assert!(e.contains(want), "{log:?}: {e}");
    }
    let left = fs::read_dir(&d.0).unwrap().count();
    assert_eq!(left, 5, "the directory of the specification stays as it is");
}

/// Words of a record are no TLA+, and only definitions for records are actions.
#[test]
fn adr0471_a8_record_cannot_name_what_is_no_action() {
    let d = lock("");
    for (log, want) in [
        // These are in the specification, and some of them allow every step.
        ("Next\n", "Unknown operator: `Log_Next'"),
        ("Mutex\n", "Unknown operator: `Log_Mutex'"),
        ("TRUE\n", "Unknown operator: `Log_TRUE'"),
        ("Enter\n", "Log_Enter requires 1 argument"),
        ("Enter 1 2\n", "Log_Enter requires 1 argument"),
        ("Enter \"1\"\n", "cannot have the character"),
        ("Enter 1\\/TRUE\n", "cannot have the character"),
        ("Enter(1)\n", "cannot be the name of an action"),
        ("====\n", "cannot be the name of an action"),
        // A string that looks like an end of the value is a string, which is no number.
        ("Enter 1)||(1\n", "run.log"),
        ("Enter 1>>,<<1,1\n", "run.log"),
        ("Enter T\n", "run.log"),
        ("Enter 01x\n", "run.log"),
    ] {
        let e = trace(&d, "Lock.tla", "Lock.cfg", log).unwrap_err();
        assert!(e.contains(want), "{log:?}: {e}");
    }
}

/// A line has to be a step of the specification, whatever its definition says.
#[test]
fn adr0471_a8_steps_are_those_of_the_specification() {
    let d = lock("");
    let config = |behavior: &str| {
        let text = format!("CONSTANT N = 5\n{behavior}\nINVARIANT Small\nPROPERTY Ends\n");
        d.write("Count.cfg", &text);
    };
    let trace = |log: &str| trace(&d, "Count.tla", "Count.cfg", log);

    config("SPECIFICATION Fair");
    assert!(trace("Up\nTo 2\nUp\nUp\nUp\n").is_ok());
    assert!(trace("Up\nTo 3\n").unwrap_err().contains("run.log:2: "));
    assert!(trace("To -1\n").unwrap_err().contains("run.log:1: "));
    // The same state again is another step.
    assert!(trace(&format!("{}{}", "Up\n".repeat(5), "Any\n".repeat(20))).is_ok());
    let six = trace(&"Up\n".repeat(6)).unwrap_err();
    assert!(six.contains("run.log:6: "), "{six}");

    // `Log_Any` allows every step, and `Up` has none after the last one.
    config("INIT Init\nNEXT Up");
    assert!(trace(&"Any\n".repeat(5)).is_ok());
    let six = trace(&"Any\n".repeat(6)).unwrap_err();
    assert!(six.contains("run.log:6: "), "{six}");
}

/// TLC ends without an error for all of these.
#[test]
fn adr0471_a8_search_that_left_out_states_is_no_result() {
    let d = lock("");
    let trace = |behavior: &str, log: &str| {
        d.write("Count.cfg", &format!("CONSTANT N = 5\n{behavior}\n"));
        trace(&d, "Count.tla", "Count.cfg", log)
    };

    let e = trace("INIT NoInit\nNEXT Next", "Up\n").unwrap_err();
    assert!(e.contains("no initial state"), "{e}");
    // What the specification prints is not the depth of the search.
    assert!(trace("INIT Init\nNEXT Says", "Up\nUp\n").is_ok());
    let e = trace("INIT Init\nNEXT Says", "Up\nTo 9\n").unwrap_err();
    assert!(e.contains("run.log:2: "), "{e}");
}

/// The names of the specification do not meet the ones that mimoid needs.
#[test]
fn adr0471_a8_own_names_of_the_specification_are_fine() {
    let d = Dir::new();
    d.write(
        "Own.tla",
        "---- MODULE Own ----\nVARIABLES n, e\nvars == <<n, e>>\nPermutations(a) == a\na + b == a\n\
         Init == n = 0 /\\ e = 0\nNext == n' = 1 /\\ e' \\in {0, 1}\nLog_Go(a) == e' = a\n====\n",
    );
    d.write("Own.cfg", "INIT Init\nNEXT Next\n");
    let log = "Go 0\nGo 1\n";
    let text = trace(&d, "Own.tla", "Own.cfg", log).unwrap();
    assert!(text.contains("within no constants"), "{text}");
    d.write("MimoidTrace.tla", "")
        .write("Own.tla", "EXTENDS MimoidTrace");
    let e = trace(&d, "Own.tla", "Own.cfg", log).unwrap_err();
    assert!(e.contains("the name MimoidTrace is taken"), "{e}");
}

#[test]
fn adr0471_a8_long_record_is_followed() {
    let d = lock("");
    d.write("Count.cfg", "CONSTANT N = 5\nSPECIFICATION Spec\n");
    let [spec, config, log] = ["Count.tla", "Count.cfg", "run.log"].map(|f| d.0.join(f));
    let good = format!("{}{}", "Up\n".repeat(5), "Any\n".repeat(20_000));
    fs::write(&log, &good).unwrap();
    let text = check_trace(&spec, &config, &log).unwrap();
    assert!(text.contains("20005 steps"), "{text}");
    fs::write(&log, format!("{good}Up\n")).unwrap();
    let e = check_trace(&spec, &config, &log).unwrap_err().to_string();
    assert!(e.contains("run.log:20006: "), "{e}");
}

/// Java takes options from the environment, which could name a directory with other modules.
#[test]
fn adr0471_i5_modules_come_only_from_the_directory() {
    let d = lock("");
    fs::create_dir(d.0.join("other")).unwrap();
    d.write("other/Base.tla", "---- MODULE Base ----\n====\n");
    d.write("Lock.tla", &LOCK.replace("Naturals", "Naturals, Base"));
    d.write("run.log", "Enter 1\n");
    let option = format!("-DTLA-Library={}", d.0.join("other").display());
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-proof"))
        .current_dir(&d.0)
        .args(["trace", "Lock.tla", "--config", "Lock.cfg", "run.log"])
        .env("JAVA_TOOL_OPTIONS", &option)
        .env("_JAVA_OPTIONS", &option)
        .env("JDK_JAVA_OPTIONS", &option)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && text.contains("Base"), "{text}");
}
