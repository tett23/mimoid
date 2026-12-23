# ADR 0207: Haskell の `Data.Binary` を、binary 0.8.9.3 のソースから作る

Status: superseded-pending [{"part":"3 節の、空のインスタンスをいつも誤りにする決定、`binary.patch` の変更のうち、既定の方法を除く項と `MIMOID_REQUIRED` を付ける項","by":["docs/adr/0210-add-functional-dependencies-and-default-signatures.md"],"kind":"replace"},{"part":"「ほかの ADR との関係」の、`Generic` で作った形の条件、「実装しないこと」の `DefaultSignatures`、I6 と、`deriving Generic` と `instance Binary T` を誤りとする境界の入力","by":["docs/adr/0210-add-functional-dependencies-and-default-signatures.md"],"kind":"replace"}]

## 文脈

binary は、値をバイト列に書き、バイト列から読む、GHC に付属するパッケージである。
ファイルに結果を取っておくキャッシュや、画像や圧縮ファイルのような、決まった形のバイト列の読み書きに使われる。

golem は、組版の結果のキャッシュに使う。
使う所は 3 個のファイルで、golem-layout では `Golem.Layout.Paginate.Cache` である。
使う名前は、`Binary` の `get` と `put`、`Get`、`Put`、`getWord8`、`putWord8`、`runGetOrFail`、`runPut` である。

この ADR は、GHC 9.10.3 が持つ binary 0.8.9.3 を取り込む。
あわせて、binary のソースが使う、モナドでない `do` を読めるようにする。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルドと、GHC 9.10.3（binary 0.8.9.3）である。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使われかた

golem の全体が固定する外部の 157 パッケージのうち、試験も含むソースで import する数は、次のとおりである。

| モジュール | パッケージ |
| --- | ---: |
| `Data.Binary` | 17 |
| `Data.Binary.Get` | 8 |
| `Data.Binary.Put` | 6 |
| `Data.Binary.Builder`、`Data.Binary.Get.Internal` | 1 |

`Binary` のインスタンスを、中身を書かずに `instance Binary T` とだけ書くのは、3 パッケージである。
`deriving Generic` を付けた型に使う形で、put と get を自動で作る。

### ソース

binary のソースは、9 個のファイルの 3,322 行である。

| ファイル | 今の mimoid で構文が通らない所 |
| --- | --- |
| `Data.Binary.Get`、`.Get.Internal`、`.Put`、`.Builder` | 修飾したクラスの名前のインスタンスだけ。[ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) が直す |
| `Data.Binary.Class` | GHC の内部の型（`TypeRep` など）のインスタンス |
| `Data.Binary.Generic` | 演算子の型の構築子（`:+:`）と、種の注釈 |

### 型検査と実行

次の所を変えた写しを作り、コンパイルして実行した。

| 変えた所 | 理由 |
| --- | --- |
| モナドでない `do` の 5 か所を、式に直した | 下の節 |
| `readNWith` を除いた | `Ptr` から読む関数を渡す |
| `MonadPlus` のインスタンスを除いた | [ADR 0197](0197-complete-the-general-haskell-modules.md) が足す |
| `Data.ByteString.Lazy` の `Chunk`、`append`、`concat`、書き出しの関数を補った | [ADR 0198](0198-complete-haskell-text-and-bytestring.md) が足す |
| `getWord16host` など、機械の並びの関数を除いた | `Storable` で読む |
| 小数とビットの変換を、仮のものにした | [ADR 0181](0181-match-ghc-floating-point-functions.md) が足す |
| `Data.ByteString.Builder.Prim` を使う所を、同じ結果の書きかたに変えた | 0198 は足さないと決めた |

`Get` と `Put` の写しは、型検査を通った。
13 の場合を試すプログラムの出力は、GHC の binary と一致した。
塊に分かれた入力、足りない入力、`label` の付いた失敗、`<|>` の後戻り、`lookAhead`、`isolate`、`many`、少しずつ渡す `pushChunk` を含む。
失敗のときの位置と文面も、同じである。

