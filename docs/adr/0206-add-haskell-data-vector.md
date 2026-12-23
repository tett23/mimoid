# ADR 0206: Haskell の `Data.Vector` と `Data.Vector.Unboxed` を、mimoid のライブラリに書く

Status: superseded-pending [{"part":"1 節の、`NFData` と `NFData1` のインスタンスを除く文","by":["docs/adr/0211-add-mtl-classes-and-control-deepseq.md"],"kind":"replace"}]

## 文脈

vector は、位置で引ける列を扱う、Haskell で最も使われるパッケージの一つである。
GHC には付属しないが、多くのパッケージが使う。

golem-layout は、行の組みかたを決める `Golem.Layout.KnuthPlass` の一つのモジュールだけで、`Data.Vector` を使う。
使う名前は、`fromList`、`length`、`unsafeIndex`、`scanl'` である。
名前だけで数えると、このモジュールが通れば、これに頼るものも含めて 13 個のモジュールが通るようになる。
golem の全体では、`Data.Vector` と `Data.Vector.Unboxed` と、その書き換えられる版を、9 個の製品のファイルが使う。
ほかに 2 個のファイルが、`Data.Vector.Storable` を使う。

vector のソースは、今の mimoid が誤りにすると決めた型の機能を使う。
そのため、この ADR は、vector 0.13.2.0 と同じ名前と結果のモジュールを、mimoid のライブラリに自分で書く。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルド、GHC 9.10.3、vector 0.13.2.0、primitive 0.9.1.0、vector-stream 0.1.0.1 である。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使われかた

golem の全体が固定する外部の 157 パッケージのうち、試験も含むソースで import する数は、次のとおりである。
vector と primitive の自身は除く。

| モジュール | パッケージ |
| --- | ---: |
| `Data.Vector` | 12 |
| `Data.Vector.Generic` | 10 |
| `Data.Vector.Unboxed` | 9 |
| `Data.Vector.Storable`、`Control.Monad.Primitive` | 7 |
| `Data.Vector.Primitive` | 5 |
| `Data.Vector.Generic.Mutable`、`Data.Primitive.Types`、`Data.Primitive.ByteArray` | 4 |
| `Data.Vector.Mutable`、`Data.Vector.Strict` | 2 |
| `Data.Vector.Unboxed.Mutable` | 1 |

試験とベンチマークを除いて、vector と primitive のモジュールのうち、`Data.Vector`、`.Strict`、`.Unboxed` とその書き換えられる版だけを使うパッケージは、4 個だけである。
indexed-traversable-instances、lens-aeson、text-rope、witherable である。
aeson、JuicyPixels、lens などの残りは、`Data.Vector.Generic` か primitive も使う。

### vector のソース

vector のソースは、次の機能を使う。

| 使う機能 | 使う所 | mimoid の状態 |
| --- | --- | --- |
| 二つの引数の型クラス `Vector v a` | 全てのモジュール | [ADR 0221](0221-support-the-rest-of-ghc2021.md) の段 2a が足す |
| 単射の注釈を持つ型族 `type family Mutable v = mv \| mv -> v` | `Data.Vector.Generic.Base` | [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) が、誤りにすると決めた |
| データ族 `data family Vector a` | `Data.Vector.Unboxed` | 同じ |
| 構築子の中の、外に出ない型 | `Data.Stream.Monadic` | 0221 の段 4 が足す |

`Data.Vector.Generic` と `Data.Vector.Generic.Mutable` の関数は、mimoid の構文を通った。
通らないのは、型族、データ族と、修飾したクラスの名前を使うインスタンスだった。
型検査は、二つの引数の型クラスが無いので、試せない。

`Data.Vector` の関数は、`Data.Vector.Generic` の関数を呼ぶだけのものが多い。
その関数は、列を「一つ取る」計算に変え、計算をつなぎ、最後に配列に戻す。
GHC は、書き換えの規則で途中の変換を消す。
mimoid は、書き換えの規則を読み飛ばす。

### 自分で書いた試作

箱に入れた `Vector` を、開始の位置、長さ、`Array#` の三つの組として書いた。
`fromList`、`generate`、`map`、`imap`、`zipWith`、`scanl`、`foldl'`、`foldr`、`filter`、`slice`、`(!)`、`Show` を、直接の繰り返しで書いた。
10 行を出力する比較のプログラムの結果は、GHC で vector を使ったものと一致した。
比較には、`undefined` の要素を持つ列と、自分の要素を引く `generate` を含む。

