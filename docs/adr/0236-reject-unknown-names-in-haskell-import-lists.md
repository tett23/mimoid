# ADR 0236: Haskell の import の一覧にある、取り込み元に無い名前を誤りにする

Status: accepted-pending

## 文脈

mimoid の Haskell フロントエンドは、`import` の一覧の名前が取り込み元に無くても、何も言わない。

```haskell
import Data.List (nosuchname)
main = print 1
```

このプログラムは通り、`1` を出力する。
GHC は誤りにする。

黙って通ると、原因の場所が分からなくなる。
名前を使った所で `unknown function 'nosuchname'` と出るので、綴りの誤りか、取り込み元が公開していないのか、mimoid がまだ持たないのかを区別できない。
名前を使わなければ、誤りがあること自体が分からない。

一方で、mimoid の標準ライブラリは、GHC の名前の一部しか持たない。
import で止めると、いま通っているファイルが止まるおそれがある。
この ADR は、止まる数を調べたうえで、無い名前の扱いを決める。

この ADR で「標準のモジュール」は、mimoid が持つ `BASE_LIBRARY` のモジュールを指す。
「副の名前」は、`T(A, b)` の括弧の中の名前（構築子、フィールド、メソッド）を指す。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
mimoid は main の `e123a64` で、行番号もこの版のものである。
GHC は 9.10.3 である。
入力、集計のスクリプト、試作のパッチ（`prototype-v2.patch`）は、この ADR を起案した作業ツリーの `.wip/mimoid-0236/` にある。

### 原因

`import_one`（`languages/haskell/src/infer.rs:3465`）は、一覧の名前と副の名前を、種類を分けずに一つの文字列の集合に入れる（3491 行から）。
次に、取り込み元が公開する値、構築子、パターンシノニム、型のそれぞれから、集合にある名前を選ぶ。
この作りから、三つの問題が出る。

- 集合にあって取り込み元に無い名前を、調べない。
- 副の名前が、その型かクラスのものかを調べない。
- 型だけを書いた `import M (K)` が、同じ名前の構築子 `K` も取り込む。

公開の一覧は、無い名前を `exported name 'nope' is not in scope` の誤りにする。
調べないのは、import の一覧だけである。

### GHC と mimoid の比べ

`M` は、`f`、`T(T1, T2, fld)`、`U(A)`（`B` は非公開）、`V`（構築子は非公開）、クラス `C(m1, m2)` と `D(d1)`（`d2` は非公開）、パターンシノニム `P`、シノニム `Syn` を公開し、`h` を公開しない。
`M4` は、`data K = K | L` を全て公開する。
「試作」は、後の「実装すること」のうち、`pattern` と `type` の付く形を除いた部分を `import_one` に入れたものである。

| 入力 | GHC | 今の mimoid | 試作 |
| --- | --- | --- | --- |
| `import M (nope)`、`(Nope)`、`((<->))`、非公開の `(h)` | 誤り（GHC-61689） | 通る | 誤り |
| `import qualified M (nope)`、`import qualified M as X (nope)` | 誤り（GHC-61689） | 通る | 誤り |
| `import M hiding (nope)`、`hiding (T(Nope))` | 通る。`-Wall` なら警告（`-Wdodgy-imports`） | 通る | 通る |
| `import M (T(Nope))`、`(T(T1, nope))`、`(U(B))`、`(V(V))` | 誤り（GHC-10237） | 通る | 誤り |
| `import M (C(m1, nope))`、`(D(d2))`、別の型の構築子の `(U(T1))`、`(Syn(A))` | 誤り（GHC-10237） | 通る | 誤り |
| `import M hiding (U(T1))`（別の型の構築子）と、式の `T1` | 通る | `T1` も隠れ、誤り | 通る |
| `import M4 hiding (K())`、`hiding (K(L))` と、式の `K` | 通る | `K` も隠れ、誤り | 通る |
| `import M (U(..))`、`(V(..))`、`(Syn(..))` | 通る。`-Wall` なら、`(Syn(..))` に警告 | 通る | 通る |
| `import M (T1)`（構築子だけ） | 誤り（GHC-35373） | 通り、`T1` を使える | 誤り |
| `import M hiding (T1)` | 通る | 通る | 通る |
| `import M (fld, unN)`、`(m1)`、`(f, f)` | 通る | 通る | 通る |
| `import M4 (K)` と、式の `K` | 誤り（GHC-01928） | 通る | `unknown constructor 'K'` |
| `import M (P)`（`pattern` なし） | 誤り（GHC-61689） | 通り、`P` を使える | 通る |
| `import M (pattern P)`、`(pattern T1)`、`(type T)` | 通る | 構文の誤り | 構文の誤り |
| `import M (pattern Nope)`、`(type Nope)` | 誤り（GHC-61689） | 構文の誤り | 構文の誤り |
| `module E3 (module X, sort)` の `E3` から、公開していない `insert` を取り込む | 誤り（GHC-61689） | 通る | 誤り |
| `module E1 (f, nope)` | 誤り（GHC-76037） | 誤り | 誤り |
| `#if` で外れる import と、一覧の中の外れる名前 | 通る | 前処理で消える | 通る |

