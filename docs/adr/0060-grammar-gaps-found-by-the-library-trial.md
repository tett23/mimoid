# ADR 0060: ライブラリの検査で見つかった構文の不足を、5 言語の文法に足す

Status: accepted-pending

## 文脈

ライブラリの検査は、選んだ 60 個のライブラリ（[選んだライブラリの検査](../research/six-language-popular-library-compilation-trial.md)）の本体のパッケージを、同じ言語の依存のソースと一緒にコンパイルし、最初のエラーを記録する作業である。
2026-12-15 の検査では、51 個のうち 16 個が、構文解析のエラーで最初に止まった。
どれも、ファイルの全体が一つの構文エラーになり、位置は `1:1` で報告された。

この ADR は、止まったファイルを短くして、構文解析を通らない最小の構文を特定し、その構文を `languages/<言語>/grammar/*.hpeg` に足す。
足した構文の下ろしも決める。

## 調査した事項

止まったファイルの写しを、構文解析が通るまで削り、`mimoid-<言語> --dump-cst <ファイル>` が 0 で終わるかで判定した。
出現の数は、検査に使う全てのファイル（言語ごとの `.files` と `.lenient.files` の和集合）を Perl の正規表現で数えた目安である。

| 言語 | 通らない最小の構文 | 止まったライブラリ | 出現（ファイル） |
| --- | --- | --- | --- |
| Haskell | エクスポートの一覧の `module` の再エクスポート（`module M (a, module Data.Ix, b) where`） | miso、lens、servant、brick、reanimate（依存の array の `Data/Array.hs`） | 287 / 4,186 |
| F# | `else` の次の行の `if` の後に、同じ字下げの文が続く形 | FsCheck、Suave | 2 / 338 |
| F# | 括弧の中に空白を置いた能動パターンの名前（シグネチャの `val ( \|A\|B\| ) : ...` と、`let ( \|A\|B\| ) e = ...`） | FSharp.Data、FSharpPlus（依存の `ProvidedTypes.fsi`） | 3 / 338 |
| Idris 2 | `do` の中の `let` で束縛した関数の `where` | deptycheck、hedgehog（依存の `System/Random/Pure.idr`） | 2 / 947 |
| Koka | `with override` の後の効果の注釈 `<...>`（`with override<e>`）。`with` の文が、ハンドラーの式より先に一般の式を試し、`override` だけを式として読む（`Koka.hpeg` 339 行、422 行） | koka-community std | 1 / 255 |
| Koka | 括弧の中で、字下げの `try` の後に、字下げを戻した行の `fn(exn)` が続く形 | koka（`lib/std/time/timezone.kk`） | 1 / 255 |
| Scala 3 | 型の位置の `with`（`val x: A with B`、`type T = A with B`、`[T <: A with B]`） | cats、zio（依存の izumi-reflect） | 35 から 75 / 1,087 |
| Scala 3 | 括弧の中で、次の行から始まる引数の並び（`g(a,` の次の行の `h (b, c)` と `(d)`） | scalaz | 16 / 1,087 |

Scala 3 の 3 個のファイル（scalaz の `Tree.scala`、cats の `Priority.scala`、izumi-reflect の `collections/package.scala`）と、F# の 2 個のファイル（FsCheck の `Internals.Reflect.fs`、Suave の `TcpTransport.fs`）は、その構文だけを直すとファイルの全体が通ることを確かめた。
Haskell の `Data/Array.hs` は、`module Data.Ix,` の行を消すと全体が通ることを確かめた。
F# の `ProvidedTypes.fsi`、Idris 2 の `Pure.idr`、Koka の `test.kk` と `timezone.kk` は、直した後に通るかを確かめていない。

## 実装すること

### 文法

`languages/<言語>/grammar/*.hpeg` の各言語の文法に、次の構文を足す。

- Haskell: エクスポートの一覧の項目に `module` に続くモジュールの名前を足す。
- F#: `else` の後の改行と字下げのブロックが、`if` の式の後に同じ字下げの文を続けるときは、`else` の本体のブロックの文の並びとして読む。`if` の式だけが続くときは、今までどおり `elif` の枝（`FSharp.hpeg` 380 行の `ElifBranch`）として読む。
- F#: 能動パターンの名前で、括弧と `|` のあいだの空白を許す。`let` の定義と、シグネチャの `val` の両方に当てはめる。
- Idris 2: 局所の `let` の関数の節に、`where` のブロックを許す。
- Koka: `with` の文で、`override` か `named` で始まるものをハンドラーの式として先に読み、`override` の後の効果の注釈 `<...>` を許す。
- Koka: 括弧の中で、字下げのブロックの後に、字下げを戻した行から始まる後置のラムダ（`fn(...)`）を、同じ呼び出しの引数として読む。
- Scala 3: 型の文法に、`AnnotType {with AnnotType}` の複合型を、`&` の交差型と同じ段（`Scala3.hpeg` の `InfixType`）に足す。細別 `{ ... }` が続く形は、今の細別の規則で読む。
- Scala 3: 括弧の中では改行が式を区切らないので、改行の後の引数の並び `(...)` と `{...}` を、直前の式の適用の続きとして読む。

