# ADR 0473: サンクの要求を、止まりうる計算として扱う

Status: accepted-pending

## 文脈

mimoid は、mCore の式の純粋さを四つの段（`TotalPure`、`PartialPure`、`ReadOnlyEffect`、`MutOrHostEffect`）で推論する。
`TotalPure` は必ず値になる式、`PartialPure` は止まりうる式である。
最適化は、使わない `TotalPure` の束縛を消す。

しかし、推論は、サンクを要求する `Force` を `TotalPure` とみなす。
サンクの値は、0 除算で止まることも、循環で止まることもある。
このため、要求が最適化で消え、止まるはずのプログラムが値を返す。

emet の次のプログラムは、`k` の引数を先に計算するので、0 除算で止まるはずである。
`--no-opt` では止まり、既定の最適化では 7 を返す。

```haskell
k :: Int -> Int -> Int
k a b = a

f :: Int -> Int
f x = k 7 (x > 0 ? n : 0)
  where { n = div 1 0 }

pub main :: Int
main = f 1
```

emet は、`where` の 0 引数の束縛を、コンパイルしたコードでも使うときに評価すると決めた（[emet ADR 0189](https://github.com/tett23/emet/blob/main/docs/adr/0189-evaluate-where-bindings-when-requested-in-compiled-code.md)）。
束縛がサンクになると、この形のプログラムが増える。
この ADR は、`Force` の純粋さを決める。

関連する [ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) は、`perform` を使うサンクの評価を扱う。
二つの決定は独立で、どちらを先に実装してもよい。

## 調査した事項

2027-01-01 に aarch64-apple-darwin で調べた。
main は `4df3f8ee` で、行番号はこの版のものである。

### 原因

`infer_expr_purity_with_funcs` は、`Force(e)` の純粋さを `e` の純粋さにする（`crates/mimoid-ir/src/mcore/purity.rs` の 200 行）。
`e` が変数なら `TotalPure` になる。
emet が固定している `fb775e01` では、同じ行が 199 行にある。

上のプログラムでは、次の順で要求が消える。

1. `k` をインライン展開するとき、実引数を `Let` で束縛する。束縛の純粋さは、実引数から推論する（`inline.rs` の 654 行）。`x > 0 ? n : 0` は `TotalPure` になる。
2. `simplify_core` は、使わない `TotalPure` の `Let` を消す（`simplify.rs` の 1338 行から 1343 行）。

値がそのまま `Force` で、宣言が `PartialPure` の `Let` は消えない（同 1329 行）。
フロントエンドが正格に書いた束縛を守るためである。
この守りは、`If` の枝の中の `Force` にも、最適化が作る束縛にも効かない。

### 消える要求

入力は、emet `e28b64a` に [emet ADR 0189](https://github.com/tett23/emet/blob/main/docs/adr/0189-evaluate-where-bindings-when-requested-in-compiled-code.md) の試作を当てて作った `.mcor` である。
どのプログラムも `n = div 1 0` を持ち、止まるのが正しい。
ネイティブと wasm（`wasm32-wasip1`）の結果は、各欄で同じだった。

| 要求の形 | 今、既定 | 今、`--no-opt` | 試作、既定 |
| --- | --- | --- | --- |
| `k 7 (x > 0 ? n : 0)` | 7 | 止まる | 止まる |
| `k 7 (1 > 0 ? n : 0)` | 7 | 止まる | 止まる |
| `k (x > 5 ? n : 7) (x > 0 ? n : 0) y` | 7 | 止まる | 止まる |
| `bx (Box 7 (x > 0 ? n : 0))`（`bx (Box a _) = a`） | 7 | 止まる | 止まる |
| `k 7 n` | 止まる | 止まる | 止まる |

試作は、純粋さについては「決定」のとおりに `purity.rs` だけを変えた。
この変更だけを切ると、試作の既定の結果は「今、既定」の欄と同じになった。

### ほかの言語の出力

`languages/*/tests`、`benchmarks/koka-rc`、`scripts/bench-ocaml-compare` のプログラムと、手で書いた Haskell の 4 本の、合わせて 378 本で、変更の前後の実行ファイルを比べた。
このうち 281 本（Haskell 151、Scala 3 55、F# 51、OCaml 15、Koka 9）を実行形式にできた。
281 本とも、[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) の変更も入れた試作の実行ファイルは、変更の前とバイト単位で同じだった。
命令の数も変わらない。

残りの 69 本は、手元のフロントエンドが `.mcor` を作らず（原因は調べていない）、28 本は、C とつなぐ実行形式を要するので、変更の前でも作れない。
Idris 2 のプログラムは、比べられたものが無い。

### 既存の試験

[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) の変更も入れた試作で、`mimoid-ir` の試験 125 個と、エフェクト、サンク、例外、インライン展開を見るルートの試験 14 ファイルの 95 個を動かし、全て通った。
残りの試験は動かしていない。

## 決定

値の形でない式の `Force` を、`PartialPure` 以上とする。

| `Force` の対象 | 純粋さ |
| --- | --- |
| 値の形の式（`is_whnf_expr`、`simplify.rs` の 300 行） | 対象の純粋さ |
| ほかの式 | `PartialPure` と、対象の純粋さの大きいほう |

`Resume` の純粋さは変えない。

## 比べた案

| 案 | 利点 | 欠点 | 判断 |
| --- | --- | --- | --- |
| 1. 推論で `PartialPure` にする | 推論を使う全ての最適化が、同じ答えを見る | 使わない要求が消えなくなる | 採る |
| 2. インライン展開が作る束縛だけを `PartialPure` にする | 変わる所が少ない | 構築子の分解（`fold_case_with_ctor`、`simplify.rs` の 828 行と 838 行）も推論で束縛を作るので、`Box` の行が直らない | 採らない |
| 3. フロントエンドが、止まりうる実引数を `PartialPure` の `Let` で束縛する | mimoid を変えない | `simplify_core` は、値がそのまま `Force` でない `Let` の宣言を `TotalPure` に読みかえる（1328 行から 1335 行）ので、効かない | 採らない |
| 4. サンクの値が止まらないと分かるとき、`TotalPure` のままにする | 使わない要求が消える場合が残る | 変数からサンクの値をたどる解析が要る。計測では、失う最適化が見つからなかった | 採らない |

案 2 と案 3 の欠点は、ソースから導いたもので、試作していない。

## 実装すること

1. `crates/mimoid-ir/src/mcore/purity.rs` の `Force` の枝を、「決定」の表のとおりに変える。
2. 「テスト設計」の試験を足す。
3. `docs/specifications.md` の純粋さの推論の項目に、`Force` の純粋さを足す。

## 実装しないこと

- 正確な整数の、使わない計算を消すこと。[ADR 0170](0170-report-numeric-failures.md) のとおりに残す。
- 使わない `LetThunk` を消すこと。要求しないサンクは評価しないので、今のまま消してよい。
- `perform` を使うサンク。[ADR 0472](0472-evaluate-effectful-thunks-where-they-are-requested.md) で扱う。

## 不変条件

- I1: 止まりうるサンクの要求は、結果を使わなくても、最適化で消えない。
- I2: 評価が済んだ値の形の式の要求は、今と同じく消える。
- I3: 要求されないサンクは、評価されない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「消える要求」の表の五つの行 | 止まる | I1 |
| 使わない束縛 `Force(Closure)` | 束縛が消える | I2 |
| 使わない `LetThunk` | 束縛が消える | I3 |

## 受けいれ条件

- A1: 「不変条件」の表の行が、最適化の有無、ネイティブ、`wasm32-wasip1` で、期待どおりになる。
- A2: 既存の試験が、期待値を変えずに通る。
- A3: emet がこの版へ上げたときに、[emet ADR 0189](https://github.com/tett23/emet/blob/main/docs/adr/0189-evaluate-where-bindings-when-requested-in-compiled-code.md) A1 の、引数で束縛を使う行が通る。

## テスト設計

`tests/force_purity_adr0473.rs` に、次の試験を置く。

- `adr0473_i1_an_unused_request_still_stops`: 表の五つの形を手組みの `mcore-ir` で書き、最適化の有無とバックエンドごとに、0 除算で止まることを確かめる。
- `adr0473_i2_i3_values_and_unrequested_thunks_are_dropped`: 最適化の後の mCore に、束縛が残らないことを確かめる。

## トレードオフ

使わない要求が残るので、サンクを評価する命令が増えるプログラムがありうる。
「ほかの言語の出力」の範囲が、今の言語での実際の大きさである。
要求の結果を使うプログラムでは、要求は今も残っているので、変わらない。

## 参考文献

- [ADR 0008](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)
- [ADR 0170](0170-report-numeric-failures.md)
- [emet ADR 0189](https://github.com/tett23/emet/blob/main/docs/adr/0189-evaluate-where-bindings-when-requested-in-compiled-code.md)
