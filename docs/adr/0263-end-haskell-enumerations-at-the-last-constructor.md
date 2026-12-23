# ADR 0263: Haskell の列挙型の `[X ..]` を、最後の構築子で終える

Status: accepted-pending {"depends":["docs/adr/0190-check-the-type-of-haskell-exceptions.md"]}

## 文脈

次の Haskell のプログラムは、GHC では `[X,Y,Z]` を出力する。
mimoid では、`Z` の後で例外になる。

```haskell
data C = X | Y | Z deriving (Show, Enum)
main = print [X ..]
```

`[False ..]` と `[LT ..]` も、同じく例外になる。
`[() ..]` は終わらない。

[Haskell 2010 の言語仕様](https://www.haskell.org/onlinereport/haskell2010/haskellch11.html)の 11.2 節は、`Enum` を導出した型の `enumFrom` を、最後の構築子までの列と定める。
`enumFromThen` は、増えるときは最後の構築子まで、減るときは最初の構築子までである。

[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) は、`Int` と固定幅の整数の列を、型の端で終えるようにした。
そのとき、`deriving` した `Enum` の `enumFrom` の変更を「実装しないこと」に置いた。
この ADR は、残った型の列の終わりを決める。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
GHC は 9.10.3 である。
行番号は、mimoid main の `670035b` のものである。
mimoid の実行には、`eed9f81` のビルドを使った。

### GHC と mimoid の違い

`C` は `data C = X | Y | Z | W deriving (Show, Eq, Enum, Bounded)`、`One` は `data One = One deriving (Show, Enum)` である。
どの行も、両方で動かし、列の先頭の 12 個までを表示した。
次の式で、結果が違った。

| 式 | GHC | mimoid |
| --- | --- | --- |
| `[X ..]`、`[Z ..]`、`[W ..]` | `[X,Y,Z,W]`、`[Z,W]`、`[W]` | 例外 |
| `[X, Y ..]`、`[X, Z ..]`、`[Y, Z ..]`、`[X, W ..]` | `[X,Y,Z,W]`、`[X,Z]`、`[Y,Z,W]`、`[X,W]` | 例外 |
| `[W, Z ..]`、`[W, Y ..]`、`[Z, X ..]` | `[W,Z,Y,X]`、`[W,Y]`、`[Z,X]` | 例外 |
| `[One ..]` | `[One]` | 例外 |
| `zip [X ..] "abcdef"` | `[(X,'a'),(Y,'b'),(Z,'c'),(W,'d')]` | 例外 |
| `[False ..]`、`[True ..]` | `[False,True]`、`[True]` | 例外 |
| `[False, True ..]`、`[True, False ..]` | `[False,True]`、`[True,False]` | 例外 |
| `[LT ..]`、`[LT, GT ..]`、`[GT, EQ ..]` | `[LT,EQ,GT]`、`[LT,GT]`、`[GT,EQ,LT]` | 例外 |
| `[() ..]` | `[()]` | `()` が続き、12 個で止めた |
| `Data.Char` の `[PrivateUse ..]`、`Data.Proxy` の `[Proxy :: Proxy Int ..]` | `[PrivateUse,NotAssigned]`、`[Proxy]` | 二つを一つのプログラムで表示すると、例外 |

次の式は、同じだった。

- `[X .. Z]`、`[Z .. X]`、`[X, Z .. W]`、`[W, Z .. X]`、`[minBound .. maxBound :: C]` のように、終わりを書いた列。
- `take 2 [X ..]` と `zip "ab" [X ..]` のように、最後の構築子より先を使わない列。
- `take 3 [Y, Y ..]` と `take 3 [(), () ..]` のように、同じ値が続く列。GHC でも終わらない列である。
- `Int`、`Word`、`Int8` から `Int64`、`Word8` から `Word64` の、上限と下限で終わる列。全部で 15 個の式を試した。
- `Natural` の `[3 ..]` の先頭と `[5, 3 ..]`。
- `enumFrom` を書かずに手で書いた `Enum` のインスタンスの `[HA ..]`。GHC でも、`toEnum` が例外にする。

`Char` の `['\1114109' ..]` は、mimoid では範囲の外の文字が続く。
これは、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の「範囲の外の引数」を実装する枝 `impl/adr-0190-range`（`521699e`）が直している。

### 原因

`Enum` クラスの既定の `enumFrom` は、`map toEnum (enumFromInt (fromEnum x))` である（`languages/haskell/lib/Prelude.hs:383`）。
`enumFromInt` は、`Int` の `maxBound` まで続く（同 1719 行）。
最後の構築子の次の番号を `toEnum` に渡すので、例外になる。
既定の `enumFromThen` も同じ形である（同 385 行）。

この既定の定義は、GHC と同じで、正しい。
GHC は、導出したインスタンスと、`Bool`、`Ordering`、`()` で、`enumFrom` と `enumFromThen` を別に定義する。
mimoid は、どれでも定義していない。

- 導出: `derive_enum`（`languages/haskell/src/derive.rs:162`）は、`fromEnum` と `toEnum` だけを作る。
- `Bool`、`Ordering`、`()`: 手で書いたインスタンスに、`toEnum` と `fromEnum` だけがある（`Prelude.hs:1165`、`1192`、`1222`）。

`()` が終わらないのは、今の `toEnum` が `0` のほかの番号でも `()` を返すためである（[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の表）。
`521699e` の後は、`[() ..]` も例外になる見込みである（コードを読んだ推測）。

### 試し

`C` と同じ形の型に、下の「実装すること」の二つのメソッドを持つインスタンスを手で書き、今の mimoid で動かした。
上の表の `C` の式と、終わりを書いた列などの 19 個の式の結果は、導出した `C` を GHC で動かした結果と全て同じだった。

golem（`8f3261ab1`）と peg-hs（`758ba17`）の `.hs` を、大文字で始まる名前か `minBound` から始まり、終わりを書かない列で検索した。
当たる式は無かった。

## 実装すること

### 導出したインスタンス

`derive_enum` は、`fromEnum` と `toEnum` に加えて、次の二つのメソッドを作る。
`A` は最初の構築子、`Z` は最後の構築子である。

```haskell
enumFrom x = enumFromTo x Z
enumFromThen x y = enumFromThenTo x y (if fromEnum y >= fromEnum x then Z else A)
```

構築子が一つの型では、`A` と `Z` は同じである。
`x` と `y` が同じなら、GHC と同じく、同じ値が続いて終わらない。
生成するソースでは、ほかの導出と同じく、関数に `MimoidDerive.` を付ける。

`enumFromTo` と `enumFromThenTo` は、クラスの既定の定義のままとする。
どちらも、終わりの番号より先に進まない。

### `Bool`、`Ordering`、`()`

`Prelude.hs` の三つのインスタンスに、同じ二つのメソッドを足す。
最初と最後は、`Bool` では `False` と `True`、`Ordering` では `LT` と `GT`、`()` では、どちらも `()` である。

### クラスの既定の定義

変えない。
手で書いたインスタンスで `enumFrom` を省くと、最後の値の後で `toEnum` の例外になるのは、GHC と同じである。

### ほかの変更

`docs/specifications.md` の `Enum` の段落に、`Bool`、`Ordering`、`()`、導出した型の列が最後か最初の構築子で終わることを足す。

### ほかの ADR との関係

| ADR | 扱い |
| --- | --- |
| [ADR 0069](0069-haskell-base-library-expansion-and-deriving.md) の I3 | 変えない。`fromEnum` と `toEnum` の決まりに、`enumFrom` と `enumFromThen` を足す |
| [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の「列挙」と「実装しないこと」 | 変えない。0173 が範囲の外に置いた、導出した `Enum` の `enumFrom` を、この ADR が決める |
| [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の「範囲の外の引数」 | 変えない。`succ`、`pred`、`toEnum` の例外と、`Char` の列は、0190 の実装に任せる |

0190 の実装と同じ関数とインスタンスを触るので、`521699e` を main に入れた後に実装する。

## 実装しないこと

- `Char` の列。0190 の実装が直す。
- `Double` と `Float` の `Enum`。[ADR 0181](0181-match-ghc-floating-point-functions.md) が決めている。
- `Char` と `String` の `show` と `Read`。[ADR 0197](0197-complete-the-general-haskell-modules.md) が決めている。
- 引数を持つ構築子がある型の `deriving Enum`。GHC も誤りにする。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: `Bool`、`Ordering`、`()`、`Enum` を導出した型の `enumFrom x` は、`x` から最後の構築子までを、宣言の順に一つずつ並べ、そこで終わる。
- I2: 同じ型の `enumFromThen x y` は、`x` と `y` の番号の差で進み、`y` が `x` より後なら最後の構築子、前なら最初の構築子を越えない最後の値で終わる。同じなら、`x` が終わらずに続く。
- I3: `enumFrom` を書かずに手で書いた `Enum` のインスタンスは、クラスの既定の定義を使う。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `[X ..]`、`[W ..]`、`[One ..]` | `[X,Y,Z,W]`、`[W]`、`[One]` | I1 |
| `[False ..]`、`[LT ..]`、`[() ..]` | `[False,True]`、`[LT,EQ,GT]`、`[()]` | I1 |
| `zip [X ..] "abcdef"` | `[(X,'a'),(Y,'b'),(Z,'c'),(W,'d')]` | I1 |
| `[PrivateUse ..]`、`[Proxy :: Proxy Int ..]` | `[PrivateUse,NotAssigned]`、`[Proxy]` | I1 |
| `[X, Y ..]`、`[X, Z ..]`、`[X, W ..]` | `[X,Y,Z,W]`、`[X,Z]`、`[X,W]` | I2 |
| `[W, Z ..]`、`[W, Y ..]`、`[Z, X ..]` | `[W,Z,Y,X]`、`[W,Y]`、`[Z,X]` | I2 |
| `[True, False ..]`、`[GT, EQ ..]` | `[True,False]`、`[GT,EQ,LT]` | I2 |
| `take 3 [Y, Y ..]`、`take 3 [(), () ..]` | `[Y,Y,Y]`、`[(),(),()]` | I2 |
| `toEnum` と `fromEnum` だけを書いた三つの値の型の `[HA ..]` | 三つの値の後で例外 | I3 |

## 受けいれ条件

- A1: 新しい試験が、CI の macOS と Linux で通る。
- A2: `adr0069_i3_deriving_enum_and_bounded` と、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の試験が、期待値を変えずに通る。

## テスト設計

`languages/haskell/tests/adr0263.rs` に置く。
期待する値は、GHC 9.10.3 で動かした結果を使う。

- `adr0263_i1_enum_from_ends_at_the_last_constructor`: I1 の行。
- `adr0263_i2_enum_from_then_ends_at_the_bounds`: I2 の行。
- `adr0263_i3_handwritten_instances_use_the_default`: I3 の行。

## トレードオフ

- 導出したインスタンスごとに、メソッドが二つ増える。`Enum` を導出する型の数だけ、型検査するソースが増える。使わないメソッドが出力に残るかは確かめていない。

選ばなかった案は、次のとおりである。

- クラスの既定の `enumFrom` を、`toEnum` の例外で止める案。例外を値の代わりに使うことになり、手で書いたインスタンスの動きが GHC と違ってしまう。
- 既定の `enumFrom` に `Bounded` を求める案。`Bounded` を持たない `Enum` の型が、コンパイルできなくなる。

## 参考文献

- [Haskell 2010 Language Report, 11.2 Derived instances of class Enum](https://www.haskell.org/onlinereport/haskell2010/haskellch11.html)
- [ADR 0069: Haskell ベースライブラリの拡充と Enum と Bounded の導出](0069-haskell-base-library-expansion-and-deriving.md)
- [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)
- [ADR 0181](0181-match-ghc-floating-point-functions.md)
- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)
- [ADR 0197](0197-complete-the-general-haskell-modules.md)
