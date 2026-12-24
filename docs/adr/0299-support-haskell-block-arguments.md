# ADR 0299: Haskell の `BlockArguments` に対応する

Status: proposed {"depends":["docs/adr/0189-tell-the-haskell-frontend-which-extensions-are-on.md"]}

## 文脈

`BlockArguments` は、`do`、`case`、`if`、`let`、ラムダを、括弧も `$` も付けずに関数の引数に書けるようにする GHC の拡張である。
mimoid は、[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) の表で「宣言は受け付け、使うとエラーにする」に置いている。
対応すると決めた ADR は無い。

golem をそのまま動かすには、この拡張が要る。
golem-layout が使う toml-parser 2.0.2.0 は、`toml-parser.cabal:30` で全てのモジュールにこの拡張を付ける。
実際に使うのは、`Toml`、`Toml.Semantics`、`Toml.Pretty`、`Toml.Syntax.ParserUtils`、`Toml.Schema.ParseTable`、`Toml.Schema.Generic.FromValue` の六つである。
golem `19774840` の golem-layout の `src` には、44 個のモジュールがある。
そのうち 17 個が、この六つのどれかに依存する。
golem の中と toml-parser の依存先も数えると、要る 114 個のモジュールのうち 40 個が、六つのどれかであるか、どれかに依存する。
この 40 個は、採択済みの ADR を全て実装しても通らない。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で、GHC 9.10.3 と、mimoid の `de700abd`（PR 216）に [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の 13 節と 14 節を載せたものを使って行った。

### 今の mimoid

次のプログラムは、GHC では `[1,2]` を書き、mimoid では構文の誤りになる。

```haskell
{-# LANGUAGE BlockArguments, LambdaCase #-}
module Main where
main :: IO ()
main = print (fmap \case { 0 -> 1; n -> n } [0 :: Int, 2])
```

mimoid の誤りの文面は、有効だが構文に対応していない拡張の一覧に `BlockArguments` を挙げる。

式の構文は、`languages/haskell/grammar/Haskell.hpeg` の `AppExpr` が決めている。
`AppExpr` は、`CaseExpr`、`DoExpr`、`LetExpr`、`IfExpr`、`LamExpr` のどれか一つか、`SimpleExpr` を並べたものである。
この五つを、以下ではブロックと呼ぶ。
今は、ブロックを引数にも、引数を受け取る関数にもできない。

`DoStmt` は、`パターン <- 式` を先に試し、当たらなければ式として読み直す。
パターンの位置は、`AppExpr` の引数 `p` が 1 であることで見分ける。

### GHC の振る舞い

GHC で次の式を動かした。

| 式 | GHC の結果 |
| --- | --- |
| `for_ [1, 2] \i -> print i` | `1`、`2` |
| `ap2 do (+ 1)`、次の行に `do (* 2)`、`(5 :: Int)`（`ap2 f g x = f (g x)`） | `11` |
| `id case Just 3 of { Just k -> k + 1; Nothing -> 0 }` | `4` |
| `id let y = 4 in y + 1` | `5` |
| `id if \| False -> 1 \| otherwise -> 7` | `7` |
| `do { (+ 1) } 3` | `4` |
| `negate if True then 1 else 2` | `-1` |
| `1 + id do 2 * 3` | `7` |
| `g \case`、字下げした二つの枝、その下の行に `$ 0` | 枝の後の `$` は、`g \case …` の全体に掛かる |
| `mapM_ print do`、字下げした次の行に `[1]` | `1` |

拡張が無いとき、GHC は五つのブロックのどれも `Unexpected do block in function application` の形の誤りにする。
パターンの中のブロックは、拡張があっても誤りにする。
誤りの番号はブロックの種類で違い、`do` では `GHC-06446` である。

## 実装すること

### 1. 構文

`AppExpr` を、ブロックか `SimpleExpr` で始まり、型引数、`SimpleExpr`、ブロックが続く並びにする。
ブロックを並びに入れるのは、式の位置（`p` が 0）だけとする。
パターンの位置では、今の構文のままにする。

ラムダ、`let`、`if` の本体は、今と同じく、できるだけ長く読む。
`f \x -> g x y` は `f (\x -> g x y)` であり、`f` の引数は一つである。
`do`、`case`、`\case`、`\cases` は、レイアウトの決まりでブロックが閉じた所で終わり、その後に次の引数を書ける。

### 2. 括弧の形への書き直し

`normalize.rs` が、並びの中のブロックを、同じブロックを括弧で囲んだ `SimpleExpr` に直す。
`f do x` と `f (do x)` は、この後では同じ構文木になる。
推論と下ろしは変えない。
ブロック一つだけの、引数の無い `AppExpr` は、今の形のまま残す。

囲んだ節の位置は、元のブロックの位置とする。
誤りの位置が、括弧の無いソースと合うようにするためである。

### 3. 拡張の表

[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) の表の `BlockArguments` を、「使うとエラーにする」から「指定に関わらず構文を読む」に移す。
このため、拡張を付けていないソースのブロックの引数も受け付ける。
`LambdaCase` など、ほかの構文の拡張と同じ扱いである。

`docs/specifications.md` の拡張の表も、同じコミットで直す。

## 実装しないこと

- 拡張が無いときの誤り。
  0189 が、構文だけの拡張は指定に関わらず読むと決めている。
- `Arrows` の `proc` をブロックの引数にすること。
  mimoid は `Arrows` に対応しない。
- `QualifiedDo` の `M.do` と、`RecursiveDo` の `mdo`。
  mimoid は二つの拡張に対応しない。

## 型とデータ構造

`Haskell.hpeg` の `AppExpr` を、次の形に変える。
`BlockExpr` は、ブロックの五つの規則を選ぶだけの規則である。

```text
AppExpr   <- BlockExpr(i) (&{ p == 0 } Cont(i) AppArg(i, p))*
           / SimpleExpr(p) (Cont(i) AppArg(i, p))*
AppArg    <- TypeArg / &{ p == 0 } BlockExpr(i) / SimpleExpr(p)
BlockExpr <- CaseExpr(i) / DoExpr(i) / LetExpr(i) / IfExpr(i) / LamExpr(i)
```

`AppArg` と `BlockExpr` は `%inline` とし、構文木に節を残さない。
このため、ブロックの引数を含まないソースの構文木は変わらない。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- `I1`: ブロックを引数に書いた式は、そのブロックを括弧で囲んだ式と、同じ結果になる。
- `I2`: ブロックを関数の位置に書いて引数を渡した式は、そのブロックを括弧で囲んだ式と、同じ結果になる。
- `I3`: ブロックの引数を含まないソースの構文木は、この変更の前と同じである。
- `I4`: パターンの中のブロックは誤りになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `id do 3` | `3` | I1 |
| ブロックの引数を二つ続ける（`ap2 do … do … 5`） | `11` | I1 |
| `\case` の枝を字下げで書き、次の行に演算子が続く | 演算子は適用の全体に掛かる | I1 |
| ラムダの後に、さらに項が続く（`f \x -> g x y`） | 項はラムダの本体に入る | I1 |
| `do { (+ 1) } 3` | `4` | I2 |
| 引数の無い `do` だけの式 | 今と同じ構文木 | I3 |
| `f (T do 1) = 2` | 誤り | I4 |

## 受けいれ条件

- `A1`: 「GHC の振る舞い」の表の全ての式で、出力が GHC 9.10.3 と一致する。
- `A2`: toml-parser 2.0.2.0 の、拡張を使う六つのモジュールが、構文の誤りにならない。
- `A3`: `when True do` を 24 段に重ねたソースを読む時間が、同じ段数を `when True $ do` で書いたソースの 2 倍を超えない。
- `A4`: 作り直した基本ライブラリの構文木（`.cst`）の節の並びは、変更の前と同じである。
  ファイルには文法のハッシュと、文法の規則の順で決まる節の種類の番号が入るので、バイト列は変わる。

## テスト設計

- `adr0299_i1_a1_block_arguments_match_parenthesized` と `adr0299_i2_a1_applied_blocks_match_parenthesized` は、表の式と、括弧を付けた式の両方を動かして、出力を比べる。
  期待値は GHC 9.10.3 の出力なので、A1 も同じ試験で確かめる。
- I3 と A4 は、作り直す前と後の `.cst` を、節の種類の番号を名前に直して比べる。変更の前の木が要るので、実装のときに一度だけ行い、結果を PR に書く。
  その後は、`.cst` がソースと合うことを確かめる今の試験 `adr0197_i10_trees_match_the_sources` が守る。
- `adr0299_i4_block_in_a_pattern_is_an_error` は、パターンの中のブロックが誤りになることを確かめる。
- `adr0299_a2_toml_parser_forms_parse` は、六つのモジュールが使う形を写したソースを読む。
  形は、`fmap $ fmap \case`、行を変えた `\case` を最後の引数にする形、`column \i ->` の次の行に `pageWidth \case` が続く形、`P \ctx str k -> m ctx str \ctx' str' x -> …` のように入れ子にする形、`for_ (…) \(k, (a, _)) ->` の形、行を変えた `case … of` を `printf` の最後の引数にする形である。
- `adr0299_a3_nested_blocks_parse_in_linear_time` は、二つのソースを読む時間の比を測る。

## トレードオフ

ブロックを型検査の側で扱わず、括弧の形に直すことにした。
推論と下ろしの両方に新しい場合を足さずに済み、括弧を付けた式と結果が違うことも起きない。
代わりに、誤りの文面に出る式には、ソースに無い括弧が付く。

パターンの位置では、引数のブロックを読まない。
`DoStmt` は同じ文をパターンと式の二通りで読むので、パターンの側でもブロックの中まで読むと、入れ子の段ごとに読む量が倍になりうる（推測）。
A3 は、これが起きないことを確かめる。

拡張が無いソースのブロックの引数も受け付けるので、GHC が拒むソースが mimoid では通る。
0189 の決まりに揃えることを優先した。

## 参考文献

- GHC User's Guide 9.10, "More liberal syntax for function arguments", https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/block_arguments.html （この調査では取得していない。振る舞いは、手元の GHC 9.10.3 で確かめた）
- toml-parser 2.0.2.0, `toml-parser.cabal:30`、`src/Toml.hs:147-148`、`src/Toml/Semantics.hs:116-117,176`、`src/Toml/Syntax/ParserUtils.hs:57,61,66`、`src/Toml/Schema/ParseTable.hs:70`、`src/Toml/Schema/Generic/FromValue.hs:121`
