# ADR 0297: Haskell の C の型とポインターに残りのインスタンスを足し、`Ix` と `Enum` の誤りの文面を GHC と合わせる

Status: proposed {"depends":["docs/adr/0184-call-c-functions-from-haskell.md","docs/adr/0173-make-haskell-fixed-width-integers-distinct-types.md","docs/adr/0190-check-the-type-of-haskell-exceptions.md","docs/adr/0214-add-the-remaining-base-instances-and-ghc-clock.md"]}

## 文脈

[ADR 0214](0214-add-the-remaining-base-instances-and-ghc-clock.md) の段 1 は、GHC の base のインスタンスの一覧 `languages/haskell/tests/data/base-instances.tsv` を作り、一つずつに行き先を書いた。
そのうち 42 個は、足すと決めた ADR が無い。
一覧では `excluded no ADR adds it` としてある。

42 個のインスタンスの型は、どれも mimoid にある。
`ForeignPtr` は [ADR 0132](0132-support-ghc-io-and-cbor-direct-for-parser-speedup.md) が、ほかの型は [ADR 0184](0184-call-c-functions-from-haskell.md) が足した。
GHC と同じにするのが方針なので、この ADR で全てを足す。
足せないものは無い。

`IntPtr` と `WordPtr` には、今あるインスタンスの誤りも一つある。
`show (IntPtr 5)` は、GHC では `5`、mimoid では `IntPtr 5` になる。
同じ箇所を書き直すので、合わせて直す。

足すインスタンスは中の型に任せるので、例外の文面も中の型のものになる。
中の `Int` や `Word` の `index`、`succ`、`pred`、`toEnum` の文面は、GHC 9.10.3 と違う。
この ADR は、基本ライブラリの型と `deriving` の型の、この四つの文面も GHC 9.10.3 と合わせる。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
GHC は 9.10.3（base 4.20.2.0）である。
mimoid は、main の `3bb5e29c` に 0214 の段 1 を載せたものである。

### 42 個の内訳

| 型 | 足りないインスタンス | 数 | mimoid にある型か |
| --- | --- | ---: | --- |
| `Foreign.C.Types` の整数の型 17 個 | `Ix` | 17 | ある |
| `CFloat`、`CDouble` | `Enum` | 2 | ある |
| `IntPtr`、`WordPtr` | `Bits`、`Bounded`、`Enum`、`FiniteBits`、`Integral`、`Ix`、`Num`、`Read`、`Real`、`Storable` | 20 | ある |
| `ForeignPtr a` | `Eq`、`Ord`、`Show` | 3 | ある |

整数の型 17 個は、`CBool`、`CChar`、`CInt`、`CIntPtr`、`CLLong`、`CLong`、`CPtrdiff`、`CSChar`、`CShort`、`CSize`、`CUChar`、`CUInt`、`CUIntPtr`、`CULLong`、`CULong`、`CUShort`、`CWchar` である。

`CTime`、`CSigAtomic` や `System.Posix.Types` の型は、この 42 個に入らない。
一覧では、型そのものが mimoid に無いものとして、別に数えている。

### GHC の作りかた

GHC は、C の型と、`IntPtr`、`WordPtr` のインスタンスを、中の型のものから `deriving newtype` で作る（`libraries/ghc-internal/include/CTypes.h` の `INTEGRAL_TYPE` と `FLOATING_TYPE`）。
`IntPtr` の中は `Int`、`WordPtr` の中は `Word` である（`GHC/Internal/Foreign/Ptr.hs:83,89`）。
`Show` と `Read` もこの形なので、構築子の名前は表示にも読み取りにも現れない。

`ForeignPtr` の三つは、`unsafeForeignPtrToPtr` で得た `Ptr` に任せる（`GHC/Internal/ForeignPtr.hs:213-222`）。

### GHC の動き

次の表は、GHC で動かした結果である。
`p` は、番地 4096 から作った `ForeignPtr` である。

