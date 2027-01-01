//! Evidence comparison for pinned OCaml expect tests (ADR 0367).
//!
//! The selection comes from the original test definitions or an independent discovery pass.
//! Each runner writes a separate event stream with the same source-based identifiers.
//! Output fields contain lowercase hex of the bytes normalized by the pinned runner.

use std::collections::{BTreeMap, BTreeSet};

type Selection<'a> = BTreeMap<&'a str, BTreeMap<&'a str, &'a str>>;

fn valid_hex(value: &str) -> bool {
    value.len().is_multiple_of(2)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn read_selection(input: &str) -> Result<Selection<'_>, String> {
    let mut tests = Selection::new();
    for (index, line) in input.lines().enumerate() {
        let fields: Vec<_> = line.split('\t').collect();
        match fields.as_slice() {
            ["test", id] if !id.is_empty() => {
                if tests.insert(id, BTreeMap::new()).is_some() {
                    return Err(format!("duplicate selection for {id}"));
                }
            }
            ["expect", id, point, expected] if !point.is_empty() && valid_hex(expected) => {
                let checkpoints = tests
                    .get_mut(id)
                    .ok_or_else(|| format!("checkpoint {point} belongs to unselected test {id}"))?;
                if checkpoints.insert(point, expected).is_some() {
                    return Err(format!("duplicate checkpoint {point} for {id}"));
                }
            }
            _ => return Err(format!("invalid expect selection on line {}", index + 1)),
        }
    }
    if tests.is_empty() {
        return Err("no selected expect tests".into());
    }
    Ok(tests)
}

#[derive(Default)]
struct TestRun<'a> {
    registered: bool,
    started: bool,
    result: Option<&'a str>,
    reached: BTreeSet<&'a str>,
    sequence: Vec<&'a str>,
}

fn read_runner<'a>(
    selection: &Selection<'a>,
    report: &'a str,
) -> Result<BTreeMap<&'a str, Vec<&'a str>>, String> {
    let mut runs: BTreeMap<_, TestRun<'_>> = selection
        .keys()
        .map(|&id| (id, TestRun::default()))
        .collect();
    for (index, line) in report.lines().enumerate() {
        let fields: Vec<_> = line.split('\t').collect();
        let [event, id, arguments @ ..] = fields.as_slice() else {
            return Err(format!("invalid expect event on line {}", index + 1));
        };
        let run = runs
            .get_mut(id)
            .ok_or_else(|| format!("event for unselected test {id}"))?;
        match (*event, arguments) {
            ("register", []) if !run.registered => run.registered = true,
            ("run", []) if run.registered && !run.started => run.started = true,
            ("expect", [point, got]) if run.started && run.result.is_none() && valid_hex(got) => {
                let expected = selection[id]
                    .get(point)
                    .ok_or_else(|| format!("{id} reached unselected checkpoint {point}"))?;
                if got != expected {
                    return Err(format!(
                        "{id} checkpoint {point}: expected hex {expected:?}, got {got:?}"
                    ));
                }
                run.reached.insert(point);
                run.sequence.push(point);
            }
            ("result", [outcome @ ("pass" | "fail")]) if run.started && run.result.is_none() => {
                run.result = Some(outcome);
            }
            _ => {
                return Err(format!(
                    "invalid {event} event for {id} on line {}",
                    index + 1
                ));
            }
        }
    }

    let mut sequences = BTreeMap::new();
    for (id, run) in runs {
        if !run.registered {
            return Err(format!("missing registration for {id}"));
        }
        if !run.started {
            return Err(format!("{id} was not run"));
        }
        for &point in selection[id].keys() {
            if !run.reached.contains(point) {
                return Err(format!("{id} checkpoint {point} was not reached"));
            }
        }
        match run.result {
            Some("pass") => {}
            Some(_) => return Err(format!("{id} failed")),
            None => return Err(format!("{id} did not report a test result")),
        }
        sequences.insert(id, run.sequence);
    }
    Ok(sequences)
}