1000 要素の列を作り、`map` し、`foldl'` することを 50 回繰り返し、命令数を測った。
カーネルの命令を含む数である。

| 版 | 命令数 |
| --- | ---: |
| 直接の繰り返し | 71.4 億 |
| 「一つ取る」計算につないでから配列に戻す | 81.1 億 |
| リストの `map` と `foldl'` | 49.3 億 |
| 列を作り、長さだけを見る | 11.0 億 |

つなぐ版は、直接の版の 1.14 倍だった。
試作のつなぐ版は、vector のソースより段が少ないので、ソースを取り込むと、差はもっと大きい見込みである（推測）。

箱に入れない `Vector` は、要素の型ごとに入れかたを変える必要がある。
データ族の代わりに、バイト列か、二つの入れ物の組を表す普通の型を使う試作を書いた。
`(Int, (Bool, Int))` のような入れ子の組を、正しく書いて読めた。

### 自分を引く列のメモリ

要素が自分の列を引く `generate` を、100 要素で作り続け、最大のメモリを測った。
500 個で 12.7 MB、5,000 個で 115.9 MB だった。
1 個につき約 23 KB が、プログラムの終わりまで残る。
[ADR 0205](0205-add-haskell-arrays.md) の、自分を引く配列とほぼ同じ量で、理由も同じ循環と見られる（推測）。

## 実装すること

### 1. `Data.Vector`

`Data.Vector` を、`languages/haskell/lib/Data/Vector.hs` に書く。
vector 0.13.2.0 の公開の名前のうち、次のものを除く全てを持つ。

| 持たない名前 | 理由 |
| --- | --- |
| `convert` | `Data.Vector.Generic` のクラスが要る |
| `toArray`、`fromArray`、`toArraySlice`、`unsafeFromArraySlice` | primitive の `Array` の型が要る |

インスタンスは、vector が持つもののうち、`NFData`、`NFData1`、`Data` と、`Data.Vector.Generic` のクラスのものを除く全てを持つ。
`Eq`、`Ord`、`Show`、`Read`、`Functor`、`Foldable`、`Traversable`、`Applicative`、`Monad`、`Alternative`、`MonadPlus`、`MonadFail`、`MonadFix`、`MonadZip`、`Semigroup`、`Monoid`、`IsList`、`Eq1`、`Ord1`、`Read1`、`Show1` である。

持たない名前を `import Data.Vector (convert)` のように書いたときは、mimoid [ADR 0236](0236-reject-unknown-names-in-haskell-import-lists.md) の決まりに従い、誤りにする。
`V.convert` のように修飾して使ったときは、今と同じく、名前が無い誤りになる。

結果は、次の点も vector に合わせる。

- 要素は、使うまで求めない。
  名前の終わりに `'` の付く関数は、求めてから入れる。
- `slice`、`take`、`drop`、`tail` などは、要素を写さず、同じ配列を指す。
- 負の長さを渡した `generate` と `replicate` は、空の列になる。
- 範囲の外の添字は、`index out of bounds (5,3)` の形の `ErrorCall` になる。
  `slice` は `invalid slice (2,3,3)`、空の列の `maximum` は `empty stream` である。
  `slice i n` の検査は、vector と同じく、長さから引いて比べる。
  足して比べると桁があふれ、`V.slice 1 maxBound v` が通る。
  文面の後に続く、呼び出しの場所の行は、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の決まりに従う。
- `unsafeIndex` などの、範囲を調べない関数に、範囲の外の添字を渡すと、GHC では何が起こるか決まっていない。
  mimoid は、配列の演算が範囲を調べるので、止まるか、切り出す前の配列の別の要素になる。

### 2. `Data.Vector.Mutable` と、列の書き換え

次のものを足す。

- `Data.Vector.Mutable` の、公開の名前の全て。
  `toMutableArray` と `fromMutableArray` は除く。
- `Control.Monad.Primitive` の、`PrimMonad(..)`、`PrimBase(..)`、`RealWorld`、`primitive_`、`stToPrim`、`ioToPrim`、`primToPrim`、`primToST`、`primToIO`、`unsafePrimToPrim`、`unsafePrimToST`、`unsafePrimToIO`、`unsafeInlineST`、`unsafeInlineIO`。

