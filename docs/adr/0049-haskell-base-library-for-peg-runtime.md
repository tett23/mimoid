# ADR 0049: Haskell のフロントエンドに、peg-runtime が使う標準のライブラリと型クラスの意味を足す

Status: superseded [{"part":"「モジュールごとの作り」のうち、`Data.ByteString` が位置を持たないことと、`Text` と `ByteString` の遅延の型が正格の型と同じ表現であること","by":["docs/adr/0198-complete-haskell-text-and-bytestring.md"],"kind":"replace"},{"part":"「モジュールごとの作り」のうち、平衡木を自分で書き、表の関数だけを置くこと","by":["docs/adr/0199-complete-haskell-containers.md"],"kind":"replace"},{"part":"`Control.Monad.State.Strict` の中身","by":["docs/adr/0201-add-haskell-monad-transformers.md"],"kind":"replace"},{"part":"`Data.Array.Unboxed` を配列の組み込みの演算で作ること","by":["docs/adr/0205-add-haskell-arrays.md"],"kind":"replace"},{"part":"`unsafeCoerce` を恒等の関数にすること","by":["docs/adr/0253-give-unsafe-coerce-a-defined-meaning.md"],"kind":"replace"},{"part":"受けいれ条件 A2 の、確かめに使う peg-hs の版と、ファイルと標準入出力に書く関数を除くこと","by":["docs/adr/0320-check-haskell-against-the-pinned-peg-hs.md"],"kind":"replace"}]

## 文脈

[ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md) は、peg-hs が生成するパーサーと peg-runtime を、Haskell のフロントエンド（`mimoid-hs`）が構文として読めるようにする。
構文を読めても、二つのソースは GHC の標準のライブラリ（`base`、`containers`、`text`、`bytestring`）の関数と、利用者が定義した `Monad` のインスタンスに依存する。
今の `mimoid-hs` は、これらの多くを持たない。
さらに、持たない関数を使ったプログラムが、エラーにならずに誤った値を出す場合がある。

この ADR は、peg-runtime を正しくコンパイルするのに足りない意味の側の機能を足す。
足すのは、利用者が定義した `Monad` の `do`、解決できない名前のエラー、`ST` と `STRef`、そして peg-runtime が使う範囲の標準のライブラリである。
ホストとバイト列をやりとりする仕組みは [ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) で扱う。

## 調査した事項

調べたのは mimoid `b620a21008682af91256ec03840c0c4cfae5c5f0` の `languages/haskell` と、peg-hs `6643a4119444992d3e0ea0818041db06abeb0fe6` の peg-runtime である。
`mimoid-hs` は `cargo build --release` で作り、aarch64-apple-darwin で動かした。
[ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md) の構文の不足を避けるため、`data` と `newtype` の宣言には `deriving` を付けて試した。

### 標準の関数の作り

`mimoid-hs` は、標準の関数を Haskell のソースとしては持たず、下ろし（`languages/haskell/src/lower.rs`）の中で名前で照合して組み込みの演算に置き換える。
たとえば `newIORef` は `PrimOp::RefNew` に（1203 行）、`return` と `pure` は専用の下ろしに（1238 行）置き換える。
型クラスのインスタンスのメソッドは、型で選び分けずに、最上位の関数として並べる（`lower.rs` の 262 行から 276 行）。
下ろしは型の推論をせず、型の宣言は引数の数と浮動小数点数の位置を知るためだけに読む（283 行から 290 行）。
mimoid の中間表現の組み込みの演算（`src/mcore.rs` の `PrimOp`）には、参照（`RefNew`、`RefGet`、`RefSet`）、配列（`ArrayNew`、`ArrayLen`、`ArrayGet`、`ArraySet`）、バイト列（`BytesNew`、`BytesLen`、`BytesGet`、`BytesSet`）、文字列（`StrLen`、`StrByteAt`、`StrSlice` など）がある。

### 数行のプログラムでの結果

| プログラム | 期待 | 結果 |
| --- | --- | --- |
| `newtype St a = St (Int -> (a, Int))` に `Monad` のインスタンスを定義し、`do` で状態を読んで 10 倍して返す（初期値 4） | `40` | `43828708000` を出した |
| 同じ型に `Functor` のインスタンスを定義し、`fmap (+ 1)` を使う | `5` | `5` を出した |
| `import qualified Data.Map.Strict as M` の後に `print (M.size (M.fromList [(1, 2)]))` | `1` | `4383693872` を出した |
| `print (length [1, 2, 3])` | `3` | `3` を出した |
| `putStrLn (show (length "abc"))` | `3` | `0` を出した |
| `print (fmap (\r -> r + 1) (Just 3))` | `Just 4` | `unknown function 'fmap'` で失敗した |
| `runST`、`newSTRef`、`modifySTRef'`、`readSTRef` を使う 6 行のプログラム | 値を出す | `unknown function 'newSTRef'` で失敗した |
| `import Data.IORef` の後に `newIORef` と `readIORef` を使う | `1` | `1` を出した |

