# ADR 0142: Prelude.scanl 系関数と OverloadedStrings 文字列リテラルパターンの対応

Status: accepted-pending

## 文脈

先行する [ADR 0139](0139-peg-hs-pure-stdlib-symbols.md) および [ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)（`9c65bcd`）により、`tett23/peg-hs`（`671b3a6`）の `peg-runtime` および `peg-lsp` 純粋部（`Peg.Lsp.Json`、`Peg.Lsp.JsonParser`）はネイティブと `wasm32-wasip1` の双方で同じ結果を返すようになった。
しかし、`peg-grammar` を `tett23/emet` の `CombinedHaskellProgram` 試作（`tett23/emet` の `.worktrees/impl-adr-0118`）からコンパイルすると、二つのブロッカーが残る。

第一のブロッカーは、`languages/haskell/lib/Prelude.hs` に `scanl` 系関数が未定義であることである。
第二のブロッカーは、`OverloadedStrings` 有効時であっても、文字列リテラルパターンが常に `[Char]`（`String`）として型付けされ、`Data.Text.Text` や `Data.ByteString.ByteString` などに対するパターンマッチが型エラーになることである。

そこで本 ADR では、`Prelude.hs` への `scanl` 系関数の追加と、`mimoid-hs` の型検査および lowering における `OverloadedStrings` 文字列リテラルパターンの対応仕様を定める。
なお、`tett23/mimoid` の PR #82 が [ADR 0141](0141-update-peg-hs-head-4ced2f0.md) を予約しているため、本 ADR は番号 `0142` を使用する。

## 調査した事項

### 1. Prelude.scanl 系関数の欠落箇所

`tett23/mimoid`（`52e0b17f371534a9ffc880d1f5999e961c36bc33`）の `languages/haskell/lib/` 配下全体を検索した結果、`scanl`、`scanl1`、`scanr`、`scanr1` はいずれも定義されていない。
`languages/haskell/lib/Prelude.hs`（全 1265 行）には、`foldr`（`:115-117`）、`foldl`（`:119-121`）、および `foldl'`（`:123-125`）が定義されているが、対応する scan 系関数は置かれていない。
また、`languages/haskell/lib/Data/List.hs`（`:1-27`）は明示的なエクスポートリストを持ち、`foldl'` や `inits` や `mapAccumL` を公開する一方で、`foldl` や `foldr` や scan 系関数は再エクスポートしていない。

一方、`tett23/peg-hs`（`671b3a6e13bb5f19a1448b9944cf271add9ded14`）のコアライブラリ内では、非修飾の `scanl` が次の 5 箇所で使われている。
`scanl1`、`scanr`、および `scanr1` は `peg-hs` `671b3a6` の `packages/` 配下には出現しない。

- `packages/peg-grammar/src/Peg/Grammar.hs:386`（`codeVariables`）
- `packages/peg-grammar/src/Peg/Grammar/Check.hs:204`（`alternative`）
- `packages/peg-grammar/src/Peg/Grammar/Import.hs:159`
- `packages/peg-grammar/src/Peg/Grammar/Incremental.hs:159`（`starts`）
- `packages/peg-grammar/src/Peg/Grammar/Interpret.hs:429`（`withVisible`）

### 2. OverloadedStrings 文字列リテラルパターンの未対応箇所

`languages/haskell/src/infer.rs` の式側 `lit`（`:1554-1568`）は、`self.overloaded_strings` が真のとき（`Addr#` リテラル `"..."#` を除く）に新しい型変数 `v` を作って `IsString v` 制約を要求し、`self.lit_raw.push((key(lit), id, false))` を記録する。
これに対し、パターン側 `lit_pat`（`languages/haskell/src/infer.rs:2318-2353`）は `IntLit` と `FloatLit` について `Num` または `Fractional` と `Eq` の制約を `self.litpat_raw` に記録するものの、`StrLit` では `self.overloaded_strings` を参照せず、無条件に `list(tcon("Prelude.Char"))` を返す（`:2350`）。

`lit_pat` は `pat_simple`（`infer.rs:2289`）と `lam_pat`（`infer.rs:2371`）から呼ばれる。
リスト内包表記の生成器（`infer.rs:1665`）およびパターンガード（`infer.rs:1685`）も `pat_expr` を経由して `pat_simple` に入るため、すべて `lit_pat` の修正対象になる。