`PrimMonad` は、primitive と同じ形の、関連型 `PrimState m` を持つクラスである。
`ST` と `IO` と、[ADR 0201](0201-add-haskell-monad-transformers.md) の変換子に、インスタンスを置く。

1 節の `Data.Vector` の名前のうち、`create`、`createT`、`modify`、`freeze`、`thaw`、`copy`、`unsafeFreeze`、`unsafeThaw`、`unsafeCopy` は、この節と一緒に足す。

`MV.slice` は、元の列と同じ配列を指す。
`freeze` と `thaw` は写す。

### 3. `Data.Vector.Unboxed` と `Data.Vector.Unboxed.Mutable`

箱に入れない列を、次の型で表す。

```haskell
data Rep s = Bytes (MutableByteArray# s) | Pair (Rep s) (Rep s) | NoRep
```

`Unbox` は、引数が一つの型クラスとし、要素の型から、入れ物の作りかた、読みかた、書きかたを決める。
公開するのは名前だけで、メソッドは公開しない。

| 要素の型 | 入れ物 |
| --- | --- |
| `Int`、`Word`、`Int8` から `Int64`、`Word8` から `Word64`、`Float`、`Double`、`Char` | 要素の幅のバイト列 |
| `Bool` | 1 要素を 1 バイトにしたバイト列。vector と同じ |
| `()` | 無し |
| 2 個から 6 個の組、`Complex`、`Arg` | 要素ごとの入れ物の組 |
| `Identity`、`Down`、`Dual`、`Sum`、`Product`、`Min`、`Max`、`First`、`Last`、`WrappedMonoid`、`All`、`Any`、`Const`、`Alt`、`Compose` | 中の型と同じ |

`First` と `Last` は、vector と同じく `Data.Semigroup` のものである。
`Const a b` は `a` を、`Alt f a` は `f a` を、`Compose f g a` は `f (g a)` を中の型とする。
`Complex`、`Alt`、`Compose` のように、型がまだ無いものは、その型が入った後に足す。

公開の名前は、vector の `Data.Vector.Unboxed` から、`convert` と、利用者がインスタンスを書くための型（`UnboxViaPrim`、`As`、`IsoUnbox`、`DoNotUnboxLazy` など）を除いたものである。
要素は、書くときに求める。

利用者が、自分の型を `Unbox` のインスタンスにすることはできない。
vector では、`newtype instance` を書くか、上の型を使う。
外部の 157 パッケージのうち、試験を除いて `newtype instance` を書くのは、bitvec と mod の二つである。
`instance Unbox T` と書いたときは、書けない理由を示す誤りにする。

### 4. `Data.Vector.Strict` と `Data.Vector.Strict.Mutable`

1 節と 2 節と同じ関数で、要素を求めてから入れる版を足す。

### 5. 一つの元から作る

`Data.Vector`、`.Strict`、`.Unboxed` の関数は、制約と、要素を読み書きする関数だけが違う。
三つを手で書くと、約 200 個の関数を三度直すことになる。

`scripts/gen-vector.py` が、`languages/haskell/lib/Data/Vector/vector.hs.in` から三つを作る。
書き換えられる版の三つも、同じように作る。
作ったファイルはコミットし、ビルドのときには動かさない。
CI は、もう一度作ったものがコミットしたものと同じことを確かめる。

繰り返しは、直接に書く。
`map` は、長さの分かった配列を一つ作り、要素を順に入れる。
途中に、リストも、「一つ取る」計算も作らない。

### 段

| 段 | 入れるもの | 先に要るもの |
| --- | --- | --- |
| 1 | 1 節。2 節に回すと書いた名前と、`IsList` と `Read` のインスタンスを除く | 0205 の段 1、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md)、[ADR 0197](0197-complete-the-general-haskell-modules.md) の段 3 |
| 2 | 2 節 | 段 1、0201 の段 2、0221 の段 6 |
| 3 | 3 節と 4 節 | 段 2、0205 の段 2 |

段 1 は、0221 を待たずに入れられる。
golem-layout は、段 1 だけで足りる。
`Read` のインスタンスは、0197 の段 4 の後に足す。
`IsList` のインスタンスは、クラスを足す 0221 の段 8 の後に足す。

