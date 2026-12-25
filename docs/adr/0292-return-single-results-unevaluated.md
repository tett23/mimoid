# ADR 0292: 値が一つの非ボックスの組を、中身を求めずに返す

Status: accepted-pending

## 文脈

GHC で動く Haskell のプログラムが、mimoid では止まる。
次のプログラムは、GHC では `ok` を出し、mimoid では `undefined` の誤りで止まる。

```haskell
import Control.Monad.ST

main :: IO ()
main = putStrLn (runST (pure undefined >>= \_ -> pure "ok"))
```

原因は、値が一つの非ボックスの組の表しかたにある。
`ST` の動作は、状態と値の組 `(# State# s, a #)` を返す関数である。
[ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) は、`State#` を消し、残った値 `a` をそのまま返すと決めた。
しかし、組を求めることと、中の `a` を求めることの区別は決めていない。
今の mimoid は、組を分解するときに、使わない `a` まで求める。

GHC では、組を返す関数が終わっても、`a` は求められていない。
`a` は、エラー、終わらない計算、自分を使って作る値のどれでもよい。
配列のモジュールはこの性質に頼る。
[ADR 0205](0205-add-haskell-arrays.md) が取り込む `GHC.Arr` は、`indexArray#` が返す `(# a #)` を使い、要素を求めずに取り出す。

この ADR は、組を求めても中身を求めないようにする。
速くするための変更ではなく、正しさの直しである。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
比べる相手は GHC 9.10.3 である。
行の番号は、main の `5d169e95` のものである。

### 今の振る舞い

`Control.Monad.ST`、`GHC.Exts`、`GHC.IO` を使う 27 個の式を並べたプログラムを作り、GHC と mimoid の出力を比べた。
式は、組の作りかた (関数の結果、クロージャの結果、`case` の枝、組の入れ子)、分解のしかた (`case`、`let !`、`let`、ガード、関数の引数、リスト内包)、使いかた (`runST`、`IO`、`STRef`、`Array#`) を変えたものである。
mimoid は 17 番まで動き、18 番の `IO (\s -> (# s, u #)) >>= \_ -> …` で止まった。
`u` は、求めると誤りになる値である。
17 個のうち 11 個 (1、5 から 12、14、15) で、mimoid は GHC が求めない値を求めた。

### 中身を求める箇所

中身を求める箇所は、組を作る側と分解する側の両方にある。

| 箇所 | 今の動き |
| --- | --- |
| `languages/haskell/src/lower.rs:3888` | 組を作る式が、値の式をその場に置く。関数の結果になると、返す前に計算が走る |
| `languages/haskell/src/lower.rs:4301` | `case` が、分解する式を `force` で囲む。組のセルがないので、`force` は中身に届く |
| `languages/haskell/src/lower.rs:2571` | 組を返す関数の呼び出しを、`delay` が `force` で囲む |
| `languages/haskell/src/lower.rs:5400` | `let !` が、右辺を `force` で囲む |
| `languages/haskell/lib/Control/Monad/ST/Unsafe.hs:19` | `unsafeIOToST` が、動作の結果を `prim'seq` で求める |

`IO` の基本の関数は、すでに求めずに渡している。
`_hs_io_pure` は引数の `x` をそのまま返し (`lower.rs:2161`)、`_hs_io_bind` は結果を求めずに次の動作へ渡す (`lower.rs:2164`)。
この ADR は、同じ約束を非ボックスの組に広げる。

### 試作

`Array#` の演算を足した枝 `e890a41d` (main では `2497bf3c` と `30e372e3`) の上に試作した。
27 個の式は、どれも GHC と同じ出力になった。
同じプログラムの残りの 3 行は、読み書きの順序、`unsafeSTToIO`、値の二度の使用を確かめるもので、これも GHC と同じだった。
結果は、最適化ありとなし、ネイティブと wasm のどれでも同じだった。
今ある `adr0120`、`adr0125`、`adr0135`、`adr0205`、`adr0262` のテストも通った。

試作を、`GHC.Arr` をソースから作る [ADR 0205](0205-add-haskell-arrays.md) の段 1 の枝にも載せた。
`elems`、`assocs`、`//`、`accum` は、試作がないと要素を求め、GHC と違う出力になる。
試作を載せると、これらを比べるテスト `adr0205_i2_copied_elements_are_lazy` が通った。

試作の途中で、組を作る側と `case` だけを直すと残る漏れが見つかった。
式ごとに別の経路を通るので、経路ごとに直す必要がある。

- `let !(# x #) = one u` は、束縛の右辺が別の経路を通るので、`u` を求めた。
- `newSTRef u >>= readSTRef` は、読んだ要素を求めた。
- ガードの `| (# _ #) <- one u`、関数の引数の `f (one u)`、リスト内包の `let !(# e #) = …` も、`u` を求めた。
- `unsafeIOToST` を `prim'unsafeCoerce` だけで定義すると、ネイティブの実行形式が SIGSEGV で止まった。試作した枝では、`newtype` の構築子 `ST` が実行時に残り、`IO` の値が `ST` の値の代わりにならないからである。その後の main は、[ADR 0186](0186-erase-haskell-newtype-constructors.md) で構築子を消した。5 節の定義は、構築子が残っていても消えていても正しい。

