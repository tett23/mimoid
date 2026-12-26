# ADR 0189: Haskell の拡張の指定をファイルの外からも受け取り、対応しない拡張を黙って無視しない

Status: superseded-pending {"changes":[{"part":"「拡張の四つの分類」の「使うと拒む」の例の `FunctionalDependencies`","by":["docs/adr/0210-add-functional-dependencies-and-default-signatures.md"],"kind":"replace"},{"part":"表のうち、`BlockArguments` を「宣言は受け付け、使うとエラーにする」に置く部分","by":["docs/adr/0299-support-haskell-block-arguments.md"],"kind":"replace"},{"part":"「宣言を拒む」の `RebindableSyntax` と `NegativeLiterals` の例および不変条件表の `RebindableSyntax`","by":["docs/adr/0341-support-the-haskell-extensions-that-golem-packages-need.md"],"kind":"replace"}]}

## 文脈

mimoid の Haskell フロントエンドで、golem と peg-hs のソースを変えずに動かすことを目指す。
どちらのパッケージも、使う GHC 拡張の一部を cabal の `default-extensions` と `default-language` に書く。
ファイルの先頭の `{-# LANGUAGE ... #-}` には、それを繰り返さない。

mimoid は、ファイルの先頭のプラグマだけを読む。
このため、cabal で `OverloadedStrings` を有効にした golem のファイルは、`Text` の値を文字列リテラルで書いた所で型の誤りになる。

もう一つの問題は、mimoid が、知らない拡張と対応していない拡張の宣言を黙って無視することである。
`Strict` のように構文に現れない拡張では、検査とビルドが成功し、GHC と違う結果になる。

この ADR は、拡張の指定を mimoid に渡す方法と、受け取った指定の扱いを決める。
拡張ごとの構文と意味は、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) と [ADR 0184](0184-call-c-functions-from-haskell.md) で決める。

## 調査した事項

調べた版は、mimoid `469abcf`、golem `22a95e26a`、peg-hs `3d6b7f2`、GHC 9.10.3 である。
golem が固定する peg-hs は祖先の `14cf6ae` だが、二つの版の間で、cabal の `default-extensions` は変わっていない。
調査は 2026-12-22 に、macOS の aarch64 で行った。

### golem と peg-hs の指定

全てのパッケージが `default-language: GHC2021` を使う。
golem の `src` と `app` に当たる 348 モジュールのうち 347 は、cabal の `default-extensions` で `DerivingStrategies`、`LambdaCase`、`OverloadedStrings` を有効にする。
残りの 1 つは `golem-color` の `Golem.Color` で、`default-extensions` が無い。
peg-hs では、`peg-runtime` は `default-extensions` を持たず、`peg-lsp` と `peg-clib` は `LambdaCase` と `OverloadedStrings` を、`peg-cli` は `LambdaCase` を有効にする。
したがって、golem と peg-hs を一つのプログラムとしてコンパイルするときは、パッケージごとに違う指定が要る。

`default-extensions` を `if` の中に書いた cabal ファイルは、どちらにも無かった。

golem の cabal ファイルは、`cpp-options` でも指定を渡す。
`golem-driver` は `-DGOLEM_PLUGINS` を、`golem-pdf` は `-DGOLEM_UUID` を、`golem-test-support` は `-DGOLEM_DEBUG_RTS` を渡す。
ソースには、`#ifdef GOLEM_PLUGINS` が 22 か所、`#ifdef GOLEM_UUID` が 3 か所、`#ifdef GOLEM_DEBUG_RTS` が 2 か所ある。
今の mimoid には、この名前を外から渡す方法が無い。

先の調査（golem `d28157602`）では、ライブラリのモジュールがそろっている 124 モジュールのうち、そのままでは 16 個だけがコンパイルできた。
同じ拡張を各ファイルの先頭に書き足すと、46 個になった。
この数は、この ADR のために計り直していない。

### 今の mimoid の読みかた

