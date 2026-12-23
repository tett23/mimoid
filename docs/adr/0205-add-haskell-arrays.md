# ADR 0205: Haskell の配列を、base と array のソースから作る

Status: superseded-pending [{"part":"自分を引く配列のメモリが終わりまで返らないと仕様書に書くこと","by":["docs/adr/0209-reclaim-cyclic-lazy-values.md"],"kind":"replace"}]

## 文脈

mimoid の `Data.Array` は、`listArray`、`bounds`、`(!)`、`elems` の 4 個の関数だけを持つ。
添字は `Int` だけで、要素は、配列を作るときに全て求める。
そのため、表の中から自分の表を引く動的計画法のような、Haskell 2010 の報告書にある書きかたが動かない。
`Data.Array.Unboxed` も 3 個の関数だけで、書き換えられる配列のモジュールは無い。

golem は、`Data.Array` を 4 個、`Data.Array.Unboxed` を 3 個のファイルで import し、今の mimoid に無い `assocs` と `inRange` も使う。
alex の生成物は、`array` と、`Data.Array.Base` の `unsafeAt` を使う。

この ADR は、配列のモジュールを、GHC 9.10.3 が持つ base 4.20 と array 0.5.8.0 に合わせる。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルド、GHC 9.10.3、base 4.20.2.0（ghc-internal 9.1003.0）、array 0.5.8.0 である。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使われかた

golem の全体が固定する外部の 157 パッケージのうち、試験も含むソースで import する数は、次のとおりである。

| モジュール | パッケージ |
| --- | ---: |
| `Data.Ix` | 15 |
| `Data.Array.Unboxed` | 6 |
| `Data.Array` | 5 |
| `Data.Array.IArray` | 4 |
| `Data.Array.Base` | 4 |
| `GHC.Arr` | 2 |
| `Data.Array.ST`、`Data.Array.Storable` | 0 |

peg-hs の実行時のライブラリも、`Data.Array` と `Data.Array.Unboxed` を使う。

### 今の作りとの違い

| プログラム | GHC | 今の mimoid |
| --- | --- | --- |
| `listArray (0, 1) [1, undefined] ! 0` | `1` | 異常終了（終了コード 133） |
| `listArray (0, 2) "ab" ! 0` | `'a'` | リストが短い誤り |
| `listArray ((0, 0), (1, 1)) …` | 動く | 型の誤り |
| `array`、`accumArray`、`//`、`assocs`、`ixmap`、`fmap` | 動く | 名前かインスタンスが無い |

比較のプログラムは 13 本作った。
今の mimoid で GHC と同じ出力になるものは、無い。

### 箱に入れた配列のソース

`Data.Array` の中身は、base の `GHC.Internal.Arr`（コメントを含めて 661 行）と `GHC.Internal.Ix` にある。
前処理は要らない。
型クラスは、引数が一つの `Ix` だけである。

import を公開のモジュールに変えた写しを作ると、型検査を通った。
そのために変えたのは、次の所である。

| 変えた所 | 理由 |
| --- | --- |
| 7 個の関数の、波括弧の中の改行 | 構文の誤り。[ADR 0204](0204-compile-alex-and-happy-output.md) の 1 節が直す |
| `Array#`、`indexArray#`、`unsafeFreezeArray#`、`unsafeThawArray#`、`sameMutableArray#` を補った | 今の `GHC.Exts` に無い |
| `Ix` の `Word`、`Integer`、`Natural` のインスタンスを除いた | 今は `Int` の別名で、インスタンスが重なる |
| 引数が 6 個以上の組と、`Solo` のインスタンスを除いた | 試す量を減らすため。要るかは確かめていない |
| `default ()` を除いた | 構文の誤り。[ADR 0221](0221-support-the-rest-of-ghc2021.md) が `default` の宣言を足す |
| 書き換えの規則（`RULES`）を除いた | 読み飛ばすので、結果は変わらない |