lowering 側でも、`languages/haskell/src/lower.rs` の `lit_pat`（`:3348-3370`）は `StrLit` を無条件に `str_pat(&str_lit_text(s)?)`（`:3367`）へ変換する。
`str_pat`（`lower.rs:1311-1317`）は文字列を `Ctor::Cons` と `Pat::Char` と `Ctor::Nil` の入れ子パターンとして展開する。
一方、式側の `StrLit` lowering（`lower.rs:2549-2567`）は `self.info.lits.get(&key(lit))` を参照し、`is_text_isstring_dict`（`lower.rs:2496-2504`）が真なら `static_text_lit`（`lower.rs:2506-2520`）へ、それ以外なら `IsString.fromString` 呼び出し（`lower.rs:2563`）へ変換する。
また、リスト内包表記の lowering（`lower.rs:2668-2690`）は生成器を `self.pat(&pat, &x, &nil(), ...)`（`:2683`）で処理する。

さらに、`languages/haskell/lib/` には `Data.String`（`Data/String.hs:8`）の `instance IsString [Char]`、`Data.Text`（`Data/Text.hs:390,405`）の `Eq Text` と `IsString Text`、および `Data.ByteString`（`Data/ByteString.hs:151,173`）の `Eq ByteString` と `IsString ByteString` が既に定義されている。
`tett23/peg-hs`（`671b3a6`）の `packages/peg-grammar/src/Peg/Grammar/Assemble.hs`（`:2` に `{-# LANGUAGE OverloadedStrings #-}` を宣言）では、`Text` に対する文字列リテラルパターンが次の位置で失敗要因になっている。

- `:74`（`splitDirectiveName` の `("nomemo", rest)`）
- `:201`（`highlightArg` の `[name, "embed", language]`）
- `:244, 245, 248, 250, 251, 254, 256, 257, 260, 263, 266, 281, 299, 302, 306, 314, 316, 371, 378, 384, 389, 395, 416`（`assemble` 内のリスト内包表記生成器）

### 3. analyze_loaded のエラー出力に関する補足

`languages/haskell/src/program.rs:716-725` の `load_sources` は、サブセット検証、構文解析、予約語検査、および deriving 展開のエラーに `with_source_path(&src.path, &e)` を付与する。
一方、`program.rs:806-812` の `analyze_loaded` は、`l.is_lib` が真のときだけ `in the base library module <name>: ` を付け、`l.is_lib` が偽のユーザーモジュールでは `infer_module` のエラー文字列をモジュール名なしで返す。
この診断帰属の整理は、`tett23/emet ADR 0121` 側で `CombinedHaskellProgram` のエラー帰属修正として扱う。

## 実装すること

### 1. Prelude.hs への scanl 系関数の追加

`languages/haskell/lib/Prelude.hs` の `foldl'`（`:123-125`）の直後に、Haskell 2010 標準と同じ遅延定義で `scanl`、`scanl1`、`scanr`、および `scanr1` を追加する。
`peg-hs` が直接必要とするのは `scanl` だが、`Prelude` の基本リスト畳み込みファミリーの整合性を保つため、4 関数をまとめて定義する。

```haskell
scanl :: (b -> a -> b) -> b -> [a] -> [b]
scanl f q ls = q : (case ls of
  [] -> []
  x:xs -> scanl f (f q x) xs)

scanl1 :: (a -> a -> a) -> [a] -> [a]
scanl1 f (x:xs) = scanl f x xs
scanl1 _ [] = []

scanr :: (a -> b -> b) -> b -> [a] -> [b]
scanr _ q0 [] = [q0]
scanr f q0 (x:xs) = case scanr f q0 xs of
  qs@(q:_) -> f x q : qs
  [] -> []

scanr1 :: (a -> a -> a) -> [a] -> [a]
scanr1 _ [] = []
scanr1 _ [x] = [x]
scanr1 f (x:xs) = case scanr1 f xs of
  qs@(q:_) -> f x q : qs
  [] -> []
```

`scanl` は最初の要素 `q` を入力リスト `ls` の検査前に返すため、`take 3 (scanl (+) 0 [1..])` のような遅延消費でも停止する。
なお、`scanl` を `Data.List` に再エクスポートする必要はなく、`Data/List.hs` は変更しない。

### 2. infer.rs の OverloadedStrings 文字列リテラルパターン型推論

