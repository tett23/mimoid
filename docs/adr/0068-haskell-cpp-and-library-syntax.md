# ADR 0068: Haskell の CPP 前処理とライブラリ構文の拡張

Status: superseded [{"part":"実装すること CPP 前処理の組込みマクロに、対象から決まる `darwin_HOST_OS` などの名前を足すこと","by":["docs/adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md"],"kind":"supplement"},{"part":"実装すること CPP 前処理のうち、`LANGUAGE` プラグマで `CPP` を宣言したファイルだけに前処理を適用する部分に、ファイルの外からの指定と `cpp_defines` を足すこと","by":["docs/adr/0189-tell-the-haskell-frontend-which-extensions-are-on.md"],"kind":"supplement"}]

## 文脈

[ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) の Haskell 分の実装により、エクスポート一覧の `module` 再輸出を含む `Data/Array.hs` が構文解析を通るようになった。
しかし、Haskell の 10 ライブラリの `.lenient.files` 一覧を `mimoid-hs` で検証したところ、全 10 ライブラリが最初の構文解析の段階で停止する。
うち 5 ライブラリは `array-0.5.8.0/Data/Array/Base.hs` の CPP 指令で止まり、残る 5 ライブラリは `ghc-boot-th-9.10.3/GHC/Lexeme.hs` のノーブレークスペースで止まる。

構文解析の壁を越えて実ライブラリの検証を前進させるため、この ADR は、CPP 前処理、字句規則の修正、および下ろしまで一貫して意味を定義できる頻出構文の拡張を定める。

## 調査した事項

2026-12-15 の 10 ライブラリの `.lenient.files` に含まれる重複を除いた 4,186 ファイルに対して、`mimoid-hs --dump-cst`（打ち切り 30 秒）と静的解析を走らせ、次の結果を得た。

- 全 4,186 ファイルのうち、構文解析を通ったものは 1,814 ファイル、構文エラーは 2,370 ファイル、30 秒で打ち切ったものは 2 ファイルだった。
- 30 秒で打ち切った `encoding-0.10.3/Data/Encoding/GB18030.hs`（1,010,547 バイト）と `typst-symbols-0.3/src/Typst/Symbols.hs`（18,273 行）を 120 秒の打ち切りで単独実行したところ、それぞれ 51.62 秒と 49.17 秒で構文解析に成功した。
- 構文エラー 2,370 ファイルのうち、1,228 ファイルが `#if`、 `#ifdef`、`#include` などの CPP 指令を含み、1,269 ファイルが `{-# LANGUAGE CPP #-}` を宣言していた。
- `ghc-boot-th-9.10.3/GHC/Lexeme.hs` は 38 行目に UTF-8 のノーブレークスペース（`0xc2 0xa0`、U+00A0）を含み、`Haskell.hpeg` 317 行の `Ws <- [ \t\r\n]+` がこれを受け付けないため、`aeson`、`hakyll`、`Haxl`、`scotty`、`yesod` の 5 ライブラリが最初のファイル群で止まっていた。
- `bytestring-0.12.2.0/Data/ByteString/Builder.hs` は、`Haskell.hpeg` 327 行の `BlockItem` がブロックコメント内の `"` を文字列リテラルとして解釈するため、158 行目の `\"` から 470 行目までがすべてコメントとして読み飛ばされていた。
- CPP 指令を含まない構文エラー 1,142 ファイルの上位原因には、タプルコンストラクタとセクション（410 ファイル）、バングパターン（`BangPatterns`、194 ファイル）、レコードワイルドカード（`RecordWildCards`、91 ファイル）、複数 `deriving` 節と `DerivingStrategies`（33 ファイル）、ロール注釈（`RoleAnnotations`、17 ファイル）、および `Data.Aeson` などの空エクスポートサブリスト `T()` がある。
- 構文解析を通ったファイルのうち `control-loop` と `template-haskell` の `Map.hs` は、バングパターン `!x` の `!` が中置演算子 `!` として読まれるため `unknown function 'go'` および `'k' is not a constructor in a pattern` で失敗していた。

## 実装すること

### CPP 前処理

ソースの解析前に、`{-# LANGUAGE ... CPP ... #-}` を含むファイルへ組込みの CPP 前処理を適用する。
前処理は `languages/haskell/src/cpp.rs` に置き、`parse_module_with_path`（パスが分かる呼び出し元）および `parse_module` から呼び出す。

