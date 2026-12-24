# ADR 0173: Haskell の `Word8` や `Int8` などを `Int` の別名から独立した型にし、型の幅で折り返す

Status: superseded [{"part":"`Double` との変換のうち、`round` を `Double -> b` の関数とする型と、`toRational` を `Double` にする決まり（値の決まりは変えない）","by":["docs/adr/0188-make-haskell-rational-exact.md"],"kind":"replace"},{"part":"除算と例外、`Data.Bits` のうち、`0` での除算、最小値を `-1` で割る計算、負の量のシフトと負の位置を `ErrorCall` で投げる部分（文面と条件は変えない）","by":["docs/adr/0190-check-the-type-of-haskell-exceptions.md"],"kind":"replace"},{"part":"不変条件の表のうち、`succ (maxBound :: Int)`、`pred (0 :: Word8)`、`toEnum 300 :: Word8` の行の文面（例外になる条件と型は変えない）","by":["docs/adr/0297-add-the-instances-that-no-adr-covers.md"],"kind":"replace"}]

## 文脈

mimoid の Haskell は、`Word8` から `Word64`、`Word`、`Int8` から `Int64` を、`Int` の別名として定義する。
そのため、`(255 :: Word8) + 1` は、GHC の `0` ではなく `256` になる。
検査とビルドは成功するので、利用者は誤りに気づけない。

mimoid で動かしたい peg-hs と golem は、これらの型の折り返しに頼る。
FNV-1a、SplitMix64、SHA-256、SHA-1、フォントの検査和が、その例である。

この ADR は、これらの型を独立した型にし、GHC と同じ値を返すようにする。
同じ調査で見つけた、64 ビットの定数、`0` での除算、`[250 ..]` の誤りも直す。
この三つは、独立した型のリテラルとインスタンスを書くときに、同じ箇所で決めることになるためである。
`round`、`read`、`Word64` から `Double` への変換も、独立した型で GHC と同じ値を返すように変える。

## 調査した事項

調査は 2026-12-22 に行った。
行番号は mimoid `d1692b9` のものである。
mimoid の結果は、`3f28ecf` の worktree にあった既存のリリースビルドで、aarch64-apple-darwin のネイティブを動かして得た。
二つの版で `languages/haskell` は同じだが、`crates/` のコード生成は違う。
GHC の結果は 9.14.1 のものである。

### 幅の違い

| 式 | GHC | mimoid |
| --- | --- | --- |
| `(255 :: Word8) + 1`、`(0 :: Word8) - 1` | `0`、`255` | `256`、`-1` |
| `(127 :: Int8) + 1`、`minBound :: Int8` | `-128`、`-128` | `128`、`-9223372036854775808` |
| `fromIntegral 257 :: Word8`、`fromIntegral 200 :: Int8` | `1`、`-56` | `257`、`200` |
| `(-1 :: Word64) < 1`、`shiftR (-1 :: Word64) 60` | `False`、`15` | `True`、`-1` |
| `maxBound :: Word64` の `show` | `18446744073709551615` | `9223372036854775807` |
| `finiteBitSize (0 :: Word8)`、`popCount (-1 :: Int8)` | `8`、`8` | `64`、`64` |
| `read "300" :: Word8` | `44` | `300` |
| `case (300 :: Word8) of { 44 -> "a"; _ -> "b" }` | `a` | `b` |
| 空の列の FNV-1a を `showHex` で表示 | `cbf29ce484222325` | SIGTRAP（終了コード `133`） |

`Word8` と `Int` に別々のインスタンスを書くプログラムは、`duplicate instance` でビルドできない。
`Int` の値を変換せずに `Word8` として返すプログラムは、GHC では型の誤りになるが、mimoid ではビルドできる。

### `Int` の 64 ビットの境目

`Int` は、GHC と同じ 64 ビットで折り返す。
`2^62` と `2^63` の前後の加減乗、符号の反転、比較、シフト、除算と、リスト、`Map`、`Maybe`、多相関数を通した値を、27 個の式で比べた。
`--no-opt` でビルドすると、`toInteger maxBound + 1` を除いて、全て GHC と一致した。
この一つの違いは、`Integer` が `Int` の別名であることから来る。

`Int` の値は、中間表現では生の 64 ビットである。
値の型が決まらない場所では、63 ビットに入る値を即値 `(n << 1) | 1` に、入らない値を箱に入れる（[仕様](../specifications.md) 80 行）。
どちらの形も 64 ビットの値を失わないので、`Int` の表現は変えなくてよい。

既定の最適化では、幅と関係の無い誤りが一つ見つかった。
`fst (i 5 + 1, 'a') == 6`（`i` は `NOINLINE` の恒等関数）が `False` になり、`--no-opt` では `True` になった。
小さな値でも起こるので、この ADR では直さない（「実装しないこと」）。

### 定数、除算、列挙

| 式 | GHC | mimoid |
| --- | --- | --- |
| `14695981039346656037 :: Word64` | その値 | ビルドの誤り `bad integer literal` |
| `-9223372036854775808 :: Int` | その値 | 同じビルドの誤り |
| `quot 7 0`、`rem 7 0`（`Int`） | 例外 `divide by zero` | `0`、`7` |
| `quot minBound (-1)`（`Int`） | 例外 `arithmetic overflow` | `-9223372036854775808` |
| `[250 ..] :: [Word8]` | `[250,251,252,253,254,255]` | 10 秒で終わらない |
| `toEnum 300 :: Word8` | 例外 | `300` |

- 16、8、2 進の定数は `u64` として、10 進の定数は `i64` として読む（`languages/haskell/src/lower.rs:1142-1155`）。そのため、`2^63` 以上の 16 進の定数は、`Int` では今も折り返して負になる。
- `Int` の `quot` と `rem` は、除数を調べずに `PrimOp::Div` と `PrimOp::Mod` を使う（`languages/haskell/lib/Prelude.hs:411-421`）。`0` での除算は、aarch64 では値を返し、wasm では停止する（`ADR 0170`（提案中））。
- `enumFrom` は、`Enum` のメソッドではなく関数で、`fromEnum` で得た `Int` を上限なしに増やす（同 1198-1220 行）。型の最大値を知らない。

### `Double` との変換と、`read`

