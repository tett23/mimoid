//! The type inference of F# (ADR 0303): Hindley-Milner with the rules of F# that the
//! lowering needs.
//!
//! The inference walks every file in dependency order before the lowering and records the
//! type of each expression by its position. It resolves names with the tables of the
//! lowering, so that both see the same definitions. It never reports a type error: where
//! types do not unify, or where a type is not known, the type is `Ty::Undetermined` and the
//! inference goes on.

mod decls;
mod exprs;
mod patterns;
mod syntax;

use crate::library::{SIGNATURES, SIGNATURES_NAME, library_trees};
use crate::lower::{
    CORE_CHUNKS, FSCORE_PATH, LowerCtx, contains_ident, file_scopes, fsharp_core_chunk,
    module_path_from_path, needed_fsharp_core_chunks_for_cst, parse,
    with_fsharp_core_env_for_chunks,
};
use decls::is_private;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::infer::{
    DataType, Display, Inference, RuntimeKind, RuntimeType, Scheme, TypeTable, UndeterminedPlace,
    free_metas, is_determined, place_of,
};
use mimoid_lang_common::names::{ModulePath, NameEnv};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::{Subst, Ty, unify};
pub(crate) use patterns::whole_type_test;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

pub(crate) use syntax::{
    core_of, inside_parens, is_lambda, is_plain, is_value, unwrap_srtp_tuple_pair, yields,
};

/// The names of the types that the inference knows without a declaration.
pub(crate) const FLOAT: &str = "float";
pub(crate) const FLOAT32: &str = "float32";
pub(crate) const STRING: &str = "string";
pub(crate) const BOOL: &str = "bool";
pub(crate) const CHAR: &str = "char";
pub(crate) const UNIT: &str = "unit";
pub(crate) const INT: &str = "int";
pub(crate) const BIGINT: &str = "bigint";
pub(crate) const LIST: &str = "list";
pub(crate) const ARRAY: &str = "array";
pub(crate) const OPTION: &str = "option";
pub(crate) const VALUE_OPTION: &str = "voption";
pub(crate) const LAZY: &str = "Lazy";

/// Whether `path` is `Lazy.Create` of .NET.
pub(crate) fn is_lazy_create(path: &[String]) -> bool {
    path.strip_prefix(&["System".to_owned()])
        .unwrap_or(path)
        .iter()
        .eq([LAZY, "Create"])
}

/// Whether `path` is `Unchecked.defaultof`.
pub(crate) fn is_unchecked_defaultof(path: &[String]) -> bool {
    let path = path
        .strip_prefix(&[
            "Microsoft".to_owned(),
            "FSharp".to_owned(),
            "Core".to_owned(),
        ])
        .unwrap_or(path);
    let path = path.strip_prefix(&["Operators".to_owned()]).unwrap_or(path);
    path.iter().eq(["Unchecked", "defaultof"])
}

/// Whether `path` is `String.Join` of .NET.
pub(crate) fn is_string_join(path: &[String]) -> bool {
    path.strip_prefix(&["System".to_owned()])
        .unwrap_or(path)
        .iter()
        .eq(["String", "Join"])
}

/// Whether `path` is `String.Equals` of .NET.
pub(crate) fn is_string_equals(path: &[String]) -> bool {
    path.strip_prefix(&["System".to_owned()])
        .unwrap_or(path)
        .iter()
        .eq(["String", "Equals"])
}

/// Whether `path` is `String.Concat` of .NET.
pub(crate) fn is_string_concat(path: &[String]) -> bool {
    path.strip_prefix(&["System".to_owned()])
        .unwrap_or(path)
        .iter()
        .eq(["String", "Concat"])
}

/// Whether `path` is `String.Format` of .NET.
pub(crate) fn is_string_format(path: &[String]) -> bool {
    path.strip_prefix(&["System".to_owned()])
        .unwrap_or(path)
        .iter()
        .eq(["String", "Format"])
}

pub(crate) const CULTURE_INFO: &str = "CultureInfo";

/// Whether `path` is `CultureInfo.InvariantCulture` (with optional `System.Globalization.` prefix).
pub(crate) fn is_invariant_culture(path: &[String]) -> bool {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path
        .strip_prefix(&["Globalization".to_owned()])
        .unwrap_or(path);
    path.iter().eq(["CultureInfo", "InvariantCulture"])
}

pub(crate) const STRING_BUILDER: &str = "System.Text.StringBuilder";

/// Whether `path` is `StringBuilder`, `Text.StringBuilder`, or `System.Text.StringBuilder`.
pub(crate) fn is_string_builder(path: &[String]) -> bool {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path.strip_prefix(&["Text".to_owned()]).unwrap_or(path);
    path.iter().eq(["StringBuilder"])
}

pub(crate) const TEXT_READER: &str = "System.IO.TextReader";

/// Whether `path` is `StringReader`, `IO.StringReader`, or `System.IO.StringReader`.
pub(crate) fn is_string_reader(path: &[String]) -> bool {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path.strip_prefix(&["IO".to_owned()]).unwrap_or(path);
    path.iter().eq(["StringReader"])
}

pub(crate) const UNICODE_CATEGORY: &str = "UnicodeCategory";

/// The integer value of a `System.Globalization.UnicodeCategory` member.
pub(crate) fn unicode_category_value(path: &[String]) -> Option<i64> {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path
        .strip_prefix(&["Globalization".to_owned()])
        .unwrap_or(path);
    let [ty, member] = path else {
        return None;
    };
    if ty != UNICODE_CATEGORY {
        return None;
    }
    Some(match member.as_str() {
        "UppercaseLetter" => 0,
        "LowercaseLetter" => 1,
        "TitlecaseLetter" => 2,
        "ModifierLetter" => 3,
        "OtherLetter" => 4,
        "NonSpacingMark" => 5,
        "SpacingCombiningMark" => 6,
        "EnclosingMark" => 7,
        "DecimalDigitNumber" => 8,
        "LetterNumber" => 9,
        "OtherNumber" => 10,
        "SpaceSeparator" => 11,
        "LineSeparator" => 12,
        "ParagraphSeparator" => 13,
        "Control" => 14,
        "Format" => 15,
        "Surrogate" => 16,
        "PrivateUse" => 17,
        "ConnectorPunctuation" => 18,
        "DashPunctuation" => 19,
        "OpenPunctuation" => 20,
        "ClosePunctuation" => 21,
        "InitialQuotePunctuation" => 22,
        "FinalQuotePunctuation" => 23,
        "OtherPunctuation" => 24,
        "MathSymbol" => 25,
        "CurrencySymbol" => 26,
        "ModifierSymbol" => 27,
        "OtherSymbol" => 28,
        "OtherNotAssigned" => 29,
        _ => return None,
    })
}

/// Whether `path` is `Char.GetUnicodeCategory` or `System.Char.GetUnicodeCategory`.
pub(crate) fn is_char_get_unicode_category(path: &[String]) -> bool {
    path.strip_prefix(&["System".to_owned()])
        .unwrap_or(path)
        .iter()
        .eq(["Char", "GetUnicodeCategory"])
}

/// Whether `path` is `String.IsNullOrEmpty` or `System.String.IsNullOrEmpty`.
pub(crate) fn is_string_is_null_or_empty(path: &[String]) -> bool {
    path.strip_prefix(&["System".to_owned()])
        .unwrap_or(path)
        .iter()
        .eq(["String", "IsNullOrEmpty"])
}