- ブロックコメント `{- ... -}` と行コメント `--` の内側および文字列リテラルの内側の `#` は、指令として解釈しない。
- 行末の `\` による行継続を処理し、指令行および非アクティブ枝の行は空行に置き換えて元の行番号を保つ。
- 指令として `#define`（オブジェクト型と関数型マクロ）、`#undef`、`#ifdef`、`#ifndef`、`#if`、`#elif`、`#else`、`#endif`、`#include`、`#error`、`#warning`、`#line`、`#pragma` を扱う。
- `#if` と `#elif` の式は、`defined(NAME)` と `defined NAME`、整数定数（10 進、16 進、8 進）、単項 `!`、`~`、`-`、`+`、二項 `||`、`&&`、`|`、`^`、`&`、`==`、`!=`、`<`、`<=`、`>`、`>=`、`<<`、`>>`、`+`、`-`、`*`、`/`、`%`、および括弧を評価し、未定義の識別子は `0` とする。
- 組込みマクロとして `__GLASGOW_HASKELL__`（910）、`__GLASGOW_HASKELL_PATCHLEVEL1__`（3）、`WORD_SIZE_IN_BITS`（64）、`SIZEOF_HSINT`（8）、`SIZEOF_HSWORD`（8）、`SIZEOF_HSDOUBLE`（8）、`SIZEOF_HSCHAR`（4）、`SIZEOF_HSPTR`（8）、`ALIGNMENT_HSINT`（8）、`ALIGNMENT_HSWORD`（8）、および既知パッケージのバージョンに基づく `MIN_VERSION_<pkg>(maj, min, pat)`（未知パッケージは `0`）を定義する。
- `#include "..."` と `#include <...>` は、ソースと同じディレクトリ、親ディレクトリ、および `include/` サブディレクトリから探して再帰展開し、見つからない `MachDeps.h`、`HsBaseConfig.h`、`ghcplatform.h`、`ghcautoconf.h` は組込み定義で補い、そのほかの未発見ヘッダは空展開とする。
- アクティブ枝にある `#error` は前処理エラーを返す。

### 字句規則の修正

`languages/haskell/grammar/Haskell.hpeg` の字句規則を次のように改める。

- `BlockItem` から文字列リテラルの枝 `'"' ('\\' . / !'"' .)* '"'` を除き、Haskell 2010 仕様どおりネストする `BlockComment` と任意の 1 文字だけを読む。
- `Ws` が ASCII 空白に加えて Unicode の水平空白文字（`U+00A0` ノーブレークスペース、`U+2000` から `U+200B`、`U+3000`）を受け付けるようにする。

### 構文と意味の拡張

`Haskell.hpeg`、型推論（`languages/haskell/src/infer.rs`）、インスタンス導出（`languages/haskell/src/derive.rs`）、および下ろし（`languages/haskell/src/lower.rs`）に次の拡張を足す。

- **空のサブリスト `T()`**: `ExportItem` と `ImportItem` の括弧内が空であることを許し、サブ要素が `None` の場合と同じく型名のみを公開または取り込む。
- **タプルコンストラクタとタプルセクション**: `BracketedExpr` にタプルコンストラクタ `(,)`（カンマの連続）とタプルセクション（一部のスロットが空の `(e,)`、`(,e)` など）を追加し、欠けたスロットを引数にとるラムダ式へ脱糖して推論および下ろす。
- **バングパターン**: `BangPat <- '!' !Ws !OpChar Sp PatAtom` を追加し、関数定義左辺の引数、`let` の左辺、ラムダ引数、パターン束縛、および `case` 節で受け付ける。直後に空白が続く中置演算子 `!` は従来どおり `InfixOp` として読み、バングパターンで束縛した値は右辺の本体に入る前に `force` で評価する。
- **レコードワイルドカードとフィールドパンニング**: `RecordBraces` 内で `Sym<'..'>` および値式を省いた `VarId` を受け付ける。パターン位置では `CtorInfo.fields` のうち未指定のフィールドを同名ローカル変数として束縛し、構築式位置ではスコープ内の同名変数から補完する。
- **複数 `deriving` 節、導出戦略、およびロール注釈**: `DataDecl` と `NewtypeDecl` の末尾で 0 個以上の `Deriving` 節を受け付け、`stock`、`newtype`、`anyclass` の戦略語を許す（未対応戦略および未対応クラスは従来どおりエラーを返す）。また、`TopDecl` に `type role` 宣言を追加し、対象の型名が宣言済みかを確認して型検査時に消費する。

## 実装しないこと

- `UnboxedTuples`（`(# ... #)`）、`MagicHash` 接尾辞（`1#`、`x#`）、`GADTs`、`TypeFamilies`、`PatternSynonyms`、`TemplateHaskell` と `QuasiQuotes`、`ForeignFunctionInterface`（`foreign import` と `foreign export`）、`MultiParamTypeClasses`、`FunctionalDependencies`、`StandaloneDeriving`、`ViewPatterns`、`TypeApplications`、`DataKinds`、および `PackageImports`。
- `ADR 0049` の `Boxed` 表現の撤去（[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) と他言語統合の完了後に別作業で行う）。

