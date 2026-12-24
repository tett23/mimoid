//! Patterns such as `'a'..'z'`.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{assert_e2e_without_and_with_optimization, assert_wasip1};
use mimoid_ocaml::lower::FRONTEND;

fn assert_prints(source: &str, expected: &str) {
    let mods =
        compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&mods, expected);
    assert_wasip1(&mods, expected);
}

#[test]
fn a_range_has_both_ends() {
    assert_prints(
        "let kind = function\n\
         \x20 | 'a'..'z' | '_' -> 1 | 'A' .. 'Z' -> 2 | '0'..'9' as c -> Char.code c - 45\n\
         \x20 | '\\128'..'\\255' -> 8 | _ -> 0\n\
         let () = String.iter (fun c -> print_int (kind c)) \"amz_AZ09`{@[/:\\127\";\n\
         \x20 List.iter (fun n -> print_int (kind (Char.chr n))) [127; 128; 255]\n",
        "1111223120000000088",
    );
}

#[test]
fn a_reversed_range_is_the_same_range() {
    assert_prints(
        "let f = function 'z'..'a' -> 1 | 'b'..'b' -> 2 | _ -> 0\n\
         let () = print_int (f 'a'); print_int (f 'm'); print_int (f 'z'); print_int (f 'A')\n",
        "1110",
    );
}

#[test]
fn a_range_nests_in_other_patterns() {
    assert_prints(
        "let rec go = function\n\
         \x20 | ('a'..'c' as x, Some '0'..'4') :: t -> print_char x; go t\n\
         \x20 | (_, _) :: t -> print_char '-'; go t\n\
         \x20 | [] -> ()\n\
         let () = go ['a', Some '0'; 'c', Some '5'; 'd', Some '1'; 'b', None; 'b', Some '4']\n",
        "a---b",
    );
}

#[test]
fn the_library_uses_ranges() {
    assert_prints(
        "let () =\n\
         \x20 print_string (String.uppercase_ascii \"abc xyz-1\");\n\
         \x20 print_string (String.lowercase_ascii \"ABC XYZ-1\");\n\
         \x20 let b = Buffer.create 16 in\n\
         \x20 Buffer.add_substitute b (fun x -> \"<\" ^ x ^ \">\") \"$foo_1 $(ab) $\";\n\
         \x20 print_string (Buffer.contents b)\n",
        "ABC XYZ-1abc xyz-1<foo_1> <ab> $",
    );
}
