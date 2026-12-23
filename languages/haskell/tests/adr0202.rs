//! ADR 0202: the Haskell that the source of the package time needs.

mod ghc_programs;

const PROGRAMS: &str = include_str!("adr0202/programs.txt");

#[test]
fn adr0202_i1_exponent_without_point() {
    ghc_programs::check(PROGRAMS, "exponent");
}

#[test]
fn adr0202_i2_pattern_keyword_in_lists() {
    ghc_programs::check(PROGRAMS, "pattern");
}

#[test]
fn adr0202_i3_derived_ix() {
    ghc_programs::check(PROGRAMS, "ix");
}

#[test]
fn adr0202_i4_pattern_builder_with_fewer_arguments() {
    ghc_programs::check(PROGRAMS, "builder");
}
