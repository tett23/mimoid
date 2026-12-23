//! ADR 0221: the rest of GHC2021.

mod ghc_programs;

#[test]
fn adr0221_i1_programs_match_ghc() {
    ghc_programs::check(include_str!("adr0221/programs.txt"), "");
}