| 式 | GHC |
| --- | --- |
| `fromIntegral (maxBound :: Word64) :: Double`、`realToFrac` でも | `1.8446744073709552e19` |
| `round (300.0 :: Double) :: Word8`、`round (-1.0 :: Double) :: Word8` | `44`、`255` |
| `round (1e19 :: Double) :: Word64` | `10000000000000000000` |
| `round (1e20 :: Double) :: Int` | `-O0` で `7766279631452241920`、`-O1` で `9223372036854775807` |
| `read "0xff" :: Word8`、`read "0o17" :: Word8`、`read "0b101" :: Word8` | `255`、`15`、`5` |
| `read " ( 5 ) " :: Word8`、`read "(-5)" :: Int`、`read "- 5" :: Int` | `5`、`-5`、`-5` |
| `read "18446744073709551616" :: Word8` | `0` |

- `round` の型は `Double -> Int` で、`Word8` などの結果を返せない（`languages/haskell/lib/Prelude.hs:200`）。`truncate`、`floor`、`ceiling` は無い。
- `fromIntegral` は `fromInteger (toInteger x)` である（同 1068-1069 行）。`Integer` は `Int` の別名なので、`Word64` の `2^63` 以上の値は、`Double` へ直すときに負の値として渡る。
- `Int` の `read` は、空白、先頭の `-`、10 進の数字だけを読む（同 430-440 行）。

### 原因と、別名に頼る箇所

別名は、`languages/haskell/lib/Data/Word.hs:14-17`、`Data/Int.hs:10-13`、`Prelude.hs:23` にある。
型の別名は、型を読むときに右辺へ展開される（`languages/haskell/src/infer.rs:865-876`）。
展開の後は、どの式が `Word8` だったかを知る方法が無い。

別名は [仕様](../specifications.md) 235 行に書いてあるが、別名にすると決めた文は、ADR には見つからなかった。
[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) と [ADR 0069](0069-haskell-base-library-expansion-and-deriving.md) は、型の名前を標準ライブラリに足すことだけを決める。
[ADR 0069](0069-haskell-base-library-expansion-and-deriving.md) の I2 は、`Data.Bits` と `Data.Word` の関数が GHC 相当の値を返すことを求める。

標準ライブラリの次の箇所は、別名でなければ型が合わない。

| 箇所 | 頼り方 |
| --- | --- |
| `Data/Bits.hs` | 全ての関数が `Int` だけを受けとる。型クラス `Bits` と `FiniteBits` は無い |
| `Data/ByteString/Internal.hs`、`Data/ByteString.hs:37-41`、`Data/ByteString/Unsafe.hs`、`Data/ByteString/Char8.hs` | バイトを `Int` で読み書きし、`[Word8]` を `[Int]` として扱う |
| `Data/ByteString/Builder.hs` | `Word8` から `Word64` の値を、`Int` のフィールドに入れる |
| `Data/Array/Byte.hs`、`Data/Text/Array.hs`、`Data/Text.hs`、`Data/Text/Encoding.hs`、`Data/Text/Foreign.hs`、`Data/Text/Unsafe.hs` | バイトの比較とマスクを `Int` で行う |
| `Foreign/Storable.hs:36-47` | `Storable Int` の `peek` と `poke` は 1 バイト、`peekByteOff` と `pokeByteOff` は 8 バイトを扱う。`Word8` と `Int` を区別できないためである |
| `Data/Ix.hs:16` | インスタンスは `Ix Int` だけである |
| `languages/haskell/src/infer.rs:3116-3130` | `GHC.Exts` の構築子 `W#` が `Prelude.Int` を作る |

### GHC より狭い型の関数

別名の間は、`Int` に固定した関数にも `Word8` の値を渡せる。
型を分けると、GHC では多相な関数が `Int` に固定されている箇所で、GHC で動くプログラムがビルドできなくなる。
そこで、標準ライブラリのトップレベルの関数の署名のうち、`Int`、`Integer`、`Double` などの数の型を含む 224 個を、GHC の `:type` の結果と比べた。
GHC のモジュールに同じ名前が無いものは、内部の関数である。
型が GHC と違い、この変更に関わるものは、次のとおりである。

| 関数 | mimoid の型 | GHC の型 | この ADR での扱い |
| --- | --- | --- | --- |
| `Prelude.round` | `Double -> Int` | `(RealFrac a, Integral b) => a -> b` | 結果を `Integral b => b` に広げる |
| `Data.Bits` の全ての関数 | `Int` だけ | `Bits a` か `FiniteBits a` | 型クラスのメソッドにする |
| `Data.Text.Lazy.length` | `Text -> Int` | `Text -> Int64` | GHC に合わせる |
| `Data.Array` と `Data.Array.Unboxed` の `listArray`、`bounds`、`(!)`、`elems` | 添字が `Int` だけ | `Ix i => i` | 変えない（「実装しないこと」） |

`isNaN`、`isInfinite`、`isNegativeZero` も `Double` に固定されているが、整数の型には関わらない。

### peg-hs と golem での使用

`.hs` のファイルを検索した。
生成した `Embedded.hs` は除く。

| 型 | peg-hs のファイル数 | golem のファイル数 |
| --- | --- | --- |
| `Word8` | 11 | 50 |
| `Word16`、`Word32`、`Word64` | 0、0、8 | 7、17、16 |
| `Int8`、`Int16`、`Int32`、`Int64` | 0、0、0、1 | 1、0、10、20 |

次の計算は、折り返しか符号なしの計算に頼る。

| 計算 | 場所 |
| --- | --- |
| FNV-1a | peg-hs の `packages/peg-cli/app/Command/Parse.hs:329`、golem の `modules/golem-font/src/Golem/Font.hs:775` |
| SplitMix64 | peg-hs の `packages/peg-cli/app/WorkDir.hs:79-80`、golem の `modules/golem-test-support/src/Golem/TestSupport/Enum.hs:299-306` |
| SHA-256、SHA-1 | golem の `modules/golem-syntax/src/Golem/Syntax/Sha256.hs:112-122`、`modules/golem-pdf/src/Golem/Pdf/Sha1.hs:54-57` |
| 検査和 | golem の `modules/golem-preflight/src/Golem/Preflight/FontTables.hs:123` |
| PNG の行のフィルター | golem の `modules/golem-pdf/src/Golem/Pdf/Image.hs:360-363` |

peg-hs の FNV-1a は、始めの値を 10 進の `14695981039346656037` で書くので、今はビルドもできない見込みである（上の定数の結果からの推測）。
`Enum.hs:319` は `countLeadingZeros` を使う。
今の `Data.Bits` には無い。

peg-hs の構文解析の速い経路は、`Int` と `Word#` のプリミティブを使う（`packages/peg-runtime/src/Peg/Runtime/Internal.hs:1178-1292`）。
`Word8` と `Word64` の計算は、CBOR の書き出し（`Peg/Runtime/Cbor.hs:263-271`、`Cbor/Direct.hs:564-625`）にある。
`W8#` のような、固定幅の型の構築子を使う箇所は、二つのリポジトリには無い。