/// Check each run against independent discovery, then compare repeated checkpoint executions.
pub(crate) fn compare(selection: &str, reference: &str, candidate: &str) -> Result<(), String> {
    let selection = read_selection(selection)?;
    let reference =
        read_runner(&selection, reference).map_err(|error| format!("reference: {error}"))?;
    let candidate =
        read_runner(&selection, candidate).map_err(|error| format!("mimoid: {error}"))?;
    for (id, want) in reference {
        if candidate[id] != want {
            return Err(format!("checkpoint execution sequence differs for {id}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::compare;

    const SELECTION: &str = concat!(
        "test\tsrc/a.ml:1:1\n",
        "expect\tsrc/a.ml:1:1\t2:3\t\n",
        "expect\tsrc/a.ml:1:1\t3:3\t68690a\n",
        "test\tsrc/a.ml:6:1\n",
        "expect\tsrc/a.ml:6:1\t7:3\t\n",
    );
    const REPORT: &str = concat!(
        "register\tsrc/a.ml:1:1\n",
        "register\tsrc/a.ml:6:1\n",
        "run\tsrc/a.ml:1:1\n",
        "expect\tsrc/a.ml:1:1\t2:3\t\n",
        "expect\tsrc/a.ml:1:1\t3:3\t68690a\n",
        "result\tsrc/a.ml:1:1\tpass\n",
        "run\tsrc/a.ml:6:1\n",
        "expect\tsrc/a.ml:6:1\t7:3\t\n",
        "result\tsrc/a.ml:6:1\tpass\n",
    );

    #[test]
    fn root_adr0367_i2_i3_two_tests_with_empty_and_nonempty_output_pass() {
        compare(SELECTION, REPORT, REPORT).unwrap();
    }

    #[test]
    fn root_adr0367_i2_rejects_a_test_missing_from_both_reports() {
        let missing = REPORT
            .lines()
            .filter(|line| !line.contains("src/a.ml:6:1"))
            .collect::<Vec<_>>()
            .join("\n");
        let error = compare(SELECTION, &missing, &missing).unwrap_err();
        assert!(
            error.contains("missing registration for src/a.ml:6:1"),
            "{error}"
        );
    }

    #[test]
    fn root_adr0367_i2_rejects_a_checkpoint_missing_from_both_reports() {
        let missing = REPORT.replace("expect\tsrc/a.ml:1:1\t2:3\t\n", "");
        let error = compare(SELECTION, &missing, &missing).unwrap_err();
        assert!(
            error.contains("src/a.ml:1:1 checkpoint 2:3 was not reached"),
            "{error}"
        );
    }

    #[test]
    fn root_adr0367_i3_rejects_matching_reports_that_disagree_with_the_expectation() {
        let wrong = REPORT.replace("68690a", "6279650a");
        let error = compare(SELECTION, &wrong, &wrong).unwrap_err();
        assert!(
            error.contains("src/a.ml:1:1 checkpoint 3:3: expected"),
            "{error}"
        );
    }

    #[test]
    fn root_adr0367_i2_rejects_mismatching_checkpoint_execution_sequences() {
        let repeated = REPORT.replace(
            "expect\tsrc/a.ml:1:1\t2:3\t\n",
            "expect\tsrc/a.ml:1:1\t2:3\t\nexpect\tsrc/a.ml:1:1\t2:3\t\n",
        );
        let error = compare(SELECTION, REPORT, &repeated).unwrap_err();
        assert!(
            error.contains("checkpoint execution sequence differs for src/a.ml:1:1"),
            "{error}"
        );
    }

    #[test]
    fn root_adr0367_i1_i2_a_generated_test_list_cannot_be_empty() {
        let error = compare("", "", "").unwrap_err();
        assert!(error.contains("no selected expect tests"), "{error}");
    }
}
