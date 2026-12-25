//! ADR 0300: the annotations of patterns bring type variables into scope.

mod ghc_programs;

const PROGRAMS: &str = include_str!("fixtures/adr0300/programs.txt");

#[test]
fn adr0300_i1_annotations_bring_type_variables_into_scope() {
    ghc_programs::check(PROGRAMS, "i1 ");
}

#[test]
fn adr0300_i2_variables_in_scope_constrain_patterns() {
    ghc_programs::check(PROGRAMS, "i2 ");
}

#[test]
fn adr0300_i3_variables_stand_for_any_type() {
    ghc_programs::check(PROGRAMS, "i3 ");
}

#[test]
fn adr0300_i4_pattern_bindings_bind_no_type_variables() {
    ghc_programs::check(PROGRAMS, "i4 ");
}