写しで、二つのプログラムの出力は GHC と一致した。
一つは、`array`、`//`、`accumArray`、`accum`、`ixmap`、2 次元の添字、`Show`、`Ord` を使う。
もう一つは、要素の中から自分の配列を引く `fibs`、`undefined` の要素、一部の要素だけを与えた `array` を使う。
範囲の外の添字と、与えていない要素は、どちらも異常終了になった。
文面は、今の mimoid では比べられない。

`ST` の中で書き換える `STArray` のふるいも、10 万までの素数を正しく数えた。

### 自分を引く配列のメモリ

要素が自分の配列を引く配列を、100 要素で作り続け、最大のメモリを測った。

| 作った数 | 自分を引く | 自分を引かない |
| --- | ---: | ---: |
| 5,000 個 | 116.1 MB | 1.3 MB |
| 20,000 個 | 460.7 MB | 1.3 MB |

配列が要素を指し、求めていない要素が配列を指すので、参照の数が 0 にならない。
自分を引くリストでも同じことが起こるので、配列に限らない、今の mimoid の制限と見られる（推測）。
1 個につき約 23 KB が、プログラムの終わりまで残る。

### 箱に入れない配列のソース

`UArray`、`STUArray` と、それを使うための `IArray`、`MArray` のクラスは、array の `Data.Array.Base`（1,815 行）にある。
`IArray` は二つ、`MArray` は三つの引数を持つ型クラスなので、今の mimoid は型検査できない。
[ADR 0221](0221-support-the-rest-of-ghc2021.md) の段 2a が、複数の引数の型クラスを足す。

構文だけは、確かめられた。
通らないのは、波括弧の中の改行と、C の `memcpy` の `foreign import` だけだった。
改行を直し、`foreign import` を除くと、全ての宣言が構文を通った。

中身の計算は、`Int` に固定した写しで確かめた。
今の `GHC.Exts` には、32 ビットの読み書きがある。
二つを組にして 64 ビットの値を読み書きすると、`minBound`、`maxBound`、`-1`、`4294967296` などが、書いたとおりに読めた。

### 速さ

命令数を測った。
カーネルの命令を含む数である。

| プログラム | 今の `Data.Array` | base の写し |
| --- | ---: | ---: |
| 1000 個の配列を 22 万回引く | 219.9 億 | 232.9 億（1.06 倍） |
| 1000 個の配列を 200 回作り、一つを読む | 120.8 億 | 44.8 億（0.37 倍） |

作るほうが速いのは、使わない要素を求めないためと見られる（推測）。

4096 個の `Int` を、読み、計算し、書くことを 200 周する、`ST` のプログラムも測った。

| 版 | 命令数 |
| --- | ---: |
| `STUArray` の `Int` に固定した写し。64 ビットを二つに分けて読み書きする | 1,480 億 |
| base の `STArray` の写し | 1,511 億から 1,537 億 |

二つの差は小さい。
1 回の読み書きにつき約 18 万の命令がかかり、時間の 8 割がカーネルである。
値を求めるたびに、継続スタックの塊を `mmap` で取り、すぐに返すためと見られる（推測）。
[ADR 0222](0222-allocate-large-blocks-from-spans.md) が、これを直す。
その後では、この比は変わりうる。

`--emit mcor` の CPU 時間は、写しを使うプログラムが 2.62 秒、今の `Data.Array` を使う小さなプログラムが 1.96 秒だった。

## 実装すること

### 1. `Data.Ix` と `Data.Array` を、base のソースから作る

`GHC.Internal.Ix` から `Data.Ix` と `GHC.Ix` を、`GHC.Internal.Arr` から `GHC.Arr` を作る。
`Data.Array` は、array 0.5.8.0 のソースから作る。
公開の名前とインスタンスを、全て持つ。

`Array` の `Foldable` と `Traversable` のインスタンスは、base では `Data.Foldable` と `Data.Traversable` の側にある。
mimoid では、`GHC.Arr` の側に置く。
`Data.Foldable` を import するだけのプログラムが、配列のソースを読み込まないようにするためである。
配列を使うプログラムは、必ず `GHC.Arr` を読み込むので、見える範囲は変わらない。
`Read` のインスタンスも、`GHC.Arr` の側に置く。

