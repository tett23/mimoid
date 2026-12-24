# ADR 0280: Haskell の導出した `Ord` は、最後のフィールドを演算子そのもので比べる

Status: accepted-pending {"depends":["docs/adr/0181-match-ghc-floating-point-functions.md"]}

## 文脈

[ADR 0181](0181-match-ghc-floating-point-functions.md) I8 は、NaN を含む値の比較を GHC と同じ結果にすると決めた。
そのための式として、組と、構築子が 3 個以下で `deriving` した型の `x < y` を、`compare x y` が `LT` であることとした。

この式は、フィールドが数のときは GHC と合うが、フィールドがリストのときに合わない。
`data D = D [Double] deriving (Eq, Ord)` で、`D [0 / 0] < D [0 / 0]` は GHC では `True`、mimoid では `False` になる。
`Data.Ord` の `Down` は、入れ子にしなくても合わない。

原因は、GHC が最後のフィールドを `compare` でなく `<` で比べることである。
リストの `<` は既定の実装 `not (y <= x)` なので、NaN を含むと、`compare` が `LT` であることと食い違う。

この ADR は、`Ord` の導出の式を GHC と同じ形に直し、`Down` の比較も GHC に合わせる。

## 調査した事項

調査は 2026-12-24 に行った。
mimoid は、[ADR 0181](0181-match-ghc-floating-point-functions.md) を実装する枝の `717d95b2` である。
GHC は 9.14.1 と 9.10.3 を動かし、二つの結果は全ての行で同じだった。

### GHC の導出の規則

GHC 9.10.3 の `compiler/GHC/Tc/Deriv/Generate.hs` は、次のように `Ord` を作る。

- 構築子が 3 個以下か、フィールドを持つ構築子が無いときは、`compare` と `<` を作る。残りは `x <= y = not (y < x)`、`x > y = y < x`、`x >= y = not (x < y)` とする（`other_ops`、418-432 行）。
- 構築子が 4 個以上で、フィールドを持つ構築子があるときは、`compare` だけを作り、残りはクラスの既定の実装を使う。
- `<` は、最後を除くフィールドを `compare` で比べ、`LT` なら `True`、`GT` なら `False`、`EQ` なら次へ進む。最後のフィールドだけは `<` で比べる（`mkCompareFields`）。
- `newtype` は、中の型の比較をそのまま使う。

mimoid の `languages/haskell/src/derive.rs` の `derive_ord` は、三つ目の規則だけが違う。
`<` を `prim'isLess (compare x y)` とするので、最後のフィールドも `compare` で比べる。
`lib/Prelude.hs` の組、`Maybe`、`Either` も同じ式である。

### `Down`

GHC の `Down` は、`compare`、`<`、`<=`、`>`、`>=`、`min`、`max` を全て手で書き、中の値の比較の左右を入れ替える。
`min (Down x) (Down y)` は `Down (max y x)` である。
mimoid の `lib/Data/Ord.hs:17` は `compare` だけを定義し、残りはクラスの既定の実装になる。

### 合わない範囲

型と値の形ごとに、NaN を含む値の組の `<`、`<=`、`>`、`>=`、`compare` を並べた 353 行を、GHC と比べた。
mimoid は 86 行で違った。

| 外側 | 中 | GHC の `<`、`<=`、`>`、`>=` | mimoid |
| --- | --- | --- | --- |
| `D [nan]` と自身 | リスト | `True`、`False`、`True`、`False` | `False`、`True`、`False`、`True` |
| `(1, [nan])` と自身 | リスト | 同上 | 同上 |
| `Just [nan]` と自身 | リスト | 同上 | 同上 |
| `(1, K1 nan)` と自身（`K1` の型の構築子は 4 個） | 既定の実装を使う型 | 同上 | 同上 |

違う行の 75 行は、中が既定の実装を使う型（リスト、構築子が 4 個以上の型、`Map`、`Set`）のときで、残りの 11 行は `Down` のときである。
`Down` は、`Down nan < Down nan` のように中がただの数でも違う。
標準ライブラリで `compare` だけを書いた `Map`、`Set`、`Seq`、`IntMap` は、それ自身の比較では GHC と合った。

### 試作

「実装すること」の式を試作し、次のように GHC と比べた。

| 比べたもの | 今の mimoid で違うもの | 試作で違うもの |
| --- | ---: | ---: |
| 上の 353 行 | 86 | 0 |
| 無作為に作った 750 個の型 | 199 | 0 |