`languages/haskell/src/infer.rs` の `lit_pat`（`:2318-2353`）で、`StrLit` かつ `self.overloaded_strings` が真の場合に、新しい型変数 `v` を生成して `IsString v` と `Eq v` の二つの制約を要求する。
生成した `(key(lit), is_string_id, eq_id)` は、後述の `strlitpat_raw` に記録し、`finalize`（`:4343-4346` 付近）で解決した `(Dict, Dict)` を `TypeInfo::str_lit_pats` に格納する。

`self.overloaded_strings` が偽の場合は、従来どおり `list(tcon("Prelude.Char"))` を返し、`strlitpat_raw` には記録しない。
`IsString` の既定インスタンス推論や曖昧性解消は、既存の式側 `IsString` 制約（`:1558-1565`）と同じ仕組みを用いる。

### 3. lower.rs の OverloadedStrings 文字列リテラルパターン lowering

`languages/haskell/src/lower.rs` の `Pat` 列挙型（`:1256-1272`）に `Str(String, crate::infer::Key)` バリアントを追加し、`collect_pat_vars`（`:1274-1294`）では変数を追加しない枝へ含める。
`lower.rs` の `lit_pat`（`:3348-3370`）では、`self.info.str_lit_pats` に `key(lit)` が存在するときに `Pat::Str(str_lit_text(s)?, key(lit))` を返し、存在しないときは従来どおり `str_pat(&str_lit_text(s)?)` を返す。

`lower.rs` の `pat`（`:3404-3549`）では、`Pat::Str(s, lk)` に対して `self.info.str_lit_pats.get(lk)` から `(is_string_dict, eq_dict)` を取り出す。
比較対象のリテラル式 `lit_expr` は、`self.is_text_isstring_dict(&is_string_dict)` が真なら `self.static_text_lit(s)?` とし、それ以外なら `self.method("IsString", "fromString", &is_string_dict, vec![str_list(s)])?` とする。
判定式は `force(self.method("Eq", "==", &eq_dict, vec![var(v), lit_expr])?)` とし、`if_else(test, k(self)?, fail.clone())` を生成する。

`is_string_dict` が `instance IsString [Char]`（`Prelude.String`）に解決される場合も、`fromString` と `Eq.(==)` で一致判定できるため、構造展開なしにすべての `IsString` かつ `Eq` 型を統一経路で扱える。
本 ADR では `[Char]` 用の特別な `str_pat` 分岐は設けず、`Eq.(==)` の単一経路で GHC の OverloadedStrings パターン仕様（`x == fromString "lit"`）に揃える。

## 実装しないこと

- `Data.List` への `scanl`、`scanl1`、`scanr`、および `scanr1` の再エクスポート追加は行わない（`peg-hs` は非修飾の `Prelude.scanl` のみを参照し、`Data/List.hs` は `foldl`/`foldr` も再エクスポートしていないため）。
- `Addr#` 文字列リテラルパターン（`"..."#`）のサポート追加は行わない（`peg-hs` が要求しないため）。
- `analyze_loaded`（`program.rs:806-812`）の非 `is_lib` モジュールエラー形式変更は本 ADR に含めない（`tett23/emet ADR 0121` の診断帰属修正で扱う）。
- `OverloadedStrings` 無効時の `StrLit` パターンの挙動変更は行わない。

## 型とデータ構造

`languages/haskell/src/infer.rs` の `TypeInfo`（`:189-213`）と内部状態に次のフィールドを追加する。

```rust
// TypeInfo (languages/haskell/src/infer.rs)
pub struct TypeInfo {
    // 既存フィールドは省略
    /// OverloadedStrings literal patterns: `(IsString dict, Eq dict)`.
    pub str_lit_pats: HashMap<Key, (Dict, Dict)>,
}

// 型推論器の内部フィールド (infer.rs:412 付近)
strlitpat_raw: Vec<(Key, usize, usize)>,
```

`languages/haskell/src/lower.rs` の `Pat` 列挙型（`:1256-1272`）に次のバリアントを追加する。

```rust
enum Pat {
    // 既存バリアントは省略
    /// An overloaded string literal pattern: its decoded text and the key of its `Literal` node.
    Str(String, crate::infer::Key),
}
```

`languages/haskell/lib/Prelude.hs` には次の 4 シグネチャと定義を追加する。