`import M (P)`、`(type T)` と `pattern` の行を除き、試作が受けいれるか拒むかは、GHC と一致した。

### 止まるファイルの数

golem（`d28157602`）、peg-hs（`758ba17`）、157 パッケージの Haskell のソースを、mimoid の前処理に通してから、import の一覧を集めた。
標準のモジュールから取り込む名前のうち、mimoid が持たないものを数えた。
次の表は、パスから見て試験、ベンチマーク、実験などに当たるファイルを除いた数である。

| 対象 | ファイル | 持たない名前を取り込むファイル | そのうち、持たない名前を本文で一つも使わないもの |
| --- | --- | --- | --- |
| golem（golem-layout を除く） | 344 | 110 | 0 |
| golem-layout | 37 | 8 | 0 |
| peg-hs | 122 | 31 | 0 |
| 157 パッケージ | 2331 | 333（105 パッケージ） | 14 |

持たない名前は、`isPrefixOf`、`isAsciiLower`、`groupBy`、`join`、`bracket` など、GHC にある名前が多い。

いま通るファイルで止まるものは、見つからなかった。
import を推移的にたどり、全てのモジュールの在りかが分かる 274 ファイルを、`mimoid-hs --emit mcor` に渡した結果は次のとおりである。

| 対象 | 渡した数 | 今通る | 今通り、持たない名前の import を含む | 試作で通る |
| --- | --- | --- | --- | --- |
| golem（golem-layout を除く） | 103 | 42 | 0 | 42 |
| golem-layout | 2 | 2 | 0 | 2 |
| peg-hs | 52 | 48 | 0 | 48 |
| 157 パッケージ | 117 | 40 | 0 | 40 |

持たない名前の import を、自分か依存に含むファイルは 60 個（golem の 26、パッケージの 34）あった。
60 個は、どれも今すでに失敗する。
`compare.py`（受けいれ条件の A4）でこの比べを動かし直しても、今だけ通るファイルは 0 個だった。
残りのファイルは、mimoid が持たないモジュールに依存するので、この調査では渡していない。
持たないモジュールの import は、今も `unknown module` の誤りになる。

mimoid の試験（`languages/haskell/tests/`）とベンチマークが標準のモジュールから取り込む 124 個の名前は、全て mimoid が持っていた。
この集計は正規表現で行ったので、特殊な書きかたの import を漏らしうる。

## 実装すること

### 1. 一覧の名前を、種類ごとに引く

`import_one` は、一覧の項目を次の表のとおりに引く。
引いた名前は、値、構築子とパターンシノニム、型とクラスの三つの集合に分けて持つ。