`Binary` のクラスは、`()`、`Bool`、`Ordering`、`Int`、`Char`、組、リスト、`Maybe`、`Either`、`ByteString`、`Identity` のインスタンスを写した。
書いたバイト列、読み戻した値、利用者が書いたインスタンス、失敗の文面は、GHC と一致した。
違ったのは、`ByteString` の値を表示する文字列だけで、`"\SOH\STX\ETX"` が `"\1\2\3"` になった。
binary ではなく、今の `ByteString` の `Show` の違いである。

次のものは、今の mimoid では確かめられない。

- 幅の違う整数。
  今は `Int` の別名なので、インスタンスが重なる。
- 正格と遅延の、二つの `ByteString` のインスタンス。
  一つのモジュールに書くと、シンボルが重なり、リンクに失敗した。
  0180 が直す。
- 多倍長の `Integer`、小数、`Map` など。

`Get` の `forall r.` を持つ欄は、今の mimoid では、どの型とも合う型として読まれる。
[ADR 0221](0221-support-the-rest-of-ghc2021.md) の段 4 で、正しい型として調べるようになる。
その後も通るかは、確かめていない。

### モナドでない `do`

`do { e }` は `e` と同じで、`do { let d ; e }` は `let d in e` と同じである（Haskell 2010 の 3.14 節）。
`e` の型は、モナドでなくてよい。

| プログラム | GHC | 今の mimoid |
| --- | --- | --- |
| `f x = do { x + 1 }`（`f :: Int -> Int`） | 動く | 型の誤り |
| `do { let { y = x } ; y + 1 }` | 動く | 同じ |
| `do` の中の `if` だけ、`case` だけ | 動く | 同じ |

今の型推論は、`do` の最後の式が、`m a` の形であることを求める。
binary は、`C $ \inp ks -> do …` のように、関数の本体を字下げのブロックにするために使う。

### 速さと大きさ

2,000 個の `(Int, Maybe Int)` を書いて読み戻すと、命令数は 61.8 億だった。
20,000 個でも、スタックが 8 MB のとき、終わりまで動いた。
50,000 個は、読み戻しが 2 分たっても終わらなかった。
今の `ByteString` の `drop` が、残りの全体を写すので、読む時間が長さの 2 乗になるためと見られる（推測）。
0198 が、写さない形に変える。

`--emit mcor` の CPU 時間は、クラスまで使うプログラムで 3.27 秒だった。

## 実装すること

### 1. モナドでない `do` を読む

`do` の型は、文に `e ;` か `p <- e` があるときだけ、`m a` の形とする。
最後の式と `let` だけの `do` は、最後の式の型をそのまま持つ。
`Monad` の制約も付けない。

下ろしは、`do { let d ; e }` を `let d in e` にする。
[ADR 0201](0201-add-haskell-monad-transformers.md) の 1 節が足す `MonadFail` の制約は、`p <- e` があるときだけなので、関わらない。

### 2. binary のソースを取り込む

次のモジュールを、binary 0.8.9.3 のソースから作り、`languages/haskell/lib/` に置く。

- `Data.Binary`、`Data.Binary.Get`、`Data.Binary.Get.Internal`、`Data.Binary.Put`、`Data.Binary.Builder`
- 中のモジュールの `Data.Binary.Class`、`Data.Binary.FloatCast`、`Data.Binary.Internal`
- `Data.Binary.Generic`。段 3 で足す

`scripts/import-binary.sh` が、[ADR 0199](0199-complete-haskell-containers.md) の 1 節と同じ手順で作る。
配布物の SHA-256 は `977bc800fb22c85b2c257ef48c9a7236581e859dc76c7e6b7743f6ad55647bef` である。

`scripts/binary.patch` に入れてよい変更は、次のものだけである。

- GHC の内部のモジュールの import を除き、残りを公開のモジュールの import に変えること。
  `Data.Array.Unboxed` は、0205 の段 2 の前は `Data.Array` に変える。