pub(crate) const STRING_COMPARISON: &str = "StringComparison";

/// The integer value of a `System.StringComparison` member.
pub(crate) fn string_comparison_value(path: &[String]) -> Option<i64> {
    let [ty, member] = path.strip_prefix(&["System".to_owned()]).unwrap_or(path) else {
        return None;
    };
    if ty != STRING_COMPARISON {
        return None;
    }
    Some(match member.as_str() {
        "CurrentCulture" => 0,
        "CurrentCultureIgnoreCase" => 1,
        "InvariantCulture" => 2,
        "InvariantCultureIgnoreCase" => 3,
        "Ordinal" => 4,
        "OrdinalIgnoreCase" => 5,
        _ => return None,
    })
}

pub(crate) const STRING_SPLIT_OPTIONS: &str = "StringSplitOptions";

/// The integer value of a `System.StringSplitOptions` member.
pub(crate) fn string_split_options_value(path: &[String]) -> Option<i64> {
    let [ty, member] = path.strip_prefix(&["System".to_owned()]).unwrap_or(path) else {
        return None;
    };
    if ty != STRING_SPLIT_OPTIONS {
        return None;
    }
    Some(match member.as_str() {
        "None" => 0,
        "RemoveEmptyEntries" => 1,
        "TrimEntries" => 2,
        _ => return None,
    })
}

pub(crate) const REGEX_OPTIONS: &str = "RegexOptions";

/// The integer value of a `System.Text.RegularExpressions.RegexOptions` member.
pub(crate) fn regex_options_value(path: &[String]) -> Option<i64> {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path.strip_prefix(&["Text".to_owned()]).unwrap_or(path);
    let path = path
        .strip_prefix(&["RegularExpressions".to_owned()])
        .unwrap_or(path);
    let [ty, member] = path else {
        return None;
    };
    if ty != REGEX_OPTIONS {
        return None;
    }
    Some(match member.as_str() {
        "None" => 0,
        "IgnoreCase" => 1,
        "Multiline" => 2,
        "ExplicitCapture" => 4,
        "Compiled" => 8,
        "Singleline" => 16,
        "IgnorePatternWhitespace" => 32,
        "RightToLeft" => 64,
        "ECMAScript" => 256,
        "CultureInvariant" => 512,
        "NonBacktracking" => 1024,
        _ => return None,
    })
}

pub(crate) const REGEX: &str = "System.Text.RegularExpressions.Regex";
pub(crate) const REGEX_MATCH: &str = "System.Text.RegularExpressions.Match";

/// Whether `path` is `Regex`, `RegularExpressions.Regex`, `Text.RegularExpressions.Regex`, or
/// `System.Text.RegularExpressions.Regex`.
pub(crate) fn is_regex(path: &[String]) -> bool {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path.strip_prefix(&["Text".to_owned()]).unwrap_or(path);
    let path = path
        .strip_prefix(&["RegularExpressions".to_owned()])
        .unwrap_or(path);
    path.iter().eq(["Regex"])
}

/// The `(enum_type_name, value)` of a known .NET enum constant (`StringComparison`,
/// `StringSplitOptions`, `RegexOptions`, `NumberStyles`).
pub(crate) fn builtin_enum_value(path: &[String]) -> Option<(&'static str, i64)> {
    string_comparison_value(path)
        .map(|v| (STRING_COMPARISON, v))
        .or_else(|| string_split_options_value(path).map(|v| (STRING_SPLIT_OPTIONS, v)))
        .or_else(|| regex_options_value(path).map(|v| (REGEX_OPTIONS, v)))
        .or_else(|| number_styles_value(path).map(|v| (NUMBER_STYLES, v)))
        .or_else(|| unicode_category_value(path).map(|v| (UNICODE_CATEGORY, v)))
}

pub(crate) const NUMBER_STYLES: &str = "NumberStyles";

/// The integer value of a `System.Globalization.NumberStyles` member.
pub(crate) fn number_styles_value(path: &[String]) -> Option<i64> {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path
        .strip_prefix(&["Globalization".to_owned()])
        .unwrap_or(path);
    let [ty, member] = path else {
        return None;
    };
    if ty != NUMBER_STYLES {
        return None;
    }
    Some(match member.as_str() {
        "None" => 0,
        "AllowLeadingWhite" => 1,
        "AllowTrailingWhite" => 2,
        "AllowLeadingSign" => 4,
        "AllowTrailingSign" => 8,
        "AllowParentheses" => 16,
        "AllowDecimalPoint" => 32,
        "AllowThousands" => 64,
        "AllowExponent" => 128,
        "AllowCurrencySymbol" => 256,
        "AllowHexSpecifier" => 512,
        "AllowBinarySpecifier" => 1024,
        "Integer" => 7,
        "HexNumber" => 515,
        "Number" => 111,
        "Float" => 167,
        "Currency" => 383,
        "Any" => 511,
        "BinaryNumber" => 1027,
        _ => return None,
    })
}

pub(crate) const HASH_SET: &str = "System.Collections.Generic.HashSet";
pub(crate) const RESIZE_ARRAY: &str = "System.Collections.Generic.List";
pub(crate) const DICTIONARY: &str = "System.Collections.Generic.Dictionary";
pub(crate) const IDICTIONARY: &str = "System.Collections.Generic.IDictionary";
pub(crate) const ENUMERATOR: &str = "__Sequence.__Enumerator`1";

/// The key and value types of `Dictionary<'K, 'V>` or `IDictionary<'K, 'V>`.
pub(crate) fn dictionary_args(ty: &Ty) -> Option<(&Ty, &Ty)> {
    two_arguments_of(ty, DICTIONARY).or_else(|| two_arguments_of(ty, IDICTIONARY))
}

/// Whether `path` is `HashSet`, `Generic.HashSet`, `Collections.Generic.HashSet`, or
/// `System.Collections.Generic.HashSet` (with optional `` `1 `` generic arity suffix).
pub(crate) fn is_hash_set(path: &[String]) -> bool {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path
        .strip_prefix(&["Collections".to_owned()])
        .unwrap_or(path);
    let path = path.strip_prefix(&["Generic".to_owned()]).unwrap_or(path);
    matches!(path, [name] if name == "HashSet" || name == "HashSet`1")
}

/// Whether `path` is `ResizeArray` or `System.Collections.Generic.List`.
pub(crate) fn is_resize_array(path: &[String]) -> bool {
    if matches!(path, [name] if name == "ResizeArray" || name == "ResizeArray`1") {
        return true;
    }
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path
        .strip_prefix(&["Collections".to_owned()])
        .unwrap_or(path);
    matches!(
        path,
        [g, name] if g == "Generic" && (name == "List" || name == "List`1")
    )
}

/// Whether `path` is `Dictionary`, `Generic.Dictionary`, `Collections.Generic.Dictionary`, or
/// `System.Collections.Generic.Dictionary`.
pub(crate) fn is_dictionary(path: &[String]) -> bool {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    let path = path
        .strip_prefix(&["Collections".to_owned()])
        .unwrap_or(path);
    let path = path.strip_prefix(&["Generic".to_owned()]).unwrap_or(path);
    matches!(path, [name] if name == "Dictionary" || name == "Dictionary`2")
}

/// Whether `path` is `Object.ReferenceEquals` or `System.Object.ReferenceEquals`.
pub(crate) fn is_object_reference_equals(path: &[String]) -> bool {
    let path = path.strip_prefix(&["System".to_owned()]).unwrap_or(path);
    path.iter().eq(["Object", "ReferenceEquals"])
}