| 書いた形 | 引く先 |
| --- | --- |
| 小文字か `_` で始まる名前、`:` で始まらない演算子 | 値（関数、フィールド、メソッド） |
| 大文字で始まる名前、`:` で始まる演算子 | 型とクラス。同じ名前の構築子は取り込まない |
| `T(A, b)` の `A` と `b` | `T` に添えて公開された名前（`type_subs`） |
| `T()` | 型とクラスだけ |
| `T(..)` | `T` に添えて公開された全ての名前。無くてもよい |
| `pattern P` | 構築子とパターンシノニム |
| `type T` | 型とクラス |

`pattern` の構文は [ADR 0202](0202-add-haskell-data-time-and-data-fixed.md) が、演算子の `pattern (:<|)` は [ADR 0199](0199-complete-haskell-containers.md) が、`type` の構文は [ADR 0221](0221-support-the-rest-of-ghc2021.md) が足す。
この ADR は構文を足さず、読めるようになった形の引きかただけを決める。

### 2. 無い名前を、import で誤りにする

`hiding` でない一覧の名前が見つからなければ、名前を使うかどうかによらず、誤りにする。
`qualified` と `as` の有無で、扱いを変えない。
標準のモジュールも、利用者のモジュールも、同じに扱う。

| 条件 | 誤り |
| --- | --- |
| 名前が無い | `module 'M' does not export 'nope' (imported by 'A')` |
| 副の名前が無い | `module 'M' does not export 'T(nope)' (imported by 'A')` |
| 型は無く、同じ名前の構築子がある | `'T1' is a constructor of 'T' in module 'M'; import it as 'T(T1)' (imported by 'A')` |

`A` は、その `import` を書いたモジュールの名前である。
多くのファイルを一度に渡しても、直す場所が分かるようにする。

取り込み元が標準のモジュールなら、上の二つの文面の括弧の中を `(imported by 'A'; mimoid may not have it yet)` にする。
綴りの誤りか、mimoid がまだ持たない名前かを、利用者が疑えるようにするためである。

`pattern` の無い `import M (P)` は、`P` がパターンシノニムなら、0202 の `pattern` の構文が入るまで受けいれる。
それまでは、ほかに書きかたが無いからである。
0202 が入った後は、`'P' is a pattern synonym in module 'M'; import it as 'pattern P' (imported by 'A')` の誤りにする。
この ADR と 0202 のうち、後に実装するほうが、この誤りを足す。

### 3. `hiding` の無い名前は、黙って受けいれる

`hiding` の一覧の無い名前と無い副の名前は、無視する。
副の名前で隠すのは、`T` に添えて公開された名前だけである。
`hiding (U(T1))` の `T1` が別の型の構築子なら、`T1` は隠さない。
`T` が無いときは、`hiding (T(A))` の `A` も隠さない。
GHC も既定では何も出さず、`-Wall` などを付けたときだけ警告する。

同じ名前の型と構築子があるときは、括弧の有無で変わる。
GHC と同じである。

| 書いた形 | 隠すもの |
| --- | --- |
| `hiding (K)` | 型 `K` と構築子 `K` |
| `hiding (K())` | 型 `K` だけ |
| `hiding (K(L))` | 型 `K` と構築子 `L` |
| `hiding (K(..))` | 型 `K` と、`K` に添えて公開された全ての名前 |

今の読み取りは `K` と `K()` を区別しないので、一覧の項目の型を、括弧なし、`(..)`、名前の並びの三つに分ける。

### 4. 標準のモジュールどうしの import

検査は、取り込む側から見える名前に対して行う。
[ADR 0197](0197-complete-the-general-haskell-modules.md) の 2 節は、`Prelude` の公開の一覧を、利用者のモジュールから取り込むときだけ効かせる。
標準のモジュールが `Prelude` の一覧に無い名前を取り込んでも、`Prelude` が定義していれば誤りにしない。

フロントエンドが自分で足す `Prelude` の取り込み（`hiding (fold, toList)` と `MimoidDerive`）は、変えない。

### 5. emet が渡すモジュール