- `Binary` のクラスに、3 節の `MIMOID_REQUIRED` を付けること。
- `decodeFileOrFail` の `hGet` を、`hGetSome` に変えること。
  読めた分だけを返すが、空になるまで繰り返すので、結果は同じである。
- `encodeFile` を、`withBinaryFile` と、塊ごとの `Data.ByteString.hPut` で書き直すこと。
- `Data.ByteString.Builder.Prim` を使う所を、`Data.ByteString.Builder` の同じ結果の関数に変えること。
  整数の列は `foldMap int64BE` のように、文字列は `stringUtf8` を使う。
- 機械の並びの関数（`getWord16host`、`putWordhost` など）を、低いほうのバイトから並べる関数で書き直すこと。
  対象の全てが、この並びである。
- 書き換えの規則、下の表のインスタンスと、`Data.Binary.Get.Internal` の `readNWith` を除くこと。
- `flush` を、`mempty` にすること。
  書き出すバイト列の内容は変わらず、塊の区切りだけが変わる。
- 段 3 の前に、`Generic` を使う既定の方法を除くこと。
- 計測で遅いと分かった関数を、結果を変えずに書き直すこと。

| 除くインスタンス | 理由 |
| --- | --- |
| `TypeRep`、`SomeTypeRep`、`TyCon`、`KindRep`、`TypeLitSort`、`RuntimeRep`、`VecCount`、`VecElem` | GHC の内部の型 |
| `Fingerprint` | `GHC.Fingerprint` が無い |
| `Complex`、`Version` | 型が入るまで除く。0197 は足さないと決めた |

`Data.Binary` が公開する `Data.Word` の名前と、`encodeFile`、`decodeFile`、`decodeFileOrFail` も持つ。

`languages/haskell/lib/NOTICE` に、版、取り込んだファイル、変えた所、ライセンスの全文を書く。

### 3. 中身の無い `Binary` のインスタンス

binary のクラスは、`DefaultSignatures` を使い、`Generic` のある型の `put` と `get` の既定の方法を持つ。
0221 は、`DefaultSignatures` を足さないと決めた。
既定の方法を除くだけでは、`instance Binary T` と書いたプログラムがコンパイルでき、動かしたときに `NoMethodError` で止まる。

そのため、取り込んだクラスに、次の指定を付ける。

```haskell
class Binary t where
  {-# MIMOID_REQUIRED put, get #-}
```

指定したメソッドの定義が無いインスタンスは、コンパイルの誤りにする。
文面は、既定の方法が無いことを示す。
段 3 の後は、次の定義を書けば同じ結果になることも示す。
GHC で、この定義を書いた型と、中身を書かない型は、同じバイト列になった。

```haskell
instance Binary T where { put = gput . from ; get = to <$> gget }
```

この指定は、`BASE_LIBRARY` のモジュールの中だけで読む。
利用者のファイルでは、GHC が知らないプラグマと同じく、読み飛ばす。

### 段

| 段 | 入れるもの | 先に要るもの |
| --- | --- | --- |
| 1 | 1 節 | 無し |
| 2 | 2 節（`Data.Binary.Generic` を除く）と 3 節 | 段 1 と、下の表の全て |
| 3 | `Data.Binary.Generic` と、`GBinaryPut`、`GBinaryGet` の公開 | 段 2、0221 の段 7 |

