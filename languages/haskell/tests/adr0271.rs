//! ADR 0271: `()` and the boxed constructors without a cell evaluate the value that they match.

mod ghc_programs;

const PROGRAMS: &str = include_str!("adr0271/programs.txt");

#[test]
fn adr0271_i1_matches_evaluate_the_value() {
    ghc_programs::check(PROGRAMS, "matches evaluate the value");
}

#[test]
fn adr0271_i1_value_is_evaluated_once() {
    ghc_programs::check(PROGRAMS, "once");
}

#[test]
fn adr0271_i2_bindings_stay_lazy() {
    ghc_programs::check(PROGRAMS, "bindings");
}

#[test]
fn adr0271_i3_io_stays_lazy() {
    ghc_programs::check(PROGRAMS, "io");
}