## 実装すること

### 型と表現

次の 9 個の型を、`data Word8` のような、構築子を公開しない独立した型にする。

| モジュール | 型 |
| --- | --- |
| `GHC.Word`（新） | `Word8`、`Word16`、`Word32`、`Word64` |
| `GHC.Int`（新） | `Int8`、`Int16`、`Int32`、`Int64` |
| `Prelude` | `Word` |

`Data.Word` と `Data.Int` は、これらを公開し直す。
`Data.Word` は、GHC と同じく `Word` も公開する。
型を別のモジュールに置くのは、`Data.Word` が `Data.Bits` を使い、`Data.Bits` がこれらの型のインスタンスを持つためである。
`HaskellInterface` には、`GHC.Word.Word8` や `Prelude.Word` として現れる。

値は、`Int` と同じ生の 64 ビットで表す。
新しい値型は加えない。
値は、いつも次の形に正規化しておく。

| 型 | 形 |
| --- | --- |
| `Word8`、`Word16`、`Word32` | 上の桁を `0` で埋める |
| `Int8`、`Int16`、`Int32` | 上の桁を符号で埋める |
| `Int64` | `Int` と同じ |
| `Word`、`Word64` | 64 ビットの並びをそのまま使う。`2^63` 以上の値は、生の値では負になる |

`GHC.Exts` の `W#` は、`Prelude.Word` を作る構築子に変える。
`I#` は変えない。

### 演算

演算は、64 ビットで計算してから正規化する。
正規化は、符号なしの型では `BitAnd`、符号つきの型では `Shl` と `AShr` で行う。

符号つきの型の負の値は、上の桁が `1` で埋まっている。
そのため、桁を数える演算と回す演算は、計算の前に、入力を型の幅の下位の桁に切り取る。

| 演算 | 入力の切り取り | 結果の正規化 | 命令 |
| --- | --- | --- | --- |
| `+`、`-`、`*`、`negate`、`abs`、`fromInteger` | 要らない | する | `Int` と同じ |
| `signum` | 要らない | 要らない | `Word` と `Word64` は `0` と比べるだけで、符号を見ない |
| `quot`、`div` | 要らない | 要らない。`minBound` を `-1` で割る計算は、例外にする | `Word` と `Word64` は `UDiv` |
| `rem`、`mod` | 要らない | 要らない | `Word` と `Word64` は `UMod` |
| 比較、`max`、`min` | 要らない | 要らない | `Word` と `Word64` は `ULt` など、ほかは `Int` と同じ |
| `succ`、`pred`、`toEnum`、`fromEnum` | 要らない | 要らない。範囲を先に調べ、外なら例外にする | `Int` と同じ |
| `.&.`、`.\|.`、`xor`、`zeroBits` | 要らない | 要らない | `Int` と同じ |
| `complement`、`shiftL`、`unsafeShiftL`、`bit`、`setBit`、`clearBit`、`complementBit` | 要らない | する | `Int` と同じ |
| `shiftR`、`unsafeShiftR` | 要らない | 要らない | `Word` と `Word64` は `LShr`、ほかは `Int` と同じ |
| `shift` | 要らない | 量が正なら `shiftL`、負なら `shiftR` と同じ | 同左 |
| `rotateL`、`rotateR`、`rotate` | 符号つきの型で要る | する | 型の幅の中で回す |
| `popCount`、`countLeadingZeros` | 符号つきの型で要る | 結果は `Int` | `countLeadingZeros` は、64 桁での個数から `64 - 幅` を引く |
| `countTrailingZeros` | 要らない | 結果は `Int` | `0` には型の幅を返す |
| `testBit` | 要らない | 結果は `Bool` | 量が幅以上なら、値を見ずに `False` を返す |
| `finiteBitSize`、`bitSizeMaybe` | 要らない | 結果は `Int` | 型の幅を返す |

フロントエンドの `binop`（`languages/haskell/src/lower.rs:1384`）に、`UDiv`、`UMod`、`ULe`、`UGt`、`UGe` の名前を足す。
正規化の関数と、型だけを変える変換も、`prim'` の名前で足す。

### インスタンス

9 個の型に、`Eq`、`Ord`、`Num`、`Integral`、`Real`、`Bounded`、`Enum`、`Show`、`Read`、`Ix`、`Bits`、`FiniteBits`、`Storable` のインスタンスを作る。
結果は GHC に合わせる。
次の点は、`Int` のインスタンスを写すだけでは合わない。

- `show` は、`Word` と `Word64` の `2^63` 以上の値を、符号なしの 10 進で書く。
- `fromEnum` は、`Word` と `Word64` の `2^63` 以上の値で例外になる。
- `Ix` の `index` は、添字と下限をそれぞれ 64 ビットの `Int` に直してから引く。`Int8` のまま引くと、`index (minBound, maxBound) 100` が折り返して負になる。`Word` と `Word64` でも、差は 64 ビットの引き算で正しく求まる。

`Numeric.showHex` は、`Int` に直さずに、引数の型の `quotRem` で桁を求める。
`Word64` の `2^63` 以上の値も書けるようにするためである。
負の値は、今と同じく誤りにする。

### `read`

`Int` と 9 個の型の `readsPrec` は、同じ関数で 64 ビットの整数を読み、型の幅で折り返す。
`read "300" :: Word8` は `44`、`read "-1" :: Word8` は `255` である。
この関数は、GHC に合わせて次の形を読む。

- 10 進の数字と、`0x`、`0o`、`0b` で始まる 16、8、2 進の数字。始まりの文字は大文字でもよい。後に数字が続かない `0x` は、`0` と残りの `x` として読む。
- 数字の前の `-`。間に空白があってもよい。
- 全体を囲む括弧。重ねてもよく、内側に空白があってもよい。`-(5)` のように、`-` の後に括弧が来る形は読まない。
- `12.5` や `1e3` のように、小数か指数の形をした数は、整数として読まない。`reads` は空のリストを返す。

`Integer` は `Int` の別名なので、同じ形を読む。

### `Double` との変換

`Integer` が 64 ビットの間は、`Word64` と `Double` の変換を `Integer` に通すと符号を失う。
そこで、次の二つを直接の変換にし、どちらの向きも GHC と同じ値にする。