`has_pragma`（`languages/haskell/src/program.rs:280`）は、`LANGUAGE` と拡張の名前を両方含む行を、ファイルの先頭から探す。
この関数で調べるのは `OverloadedStrings` だけである。
`CPP` は、別の関数 `has_cpp_pragma`（`languages/haskell/src/cpp.rs:104`）で調べる。
ほかの拡張の名前は、どこでも読まない。

小さなプログラムを GHC 9.10.3 と mimoid で動かし、結果を比べた。

| 入力 | GHC | mimoid |
| --- | --- | --- |
| `{-# LANGUAGE LambdaCase,` の次の行に `OverloadedStrings #-}` | 有効 | 無効。型の誤りになる |
| 複数行のブロックコメントの後の `{-# LANGUAGE OverloadedStrings #-}` | 有効 | 無効。型の誤りになる |
| `{-# LANGUAGE NoOverloadedStrings #-}` | 無効 | 有効。型が決まらない誤りになる |
| `OverloadedStrings` の後に `NoOverloadedStrings` | 無効 | 有効。型が決まらない誤りになる |
| `{-# LANGUAGE NoSuchExtension #-}` | 誤り `GHC-46537` | 受け付ける |
| `{-# LANGUAGE Strict #-}` で、使わない引数に `error` を渡す | 例外 | 値 `1` を返す |
| `{-# LANGUAGE StrictData #-}` で、使わないフィールドに `error` を渡す | 例外 | 値 `1` を返す |
| 拡張を指定せずに `\case` を使う | 誤り `GHC-51179` | 受け付ける |

### Emet の渡しかた

Emet は、Haskell の依存を取り込むときに、`.cabal` の `default-extensions` と `default-language` を自分で読む（`tett23/emet ADR 0111`）。
読んだ指定のうち `OverloadedStrings` だけを、ソースの先頭にプラグマを書き足す形で mimoid に渡す（emet の `origin/main`、`src/haskell_import.rs:1750-1762`）。
書き足した分だけ、1 行目の誤りの位置がずれる。

## 実装すること

### 指定の渡しかた

mimoid は cabal ファイルを読まない。
呼び出し元が、拡張の名前の一覧を渡す。

`HaskellCompileOptions` に `extensions` を足す。
一つの要素は、対象のパスと、名前の一覧の組である。
パスを省いた要素は、呼び出し元が渡した全てのソースに当たる。
パスを書いた要素は、そのパスのファイルか、そのディレクトリの下のファイルに当たる。
パスはコンポーネントごとに比べるので、`a/src` は `a/src2/M.hs` に当たらない。

一つのソースには、当たる要素のうち、パスが最も長いもの一つだけを使う。
要素どうしの一覧は足し合わせない。
これにより、`OverloadedStrings` を使わないパッケージに、ほかのパッケージの指定が混ざらない。
同じパスの要素が二つあれば、誤りにする。

コマンド `mimoid-hs` には、拡張のために次の二つのオプションを足す。

- `-X<名前>`: パスを省いた要素に名前を足す。
  書きかたは `ghc` と同じである。
- `--extensions-for <パス>=<名前>[,<名前>...]`: パスを書いた要素を足す。
  `=` の後が空なら、一覧は空である。

`CPP` の名前は、`-D<名前>[=<値>]` で渡す。
値を省いたときは、GHC と同じく `1` とする。
API では、`HaskellCompileOptions` の `cpp_defines` で渡す。
この名前は、`CPP` を有効にした全てのソースで、対象から決まる名前の後に定義する。
同じ名前を二度渡したときは、後の値を使う。
パスごとの指定は作らない。
golem の三つの名前は、それぞれ一つのパッケージだけが使うからである。

ほかの言語のコマンドは、この三つを今と同じく知らないオプションとして拒む。

標準ライブラリ（`BASE_LIBRARY`）のモジュールには、`extensions` と `cpp_defines` を当てない。
ソースの先頭のプラグマだけに従う。

### 指定を合わせる順序

一つのソースで有効な拡張は、次の順に決める。