| 先に要る ADR | 理由 |
| --- | --- |
| [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) | 幅ごとのインスタンス |
| [ADR 0175](0175-make-haskell-integer-exact.md) | `Integer` と `Natural` |
| 0180 | 正格と遅延の `ByteString` のインスタンスと、修飾したクラスの名前 |
| 0181 | 小数とビットの変換、`decodeFloat` |
| [ADR 0188](0188-make-haskell-rational-exact.md) | `Ratio` のインスタンス |
| [ADR 0196](0196-write-haskell-handles-to-their-own-files.md) の段 2 | `encodeFile` と `decodeFileOrFail` が使う `withBinaryFile` |
| 0197 の段 3 | `MonadPlus`、`liftM2` など、`Semigroup` の型 |
| 0198 | 塊に分かれた遅延の `ByteString`、写さない `drop`、`ShortByteString`、書き出しの関数 |
| 0199 | `Map`、`Set`、`IntMap`、`IntSet`、`Seq`、`Tree` のインスタンス |
| [ADR 0200](0200-add-nonempty-and-foldable1.md) | `NonEmpty` のインスタンス |
| [ADR 0202](0202-add-haskell-data-time-and-data-fixed.md) | `Fixed` のインスタンス |
| [ADR 0205](0205-add-haskell-arrays.md) の段 1 | `Array` のインスタンス。`UArray` は、0205 の段 2 の後に足す |

0200、0202、0205 が遅れるときは、その型のインスタンスをパッチで除いて、段 2 を先に入れてよい。
0196 が遅れるときは、`encodeFile`、`decodeFile`、`decodeFileOrFail` を除いて、段 2 を先に入れてよい。
`hGet` は 0196 が足さないので、上の変更で使わないようにする。

`Get` の `forall r.` の欄が 0221 の段 4 の後も通るかは、段 2 と 0221 の段 4 のうち、後に入るほうの PR で確かめる。

### 仕様書

[仕様](../specifications.md)の Haskell の節に、次を書く。

- 足したモジュールと、binary の版
- 中身の無い `Binary` のインスタンスが誤りになることと、代わりの書きかた
- 除いたインスタンスと `readNWith`、`flush` の扱い

### ほかの ADR との関係

- 0198 は、`Data.ByteString.Builder.Prim` と `.Extra` を足さないと決めた。
  この ADR も、それに従う。
- `Data.Binary` で書いたバイト列は、GHC で作ったプログラムと、互いに読める。
  ただし、`Generic` で作った形は、段 3 の後に、上の定義を書いたときに限る。

## 実装しないこと

- `DefaultSignatures`。
- `Data.Binary` を import するだけで、`Generic` のコードを読み込むこと。
- cborg、serialise、cereal など、ほかの形のパッケージ。

## 型とデータ構造

```haskell
-- languages/haskell/lib/Data/Binary/Get/Internal.hs (from binary 0.8.9.3)
newtype Get a = C { runCont :: forall r. ByteString -> Success a r -> Decoder r }

-- languages/haskell/lib/Data/Binary/Put.hs (from binary 0.8.9.3)
data PairS a = PairS a !Builder
newtype PutM a = Put { unPut :: PairS a }
```

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: `do { let d ; e }` は `let d in e` と、`do { e }` は `e` と、型も結果も同じである。
- I2: `e ;` か `p <- e` のある `do` の型検査と結果は、変わらない。
- I3: `Get` の結果、残りの入力、読んだ位置、失敗の文面は、binary 0.8.9.3 と一致する。
- I4: `Put` が作るバイト列は、binary 0.8.9.3 と一致する。
  塊の区切りは、一致しなくてよい。
- I5: `Binary` のインスタンスが作るバイト列は、binary 0.8.9.3 と一致し、読み戻すと元の値になる。
- I6: `put` か `get` の無い `Binary` のインスタンスは、コンパイルの誤りになる。
- I7: `scripts/import-binary.sh` をもう一度動かすと、コミットしたファイルと同じものができる。
- I8: モナドでない `do` も、足したモジュールも使わないプログラムの出力は、変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `f x = do { let { y = x * 2 } ; y + 1 }`、`do` の中の `if` だけ | 動く | I1 |
| `f :: Int` の `f = do { print 1 ; 2 }` | 型の誤り | I2 |
| 塊に分かれた 6 バイトを `getWord32be` で読み、もう一度読む | 値と位置 4、`not enough bytes` | I3 |
| `label "outer" (skip 2 >> label "inner" (fail "boom"))` | `boom`、`inner`、`outer` の 3 行、位置 2 | I3 |
| `isolate 3 getWord8` | GHC と同じ文面の失敗 | I3 |
| 値を読んで失敗した後の `<\|>` | 読む前の位置に戻る | I3 |
| `runPut (putCharUtf8 '\8364' <> putStringUtf8 "ab")` | `226 130 172 97 98` | I4 |
| `encode (1 :: Word16)`、`encode (-1 :: Int32)`、`encode (2 ^ 70 :: Integer)` | GHC と同じ | I5 |
| `encode (1.5 :: Double)`、`encode (Map.fromList [('a', True)])` | GHC と同じ | I5 |
| `decodeOrFail` で、`Bool` に `7` | `Could not map value 7 to Bool`、位置 1 | I3 |
| `data T = A deriving Generic` と `instance Binary T` | 誤り | I6 |