今の `Data.Array` と `Data.Ix` は、消す。
要素が足りない `listArray` は、作るときの誤りから、その要素を引いたときの例外に変わる。

### 2. `Data.Array.Base` と、その上のモジュールを、array のソースから作る

次のモジュールを、array 0.5.8.0 のソースから作る。

- `Data.Array.Base`、`Data.Array.IArray`、`Data.Array.Unboxed`
- `Data.Array.MArray`、`Data.Array.ST`、`Data.Array.IO`、`Data.Array.Unsafe`
- `Data.Array.MArray.Safe`、`Data.Array.ST.Safe`、`Data.Array.IO.Safe`
- `GHC.IOArray`（base から）

`UArray` と `STUArray` の要素の型は、`Bool`、`Char`、`Int`、`Word`、`Float`、`Double`、`Int8` から `Int64`、`Word8` から `Word64` の 14 個である。
今の `UArray` は、どの型の要素でも受け取る。
14 個のほかの型を入れたプログラムは、GHC と同じく、インスタンスが無い誤りに変わる。

次のものは持たない。

- `Ptr`、`FunPtr`、`StablePtr` の要素。
  mimoid の `Ptr` は、番地ではなく三つの値の組なので、バイト列に入らない。
- `hGetArray` と `hPutArray`。
- `Control.Monad.ST.Lazy` の `MArray` のインスタンス。
  そのモジュールが無い。

### 3. `GHC.Exts` に足す演算

| 種類 | 名前 |
| --- | --- |
| 配列 | `Array#`、`indexArray#`、`unsafeFreezeArray#`、`unsafeThawArray#`、`sizeofArray#`、`sameMutableArray#`、`copyArray#`、`cloneArray#`、`freezeArray#`、`thawArray#` |
| バイト列の種類 | `unsafeFreezeByteArray#`、`unsafeThawByteArray#`、`sizeofMutableByteArray#`、`getSizeofMutableByteArray#`、`sameMutableByteArray#`、`copyByteArray#` |
| バイト列の読み書き | `index…Array#`、`read…Array#`、`write…Array#`。`…` は `Char`、`WideChar`、`Int`、`Word`、`Float`、`Double`、`Int8` から `Int64`、`Word8` から `Word64` の 14 個 |

値は、低いほうのバイトから並べる。
16 ビットは 8 ビットの演算を二つ、64 ビットは 32 ビットの演算を二つ使って読み書きする。
`Double` は、[ADR 0181](0181-match-ghc-floating-point-functions.md) の `castDoubleToWord64` と `castWord64ToDouble` で、`Float` は `castFloatToWord32` と `castWord32ToFloat` で変える。
中間表現とバックエンドには、演算を足さない。

位置の範囲は、今の演算と同じく調べる。
`unsafeAt` に範囲の外の添字を渡すと、GHC では何が起こるか決まっていないが、mimoid では止まる。

### 4. 取り込みかた

`scripts/import-array.sh` が、[ADR 0199](0199-complete-haskell-containers.md) の 1 節と同じ手順で作る。
array の配布物の SHA-256 は `3a022dd6ac608d678f404db0b44fc9849c67dea19702eb3b82f358744f65e66b` である。
`GHC.Internal.Arr`、`GHC.Internal.Ix`、`GHC.Internal.IOArray` は、base ではなく、ghc-internal 9.1003.0 の配布物にある。
その SHA-256 は `30f27e5331d1bcc0dc666234538937719020f03aa190346b144dfaad81e6c48c` である。

`scripts/array.patch` に入れてよい変更は、次のものだけである。

- import を、公開のモジュールの名前に変えること。
- 書き換えの規則と、2 節で持たないとしたものを除くこと。
- 0221 が `default` の宣言を足す前に段 1 を入れるときは、`GHC.Arr` の `default ()` を除くこと。
  型の決まらない数を誤りにするだけの宣言なので、結果は変わらない。