1. 言語の版を決める。
   プラグマにあればその最後のもの、無ければ渡された一覧の最後のもの、どちらにも無ければ `GHC2021` とする。
2. その版に含まれる拡張を有効にする。
3. 渡された一覧の名前を、書かれた順に当てる。
4. ファイルのプラグマの名前を、書かれた順に当てる。

言語の版は、`Haskell98`、`Haskell2010`、`GHC2021`、`GHC2024` の四つである。
既定を `GHC2021` にするのは、GHC 9.10.3 の `ghc` コマンドの既定に合わせるためである。
cabal は `default-language` が無いパッケージに別の既定を使うので、cabal の指定を写す呼び出し元は、版の名前を必ず渡す。

`No` で始まる名前は、その拡張を無効にする。
ほかの拡張を伴う拡張は、GHC と同じものを伴う。
たとえば `Strict` は `StrictData` を、`RankNTypes` は `ExplicitForAll` を伴う。
別名（`GeneralisedNewtypeDeriving`、`Rank2Types` など）は、GHC と同じ拡張として扱う。

### プラグマの読みかた

プラグマは、`module` か最初の宣言より前にあるものを、字句に分けて読む。
行コメントと、入れ子を含むブロックコメントは読み飛ばす。
一つのプラグマは、複数の行にまたがってよく、複数の名前をカンマで区切って持てる。
`LANGUAGE` の大文字と小文字は区別しない。
拡張の名前は区別する。

`{-# OPTIONS_GHC -X<名前> #-}` は、`LANGUAGE` と同じに扱う。
`OPTIONS_GHC` のほかのオプションは、今と同じく無視する。

`has_pragma` と `has_cpp_pragma` は、この読みかたに置き換える。
`CPP` を有効にしたファイルは、前処理の前に一度読んで `CPP` を見つけ、前処理の後の本文から改めて全てのプラグマを読む。
`#if` の中のプラグマを正しく扱うためである。

### 拡張の四つの分類

GHC 9.10.3 の `ghc --supported-extensions` が出す全ての拡張を、一つの表に持つ。
表では、それぞれを次のどれか一つに分ける。

| 分類 | 扱い | 例 |
| --- | --- | --- |
| 意味を切り替える | 有効か無効かに従い、同じソースの意味を変える | `OverloadedStrings`、`OverloadedLists`、`Strict`、`StrictData`、`ImplicitPrelude`、`CPP`、`StaticPointers` |
| 構文を足す | 対応する構文を、指定に関わらず受け付ける | `LambdaCase`、`MultiWayIf`、`TupleSections`、`TypeApplications` |
| 使うと拒む | 宣言は受け付ける。その構文を使った所で誤りにする | `TemplateHaskell`、`QuasiQuotes`、`DerivingVia`、`FunctionalDependencies` |
| 宣言を拒む | 宣言した所で誤りにする | `RebindableSyntax`、`MonadComprehensions`、`NegativeLiterals`、`OverloadedRecordDot` |

`GADTs` は「使うと拒む」に入れる。
拒む範囲は [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) で決める。

対応していない拡張を「使うと拒む」と「宣言を拒む」のどちらに入れるかは、次の規則で決める。
有効にしたときに、構文に現れないまま、受け付けたプログラムの結果が変わりうるなら「宣言を拒む」とする。
そうでなければ「使うと拒む」とする。
宣言しただけで使わないファイルを、必要以上に拒まないためである。

すでに無効の拡張を `No` で無効にする宣言は、分類に関わらず受け付ける。
`Safe`、`Trustworthy`、`Unsafe` は、結果の値に関わらないので、受け付けて無視する。

`StaticPointers` を「意味を切り替える」に入れるのは、`static` を予約語にするからである。
golem の `Golem.Driver` と `Golem.Eval.File.Block` は、`static` を変数の名前に使う。
指定に関わらず予約語にすると、この二つが読めなくなる。
新しい予約語を足す拡張は、どれもこの分類に入れる。

### 誤りの文面