## 受けいれ条件

- A1: 7 本のプログラムの出力が、GHC と一致する。
- A2: 除いたもののほかの公開の名前を、GHC の型を注釈にして参照すると、型検査を通る。
- A3: 残したインスタンスの全ての型について、境界の値と乱数の値を書いたバイト列が、GHC が書いたファイルと一致する。
- A4: A1 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A5: `[(Int, Maybe Int)]` を書いて読み戻す命令数は、個数を 2,000 から 20,000 にしたとき、12 倍を超えない。
- A6: 100,000 個でも、スタックが 8 MB のとき、終わりまで動く。

A5 と A6 は、結果を待たずに issue に記録する仕組みにつなぐ。
A6 は、まだ確かめていない目標である。

## テスト設計

7 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0207/programs.txt` にある。
`languages/haskell/tests/fixtures/binary/` に移し、GHC の出力を隣に置く。
写しを作った `port.py` と `BC_port.py` と、補ったモジュールも、同じ場所にある。

`languages/haskell/tests/adr0207.rs` に、次の試験を置く。

- `adr0207_i1_do_without_monad`
- `adr0207_i2_monadic_do_is_unchanged`
- `adr0207_i3_get_matches_binary`
- `adr0207_i4_put_matches_binary`
- `adr0207_i5_instances_round_trip`
- `adr0207_i6_missing_methods_are_errors`
- `adr0207_i7_import_script_is_reproducible`: 取得が要るので、毎回の CI ではなく、手で動かす。
- `adr0207_i8_no_change_without_binary`

## トレードオフ

### 取り込むか、自分で書くか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| binary のソースを取り込む（この案） | スクリプトをもう一度動かす。約 3,000 行が増える | binary と同じ計算 | BSD-3 の表示 |
| 同じ名前を自分で書く | 失敗の位置と文面、塊の扱い、70 個を超えるインスタンスを自分で試験する | 入力を一つの塊にすれば、速くできる | 無し |
| golem が使う 8 個の名前だけを書く | 小さい | 同じ | 無し |

写しが型検査を通り、失敗の文面まで GHC と一致したので、取り込むほうを選ぶ。

### 一般のコードに役立つか

一般のコードに役立つ。
`Data.Binary` は 157 パッケージのうち 17 が使い、GHC に付属する。
1 節は、binary と関わりなく、Haskell 2010 の決まりである。
ただし、`deriving Generic` と `instance Binary T` だけを書くプログラムは、メソッドの定義を足さないと通らない。

### 中身の無いインスタンスを、`Generic` で埋める案

利用者のプログラムを変えずに済む。
`Binary` のためだけに特別な扱いを足すか、`DefaultSignatures` を足すことになる。
`DefaultSignatures` は、21 パッケージが使う。
足すかは、0221 が外した理由と一緒に、別の ADR で決める。
それまでは、黙って動かしたときに止まるより、コンパイルの誤りにする。

## 参考文献

- [binary 0.8.9.3](https://hackage.haskell.org/package/binary-0.8.9.3)
- [Haskell 2010 Report: 3.14 Do Expressions](https://www.haskell.org/onlinereport/haskell2010/haskellch3.html)
- [GHC User's Guide: Default method signatures](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/default_signatures.html)