### 仕様書

[仕様](../specifications.md)の Haskell の基本ライブラリの表に、足したモジュールの行を加える。
次のことも書く。

- vector 0.13.2.0 に合わせていることと、持たない名前
- `Data.Vector.Generic` が無いことと、利用者の型を `Unbox` にできないこと
- 自分の要素を引く列のメモリが、プログラムの終わりまで残ること

### ほかの ADR との関係

- 0183 が、データ族と、単射の注釈を誤りにするとした決定は、変えない。
- 0205 の `Array#` とバイト列の演算を使う。

## 実装しないこと

- `Data.Vector.Generic` と、その下のモジュール。
  クラスの形は、型族とデータ族の扱いと一緒に決める必要がある。
- `Data.Vector.Storable`。
  要素の置き場所が C の番地になるので、[ADR 0184](0184-call-c-functions-from-haskell.md) の `Ptr` の二つの読みかたと一緒に決める必要がある。
  golem では、画像を読む二つのファイルだけが使う。
- `Data.Vector.Primitive` と、primitive の `Data.Primitive.*`。
- vector のパッケージを、そのままコンパイルすること。
- 融合。
  `V.sum (V.map f v)` は、途中の列を一つ作る。
- 循環した値の回収。
  0205 と同じ制限である。

## 型とデータ構造

```haskell
-- languages/haskell/lib/Data/Vector.hs
data Vector a = Vector !Int !Int (Array# a)          -- offset, length, elements
data MVector s a = MVector !Int !Int (MutableArray# s a)

-- languages/haskell/lib/Data/Vector/Unboxed.hs
data Vector a = Vector !Int !Int (Rep RealWorld)
```

構築子は、公開しない。
vector は `Data.Vector.Mutable` の `MVector` の構築子を公開するが、primitive の型を含むので、合わせない。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 足したモジュールの関数の結果は、vector 0.13.2.0 と一致する。
  範囲を調べない関数に、範囲の外を渡したときを除く。
- I2: `Data.Vector` の要素は、使うまで求めない。
  `.Unboxed` と `.Strict` の要素は、入れるときに求める。
- I3: 切り出した列は、元の配列を写さない。
- I4: `freeze` した列は、元を後で書き換えても変わらない。
- I5: 範囲の外の添字と、空の列の誤りは、vector と同じ文面の 1 行目を持つ `ErrorCall` になる。
- I6: `scripts/gen-vector.py` をもう一度動かすと、コミットしたファイルと同じものができる。
- I7: 足したモジュールを import しないプログラムの出力は、変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `V.length (V.map (\_ -> undefined) v)`、`V.fromList [undefined, 7] V.! 1` | 長さ、`7` | I2 |
| 自分の要素を引く `V.generate` | 動く。メモリは返らない | I2 |
| `U.length (U.map (\_ -> error "e") v)` | 例外 | I2 |
| 100 万要素の列に `V.drop 1` を 1 万回 | 列を写さない | I3 |
| `MU.slice` に書いた後の、元の列と、先に `freeze` した列 | 元だけが変わる | I4 |
| `v V.! 5`、`V.head V.empty`、`V.slice 2 3 v`、`V.slice 1 maxBound v`、`V.maximum V.empty`、`v V.// [(7, 1)]` | vector と同じ 1 行目 | I5 |
| `V.fromListN 5 [1, 2]`、`V.generate (-1) id`、`V.replicate (-3) 'x'` | 長さ 2、空、空 | I1 |
| `U.fromList [(1, (True, 'a'))]`、`U.fromList [()]`、`U.fromList [Arg 1 'a']`、`U.fromList [WrapMonoid 'x']` | 動く | I1 |
| `import Data.Vector (convert)`、`V.convert v` | import の誤り（0236）、名前が無い誤り | I1 |
| `V.scanl`、`postscanl`、`scanr1`、`constructN`、`backpermute`、`groupBy`、`uniq` | vector と同じ | I1 |
| `import Data.Vector.Generic` | モジュールが無い誤り | I7 |

## 受けいれ条件

