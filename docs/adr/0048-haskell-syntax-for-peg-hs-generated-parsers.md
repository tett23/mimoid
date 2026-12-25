# ADR 0048: Haskell のフロントエンドで、peg-hs が生成するパーサーと peg-runtime の構文を読む

Status: superseded [{"part":"受けいれ条件 A1 と A2 の、確かめに使う peg-hs の版","by":["docs/adr/0320-check-haskell-against-the-pinned-peg-hs.md"],"kind":"replace"}]

## 文脈

Emet は、peg-hs が文法から生成した Haskell のパーサーを mimoid でコンパイルして組み込むと決めた（[Emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)）。
peg-hs の側の手順は [peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md) が決め、Haskell のフロントエンド（`mimoid-hs`）で、生成したモジュールと peg-runtime を一つの MCOR にする。
リポジトリの持ち主は、今の mimoid が足りなくてもこの経路を使い、実際に使う経路で mimoid を磨くと決めた。

今の `mimoid-hs` は、生成したパーサーも peg-runtime も構文エラーで読めない。
エラーの範囲はファイルの全体で、1 行 1 列で報告されるので、どの構文が原因かはエラーからは分からない。
この ADR は、二つのソースを読むのに足りない構文を特定し、フロントエンドの文法と下ろし（lowering）に足す。
意味の側で足りないもの（標準のライブラリ）は [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) で、ホストからの呼び出しは [ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) で扱う。

## 調査した事項

調べたのは mimoid `b620a21008682af91256ec03840c0c4cfae5c5f0` の `languages/haskell` で、`cargo build --release` で作った `mimoid-hs` を使った。
入力は、peg-hs `6643a4119444992d3e0ea0818041db06abeb0fe6` の `peg-hs gen` が Emet の文法から作ったモジュール（9,385 行）と、同じ版の peg-runtime の `Peg/Runtime/Internal.hs`（1,259 行）である。

### 構文エラーの原因の切り分け

二つのソースを空行で区切った塊に分け、塊ごとに `module Main where` と `main = print 1` で包んで `mimoid-hs` に渡した。
生成したパーサーは 974 個、`Internal.hs` は 119 個の塊になった。
構文エラーになった塊から構文を一つずつ取り出し、数行のプログラムで確かめた。
結果は次のとおりである（「構文エラー」は `haskell: syntax error` で失敗したもの）。

| 構文 | 数行のプログラムの例 | 結果 | 出る場所 |
| --- | --- | --- | --- |
| `deriving` のない `data` と `newtype` の後に宣言が続く | `data S = S Int` の次の行に `main = print 1` | 構文エラー | `Internal.hs` |
| `deriving` の修飾されたクラス名 | `newtype T = T Int deriving (P.Eq)` | 構文エラー | 生成したパーサー（197 箇所） |
| 修飾された演算子 | `f = (P.negate P.. P.negate)` | 構文エラー | 生成したパーサー（`PegPrelude..` 222 箇所、`PegPrelude.<*>` 412 箇所、`PegPrelude.==` 197 箇所、`PegPrelude.<$>` 1 箇所） |
| 正格なフィールド | `data P = P !Int deriving Eq` | 構文エラー | `Internal.hs` |
| ランク N の型 | `f :: (forall s. s -> s) -> Int` | 構文エラー | `Internal.hs` |
| レコードの構築、更新、パターン | `C {x = 1, y = 2}`、`d { x = 3 }`、`f C {x = n} = n` | 構文エラー | `Internal.hs` |
| as パターン | `f a@(Just x) = a` | 構文エラー | `Internal.hs` |

一つ目の原因は文法にある。
`ConDef` は構築子の引数を `ArgType*` で読み（`languages/haskell/grammar/Haskell.hpeg` の 118 行）、`ArgType` は字下げを確かめない（180 行）。
そのため、`deriving` も次の宣言の字下げも区切りにならず、次の行の `main` を型変数として読んでしまう。
`deriving` で終わる宣言は、`deriving` の語で `ArgType*` が止まるので読める。