`fromIntegral` は、`Integral` に加える内部のメソッド `integralToNum :: Num b => a -> b` を呼ぶ。
既定の実装は、今と同じ `fromInteger (toInteger x)` である。
`Word` と `Word64` の実装は、`Num` に加える内部のメソッド `fromWordBits :: Int -> a` に、64 ビットの並びを渡す。
`fromWordBits` の既定の実装は `fromInteger` で、`Double` だけが、並びを符号なしの整数として読む。
整数の型どうしの変換は、今と同じ 64 ビットの並びを通るので、GHC と一致する。

`Double` の `fromWordBits` は、値が `2^63` 以上のとき、`(n >> 1) | (n & 1)` を `Double` に直して 2 倍する。
最下位の桁を残すので、丸めは一度だけになり、最も近い値を偶数への丸めで選べる。
`Word` と `Word64` の `toRational` も、同じ変換を使う。

`round` の型を `Integral b => Double -> b` に変える。
丸めた整数の下位の 64 ビットを `fromInteger` に渡すので、どの型でも、型の幅で折り返した値になる。
絶対値が `2^63` 以上の値は、仮数と指数に分け、仮数を指数だけ左へシフトして下位の 64 ビットを作る。
無限大と NaN は `0` にする。
結果は、最適化しない GHC（`-O0`）と一致する。
`-O1` の GHC は、`2^63` 以上の値を `Int`、`Word8`、`Int32` に丸めるときに別の値を返すので、その場合は合わせられない。

[ADR 0169](0169-make-haskell-float-binary32.md) も `round` の引数を広げる。
両方を実装した後の型は、`(Real a, Integral b) => a -> b` とする。
`Float` の `fromWordBits` は、同じ手順で `Float` へ一度だけ丸める。
この二つは、後に実装する変更に含める。

### `Data.Bits`

`Data.Bits` の関数を、型クラス `Bits` と `FiniteBits` のメソッドにする。
メソッドは、Haskell 2010 の `Data.Bits` のものに、今ある `unsafeShiftL`、`unsafeShiftR`、`bitSizeMaybe` と、`zeroBits`、`countLeadingZeros`、`countTrailingZeros` を加える。
インスタンスは、`Int` と 9 個の型に作る。

量が型の幅以上のとき、`shiftL` は `0`、`shiftR` は `0` か `-1` を返す。
`rotateL` と `rotateR` は、型の幅で回す。
負の量の `shiftL`、`shiftR`、`bit`、`setBit`、`clearBit`、`complementBit`、`testBit` は、`arithmetic overflow` の例外にする。
今の `shiftL` と `shiftR` は、`Int` の負の量に `0` か `-1` を返す。
`unsafeShiftL` と `unsafeShiftR` は、量が `0` 以上で型の幅より小さいときだけ、GHC と合わせる。

### 定数

`2^63` 以上 `2^64` 未満の 10 進の定数は、型が決まった後に、次のとおり扱う。

| 決まった型 | 扱い |
| --- | --- |
| 9 個の型 | 受けいれ、型の幅で折り返す |
| `Double` | 受けいれる。64 ビットの整数を通さずに、書かれた値から直接 `Double` にする |
| `Int`（別名の `Integer` を含む） | 今と同じく、ビルドの誤りにする |
| コンパイル時に決まらない型（`Num a =>` の関数の中など）と、利用者が定義した型 | 今と同じく、ビルドの誤りにする |

`Int` の定数を GHC と同じく折り返すと、別名の `Integer` の定数まで黙って負の値になる。
二つを区別できない間は、誤った値を返すより、ビルドの誤りにするほうがよい。
型が決まらない定数も、`Integer` として `fromInteger` に渡るので、同じ理由で誤りにする。

例外は、定数 `9223372036854775808` に符号の反転を直接つけた `-9223372036854775808` だけである。
式でもパターンでも、`Int` の `minBound` として受けいれる。
この値は、`Int` でも `Integer` でも正しい。

`2^64` 以上の定数は、`Double` を除いて、今と同じくビルドの誤りにする。
16、8、2 進の定数は、`Double` を除いて、今と同じく 64 ビットの並びとして読む。

`LitTy` に、固定幅の型を表す `Fixed` を加える。
型が決まる定数は、コンパイル時に正規化した値にし、`fromInteger` を呼ばない。
定数のパターンも同じ値と比べるので、`Word8` のパターン `300` は `44` に当たる。
型の幅に入らない定数は、警告を出さずに折り返す。

### 除算と例外

`Int` と 9 個の型の `quot`、`rem`、`div`、`mod`、`quotRem`、`divMod` は、除数を先に調べる。

| 計算 | 結果 |
| --- | --- |
| 除数が `0` | 例外。文面は `divide by zero` |
| 符号つきの型の `minBound` を `-1` で `quot`、`div` | 例外。文面は `arithmetic overflow` |
| 同じ値の `rem`、`mod` | `0` |
| 同じ値の `quotRem`、`divMod` | 組は返る。商を使うと例外、剰余は `0` |

例外は、`error` と同じ `ErrorCall` で投げる。
`SomeException` で捕まえられ、捕まえなければ [ADR 0167](0167-report-uncaught-exceptions.md) の失敗になる。

`ADR 0170`（提案中） は、フロントエンドが除数を調べて `__division_by_zero` を使うと書く。
Haskell のフロントエンドは、この組み込みを使わず、例外を投げる。
`__division_by_zero` はプログラムを止めるので、捕まえられない。
GHC では `0` での除算は捕まえられる例外で、`SomeException` で捕まえて続けるプログラムを、そのまま動かすためである。

除数が `0` と `-1` のどちらでもない定数なら、検査を出さない。

### 列挙

`enumFrom`、`enumFromThen`、`enumFromTo`、`enumFromThenTo` を、Haskell 2010 と同じく `Enum` のメソッドにする。
既定の実装は、今の関数と同じとする。
`[a ..]` などの列挙の式は、メソッドを呼ぶ（`languages/haskell/src/lower.rs:2697-2700`）。

`Int` と 9 個の型では、次のとおりにする。

- `enumFrom` は `maxBound` で終わる。`enumFromThen` は、増えるときは `maxBound`、減るときは `minBound` を超えない最後の値で終わる。
- 次の値が範囲に入るかを、足す前に調べる。`enumFromTo` の上限が `maxBound` でも終わる。
- `succ maxBound`、`pred minBound`、範囲の外の `toEnum` は、`error` と同じ例外にする。文面は、不変条件の後の表のとおり GHC に合わせる。

### 標準ライブラリの直し

「原因と、別名に頼る箇所」の表の箇所を、独立した型に合わせて直す。