/// Whether `path` is `String` or `System.String` (constructor call).
pub(crate) fn is_system_string_ctor(path: &[String]) -> bool {
    path.strip_prefix(&["System".to_owned()])
        .unwrap_or(path)
        .iter()
        .eq(["String"])
}

/// A constant numeric bound or special value on a .NET primitive type.
#[derive(Clone, Copy, Debug)]
pub(crate) enum NumericBound {
    Int(i64),
    Char(u16),
    Float(f64),
    Float32(f32),
}

/// The `(fsharp_type_name, value)` of a known .NET primitive constant (`MinValue`, `MaxValue`,
/// `Epsilon`, `NaN`, `PositiveInfinity`, `NegativeInfinity`), with optional `System.` prefix.
pub(crate) fn numeric_bound_value(path: &[String]) -> Option<(&'static str, NumericBound)> {
    let [ty, member] = path.strip_prefix(&["System".to_owned()]).unwrap_or(path) else {
        return None;
    };
    Some(match (ty.as_str(), member.as_str()) {
        ("Char", "MinValue") => (CHAR, NumericBound::Char(0)),
        ("Char", "MaxValue") => (CHAR, NumericBound::Char(u16::MAX)),
        ("SByte", "MinValue") => ("sbyte", NumericBound::Int(i64::from(i8::MIN))),
        ("SByte", "MaxValue") => ("sbyte", NumericBound::Int(i64::from(i8::MAX))),
        ("Byte", "MinValue") => ("byte", NumericBound::Int(0)),
        ("Byte", "MaxValue") => ("byte", NumericBound::Int(i64::from(u8::MAX))),
        ("Int16", "MinValue") => ("int16", NumericBound::Int(i64::from(i16::MIN))),
        ("Int16", "MaxValue") => ("int16", NumericBound::Int(i64::from(i16::MAX))),
        ("UInt16", "MinValue") => ("uint16", NumericBound::Int(0)),
        ("UInt16", "MaxValue") => ("uint16", NumericBound::Int(i64::from(u16::MAX))),
        ("Int32", "MinValue") => (INT, NumericBound::Int(i64::from(i32::MIN))),
        ("Int32", "MaxValue") => (INT, NumericBound::Int(i64::from(i32::MAX))),
        ("UInt32", "MinValue") => ("uint32", NumericBound::Int(0)),
        ("UInt32", "MaxValue") => ("uint32", NumericBound::Int(i64::from(u32::MAX))),
        ("Int64", "MinValue") => ("int64", NumericBound::Int(i64::MIN)),
        ("Int64", "MaxValue") => ("int64", NumericBound::Int(i64::MAX)),
        ("UInt64", "MinValue") => ("uint64", NumericBound::Int(0)),
        ("UInt64", "MaxValue") => ("uint64", NumericBound::Int(-1)),
        ("Double", "MinValue") => (FLOAT, NumericBound::Float(f64::MIN)),
        ("Double", "MaxValue") => (FLOAT, NumericBound::Float(f64::MAX)),
        ("Double", "Epsilon") => (FLOAT, NumericBound::Float(f64::from_bits(1))),
        ("Double", "NaN") => (FLOAT, NumericBound::Float(f64::NAN)),
        ("Double", "PositiveInfinity") => (FLOAT, NumericBound::Float(f64::INFINITY)),
        ("Double", "NegativeInfinity") => (FLOAT, NumericBound::Float(f64::NEG_INFINITY)),
        ("Single", "MinValue") => (FLOAT32, NumericBound::Float32(f32::MIN)),
        ("Single", "MaxValue") => (FLOAT32, NumericBound::Float32(f32::MAX)),
        ("Single", "Epsilon") => (FLOAT32, NumericBound::Float32(f32::from_bits(1))),
        ("Single", "NaN") => (FLOAT32, NumericBound::Float32(f32::NAN)),
        ("Single", "PositiveInfinity") => (FLOAT32, NumericBound::Float32(f32::INFINITY)),
        ("Single", "NegativeInfinity") => (FLOAT32, NumericBound::Float32(f32::NEG_INFINITY)),
        _ => return None,
    })
}

/// Whether `path` is `Char.ToUpperInvariant` / `Char.ToLowerInvariant` of .NET.
pub(crate) fn char_change_case(path: &[String]) -> Option<bool> {
    let [ty, member] = path.strip_prefix(&["System".to_owned()]).unwrap_or(path) else {
        return None;
    };
    if ty != "Char" {
        return None;
    }
    match member.as_str() {
        "ToUpperInvariant" => Some(true),
        "ToLowerInvariant" => Some(false),
        _ => None,
    }
}

/// The predicate name of `Double.IsNaN` / `Double.IsInfinity` / `Double.IsPositiveInfinity` /
/// `Double.IsNegativeInfinity` (with optional `System.`).
pub(crate) fn double_predicate(path: &[String]) -> Option<&'static str> {
    let [ty, member] = path.strip_prefix(&["System".to_owned()]).unwrap_or(path) else {
        return None;
    };
    if ty != "Double" {
        return None;
    }
    match member.as_str() {
        "IsNaN" => Some("IsNaN"),
        "IsInfinity" => Some("IsInfinity"),
        "IsPositiveInfinity" => Some("IsPositiveInfinity"),
        "IsNegativeInfinity" => Some("IsNegativeInfinity"),
        _ => None,
    }
}

/// The predicate name of `Char.IsLetterOrDigit` / `IsLetter` / `IsDigit` / `IsUpper` / `IsLower` /
/// `IsWhiteSpace` (with optional `System.`).
pub(crate) fn char_predicate(path: &[String]) -> Option<&'static str> {
    let [ty, member] = path.strip_prefix(&["System".to_owned()]).unwrap_or(path) else {
        return None;
    };
    if ty != "Char" {
        return None;
    }
    match member.as_str() {
        "IsLetterOrDigit" => Some("IsLetterOrDigit"),
        "IsLetter" => Some("IsLetter"),
        "IsDigit" => Some("IsDigit"),
        "IsUpper" => Some("IsUpper"),
        "IsLower" => Some("IsLower"),
        "IsWhiteSpace" => Some("IsWhiteSpace"),
        "IsControl" => Some("IsControl"),
        _ => None,
    }
}

/// The F# target type name of a primitive .NET `TryParse` method (with optional `System.` prefix).
pub(crate) fn try_parse_target(path: &[String]) -> Option<&'static str> {
    let [ty, member] = path.strip_prefix(&["System".to_owned()]).unwrap_or(path) else {
        return None;
    };
    if member != "TryParse" {
        return None;
    }
    Some(match ty.as_str() {
        "Boolean" => BOOL,
        "SByte" => "sbyte",
        "Byte" => "byte",
        "Int16" => "int16",
        "UInt16" => "uint16",
        "Int32" => INT,
        "UInt32" => "uint32",
        "Int64" => "int64",
        "UInt64" => "uint64",
        "Double" => FLOAT,
        "Single" => FLOAT32,
        "Char" => CHAR,
        _ => return None,
    })
}
pub(crate) const RESULT: &str = "Result";
/// The type of the values that `ref` makes, and its declaration in the library.
pub(crate) const REF: &str = "ref";
pub(crate) const REF_TYPE: &str = "__Ref.Ref`1";
pub(crate) const SEQ: &str = "seq";
pub(crate) const OBJ: &str = "obj";
/// The type `T` of a test `:? T` is recorded as an argument of this constructor, unless every value
/// of a class `T` passes the test.
pub(crate) const TESTED: &str = "_Tested";
pub(crate) const EXN: &str = "exn";