二つ目は、`Deriving` が `ConId` だけを受け取り、修飾された名前（`QConId`）を受け取らないことによる（137 行）。
三つ目は、演算子の字句（`OperatorTok`、340 行）に修飾の形が無いことによる。
残りの四つの構文は、文法に規則が無い。

次の構文は、数行のプログラムで構文エラーにならなかった。
修飾された `import`、名前の `'`、`T(..)` の書き出し、タプルの `let` のパターン、波括弧と `;` の `do`、`\case`、複数行の型の宣言、`Ord k =>` の文脈、ガード、型変数を頭に持つ型の適用（`m (store s)`）、`where`、`if` である。

### 構文の後に残るもの

生成したパーサーの修飾されたクラス名と演算子を、修飾を外す置き換えで書き直すと、`mimoid-hs --emit mcor` は生成したパーサーだけを入力にして 0 で終わり、2,833,089 バイトの MCOR を書いた。
このとき peg-runtime は入力に入れていないので、この MCOR が正しく動くかは確かめていない。

`do` の中のパターンの束縛は、構文は通るが下ろしで失敗する。
`do { (a, b) <- return (1, 2); print a }` は `unbound variable 'a'` で失敗した。
`do` の文は `PatBindStmt` で左辺を式として読み（229 行から 230 行）、下ろしが変数の他のパターンを束縛しない。
生成したパーサーは `(_, peg'k0) <- ...` の形を全ての規則で使う。

## 実装すること

### 文法

`languages/haskell/grammar/Haskell.hpeg` に次を足す。

1. 構築子の引数を、宣言の行の字下げより深い位置だけで読む。
   `ArgType*` を `(Cont(i) ArgType)*` にし、`ConDef` に字下げの引数を渡す。
2. `Deriving` のクラス名に `QConId` を受け取る。
3. 修飾された演算子（`M.op`、`M..` を含む）を、演算子の字句として読む。
   区間 `(M.op)` と中置の両方で使える。
4. 正格なフィールド `!T` を、構築子の引数とレコードのフィールドの型で読む。
5. `forall` を、型の中の量化として読む。
6. レコードの構築 `C { f = e, ... }`、更新 `e { f = e', ... }`、パターン `C { f = p, ... }` を読む。
7. as パターン `v@p` を読む。

### 下ろし

文法で読めるようにした構文を、次のように下ろす。

- 正格なフィールドは、構築のときに引数を評価してから包む。
  今の下ろしで引数がすでに評価されるなら、印を捨てるだけにする。