- バイトを読むプリミティブの結果は `0` から `255` なので、型だけを変えて `Word8` にする。正規化はしない。
- `Data.Text` などの内部のバイトの計算は、`Int` のまま残す。公開する関数の型だけを `Word8` に合わせる。
- `Storable` は、型の幅のバイト数を読み書きする。`Storable Int` は、`peek` と `poke` も 8 バイトにする。`Foreign/Storable.hs:48-68` の注釈は消す。
- `Data.Text.Lazy.length` の結果を `Int64` にする。
- `Data.ByteString.Builder` は、値を今と同じ `Int` のフィールドに、64 ビットの並びで入れる。

### 文書

[仕様](../specifications.md) 235 行の「`Int` の別名で、型の幅で桁があふれない」を、「独立した型で、GHC と同じく型の幅で折り返す」に書き換える。
236 行の「`Data.Bits` の演算は `Int` だけに定義する」も、型クラスの説明に書き換える。
`Integer` の扱い、大きな定数の扱いの表、下の「実装しないこと」にある GHC との違いを書く。

## 実装しないこと

- `Integer` を正確な整数にすること。`Int` の別名のままとする。そのため、次の結果は GHC と違うまま残る。別の ADR で決める。
  - `Word` と `Word64` の `2^63` 以上の値の `toInteger` は、負になる。
  - `fromInteger (toInteger x)` と書いて `Double` に直すと、負の値になる。`fromIntegral` と `realToFrac` は GHC と一致する。
  - `Integer` の計算と、`2^63` 以上の 16、8、2 進の `Integer` の定数は、64 ビットで折り返す。
  - `Double` から `Integer` への `round` は、`2^63` 以上の値で 64 ビットに折り返す。
  - `Integer` の `quot (-9223372036854775808) (-1)` は、`9223372036854775808` ではなく例外になる。
  - `[n ..] :: [Integer]` は、無限に続かず、`9223372036854775807` で終わる。
- `2^63` 以上の 10 進の定数を、`Int` で折り返すこと。GHC は警告を出して折り返すが、mimoid はビルドの誤りにする（「定数」）。
- `ArithException` の型と、それを選んで捕まえること。今の `throw` は、どの例外も `ErrorCall` に変える（`languages/haskell/lib/Control/Exception.hs:86-87`）。そのため、`try` で `ErrorCall` だけを捕まえるプログラムは、GHC では捕まえない `0` での除算も捕まえる。例外の種類の区別は、別の ADR で決める。
- `Data.Array` と `Data.Array.Unboxed` の添字を `Ix i` に広げること。別名のおかげで動いていた `UArray Word8 Bool` のような配列は、型の誤りになる。peg-hs と golem の配列の添字は `Int` だけで、広げると添字の計算に型クラスの呼び出しが入る。
- 組の成分を取り出して比べる式を、最適化が誤ること（「`Int` の 64 ビットの境目」）。原因は未確認である。別の ADR で直す。
- `W8#`、`I32#` などの構築子と、`Word8#` などのプリミティブの型を分けること。peg-hs と golem は使わない。
- `Natural` の変更。
- 型の幅に入らない定数への警告。
- `Data.Bits` の演算子 `.<<.`、`.>>.`、`.^.`。
- `deriving` した `Enum` の `enumFrom` の変更。

## 型とデータ構造

```rust
// languages/haskell/src/infer.rs
pub enum LitTy {
    Int,
    Double,
    /// 固定幅の型。定数をコンパイル時に正規化する。
    Fixed(FixedInt),
    Dict(Dict),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedInt {
    /// 8、16、32、64 のどれか。`Word` は 64。
    pub bits: u8,
    pub signed: bool,
}

/// ソースに書かれた整数の定数。型が決まるまで、値と書き方を保つ。
pub struct IntConst {
    pub digits: String,
    /// 2、8、10、16 のどれか。
    pub radix: u8,
    /// 符号の反転が直接ついている。
    pub negated: bool,
}

impl FixedInt {
    /// 型の修飾した名前から選ぶ。`GHC.Word.Word8` など。
    pub fn from_type_name(name: &str) -> Option<Self>;
    /// 下位の `bits` 桁を、この型の正規の形にする。
    pub fn normalize(self, raw: u64) -> i64;
}
```

```haskell
-- languages/haskell/lib/GHC/Word.hs
data Word8

prim'narrowWord8 :: Int -> Word8  -- 正規化する
prim'word8ToInt :: Word8 -> Int   -- 型だけを変える
```

```haskell
-- languages/haskell/lib/Prelude.hs に加えるメソッドと、変える型
class (Num a, Ord a) => Integral a where
  integralToNum :: Num b => a -> b
  integralToNum x = fromInteger (toInteger x)

class Num a where
  fromWordBits :: Int -> a       -- 64 ビットの並び
  fromWordBits n = fromInteger n

round :: Integral b => Double -> b
```

[ADR 0169](0169-make-haskell-float-binary32.md) も `LitTy` に `Float` を加える。
`LitTy` の二つの変更は、互いに独立している。
`round` の型は、「`Double` との変換」のとおり、後に実装する変更で合わせる。

## 不変条件

- I1: 9 個の型の `Num`、`Integral`、`Bits`、`FiniteBits`、`Eq`、`Ord`、`Bounded` の演算は、GHC と同じ値を返す。`toInteger` は、`2^63` 以上の値を除く。`unsafeShiftL` と `unsafeShiftR` は、量が `0` 以上で型の幅より小さいときに限る。
- I2: 整数の型どうしの `fromIntegral` と、整数の型から `Double` への `fromIntegral` と `realToFrac` は、GHC と同じ値を返す。`Double` から整数の型への `round` は、最適化しない GHC と同じ値を返す。`Integer` を除く。
- I3: 9 個の型の値は、いつも「型と表現」の表の形である。
- I4: 9 個の型の `show`、`read` と、`showHex` は、GHC と同じ結果を返す。
- I5: 9 個の型では、`0` 以上 `2^64` 未満の定数は、10 進と 16 進で同じ値になり、定数とパターンは型の幅で折り返した値になる。`Int` と型が決まらない定数では、`2^63` 以上の 10 進の定数は、`-9223372036854775808` を除いて、ビルドの誤りになる。
- I6: `Int` と 9 個の型の除算は、除数が `0` のときと、商が型に入らないときに、値を返さずに例外を投げる。aarch64、x86_64、wasm で同じである。
- I7: `Int` と 9 個の型の列挙は、GHC と同じ有限の列を返す。`succ`、`pred`、`toEnum`、`fromEnum` は、範囲の外で GHC と同じ文面の例外を投げる。`Ix` のメソッドは、GHC と同じ値を返す。
- I8: 9 個の型と `Int` は、互いに別の型である。別々のインスタンスを持て、変換せずに混ぜた式は型の誤りになる。
- I9: `Storable` の `peek` と `poke` は、型の幅のバイトだけを読み書きする。
- I10: `HaskellInterface` は、9 個の型をそれぞれの名前で示す。
- I11: 次のどれも使わないプログラムは、この ADR の前と同じ結果を返す。
  - 9 個の型、`Data.Text.Lazy.length`、`Data.Array` と `Data.Array.Unboxed` の `Int` 以外の添字
  - `Double` の位置の `2^63` 以上の整数の定数と、絶対値が `2^63` 以上の `Double`、無限大、NaN の `round`
  - 例外になる計算と、量が負のシフトとビットの操作
  - 上限の無い `Int` の列挙の、`maxBound` を超えた部分
  - `Int` の `peek` と `poke`
  - `Int` の `read` と `reads` に渡す、括弧、16、8、2 進の数、`-` の後の空白、小数か指数の形の数