- C の `memcpy` を使う `freeze` と `thaw` の写しを、`copyMutableByteArray#` に変えること。
- 1 節のインスタンスを足すこと。
- 計測で遅いと分かった関数を、結果を変えずに書き直すこと。

`languages/haskell/lib/NOTICE` に、array と ghc-internal の版、取り込んだファイル、変えた所、ライセンスの全文を書く。
array のライセンスは、BSD-3 の形のものと、Haskell 98 Report から取った所のものの二つである。

array の `unsafeFreeze` と `unsafeThaw` は、書き換えの規則が無いと、配列を写す。
mimoid は規則を読み飛ばすので、結果は同じで、写す時間がかかる。
`runSTArray` と `runSTUArray` は、写さない関数を直接に呼ぶので、かからない。
仕様書に、このことを書く。

### 段

| 段 | 入れるもの | 先に要るもの |
| --- | --- | --- |
| 1 | 1 節と、3 節の「配列」の行 | [ADR 0204](0204-compile-alex-and-happy-output.md) の段 1、下の表の段 1 の行 |
| 2 | 2 節と、3 節の残り | 段 1、0204 の段 2、下の表の段 2 の行 |

| 先に要る ADR | 段 | 理由 |
| --- | --- | --- |
| [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) | 1 | `Word` の `Ix` のインスタンス。段 2 では、幅ごとの要素の型 |
| [ADR 0175](0175-make-haskell-integer-exact.md) | 1 | `Integer` と `Natural` の `Ix` のインスタンス |
| [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) | 1 | 範囲の外の添字の例外 |
| [ADR 0197](0197-complete-the-general-haskell-modules.md) | 1 | `Foldable` と `Traversable` の残りのメソッド、大きい組の `Show`。`Read` のインスタンスは、`Read` を足す段の後に足す |
| [ADR 0200](0200-add-nonempty-and-foldable1.md) | 1 | `Solo` を足すなら、その `Ix` のインスタンス。無ければ、インスタンスをパッチで除く |
| [ADR 0204](0204-compile-alex-and-happy-output.md) の段 2 | 2 | `neWord#`、`xor#`、`uncheckedIShiftL#`、`uncheckedIShiftRL#`、`uncheckedIShiftRA#`。`Bool` の配列が使う |
| [ADR 0181](0181-match-ghc-floating-point-functions.md) | 2 | 小数とビットの変換 |
| [ADR 0221](0221-support-the-rest-of-ghc2021.md) の段 2a と段 3 | 2 | 複数の引数の型クラスと、`MArray (STUArray s) e (ST s) =>` の形の制約 |

段 1 と段 2 の間は、今の `Data.Array.Unboxed` を残す。
alex の生成物に要る `Data.Array.Base` の `unsafeAt` は、段 1 で、`Data.Array.Base` から `GHC.Arr` のものを公開する。
段 2 で、クラスのメソッドに置き換える。
`unsafeAt` を `Array` だけに使うプログラムの結果は、変わらない。

### 仕様書

[仕様](../specifications.md)の Haskell の基本ライブラリの表の、`Data.Array`、`Data.Array.Unboxed`、`Data.Ix` の行を書き換え、足したモジュールの行を加える。
持たないものと、`unsafeFreeze` が写すことも書く。
自分を引く配列のメモリが、プログラムの終わりまで返らないことも書く。

### ほかの ADR との関係

- [ADR 0135](0135-expand-hs-base-library-for-peg-hs.md) が足した `Data.Array` と、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) が足した `Data.Array.Unboxed` を置き換える。
- [ADR 0202](0202-add-haskell-data-time-and-data-fixed.md) が足す `deriving Ix` は、この ADR の `Ix` のクラスを使う。
  メソッドの名前は、今と同じである。
- `Data.Array.Byte` は、変えない。

## 実装しないこと

- `Data.Array.Storable` と `Data.Array.Storable.Safe`。
  157 パッケージのうち、使うものは無い。
- `Control.Monad.ST.Lazy`。
- 64 ビットの読み書きを一度に行う演算を、中間表現に足すこと。
  A5 を満たさないときに、別の ADR で決める。
