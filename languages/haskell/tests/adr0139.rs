use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::{
    BASE_LIBRARY, HaskellCompileOptions, HaskellSubsetPolicy, compile_program,
    compile_program_with_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn compile_hs(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program")
}

fn compile_hs_strict(src: &str) -> FrontendCoreModule {
    compile_program_with_options(
        &[SourceText::utf8("Main.hs", src)],
        &HaskellCompileOptions {
            policy: HaskellSubsetPolicy::StrictHaskell2010,
            external_symbols: Vec::new(),
            ..HaskellCompileOptions::default()
        },
    )
    .expect("compile_program_with_options(StrictHaskell2010)")
    .core
}

#[test]
fn adr0139_i1_compile_all_added_symbols() {
    let src = r#"
module Main where

import qualified Data.Text as T
import qualified Data.Map.Strict as M
import qualified Data.Set as S
import Data.Char (isAsciiUpper)
import Data.List (inits, mapAccumL)
import qualified Data.ByteString as BS

checkText :: T.Text -> Bool
checkText t =
  let _ = T.all (const True) t
      _ = T.any (const False) t
      _ = T.breakOn (T.pack "a") t
      _ = T.breakOnEnd (T.pack "a") t
      _ = T.cons 'a' t
      _ = T.count (T.pack "a") t
      _ = T.drop 1 t
      _ = T.dropEnd 1 t
      _ = T.dropWhile (const False) t
      _ = T.dropWhileEnd (const False) t
      _ = T.filter (const True) t
      _ = T.foldr (:) "" t
      _ = T.head t
      _ = T.lines t
      _ = T.span (const True) t
      _ = T.split (== ',') t
      _ = T.splitAt 1 t
      _ = T.stripEnd t
      _ = T.stripPrefix (T.pack "a") t
      _ = T.stripStart t
      _ = T.stripSuffix (T.pack "a") t
      _ = T.take 1 t
      _ = T.takeWhile (const True) t
      _ = T.takeWhileEnd (const True) t
      _ = T.unwords (T.words t)
  in True

checkMap :: M.Map Int Int -> Bool
checkMap m =
  let _ = M.elems m
      _ = M.filter (> 0) m
      _ = M.fromList [(1, 2)] :: M.Map Int Int
      _ = M.fromListWith (+) [(1, 2)] :: M.Map Int Int
      _ = M.fromSet id (S.singleton 1) :: M.Map Int Int
      _ = M.keys m
      _ = M.keysSet m
      _ = M.map (+ 1) m
      _ = M.mapWithKey (+) m
      _ = M.member 1 m
      _ = M.null m
      _ = M.toAscList m
      _ = M.toList m
  in True

checkOthers :: BS.ByteString -> Bool
checkOthers bs =
  let _ = S.disjoint (S.empty :: S.Set Int) S.empty
      _ = isAsciiUpper 'A'
      _ = inits [1 :: Int, 2]
      _ = mapAccumL (\s x -> (s + x, x)) (0 :: Int) [1, 2]
      _ = BS.breakSubstring BS.empty bs
      _ = BS.isPrefixOf BS.empty bs
      _ = BS.null bs
      _ = BS.splitAt 1 bs
  in True

main :: IO ()
main = print (checkText (T.pack "a") && checkMap M.empty && checkOthers BS.empty)
"#;
    let core = compile_hs_strict(src);
    assert!(!core.funcs.is_empty());
}

#[test]
fn adr0139_i2_text_utf8_boundaries_and_operations() {
    let src = r#"
module Main where

import qualified Data.Text as T
import Data.Char (isSpace)

main :: IO ()
main = do
  print (T.unpack (T.take 1 (T.pack "あいう")) == "あ")
  print (T.unpack (T.dropEnd 1 (T.pack "あいう")) == "あい")
  let (sp1, sp2) = T.splitAt 2 (T.pack "a😀b")
  print (T.unpack sp1 == "a😀" && T.unpack sp2 == "b")
  print (T.unpack (T.drop 1 (T.pack "a😀b")) == "😀b")

  print (T.null (T.take (-1) (T.pack "ab")))
  print (T.null (T.drop 99 (T.pack "ab")))
  let (sp3, sp4) = T.splitAt 99 (T.pack "ab")
  print (T.unpack sp3 == "ab" && T.null sp4)
  let (sp5, sp6) = T.splitAt (-1) (T.pack "ab")
  print (T.null sp5 && T.unpack sp6 == "ab")
  print (T.unpack (T.dropEnd (-1) (T.pack "ab")) == "ab")
  print (T.null (T.dropEnd 99 (T.pack "ab")))

  print (T.unpack (T.takeWhile (/= '😀') (T.pack "a😀b")) == "a")
  print (T.unpack (T.dropWhile (/= '😀') (T.pack "a😀b")) == "😀b")
  print (T.unpack (T.takeWhileEnd (/= '😀') (T.pack "a😀い")) == "い")
  print (T.unpack (T.dropWhileEnd (/= '😀') (T.pack "a😀い")) == "a😀")
  let (sn1, sn2) = T.span (/= '😀') (T.pack "a😀b")
  print (T.unpack sn1 == "a" && T.unpack sn2 == "😀b")

  print (T.unpack (T.filter (/= 'い') (T.pack "あいう😀")) == "あう😀")
  print (T.unpack (T.cons 'a' (T.pack "bc")) == "abc")
  print (T.unpack (T.cons '😀' (T.pack "あ")) == "😀あ")
  print (T.foldr (:) "" (T.pack "あa") == "あa")
  print (T.head (T.pack "あいう") == 'あ')

  print (T.all (== 'あ') (T.pack "ああ") && not (T.all (== 'あ') (T.pack "あa")) && T.all (const False) T.empty)
  print (T.any (== '😀') (T.pack "a😀b") && not (T.any (== 'z') (T.pack "a😀b")) && not (T.any (const True) T.empty))

  print (Prelude.null (T.lines T.empty))
  print (map T.unpack (T.lines (T.pack "a\nb\n")) == ["a", "b"])
  print (map T.unpack (T.lines (T.pack "\n")) == [""])
  print (map T.unpack (T.words (T.pack "  a\tb\n ")) == ["a", "b"])
  print (T.null (T.unwords []))
  print (T.unpack (T.unwords [T.pack "あ", T.pack "😀"]) == "あ 😀")

  print (T.unpack (T.stripStart (T.pack " \tあ ")) == "あ ")
  print (T.unpack (T.stripEnd (T.pack " \tあ ")) == " \tあ")
  print (T.stripPrefix (T.pack "ab") (T.pack "abc") == Just (T.pack "c"))
  print (T.stripPrefix (T.pack "ac") (T.pack "abc") == Nothing)
  print (T.stripPrefix (T.pack "あ") (T.pack "あい") == Just (T.pack "い"))
  print (T.stripSuffix (T.pack "bc") (T.pack "abc") == Just (T.pack "a"))
  print (T.stripSuffix (T.pack "ac") (T.pack "abc") == Nothing)
  print (T.stripSuffix (T.pack "い") (T.pack "あい") == Just (T.pack "あ"))

  let (bo1, bo2) = T.breakOn (T.pack "::") (T.pack "a::b::c")
  print (T.unpack bo1 == "a" && T.unpack bo2 == "::b::c")
  let (bo3, bo4) = T.breakOn (T.pack "z") (T.pack "abc")
  print (T.unpack bo3 == "abc" && T.null bo4)
  let (be1, be2) = T.breakOnEnd (T.pack "::") (T.pack "a::b::c")
  print (T.unpack be1 == "a::b::" && T.unpack be2 == "c")
  let (be3, be4) = T.breakOnEnd (T.pack "z") (T.pack "abc")
  print (T.null be3 && T.unpack be4 == "abc")

  print (T.count (T.pack "aa") (T.pack "aaaa") == 2)
  print (T.count (T.pack "aa") (T.pack "aaa") == 1)
  print (T.count (T.pack "😀") (T.pack "a😀b😀") == 2)
  print (T.count (T.pack "z") T.empty == 0)

  print (map T.unpack (T.split (== ',') (T.pack "a,,b,")) == ["a", "", "b", ""])
  print (map T.unpack (T.split (== ',') T.empty) == [""])
  print (map T.unpack (T.split (== 'い') (T.pack "あいう")) == ["あ", "う"])
  print (T.unpack (T.dropWhileEnd isSpace (T.pack "あ \t")) == "あ")
"#;
    let expected = "True\n".repeat(48);
    assert_e2e_wasm_and_native(&compile_hs(src), &expected);

    for trap_expr in [
        "print (T.head T.empty)",
        "print (fst (T.breakOn T.empty (T.pack \"abc\")))",
        "print (fst (T.breakOnEnd T.empty (T.pack \"abc\")))",
        "print (T.count T.empty (T.pack \"abc\"))",
    ] {
        let trap_src = format!(
            "module Main where\nimport qualified Data.Text as T\nmain :: IO ()\nmain = {trap_expr}\n"
        );
        assert_e2e_wasm_and_native_traps(&compile_hs(&trap_src), "");
    }
}

#[test]
fn adr0139_i3_map_strict_reexports_and_new_functions() {
    let src = r#"
module Main where

import qualified Data.Map.Strict as M
import qualified Data.Map.Internal as MI
import qualified Data.Set as S

strictAsc :: Ord k => [k] -> Bool
strictAsc [] = True
strictAsc [_] = True
strictAsc (x:y:zs) = x < y && strictAsc (y:zs)

balanced :: Ord k => MI.Map k a -> Bool
balanced m = sizeOk m && weightOk m && strictAsc (MI.keys m)
  where
    sizeOk MI.Tip = True
    sizeOk (MI.Bin n _ _ l r) = n == MI.size l + MI.size r + 1 && sizeOk l && sizeOk r
    weightOk MI.Tip = True
    weightOk (MI.Bin _ _ _ l r) =
      let sl = MI.size l
          sr = MI.size r
      in (sl + sr <= 1 || (sr <= 3 * sl && sl <= 3 * sr)) && weightOk l && weightOk r

main :: IO ()
main = do
  let m0 = M.empty :: M.Map String Int
  print (M.null m0)
  print (S.null (M.keysSet m0))

  let m1 = M.fromList [("b", 2), ("a", 1), ("c", 3)]
  print (not (M.null m1))
  print (M.member "b" m1 && not (M.member "z" m1))
  print (M.keys m1 == ["a", "b", "c"])
  print (M.elems m1 == [1, 2, 3])
  print (M.toAscList m1 == [("a", 1), ("b", 2), ("c", 3)])
  print (M.toList m1 == M.toAscList m1)

  let m2 = M.map (* 10) m1
  print (M.toAscList m2 == [("a", 10), ("b", 20), ("c", 30)])
  print (balanced m2)

  let mComb = M.fromListWith (\new old -> new - old) [("a", 1), ("a", 10)]
  print (M.lookup "a" mComb == Just 9)
  print (balanced mComb)

  let mSet = M.fromSet (\k -> k * 2) (S.fromList [1 :: Int, 2])
  print (M.toAscList mSet == [(1, 2), (2, 4)])
  print (M.keysSet mSet == S.fromList [1, 2])
  print (balanced mSet)

  let mFilt = M.filter (> 1) (M.fromList [("a", 1 :: Int), ("b", 2)])
  print (MI.size mFilt == 1 && M.toAscList mFilt == [("b", 2)])
  print (balanced mFilt)

  let mBig = M.fromList [(i, i) | i <- [1 :: Int .. 30]]
  let mBigF = M.filter (\v -> v <= 3 || v == 29) mBig
  print (MI.size mBigF == 4 && balanced mBigF)

  let mK = M.mapWithKey (\k v -> k + v) (M.fromList [(1 :: Int, 10 :: Int)])
  print (M.toAscList mK == [(1, 11)])
  print (balanced mK)
"#;
    let expected = "True\n".repeat(20);
    assert_e2e_wasm_and_native(&compile_hs(src), &expected);

    for (label, expr) in [
        (
            "map",
            "M.map (\\_ -> error \"boom\") (M.fromList [(1 :: Int, 1 :: Int)])",
        ),
        (
            "mapWithKey",
            "M.mapWithKey (\\_ _ -> error \"boom\") (M.fromList [(1 :: Int, 1 :: Int)])",
        ),
        (
            "fromListWith",
            "M.fromListWith (\\_ _ -> error \"boom\") [(1 :: Int, 1 :: Int), (1, 2)]",
        ),
        (
            "fromSet",
            "M.fromSet (\\_ -> error \"boom\") (S.fromList [1 :: Int])",
        ),
    ] {
        let trap_src = format!(
            "module Main where\nimport qualified Data.Map.Strict as M\nimport qualified Data.Map.Internal as MI\nimport qualified Data.Set as S\nmain :: IO ()\nmain = let m = {expr} :: M.Map Int Int in print (MI.size m)\n"
        );
        let _ = label;
        assert_e2e_wasm_and_native_traps(&compile_hs(&trap_src), "");
    }
}

#[test]
fn adr0139_i4_set_char_list_and_bytestring_pure() {
    let src = r#"
module Main where

import qualified Data.Set as S
import Data.Char (isAsciiUpper)
import Data.List (inits, mapAccumL)
import qualified Data.ByteString as BS

main :: IO ()
main = do
  print (S.disjoint (S.empty :: S.Set Int) S.empty)
  print (S.disjoint (S.fromList [1 :: Int]) (S.fromList [2]))
  print (not (S.disjoint (S.fromList [1 :: Int, 2]) (S.fromList [2, 3])))
  print (S.disjoint (S.fromList [1 :: Int, 2, 3, 4]) (S.fromList [5]))
  print (not (S.disjoint (S.fromList [1 :: Int, 2, 3, 4]) (S.fromList [3])))

  print (isAsciiUpper 'A')
  print (isAsciiUpper 'Z')
  print (not (isAsciiUpper 'a'))
  print (not (isAsciiUpper 'Ä'))
  print (not (isAsciiUpper '@'))
  print (not (isAsciiUpper '['))

  print (inits ([] :: [Int]) == [[]])
  print (inits [1 :: Int, 2] == [[], [1], [1, 2]])
  print (mapAccumL (\s x -> (s + x, s + x)) (0 :: Int) [1, 2, 3] == (6, [1, 3, 6]))
  print (mapAccumL (\s x -> (s + x, x)) (10 :: Int) ([] :: [Int]) == (10, []))

  let (b1, b2) = BS.breakSubstring (BS.pack []) (BS.pack [97, 98, 99])
  print (BS.unpack b1 == [] && BS.unpack b2 == [97, 98, 99])
  let (b3, b4) = BS.breakSubstring (BS.pack [122]) (BS.pack [97, 98, 99])
  print (BS.unpack b3 == [97, 98, 99] && BS.unpack b4 == [])
  let (b5, b6) = BS.breakSubstring (BS.pack [98, 99]) (BS.pack [97, 98, 99, 100])
  print (BS.unpack b5 == [97] && BS.unpack b6 == [98, 99, 100])
  let (b7, b8) = BS.breakSubstring (BS.pack [97, 98, 99, 100]) (BS.pack [97, 98, 99])
  print (BS.unpack b7 == [97, 98, 99] && BS.unpack b8 == [])
  let (b9, b10) = BS.breakSubstring (BS.pack [99, 100]) (BS.pack [97, 98, 99, 100])
  print (BS.unpack b9 == [97, 98] && BS.unpack b10 == [99, 100])

  print (BS.null BS.empty)
  print (not (BS.null (BS.pack [1])))
  let (s1, s2) = BS.splitAt (-1) (BS.pack [97, 98])
  print (BS.null s1 && BS.unpack s2 == [97, 98])
  let (s3, s4) = BS.splitAt 5 (BS.pack [97, 98])
  print (BS.unpack s3 == [97, 98] && BS.null s4)
  let (s5, s6) = BS.splitAt 1 (BS.pack [97, 98, 99])
  print (BS.unpack s5 == [97] && BS.unpack s6 == [98, 99])

  print (BS.isPrefixOf (BS.pack [97, 98]) (BS.pack [97, 98, 99]))
  print (not (BS.isPrefixOf (BS.pack [97, 99]) (BS.pack [97, 98, 99])))
  print (BS.isPrefixOf BS.empty (BS.pack [97, 98, 99]))
  print (not (BS.isPrefixOf (BS.pack [97, 98, 99, 100]) (BS.pack [97, 98, 99])))
"#;
    let expected = "True\n".repeat(29);
    assert_e2e_wasm_and_native(&compile_hs(src), &expected);
}

fn parse_module_exports(src: &str) -> BTreeSet<String> {
    let mut exports = BTreeSet::new();
    let Some(mod_pos) = src.find("module ") else {
        return exports;
    };
    let after_mod = &src[mod_pos..];
    let Some(open) = after_mod.find('(') else {
        return exports;
    };
    let after_open = &after_mod[open + 1..];
    let mut depth = 1usize;
    let mut close_idx = after_open.len();
    for (i, ch) in after_open.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close_idx = i;
                    break;
                }
            }
            _ => {}
        }
    }
    let body = &after_open[..close_idx];
    for item in body.split(',') {
        let mut clean = item.trim();
        if let Some(comment) = clean.find("--") {
            clean = clean[..comment].trim();
        }
        if let Some(paren) = clean.find('(') {
            clean = clean[..paren].trim();
        }
        // `S.null` exports `null`.
        if !clean.contains(' ')
            && let Some((_, name)) = clean.rsplit_once('.')
        {
            clean = name;
        }
        if !clean.is_empty() {
            exports.insert(clean.to_string());
        }
    }
    exports
}