/// The integer types: values of all of them are machine integers.
const INTEGERS: [&str; 11] = [
    INT,
    "int64",
    "int16",
    "sbyte",
    "byte",
    "uint16",
    "uint32",
    "uint64",
    "nativeint",
    "unativeint",
    "enum",
];

pub(crate) fn is_integer(ty: &Ty) -> bool {
    matches!(ty, Ty::Con(c) if INTEGERS.contains(&c.as_str()))
}

/// The number of bits of the integer type with the name `con`, and whether it has a sign. The
/// values of an enumeration are of the type `int`.
pub(crate) fn integer_size(con: &str) -> Option<(u32, bool)> {
    Some(match con {
        "sbyte" => (8, true),
        "byte" => (8, false),
        "int16" => (16, true),
        "uint16" => (16, false),
        INT | "enum" => (32, true),
        "uint32" => (32, false),
        "int64" | "nativeint" => (64, true),
        "uint64" | "unativeint" => (64, false),
        _ => return None,
    })
}

/// The type of tuples of `items`.
pub(crate) fn tuple(items: Vec<Ty>) -> Ty {
    Ty::apps(Ty::con(&format!("*{}", items.len())), items)
}

/// The item types of a tuple type.
pub(crate) fn tuple_items(ty: &Ty) -> Option<Vec<&Ty>> {
    let (head, args) = ty.spine();
    matches!(head, Ty::Con(c) if c.starts_with('*')).then_some(args)
}

/// Whether a value of the type `from` is remembered not to be a list where a `seq` is needed: a set
/// or a map, which are lists here, or a value of an unknown type.
pub(crate) fn changes_to_sequence(from: &Ty, to: &Ty) -> bool {
    to.head_con() == Some(SEQ)
        && (*from == Ty::Undetermined || matches!(from.head_con(), Some("Set" | "Map")))
}

/// The argument of the type constructor `con` with one parameter.
pub(crate) fn argument_of<'a>(ty: &'a Ty, con: &str) -> Option<&'a Ty> {
    match ty {
        Ty::App(f, a) if **f == Ty::con(con) => Some(a),
        _ => None,
    }
}

/// The arguments of the type constructor `con` with two parameters.
pub(crate) fn two_arguments_of<'a>(ty: &'a Ty, con: &str) -> Option<(&'a Ty, &'a Ty)> {
    match ty {
        Ty::App(f, b) => match &**f {
            Ty::App(g, a) if **g == Ty::con(con) => Some((a, b)),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn of(con: &str, arg: Ty) -> Ty {
    Ty::app(Ty::con(con), arg)
}

/// A parameter of a method or constructor, with whether it is `?optional`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParamSpec {
    pub(crate) name: String,
    pub(crate) optional: bool,
}

/// A declared type.
#[derive(Debug, Clone, Default)]
struct TypeDef {
    params: Vec<String>,
    kind: Kind,
    /// The types of the members: a property has its type, a method is a function of its
    /// arguments. An overloaded member has an undetermined type here, with candidates in
    /// `overloads`.
    members: BTreeMap<String, Scheme>,
    /// Overload candidates for members with more than one declaration, in declaration order.
    overloads: BTreeMap<String, Vec<Scheme>>,
    /// Type parameters written on overload heads, parallel to `overloads`.
    overload_written: BTreeMap<String, Vec<Vec<Ty>>>,
    /// Parameter specs of methods (for optional parameters and named arguments).
    member_param_specs: BTreeMap<String, Vec<ParamSpec>>,
    /// The types of the type parameters that the heads of the members write, in order (ADR 0326).
    written: BTreeMap<String, Vec<Ty>>,
    bases: Vec<Ty>,
    is_interface: bool,
    /// The type has the attribute `AllowNullLiteral`.
    allows_null: bool,
}

#[derive(Debug, Clone, Default)]
enum Kind {
    Record(Vec<(String, Ty)>),
    Union,
    Enum,
    Abbreviation(Ty),
    #[default]
    Class,
}

/// The names of the variables in `types`.
fn names_of(types: &[Ty]) -> impl Iterator<Item = String> + '_ {
    types.iter().filter_map(|t| match t {
        Ty::Var(name) => Some(name.to_string()),
        _ => None,
    })
}

/// The first `count` parameters of the function type `ty`, and the rest.
fn split_written(ty: Ty, count: usize) -> (Vec<Ty>, Ty) {
    let mut params = Vec::with_capacity(count);
    let mut rest = ty;
    while params.len() < count {
        let Ty::Pi { dom, cod, .. } = rest else {
            break;
        };
        params.push(*dom);
        rest = *cod;
    }
    (params, rest)
}

/// The types that a file declares: of its values by symbol, and its types by path.
#[derive(Debug, Clone, Default)]
struct FileTypes {
    values: BTreeMap<String, Scheme>,
    /// Parameter specs of constructors and static methods, keyed by symbol.
    param_specs: BTreeMap<String, Vec<ParamSpec>>,
    /// The types of the type parameters that the heads of the functions write, in order.
    written: BTreeMap<String, Vec<Ty>>,
    /// Symbols of top-level `let inline` functions defined in this file (ADR 0470).
    inline_fns: BTreeSet<String>,
    types: BTreeMap<String, TypeDef>,
    data: BTreeMap<String, DataType>,
    runtime_types: BTreeMap<String, RuntimeType>,
}

impl FileTypes {
    fn extend(&mut self, other: FileTypes) {
        self.values.extend(other.values);
        self.param_specs.extend(other.param_specs);
        self.written.extend(other.written);
        self.inline_fns.extend(other.inline_fns);
        self.types.extend(other.types);
        self.data.extend(other.data);
        self.runtime_types.extend(other.runtime_types);
    }
}

/// The types of the inputs before this one and of the library.
#[derive(Clone, Copy)]
struct Known<'a> {
    inputs: &'a FileTypes,
    library: &'a [&'static FileTypes],
}

impl Known<'_> {
    fn written(&self, sym: &str) -> &[Ty] {
        self.inputs.written.get(sym).map_or(&[], Vec::as_slice)
    }

    fn value(&self, sym: &str) -> Option<&Scheme> {
        self.inputs
            .values
            .get(sym)
            .or_else(|| self.library.iter().find_map(|f| f.values.get(sym)))
    }

    fn type_def(&self, path: &str) -> Option<&TypeDef> {
        self.inputs
            .types
            .get(path)
            .or_else(|| self.library.iter().find_map(|f| f.types.get(path)))
    }

    fn param_specs(&self, sym: &str) -> Option<&[ParamSpec]> {
        self.inputs
            .param_specs
            .get(sym)
            .map(Vec::as_slice)
            .or_else(|| {
                self.library
                    .iter()
                    .find_map(|f| f.param_specs.get(sym).map(Vec::as_slice))
            })
    }
}