誤りの文面には、ソースのパスと行を付ける。
コマンドか API から渡された名前の誤りには、行の代わりに渡しかたを書く。

| 誤り | 文面 |
| --- | --- |
| 表に無い名前 | `Unsupported extension: NoSuchExtension` |
| 宣言を拒む拡張 | `extension RebindableSyntax is not supported (ADR 0189)` |
| 使うと拒む拡張の構文 | `TemplateHaskell syntax is not supported (ADR 0189)` |

「使うと拒む」拡張のうち、文法が読めない構文は、今は構文の誤りになる。
この ADR では、次の構文を見分け、上の文面で知らせる。

- `TemplateHaskell` が有効なソースの `$(`、`$名前`、`$$(`、`$$名前`、`[|`、`[||`、`[e|`、`[d|`、`[t|`、`[p|`
- `QuasiQuotes` が有効なソースの `[名前|`

拡張が無効なソースでは、GHC と同じく、ふつうの Haskell として読む。
たとえば `$(f x)` は演算子 `$` の適用で、`[x|x <- xs]` はリストの内包表記である。
ほかの拡張の構文は、構文の誤りのままとする。
その誤りには、そのファイルで有効な「使うと拒む」拡張の名前を、手がかりとして添える。

### `StrictHaskell2010` との関係

`HaskellSubsetPolicy::StrictHaskell2010` は、今と同じく、`LANGUAGE` のプラグマと `foreign import` を拒む。
`extensions` が空でないときも誤りにする。
[ADR 0118](0118-haskell-typeinfo-interface-and-transparent-thunk-bridge.md) の決定は変えない。

### Emet からの使いかた

Emet は、依存ごとに、そのディレクトリをパスとする要素を一つ渡せばよい。
どの拡張を許すかは、今と同じく Emet が決める。
Emet がプラグマの書き足しをやめて `extensions` を使う変更は、Emet の側の ADR で決める。
それまでは、書き足したプラグマも今と同じく働く。

### 仕様書

`docs/specifications.md` に、渡しかた、順序、拡張の表を書く。

## 実装しないこと

- cabal ファイルを読むこと。
- 有効にしていない拡張の構文を拒むこと。
- 拡張を無効にしたときに、構文の読みかたを Haskell 2010 に戻すこと。
  `!x` や `x#` は、指定に関わらず今と同じに読む。
- 拡張のほかの `ghc-options` と、`-D` のほかの `cpp-options` を受け取ること。
- `.cabal` の `if` の評価。
  呼び出し元の仕事である。
- Emet の許可リストと渡しかたの変更。

## 型とデータ構造

```rust
// languages/haskell/src/extensions.rs
pub struct HaskellExtensionScope {
    /// A file or a directory. `None` matches every source the caller gives.
    pub path: Option<PathBuf>,
    /// Names as in `LANGUAGE` pragmas: editions, extensions and their `No` forms, in order.
    pub names: Vec<String>,
}

pub enum ExtensionSupport {
    Semantic,
    Syntax,
    RejectUse,
    RejectDeclaration,
}

pub struct ExtensionInfo {
    pub name: &'static str,
    pub support: ExtensionSupport,
    pub implies: &'static [(&'static str, bool)],
}

pub const EXTENSIONS: &[ExtensionInfo] = &[/* every extension of GHC 9.10.3 */];

// languages/haskell/src/program.rs
pub struct HaskellCompileOptions {
    pub policy: HaskellSubsetPolicy,
    pub external_symbols: Vec<HaskellExternalSymbol>,
    pub extensions: Vec<HaskellExtensionScope>,
    /// Names CPP defines in every source the caller gives, with their values.
    pub cpp_defines: Vec<(String, String)>,
}
```

## CLI の呼び出しとヘルプ

golem の一部と peg-runtime を一つのプログラムにするときは、次のように呼ぶ。