一つ目の結果から、利用者が定義した `Monad` のインスタンスの上の `do` は、誤った値になる。
三つ目と五つ目の結果から、実装の無い関数や、文字列への `length` は、エラーにならずに誤った値になる。
peg-runtime の解析器の型 `P` は `newtype` で、`Monad` のインスタンスを持ち、生成したパーサーは全ての規則で `P` の上の `do` を使う。
したがって、一つ目の誤りを直さない限り、生成したパーサーは動かない。

### peg-runtime が使う標準のライブラリ

peg-runtime の `src` の全てのモジュールが読み込むモジュールと、修飾して使う関数は次のとおりだった（`git show` で `6643a41` の各ファイルを読み、修飾した名前を数えた）。

| モジュール | 使う名前 |
| --- | --- |
| `Control.Monad.ST`、`Data.STRef` | `ST`、`runST`、`STRef`、`newSTRef`、`readSTRef`、`writeSTRef`、`modifySTRef'` |
| `Data.IntMap.Strict` | `IntMap`、`empty`、`insert`、`insertWith`、`lookup`、`adjust`、`delete` |
| `Data.Map.Strict` | `Map`、`empty`、`singleton`、`insertWith`、`lookup`、`delete`、`union` |
| `Data.Set` | `Set`、`empty`、`singleton`、`union`、`toAscList` |
| `Data.IntSet` | `IntSet`、`empty`、`singleton`、`member`、`delete`、`null`、`union` |
| `Data.Array.Unboxed` | `(!)` |
| `Data.Text` | `Text`、`pack`、`length`、`uncons`、`break`、`concat`、`intercalate`、`replicate`、`unlines`、`foldl'` |
| `Data.Text.Internal`、`Data.Text.Array`、`Data.Text.Unsafe` | `Text (..)`、`unsafeIndex`、`iter`、`Iter`、`lengthWord8`、`takeWord8`、`dropWord8` |
| `Data.Text.Encoding` | `encodeUtf8`、`decodeUtf8'`、`decodeUtf8Lenient`、`validateUtf8Chunk` |
| `Data.Text.Lazy`、`Data.Text.Lazy.Builder` | `toStrict`、`Builder`、`fromText`、`fromString`、`singleton`、`toLazyText` |
| `Data.ByteString`、`Data.ByteString.Lazy`、`Data.ByteString.Builder` | `ByteString`、`pack`、`length`、`take`、`stripPrefix`、`toStrict`、`Builder`、`byteString`、`word8`、`word16BE`、`word32BE`、`word64BE`、`toLazyByteString` |
| `Data.List`、`Data.Maybe`、`Data.Char`、`Data.Bits`、`Data.Word`、`Numeric` | `partition`、`sortOn`、`fromMaybe`、`listToMaybe`、`ord`、`shiftL`、`(.|.)`、`Word8`、`Word64`、`showHex` |
| `Control.Monad` | `ap`、`when` |
| `GHC.Exts`、`Unsafe.Coerce` | `Any`、`unsafeCoerce` |

`System.IO` の `Handle` と `hPutBuilder`、`Data.ByteString` の `getContents` は、ファイルと標準入出力に書く経路でだけ使う。

## 実装すること

### 型の推論と、型クラスの辞書渡し

下ろしの前に、Haskell 98 の型の推論（Hindley-Milner と単一の引数の型クラス）を置く。
型クラスのメソッドは、推論した型からインスタンスを選び、辞書を渡す形に下ろす。
`pure`、`return` のように、型クラスの型が結果にだけ現れるメソッドも、推論した型で選ぶ。
値の構築子の印でインスタンスを実行時に選ぶ方法では、これらのメソッドを選べないためである。

推論は、peg-runtime と生成したパーサーが使う範囲に限る。
`forall` を含む型の宣言（`runST` など）は、量化を外側に出した型として扱い、ランク N の型を検査しない。
型の宣言と推論した型が合わないときは、コンパイルのエラーにする。
推論できない式は、今の型の無い下ろしに回さず、コンパイルのエラーにする。

`do` は、推論した文の型の `Monad` のインスタンスの `>>=` に下ろす。
`do` の中の `p <- e` のパターン（[ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md) が下ろしを決めるもの）も、同じインスタンスの `>>=` に渡す。
`IO` も `Monad` のインスタンスの一つとして扱い、今の組み込みの経路はその実装に使う。