/// What the context of an expression says about its type.
#[derive(Clone, Copy)]
enum Expected<'a> {
    Nothing,
    /// The type that the expression probably has.
    Hint(&'a Ty),
    /// The type that the expression is converted to.
    Want(&'a Ty),
}

/// Why the type of the expression at a place is not known.
struct Cause {
    place: (usize, usize),
    text: String,
}

struct Infer<'a> {
    names: LowerCtx,
    known: Known<'a>,
    file: FileTypes,
    s: Subst,
    table: TypeTable,
    /// The local variables, innermost last.
    locals: Vec<(String, Scheme)>,
    /// The type variables that annotations of the current declaration name.
    type_vars: BTreeMap<String, Ty>,
    /// The types that an operator restricts to numbers, with their defaults. They are not
    /// generalized.
    restricted: Vec<(Ty, &'static str)>,
    /// The types of the top-level values and functions that are not generalized.
    shared: Vec<Ty>,
    causes: Vec<Cause>,
    /// The number of pairs of types that did not unify.
    failures: usize,
    /// Whether `List` is the class of .NET, not the list of F#.
    opens_generic_collections: bool,
    /// Whether the current declaration has the attribute `AllowNullLiteral`.
    allows_null: bool,
    /// What the attributes of the current declaration and the modules around it say about the
    /// texts of the types in it.
    display: Display,
}

impl<'a> Infer<'a> {
    fn new(names: LowerCtx, known: Known<'a>) -> Self {
        Self {
            names,
            known,
            file: FileTypes::default(),
            s: Subst::new(),
            table: TypeTable::default(),
            locals: Vec::new(),
            type_vars: BTreeMap::new(),
            restricted: Vec::new(),
            shared: Vec::new(),
            causes: Vec::new(),
            failures: 0,
            opens_generic_collections: false,
            allows_null: false,
            display: Display::default(),
        }
    }

    fn value(&self, sym: &str) -> Option<&Scheme> {
        self.file.values.get(sym).or_else(|| self.known.value(sym))
    }

    /// The types of the type parameters that the definition of `sym` writes.
    fn written(&self, sym: &str) -> &[Ty] {
        let own = self.file.written.get(sym).map(Vec::as_slice);
        own.unwrap_or_else(|| self.known.written(sym))
    }

    fn type_def(&self, path: &str) -> Option<&TypeDef> {
        self.file
            .types
            .get(path)
            .or_else(|| self.known.type_def(path))
    }

    fn param_specs(&self, sym: &str) -> Option<&[ParamSpec]> {
        self.file
            .param_specs
            .get(sym)
            .map(Vec::as_slice)
            .or_else(|| self.known.param_specs(sym))
    }

    fn local(&self, name: &str) -> Option<&Scheme> {
        self.locals
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, t)| t)
    }

    fn is_unsolved(&self, ty: &Ty) -> bool {
        matches!(self.s.shallow(ty), Ty::Meta(_))
    }

    /// An undetermined type, with the reason for the count of ADR 0303 `A3`.
    fn undetermined(&mut self, node: &CstNode, why: String) -> Ty {
        self.causes.push(Cause {
            place: place_of(node),
            text: why,
        });
        Ty::Undetermined
    }

    /// A type that an operator restricts to numbers.
    fn number(&mut self, default: &'static str) -> Ty {
        let t = self.s.fresh();
        self.restricted.push((t.clone(), default));
        t
    }

    /// The default of a number in `wanted` is not its type when a part of the type `actual` of the
    /// value is not known: the unknown part may be the number.
    fn drop_defaults(&mut self, wanted: &Ty, actual: &Ty) {
        if self.restricted.is_empty() {
            return;
        }
        let s = &self.s;
        let mut unknown = Vec::new();
        free_metas(s, wanted, &mut unknown);
        if unknown.is_empty() || !s.apply(actual).has_undetermined() {
            return;
        }
        self.restricted
            .retain(|(t, _)| !matches!(s.shallow(t), Ty::Meta(m) if unknown.contains(&m)));
    }

    /// Unify two types. The types that do not unify stay as they are.
    fn same(&mut self, node: &CstNode, a: &Ty, b: &Ty) -> bool {
        let ok = unify(&mut self.s, a, b).is_ok();
        if !ok {
            self.failures += 1;
            self.undetermined(node, "types that do not unify".to_owned());
        }
        ok
    }

    /// Take what is certain from a type that an expression probably has.
    fn hint(&mut self, actual: &Ty, probable: &Ty) {
        let (a, p) = (self.s.shallow(actual), self.s.shallow(probable));
        match (&a, &p) {
            (Ty::Meta(_), t) if self.accepts_subtypes(t) => {}
            (Ty::Meta(_), _) | (_, Ty::Meta(_)) => {
                let _ = unify(&mut self.s, &a, &p);
            }
            (Ty::App(f, x), Ty::App(g, y)) => {
                let sequence =
                    |t: &Ty| matches!(t, Ty::Con(c) if [SEQ, LIST, ARRAY].contains(&c.as_str()));
                if f == g || (sequence(f) && sequence(g)) {
                    self.hint(x, y);
                } else if matches!((&**f, &**g), (Ty::App(..), Ty::App(..))) {
                    self.hint(f, g);
                    self.hint(x, y);
                }
            }
            (
                Ty::Pi { dom, cod, .. },
                Ty::Pi {
                    dom: dom2,
                    cod: cod2,
                    ..
                },
            ) => {
                self.hint(dom, dom2);
                self.hint(cod, cod2);
            }
            _ => {}
        }
    }

    /// Whether values of other types are passed where `ty` is needed.
    fn accepts_subtypes(&self, ty: &Ty) -> bool {
        match ty.head_con() {
            Some(OBJ | SEQ | IDICTIONARY) => true,
            Some(c) => self
                .type_def(c)
                .is_some_and(|d| matches!(d.kind, Kind::Class)),
            None => false,
        }
    }

    /// Whether a value of the type `actual` is passed where `wanted` is needed without
    /// being of that type.
    fn is_subtype(&mut self, node: &CstNode, wanted: &Ty, actual: &Ty) -> bool {
        if matches!(actual, Ty::Meta(_)) || !self.accepts_subtypes(wanted) {
            return false;
        }
        if let (Some((wk, wv)), Some((ak, av))) = (
            two_arguments_of(wanted, IDICTIONARY),
            two_arguments_of(actual, DICTIONARY),
        ) {
            return self.same(node, wk, ak) && self.same(node, wv, av);
        }
        match (argument_of(wanted, SEQ), actual) {
            (Some(item), Ty::App(f, a)) if matches!(&**f, Ty::Con(c) if [LIST, ARRAY, "Set"].contains(&c.as_str())) => {
                self.same(node, item, a)
            }
            (Some(item), Ty::Con(c)) if c == STRING => self.same(node, item, &Ty::con(CHAR)),
            _ => wanted.head_con() != actual.head_con(),
        }
    }

    /// Whether `ty` is an interface of the inputs.
    fn is_interface(&self, ty: &Ty) -> bool {
        let def = ty.head_con().and_then(|c| self.type_def(c));
        def.is_some_and(|d| d.is_interface)
    }

    /// Whether a value of the type `from` becomes another value where the interface `to` is
    /// needed (ADR 0366).
    fn changes_to_interface(&self, from: &Ty, to: &Ty) -> bool {
        let def = from.head_con().and_then(|c| self.type_def(c));
        from.head_con() != to.head_con()
            && self.is_interface(to)
            && def.is_some_and(|d| matches!(d.kind, Kind::Class))
    }

    /// The type of the expression `node` of the type `actual` where `wanted` is needed.
    fn convert(&mut self, node: &CstNode, wanted: &Ty, actual: &Ty) -> Ty {
        self.drop_defaults(wanted, actual);
        let (w, a) = (self.s.shallow(wanted), self.s.shallow(actual));
        let is_object = w == Ty::con(OBJ) && a != w && !matches!(a, Ty::Meta(_));
        if is_object || self.changes_to_interface(&a, &w) {
            self.table.record_change(place_of(node), node, a, w.clone());
            return w;
        }
        if changes_to_sequence(&a, &w) {
            self.is_subtype(node, &w, &a);
            self.table.record_change(place_of(node), node, a, w.clone());
            return w;
        }
        if a == Ty::Undetermined || w == Ty::Undetermined {
            return a;
        }
        if is_integer(&a) && w == Ty::con(FLOAT) {
            self.table.record_conversion(place_of(node));
            return w;
        }
        if is_integer(&a) && is_integer(&w) {
            return w;
        }
        if self.is_subtype(node, &w, &a) {
            return a;
        }
        if self.same(node, &w, &a) {
            w
        } else {
            Ty::Undetermined
        }
    }

    /// The scheme of a definition: what neither the locals, nor a shared type, nor an
    /// operator fixes becomes a type variable.
    fn generalize(&mut self, ty: &Ty, inline: bool) -> Scheme {
        let mut fixed = Vec::new();
        for (_, scheme) in &self.locals {
            free_metas(&self.s, &scheme.ty, &mut fixed);
        }
        for t in &self.shared {
            free_metas(&self.s, t, &mut fixed);
        }
        let s = &self.s;
        self.restricted
            .retain(|(t, _)| matches!(s.shallow(t), Ty::Meta(_)));
        if inline {
            let mut own = Vec::new();
            free_metas(s, ty, &mut own);
            own.retain(|m| !fixed.contains(m));
            self.restricted
                .retain(|(t, _)| !matches!(s.shallow(t), Ty::Meta(m) if own.contains(&m)));
        } else {
            for (t, _) in &self.restricted {
                free_metas(s, t, &mut fixed);
            }
        }
        Scheme::generalize(s, ty, &fixed.into_iter().collect::<BTreeSet<_>>())
    }

    /// The types for the type parameters `names` that the head at `node` writes. The annotations
    /// of the definition name them. Only the operators of an `inline` function are chosen by the
    /// types of its uses, so its parameters are types that the body may restrict.
    fn declare_type_params(&mut self, node: &CstNode, names: &[String], inline: bool) -> Vec<Ty> {
        let declare = |name: &String| {
            let t = if inline {
                self.s.fresh()
            } else {
                Ty::var(&format!("{name}@{}", node.span.start.offset))
            };
            self.type_vars.insert(name.clone(), t.clone());
            t
        };
        names.iter().map(declare).collect()
    }

    /// Like [`Infer::generalize`], for a definition that writes the type parameters `written`.
    /// Their types get the names of the variables of the scheme.
    fn generalize_written(&mut self, ty: &Ty, written: &[Ty], inline: bool) -> (Scheme, Vec<Ty>) {
        let whole = Ty::arrows(written.to_vec(), ty.clone());
        let scheme = self.generalize(&whole, inline);
        let (written, ty) = split_written(scheme.ty, written.len());
        let mut vars = scheme.vars;
        vars.extend(
            names_of(&written)
                .filter(|v| !vars.contains(v))
                .collect::<Vec<_>>(),
        );
        (Scheme { vars, ty }, written)
    }

    /// The type of a use of `name`, whose definition has the type `scheme` and writes the type
    /// parameters `written`. `args` are the expression and its type arguments.
    fn instantiate(
        &mut self,
        name: &str,
        scheme: &Scheme,
        written: &[Ty],
        args: Option<(&CstNode, &CstNode)>,
    ) -> Ty {
        let count = |list: &CstNode| {
            let list = list.child_rule("TypeArgList");
            list.map_or(0, |a| a.child_rules("TypeArg").len())
        };
        // The signatures of the library do not write the type parameters.
        let only = match scheme.vars.as_slice() {
            [v] if args.is_some_and(|(_, list)| count(list) == 1) => Some(Ty::var(v)),
            _ => None,
        };
        let written = if written.is_empty() {
            only.as_slice()
        } else {
            written
        };
        if written.is_empty() {
            return scheme.instantiate(&mut self.s);
        }
        // The definition may not be generalized yet.
        let whole = Scheme {
            vars: scheme.vars.clone(),
            ty: Ty::arrows(written.to_vec(), self.s.apply(&scheme.ty)),
        };
        let whole = whole.instantiate(&mut self.s);
        let (params, ty) = split_written(whole, written.len());
        let Some((node, args)) = args else {
            return ty;
        };
        let args = args.child_rule("TypeArgList");
        let args = args.map(|a| a.child_rules("TypeArg")).unwrap_or_default();
        if args.len() != written.len() {
            let (takes, given) = (written.len(), args.len());
            let plural = if takes == 1 { "" } else { "s" };
            let verb = if given == 1 { "is" } else { "are" };
            let (line, column) = (node.span.start.line, node.span.start.column);
            self.table.errors.push(format!(
                "{line}:{column}: `{name}` takes {takes} type argument{plural}, but {given} {verb} written"
            ));
            return Ty::Undetermined;
        }
        for (arg, param) in args.into_iter().zip(params) {
            if let Some(t) = arg.child_rule("Type") {
                let t = self.annotation(t);
                self.same(node, &param, &t);
            }
        }
        ty
    }

    /// Count an operation that is chosen by the type `ty`.
    fn choose_by(&mut self, node: &CstNode, operation: &str, ty: &Ty) {
        self.table.undetermined.push(UndeterminedPlace {
            line: node.span.start.line,
            column: node.span.start.column,
            operation: operation.to_owned(),
            ty: ty.clone(),
            cause: String::new(),
        });
        self.causes.push(Cause {
            place: place_of(node),
            text: String::new(),
        });
    }

    /// Give the numbers without a type their defaults, and return the table of the file and
    /// the types that other files use.
    fn finish(mut self) -> (TypeTable, FileTypes) {
        for (t, default) in std::mem::take(&mut self.restricted) {
            if self.is_unsolved(&t) {
                let _ = unify(&mut self.s, &t, &Ty::con(default));
            }
        }
        let s = &self.s;
        for v in self.file.values.values_mut() {
            v.ty = without_metas(&s.apply(&v.ty));
        }
        for d in self.file.types.values_mut() {
            for m in d.members.values_mut() {
                m.ty = without_metas(&s.apply(&m.ty));
            }
        }
        let mut table = self.table.solved(s);
        // The places of the operations are in `causes` in the same order as in the table.
        let mut places = self.causes.iter().filter(|c| c.text.is_empty());
        for u in &mut table.undetermined {
            let (start, end) = places.next().map_or((0, 0), |c| c.place);
            u.cause = self
                .causes
                .iter()
                .find(|c| !c.text.is_empty() && start <= c.place.0 && c.place.1 <= end)
                .map(|c| c.text.clone())
                .unwrap_or_else(|| {
                    if u.ty.has_undetermined() {
                        "a value whose type is not known".to_owned()
                    } else {
                        "a type variable".to_owned()
                    }
                });
        }
        table.undetermined.retain(|u| !is_determined(&u.ty));
        (table, self.file)
    }
}