```
mimoid-hs -XGHC2021 -XDerivingStrategies -XLambdaCase -XOverloadedStrings \
  --extensions-for ../peg-hs/packages/peg-runtime/src=GHC2021 \
  Main.hs modules/golem-length/src/Golem/Length.hs \
  ../peg-hs/packages/peg-runtime/src/Peg/Runtime/Internal.hs -o main
```

`mimoid-hs --help` の使いかたの行の後に、次の三行を足す。

```
  -X<extension>                         turn a GHC extension on (-XNo... turns it off) in every input
  --extensions-for <path>=<ext>[,...]   use these extensions for the inputs under <path> instead of -X
  -D<name>[=<value>]                    define a CPP name (1 without a value) in every input
```

## 不変条件

- I1: 同じ名前の一覧を、`-X` で渡しても、API で渡しても、ファイルの先頭のプラグマに書いても、コンパイルの結果は等しい。
- I2: 一つのソースに効く要素は、当たる要素のうちパスが最も長い一つだけである。
- I3: 同じ拡張を有効にする名前と無効にする名前が両方あるとき、合わせる順序で最後のものが効く。
- I4: 表に無い名前は、どの渡しかたでも誤りになる。
- I5: `ghc-9.10.3 --supported-extensions` の、言語の版と `Safe`、`Trustworthy`、`Unsafe` を除く全ての名前は、`EXTENSIONS` か別名の表に一つだけある。
- I6: 「宣言を拒む」拡張を有効にしたソースは、コンパイルに成功しない。
- I7: 「使うと拒む」拡張を有効にし、その拡張だけの構文を含むソースは、コンパイルに成功しない。
  拡張を有効にしていないソースは、Haskell 2010 として正しければ、その意味で読む。
- I8: `extensions` と `cpp_defines` が空で、プラグマが今の読みかたでも正しく読めるソースの結果は、対応しない拡張の誤りを除いて、この変更の前と等しい。
- I9: `-D<名前>=<値>` を渡した結果は、`CPP` を有効にした全てのソースの先頭に `#define <名前> <値>` を書いた結果と、位置を除いて等しい。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 一覧もプラグマも無い | `GHC2021` として扱う | I8 |
| `-XOverloadedStrings` | プラグマで書いたときと同じ | I1 |
| パスを省いた要素と、`a/src` の要素があり、`a/src/M.hs` を渡す | `a/src` の要素だけが効く | I2 |
| `a/src` と `a/src/sub` の要素があり、`a/src/sub/M.hs` を渡す | `a/src/sub` の要素だけが効く | I2 |
| `a/src` の要素があり、`a/src2/M.hs` を渡す | `a/src` の要素は効かない | I2 |
| 一覧が空の要素 | `GHC2021` だけが効く | I2 |
| 一覧で `OverloadedStrings`、プラグマで `NoOverloadedStrings` | 無効 | I3 |
| 一つのプラグマが 2 行にまたがる | 全ての名前が効く | I1, I3 |
| 入れ子のブロックコメントの後のプラグマ | 効く | I1 |
| `module` の後のプラグマ | 効かない | I1 |
| 文字列の中の `{-# LANGUAGE CPP #-}` | 効かない | I1 |
| `-XNoSuchExtension` | 誤り | I4 |
| `RebindableSyntax` を宣言 | 誤り | I6 |
| `NoRebindableSyntax` を宣言 | 受け付ける | I6, I8 |
| `TemplateHaskell` を宣言し、使わない | 受け付ける | I8 |
| `TemplateHaskell` を宣言し、`$(f)` を使う | 決めた文面の誤り | I7 |
| `TemplateHaskell` を宣言せず、`print $(f x)` と書く | `print $ (f x)` と同じ | I7 |
| `QuasiQuotes` を宣言し、`[x\|x <- xs]` と書く | 決めた文面の誤り | I7 |
| `QuasiQuotes` を宣言せず、`[x\|x <- xs]` と書く | 内包表記 | I7 |
| `StaticPointers` を宣言せず、`static` を変数に使う | 変数として読む | I8 |
| `-DA` と `#ifdef A` | 真の分岐 | I9 |
| `-DA=2` と `#if A == 2` | 真の分岐 | I9 |
| `-DA` と、`CPP` が無効なソース | `#` の行を前処理しない | I9 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、期待のとおりになる。
- A2: 調査の表の 8 行のうち、最後の行を除く 7 行で、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の `Strict` と `StrictData` の実装を合わせた結果が GHC と一致する。
- A3: golem の、ライブラリのモジュールがそろっているモジュールを、`-X` で cabal の指定を渡してコンパイルした結果が、同じ拡張を各ファイルに書き足したときと、モジュールごとに一致する。
- A4: 既存の試験が通る。