| 式 | 結果 |
| --- | --- |
| `range (1, 4 :: CInt)` | `[1,2,3,4]` |
| `index (1, 4 :: CInt) 5` | `Error in array index` の例外 |
| `rangeSize (minBound, maxBound :: CUChar)` | `256` |
| `[1, 1.5 .. 3 :: CFloat]` | `[1.0,1.5,2.0,2.5,3.0]` |
| `[1.5 .. 3 :: CDouble]` | `[1.5,2.5,3.5]` |
| `fromEnum (-2.7 :: CDouble)` | `-2` |
| `show (Just (IntPtr (-5)), WordPtr 5)` | `(Just (-5),5)` |
| `read "7" :: IntPtr` | `7` |
| `reads "IntPtr 7" :: [(IntPtr, String)]` | `[]` |
| `read "-1" :: WordPtr` | `18446744073709551615` |
| `maxBound + 1 :: IntPtr`、`0 - 1 :: WordPtr` | `-9223372036854775808`、`18446744073709551615` |
| `succ maxBound :: IntPtr` | ``Prelude.Enum.succ{Int}: tried to take `succ' of maxBound`` の例外 |
| `div minBound (-1) :: IntPtr` | `arithmetic overflow` の例外 |
| `index (2, 5 :: IntPtr) 9` | `Ix{Int}.index: Index (9) out of range ((2,5))` の例外 |
| `index (2, 5 :: WordPtr) 9` | `Error in array index` の例外 |
| `sizeOf (0 :: IntPtr)` | `8` |
| 同じ番地から作った二つの `ForeignPtr` の `==` と `compare` | `True`、`EQ` |
| `show p` | `0x0000000000001000` |
| `plusForeignPtr p 4 == p` | `False` |

### 試作

42 個の全てを、利用者のプログラムに同じ形で書き、`mimoid-hs` のネイティブの実行形式で動かした。
後に挙げる違いを除いて、値は、上の表の式を含めて GHC と一致した。
`div` と `shiftL` の例外は、起きることだけを確かめた。
mimoid に `ArithException` の型がまだ無く、種類を比べられないためである（[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) が足す）。
次の違いが残った。

- `show` に構築子の名前が付く。原因は、今の `deriving (Eq, Ord, Show)` である（`languages/haskell/lib/Foreign/Ptr.hs:57-58`）。
- `index` の範囲外と、`succ maxBound`、`pred 0` の例外の文面が違う。原因は、次の節に書く中の型の文面である。
- `show (e :: SomeException)` と、`toRational` の表示が違う。採択済みの 0190 と [ADR 0188](0188-make-haskell-rational-exact.md) が直す。

### `Ix` と `Enum` の例外の文面

基本ライブラリの型と `deriving` の型の 76 個の式を、GHC と mimoid で動かして比べた。
文面が違ったものは、次のとおりである。
`T` は型の名前である。

| 式 | 型 | GHC | mimoid |
| --- | --- | --- | --- |
| `index` の範囲外 | `Int`、`Integer`、`Natural`、`Char`、`Bool` | `Ix{T}.index: Index (9) out of range ((2,5))` | `Data.Ix.index: T out of range` |
| 同じ | `Word` と、幅の決まった 8 個の整数の型 | `Error in array index` | `Data.Ix.index: T out of range` |
| 同じ | 2 個と 3 個の組 | `Error in array index` | 中の型の文面 |
| 同じ | `newtype N = N Int deriving Ix` | 中の型の文面（`Ix{Int}.index: …`） | `Error in array index` |
| `succ maxBound` | `Int` | ``Prelude.Enum.succ{Int}: tried to take `succ' of maxBound`` | ``Enum.succ{Int}: tried to take `succ' of last tag in enumeration`` |
| `pred minBound` | `Int` | ``Prelude.Enum.pred{Int}: tried to take `pred' of minBound`` | ``Enum.pred{Int}: tried to take `pred' of first tag in enumeration`` |
| `succ maxBound` | `Word` と、幅の決まった 8 個の整数の型 | ``Enum.succ{T}: tried to take `succ' of maxBound`` | ``Enum.succ{T}: tried to take `succ' of last tag in enumeration`` |
| `pred minBound` | 同じ | ``Enum.pred{T}: tried to take `pred' of minBound`` | ``Enum.pred{T}: tried to take `pred' of first tag in enumeration`` |
| `toEnum` の範囲外 | 同じ | `Enum.toEnum{T}: tag (300) is outside of bounds (0,255)` | `Enum.toEnum{T}: tag (300) is outside of enumeration's range (0,255)` |
| `succ` の最後の構築子 | `deriving Enum` の型 | ``succ{T}: tried to take `succ' of last tag in enumeration`` | ``Enum.succ{T}: …`` |
| `pred` の最初の構築子 | 同じ | ``pred{T}: tried to take `pred' of first tag in enumeration`` | ``Enum.pred{T}: …`` |
| `toEnum` の範囲外 | 同じ | `toEnum{T}: tag (7) is outside of enumeration's range (0,2)` | `Enum.toEnum{T}: …` |