Haskell のモジュールは、Emet の関数を `import Main (double)` の形で取り込める。
emet は、渡せる関数だけを `HaskellCompileOptions` の `external_symbols` で mimoid に渡す。
mimoid は、そこに無い名前を、ほかのモジュールと同じ誤りにする。
標準のモジュールではないので、`mimoid may not have it yet` は付けない。

次は、emet の `e982aee`（`tett23/emet ADR 0153` の実装を含む）を読んで確かめた。

- 渡す名前は、型の宣言と定義を持つ関数である。入口のほかのモジュールでは、非公開のものを除く（`src/haskell_import/exports.rs:34`）。
- そのうち、型に Emet の型を含むものは渡さず、拒む関数の一覧に入れる（`src/haskell_import.rs:2183` の `build_hs_external_symbols`）。
- import の一覧にその関数の名前があれば、mimoid を呼ぶ前に `E03006` にする（同 1722 行）。
- 一覧から見つけられないときは、mimoid の誤りの `unknown function '` から名前を取り出し、同じ `E03006` に直す（同 1761 行）。

このため、`import Main (double)` の診断は、この ADR の後も変わらない。
変わるのは、`import Main qualified as M (double)` である。
emet の一覧の読み取り（`extract_hs_import_lists`、同 200 行）は、モジュールの名前の後の `qualified` を読み飛ばさないので、mimoid の誤りから名前を取り出す道に入る。
今は使った所の `unknown function 'M.double'` から取り出せるが、この ADR の後は `does not export 'double'` になり、取り出せない。
番号は `E03006` のままだが、`Emet function … uses the Emet type …` の文面と直しかたの案内が失われる。

emet の側では、mimoid の版を上げる PR で、1761 行の取り出しに `does not export '` を足す。

### 6. 仕様書

`docs/specifications.md` の Haskell の節に、2 節の誤りと、3 節の扱いを書く。

### 入れる順

1 節の `pattern` と `type` の行は、構文を足す ADR が要る。
ほかは、この ADR だけで入れられる。

| 分 | 内容 | 入れる所 |
| --- | --- | --- |
| 1 | 1 節の、`pattern` と `type` の行のほか。2 節の、`pattern` を求める誤りのほか。3 節から 6 節 | この ADR の PR |
| 2 | `pattern P`、`pattern Nope` と、`pattern` の無い `P` の誤り | [ADR 0202](0202-add-haskell-data-time-and-data-fixed.md) とこの ADR の、後の PR |
| 3 | 演算子の `pattern (:<|)` | [ADR 0199](0199-complete-haskell-containers.md) とこの ADR の、後の PR |
| 4 | `type T`、`type Nope` | [ADR 0221](0221-support-the-rest-of-ghc2021.md) とこの ADR の、後の PR |
| 5 | 演算子の構築子の `T ((:+))` | [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) とこの ADR の、後の PR |

2 から 5 の PR は、不変条件の表の、その行の試験も足す。

## 実装しないこと

- GHC の公開の名前の表を持ち、綴りの誤りと、mimoid が持たない名前とを見分けること。
- 警告を出す仕組みと、`-Wdodgy-imports` に当たる警告。
- 似た名前の提案（GHC の `Perhaps use …`）。
- 公開の一覧の検査の変更。
  副の名前 `T(Nope)` は、[ADR 0226](0226-export-haskell-names-written-with-a-qualifier.md) が誤りにする。
- 複数の無い名前を一度に示すこと。書いた順で最初の一つだけを示す。
- 標準のモジュールに名前を足すこと。
- `GHC.Exts` の `Int(I#)` と `Data.ByteString.Internal` の `ByteString(BS)` の、公開での特別な扱いの変更。

## ほかの決定との関係

- [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) は、golem と peg-hs をソースを変えずに通すことを目的にする。
  今通るファイルは止まらないので、この目的に反しない。
- [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) は、対応しない拡張を、指定しただけでは止めない。
  拡張は cabal がパッケージ全体に指定し、使わないファイルにも当たるからである。
  import の一覧はファイルごとに書くので、同じ理由は当てはまらない。