fn collect_hs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_hs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("hs") {
            out.push(path);
        }
    }
}

fn parse_target_import(
    line: &str,
    targets: &BTreeSet<&str>,
) -> Option<(String, Option<String>, Vec<String>)> {
    let rest = line.strip_prefix("import ")?.trim_start();
    let rest = rest.strip_prefix("qualified ").unwrap_or(rest).trim_start();
    let mod_name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
        .collect();
    if !targets.contains(mod_name.as_str()) {
        return None;
    }
    let tail = rest[mod_name.len()..].trim();
    let (alias, list_part) = if let Some(after_as) = tail.strip_prefix("as ") {
        let a: String = after_as
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
            .collect();
        let alen = a.len();
        (Some(a), after_as[alen..].trim())
    } else {
        (None, tail)
    };
    let mut syms = Vec::new();
    if !list_part.starts_with("hiding")
        && let Some(open) = list_part.find('(')
        && let Some(close) = list_part[open + 1..].find(')')
    {
        for raw in list_part[open + 1..open + 1 + close].split(',') {
            let s = raw.split('(').next().unwrap_or("").trim();
            if !s.is_empty() && s.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') {
                syms.push(s.to_string());
            }
        }
    }
    Some((mod_name, alias, syms))
}

fn strip_line_comment_and_strings(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut in_str = false;
    while let Some(c) = chars.next() {
        if in_str {
            if c == '\\' {
                let _ = chars.next();
            } else if c == '"' {
                in_str = false;
            }
            out.push(' ');
            continue;
        }
        if c == '-' && chars.peek() == Some(&'-') {
            break;
        }
        if c == '"' {
            in_str = true;
            out.push(' ');
            continue;
        }
        out.push(c);
    }
    out
}