無作為の型は、構築子 1〜5 個、フィールド 0〜3 個で、レコード、正格なフィールド、`newtype` を含む。
フィールドは、`Double`、`Int`、`<=` だけを手で書いた型と、それらやほかの無作為の型のリスト、組、`Maybe`、`Either`、`Down` である。
型ごとに 9 個の値を作り、81 通りの組で、四つの演算子、`compare`、`max`、`min` を比べた。

規則が GHC の作る式と同じ形なので、フィールドの型がどんな `Ord` を持っていても、結果は GHC と一致する。
これはソースを読んだ推論で、上の比較はその裏付けである。

評価の順序も、GHC と同じだった。
`data P = P Int Int Int deriving (Eq, Ord)` で、`P 1 (error "a") 1 < P 2 (error "b") 2` は `True` を返し、`P 1 1 (error "a") < P 1 2 (error "b")` は例外になる。

### 費用

| 計ったもの | 今 | 試作 |
| --- | ---: | ---: |
| 導出した型と組を 500 万回ずつ、三通り比べる実行形式の命令数 | 645 億 | 614 億 |
| 同じ実行形式の時間（利用者時間） | 4.40 秒 | 4.22 秒 |
| 同じ実行形式の大きさ（バイト） | 254,080 | 288,224 |
| `keep_all_instances` の標本の Wasm（バイト） | 2,746,885 | 2,911,893 |
| `putStrLn` だけのプログラムのコンパイルの命令数 | 22.1 億 | 22.5 億 |

比較は遅くならない。
コンパイルの命令数は、`lib/Prelude.hs` が長くなる分だけ 1.6% 増える。時間は、どちらも 0.30 秒だった。
大きさは、`<` が `compare` を呼ばず、自分の比較を持つ分だけ増える。
標本の大きさは、[ADR 0240](0240-keep-haskell-instance-dictionaries-on-request.md) A3 の上限をすでに超えていて、[ADR 0289](0289-check-reachability-instead-of-size-with-all-haskell-instances.md) がその扱いを決める。

### `asinh` の表の誤り

[ADR 0181](0181-match-ghc-floating-point-functions.md) は、`asinh (-8.763152437036118e59)` の期待値を、調査の表と不変条件の表で `-138.71622337466184` と書いている。
60 桁の 10 進で計算すると、真の値は `-138.7162233746618215…` である。

| `Double` | 真の値との差 |
| --- | ---: |
| `-138.7162233746618` | 1.30e-14 |
| `-138.71622337466184` | 1.54e-14 |

I1 は真の値に最も近い値を返すと決めているので、正しい期待値は `-138.7162233746618` である。
実装と試験の期待値（`languages/haskell/tests/fixtures/adr0181/Special.out`）は、すでにこの値である。

## 実装すること

### 導出の式

`derive_ord` は、構築子が 3 個以下で、フィールドを持つ構築子がある `data` に、次の式を作る。

| 左右の構築子 | `x < y` |
| --- | --- |
| 同じで、フィールドが無い | `False` |
| 同じで、フィールドが 1 個 | `a0 < b0` |
| 同じで、フィールドが 2 個以上 | 最後を除いて順に `compare` で比べ、`LT` なら `True`、`GT` なら `False`、`EQ` なら次へ進む。最後は `<` で比べる |
| 違う | `compare x y` が `LT` |

残りは、`x > y = y < x`、`x <= y = not (y < x)`、`x >= y = not (x < y)` とする。
`compare` の式、`newtype` の式、構築子が 4 個以上の型の扱いは変えない。

途中のフィールドの比較には、`lib/Prelude.hs` に置く `prim'lessThen` を使う。

```haskell
prim'lessThen :: Ordering -> Bool -> Bool
prim'lessThen o rest = case o of { LT -> True; EQ -> rest; GT -> False }
```

二つ目の引数は、一つ目が `EQ` のときだけ評価する。

### 基本ライブラリ

`lib/Prelude.hs` の 2 個から 15 個の組、`Maybe`、`Either` の比較を、導出の式と同じ形に書き直す。
`lib/Data/Ord.hs` の `Down` に、`<`、`<=`、`>`、`>=`、`min`、`max` を、GHC と同じ式で足す。

### 仕様書

`docs/specifications.md` の `Ord` の段落を、上の式に合わせて直し、`Down` の比較を書き足す。

### ほかの ADR との関係

採択するときは、[ADR 0181](0181-match-ghc-floating-point-functions.md) のステータスに、次の部分を `replace` として記録する。