期待する値は、GHC 9.14.1 の `-O0` で確かめた。
ただし、「ビルドの誤り」と `HaskellInterface` の行は、GHC の結果ではなく、この ADR が決める結果である。
例外の文面は、`ErrorCall` の中身で比べる。
mimoid の `SomeException` の `show` は、文面を示さないためである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Word8` の `255 + 1`、`0 - 1`、`16 * 16` | `0`、`255`、`0` | I1 |
| `Int8` の `127 + 1`、`negate minBound`、`abs minBound` | `-128`、`-128`、`-128` | I1 |
| `divMod (minBound :: Int8) 3`、`quotRem (minBound :: Int8) 3` | `(-43,1)`、`(-42,-2)` | I1 |
| `Word64` の `maxBound` の `div 10`、`mod 10` | `1844674407370955161`、`5` | I1 |
| `(-1 :: Word64) < 1`、`shiftR (-1 :: Word64) 60` | `False`、`15` | I1 |
| `shiftR (0x80 :: Int8) 1`、`shiftR (0x80 :: Word8) 1` | `-64`、`64` | I1 |
| `shiftL (1 :: Int8) 7`、`shiftL (1 :: Word8) 8`、`shiftR (-1 :: Int8) 8` | `-128`、`0`、`-1` | I1 |
| `rotateL (0x81 :: Int8) 1`、`rotateL (0x81 :: Word8) (-1)` | `3`、`192` | I1 |
| `popCount (-1 :: Int16)`、`countLeadingZeros (1 :: Word8)`、`countTrailingZeros (0 :: Word32)` | `16`、`7`、`32` | I1 |
| `unsafeShiftL (255 :: Word8) 1`、`unsafeShiftL (64 :: Int8) 1` | `254`、`-128` | I1 |
| `countLeadingZeros (-1 :: Int8)`、`popCount (-1 :: Int8)`、`popCount (minBound :: Int8)` | `0`、`8`、`1` | I1 |
| `rotateL (minBound :: Int8) 1`、`rotateR (1 :: Int8) 1` | `1`、`-128` | I1 |
| `bit 7 :: Int8`、`clearBit (-1 :: Int8) 7`、`setBit (0 :: Word8) 8` | `-128`、`127`、`0` | I1 |
| `testBit (-1 :: Int8) 7`、`testBit (-1 :: Int8) 8` | `True`、`False` | I1 |
| `complement (0 :: Word16)`、`shift (1 :: Word8) (-1)`、`rotate (1 :: Word8) (-1)` | `65535`、`0`、`128` | I1 |
| `signum (minBound :: Int8)`、`signum (maxBound :: Word64)` | `-1`、`1` | I1 |
| `fromIntegral (0xfffe :: Word16) :: Int16`、`0xfffffff0 :: Word32` を `Int32` を経て `Int` にする | `-2`、`-16` | I2 |
| `fromIntegral (maxBound :: Word64) :: Double`、`realToFrac (maxBound :: Word64) :: Double` | どちらも `1.8446744073709552e19` | I2 |
| `Word64` の `2^63 + 1024`、`2^63 + 1025` を `fromIntegral` で `Double` にする | `9.223372036854776e18`、`9.223372036854778e18` | I2 |
| `round (300.0 :: Double) :: Word8`、`round (-1.0 :: Double) :: Word8`、`round (2.5 :: Double) :: Int64` | `44`、`255`、`2` | I2 |
| `round (1e19 :: Double) :: Word64`、`round (1e20 :: Double) :: Word64` | `10000000000000000000`、`7766279631452241920` | I2 |
| `round (1e19 :: Double) :: Int`、`round (0 / 0 :: Double) :: Int` | `-8446744073709551616`、`0` | I2 |
| `sum [200, 100] :: Word8` | `44` | I1, I3 |
| `Map` に `fromIntegral 257 :: Word8` の鍵で入れ、`1` で引く | 見つかる | I3 |
| `show (maxBound :: Word64)`、`showsPrec 7 (-5 :: Int8) ""` | `18446744073709551615`、`(-5)` | I4 |
| `read "300" :: Int8`、`read "-1" :: Word8`、`read "18446744073709551615" :: Word64` | `44`、`255`、`18446744073709551615` | I4 |
| `read "0xff" :: Word8`、`read "0o17" :: Int`、`read "0b101" :: Int` | `255`、`15`、`5` | I4 |
| `read " ( 5 ) " :: Word8`、`read "(-5)" :: Int`、`read "- 5" :: Int` | `5`、`-5`、`-5` | I4 |
| `read "18446744073709551616" :: Word8`、`read "36893488147419103233" :: Word64` | `0`、`1` | I4 |
| `reads "12abc" :: [(Word8, String)]`、`reads "0xg" :: [(Int, String)]` | `[(12,"abc")]`、`[(0,"xg")]` | I4 |
| `reads "12.5"`、`reads "1e3"`、`reads "-(5)"`（`[(Int, String)]`） | どれも `[]` | I4 |
| `14695981039346656037 :: Word64` の `showHex` | `cbf29ce484222325` | I4, I5 |
| `-9223372036854775808 :: Int`、`9223372036854775808 :: Int64` | どちらも `-9223372036854775808` | I5 |
| `9223372036854775808 :: Int`、`9223372036854775808 :: Integer` | ビルドの誤り | I5 |
| `f :: Num a => a`、`f = 14695981039346656037` | ビルドの誤り | I5 |
| `0xff :: Int8` | `-1` | I5 |
| `case (300 :: Word8) of { 44 -> "a"; _ -> "b" }` | `a` | I5 |
| `f :: Word8 -> Int` のパターン `f (-1) = 1` に `255` を渡す | `1` | I5 |
| `Word8` の `div 1 0`、`Int` の `mod 1 0` | 例外 `divide by zero` | I6 |
| `Int8`、`Int64`、`Int` の `div minBound (-1)` | 例外 `arithmetic overflow` | I6 |
| `rem (minBound :: Int8) (-1)` | `0` | I6 |
| `shiftL (1 :: Word8) (-1)`、`bit (-1) :: Int8`、`testBit (1 :: Int8) (-1)` | 例外 `arithmetic overflow` | I1 |
| `[250 ..] :: [Word8]`、`[250, 252 .. 255] :: [Word8]` | `[250,251,252,253,254,255]`、`[250,252,254]` | I7 |
| `[1, 50 ..] :: [Int8]`、`[3, 2 ..] :: [Word8]` | `[1,50,99]`、`[3,2,1,0]` | I7 |
| `take 2 [maxBound :: Int ..]` | `[9223372036854775807]` | I7 |
| `last ([1, 3 ..] :: [Word8])` | `255` | I7 |
| `succ (maxBound :: Int)` | 例外 ``Enum.succ{Int}: tried to take `succ' of last tag in enumeration`` | I7 |
| `pred (0 :: Word8)` | 例外 ``Enum.pred{Word8}: tried to take `pred' of first tag in enumeration`` | I7 |
| `toEnum 300 :: Word8` | 例外 `Enum.toEnum{Word8}: tag (300) is outside of enumeration's range (0,255)` | I7 |
| `fromEnum (maxBound :: Word64)` | 例外 `Enum.fromEnum{Word64}: value (18446744073709551615) is outside of Int's bounds (-9223372036854775808,9223372036854775807)` | I7 |
| `index (minBound :: Int8, maxBound) 100`、`rangeSize (minBound :: Int8, maxBound)` | `228`、`256` | I7 |
| `index (2^63 :: Word64, maxBound) (2^63 + 5)`、`range (250, 255 :: Word8)` | `5`、`[250,251,252,253,254,255]` | I7 |
| `instance C Word8` と `instance C Int` を書く | 検査に成功 | I8 |
| `f :: Int -> Word8`、`f x = x` | 型の誤り | I8 |
| 番地 `p` に `Word8` を `poke` した後の、`p + 1` のバイト | 変わらない | I9 |
| `f :: Word8 -> Word -> Int32` を公開するモジュールの型 | `GHC.Word.Word8 -> Prelude.Word -> GHC.Int.Int32` | I10 |