/// `ty` with its metavariables undetermined: they mean nothing in another file.
fn without_metas(ty: &Ty) -> Ty {
    match ty {
        Ty::Meta(_) => Ty::Undetermined,
        Ty::App(f, a) => Ty::app(without_metas(f), without_metas(a)),
        Ty::Pi { dom, cod, .. } => Ty::arrow(without_metas(dom), without_metas(cod)),
        t => t.clone(),
    }
}

fn signatures() -> &'static FileTypes {
    static CACHE: OnceLock<FileTypes> = OnceLock::new();
    CACHE.get_or_init(|| {
        let tree = library_trees().read_or_parse(SIGNATURES_NAME, SIGNATURES, &mut parse);
        let Ok(cst) = tree else {
            return FileTypes::default();
        };
        let empty = FileTypes::default();
        infer_file(
            Path::new(FSCORE_PATH),
            &cst,
            usize::MAX,
            &NameEnv::default(),
            Known {
                inputs: &empty,
                library: &[],
            },
        )
        .1
    })
}

/// The types of a module of the library, from its source and [`SIGNATURES`].
fn chunk_types(name: &str) -> Option<&'static FileTypes> {
    static CACHE: OnceLock<BTreeMap<&'static str, OnceLock<FileTypes>>> = OnceLock::new();
    let cell = CACHE
        .get_or_init(|| CORE_CHUNKS.iter().map(|n| (*n, OnceLock::new())).collect())
        .get(name)?;
    Some(cell.get_or_init(|| {
        let Ok(Some((cst, _))) = fsharp_core_chunk(name) else {
            return FileTypes::default();
        };
        let needs: &[&str] = match name {
            "__Errors" => &[],
            "Operators" => &["__Errors"],
            "__CoreList" | "Option" | "ValueOption" | "Result" | "Printf" => {
                &["__Errors", "Operators"]
            }
            "__Sequence" => &["__Errors", "Operators", "__CoreList"],
            "Builders" => &["__Errors", "Operators", "__CoreList", "__Sequence", "Async"],
            _ => &["__Errors", "Operators", "__CoreList", "__Sequence"],
        };
        let library: Vec<&'static FileTypes> = std::iter::once(signatures())
            .chain(needs.iter().filter_map(|n| chunk_types(n)))
            .collect();
        let chunks = needs.iter().copied().chain([name]);
        let Ok(env) = with_fsharp_core_env_for_chunks(&NameEnv::default(), chunks) else {
            return FileTypes::default();
        };
        let known = Known {
            inputs: &FileTypes::default(),
            library: &library,
        };
        infer_file(Path::new(FSCORE_PATH), cst, usize::MAX, &env, known).1
    }))
}