- [ADR 0200](0200-add-nonempty-and-foldable1.md) は、`NonEmpty` などを `Data.List.NonEmpty` などから取り込ませる。
  まだ足していない間の `import` は、モジュールが無ければ `unknown module`、名前だけが無ければこの ADR の誤りになる。
- [ADR 0206](0206-add-haskell-data-vector.md) は、持たない `convert` などの import を、この ADR に従って誤りにすると決めている。
  2 節がその決まりになる。
- [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) が足す演算子の構築子は、`T ((:+))` と `T(..)` で取り込める。
  1 節の副の名前として引く。
- [ADR 0230](0230-resolve-haskell-type-synonyms-in-any-order.md) の型シノニムは、型として引く。
  副の名前を持たないので、`Syn(..)` は受けいれ、`Syn(A)` は誤りにする。

## 不変条件

- I1: `hiding` でない import の一覧に、取り込み元が公開しない名前か副の名前があれば、その名前を使わなくても誤りになる。
- I2: 誤りの文面は、取り込み元のモジュール、名前、`import` を書いたモジュールを示し、取り込み元が標準のモジュールなら `mimoid may not have it yet` を含む。
- I3: 型だけを書いた項目は、同じ名前の構築子を取り込まない。
- I4: `hiding` の一覧の、無い名前と、その型に添えて公開されていない副の名前は、結果を変えず、誤りにも警告にもならない。
- I5: 一覧の名前が全て取り込み元にある、GHC が受けいれるプログラムの結果は、変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `import M (nope)`、`(Nope)`、`((<->))`、非公開の `(h)` | 誤り | I1 |
| `import qualified M as X (nope)` | 誤り | I1 |
| `import M (T(Nope))`、`(T(T1, nope))`、`(U(B))`、`(V(V))`、`(C(m1, nope))`、`(D(d2))`、`(Syn(A))` | 誤り | I1 |
| `import M (U(T1))`（別の型の構築子） | 誤り | I1 |
| `import M (T1)` | `T(T1)` と書くように示す誤り | I1 |
| 再公開だけをするモジュールから、公開していない名前を取り込む | 誤り | I1 |
| `import Data.List (nosuchname)` | `mimoid may not have it yet` を含む誤り | I1, I2 |
| 利用者のモジュール `M` の `(nope)` | `mimoid may not have it yet` を含まない誤り | I2 |
| `Main` が取り込む `A` の中の `import Data.List (sort, nub2)` | `imported by 'A'` を含む誤り | I2 |
| `import M4 (K)` と、式の `K` | `unknown constructor 'K'` | I3 |
| `import M4 (K(..))`、`(K(K))` と、式の `K` | 受けいれる | I3, I5 |
| `import M hiding (nope)`、`hiding (T(Nope))`、`hiding (T1)` | 受けいれる。標準エラーに警告を出さない | I4 |
| `import M hiding (U(T1))`、`hiding (Nope(T1))` と、式の `T1` | 受けいれる | I4 |
| `import M hiding (T(f))` と、式の `f` | 受けいれる | I4 |
| `import M4 hiding (K)`、`hiding (K(..))` と、式の `K` | `unknown constructor 'K'` | I5 |
| `import M4 hiding (K())`、`hiding (K(L))` と、式の `K` | 受けいれる | I5 |
| `import M ()`、`(T())`、`(U(..))`、`(V(..))`、`(Syn(..))`、`(f, f)`、`(fld)`、`(m1)` | 受けいれる | I5 |
| `#if 0` の中の `import Data.List (nosuch)` と、一覧の中の `#if 0` の名前 | 受けいれる | I5 |
| `pattern P`、`pattern T1`（分 2）、`type T`（分 4）、`T ((:+))`（分 5） | 受けいれる | I5 |
| `pattern Nope`（分 2）、`type Nope`（分 4） | 誤り | I1 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が期待のとおりになり、受けいれるか拒むかが GHC 9.10.3 と一致する。
  分 2 から 5 の行は、「入れる順」の表の PR で確かめる。
