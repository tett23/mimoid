//! Root ADR 0253: `unsafeCoerce` keeps the value for the uses that GHC allows, and is an error for
//! types that are represented differently.
//!
//! The programs `package …` have the types of the uses that the ADR counts (condition A2):
//!
//! | program | form | uses |
//! | --- | --- | --- |
//! | aeson | B | `Types/FromJSON.hs` 2030, 2118 |
//! | base-orphans | B | `Data/Orphans.hs` 149, 152, 167, 170 |
//! | vector | B | `unsafeCoerceVector` and `unsafeCoerceMVector` of `Primitive` and `Storable` |
//! | semigroupoids | B | `Semigroupoids/Internal.hs` 18-27, `Functor/Alt.hs` 157-163 |
//! | transformers-compat | B | `Classes/Generic/Internal.hs` 684 |
//! | unliftio | B | `Exception/Lens.hs` 100 |
//! | some | A | `Some/Newtype.hs` 93-115 |
//! | lsp-types | A | `Method.hs` 130, 137, `SMethodMap.hs` 44-61, `IxMap.hs` 31, 38 |
//! | row-types | A, B | `Records.hs` 211, 228, 570, `Variants.hs` 138-192, 440, 706-737 |
//! | constraints | B, D | `Char.hs` 42, 49, `Nat.hs` 85, 92, `Symbol.hs` 67-81, `Unsafe.hs` 79-109 |
//! | reflection | D | `Reflection.hs` 161, 198, 237, 262 |
//! | attoparsec basement memory mod random | E | `Buffer.hs` 181, 225; `BoxedArray.hs` 230, `Monad.hs` 99, `Block/Base.hs` 282; `Bytes.hs` 96, `ScrubbedBytes.hs` 96, 160; `Mod.hs` 513; `Array.hs` 217 |
//! | primitive | E | `ByteArray.hs` 138, 290, `PrimArray.hs` 556, `Types.hs` 304-338, `Operations.hs` 165-203, `Control/Monad/Primitive.hs` 297 |
//! | cborg primitive unordered-containers | F | `ByteArray/Internal.hs` 58; `PrimArray.hs` 177; `Internal/Array.hs` 142 |
//! | peg-hs | A, F | `Peg/Runtime/Internal.hs` 1158-1298, 1735-1847 |
//!
//! These uses wait for `GADTs` or `ConstraintKinds` (ADR 0183): form C, which is lsp-types
//! `Method.hs` 71, 79, crypton `Nat.hs` 50, 59, constraints `Unsafe.hs` 48, 52 and row-types
//! `Dictionaries.hs` 132-222; and form G, which is constraints `Forall.hs` 55.

mod ghc_programs;

fn check(prefix: &str) {
    ghc_programs::check(include_str!("adr0253/programs.txt"), prefix);
}

#[test]
fn adr0253_i1_round_trip_through_any() {
    check("any");
}

#[test]
fn adr0253_i2_newtypes_and_phantoms() {
    check("newtype");
}

#[test]
fn adr0253_i3_integers() {
    check("integer");
}

#[test]
fn adr0253_i4_single_method_dictionary() {
    check("dictionary");
}

#[test]
fn adr0253_i5_rejects_other_pairs() {
    check("reject");
}

#[test]
fn adr0253_i6_stays_lazy() {
    check("lazy");
}

#[test]
fn adr0253_a2_package_forms() {
    check("package");
}