```haskell
scanl  :: (b -> a -> b) -> b -> [a] -> [b]
scanl1 :: (a -> a -> a) -> [a] -> [a]
scanr  :: (a -> b -> b) -> b -> [a] -> [b]
scanr1 :: (a -> a -> a) -> [a] -> [a]
```

## 不変条件

- `I1`: `Prelude.scanl f q []` は `[q]` を返し、`Prelude.scanl f q (x:xs)` の要素数は `1 + length (x:xs)` に一致する。
- `I2`: `Prelude.scanl` は先頭要素 `q` を返すときに末尾のリスト要素を評価せず、無限リストに `take n` を適用して停止する。
- `I3`: `Prelude.scanl1`、`Prelude.scanr`、および `Prelude.scanr1` は空リスト、単一要素リスト、および複数要素リストに対して定義どおりの値を返す。
- `I4`: `OverloadedStrings` 無効時は、文字列リテラルパターンが `[Char]`（`String`）として型付けされ、非 `String` 型との照合は型エラーになる。
- `I5`: `OverloadedStrings` 有効時は、文字列リテラルパターンが `IsString a` および `Eq a` 制約を要求し、`Data.Text.Text`、`Data.ByteString.ByteString`、`String`、およびユーザー定義の `IsString` かつ `Eq` 型に対して関数定義、`case`、ラムダ、パターンガード、およびリスト内包表記生成器の各位置で `fromString lit == scrut` と同じ結果になる。
- `I6`: `OverloadedStrings` 有効時に `IsString` または `Eq` インスタンスを持たない型へ文字列リテラルパターンを適用すると、未解決制約の型エラーになる。
- `I7`: `OverloadedStrings` 有効時に `Data.Text.Text` に対する文字列リテラルパターンをコンパイルした結果は、ネイティブと `wasm32-wasip1` の双方で一致する。

### 境界入力表

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `scanl (+) 0 []` | `[0]` を返す | `I1` |
| `scanl (+) 0 [1, 2, 3]` | `[0, 1, 3, 6]` を返す | `I1` |
| `take 4 (scanl (+) 0 [1..])` | `[0, 1, 3, 6]` を返して停止する | `I2` |
| `scanl1 (+) []` / `scanl1 (+) [5]` / `scanl1 (+) [1, 2, 3]` | `[]` / `[5]` / `[1, 3, 6]` を返す | `I3` |
| `scanr (+) 0 []` / `scanr (+) 0 [1, 2, 3]` | `[0]` / `[6, 5, 3, 0]` を返す | `I3` |
| `scanr1 (+) []` / `scanr1 (+) [5]` / `scanr1 (+) [1, 2, 3]` | `[]` / `[5]` / `[6, 5, 3]` を返す | `I3` |
| `OverloadedStrings` 無効で `f :: Text -> Int; f "a" = 1` | `[Char]` と `Text` の型不一致でコンパイルエラーになる | `I4` |
| `OverloadedStrings` 有効で空文字列パターン `""`（`Text`、`ByteString`、`String`） | 空値にのみ一致し、1 文字値には一致しない | `I5, I7` |
| `OverloadedStrings` 有効で `case`, 関数 LHS, `\ "x" -> ...`, パターンガード, リスト内包表記生成器 `[v | ("k", v) <- xs]` | 全位置で `fromString` + `Eq.(==)` 判定と同じ結果を返す | `I5, I7` |
| `OverloadedStrings` 有効で `data Tag = Tag` に対する `f :: Tag -> Bool; f "a" = True` | `IsString` または `Eq` 不在の型エラーになる | `I6` |

## 受けいれ条件

- `A1`: `languages/haskell/tests/adr0142.rs` のすべてのテストがネイティブ実行で通過する。
- `A2`: `tett23/peg-hs`（`671b3a6`）の `Peg.Grammar.Assemble` を含む `peg-grammar` ソース群が、`scanl` 未定義エラーと `OverloadedStrings` 文字列リテラルパターン型エラーを起こさずに型検査およびコンパイルを通過する。
- `A3`: 既存の `mimoid-hs` 統合テスト（`adr0136`、`adr0139`、`adr0140`、`e2e` を含む）が回帰なく通過する。

## テスト設計

結合テストは `languages/haskell/tests/adr0142.rs` に追加し、各テスト名は `adr0142_i<番号>_...` または `adr0142_a<番号>_...` とする。

