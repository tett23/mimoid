//! ADR 0297: the instances of the C types and the pointers, and the messages of `Ix` and `Enum`.

mod ghc_programs;

const PROGRAMS: &str = include_str!("adr0297/programs.txt");
const INSTANCES: &str = include_str!("data/base-instances.tsv");

#[test]
fn adr0297_i1_c_types_match_ghc() {
    ghc_programs::check_native("adr0297/ctypes.hs", include_str!("adr0297/ctypes.out"));
}

#[test]
fn adr0297_i1_pointer_integers_match_ghc() {
    ghc_programs::check_native("adr0297/intptr.hs", include_str!("adr0297/intptr.out"));
}

#[test]
fn adr0297_i2_foreign_pointers_match_ghc() {
    ghc_programs::check_native(
        "adr0297/foreignptr.hs",
        include_str!("adr0297/foreignptr.out"),
    );
}

#[test]
fn adr0297_i3_no_instance_is_unassigned() {
    assert!(!INSTANCES.contains("no ADR adds it"));
}

#[test]
fn adr0297_i4_index_and_enum_messages_match_ghc() {
    ghc_programs::check(PROGRAMS, "messages");
}
