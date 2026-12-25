//! ADR 0288: view patterns without parentheses, and the names that they see in bindings.

mod ghc_programs;

const PROGRAMS: &str = include_str!("adr0288/programs.txt");

#[test]
fn adr0288_i1_views_in_bindings_use_outer_names() {
    ghc_programs::check(PROGRAMS, "names");
}

#[test]
fn adr0288_i1_views_in_bindings_reject_names_of_the_group() {
    ghc_programs::check(PROGRAMS, "group");
}

#[test]
fn adr0288_i2_views_without_parentheses() {
    ghc_programs::check(PROGRAMS, "bare");
}

/// An expression, an argument of a lambda, an alternative of `case` and the left side of `<-`.
#[test]
fn adr0288_i3_views_need_parentheses_elsewhere() {
    ghc_programs::check(PROGRAMS, "elsewhere");
}