`GeneralCategory` の文面は、`deriving Enum` の型と同じ形である。
`Bool`、`Ordering`、`Char`、`Natural` の `succ`、`pred`、`toEnum` と、`Ordering`、`GeneralCategory`、`deriving Ix` の `data`、4 個の組の `index` は、文面も一致した。

`newtype` の `deriving Ix` は、`-XHaskell2010` でも中の型の文面になった。
範囲が空のときも、負の数のときも、`Index (-9) out of range ((-5,-2))` のように、値を `show` した形で書く。

`succ ()`、`pred ()`、`toEnum 7 :: ()` は、`evaluate` で求めると GHC と同じ文面の例外になる。
`show` を通すと、mimoid は例外にならずに `()` を返す。
mimoid の `()` の `Show` が値を求めないためで、`succ` などの文面の違いではない（`show (undefined :: ())` も同じ）。
この `Show` は、[ADR 0211](0211-add-mtl-classes-and-control-deepseq.md) の実装（コミット `a0170491`）が直す。

今の `succ`、`pred`、`toEnum` の文面は、GHC 9.14.1 のものである。
同じ 76 個の式を GHC 9.14.1 で動かすと、この三つの文面は、9.10.3 ではなく mimoid と一致した。
`index` の文面は、9.10.3 と 9.14.1 で同じだった。
[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の不変条件の表の 3 行（513 から 515 行）と、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の調査の表の 3 行（138 から 140 行）は、9.14.1 の結果を期待する値にしている。
0205 と 0214 は、9.10.3 に合わせると決めている。

## 実装すること

1. `Foreign.C.Types` の整数の型の宣言（`C_INTEGRAL`）に `Ix` を、浮動小数点数の型の宣言（`C_FLOATING`）に `Enum` を足す。
   メソッドは全て、中の型の同じメソッドに任せる。
2. `IntPtr` と `WordPtr` を、`Foreign.C.Types` の整数の型と同じ形で宣言する。
   `deriving` の `Show` は使わず、`Eq`、`Ord`、`Show` も中の型に任せる。
3. `ForeignPtr` の `Eq`、`Ord`、`Show` を、`unsafeForeignPtrToPtr` で得た `Ptr` の同じメソッドに任せる。
4. 0214 の一覧で、42 行の扱いを `have` に変える。
5. `index`、`succ`、`pred`、`toEnum` の例外の文面を、「`Ix` と `Enum` の例外の文面」の表の GHC の列に合わせる。
   基本ライブラリの型は `lib/Data/Ix.hs` と `lib/Prelude.hs` などで、`deriving` の型は `src/derive.rs` で直す。
6. `newtype` の `deriving Ix` は、`index` を中の型の `index` に任せる。

どのインスタンスも、GHC と同じ公開のモジュールを import したときに見える所に置く。

5 は、採択済みの二つの ADR の次の部分を置き換える。

| ADR | 部分 | 関係 |
| --- | --- | --- |
| 0173 | 不変条件の表のうち、`succ (maxBound :: Int)`、`pred (0 :: Word8)`、`toEnum 300 :: Word8` の行の文面（513 から 515 行） | 置き換える。9.10.3 の文面になる。例外になる条件と型は変えない |
| 0190 | 「範囲の外の引数」の表のうち、`toEnum 5 :: C`、`succ Z`、`pred X` の行の、GHC の文面（138 から 140 行） | 同じ |

二つの ADR の本文は変えず、この ADR を採択するときに、ステータスの行へ関係を書く。
二つの試験（`tests/adr0173.rs`、`tests/adr0190.rs`）の期待も、9.10.3 の文面に直す。
[仕様](../specifications.md)に、例外の文面が GHC 9.10.3 のものであることを書く。
配列を引いたときの文面は、[ADR 0205](0205-add-haskell-arrays.md) が受け持つ。

[仕様](../specifications.md)の C の型の説明に、`IntPtr` と `WordPtr` の表示が中の数だけになることを書く。

## 実装しないこと

- mimoid に無い C の型（`CTime`、`CSigAtomic`、`System.Posix.Types` の型など）を足すこと。
- `import Foreign.Ptr (IntPtr)` だけを書いたプログラムを通すこと。
  今は `does not export 'IntPtr'` の誤りになる。
  `Foreign.Ptr` は C を使わない形と使う形を持ち、どちらを読むかの決まり（0184）を変える必要がある。
  `Foreign` か `Foreign.C.Types` も import すれば、今も通る。
- 配列を引いたときの文面を変えること。0205 が受け持つ。
- `()` の `Show` が値を求めるようにすること。0211 の実装（コミット `a0170491`）で直してある。
- `fromEnum` の範囲外の文面を変えること。今も GHC 9.10.3 と一致する。

## 型とデータ構造

型の表現は変えない。

```haskell
newtype IntPtr  = IntPtr Int
newtype WordPtr = WordPtr Word
data ForeignPtr a = ForeignPtr Addr# ForeignPtrContents
```

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: C の型と `IntPtr`、`WordPtr` のどのメソッドも、中の型の同じメソッドに中の値を渡した結果と等しい。
- I2: `ForeignPtr` の `==`、`compare`、`show` は、その `Ptr` の結果と等しい。
- I3: 0214 の一覧 `base-instances.tsv` に、`no ADR adds it` の行が無い。
- I4: 基本ライブラリの型と `deriving` の型の `index`、`succ`、`pred`、`toEnum` の例外は、GHC 9.10.3 と同じ文面を持つ。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `range (3, 1 :: CInt)` | `[]` | I1 |
| `range (2, 2 :: CInt)` | `[2]` | I1 |
| `rangeSize (minBound, maxBound :: CUChar)` | `256` | I1 |
| `maxBound + 1 :: IntPtr` | `minBound` | I1 |
| `Just (IntPtr (-5))` の `show` | `Just (-5)` | I1 |
| `shiftL 1 64 :: WordPtr` | `0` | I1 |
| `nullPtr` から作った `ForeignPtr` の `show` | `0x0000000000000000` | I2 |
| 同じ `ForeignPtr` を `castForeignPtr` したもの | 元と等しい | I2 |
| 別々に割り当てた二つの `ForeignPtr` | 等しくない | I2 |
| `index (5, 2 :: Int) 3` | `Ix{Int}.index: Index (3) out of range ((5,2))` | I4 |
| `index (2, 5 :: IntPtr) 9` | `Ix{Int}.index: Index (9) out of range ((2,5))` | I1, I4 |
| `index ((1, 1), (2, 2)) (1, 3 :: Int)` | `Error in array index` | I4 |
| `succ (maxBound :: Int8)` | ``Enum.succ{Int8}: tried to take `succ' of maxBound`` | I4 |
| `data One = One deriving Enum` の `succ One` | ``succ{One}: tried to take `succ' of last tag in enumeration`` | I4 |
| 同じ型の `toEnum 1` | `toEnum{One}: tag (1) is outside of enumeration's range (0,0)` | I4 |

## 受けいれ条件

- A1: 「GHC の動き」の表の式の出力が、GHC 9.10.3 と一致する。
  「`Ix` と `Enum` の例外の文面」の表の文面も一致する。
- A2: `main = print 1` を `--emit mcor` で出したファイルの大きさは、前後で変わらない。
- A3: `import Data.ByteString` だけをするプログラムのコンパイルの CPU 時間は、前後で 5% を超えて増えない。

A3 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

| 試験 | 中身 | 確かめるもの |
| --- | --- | --- |
| `adr0297_i1_c_types_match_ghc` | C の型の `Ix` と `Enum` を、GHC の出力の写しと比べる | I1、A1 |
| `adr0297_i1_pointer_integers_match_ghc` | `IntPtr` と `WordPtr` の表示、読み取り、計算、`Storable` | I1、A1 |
| `adr0297_i2_foreign_pointers_match_ghc` | `ForeignPtr` の比較と表示 | I2、A1 |
| `adr0297_i3_no_instance_is_unassigned` | 一覧に `no ADR adds it` の行が無い | I3 |
| `adr0297_i4_index_and_enum_messages_match_ghc` | 調査で使った 76 個の式（`()` の三つは `evaluate` だけで求める）の文面を、GHC の出力の写しと比べる | I4、A1 |

I1 と I2 の試験は、ネイティブだけで動かす。
C の関数を使う形の基本ライブラリは、wasm では使えないためである（0184）。

## トレードオフ

### `IntPtr` の `Show` を今のままにする案

表示が変わらないので、今の出力に頼るプログラムは壊れない。
しかし、GHC と違う出力が残る。
`read (show p)` も、GHC の `Read` と組み合わせると失敗するので、採らない。

### `Foreign.Ptr` の C を使わない形にも `IntPtr` を置く案

`import Foreign.Ptr (IntPtr)` だけのプログラムが通る。
しかし、`Data.ByteString` はこの形の `Foreign.Ptr` を読むので、`IntPtr` を使わないプログラムのコンパイルにも、26 個のインスタンスの分の時間がかかる。
`ptrToIntPtr` は番地が要るので、この形には置けない。
`import Foreign.Ptr (ptrToIntPtr)` だけのプログラムは、誤りのままになる。
このため、採らない。

### `succ`、`pred`、`toEnum` の文面を GHC 9.14.1 のままにする案

今の文面は新しい GHC と一致しているので、変えなくても、9.14.1 の利用者には正しい。
0173 と 0190 の決定と試験も、変えずに済む。
しかし、基本ライブラリの中で合わせる版が、9.14.1 と 9.10.3 の二つに分かれたままになる。
後から決めた 0205 と 0214 が 9.10.3 に合わせているので、9.10.3 にそろえる。
合わせる版を 9.14.1 に上げるときは、この三つの文面も戻すことになる。

### 一般のコードに役立つか

足すインスタンスが役立つ範囲は、C のライブラリを使うコードに限られる。
`CInt` を添字にした配列と、`CDouble` の範囲の書きかたは、その中ではよく使う形である（推測）。

## 参考文献

- [GHC 9.10.3 の `CTypes.h`](https://github.com/ghc/ghc/blob/ghc-9.10.3-release/libraries/ghc-internal/include/CTypes.h)
- [GHC 9.10.3 の `Foreign/Ptr.hs`](https://github.com/ghc/ghc/blob/ghc-9.10.3-release/libraries/ghc-internal/src/GHC/Internal/Foreign/Ptr.hs)
- [GHC 9.10.3 の `ForeignPtr.hs`](https://github.com/ghc/ghc/blob/ghc-9.10.3-release/libraries/ghc-internal/src/GHC/Internal/ForeignPtr.hs)
- [GHC 9.10.3 の `Enum.hs`](https://github.com/ghc/ghc/blob/ghc-9.10.3-release/libraries/ghc-internal/src/GHC/Internal/Enum.hs)
- [GHC 9.10.3 の `Ix.hs`](https://github.com/ghc/ghc/blob/ghc-9.10.3-release/libraries/ghc-internal/src/GHC/Internal/Ix.hs)
- [GHC 9.10.3 の `Tc/Deriv/Generate.hs`](https://github.com/ghc/ghc/blob/ghc-9.10.3-release/compiler/GHC/Tc/Deriv/Generate.hs)
- [base 4.20.2.0](https://hackage.haskell.org/package/base-4.20.2.0)
