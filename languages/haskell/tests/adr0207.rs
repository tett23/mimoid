//! ADR 0207: `Data.Binary`. Stage 1 is the `do` blocks without a monad.

mod ghc_programs;

const PROGRAMS: &str = include_str!("adr0207/programs.txt");

#[test]
fn adr0207_i1_do_without_monad() {
    ghc_programs::check(PROGRAMS, "i1 ");
}

#[test]
fn adr0207_i2_monadic_do_is_unchanged() {
    ghc_programs::check(PROGRAMS, "i2 ");
}