- 融合の規則。
- 循環した値の回収。
  自分を引く配列のメモリは、返らない。

## 型とデータ構造

```haskell
-- languages/haskell/lib/GHC/Arr.hs (from base 4.20)
data Array i e = Array !i !i !Int (Array# e)
data STArray s i e = STArray !i !i !Int (MutableArray# s e)

-- languages/haskell/lib/Data/Array/Base.hs (from array 0.5.8.0)
data UArray i e = UArray !i !i !Int ByteArray#
data STUArray s i e = STUArray !i !i !Int (MutableByteArray# s)
```

`Array#` は、中身が同じ `MutableArray#` の別名とする。
`unsafeFreezeArray#` は、写さずに型だけを変える。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 1 節と 2 節のモジュールの公開の関数の結果は、base 4.20 と array 0.5.8.0 と一致する。
  2 節で持たないとしたものを除く。
- I2: `Array` の要素は、使うまで求めない。
  `UArray` の要素は、配列を作るときに求める。
- I3: 範囲の外の添字と、与えていない要素は、GHC と同じ種類と文面の例外になる。
- I4: `freeze` した配列は、元の配列を後で書き換えても変わらない。
- I5: 14 個の要素の型の値は、書いたとおりに読める。
- I6: `scripts/import-array.sh` をもう一度動かすと、コミットしたファイルと同じものができる。
- I7: 配列のモジュールを import しないプログラムの出力は、変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `a = listArray (0, n) [… a ! (i - 1) …]` の動的計画法 | 動く | I2 |
| `listArray (0, 1) [1, undefined] ! 0` を、`Array` と `UArray` で | `1`、例外 | I2 |
| `array (0, 2) [(0, 'a'), (2, 'c')] ! 2`、`! 1` | `'c'`、`(Array.!): undefined array element` | I2、I3 |
| `array (0, 3) [(1, 5)] :: UArray Int Int` | 残りは `0` | I1 |
| `listArray (0, 2 :: Int) "abc" ! 3` | `Ix{Int}.index` で始まる文面の例外 | I3 |
| `listArray ((0, 0), (1, 1)) "abcd" ! (2, 0)` | `Error in array index` | I3 |
| `accumArray`、`accum`、`//`、`ixmap`、`amap`、`fmap` | GHC と同じ | I1 |
| `range ((1, 2), (2, 1))`、`rangeSize` | `[]`、`0` | I1 |
| `runSTUArray` の `Bool` のふるい | GHC と同じ | I1、I5 |
| `freeze` の後に、元を書き換える | 凍らせたほうは変わらない | I4 |
| `UArray` の `-0.0`、`1/0`、`minBound :: Int64`、`maxBound :: Word64`、`'\1114111'` | 同じ値 | I5 |
| `(IArray a Int) => a Int Int -> Int` を、`Array` と `UArray` で呼ぶ | 動く | I1 |
| `listArray (0, 0) ["x"] :: UArray Int String` | インスタンスが無い誤り | I1 |

## 受けいれ条件

- A1: 13 本のプログラムのうち、段までに入れたものを使うものの出力が、GHC と一致する。
- A2: 公開の名前を、GHC の型を注釈にして参照すると、型検査を通る。
- A3: A1 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A4: 1000 個の `Array Int Int` を 22 万回引くプログラムの命令数は、段 1 の後に、段 1 の直前の 1.15 倍を超えない。
  写しで測った 1.06 倍に、揺れと、範囲の外の例外の分の余裕を足した。
- A5: 段 2 の後に、peg-hs の実行時のライブラリの計測の命令数は、段 2 の直前の 1.05 倍を超えない。
- A6: `languages/haskell/tests/e2e.rs` と `adr0135.rs` の、配列を使う試験が、変えずに通る。

A4 と A5 は、結果を待たずに issue に記録する仕組みにつなぐ。
A5 を満たさないときは、まず、`Int`、`Word8`、`Word16`、`Word32` の `UArray` の `(!)` と `unsafeAt` に、[ADR 0201](0201-add-haskell-monad-transformers.md) の `SPECIALIZE` の指定を足す。