### 解決できない名前はエラーにする

下ろしで、定義も組み込みの照合も見つからない名前は、コンパイルのエラー（`unknown function '...'`）にする。
修飾した名前も同じにする。
組み込みの照合は、推論した型が照合の前提の型と合うときだけ使う。
文字列のリテラルの型は `String`（`[Char]`）とし、`length` などのリストの関数は、文字列のリテラルにも同じ値を返す。

### 標準のライブラリをソースで持つ

`languages/haskell/lib/` に、上の表のモジュールを Haskell のソースで置く。
`mimoid-hs` は、ソースの `import` が読み込むモジュールを、このディレクトリから入力に加える。
ソースは `mimoid-hs` の実行ファイルに埋め込み、利用者が場所を指定しなくても使えるようにする。

ソースの中で中間表現の組み込みの演算を呼ぶために、予約した名前の関数（`prim'refNew` など、`prim'` で始まるもの）を下ろしで組み込みの演算に置き換える。
利用者のソースが `prim'` で始まる名前を定義したときは、エラーにする。

モジュールごとの作りは次のとおりとする。

- `Control.Monad.ST` と `Data.STRef`：`ST s a` を、状態を持たない関数の `newtype` にする。`STRef` は参照の組み込みの演算で作る。`runST` は関数を呼ぶだけにする。
- `Data.IntMap.Strict`、`Data.Map.Strict`、`Data.Set`、`Data.IntSet`：平衡木で作り、表の関数だけを置く。
- `Data.Array.Unboxed`：配列の組み込みの演算で作る。
- `Data.Text` と、その `Internal`、`Array`、`Unsafe`：`text` の版 2 と同じく、UTF-8 のバイト列と開始の位置と長さの三つの組を `Text` の構築子にする。peg-runtime は `Text (..)` の構築子で中を見るので、構築子の形を `text` の版 2 に揃える。
- `Data.ByteString`：ずらした位置を持たない、バイト列の組み込みの値そのものを `ByteString` にする。`take` と `stripPrefix` は写しを作る。[ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) は、この表現をそのまま公開の関数の境界で使う。
- `Data.Text.Encoding` と、`Text` と `ByteString` の `Lazy` と `Builder`：バイト列の組み込みの演算で作る。遅延のものは、正格のものと同じ表現にする。
- `GHC.Exts` の `Any` は、どの型とも合う型として推論で扱い、`unsafeCoerce` は恒等の関数にする。
- `Functor`、`Applicative`、`Monad` のクラスと、`Maybe`、リスト、`Either`、`IO` のインスタンスを、`Prelude` のソースに置く。

ファイルと標準入出力の関数（`System.IO` の `Handle` など）は置かない。

## 実装しないこと

- GHC の型システムの全体（複数の引数の型クラス、型族、GADT、ランク N の型の検査）は足さない。
- GHC の標準のライブラリの全体は置かない。peg-runtime が使う範囲だけを置き、関数を足すときは使う例とテストを伴わせる。
- `ST` の実行を、状態のスレッドの分離として検査することはしない。
- 標準のライブラリの速さは、この ADR の受けいれ条件にしない。動くことを先に確かめ、速さは計測の後に別の ADR で扱う。

## 不変条件

- `I1`: 利用者が定義した `Monad` のインスタンスの上の `do` は、そのインスタンスの `>>=` と `pure` を明示して書いたプログラムと同じ値になる。`do` の中のパターンの束縛も同じである。
- `I2`: 定義も組み込みの照合も無い名前を使ったプログラムは、コンパイルのエラーになり、出力（実行ファイルと MCOR）を作らない。
- `I3`: 使う名前の表の関数は、同じ入力で GHC の同じ名前の関数と同じ値を返す。
- `I4`: 利用者のソースが `prim'` で始まる名前を定義すると、コンパイルのエラーになる。
- `I5`: 既存の Haskell の e2e テストの結果は変わらない。
- `I6`: `pure` と `return` は、推論した型の `Monad` のインスタンスのものを使う。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 調査の表の `St` の `Monad` の `do`（初期値 4） | `40` | I1, I6 |
| 同じ計算を `St` の `>>=` と `pure` で書いたもの | `40` | I1 |
| `St` の `do` の中で `(a, b) <- St (\s -> ((s, s + 1), s))` の後に `pure (a + b)`（初期値 4） | `9` | I1 |
| `St` の `do` の中で `Just n <- St (\s -> (Nothing, s))` | 実行時のエラーで止まる | I1 |
| `M.noSuchFn 1` | コンパイルのエラー、出力なし | I2 |
| `length "abc"` | `3` | I2, I3 |
| `fmap (+ 1) (Just 3)` | `Just 4` | I3 |
| `runST` の中で `newSTRef 1`、`modifySTRef' (+ 1)`、`readSTRef` | `2` | I3 |
| `IM.lookup 1 (IM.insertWith (+) 1 2 (IM.insert 1 3 IM.empty))` | `Just 5` | I3 |
| `M.lookup 2 (M.union (M.singleton 1 "a") (M.singleton 2 "b"))` | `Just "b"` | I3 |
| `S.toAscList (S.union (S.singleton 3) (S.singleton 1))` | `[1,3]` | I3 |
| `IS.member 2 (IS.delete 2 (IS.singleton 2))` | `False` | I3 |
| `T.length (T.pack "あa")` と `TU.lengthWord8 (T.pack "あa")` | `2` と `4` | I3 |
| `BS.length (TE.encodeUtf8 (T.pack "あ"))` | `3` | I3 |
| `BL.toStrict (B.toLazyByteString (B.word16BE 258))` を `BS.length` | `2` | I3 |
| `sortOn negate [1, 3, 2]`、`partition even [1, 2, 3]` | `[3,2,1]`、`([2],[1,3])` | I3 |
| `showHex 255 ""`、`shiftL 1 4 .|. 1` | `"ff"`、`17` | I3 |
| `prim'refNew = 1` を定義する | コンパイルのエラー | I4 |
| `languages/haskell/tests/` の既存の e2e | 前と同じ出力 | I5 |

