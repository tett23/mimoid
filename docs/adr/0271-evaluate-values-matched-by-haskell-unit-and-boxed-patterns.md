# ADR 0271: Haskell の `()` と `I# x` のパターンで、値を求める

Status: accepted-pending

## 文脈

次の Haskell の式は、GHC では例外になる。
mimoid では `1` になる。

```haskell
g :: () -> Int
g () = 1

main = print (g undefined)
```

[Haskell 2010 の言語仕様](https://www.haskell.org/onlinereport/haskell2010/haskellch3.html)の 3.17.2 節では、構築子のパターンの照合が、値を求める。
`()` も構築子である。
`Int` の構築子 `I#` を書いた `h (I# _) = 1` でも、同じ違いが出る。

[ADR 0262](0262-evaluate-haskell-case-scrutinees-only-when-a-pattern-needs-them.md) は、`case` が対象を先に求める条件を決めた。
`case` の対象が変数でない式で、最初の枝が `()` か `I# x` なら、この違いは出ない。
関数の引数など、ほかの照合の場所は残っている。

この ADR は、`()` と、セルを持たない `data` の構築子の照合で、いつも値を求めるようにする。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
GHC は 9.10.3 である。
行番号と、変更の前の mimoid の結果は、[ADR 0261](0261-derive-bounded-for-single-constructor-haskell-types.md) から [ADR 0263](0263-end-haskell-enumerations-at-the-last-constructor.md) までを実装する枝の `83e6d26d` のものである。

### GHC と mimoid の違い

照合の場所とパターンを変えた 30 個の式を、値か例外かで比べた。
`u` は `undefined` である。
次の 24 個は、GHC では例外になり、mimoid では値になる。

| 場所 | 式 |
| --- | --- |
| 関数の引数 | `()`、`x@()`、`I# _`、`I# n`（`n` を使わない）、`W# _`、`Ptr _` に `u` を渡す |
| 二つ目の引数、二つ目の節 | `f () () = 1` の `f () u`、`f Nothing _ = 1; f _ () = 2` の `f (Just ()) u` |
| 演算子の定義、クラスのメソッド | `() <+> () = 1`、`m () = 1` |
| ほかのパターンの中 | `Just ()` に `Just u`、`((), y)` に `(u, 2)`、`(I# _, y)` に `(u, 2)`、`D () n` に `D u 3` |
| パターンのガード | `f x \| () <- x = 1` |
| ビューパターン、パターンシノニム | `(const u -> ())`、`pattern U = ()` の `U` |
| ラムダ | `\() -> 1`、`\(I# _) -> 1`、`\case () -> 1` |
| 変数を対象にした `case` | `let x = … in case x of () -> 1` |
| リスト内包、`do` | `[1 \| () <- [u, ()]]`、`() <- return u`、`I# _ <- return u` |

残る 6 個のうち 5 個は同じだった。

- `I# n` の `n` を使う式と、`I# 3#` の照合は、どちらも例外になる。
- `let` と `where` の `() = u` は、どちらも値を求めない。`let` の `!() = u` は、どちらも例外になる。

最後の 1 個は `newtype N = N Int` の `f (N _) = 1` で、GHC では `1`、mimoid では例外である。
これは [ADR 0186](0186-erase-haskell-newtype-constructors.md) が直す。

別に試した `ByteArray _` の引数も、GHC では例外、mimoid では `1` になる。
`IO _` の引数は、どちらも `1` になる。

### 原因

mimoid は、`()` と、`I#`、`W#`、`Ptr`、`ByteArray`、`IO` の値のために、構築子のセルを作らない（`languages/haskell/src/lower.rs:2616` の `ctor`）。
ほかの構築子の照合は、セルのタグとフィールドを読むために値を求める。
セルの無い構築子には読むものが無いので、`pat`（同 4595 行）は、値を求めずに成功とする。

```rust
Pat::Con(Ctor::Unit, _) => k(self),
```

`Ctor::Identity`（同 4675 行）も、中のパターンを同じ値と照合するだけである。
中のパターンが `_` か、使わない変数なら、値は求められない。

[ADR 0262](0262-evaluate-haskell-case-scrutinees-only-when-a-pattern-needs-them.md) の実装は、対象を遅らせた `case` の二つ目から後の枝だけ、このようなパターンに `!` を足している（同 3849 行）。

### `IO`、`Ptr`、`ByteArray` の区別

`IO` は、GHC でも `newtype` である。
`f (IO _) = 1` の `f undefined` が `1` になる今の動きは正しい。

`Ptr` と `ByteArray` は、GHC では `data` である。
mimoid の標準ライブラリは、セルを作らないために、`newtype` と書いている（`languages/haskell/lib/GHC/Exts.hs:110`、`languages/haskell/lib/Data/Array/Byte.hs:25`）。
[ADR 0186](0186-erase-haskell-newtype-constructors.md) は、`newtype` の照合が値を求めないようにし、名前を見る判定のうち `IO`、`Ptr`、`ByteArray` の分を、`newtype` の印に置き換える。
この二つを `newtype` として扱うと、`f (Ptr _) = 1` に、この ADR が直す違いが残る。

### 試作

「実装すること」の変更を試作し、上の 30 個を動かした。
`newtype` の 1 個を除く 29 個と、`ByteArray _`、`IO _` が、GHC と同じ結果になった。

命令数は、[ADR 0262](0262-evaluate-haskell-case-scrutinees-only-when-a-pattern-needs-them.md) の A3 と同じプログラムで測った。
試作には、[ADR 0272](0272-reject-duplicate-haskell-definitions.md) の試作も入れてある。
値は 5 回の中央値で、単位は百万である。

| プログラム | 前 | 後 | 差 |
| --- | ---: | ---: | ---: |
| 構文解析 | 1794.9 | 1799.2 | +0.24 % |
| CBOR の書き出し | 284.9 | 282.5 | -0.83 % |
| 1 億回の `quot` | 18864.5 | 18863.3 | -0.01 % |
| 1 億回の `Word8` の加算 | 14370.3 | 14358.6 | -0.08 % |
| 1 億回の `Int` の加算 | 15243.4 | 15247.3 | +0.03 % |
| 1 億回の `Integer` の加算 | 14046.7 | 14047.4 | +0.01 % |
| 4000 ビットの値の `show` | 27.7 | 26.6 | -4.14 % |
| 4000 ビットの値の `gcd` | 43.3 | 44.5 | +2.72 % |

最後の二つは命令数が少なく、前と後の 5 回の範囲が重なる。
`gcd` は、前が 41.7 から 45.0、後が 43.0 から 47.4 である。

同じ版で、Haskell の既存の試験は、`adr0118` から `adr0263` までのうち 28 ファイルを動かした。
124 個が通り、1 個（`adr0221_i11`）が失敗した。
失敗は、出力するコードのハッシュが変わったためである。

試作の差分と試したプログラムは、リポジトリに入れていない。

## 実装すること

### 照合の規則

セルを持たない `data` の構築子を、次のとおり照合する。

| パターン | 同じ意味のパターン |
| --- | --- |
| `()` | `!_` |
| `I# p`、`W# p`、`Ptr p`、`ByteArray p` | 値を求めてから、同じ値と `p` を照合する |

値が既に求まっていると分かっている変数では、求める命令を出さない。
分かっているかは、下ろしが持つ `whnf_vars` で決める。

この規則は `pat` に置く。
関数の引数、ラムダ、`case`、`do`、リスト内包、ガード、入れ子のパターンは、どれも `pat` を通る。
`let` と `where` のパターンの束縛は、これまでどおり、変数を使うときに照合する。

### 構築子の種類

`Ctor::Identity` を、二つに分ける。

- `Ctor::Identity`: `newtype` の構築子。照合は、中のパターンに任せる。今は `IO` だけで、[ADR 0186](0186-erase-haskell-newtype-constructors.md) の後は全ての `newtype` になる。
- `Ctor::Boxed`: `I#`、`W#`、`Ptr`、`ByteArray`。値の表し方は `Ctor::Identity` と同じで、照合だけが違う。

`Ptr` と `ByteArray` は、標準ライブラリの宣言が `newtype` でも、`Ctor::Boxed` にする。
[ADR 0186](0186-erase-haskell-newtype-constructors.md) の実装は、`newtype` の印より先に、この四つの名前を見る。

### [ADR 0262](0262-evaluate-haskell-case-scrutinees-only-when-a-pattern-needs-them.md) の実装の整理

対象を遅らせた `case` で、二つ目から後の枝に `!` を足す処理を消す。
`pat` が同じことをするためである。
`case` が対象を先に求める条件は変えない。

### 仕様書

[仕様書](../specifications.md)の Haskell のパターンの一覧に、`()`、`I# x`、`W# x`、`Ptr x`、`ByteArray x` の照合が値を求めることを足す。

### ほかの ADR との関係

| ADR | 扱い |
| --- | --- |
| [ADR 0186](0186-erase-haskell-newtype-constructors.md) | 「表現」のうち、`Ptr` と `ByteArray` の判定を `is_newtype` に置き換える決定を、この ADR が置き換える。二つの構築子は、照合で値を求める。`IO` の判定を含む、ほかの決定は残る |
| [ADR 0262](0262-evaluate-haskell-case-scrutinees-only-when-a-pattern-needs-them.md) | 決定は変えない。上のとおり、実装の重なる処理だけを消す |
| [ADR 0270](0270-pass-dictionaries-to-haskell-pattern-synonyms.md) | 重ならない。0270 は、パターンシノニムの照合の関数に辞書を渡す所を変える。この ADR は、その関数の中でも使う `pat` の、`()` と `I#` などの枝だけを変える |

0186、0270 とこの ADR は、どの順に実装してもよい。
0270 とこの ADR の試作の差分を合わせると、この ADR の変更による衝突は無かった。

採択するときは、0186 のステータスに、次の部分を `replace` として記録する。

> 「表現」のうち、`Ptr` と `ByteArray` の判定を `is_newtype` に置き換える決定

## 実装しないこと

- `newtype` の照合が値を求める誤り。[ADR 0186](0186-erase-haskell-newtype-constructors.md) が直す。
- 引数の位置の全ての節が `()` か `I# x` の関数で、引数を呼ぶ側が先に求めること。速さのための変更で、結果は変わらない。
- 値を求める命令を、最適化で減らすこと。
- Emet が `Ptr` と `ByteArray` の構築子を照合するときの動き。0186 は、`HaskellInterface` の `is_newtype` が付いた構築子を、Emet が値を求めずに照合すると書いている。この二つでは mimoid と違うので、Emet の側で決める。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: `()`、`I# p`、`W# p`、`Ptr p`、`ByteArray p` の照合は、どの場所でも、値を求めてから成功か失敗になる。
- I2: `let` と `where` のパターンの束縛は、`!` が無ければ、変数を使うまで値を求めない。
- I3: `IO p` の照合は、値を求めない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「GHC と mimoid の違い」の表の 24 個の式 | 例外 | I1 |
| `ByteArray _` の引数に `undefined` | 例外 | I1 |
| `I# n` の `n` を使う式、`I# 3#` の照合に `undefined` | 例外 | I1 |
| 対象を遅らせる `case` の二つ目の枝が `()` か `I# _` | 例外 | I1 |
| `()` の引数に、値を求めた回数を数える式を渡す | 回数は 1 | I1 |
| `let () = undefined in 1`、`where () = undefined` | `1` | I2 |
| `let !() = undefined in 1` | 例外 | I1 |
| `f (IO _) = 1` に `undefined` | `1` | I3 |

## 受けいれ条件

- A1: 新しい試験が、CI の macOS と Linux で通る。
- A2: Haskell の今ある試験が通る。変えてよい期待値は、出力するコードのハッシュ（`adr0180_i7` と `adr0221_i11`）だけである。
- A3: 「試作」の表の、命令数が 10 億を超えるプログラムで、命令数が変更の前から 1 % を超えて増えない。実装のときに一度測り、結果をプルリクエストに書く。

## テスト設計

`languages/haskell/tests/adr0271.rs` に置く。
期待する値は、GHC 9.10.3 で動かした結果を使う。

- `adr0271_i1_matches_evaluate_the_value`: I1 の行。どの行も、`try` と `evaluate` で、値か例外かを表示する。一つのプログラムにまとめる。
- `adr0271_i1_value_is_evaluated_once`: 回数を数える行。
- `adr0271_i2_bindings_stay_lazy`: I2 の行。
- `adr0271_i3_io_stays_lazy`: I3 の行。

## トレードオフ

- 今の誤りに頼って、`undefined` を `()` の引数に渡すプログラムは、例外になる。GHC でも例外になる。
- `()` の引数を持つ関数は、値を求める命令が一つ増える。測ったプログラムでは、命令数が 10 億を超えるものの増加は、最大で 0.24 % だった。

選ばなかった案は、次のとおりである。

- 構文の段階で、`()` を `!()` に書き換える案。`Ptr` や `I#` には中のパターンがあり、ビューパターンとパターンシノニムの中にも同じ処理が要るので、`pat` の一か所で決めるほうが短い。
- `()` と `Ptr` にもセルを作る案。照合の規則は一つになるが、値を作るたびにメモリーを使う。

## 参考文献

- [Haskell 2010 Language Report, 3.17.2 Informal Semantics of Pattern Matching](https://www.haskell.org/onlinereport/haskell2010/haskellch3.html)
- [ADR 0186](0186-erase-haskell-newtype-constructors.md)
- [ADR 0270](0270-pass-dictionaries-to-haskell-pattern-synonyms.md)
- [ADR 0262](0262-evaluate-haskell-case-scrutinees-only-when-a-pattern-needs-them.md)