## テスト設計

13 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0205/programs.txt` にある。
`languages/haskell/tests/fixtures/array/` に移し、GHC の出力を隣に置く。
写しを作った `port.py` と、測ったプログラムも、同じ場所にある。

`languages/haskell/tests/adr0205.rs` に、次の試験を置く。

- `adr0205_i1_matches_base_and_array`
- `adr0205_i2_boxed_elements_are_lazy_and_unboxed_are_strict`
- `adr0205_i3_index_errors`
- `adr0205_i4_freeze_copies`
- `adr0205_i5_element_types_round_trip`
- `adr0205_i6_import_script_is_reproducible`: 取得が要るので、毎回の CI ではなく、手で動かす。
- `adr0205_i7_no_change_without_arrays`

I5 には、14 個の型の、境界の値と乱数の値を、`STUArray` に書いて読む試験も置く。

## トレードオフ

### 取り込むか、自分で書くか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| base と array のソースを取り込む（この案） | スクリプトをもう一度動かす。約 2,500 行が増える（推測） | 引くのは今の 1.06 倍、作るのは 0.37 倍 | BSD-3 と Haskell 98 Report の表示 |
| 今のモジュールに、足りない関数を書き足す | `Ix` の一般の添字と、遅延した要素のために、型と全ての関数を書き直す。array の約 30 個のクラスのメソッドも書く | 変わらない見込み（推測） | 無し |
| `UArray` を、要素を先に求める `Array` として作る | バイト列の演算が要らない。`castSTUArray` を作れない | 今の計測では、箱に入れない版とほとんど同じ | 無し |

箱に入れた配列は、写しが型検査を通り、GHC と同じ結果になった。
そのため、取り込むほうを選ぶ。

箱に入れない配列は、クラスを型検査できていない。
段 2 に進むときに、写しが型検査を通るかを、初めに確かめる。
通らない所があり、その機能が一般のコードに要らないものなら、パッチで書き換える。
それでも通らなければ、段 2 をこの ADR の範囲から外し、別の ADR で決め直す。

### 自分を引く配列のメモリが返らないこと

自分を引く配列は、この ADR が新しく動かす、主な使いかたの一つである。
一度だけ作る表なら、返らなくても困らない。
何度も作り直すプログラムは、上の調査のとおり、メモリを使い続ける。
今は異常終了するプログラムなので、動くほうを選び、制限を仕様書に書く。
循環の回収は、配列だけでは決められないので、この ADR では扱わない。

### 一般のコードに役立つか

一般のコードに役立つ。
`Data.Array` は Haskell 2010 の標準のモジュールである。
配列のモジュールを使うパッケージは 157 のうち 12、`Data.Ix` は 15 である。
`Data.Array.ST` を使うパッケージは無いが、小さなプログラムではよく使われると見られる（推測）。

golem だけのためなら、`assocs` と `inRange` を足せば足りる。
その案は、遅延した要素と、`Int` のほかの添字が無いまま残るので、選ばない。

### 段 1 だけを入れ、`UArray` を待つ案

段 1 は、0221 を待たずに入れられる。
そのため、段を分けた。
二つを一つの ADR にするのは、`Data.Array.IArray` が、`Data.Array` の型を同じクラスで扱うためである。

## 参考文献

- [array 0.5.8.0](https://hackage.haskell.org/package/array-0.5.8.0)
- [GHC.Arr（base 4.20）](https://hackage.haskell.org/package/base-4.20.2.0/docs/GHC-Arr.html)
- [Data.Ix（base 4.20）](https://hackage.haskell.org/package/base-4.20.2.0/docs/Data-Ix.html)
- [Haskell 2010 Report: 14 Data.Array](https://www.haskell.org/onlinereport/haskell2010/haskellch14.html)
- [Haskell 2010 Report: 19 Data.Ix](https://www.haskell.org/onlinereport/haskell2010/haskellch19.html)
