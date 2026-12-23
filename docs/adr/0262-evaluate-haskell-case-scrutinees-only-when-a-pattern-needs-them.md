# ADR 0262: Haskell の `case` は、パターンが要るときにだけ値を求める

Status: accepted-pending

## 文脈

次の Haskell の式は、GHC では `1` になる。
mimoid では、`undefined` の例外になる。

```haskell
case undefined of { _ -> 1 }
```

[Haskell 2010 の言語仕様](https://www.haskell.org/onlinereport/haskell2010/haskellch3.html)の 3.17.2 節は、`_` と変数の照合がいつも成功すると定める。
照合する値を求めるのは、構築子やリテラルのパターンである。
mimoid は、パターンを見ずに、`case` の対象を先に求める。

`_` と変数のパターンの扱いは、関数の引数、ラムダ、`let`、`where` では、mimoid も GHC と同じである。
違うのは、`case` だけである。

この誤りを直すことは、採択済みの二つの ADR にも要る。
[ADR 0186](0186-erase-haskell-newtype-constructors.md) は、`case error "x" of N _ -> 1`（`N` は `newtype` の構築子）が `1` になると決めている。
[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) は、遅延パターン `~p` の照合が値を求めずに成功すると決めている。
どちらも、`_` と変数のパターンのときに、`case` が値を先に求めるかは決めていない。
この ADR は、`case` が対象を求める条件を、全てのパターンについて決める。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
GHC は 9.10.3 である。
行番号は、mimoid main の `670035b` の `languages/haskell/src/lower.rs` のものである。
mimoid の実行には、`eed9f81` のビルドを使った。
`lower.rs` は、二つの版で同じである。

この ADR では、`case e of …` の `e` を「対象」と呼ぶ。
最初の枝のパターンから括弧を除いたものを「最初のパターン」と呼ぶ。

### GHC と mimoid の違い

どの行も、両方で動かした。
`u` は、`undefined :: Int` を値に持つ最上位の名前である。

`case` で結果が違うのは、次の形である。
mimoid は、どれも例外になった。

| 式 | GHC |
| --- | --- |
| `case u of { _ -> 1 }`、`case u of { (_) -> 1 }` | `1` |
| `case u of { x -> 1 }`、`case u of { x@_ -> 1 }` | `1` |
| `case error "a" of { _ -> 1 }` | `1` |
| `case u of { _ \| True -> 1 }` | `1` |
| `case u of { x -> y where y = 1 }` | `1` |
| `f y = case u of { _ -> z } where z = y + 1` の `f 3` | `4` |
| `case (let q = u in q + 1) of { _ -> 1 }`、`case (if undefined then u else 1) of { _ -> 1 }` | `1` |
| `case (case u of { 0 -> 1; _ -> 2 }) of { _ -> 1 }` | `1` |
| `case seq u 1 of { _ -> 1 }` | `1` |
| 関数の型の `undefined` と `f -> 1`、`String` の `undefined` と `s -> 1` | `1` |
| `case u of { (x :: Int) -> 1 }` | `1` |
| `case u of { (const 5 -> x) -> x }`（ビューパターン） | `5` |
| `case u of { Any -> 1; _ -> 2 }`（`pattern Any <- _`） | `1` |
| `case (undefined :: T) of { 3 -> 1; _ -> 2 }`（`T` の `==` は、引数を見ずに `True` を返す） | `1` |
| `case (undefined :: N) of { N _ -> 1 }`（`newtype N = N Int`） | `1` |
| `main` の中の `case (undefined :: Int) of { _ -> putStrLn "ok" }` | `ok` |

次の形は、GHC と mimoid で同じだった。

| 形 | 結果 |
| --- | --- |
| `case u of { !_ -> 1 }`、`case u of { !x -> 1 }` | 例外 |
| `case u of { x -> x }` | 例外 |
| `data` の構築子 `D _`、組 `(_, _)`、数のリテラルが最初の枝にある | 例外 |
| `case (u, 2) of { (_, y) -> y }` | `2` |
| `case (u, 2) of { (!_, y) -> y }` | 例外 |
| `case u of { x \| x > 0 -> 1; _ -> 2 }` | 例外 |
| `case undefined of { m \| False -> 1; Just _ -> 2; Nothing -> 3 }` | 例外。二つ目の枝が値を求める |
| 引数を持たない型の `case error "forced" of {}` | 例外 |
| `Int#` を返す関数の呼び出しが例外を投げるときの、`x -> 1` と `_ -> 1` | 例外 |
| `let` と `where` の `_ = u`、`let` の `x = u` と `(p, q) = undefined` | 値を求めない |
| `let` と `where` の `!x = u`、`let` の `!_ = u` | 例外 |
| 関数とラムダの `_`、`x` | 値を求めない |
| 関数とラムダの `!x` | 例外 |
| 関数の引数の、上の表と同じビューパターン、パターンシノニム、`T` のリテラル | GHC と同じ値 |
| 対象が、引数か、`let`、`where`、パターンで束縛した変数である `case x of { _ -> 1 }` | `1` |

遅延パターンは、今の mimoid では構文の誤りになるので、GHC だけで動かした。
`case u of { ~x -> 1 }` と `case undefined of { ~(a, b) -> 1 }` は `1`、`case undefined of { ~(a, b) -> a }` は例外だった。

### 原因

`case_expr`（3717 行）は、対象が変数でなければ、`Ok(let_strict(s, force(se), body?))`（3731 行）を作る。
この式は、枝を見る前に対象を求める。
対象が局所の変数のときだけは、変数をそのまま照合に渡す。
そのため、上の表のとおり、変数を対象にすると GHC と同じ結果になる。

照合の処理（`pat`、4398 行）は、すでに要るときにだけ値を求める。
`Wild` と `Var` は何も求めず、`Con` は求めてから分ける。
関数の引数は、この処理を使うので、GHC と同じ結果になる。

[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) を実装する枝（`139629b`）は、`case_expr` に `is_lazy_alt` を足し、最初のパターンが `~p` のときだけ対象を遅らせる。
`_` と変数は、その枝でも先に求める。

### 当たるプログラム

最初のパターンが変数か `_` の `case` を、正規表現で数えた。
対象の中に別の `case` があるものは、数えていない。

| ソース | `case` の数 | 当たる数 |
| --- | ---: | ---: |
| mimoid の標準ライブラリ（`languages/haskell/lib`、`670035b`） | 256 | 1 |
| peg-hs（`758ba17`） | 1,966 | 13 |
| golem（`8f3261ab1`） | 10,677 | 71 |

この数え方は、文字列の中や枝の書き方を取り違えることがあり、目安である。
golem の 71 個のうち、先頭の 40 個を読むと、多くは `case () of _ | 条件 -> …` か、`case T.strip t of s | 条件 -> …` の形である。
どちらも、すぐ後のガードで値を使うか、対象が値そのものである。

peg-hs の 13 個のうち 8 個は、`case writeArray# arr i x s of s' -> …` のように、対象の型が `State#` である。
この形は、対象を先に求めなければ、書き込みの順序が変わる。

## 実装すること

### 対象を求める条件

`case` は、次のどれかのときに、枝を見る前に対象を求める。
ほかのときは、対象を遅らせ、パターンの照合に渡す。

1. 対象の型が、持ち上げられていない型である。`State#`、`Int#`、`Word#`、`Addr#`、`MutableArray#` のように名前が `#` で終わる型と、非ボックスの組と和である。
2. 最初のパターンが、必ず対象を求める。
3. 枝が一つも無い。

「必ず対象を求める」パターンは、次のとおりである。

| 最初のパターン | 対象を求めるか |
| --- | --- |
| `data` の構築子、組、リスト、`()` | 求める |
| 文字のリテラルと、`Prelude` の数の型と `String` のリテラル | 求める |
| `!p` | 求める |
| `x@p`、`p :: T` | `p` に従う |
| `newtype` の構築子 `N p` | [ADR 0186](0186-erase-haskell-newtype-constructors.md) の実装の前は、求める。後は `p` に従う |
| `_`、変数、`~p` | 求めない |
| ビューパターン、パターンシノニム | 求めない。中の関数か、続くパターンが求める |
| 上に無い型の数と文字列のリテラル | 求めない。その型の `==` が求める |

2 は、速さのための規則である。
最初の照合が必ず対象を求めるなら、先に求めても結果は変わらず、サンクを作らずに済む。

対象を遅らせたときも、値を求めるのは高々 1 回とする。
二つ目から後の枝のパターンは、関数の引数と同じく、照合の処理が必要なときに求める。

[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の `Strict` の下では、最も外側のパターンに `!` があるものとして、上の表を使う。
`~p` は、[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) のとおり、`Strict` が無いときの `p` として扱う。

### 下ろし

`case_expr` は、対象を先に求めないとき、`delay_var`（2326 行）で対象を変数にし、`case_alts` に渡す。
`delay_var` は、純粋な数の演算のように、先に計算しても安全な式を、これまでどおり先に計算する。

持ち上げられていない型かどうかは、型検査が記録した対象の型で決める。
今の `is_unlifted_ty`（194 行）は、`State#`、`Int#`、`Word#`、非ボックスの組と和だけを見る。
名前が `#` で終わる全ての型を見るように変える。
変数が対象のときも、今と同じく、変数をそのまま渡す。

[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の実装が先に入っていれば、`is_lazy_alt` を、この規則に置き換える。

### ほかの ADR との関係

| ADR | 扱い |
| --- | --- |
| [ADR 0130](0130-force-unboxed-tuple-sum-scrutinees.md) | 変えない。非ボックスの組と和の対象は、条件 1 で先に求める |
| [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の `Strict` | 変えない。上のとおり、この規則の前に `!` を足す |
| [ADR 0186](0186-erase-haskell-newtype-constructors.md) の I2 | 変えない。`case error "x" of N _ -> 1` が `1` になるには、この ADR も要る |
| [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の遅延パターン | 変えない。`case` の最初のパターンが `~p` のときの扱いを、この規則に含める |

どの ADR とも、どちらを先に実装してもよい。

### 仕様書

`docs/specifications.md` の Haskell の節に、`case` が対象を求める条件を足す。

## 実装しないこと

- `let` と `where` の `(I# x) = v` を先に求めること。[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) が決めている。
- `newtype` のパターンが、関数の引数で値を求める誤り。[ADR 0186](0186-erase-haskell-newtype-constructors.md) が直す。
- 捕まえない例外の文面と終了コード。[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) が決めている。
- 遅らせた対象を、最適化で先に求める形に戻すこと。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 持ち上げられた型の対象は、パターンの照合か、枝の式が使うときにだけ求める。
- I2: 対象を求めるのは、高々 1 回である。
- I3: 持ち上げられていない型の対象は、枝の式より先に、必ず 1 回求める。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「GHC と mimoid の違い」の一つ目の表の、`newtype` の行を除く全ての行 | GHC の列の値 | I1 |
| `case (undefined :: N) of { N _ -> 1 }`（0186 の後） | `1` | I1 |
| `case u of { ~x -> 1 }`、`case undefined of { ~(a, b) -> 1 }`（0223 の後） | `1` | I1 |
| 二つ目の表の全ての行 | 結果の列のとおり | I1, I3 |
| 求めた回数を `unsafePerformIO` で数え、`3` を返す式を対象にした `case … of { x \| x > 5 -> x; y -> y + 10 }` | 値は `13`、回数は 1 | I2 |
| 同じ式を対象にした `case … of { _ -> 1 }` | 値は `1`、回数は 0（今の mimoid は 1） | I1, I2 |
| 配列の同じ場所に、`case writeArray# m 0# 7 s1 of { s2 -> … }` の形で `7`、`9` の順に書いて読む | `9` | I3 |
| `Int#` を返す関数の呼び出しが例外を投げるときの `_ -> 1` | 例外 | I3 |

## 受けいれ条件

- A1: 新しい試験が、CI の macOS と Linux で通る。
- A2: Haskell の今ある試験が、期待値を変えずに通る。
- A3: [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) と [ADR 0175](0175-make-haskell-integer-exact.md) のベンチマークの記録（`docs/benchmarks/`）のプログラムで、命令の数が、変更の前から 1 % を超えて増えない。実装のときに一度測り、結果をプルリクエストに書く。

## テスト設計

`languages/haskell/tests/adr0262.rs` に置く。
期待する値は、GHC 9.10.3 で動かした結果を使う。

- `adr0262_i1_case_forces_only_when_needed`: 二つの表の行。どの行も、`try` と `evaluate` で、値か例外かを表示する。一つのプログラムにまとめて動かす。
- `adr0262_i2_scrutinee_runs_once`: 回数を数える二つの行。
- `adr0262_i3_unlifted_scrutinees`: `writeArray#` と `Int#` の行。

`newtype` の行は 0186 の後に、`~p` の行は 0223 の後に足す。

## トレードオフ

- 最初のパターンが変数か `_` で、値を使う `case` は、対象のサンクを作る。関数の引数に式を渡すときと同じ費用である。当たる `case` は、golem で 0.7 %、peg-hs で `State#` を除いて 0.3 % である。速さへの影響は、試作を作っていないので未計測である。
- 今の誤りに頼って、`case e of _ -> …` で `e` を先に求めさせるプログラムは、動きが変わる。GHC では、元から先に求めない。標準ライブラリの当たる 1 個（`Data/ByteString/Char8.hs:109`）は、すぐ後のガードで値を使う。

選ばなかった案は、次のとおりである。

- 最初のパターンが `_` のときだけ直す案。変数、ビューパターン、パターンシノニム、利用者の数の型のリテラルに、同じ誤りが残る。
- いつも対象を遅らせる案。規則は一つになるが、構築子で分ける普通の `case` が、全てサンクを作る。
- 遅らせずに、対象の例外を捕まえて捨てる案。終わらない計算を止められない。

## 参考文献

- [Haskell 2010 Language Report, 3.17.2 Informal Semantics of Pattern Matching](https://www.haskell.org/onlinereport/haskell2010/haskellch3.html)
- [ADR 0130](0130-force-unboxed-tuple-sum-scrutinees.md)
- [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)
- [ADR 0175](0175-make-haskell-integer-exact.md)
- [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)
- [ADR 0186](0186-erase-haskell-newtype-constructors.md)
- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)
- [ADR 0223: Haskell 2010 の遅延パターン、中置の構築子、残りのパターンの構文を読む](0223-read-the-rest-of-haskell-2010-patterns.md)