### 速さとメモリー

命令の数と最大の常駐メモリーを、`/usr/bin/time -l` で 5 回ずつ測り、中央値を記録した。
これは記録であり、上限は決めない。
上の四つは、表のとおりの動作を 500 万回か 2000 万回くり返す小さいプログラムである。
一番下は、peg-hs の生成したパーサーで文法を一つ読むプログラムで、出力はどちらも `6103` である。

| プログラム | 今の命令 (百万) | 試作の命令 (百万) | 今のメモリー (MB) | 試作のメモリー (MB) |
| --- | --- | --- | --- | --- |
| 変数を組に入れて返す | 4447.9 | 4446.2 | 1.8 | 1.8 |
| `f x` を組に入れて返す | 5273.2 | 12455.4 | 1.8 | 1.8 |
| `readArray#` で読む | 16429.3 | 16431.0 | 1.8 | 1.8 |
| `STRef` を読み書きする | 19390.6 | 15878.7 | 3041.9 | 2401.8 |
| peg-hs のパーサー | 6652.0 | 6279.1 | 48.8 | 49.0 |

増えたのは、`f x` のように、まだ求めていない式を組に入れて返すプログラムだけである。
組を返すたびに、`f x` を遅らせる計算をメモリーに置くからである。
`STRef` のプログラムが減ったのは、`unsafeIOToST` が、動作を走らせるための余分な計算を作らなくなったからと考えられる (推測)。
wasm の速さは測っていない。

## 実装すること

### 1. 言葉

**値が一つの組**は、`State#` の欄を除いた欄が一つで、その欄の型が次のどちらかである非ボックスの組とする。

- 持ち上げられた型。`Int`、`[a]`、型の変数 `a` などで、まだ求めていない値を置ける型である。
- 値が一つの組。`(# State# s, (# a #) #)` のような入れ子である。

`(# Int# #)` や `(# State# s, Array# a #)` は、欄にまだ求めていない値を置けないので、値が一つの組に入れない。
これらの扱いは変えない。

### 2. [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) の変更

[ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) の「型とデータ構造」にある、`effective_arity == 1` のときの決まりだけを、値が一つの組について変える。

- 今の決まり: 要素の式を直接返す。
- 新しい決まり: 要素を、求めずに返す。セルに入れないことは変えない。要素の式が変数や定数でなければ、遅らせた計算として返す。

組を求めることは、組を返す式を走らせて、`State#` の副作用を終えることを指す。
その結果は、まだ求めていない値のことがある。
[ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) のほかの決まり (`State#` を消すこと、`effective_arity == 0`、欄が二つ以上の組、和) は変えない。

### 3. 組を作る式

値が一つの組を作る式は、`State#` の側の副作用を先に行い、その後に値を返す。

- 値の式は、関数の引数と同じ規則で遅らせる。
- 配列と `MutVar#` の読み (`PrimOp::ArrayGet`) は、その場で読む。読みを遅らせると、後の書き込みが見えるからである。読んだ要素は求めない。
- 欄が値が一つの組のときは、その組を返す式をその場で走らせる。

### 4. 組を分解する式

値が一つの組を分解する式は、組を返す式を走らせ、結果を求めずに変数へ置く。
結果を求めるのは、欄のパターンが求めるときだけである。
変数と `_` は求めず、`!x` と構成子のパターンは求める。

- `case`、`let !`、ガードの `パターン <- 式` は、結果を求めずに変数へ束縛する。
- 値が一つの組を受け取る関数には、求めていない結果を渡す。引数が正格であるという印は、この型の引数に付けない。引数の式は、関数を呼ぶ前に走らせる。試作は、クロージャの呼び出しの結果を渡すときだけ、まだ走らせずに渡している。
- 組を返す関数の呼び出しを変数へ置くときも、`force` で囲まない。
- `let !` を、関数やほかの束縛と同じ `let` に書くと、束縛は一つの再帰の組になる。このときは、右辺の結果を `_UTuple1` のセルに入れて変数で分ける。セルがないと、右辺を走らせることと、欄を求めることを区別できない。

### 5. `Control.Monad.ST.Unsafe`

`unsafeIOToST` と `unsafeSTToIO` を、結果を求めない変換として定義する。

```haskell
unsafeIOToST :: IO a -> ST s a
unsafeIOToST m = ST (prim'unsafeCoerce m)

unsafeSTToIO :: ST s a -> IO a
unsafeSTToIO (ST f) = prim'unsafeCoerce f
```

`IO a` と、`ST` の構築子の中の関数は、どちらも、走らせると求めていない値を返すので、値の表しかたが同じである。

### 6. 仕様書

`docs/specifications.md` を次のとおり変える。