- A2: `languages/haskell/tests/` の今ある試験が通る。
- A3: `scripts/run-popular-libs.sh` と同じ選びかたの、`languages/haskell/popular-libs.tsv` の 20 個のリポジトリの全てのファイルで、変更の前に通ったファイルが、後も通る。
  このスクリプトは数しか出さず、1 ファイルを 10 秒で打ち切るので、前後の通ったファイルの一覧を出して比べ、打ち切りは 300 秒にする。
  減るときは、GHC も拒むものに限り、一覧を実装の PR に書く。
- A4: 「止まるファイルの数」の節の 274 ファイルを依存ごと渡し、変更の前に通ったファイルが、後も全て通る。
  手順は `.wip/mimoid-0236/compare.py` の初めに書いた。渡すファイルの組は、同じ場所の `closures.json` にある。
- A5: emet が mimoid の版を上げる PR で、emet の `tests/adr0118.rs` と `tests/adr0153.rs` が通る。
  Emet の型を使う `double` を `import Main qualified as M (double)` で取り込むと、今と同じ `Emet function … uses the Emet type …` の `E03006` になる。

A3 と A4 は手で動かす。
ほかの言語のフロントエンドは `import_one` を使わないので、その試験は受けいれ条件にしない。

## テスト設計

`languages/haskell/tests/adr0236.rs` に置く。
受けいれるか拒むかと文面は、フロントエンドが決めるので、ネイティブと wasm に分けて確かめない。

- `adr0236_i1_unknown_import_names_are_errors`
- `adr0236_i2_error_names_the_module_and_marks_library_modules`
- `adr0236_i3_type_items_do_not_import_constructors`
- `adr0236_i4_unknown_hidden_names_are_ignored`
- `adr0236_i5_valid_import_lists_are_unchanged`

## トレードオフ

### 使った所まで誤りを遅らせる

標準のモジュールの無い名前は import で通し、使った所で「mimoid が持たない名前」と示す案がある。
利点は、名前を取り込むだけで使わないファイルが止まらないことである。

しかし、この利点を受けるファイルは少ない。
持たない名前を本文で一つも使わないファイルは、golem、golem-layout、peg-hs には無く、157 パッケージでも 2331 個のうち 14 個だった。
14 個のうち 9 個は、クラス `Bits` をメソッドとともに `Data.Bits` から取り込む。
mimoid の `Data.Bits` はクラスを持たないので、メソッドを使うファイルは、この案でも通らない。

一方で、この案は、無い名前を値、構築子、型、クラスの四つの引きかたの全てに持ち回る。
綴りの誤りも、使うまで分からない。
得るものが少ないので採らない。

### GHC の名前の表で見分ける

GHC の公開の名前の表を持てば、綴りの誤りと、mimoid が持たない名前を見分けられる。
しかし、83 個の標準のモジュールの表を、GHC とパッケージの版に合わせて保つ必要がある。
違いは文面だけなので、`mimoid may not have it yet` で足りると判断した。

### 利用者のモジュールだけを誤りにする

標準のモジュールを今のまま黙って通せば、止まるファイルが無いことは確実である。
しかし、文脈に挙げた `import Data.List (nosuchname)` が直らない。
今通るファイルで止まるものは見つからなかったので、分けない。

### 通っていたプログラムが止まる

この ADR の後は、無い名前を取り込むプログラムと、`import M (T1)` のように構築子だけを書いたプログラムが止まる。
どちらも GHC が拒む書きかたか、mimoid が持たない名前の import である。
後のものは、その名前を一覧から除けば通る。

## 参考文献

- [Haskell 2010 Language Report, 5.3 Import Declarations](https://www.haskell.org/onlinereport/haskell2010/haskellch5.html)
- [GHC User's Guide 9.10.3: Using warnings, `-Wdodgy-imports`](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/using-warnings.html)
- [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md)
