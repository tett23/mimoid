//! Root ADR 0275: a record update may change the type arguments.

mod ghc_programs;

fn check(prefix: &str) {
    ghc_programs::check(include_str!("adr0275/programs.txt"), prefix);
}

#[test]
fn adr0275_i1_updates_change_types() {
    check("change");
}

#[test]
fn adr0275_i1_fields_that_stay_keep_their_types() {
    check("keep");
}

#[test]
fn adr0275_i2_updates_of_the_same_type_are_unchanged() {
    check("same");
}