fn infer_file(
    path: &Path,
    cst: &CstNode,
    input_index: usize,
    env: &NameEnv,
    known: Known,
) -> (TypeTable, FileTypes) {
    let scopes = file_scopes(path, cst);
    let module = scopes
        .first()
        .map_or_else(ModulePath::default, |s| s.path.clone());
    let mut infer = Infer::new(
        LowerCtx::new(module, input_index, Rc::new(env.clone())),
        known,
    );
    infer.display.is_private = cst.find_all("NamedModule").into_iter().any(is_private);
    infer.names.declare_file(&scopes);
    for scope in &scopes {
        infer.module(scope.path.clone(), &scope.decls, scope.is_rec);
    }
    infer.finish()
}

/// The inputs in an order in which an input follows those whose modules it names. Inputs
/// that name one another keep the reverse of the order in which they were given, since the
/// entry comes first.
fn dependency_order(sources: &[SourceText], paths: &[Vec<ModulePath>]) -> Vec<usize> {
    fn visit(
        i: usize,
        sources: &[SourceText],
        paths: &[Vec<ModulePath>],
        seen: &mut [bool],
        out: &mut Vec<usize>,
    ) {
        if std::mem::replace(&mut seen[i], true) {
            return;
        }
        for (j, defined) in paths.iter().enumerate().rev() {
            let named = |p: &ModulePath| {
                p.0.last()
                    .is_some_and(|last| contains_ident(&sources[i].text, last))
            };
            if j != i && !seen[j] && defined.iter().any(named) {
                visit(j, sources, paths, seen, out);
            }
        }
        out.push(i);
    }
    let mut seen = vec![false; sources.len()];
    let mut out = Vec::with_capacity(sources.len());
    for i in (0..sources.len()).rev() {
        visit(i, sources, paths, &mut seen, &mut out);
    }
    out
}

/// Cached type context for specializing `let inline` functions within one file (ADR 0470).
pub(crate) struct InlineTypeck {
    file_types: FileTypes,
    library: Vec<&'static FileTypes>,
    env: Rc<NameEnv>,
    path: std::path::PathBuf,
    cst: CstNode,
    input_index: usize,
}