- `Control.Monad.ST` の行の「`ST s a` は `IO a` の `newtype` で」を、`GHC.ST` の定義 (`State# s -> (# State# s, a #)` の `newtype`) に合わせて直す。
- 非ボックスの組の説明に、値が一つの組は中身を求めずに返すことを足す。

## 実装しないこと

- 増えた命令の数を減らすこと。求め終わっていると分かる式を遅らせない、などの最適化は、必要になってから別の ADR で扱う。
- 欄が二つ以上の組と、非ボックスの和を変えること。これらの欄は、[ADR 0130](0130-force-unboxed-tuple-sum-scrutinees.md) の I3 のとおり、今も求めずに持つ。
- `unsafeInterleaveST` を変えること。

## 型とデータ構造

`languages/haskell/src/lower.rs` に、次の判定と区別を足す。
中間表現の型は変えない。

```rust
/// `State#` を除いた欄が一つで、その欄が持ち上げられた型か、入れ子の同じ組であるか。
fn is_lazy_single(ty: &Ty) -> bool;

/// 局所のパターン束縛の右辺の種類。今の `bool` を置き換える。
enum Rhs {
    Lifted,
    Unlifted,
    LazySingle,
}

struct Out {
    /// `unlifted_ret_funcs` のうち、結果が `is_lazy_single` のもの。
    lazy_single_funcs: BTreeSet<String>,
    // ほかは同じ
}
```

## 不変条件

- I1: 値が一つの組を作る式と分解する式は、欄のパターンが求めるときのほかに、中身を求めない。
- I2: 組を求めると、`State#` の副作用は、中身を使わなくても、書いた順に一度ずつ行われる。
- I3: 配列と `MutVar#` の読みは、読んだ時の要素を返す。後の書き込みは、その結果を変えない。
- I4: 中身の計算は、何度使っても一度だけ行う。

表の `one` は、`one x = (# x #)` である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `runST (pure undefined >>= \_ -> pure "ok")` | `"ok"` | I1 |
| `case one undefined of (# _ #) -> ()` | `()` | I1 |
| `case one undefined of (# !x #) -> ()` | `undefined` の誤り | I1 |
| `let !(# x #) = one undefined in ()` | `()` | I1 |
| ガードの `(# _ #) <- one undefined` | 成り立ち、誤りにならない | I1 |
| `(# s, (# undefined #) #)` を `(# _, (# _ #) #)` で分ける | 誤りにならない | I1 |
| `runST (ST (\_ -> error "e") >> pure ())` (組を返す前の誤り) | `e` の誤り | I2 |
| `modifySTRef` の結果を `fmap (const undefined)` で変え、使わない | 書き込みは行われる | I1, I2 |
| 要素を読み、同じ場所に書き、もう一度読む | 前の値と後の値 | I3 |
| `(# s, f x #)` の中身を二度使う | `f x` を一度だけ計算する | I4 |

## 受けいれ条件

- A1: 調査に使ったプログラムの出力が、最適化ありでもなしでも、GHC 9.10.3 の出力と 1 バイトも違わない。
- A2: `languages/haskell` の今あるテストが通る。
- A3: `adr0205_i2_copied_elements_are_lazy` が、`#[ignore]` を外して通る。

## テスト設計

- `languages/haskell/tests/adr0292.rs` に置く。
- `adr0292_i1_i2_i3_a1_single_results_match_ghc` は、調査に使ったプログラムを `tests/fixtures/lazy-single/main.hs` に置き、GHC の出力を書いた `main.txt` と比べる。最適化ありとなしの両方で動かす。
- `adr0292_i4_a_result_is_evaluated_once` は、中身の計算に `Debug.Trace.trace` を置き、二度使っても標準エラー出力に一行だけ出ることを確かめる。
- A2 と A3 は、CI の今あるテストで確かめる。A3 のテストは、`#[ignore = "needs ADR 0292"]` を外す。出力のハッシュを固定したテスト (`adr0180_i7`、`adr0221_i11`) は、出力が変わったプログラムの値を書き直す。

## トレードオフ

- 組に入れる値を計算する式は、遅くなる。求めた値を返す今の形は速いが、GHC で動くプログラムを止める。
- 使わないと分かる中身だけを求めない案は採らない。組を返す関数と使う側が別のモジュールにあると、使うかどうかが分からない。
- 組をいつもセルに入れる案は採らない。今の `force` のままで意味は合うが、`ST` の動作のたびにセルを作り、[ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) の目的を失う。
- 求めていない値がメモリーに残ることがある。`fmap` を重ねると、使うまで計算がたまる。GHC の `ST` も、同じ定義なので同じようにたまる。

## 参考文献

- [ADR 0125: State# 幽霊トークン消去と UnboxedTuples / UnboxedSums の非ボックス化](0125-unboxed-tuples-sums-and-state-token-elimination.md)
- [ADR 0130](0130-force-unboxed-tuple-sum-scrutinees.md)
- [ADR 0205](0205-add-haskell-arrays.md)
- GHC User's Guide, "Unboxed types and primitive operations", <https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/primitives.html>
