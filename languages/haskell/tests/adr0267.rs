//! ADR 0267: the types of the values of a module do not depend on the modules that import it.

mod ghc_programs;

const PROGRAMS: &str = include_str!("adr0267/programs.txt");

#[test]
fn adr0267_i3_exported_values_match_ghc() {
    ghc_programs::check(PROGRAMS, "value");
}

#[test]
fn adr0267_i2_importers_do_not_choose_the_type() {
    ghc_programs::check(PROGRAMS, "import");
}

#[test]
fn adr0267_i4_unconstrained_variables_are_general() {
    ghc_programs::check(PROGRAMS, "general");
}