#[test]
fn adr0139_a2_peg_hs_pure_symbol_gaps_zero() {
    let base_map: BTreeMap<&str, BTreeSet<String>> = BASE_LIBRARY
        .iter()
        .map(|(name, src)| (*name, parse_module_exports(src)))
        .collect();

    let required: &[(&str, &[&str])] = &[
        (
            "Data.Text",
            &[
                "all",
                "any",
                "breakOn",
                "breakOnEnd",
                "cons",
                "count",
                "drop",
                "dropEnd",
                "dropWhile",
                "dropWhileEnd",
                "filter",
                "foldr",
                "head",
                "lines",
                "span",
                "split",
                "splitAt",
                "stripEnd",
                "stripPrefix",
                "stripStart",
                "stripSuffix",
                "take",
                "takeWhile",
                "takeWhileEnd",
                "unwords",
                "words",
            ],
        ),
        (
            "Data.Map.Strict",
            &[
                "elems",
                "filter",
                "fromList",
                "fromListWith",
                "fromSet",
                "keys",
                "keysSet",
                "map",
                "mapWithKey",
                "member",
                "null",
                "toAscList",
                "toList",
            ],
        ),
        ("Data.Set", &["disjoint"]),
        ("Data.Char", &["isAsciiUpper"]),
        ("Data.List", &["inits", "mapAccumL"]),
        (
            "Data.ByteString",
            &["breakSubstring", "isPrefixOf", "null", "splitAt"],
        ),
    ];

    let mut missing = Vec::new();
    for (module, syms) in required {
        let exports = base_map
            .get(module)
            .unwrap_or_else(|| panic!("module {module} missing from BASE_LIBRARY"));
        for sym in *syms {
            if !exports.contains(*sym) {
                missing.push(format!("{module}.{sym}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "missing required ADR 0139 exports: {missing:?}"
    );

    let peg_hs_root = Path::new("/Users/tett23/repositories/src/github.com/tett23/peg-hs/packages");
    if !peg_hs_root.is_dir() {
        return;
    }

    let targets: BTreeSet<&str> = required.iter().map(|(m, _)| *m).collect();
    let io_excluded: BTreeSet<(&str, &str)> = [
        ("Data.ByteString", "readFile"),
        ("Data.ByteString", "hGetSome"),
        ("Data.ByteString", "hPut"),
    ]
    .into_iter()
    .collect();

    let mut gaps = BTreeSet::new();
    let self_hosted_syntax_exports =
        fs::read_to_string(peg_hs_root.join("peg-grammar/src/Peg/Grammar/SelfHostedSyntax.hs"))
            .map(|s| parse_module_exports(&s))
            .unwrap_or_default();
    for pkg in ["peg-grammar", "peg-codegen", "peg-lsp"] {
        let mut files = Vec::new();
        collect_hs_files(&peg_hs_root.join(pkg).join("src"), &mut files);
        for file in files {
            let text = fs::read_to_string(&file).expect("read peg-hs source");
            let mut aliases: BTreeMap<String, String> = BTreeMap::new();
            let mut syntax_aliases: BTreeSet<String> = BTreeSet::new();
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("import ") {
                    let rest = rest.trim_start();
                    let rest = rest.strip_prefix("qualified ").unwrap_or(rest).trim_start();
                    let mod_name: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
                        .collect();
                    if mod_name == "Peg.Grammar.SelfHostedSyntax" {
                        let tail = rest[mod_name.len()..].trim();
                        if let Some(after_as) = tail.strip_prefix("as ") {
                            let a: String = after_as
                                .chars()
                                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                                .collect();
                            syntax_aliases.insert(a);
                        }
                    }
                }
                if let Some((mod_name, alias, syms)) = parse_target_import(line, &targets) {
                    if let Some(a) = alias {
                        aliases.insert(a, mod_name.clone());
                    }
                    aliases.insert(mod_name.clone(), mod_name.clone());
                    for sym in syms {
                        if io_excluded.contains(&(mod_name.as_str(), sym.as_str())) {
                            continue;
                        }
                        if !base_map[mod_name.as_str()].contains(&sym) {
                            gaps.insert(format!("{mod_name}.{sym}"));
                        }
                    }
                }
            }
            for line in text.lines() {
                let code = strip_line_comment_and_strings(line);
                let bytes = code.as_bytes();
                let mut i = 0;
                while i < bytes.len() {
                    if bytes[i].is_ascii_uppercase()
                        && (i == 0
                            || !(bytes[i - 1].is_ascii_alphanumeric()
                                || bytes[i - 1] == b'_'
                                || bytes[i - 1] == b'.'))
                    {
                        let start = i;
                        while i < bytes.len()
                            && (bytes[i].is_ascii_alphanumeric()
                                || bytes[i] == b'_'
                                || bytes[i] == b'.'
                                || bytes[i] == b'\'')
                        {
                            i += 1;
                        }
                        let token = &code[start..i];
                        if let Some((qual, sym)) = token.rsplit_once('.')
                            && let Some(mod_name) = aliases.get(qual)
                            && sym.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                            && !io_excluded.contains(&(mod_name.as_str(), sym))
                            && !(syntax_aliases.contains(qual)
                                && self_hosted_syntax_exports.contains(sym))
                            && !base_map[mod_name.as_str()].contains(sym)
                        {
                            gaps.insert(format!("{mod_name}.{sym}"));
                        }
                    } else {
                        i += 1;
                    }
                }
            }
        }
    }

    assert!(
        gaps.is_empty(),
        "peg-hs pure symbol gaps remaining in 6 target modules: {gaps:?}"
    );
}