impl InlineTypeck {
    pub(crate) fn new(
        path: &Path,
        cst: &CstNode,
        input_index: usize,
        full_env: &NameEnv,
        chunks: &[&'static str],
    ) -> Self {
        Self::new_with_inputs(
            path,
            cst,
            input_index,
            full_env,
            chunks,
            &FileTypes::default(),
        )
    }

    fn new_with_inputs(
        path: &Path,
        cst: &CstNode,
        input_index: usize,
        full_env: &NameEnv,
        chunks: &[&'static str],
        prior_inputs: &FileTypes,
    ) -> Self {
        let library: Vec<&'static FileTypes> = std::iter::once(signatures())
            .chain(chunks.iter().filter_map(|c| chunk_types(c)))
            .collect();
        let known = Known {
            inputs: prior_inputs,
            library: &library,
        };
        let (_, mut file_types) = infer_file(path, cst, input_index, full_env, known);
        let mut combined = prior_inputs.clone();
        combined.extend(std::mem::take(&mut file_types));
        Self {
            file_types: combined,
            library,
            env: Rc::new(full_env.clone()),
            path: path.to_path_buf(),
            cst: cst.clone(),
            input_index,
        }
    }

    pub(crate) fn specialize(
        &self,
        binding: &CstNode,
        arg_tys: &[Ty],
        expected_ret: Option<&Ty>,
        module_path: &ModulePath,
        opens: &[ModulePath],
    ) -> Option<(TypeTable, Ty)> {
        let scopes = file_scopes(&self.path, &self.cst);
        let known = Known {
            inputs: &self.file_types,
            library: &self.library,
        };
        let mut infer = Infer::new(
            LowerCtx::new(module_path.clone(), self.input_index, self.env.clone()),
            known,
        );
        infer.names.declare_file(&scopes);
        infer.names.opens = opens.to_vec();
        infer.names.here = binding.span.end.offset;
        let head = binding.child_rule("HeadPattern");
        let mut result_ann = head
            .and_then(|h| h.find_first("PatternTyped"))
            .and_then(|p| p.child_rule("TypeWithConstraints"))
            .map(|a| infer.annotation(a));
        if let Some(er) = expected_ret {
            if let Some(ann) = &result_ann {
                infer.same(binding, ann, er);
            } else {
                result_ann = Some(er.clone());
            }
        }
        let params: Vec<&CstNode> = head
            .and_then(|h| h.find_first("PatternApp"))
            .map(|p| p.child_rules("AtomicPattern"))
            .unwrap_or_default();
        if params.len() != arg_tys.len() {
            return None;
        }
        for (p, ty) in params.iter().zip(arg_tys) {
            infer.pattern(p, ty);
        }
        let body = binding.child_rule("Block")?;
        let ret = infer.body(Some(body), result_ann);
        let ret = infer.s.apply(&ret);
        let (table, _) = infer.finish();
        if !table.errors.is_empty() {
            return None;
        }
        Some((table, ret))
    }
}

/// Build an [`InlineTypeck`] for `target_idx` with inferred types from all dependencies.
pub(crate) fn inline_typeck_for(
    sources: &[SourceText],
    env: &NameEnv,
    target_idx: usize,
    cst: &CstNode,
    full_env: &NameEnv,
    chunks: &[&'static str],
) -> InlineTypeck {
    let is_signature = |s: &SourceText| s.path.extension().is_some_and(|e| e == "fsi");
    let mut prior = FileTypes::default();
    if sources.len() > 1 {
        let paths: Vec<Vec<ModulePath>> = sources
            .iter()
            .map(|s| {
                let mut paths = module_paths(&s.text);
                paths.push(module_path_from_path(&s.path));
                paths
            })
            .collect();
        for i in dependency_order(sources, &paths) {
            if i == target_idx {
                break;
            }
            let src = &sources[i];
            if is_signature(src) {
                continue;
            }
            let Ok(dep_cst) = parse(&src.text) else {
                continue;
            };
            let dep_chunks = needed_fsharp_core_chunks_for_cst(&dep_cst);
            let dep_library: Vec<&'static FileTypes> = std::iter::once(signatures())
                .chain(dep_chunks.iter().filter_map(|c| chunk_types(c)))
                .collect();
            let Ok(dep_env) = with_fsharp_core_env_for_chunks(env, dep_chunks) else {
                continue;
            };
            let known = Known {
                inputs: &prior,
                library: &dep_library,
            };
            let (_, types) = infer_file(&src.path, &dep_cst, i, &dep_env, known);
            prior.extend(types);
        }
    }
    InlineTypeck::new_with_inputs(
        &sources[target_idx].path,
        cst,
        target_idx,
        full_env,
        chunks,
        &prior,
    )
}

/// Infer the types of all inputs (ADR 0303).
pub(crate) fn infer(sources: &[SourceText], csts: &[CstNode], env: &NameEnv) -> Inference {
    infer_program(sources, csts, env).0
}

/// The types of the values of the inputs by symbol. The type variables stay.
pub(crate) fn value_types(
    sources: &[SourceText],
    csts: &[CstNode],
    env: &NameEnv,
) -> BTreeMap<String, Ty> {
    let values = infer_program(sources, csts, env).1;
    values.into_iter().map(|(sym, s)| (sym, s.ty)).collect()
}

fn infer_program(
    sources: &[SourceText],
    csts: &[CstNode],
    env: &NameEnv,
) -> (Inference, BTreeMap<String, Scheme>) {
    let is_signature = |s: &SourceText| s.path.extension().is_some_and(|e| e == "fsi");
    let mut tables = vec![TypeTable::default(); sources.len()];
    let mut inputs = FileTypes::default();
    let mut needs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut library_data = BTreeMap::new();
    let paths: Vec<Vec<ModulePath>> = match sources {
        [_] => vec![Vec::new()],
        _ => sources
            .iter()
            .map(|s| {
                let mut paths = module_paths(&s.text);
                paths.push(module_path_from_path(&s.path));
                paths
            })
            .collect(),
    };
    for i in dependency_order(sources, &paths) {
        let src = &sources[i];
        if is_signature(src) {
            continue;
        }
        let parsed;
        let cst = match csts.get(i) {
            Some(cst) => cst,
            None => match parse(&src.text) {
                Ok(cst) => {
                    parsed = cst;
                    &parsed
                }
                Err(_) => continue,
            },
        };
        let chunks = needed_fsharp_core_chunks_for_cst(cst);
        let library: Vec<&'static FileTypes> = std::iter::once(signatures())
            .chain(chunks.iter().filter_map(|c| chunk_types(c)))
            .collect();
        let Ok(full_env) = with_fsharp_core_env_for_chunks(env, chunks) else {
            continue;
        };
        for f in &library {
            // `ToString` of the types of the library is not that of the types of a program.
            library_data.extend(f.data.iter().map(|(k, v)| {
                let mut data = v.clone();
                data.display.has_own_text = true;
                (k.clone(), data)
            }));
        }
        let known = Known {
            inputs: &inputs,
            library: &library,
        };
        let (table, types) = infer_file(&src.path, cst, i, &full_env, known);
        if std::env::var_os(UNDETERMINED_ENV).is_some() {
            report_undetermined(&src.path, &table);
        }
        tables[i] = table;
        for sym in &types.inline_fns {
            needs.insert(sym.clone(), vec![i.to_string()]);
        }
        inputs.extend(types);
    }
    let mut data = library_data;
    data.extend(inputs.data);
    let mut runtime_types = inputs.runtime_types;
    for (short, full) in [
        (STRING_COMPARISON, "System.StringComparison"),
        (STRING_SPLIT_OPTIONS, "System.StringSplitOptions"),
        (REGEX_OPTIONS, "System.Text.RegularExpressions.RegexOptions"),
        (NUMBER_STYLES, "System.Globalization.NumberStyles"),
    ] {
        if sources.iter().any(|s| contains_ident(&s.text, short)) && !data.contains_key(short) {
            data.insert(
                short.to_owned(),
                DataType {
                    params: Vec::new(),
                    cases: Vec::new(),
                    display: Display::default(),
                },
            );
            runtime_types
                .entry(short.to_owned())
                .or_insert_with(|| RuntimeType {
                    name: full.to_owned(),
                    kind: RuntimeKind::Enum { is_int: true },
                });
        }
    }
    // A signature file may hide the constructors of a type.
    for (src, modules) in sources.iter().zip(&paths) {
        for module in modules.iter().filter(|_| is_signature(src)) {
            let within = format!("{}.", module.dotted());
            for (_, data) in data
                .iter_mut()
                .filter(|(path, _)| path.starts_with(&within))
            {
                data.display.is_private = true;
            }
        }
    }
    let first_input = sources.first().map(|s| s.path.display().to_string());
    let inference = Inference {
        tables,
        data,
        first_input: first_input.unwrap_or_default(),
        needs,
        classes: BTreeMap::new(),
        runtime_types,
    };
    (inference, inputs.values)
}

/// Write the places whose type is not determined to the standard error when it is set.
const UNDETERMINED_ENV: &str = "MIMOID_FSHARP_UNDETERMINED";

fn report_undetermined(path: &Path, table: &TypeTable) {
    for u in &table.undetermined {
        eprintln!(
            "{}:{}:{}: cannot determine the type for `{}`: {} (`{}`)",
            path.display(),
            u.line,
            u.column,
            u.operation,
            u.cause,
            u.ty
        );
    }
}

/// The paths after `namespace` and `module` in a source text, for the order of the inputs.
fn module_paths(text: &str) -> Vec<ModulePath> {
    text.lines()
        .filter_map(|l| {
            let code = l.split("//").next().unwrap_or(l);
            let mut words = code.split_whitespace().skip_while(|w| {
                ["private", "internal", "public", "rec"].contains(w) || w.starts_with("[<")
            });
            let keyword = words.next()?;
            if keyword != "module" && keyword != "namespace" {
                return None;
            }
            let mut rest =
                words.skip_while(|w| ["private", "internal", "public", "rec"].contains(w));
            let name = rest.next()?;
            // A module abbreviation (`module S = Syntax`) aliases another module rather than
            // defining one for other files; keep `module Inner =` blocks whose `=` ends the line.
            if keyword == "module"
                && let Some(next) = rest.next()
                && ((next == "=" && rest.next().is_some()) || name.ends_with('='))
            {
                return None;
            }
            Some(ModulePath::from_dotted(name.trim_end_matches('=')))
        })
        .collect()
}