### 下ろし

足した構文は、次のように下ろす。

- Haskell の `module X` の再エクスポートは、モジュール `X` の公開の名前を、今のモジュールの公開の名前として持ち込む。記号は `X` のままにする。
- Scala 3 の型の位置の `with` は、型を下ろしに使わないので、`&` と同じく読み飛ばす。
- そのほかの構文は、今ある構文と同じ下ろしに読み替える（F# の `else` の本体のブロック、能動パターン、Idris 2 の局所の関数の `where`、Koka の名前付きのハンドラー、後置のラムダ、Scala 3 の引数の並び）。

## 実装しないこと

- 調査した事項の表に無い構文の不足。次の検査で見つかったものは、別の ADR にする。
- Haskell の C の前処理（`{-# LANGUAGE CPP #-}` と `#if`）。検査の最初のエラーにはならなかった。
- Scala 2 だけの構文（手続きの構文など）。

## 不変条件

- `I1`: 境界の表の各行のソースは、構文解析を通る。
- `I2`: 足した構文を使うプログラムは、同じ意味の今ある構文で書いたプログラムと同じ出力を出す。
- `I3`: 足した構文を使わないソースの構文木は変わらない。
- `I4`: 既存のテストのプログラムは、プログラムを変えずに同じ出力を出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| Haskell の `module M (f, module N) where import N` と、`N` の `g = 41 + 1`、ほかのモジュールの `import M` の後の `print g` | `42` | `I1`、`I2` |
| F# の `else` の次の行の `if y then h ()` と、同じ字下げの `k ()`（`h` は `"h"`、`k` は `"k"` を出す） | `y = true` なら `hk`、`y = false` なら `k` | `I1`、`I2` |
| F# の `let ( \|Even\|Odd\| ) n = ...` と `match 3 with Odd -> ...` | 空白の無い形と同じ出力 | `I1`、`I2` |
| F# のシグネチャのファイルの `val ( \|Even\|Odd\| ) : int -> Choice<unit, unit>` | 構文解析を通る | `I1` |
| F# の `else` の次の行の `if b then 1 else 2`（後に文が続かない） | 今と同じ `elif` の枝の構文木 | `I3` |
| Idris 2 の `do` の中の `let g x = h x where h y = y + 1` と `g 1` | `2` | `I1`、`I2` |
| Idris 2 の `do` の外の `let g x = h x where h y = y + 1 in g 1` | `2` | `I1`、`I2` |
| Koka の `with override<e>` のハンドラー | 効果の注釈の無い形と同じ出力 | `I1`、`I2` |
| Koka の括弧の中の字下げの `try` と、字下げを戻した `fn(exn)` | 中括弧で書いた形と同じ出力 | `I1`、`I2` |
| Scala 3 の `def f(x: A with B): Int` | `&` で書いた形と同じ出力 | `I1`、`I2` |
| Scala 3 の `val x: A with B`、`type T = A with B`、`[T <: A with B]` | `&` で書いた形と同じ出力 | `I1`、`I2` |
| Scala 3 の `g(a,` の次の行の `h (b, c)` と `(d)` | 一行で書いた形と同じ出力 | `I1`、`I2` |
| 既存のテストのソースの構文木 | 変更の前と同じ | `I3` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。
- `A3`: 選んだライブラリの検査を回し直し、調査した事項の表のライブラリで、止まったファイルが構文解析を通ったかを、`docs/research/` の新しい文書に記録する。

## テスト設計

各言語の `languages/<言語>/tests/` に、境界の表の行ごとに一つのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0060_i1_haskell_module_reexport_parses` のように、ADR の番号と不変条件の番号で始める。
`I3` は、既存の E2E のテストのソースの `--dump-cst` の出力を、変更の前に記録して比べる。
出力を確かめる行は、[ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md) のテストと同じく、ネイティブと Wasm の両方で動かす。
`A3` は手で動かして確かめる。

## トレードオフ

構文の不足を、見つかった順に一つずつ ADR にすると、検査を回すたびに ADR が増える。
この ADR は、一回の検査で見つかった不足をまとめて足す。
代わりに、5 言語の文法を一つの ADR で変えるので、実装は言語ごとに分ける。

Haskell の文法の変更は、[ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md) と [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の実装が `languages/haskell` を変えている途中と重なる。
変えるのは文法のファイルのエクスポートの一覧の規則と、下ろしの再エクスポートだけなので、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の実装の後に取り込む。

## 参考文献

- [ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md)
- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md)
- 検査の対象: 2026-12-15 の同じ言語の依存を含む検査（スクラッチの `manifest/` と `harness/w4.tsv`）
- 調べた版: tett23/mimoid `3bd3627` の `languages/<言語>/grammar/*.hpeg`