- 「`Ord` の既定の実装」の節の「組と、構築子が 3 個以下で `deriving` した型では、`<` を `compare` が `LT` であることとし」の部分
- 調査の表と不変条件の表の、`asinh (-8.763152437036118e59)` の値 `-138.71622337466184`

I8 は変えない。この ADR は I8 を満たすための式を直す。

## 実装しないこと

- `Down` の `show`。GHC は `Down 1.0`、mimoid は `Down {getDown = 1.0}` を返す。比較とは別の誤りなので、別に直す。
- `Eq` の導出。
- 5 個以上の組の `show`。`print (True, True, True, True, True)` は、mimoid では `no instance for 'Show (Bool, Bool, Bool, Bool, Bool)'` になる。
- `Map` や `Set` の、NaN をキーにしたときの中の並び。

## 不変条件

- I1: 導出した `Ord`、組、`Maybe`、`Either` の比較は、フィールドの型がどんな `Ord` を持っていても、GHC と同じ結果になる。
- I2: `Down` の比較、`min`、`max` は、GHC と同じ結果になる。
- I3: 比較は、結果が決まった後のフィールドを評価しない。
- I4: NaN を含まない値の比較の結果は変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `D [nan]` と自身の `<`、`<=`、`>`、`>=` | `True`、`False`、`True`、`False` | I1 |
| `(1, [nan])`、`Just [nan]`、`Left [nan]`、最後が `[nan]` の 15 個の組の、それぞれと自身の `<` | どれも `True` | I1 |
| `([nan], 1)` と自身の `<` | `False`（途中のフィールドは `compare` で比べ、`GT` になる） | I1 |
| 構築子が 4 個の型の値 `K1 nan` と自身の `<` | `True` | I1 |
| `Down nan` と自身の `<` | `False`（中の `nan < nan`） | I2 |
| `P 1 (error "a") 1 < P 2 (error "b") 2` | `True` | I3 |
| `P 1 1 (error "a") < P 1 2 (error "b")` | 例外 | I3 |
| `C1 (error "x") < C2`（違う構築子） | `True` | I3 |

## 受けいれ条件

- A1: 353 行の比較が、保存した GHC の出力と一致する。
- A2: 導出した型の比較を繰り返す標本の命令数が、変更の前の 1.05 倍以下である。結果は `docs/benchmarks/` に記録する。
- A3: [ADR 0181](0181-match-ghc-floating-point-functions.md) と [ADR 0152](0152-haskell-tuple-ord-eq-and-ascii-mnemonic-escapes.md) の試験が通る。

## テスト設計

`languages/haskell/tests/adr0280.rs` に置き、期待する出力は GHC で作って `tests/fixtures/adr0280/` に保存する。

- `adr0280_i1_nested_nan_matches_ghc`: 353 行の比較。A1 と、表の I1 の行を確かめる。
- `adr0280_i1_random_types_match_ghc`: シード値を固定して作った型の一組を保存し、GHC の出力と比べる。
- `adr0280_i2_down_matches_ghc`: `Down` の演算子、`min`、`max` を、NaN、`1`、`2` の全ての組で比べる。
- `adr0280_i3_stops_at_the_deciding_field`: 表の I3 の行。
- I4 は、[ADR 0152](0152-haskell-tuple-ord-eq-and-ascii-mnemonic-escapes.md) の試験と、無作為の型のうち NaN を含まない値で確かめる。

## トレードオフ

`<` が自分の比較を持つので、導出した型ごとに出力が増える。
標本では全体の 6.0% である。
使わない比較は、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) と [ADR 0240](0240-keep-haskell-instance-dictionaries-on-request.md) の除去で落ちる。

選ばなかった案は、次のとおりである。

- 今の式のままにし、合わない範囲を仕様書に書く案。[ADR 0181](0181-match-ghc-floating-point-functions.md) I8 を満たさない。
- リストと構築子が 4 個以上の型の `<` を、`compare` から決める案。入れ子の結果は一貫するが、`[nan] < [nan]` そのものが GHC と違ってしまう。
- 四つの演算子を、それぞれフィールドごとに作る案。結果は同じで、出力だけが大きくなる。

## 参考文献

- [ADR 0181: Haskell の `Double` の数学関数を真の値に最も近い値にし、足りない関数を GHC にそろえる](0181-match-ghc-floating-point-functions.md)
- GHC 9.10.3 `compiler/GHC/Tc/Deriv/Generate.hs`: `gen_Ord_binds` の `other_ops` と `mkCompareFields`
- GHC 9.10.3 `libraries/ghc-internal/src/GHC/Internal/Data/Ord.hs`: `Down` のインスタンス