## 受けいれ条件

- A1: `languages/haskell/tests/adr0173.rs` が、I1 から I11 を、aarch64-apple-darwin のネイティブと wasm32-wasip1 で確かめる。I2 の `Double` との変換と I6 は、x86_64 でも確かめる。
- A2: `Word8` と `Int8` の次の演算が、引数の全ての組（一つの演算に 65536 組）で GHC と一致する。結果は演算ごとの検査和で比べ、期待値として置くのは次の表だけにする。
  - 左の引数、右の引数の順に、どちらも `minBound` から増やす。結果を 64 ビットの 2 の補数に直し、下位のバイトから 8 バイトずつ、64 ビットの FNV-1a に入れる。
  - 比較の結果は `0` か `1` とする。除数が `0` の組は除算をせずに `1000` を、`Int8` の `quot` と `div` の `minBound` と `-1` の組は `1001` を入れる。
  - 検査和は `Int` で計算し、調べる型の誤りが検査和の計算に混ざらないようにする。

  | 演算 | `Word8` | `Int8` |
  | --- | --- | --- |
  | `+` | `7bf1c25465b82325` | `514d18c365b88b25` |
  | `-` | `a485f20e0e382325` | `ea4ffa1aa8c17f25` |
  | `*` | `cdb2b4ac81487325` | `4684558768cc9725` |
  | `.&.` | `3345dcf2d4d8a325` | `8a7ec2d69c2bc525` |
  | `.\|.` | `12bd90c2fca12325` | `2ed2bf31c2f59b25` |
  | `xor` | `64729acf665a2325` | `5c2874a5ad082325` |
  | `quot` | `6830b5bd0bc81fad` | `84606e9836f4ed5b` |
  | `rem` | `b1e3b4258a5f0b87` | `a21192f15174cbea` |
  | `div` | `6830b5bd0bc81fad` | `c187c02dec2d5a87` |
  | `mod` | `b1e3b4258a5f0b87` | `af332c32521a5e20` |
  | `==` | `62c67ea9f76d1325` | `62c67ea9f76d1325` |
  | `<` | `ffa086ee0e312325` | `ffa086ee0e312325` |
  | `<=` | `48cb23975aec1325` | `48cb23975aec1325` |

  表の値は GHC 9.14.1 の出力で、C の `uint8_t` と `int8_t` で計算した値とも一致した。
  試験は、Rust の `u8` と `i8` の `wrapping_add` などで同じ検査和を計算し、表とも比べる。
  食い違ったときは、同じ計算で最初に違う組を示す。
  ほかの型は、範囲の両端、その隣、`0`、`1`、`-1` の組で比べる。
- A3: peg-hs と golem の計算を写した次のプログラムが、GHC と同じ値を出す。
  - FNV-1a の空の列、`a`、`foobar`: `cbf29ce484222325`、`af63dc4c8601ec8c`、`85944171f73967e8`
  - peg-hs の `WorkDir.hs` の `mix`（定数 `bf58476d1ce4e5b9`、`94d049bb133111eb`）で、シード値 `0` の始めの 4 個: `e220a8397b1dcdaf`、`6e789e6aa1b965f4`、`06c45d188009454f`、`f88bb8a8724c81ec`
  - golem の `Enum.hs` の `mix64`（定数 `ff51afd7ed558ccd`、`c4ceb9fe1a85ec53`）で、シード値 `0` の始めの 4 個: `9ca066f1a4ab2eea`、`d30b054265133dd7`、`d7f1515598b6b983`、`6ae4c48206c1097e`
  - 空の列と `abc` の SHA-256: `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`、`ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad`
  - 空の列と `abc` の SHA-1: `da39a3ee5e6b4b0d3255bfef95601890afd80709`、`a9993e364706816aba3e25717850c26c9cd0d89d`