- `adr0142_i1_i2_prelude_scanl_finite_and_lazy`: `scanl` の空リスト、有限リスト、および無限リストに対する `take 4` の停止と値を検証する。
- `adr0142_i3_prelude_scanl1_scanr_scanr1_bounds`: `scanl1`、`scanr`、および `scanr1` の空リスト、単一要素、複数要素を検証する。
- `adr0142_i4_str_pat_disabled_requires_string`: `OverloadedStrings` 無効時に `Text` 引数へ文字列リテラルパターンを書くと型エラーになることを検証する。
- `adr0142_i5_i7_overloaded_strings_patterns_all_positions`: `OverloadedStrings` 有効時に `Data.Text.Text`、`Data.ByteString.ByteString`、`String`、およびユーザー定義 `newtype`（`IsString` と `Eq` インスタンスあり）で、関数 LHS、`case`、ラムダ、パターンガード、およびリスト内包表記生成器の空文字列と非空文字列照合を検証し、ネイティブと `wasm32-wasip1` の一致を確かめる。
- `adr0142_i6_overloaded_strings_pat_missing_instances`: `IsString` または `Eq` がない型に対する文字列リテラルパターンがコンパイルエラーになることを検証する。
- `adr0142_a2_assemble_like_text_list_comp_patterns`: `Peg.Grammar.Assemble`（`:74`, `:201`, `:244-266`, `:299-316`）と同形の `Text` 文字列リテラルパターン（ネストしたコンストラクタとリスト内包表記生成器）をコンパイルおよび実行して検証する。

## トレードオフ

`OverloadedStrings` 有効時に `String` 型の文字列リテラルパターンまで `Eq.(==)` に統一すると、部分リストに対する従来の `Cons`/`Nil` 構造照合より評価が一段厳格になる。
しかし、GHC の `OverloadedStrings` 言語拡張は文字列リテラルパターンを `v == fromString "lit"` として定義しているため、単一経路にした方が仕様に一致し、`infer.rs` と `lower.rs` の分岐も最小限で済む。

また、`Prelude.scanl` だけを足して `scanl1`、`scanr`、`scanr1` を省く案もあるが、実装量は各 3 から 5 行と小さく、Haskell 2010 `Prelude` の対称性を保てるため同時に追加する。
一方で、`Data.Text` に対する `static_text_lit` の最適化は既に `lower.rs:2506-2520` に存在するため、そのまま再利用してリテラル生成時のヒープ割り当てを抑える。

## 参考文献

- `tett23/mimoid`（`52e0b17f371534a9ffc880d1f5999e961c36bc33`）: `languages/haskell/lib/Prelude.hs:115-125`、`languages/haskell/lib/Data/List.hs:1-27`、`languages/haskell/lib/Data/String.hs:8`、`languages/haskell/lib/Data/Text.hs:390,405`、`languages/haskell/lib/Data/ByteString.hs:151,173`、`languages/haskell/src/infer.rs:1554-1568,1665,1685,2289,2318-2353,2371,4343-4346`、`languages/haskell/src/lower.rs:1256-1294,1311-1317,2496-2520,2549-2567,2668-2690,3348-3370,3404-3549`、`languages/haskell/src/program.rs:716-725,806-812`
- `tett23/mimoid` 関連 ADR: [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)、[ADR 0069](0069-haskell-base-library-expansion-and-deriving.md)、[ADR 0135](0135-expand-hs-base-library-for-peg-hs.md)、[ADR 0136](0136-haskell-pattern-guards-pattern-synonyms-and-view-patterns.md)、[ADR 0139](0139-peg-hs-pure-stdlib-symbols.md)、[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)
- `tett23/peg-hs`（`671b3a6e13bb5f19a1448b9944cf271add9ded14`）: `packages/peg-grammar/src/Peg/Grammar.hs:386`、`Peg/Grammar/Check.hs:204`、`Peg/Grammar/Import.hs:159`、`Peg/Grammar/Incremental.hs:159`、`Peg/Grammar/Interpret.hs:429`、`Peg/Grammar/Assemble.hs:2,74,201,244-266,281,299,302,306,314,316,371,378,384,389,395,416`
- 関連する外部 ADR: `tett23/emet ADR 0118`、`tett23/emet ADR 0121`
