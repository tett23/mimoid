use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
struct Outcome<'a> {
    assertion: &'a str,
    output: &'a str,
}

fn results(output: &str) -> Result<BTreeMap<&str, Outcome<'_>>, &'static str> {
    let mut cases = BTreeMap::new();
    for record in output.lines() {
        let Some(record) = record.strip_prefix("mimoid-test\t") else {
            continue;
        };
        let mut fields = record.splitn(3, '\t');
        let id = fields.next().unwrap_or_default();
        let assertion = fields.next().ok_or("missing test outcome")?;
        let output = fields.next().ok_or("missing test output")?;
        if id.is_empty() || cases.insert(id, Outcome { assertion, output }).is_some() {
            return Err("empty or duplicate test ID");
        }
    }
    Ok(cases)
}

pub fn compare(expected: &[&str], reference: &str, candidate: &str) -> Result<(), &'static str> {
    if expected.is_empty() {
        return Err("no tests selected");
    }
    let reference = results(reference)?;
    let candidate = results(candidate)?;
    let mut unique = expected.to_vec();
    unique.sort_unstable();
    unique.dedup();
    if unique.len() != expected.len() {
        return Err("duplicate selected test ID");
    }
    if reference.keys().copied().ne(unique.iter().copied()) {
        return Err("reference test set differs from selection");
    }
    if candidate.keys().copied().ne(unique.iter().copied()) {
        return Err("mimoid test set differs from selection");
    }
    if reference.values().any(|test| test.assertion != "pass") {
        return Err("reference contains a non-passing test");
    }
    if candidate != reference {
        return Err("mimoid assertion or output differs");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0357_i2_i5_a2_compares_executed_tests() {
        let pass = "mimoid-test\tsum\tpass\t42";
        assert_eq!(compare(&["sum"], pass, pass), Ok(()));
        assert!(compare(&["sum", "product"], pass, pass).is_err());
        assert!(compare(&["sum"], pass, "").is_err());
        assert!(compare(&["sum"], pass, "mimoid-test\tsum\tpass\t43").is_err());
    }

    #[test]
    fn adr0357_i4_does_not_count_unexecuted_tests() {
        assert!(compare(&[], "", "").is_err());
        let skip = "mimoid-test\tsum\tskip\t";
        assert!(compare(&["sum"], skip, skip).is_err());
        let duplicated = "mimoid-test\tsum\tpass\t42\nmimoid-test\tsum\tpass\t42";
        assert!(compare(&["sum"], duplicated, duplicated).is_err());
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct SuiteEvidence<'a> {
    pub entry: &'a str,
    pub selection: &'a str,
    pub executed: usize,
    pub assertions_passed: usize,
    pub status: i32,
    pub stdout: &'a str,
}

pub fn compare_suite(
    reference: &SuiteEvidence<'_>,
    candidate: &SuiteEvidence<'_>,
) -> Result<(), &'static str> {
    if reference.entry.is_empty()
        || reference.selection.is_empty()
        || reference.executed == 0
        || reference.assertions_passed != reference.executed
        || reference.status != 0
        || reference.stdout.is_empty()
    {
        return Err("reference suite has no complete passing execution evidence");
    }
    if candidate != reference {
        return Err("mimoid suite execution differs from reference");
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn adr0357_i3_a3_checks_suite_evidence() {
    let reference = SuiteEvidence {
        entry: "project-tests",
        selection: "unit",
        executed: 2,
        assertions_passed: 2,
        status: 0,
        stdout: "2 passed",
    };
    assert_eq!(compare_suite(&reference, &reference), Ok(()));
    let missing_count = SuiteEvidence {
        executed: 0,
        ..reference
    };
    assert!(compare_suite(&reference, &missing_count).is_err());
}