- A1: 13 本のプログラムのうち、段までに入れたものを使うものの出力が、GHC で vector 0.13.2.0 を使ったものと一致する。
- A2: 足した公開の名前を、vector の型を注釈にして参照すると、型検査を通る。
- A3: A1 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A4: 調査の節の、列を作って `map` と `foldl'` をするプログラムの命令数は、段 1 の後に、同じ版の mimoid でリストを使うものの 1.6 倍を超えない。
  試作の 1.45 倍に、範囲を調べる分の余裕を足した。
- A5: `V.unsafeIndex` を 100 万回呼ぶプログラムの命令数を、`Data.Array` の `(!)` と並べて記録する。
  上限は決めない。
- A6: golem の `Golem.Layout.KnuthPlass` が、ほかの ADR が入った後、`Data.Vector` に関わる誤りを出さない。

A4 から A6 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

13 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0206/programs.txt` にある。
`languages/haskell/tests/fixtures/vector/` に移し、GHC の出力を隣に置く。
試作の `Vec.hs` と `Unb.hs`、測ったプログラムも、同じ場所にある。

`languages/haskell/tests/adr0206.rs` に、次の試験を置く。

- `adr0206_i1_matches_vector`
- `adr0206_i1_functions_agree_with_lists`
- `adr0206_i2_laziness_of_each_module`
- `adr0206_i3_slices_do_not_copy`
- `adr0206_i4_freeze_copies`
- `adr0206_i5_error_messages`
- `adr0206_i6_generated_files_are_current`
- `adr0206_i7_no_change_without_vector`

`adr0206_i1_functions_agree_with_lists` は、三つのモジュールの関数の結果を、乱数の列で、リストの同じ関数の結果と比べる。

## トレードオフ

### 取り込むか、自分で書くか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| 同じ名前を自分で書く（この案） | 約 200 個の関数を書いて試験する。元は一つ | 直接の繰り返し | 無し |
| vector、vector-stream、primitive のソースを取り込む | データ族と単射の注釈を足す。0183 の決定を変える。スクリプトをもう一度動かす | 融合の規則が無いので、直接の版の 1.14 倍より遅い見込み（推測） | BSD-3 の表示が三つ |
| `Data.Vector.Generic` の関数を、型を一つに固定して写す | 固定する変換を書く。元の構造が残る | 同じ | BSD-3 の表示 |
| golem の側で、`Data.Array` に書き直す | mimoid は変わらない。golem の 9 個のファイルが変わる | 変わらない見込み（推測） | 無し |

ソースを取り込む案は、`Data.Vector.Generic` を使う 10 個のパッケージにも近づく。
しかし、型の機能を二つ足し、その後で型検査が通るかを確かめる必要がある。
今は確かめられないので、確かめられる自分で書く案を選ぶ。
データ族を足すときは、取り込む案を、別の ADR で改めて比べる。

### 一般のコードに役立つか

一部だけ役立つ。
`Data.Vector` と `Data.Vector.Unboxed` を直接に使うプログラムには、広く役立つ。
外部のパッケージは、多くが `Data.Vector.Generic` か primitive も使うので、4 個だけが、この ADR で vector についての誤りを出さなくなる。

golem-layout だけのためなら、4 個の関数で足りる。
同じ形で書ける関数が多いので、公開の名前のほぼ全てを足す。

### `Data.Vector` と `Data.Array` を同じ型にする案

配列の計算を一つにできる。
しかし、`Vector` は切り出しを写さずに行うので、開始の位置が要る。
`Array` は、下限と上限の添字を持つ。
型は分け、下の `Array#` だけを共有する。

### 自分を引く列のメモリが返らないこと

一度だけ作る表なら、返らなくても困らない。
何度も作り直すプログラムは、メモリを使い続ける。
0205 と同じく、動くほうを選び、制限を仕様書に書く。

### リストのほうが速いこと

試作では、一度だけ `map` と `foldl'` をする計算は、リストのほうが少ない命令で終わった。
列は、位置で何度も引くときに速い。
golem は、行の候補を位置で引くために使うので、列が合う。

## 参考文献

- [vector 0.13.2.0](https://hackage.haskell.org/package/vector-0.13.2.0)
- [primitive 0.9.1.0](https://hackage.haskell.org/package/primitive-0.9.1.0)
- [vector-stream 0.1.0.1](https://hackage.haskell.org/package/vector-stream-0.1.0.1)
- [GHC User's Guide: Type families](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/type_families.html)