- A4: 既存の Haskell の試験と、公式テストの一覧 `languages/haskell/official-tests.tsv` の成功の件数が減らない。公式テストの成功は 7 件しか無いので、peg-hs の実行時ライブラリをコンパイルする既存の試験 `languages/haskell/tests/adr0132.rs` を、peg-hs の clone がある環境で動かして成功させる。clone が無い環境では、この試験は peg-hs の部分を調べずに終わる。
- A5: 変更の前と後の、次の時間を `docs/benchmarks/` に記録する。
  - 対象は、peg-hs の生成したパーサーでの構文解析、CBOR の書き出し、1 億回の `Int` の `quot` のループ、1 億回の `Word8` の `+` のループ、`Data.Bits` を使うプログラムのビルドである。
  - 同じ機械で、リリースビルドの変更前と変更後を交互に 5 回ずつ動かし、中央値、最小値、最大値を記録する。
  - 遅くなってよい割合は、根拠になる計測が無いので、ここでは決めない。変更後の中央値が、変更前の最大値を超えた対象があれば、マージの前に、値と原因を示して指示者に受けいれるかを聞く。

## テスト設計

`languages/haskell/tests/adr0173.rs` に次の試験を置く。

- `adr0173_i1_operations_match_ghc`
- `adr0173_i1_word8_and_int8_checksums_match_ghc_for_all_pairs`
- `adr0173_i1_hashes_and_random_numbers_match_ghc`
- `adr0173_i2_from_integral_between_integer_types`
- `adr0173_i2_double_conversions_round_once_and_wrap`
- `adr0173_i3_values_stay_normalized`
- `adr0173_i4_show_read_and_show_hex`
- `adr0173_i5_literals_and_patterns_wrap`
- `adr0173_i5_large_decimal_int_literals_are_rejected`
- `adr0173_i6_division_failures_throw`
- `adr0173_i7_enumerations_stop_at_bounds`
- `adr0173_i7_enum_errors_and_ix_match_ghc`
- `adr0173_i8_types_are_distinct`
- `adr0173_i9_storable_uses_type_width`
- `adr0173_i10_interface_names_types`
- `adr0173_i11_int_programs_are_unchanged`

I3 は、正規化を忘れると結果が変わる使い方（比較、`Map` の鍵、`show`、`fromIntegral`、除算）を、各演算の結果に続けて確かめる。

## トレードオフ

別名を残し、演算ごとに切り詰める案は採らない。
別名は型を読むときに消えるので、演算の側で幅を知るには、結局、型を分ける必要がある。
`Storable` の幅と、`Int` とは別のインスタンスも、別名のままでは直らない。

`newtype Word8 = Word8 Int` とする案は、`Int` のインスタンスを使い回せる。
しかし、`deriving` で得た演算は折り返さないので、書くインスタンスの量は変わらない。
中間表現で値を包む構築子が残るかも調べる必要があるので、`Float` と同じく構築子の無い型にする。

演算のたびに値を正規化せず、比べるときに正規化する案は、加算の列が速い。
しかし、値を読む全ての場所で正規化が要り、一箇所の漏れが誤った値になるので、採らない。

加算、減算、乗算は、正規化の分だけ遅くなる。
`Word`、`Word64`、`Int64` には、この命令が要らない。
今の `Int` の `+` は、メソッドが組み込みの別名なので、直接の命令になる。
正規化のある型の `+` は組み込みの別名にならず、インライン展開が効かなければ、関数の呼び出しが残る。
`--dump-mssa` で、型の決まった `Word8` の `+` に呼び出しが残らないことを確かめ、残るなら正規化まで含む組み込みにする。
`Int` の除算は、除数の検査の分だけ遅くなる。
どちらの量も計っていないので、A5 で記録する。
peg-hs の構文解析の速い経路は、変えない `Int` の加減算とプリミティブを使うので、影響は小さい見込みである（推測）。

`Int` と `Word8` を混ぜても通っていた、GHC では誤りのプログラムは、ビルドできなくなる。
今 mimoid で動き、GHC でも動くプログラムでは、`Int` 以外の添字の配列だけが、ビルドできなくなる見込みである。
見込みは、「GHC より狭い型の関数」で比べた、型の署名からの推測である。

`integralToNum` を加えずに `fromIntegral` を `Integer` に通したままにすると、メソッドは増えない。
しかし、`Word64` から `Double` への変換が黙って負の値になるので、採らない。
`fromIntegral` は、型が決まらない場所で、型クラスの呼び出しが 2 回から 3 回に増える。

`2^63` 以上の 10 進の定数を `Int` で折り返す案は、GHC の `Int` と一致する。
しかし、別名の `Integer` では、今のビルドの誤りが、黙った誤った値に変わるので、採らない。
`Integer` を独立した型にすれば、`Int` でも GHC と同じにできる。

Emet は、別名が展開された `Int` として、これらの型の関数を呼んでいる。
この変更の後に型の対応を足さないと、Emet での結果は型によって変わる。

- `GHC.Word.Word8` などの 8 個は、修飾した名前のまま残り、Emet のどの型とも一致しない。
- `Prelude.Word` は、短い名前 `Word` に直され（`tett23/emet` の `src/haskell_import.rs:2001-2012`）、Emet の組み込みの `Word` と同じ型になる。境界の検査は素通しになるので（同 2190 行）、拒まれず、範囲を調べない値が渡る。

そのため、Emet が固定する mimoid の版を、この変更を含む版に上げるときは、9 個の型を Emet の型に対応させることを、同じ変更に必ず含める。
対応を足す前に、版だけを上げてはならない。
値の形と範囲は、`tett23/emet ADR 0144`（提案中）の固定幅の型と同じなので、値の変換は要らない。

二つの ADR の次の記述も、型の対応と合わせて見直す必要がある。

- `tett23/emet ADR 0141` の「実装しないこと」は、`Word8` などは `Int` の別名なので、境界では区別できないと書く。この変更の後は区別できる。
- `tett23/emet ADR 0144` の I14 は、Haskell の `Word64` の FNV-1a を呼ぶと、前と同じ値になると書く。これは、`Word64` の対応がある場合にだけ成り立つ。

## 参考文献

- [仕様](../specifications.md)
- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0069](0069-haskell-base-library-expansion-and-deriving.md)
- [ADR 0132](0132-support-ghc-io-and-cbor-direct-for-parser-speedup.md)
- [ADR 0167](0167-report-uncaught-exceptions.md)
- [ADR 0169](0169-make-haskell-float-binary32.md)
- `tett23/emet ADR 0141`、`tett23/emet ADR 0143`、`tett23/emet ADR 0144`（提案中）
- [Haskell 2010 Language Report, 6.4 Numbers](https://www.haskell.org/onlinereport/haskell2010/haskellch6.html)