- `forall` は構文木に残し、型の扱いは [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の型の推論に任せる。
- 修飾された演算子は、修飾した関数の名前と同じ規則で、修飾の先のモジュールの名前に解決する。
- レコードの構築は、フィールドを宣言の順に並べた構築子の適用にする。
  更新は、元の値を分解して、指定したフィールドだけを差し替えた構築子の適用にする。
  パターンは、指定したフィールドの位置のパターンで、他を `_` にした構築子のパターンにする。
- as パターンは、照合した値を変数に束縛したうえで、内側のパターンを照合する。
- `do` の中の `p <- e` は、変数の他のパターン（タプル、構築子、`_`）を、`>>=` に渡す照合の関数に下ろす。
  照合に失敗したときは、実行時のエラーで止める。
  どの `Monad` のインスタンスの `>>=` に渡すかは、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の型の推論で決める。
  そのため、利用者が定義した `Monad` の上の `I4` は、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の実装の後に満たす。

## 実装しないこと

- 型の推論と型クラスの解決は、この ADR では足さない。[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) で足す。
- 言語拡張の全体には手を付けない。peg-hs の二つのソースが使う構文だけを足す。
- `do` の中のパターンの照合の失敗を `MonadFail` に回すことはしない。
- 標準のライブラリ（`fmap`、`Data.STRef` など）は [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) で扱う。

## 不変条件

- `I1`: 調査の表の 7 種類の構文を含むプログラムは、構文エラーにならない。
- `I2`: 構築子の引数は、宣言の行の字下げより深い位置だけで読む。
  宣言の行と同じか浅い字下げの次の行は、次の宣言として読む。
- `I3`: レコードの構築、更新、パターンの値は、同じ構築子を位置で書いたときと同じである。
- `I4`: `do` の中のタプル、構築子、`_` のパターンの束縛は、照合した値を変数に束縛する。
  照合に失敗したときは、実行時のエラーで止まる。
- `I5`: 既存の Haskell の e2e テストの結果は変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `data S = S Int` の次の行に `main = print 1` | 構文エラーにならず、`1` を出す | I1, I2 |
| `data S = S Int` の次の行に字下げした `Int` | 構築子の二つ目の引数として読む | I2 |
| `newtype T = T Int deriving (P.Eq)` | 構文エラーにならない | I1 |
| `f = (P.negate P.. P.negate)`、`print (f 1)` | `1` を出す | I1 |
| `data P = P !Int deriving Eq` | 構文エラーにならない | I1 |
| `f :: (forall s. s -> s) -> Int` | 構文エラーにならない | I1 |
| `C {x = 1, y = 2}` と `C 1 2` | 同じ値 | I1, I3 |
| `(C 1 2) { y = 5 }` と `C 1 5` | 同じ値 | I3 |
| `f a@(Just x) = a` | 照合した値をそのまま返す | I1 |
| `do { (a, b) <- return (1, 2); print a }` | `1` を出す | I4 |
| `do { (_, b) <- return (1, 2); print b }` | `2` を出す | I4 |
| `do { Just n <- return (Just 3); print n }` | `3` を出す | I4 |
| `do { Just n <- return Nothing; print n }` | 実行時のエラーで止まる | I4 |
| 利用者が定義した `Monad` の上の `(a, b) <- ...` | [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の境界の表の行 | I4 |
| `languages/haskell/tests/` の既存の e2e | 前と同じ出力 | I5 |

## 受けいれ条件

- `A1`: peg-hs `6643a41` の `peg-hs gen` が Emet の文法から作ったモジュールが、修飾を外す置き換えなしで、構文エラーにならない。
- `A2`: 同じ版の peg-runtime の `Peg/Runtime/Internal.hs` が、構文エラーにならない。下ろしの段の失敗（[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の標準のライブラリの不足）は、この条件に含めない。

## テスト設計

先に境界の表の各行を `languages/haskell/tests/e2e.rs` のテスト（`adr0048_i1_...`、`adr0048_i2_...` のように不変条件の番号を名前に入れる）として書き、未実装のときに失敗することを確かめる。
`adr0048_i5_...` は既存の e2e をそのまま走らせる。
A1 と A2 は、二つのソースを `tests/fixtures/` に置く代わりに、peg-hs の版と生成の手順を書いたシェルの手順で確かめ、結果を記録する。
生成したパーサーは 399,308 バイトあり、取り込むかはテストの作りの段で決める。

## トレードオフ

二つのソースの側を書き換えて、今の `mimoid-hs` が読める構文に寄せる道もある。
調査では、修飾を外す置き換えで生成したパーサーが構文を通った。
しかし、持ち主は実際に使う経路で mimoid を磨くと決めたので、ソースの側は変えず、フロントエンドを広げる。
peg-hs の側で GHC に固有のモジュールを減らす変更（[peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md)）は、この ADR と別に進む。

構文エラーの範囲がファイルの全体になり、原因の位置が分からないことも、切り分けを遅くした。
エラーの位置を最も遠くまで読めた位置にする変更は、この ADR では行わない。

## 参考文献

- [Emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)
- [peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md)
- [Emet の調査の文書: peg-hs に切り替えた後の LSP didChange の遅さ](https://github.com/tett23/emet/blob/main/docs/research/2026-12-14-lsp-didchange-after-peg-hs.md)
- mimoid `b620a21`、`languages/haskell/grammar/Haskell.hpeg`（118、137、180、229 から 230、340 行）