## テスト設計

`languages/haskell/tests/adr0189.rs` に置く。

- `adr0189_i1_flag_api_and_pragma_agree`: 「意味を切り替える」拡張ごとに、三つの渡しかたの結果を比べる。
- `adr0189_i2_longest_path_wins`: 表の五つのパスの組を使う。
- `adr0189_i3_last_setting_wins`: 一覧とプラグマの有効と無効の組を、長さ 3 まで全て試す。
- `adr0189_i4_unknown_name_is_an_error`
- `adr0189_i5_table_covers_ghc_9_10_3`: `ghc-9.10.3 --supported-extensions` の出力を試験のデータとして置き、GHC の無い環境でも比べる。
- `adr0189_i6_unsupported_declarations_are_errors`: 「宣言を拒む」拡張の全てを試す。
- `adr0189_i7_unsupported_syntax_is_an_error`: 上の構文ごとに、拡張が有効な場合と無効な場合を試す。
- `adr0189_i8_defaults_are_unchanged`: 宣言だけのソースと、指定の無いソースを試す。
- `adr0189_i9_cpp_defines`: 値の有無と、二度の指定と、標準ライブラリに効かないことを試す。
- `adr0189_a1_pragma_positions`: 表のプラグマの位置を試す。

A3 は、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の受けいれの確かめと同じスクリプトで確かめる。

## トレードオフ

### cabal ファイルを mimoid が読む案

mimoid が、ソースに近い `.cabal` を探して読む案がある。
利用者は、コマンドに何も足さなくてよい。
しかし、正しく読むには、`common` の取り込み、`if`、`flag`、コンポーネントごとの違いを扱う必要がある。
golem の cabal ファイルは、`common` を 86 か所で取り込み、`flag` と `if os(...)` も使う。
一つのソースが、ライブラリとテストの両方に入ることもある。
Emet は、すでに自分で `.cabal` を読んでいるので、二つの読みかたが食い違うおそれも生まれる。
このため採らない。

### 全てのソースに一つの指定だけを渡す案

`-X` だけにする案は、最も小さい。
しかし、`golem-color` と `peg-runtime` は `default-extensions` に `OverloadedStrings` を書かないので、golem のほかのパッケージの指定を当てると、プラグマの無いファイルの文字列リテラルの型が変わる。
依存ごとに指定が違う Emet にも足りない。

### ソースの先頭にプラグマを書き足す案

この案は、mimoid を変えずに今すぐ使える。
しかし、誤りの位置がずれ、`module` より前のコメントやハッシュバンの扱いを呼び出し元が考えることになる。

### 有効にしていない構文を拒む案

GHC は、`LambdaCase` を有効にしていないファイルの `\case` を拒む。
mimoid もそうすれば、GHC で通らないプログラムを早く見つけられる。
しかし、今通っているプログラムを拒むことになり、golem と peg-hs を動かす目的には要らない。
この違いは仕様書に書く。

### 対応しない拡張を警告にとどめる案

警告なら、今通るプログラムが止まらない。
しかし、調査の表の `Strict` のように、結果が黙って変わる誤りを見逃す。
このため、結果が変わりうるものは誤りにする。

## 参考文献

- [GHC 9.10.3 User's Guide: Controlling extensions](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/control.html)
- [Cabal User Guide: default-extensions](https://cabal.readthedocs.io/en/stable/cabal-package-description-file.html)