使う名前の表のうち、境界の表に行の無い関数（`Data.Array.Unboxed` の `(!)`、`Data.Text` の `uncons` など）は、テスト設計の節のとおり、関数ごとに一つずつ GHC との比較のテストを置く。

## 受けいれ条件

- `A1`: 調査の表の 8 つのプログラムが、それぞれ次の値を出す。`St` の `do` は `40`、`fmap (+ 1)` は `5`、`M.size (M.fromList [(1, 2)])` はコンパイルのエラー（`size` と `fromList` は使う名前の表に無い）、`length [1, 2, 3]` は `3`、`length "abc"` は `3`、`fmap` の `Maybe` は `Just 4`、`STRef` のプログラムは GHC と同じ値、`IORef` は `1` である。
- `A2`: peg-runtime `6643a41` の `src` の全てのモジュールのうち、ファイルと標準入出力に書く関数を除いたものと、生成した Emet のパーサーを入力にした `mimoid-hs --emit mcor` が 0 で終わる。[ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md) の実装を前提とする。

## テスト設計

先に境界の表の各行を `languages/haskell/tests/e2e.rs` のテスト（`adr0049_i1_...` のように不変条件の番号を名前に入れる）として書き、未実装のときに失敗することを確かめる。
`adr0049_i3_...` は、GHC で同じプログラムを動かした出力を期待の値としてテストに書く。
GHC を CI で動かさないため、期待の値はテストに固定し、その値を得た GHC の版をテストの注記に書く。
A2 は、peg-hs の版と生成の手順を書いたシェルの手順で確かめ、結果を記録する。

## トレードオフ

標準の関数を下ろしの名前の照合で足し続ける道もある。
しかし、`Data.Map` や `Data.Text` の関数を全て照合で書くと、下ろしが大きくなり、関数ごとに中間表現を手で組むことになる。
Haskell のソースで書けば、関数の定義は GHC の標準のライブラリと同じ形で読め、組み込みの演算は参照、配列、バイト列の少数に絞れる。
代わりに、ソースのライブラリは組み込みの照合より遅い可能性がある。
速さは、動いた後に計測して扱う。

型の推論を足すのは、この ADR で最も大きな変更である。
値の構築子の印で実行時にインスタンスを選ぶ方法なら、推論は要らない。
しかし、peg-runtime の解析器の `Monad` のインスタンスは `pure` を使い、生成したパーサーも `do` の終わりで `PegPrelude.pure` を呼ぶ。
`pure` は引数にインスタンスの型の値を持たないので、実行時の印では選べない。
推論の範囲を Haskell 98 の型クラスに絞り、ランク N の型を検査しないことで、変更の大きさを抑える。

解決できない名前をエラーにすると、今は黙ってコンパイルできているプログラムが失敗するようになる。
推論できない式をエラーにすることも同じである。
誤った値を出すより、コンパイルで止まるほうがよいと判断した。

## 参考文献

- [ADR 0048](0048-haskell-syntax-for-peg-hs-generated-parsers.md)
- [peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md)
- mimoid `b620a21`、`languages/haskell/src/lower.rs`（262 行から 290 行、1203、1238 行）、`src/mcore.rs`（`PrimOp`）
- peg-hs `6643a41`、`packages/peg-runtime/`