## 型とデータ構造

既存の AST/CST 基盤を維持し、前処理用に `languages/haskell/src/cpp.rs` を新設する。

- `MacroDef`: オブジェクト型マクロ（置換トークン列）または関数型マクロ（引数名列と置換トークン列）を表す列挙型。
- `IfFrame`: `#if` 入れ子の状態（現在の枝が有効か、すでにいずれかの枝が有効になったか、親の枝が有効か）を保持する構造体。
- `BracketedExpr` の各スロット（タプルセクション用）: `Expr` の有無を表せるよう `TupleSlot` 規則を置き、下ろし側で欠損スロットごとに仮引数を補う。

## 不変条件

- `I1`: `{-# LANGUAGE CPP #-}` を持つソースで、有効な `#if` と `#ifdef` と `#include` の枝だけが構文解析へ渡り、除去された行は空行になって後続行の行番号が変わらない。
- `I2`: ブロックコメント中の引用符 `"` やノーブレークスペースを含む正当な Haskell ソースは、コメント終端の誤認や字句エラーを起こさず構文解析を通る。
- `I3`: 空サブリスト `T()`、タプルコンストラクタとタプルセクション、バングパターン、レコードワイルドカードとパンニング、複数 `deriving` 節と `stock` 戦略、および `type role` 注釈を使うプログラムは、それぞれ等価な標準構文のプログラムと同一の出力（およびバングパターンによる正格評価）を返す。
- `I4`: 新設構文と CPP を使わない既存の E2E プログラムは、出力および構文木が変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `{-# LANGUAGE CPP #-}` と `#if __GLASGOW_HASKELL__ >= 900` と `#ifdef` と `#define` を含むプログラム | 有効枝が選ばれ、正しい結果を出力し、後続行の行番号が一致する | `I1` |
| アクティブ枝に `#error boom` を含むソースと、非アクティブ枝に `#error boom` を含むソース | 前者は前処理エラーで失敗し、後者は成功する | `I1` |
| ブロックコメント内に孤立した `\"` を含むソースと、行内に U+00A0 を含むソース | 構文解析を通り、後続の宣言が正しく実行される | `I2` |
| `module M (T())`、`zipWith (,) [1, 2] [3, 4]`、`(1,)` と `(,2)` | `[(1,3),(2,4)]`、`(1,2)` などを出力する | `I3` |
| `f !x = 1` に無限ループ（発散値）を渡したプログラムと `arr ! i` の中置演算子定義 | `!x` は評価が発散または正格に走り、中置 `!` は従来どおり動く | `I3`、`I4` |
| `data R = R { a :: Int, b :: Int }` に対する `R {..}` の構築とパターン分解、および `R { a }` パンニング | フィールド値が正しく受け渡される | `I3` |
| `deriving stock (Eq, Show)`、複数 `deriving` 節、および `type role Box representational` | 導出が動作し、実行出力が一致する | `I3` |

## 受けいれ条件

- `A1`: 境界の表の各項目を確かめるテストがネイティブと Wasm の両方で通る。
- `A2`: 既存の `languages/haskell` テストと `scripts/check-peg-runtime-mcor.sh`、Clippy、および `adr-guard` がすべて通る。
- `A3`: 10 ライブラリの `.lenient.files` を再実行し、構文解析を通過するファイル数の変化と次のブロッカーを確認する。

## テスト設計

`languages/haskell/tests/e2e.rs`（および `cpp.rs` の単体テスト）に、不変条件 `I1` から `I4` に対応するテストを `adr0068_i1_*` の命名規約で先に書き、失敗を確かめてから実装する。
E2E 出力のテストは `assert_hs_runs`（または `compile_files` と `assert_e2e_wasm_and_native`）によりネイティブと Wasm の両方で検証する。

## トレードオフ

システムに導入された `gcc` や `cpp` を外部プロセスで呼ぶ方法もあるが、コンパイラの再現性と単体配布性を保ち、`MachDeps.h` や `MIN_VERSION_*` のような GHC 固有環境を外部ヘッダ無しで解決できるよう、組込みの純粋 Rust CPP 前処理器を実装する。
マクロ展開は一般的な C プリプロセッサの全仕様（トークン結合の複雑なエッジケース等）までは追わず、GHC ライブラリで実際に使われる範囲に限定する。

## 参考文献

- [ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md)
- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md)
- GHC User's Guide: C Preprocessor, BangPatterns, RecordWildCards, DeriveAnyClass / DerivingStrategies, RoleAnnotations
