# ADR 0211: Haskell の mtl と `Control.DeepSeq` を、本物のソースから作る

Status: accepted-pending {"depends":["docs/adr/0180-identify-haskell-classes-by-qualified-name.md","docs/adr/0190-check-the-type-of-haskell-exceptions.md","docs/adr/0197-complete-the-general-haskell-modules.md","docs/adr/0201-add-haskell-monad-transformers.md","docs/adr/0207-add-haskell-data-binary.md","docs/adr/0210-add-functional-dependencies-and-default-signatures.md","docs/adr/0221-support-the-rest-of-ghc2021.md","docs/adr/0223-read-the-rest-of-haskell-2010-patterns.md"]}

## 文脈

mtl は、`MonadState` や `MonadReader` のように、変換子の種類によらずに使えるクラスを定める。
deepseq は、値を奥まで求める `NFData` のクラスを定める。
どちらも GHC に付属し、多くのパッケージが使う。

[ADR 0201](0201-add-haskell-monad-transformers.md) は、mtl の名前のモジュールを、クラスを使わない形で足す。
クラスの宣言に、mimoid に無い関数従属が要るためである。
同じ ADR は、関数従属が入った後に、このモジュールを本物の mtl に置き換えるとした。
[ADR 0210](0210-add-functional-dependencies-and-default-signatures.md) が、関数従属と既定の型注釈を足す。

この ADR は、本物のソースを、どれだけ変えれば取り込めるかを調べ、取り込みかたを決める。

## 調査した事項

調べた版は、mtl 2.3.1、deepseq 1.5.0.0、mimoid main `e123a64` のリリースビルド、GHC 9.10.3 である。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使われかた

golem の全体が固定する外部の 157 パッケージの、試験、ベンチマーク、例を除いたソースを数えた。

| 使うもの | パッケージ |
| --- | ---: |
| mtl のモジュール | 14 |
| `MonadState` | 12 |
| `MonadReader` | 9 |
| `MonadError` | 8 |
| `MonadWriter` | 7 |
| `MonadCont`、`MonadRWS` | 5、4 |
| `MonadAccum`、`MonadSelect` | 0 |
| `Control.DeepSeq` | 44 |
| そのうち、`NFData1` か `NFData2` | 6 |
| そのうち、`NFData` の `deriving anyclass` | 2 |

golem-layout と peg-hs の閉包では、次のとおりである。

| 閉包 | mtl のモジュール | mtl のクラス | `Control.DeepSeq` |
| --- | --- | --- | --- |
| golem-layout（golem `506d9c2a2`、148 モジュール） | 0 | 0 | 8。全て primitive と vector の中 |
| peg-hs（`758ba17`、62 モジュール） | 0 | 0 | 0 |

primitive と vector は、[ADR 0206](0206-add-haskell-data-vector.md) が `NFData` を除いて自分のモジュールに置き換える。
このため、golem-layout と peg-hs のためには、この ADR は要らない。
golem のほかの製品では、13 個のモジュールが `Control.Monad.State.Strict` か `Control.Monad.Writer.Strict` を使い、クラスの名前は使わない。

### mtl のソースと、今の構文解析器

mtl は 24 個のモジュールである。
変えずに `mimoid-hs --dump-cst` に渡すと、16 個を読めた。

読めない 8 個の原因は、次のとおりである。

| 原因 | モジュール | 直すもの |
| --- | --- | --- |
| 関数従属 | `State.Class`、`Reader.Class`、`Error.Class` | 0210。従属を消し、`State.Class` の `let ~(…)` を直すと読めた |
| 関数従属と遅延パターン | `Writer.Class` | 0210、[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) |
| 関数従属と、改行をはさむクラスの頭 | `RWS.Class` | 0210。従属を消す道具が当たらず、ほかの原因が無いことは確かめていない |
| 関数従属と `DerivingVia` | `Accum`、`Select` | 0210 と、この ADR の変更 |
| 種の変数の量化と `QuantifiedConstraints` | `Cont.Class` | この ADR の変更 |

### mtl の型検査

0201 は、transformers から `QuantifiedConstraints` を除いて取り込む。
mtl がその形の上で通るかを、GHC で確かめた。
0201 の手順で前処理した transformers の写しを作り、GHC の transformers と mtl を隠して型検査した。
既定の拡張は、GHC2021、`FunctionalDependencies`、`UndecidableInstances` とした。
`Safe` と `Trustworthy` の宣言は、mimoid が無視するので除いた。

| mtl | 結果 |
| --- | --- |
| 変えないもの | 24 個の全てが通る |
| `DerivingVia`、`QuantifiedConstraints`、`PolyKinds` を使わない形に直したもの | 24 個の全てが通る |

直したのは、次の 3 個のファイルだけである。

| ファイル | 直した所 | 消した行 | 足した行 |
| --- | --- | ---: | ---: |
| `Control/Monad/Accum.hs` | 14 個の `deriving via` を、`look = lift look` などを書いたインスタンスにする。補助の型 `LiftingAccum` の導出を `deriving newtype` にする | 78 | 101 |
| `Control/Monad/Select.hs` | 同じ。14 個 | 60 | 45 |
| `Control/Monad/Cont/Class.hs` | `ContT` のインスタンスの `forall k` を消す。`liftCallCC` の、量化した制約を `Monad (t m)` にする | 4 | 2 |

九つの式を持つプログラムを、本物の mtl と、直した mtl で動かした。
`MonadState`、`MonadReader`、`MonadError`、`MonadWriter`、`MonadCont`、`MonadAccum` のメソッドを、変換子を重ねて呼ぶものである。
出力は一致した。

mimoid では、多引数のクラスがまだ無いので、mtl の型検査も実行もしていない。

### deepseq

`Control.DeepSeq` は 1,109 行の一つのファイルである。
そのままでは、次の所を取り込めない。

| 使うもの | mimoid | 直しかた |
| --- | --- | --- |
| `NFData1` と `NFData2` の、量化した上位のクラス | 0221 と 0210 は足さない | 上位のクラスを付けない。0197 の `Eq1` と同じ扱い |
| `Generic1` と、それを使う `liftRnf` の既定の型注釈 | 0221 は足さない | 除く |
| データ族 `RnfArgs` | [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) は誤りにする | `Generic` と `Generic1` の両方に使うためのものなので、`Generic` だけにすれば要らない |
| `TypeRep`、`Fingerprint`、`StableName`、C の型などのインスタンス | 型が無いものがある | 型があるものだけを残す |

初めの三つを直した写しを作った。
`Generic` を使う `rnf` の既定の型注釈は残した。
消した行は 59、足した行は 26 である。
GHC で、空のインスタンス `instance NFData a => NFData (T a)` を持つプログラムを動かすと、本物の deepseq と同じ出力になった。
値の奥の例外と、組の求める順も一致した。

今の main でも、`NFData` の本体は動く。
既定の型注釈を除き、`Int`、`Char`、`Maybe`、リスト、組、関数、`Text`、`Map` のインスタンスを書いた写しをコンパイルした。

| 式 | mimoid |
| --- | --- |
| 4,095 個の節を持つ木の `deepseq` | 動く |
| 100 万個のリストの `length $!!` | `1000000` |
| ``[1, undefined] `seq` 0`` | `0` |
| ``[1, undefined] `deepseq` 9`` | 終了コード 133（`undefined` の異常終了） |

どちらも GHC と同じ所まで求めている。

### 使わないプログラムと、使うプログラムの費用

`Data.Map` を使うプログラムに、`NFData` の三つのクラス、`Prelude` の型のインスタンス 16 個、`Map` のインスタンスを、利用者のモジュールとして足した。
`mtl` の `Control.Monad.State.Strict` は、`State.Class` を通して、変換子のモジュール 15 個を読み込む。
0201 の形では、そのうち `Trans.State.Strict` と、その依存だけで済む。
この差を、0201 の試作と同じ書き換えをした transformers の写しで測った。

測ったのは、main に近いリリースビルドの `--emit mcor` で、負荷の高い手元である。
どのソースも、毎回構文解析している。

| プログラム | 命令数 | mcor |
| --- | ---: | ---: |
| `Data.Map` だけ（2 回） | 222 億、220 億 | 221,869 バイト |
| 同じものに `NFData` を足す（2 回） | 221 億、215 億 | 228,400 バイト |
| `Trans.State.Strict` だけを読み込む | 190 億 | 217,496 バイト |
| 変換子のモジュールを全て読み込む | 346 億（1.8 倍） | 467,435 バイト |

`NFData` の分は、命令数では、測定のばらつきに隠れる。
変換子の分は大きい。
[ADR 0197](0197-complete-the-general-haskell-modules.md) の段 2 が構文解析を無くし、mimoid [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) が使わない関数を落とすと、二つとも縮む見込みである（推測）。
型推論の分は残る。

## 実装すること

### 1. mtl を取り込む

mtl 2.3.1 の 24 個のモジュールを、`languages/haskell/lib/` に置く。
0201 の 5 節の、クラスを使わないモジュールは、これに置き換える。

`scripts/import-mtl.sh` が、0201 の `scripts/import-transformers.sh` と同じ手順で作る。
配布物の SHA-256 は `2178f1cb60fe2a4cb780827a2bfbab01b56eed92f7f502dc728fecd9f56cdca7` である。

`scripts/mtl.patch` に入れてよい変更は、次のものだけである。

- `Accum.hs` と `Select.hs` の `deriving via` を、書いたインスタンスに変えること。
- `Cont/Class.hs` の、種の変数の量化と、量化した制約を変えること。
- `SPECIALIZE` の指定を足すこと。

ほかの 21 個は、注釈を除くだけで、変えない。

`MonadError IOException IO` のインスタンスも、変えずに入れる。
[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の `catch` と `ioError` を使う。

### 2. 0201 のモジュールとの違い

0201 の形で通ったプログラムは、次のものを除いて、同じ結果になる。

- `tell` だけを使い、書き出す型が `Monoid` でないもの。
  mtl では `Monoid` が要るので、型の誤りになる。
  GHC と同じである。
- 0201 が、違いとして誤りになると書いたもの。
  `MonadState s m =>` の注釈や、`ReaderT r (StateT s m)` の中の `get` が、通るようになる。

置き換えで、`State` を使うプログラムを遅くしない。
`get` と `put` は、0201 ではふつうの関数、mtl ではクラスのメソッドになる。
変換子の型が決まっている `get` と `put` の呼び出しは、インスタンスのメソッドを直接に呼ぶので、費用は変わらない見込みである（推測）。

しかし、`modify`、`modify'`、`gets`、`listens`、`censor` は、mtl ではメソッドでなく、`MonadState s m =>` などの制約を持つ関数である。
そのままでは、`State` で使っても、`>>=`、`get`、`put` を辞書から呼ぶ。
このため、初めから `mtl.patch` で、`modify`、`modify'`、`gets` に、`Strict` と `Lazy` の `StateT s Identity` の `SPECIALIZE` を足す。
`listens` と `censor` には足さない。
`WriterT w Identity` の辞書は、呼び出し元の `Monoid w` を含み、下の条件に合わないためである。

0201 の 6 節の手順 1 は、文脈を持たないインスタンスの辞書に決まる制約だけを消す。
`MonadState s (StateT s Identity)` のインスタンスは `Monad m` の文脈を持つので、この決まりでは版ができない。
そこで、手順 1 の条件を、次のものに広げる。

- 制約を解いた辞書の木が、全てインスタンスだけから成り、呼び出し元から受け取る辞書を含まない。

文脈の無いインスタンスは、その木が一段のときに当たるので、0201 の版は変わらない。
型変数 `s` が残っても、辞書の木に現れなければよい。

`SPECIALIZE` を足しても A3 を満たさなければ、段 2 の置き換えを入れない。
0201 の段 3 が、A4 と A5 を満たさずに `Control.Monad.State.Strict` を置き換えなかったときも、段 2 を始めない。

mtl の名前のモジュールを使うプログラムは、使わない変換子のモジュールも読み込む。
出力には、0178 の後は、使わない関数が残らない。
コンパイルの費用は、A6 で上限を決める。

### 3. `Control.DeepSeq` を取り込む

deepseq 1.5.0.0 の `Control.DeepSeq` から、二つのモジュールを作る。

| モジュール | 中身 |
| --- | --- |
| `Control.DeepSeq.Internal` | `NFData`、`NFData1`、`NFData2` のクラス、`rwhnf` などの関数、`Prelude` の型のインスタンス |
| `Control.DeepSeq` | 残りのインスタンスと、deepseq と同じ公開の名前 |

`Control.DeepSeq.Internal` は、deepseq には無い内部のモジュールである。
分けるのは、`Data.Map` などが `NFData` のインスタンスを持てるようにするためである。
containers は `Control.DeepSeq` を import するが、そのまま写すと、`Data.Map` を使う全てのプログラムが、`Data.Array` や `Data.Semigroup` まで読み込む。
`Data.Map` は、小さい `Internal` だけを import する。

配布物の SHA-256 は `a0f19a8e48b28d1c9fa151825e6864bafb01ddd03786aeef29c7be69a9fb868b` である。
`scripts/import-deepseq.sh` と `scripts/deepseq.patch` で作る。
変えてよいのは、次のものだけである。

- 調査の表の四つ。
- モジュールを分けること。
- `NFData` のクラスに、[ADR 0207](0207-add-haskell-data-binary.md) の 3 節の `{-# MIMOID_REQUIRED rnf #-}` を付けること。
  段 1 の、空のインスタンスの誤りは、これで出す。
- 4 節の CPP の分岐。

`Internal` が import するのは、`Prelude` だけである。
`NFData` の名前を使わないプログラムが払うのは、`Data.Map` などを読み込むときの、この小さいモジュールの型推論だけになる。

### 4. `Generic` を使う `rnf`

`rnf` の既定の本体は、deepseq と同じく `Generic` を使う。

```haskell
class NFData a where
  rnf :: a -> ()
  default rnf :: (Generic a, GNFData (Rep a)) => a -> ()
  rnf = grnf . from
```

この注釈と `GNFData` は、プログラムが `GHC.Generics` を読み込むときだけ読む。
仕組みは、0210 の 10 節が binary のために決めたものを使い、CPP の名前も同じ `MIMOID_GHC_GENERICS` とする。
`Data.Binary.Class` と `Control.DeepSeq.Internal` のほかの import を全てたどり終えてから、一度だけ決める。
0197 の 10 節の前もって作る構文木は、名前を定義しない形だけを持つ。
名前を定義するときは、`Control.DeepSeq.Internal` を構文解析する。
この費用は、`GHC.Generics` を読み込むプログラムだけが払う。
`GHC.Generics` を読み込むと、命令数が 10% 増える見積もりがあるためである（0210 のトレードオフ）。

`GHC.Generics` を読み込まないプログラムでは、空の `instance NFData T` は誤りにする。
文面は、0210 の 10 節の `put` のものと同じ形とする。

`deriving anyclass (NFData)` は、`DeriveAnyClass` が無いので、これまでどおり誤りになる。
空のインスタンスを書けば、同じ結果になる。

### 5. ほかのライブラリの `NFData`

次の型に、それぞれのモジュールで `NFData` のインスタンスを足す。
中身は、元のパッケージのソースから写す。

| 型 | 元のパッケージ | 型を足す ADR |
| --- | --- | --- |
| `Map`、`Set`、`IntMap`、`IntSet`、`Seq`、`Tree`、`Graph` の `SCC` | containers | [ADR 0199](0199-complete-haskell-containers.md) |
| `Text`、`ByteString` と、それぞれの遅延の型 | text、bytestring | [ADR 0198](0198-complete-haskell-text-and-bytestring.md) |
| time の型 | time | [ADR 0202](0202-add-haskell-data-time-and-data-fixed.md) |
| `Vector` の四つの型 | vector | 0206 |

`NFData1` と `NFData2` も、元のパッケージが持つものは足す。

`Array`、`NonEmpty`、`Fixed`、`Version`、`Complex`、`MVar`、`ThreadId` のように、deepseq が自分で持つものは、`Control.DeepSeq` に置く。
型がまだ無いものは、その型を足す ADR と、この ADR のうち、後に実装するほうが足す。

### 段

| 段 | 内容 | 前に要るもの |
| ---: | --- | --- |
| 1 | 3 節と 5 節。4 節と、`Generic` を使う既定の本体を除く。空のインスタンスは誤りにする | 0197 の段 3、0207 の 3 節の `MIMOID_REQUIRED`（0207 より先なら、その読みかたをこの段で足す） |
| 2 | 1 節と 2 節 | 0201 の段 3、0210 の段 1、0190、0221 の段 5 |
| 3 | 4 節 | 段 1、0210 の段 3、0221 の段 7 |

段 1 は、関数従属も既定の型注釈も使わない。
0210 が決まるのを待たずに実装できる。
`Control.DeepSeq` を使う 44 個のうち、空のインスタンスに頼るものは、段 3 まで通らない。

### 仕様書

[仕様](../specifications.md)の標準のライブラリの一覧に、mtl のクラスのモジュールと `Control.DeepSeq` を足す。
0201 が書く「クラスが無いことによる違い」は消す。
代わりに、`liftCallCC` の制約と、`NFData1` の上位のクラスが無いことを書く。
`NOTICE` に、二つのパッケージの版、ファイル、変えた所、ライセンスの全文を足す。

### ほかの ADR との関係

採択するときに、次の変更を、それぞれのステータスに記録する。

| ADR | 変える所 |
| --- | --- |
| 0201 | 5 節のモジュールと「mtl との違い」、I5 と、その境界の入力の、クラスが無い誤り、`get` のあいまいの誤り。6 節の手順 1 の、文脈を持たないインスタンスという条件 |
| 0206 | 1 節の、`NFData` と `NFData1` のインスタンスを除く文 |

0201 の「実装しないこと」が、mtl への置き換えを別の ADR に任せている。
0199、0200、0202 は、`NFData` のインスタンスを、`Control.DeepSeq` を足す ADR に任せている。
0198 は触れていないので、この ADR が補う。

## 実装しないこと

- `DerivingVia`、`QuantifiedConstraints`、`Generic1`、`DeriveAnyClass`、データ族。
- 型の表現（`TypeRep` のほかの `Type.Reflection` の型）、`Fingerprint`、`StableName`、`Unique`、`CallStack` の `NFData`。
  型が無いか、使うものが見つかっていない。
- mtl の古い版の名前。
  2.3 で消えた、`Control.Monad.State` からの `when` や `forM_` の再公開を含む。
- `Control.Parallel` などの、deepseq を使うほかのパッケージ。

## 型とデータ構造

公開する型は、mtl 2.3.1 と deepseq 1.5.0.0 と同じである。
違うのは、次の三つである。

```haskell
-- Control.Monad.Cont.Class
liftCallCC :: (MonadTrans t, Monad m, Monad (t m)) => CallCC m (t m a) b -> CallCC (t m) a b

-- Control.DeepSeq
class NFData1 f where { liftRnf :: (a -> ()) -> f a -> () }
class NFData2 p where { liftRnf2 :: (a -> ()) -> (b -> ()) -> p a b -> () }
```

mtl の `liftCallCC` は、`Monad (t m)` の代わりに、全ての `m'` についての `Monad (t m')` を求める。
具体的な変換子で呼ぶ限り、どちらの形でも通る。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: mtl の公開の名前とインスタンスは、mtl 2.3.1 と同じである。
- I2: 型検査が通るプログラムの結果は、mtl 2.3.1 と deepseq 1.5.0.0 を使った GHC と一致する。
- I3: `rnf` は、GHC と同じ順に、同じ所まで値を求める。
- I4: `Control.DeepSeq` に届かないプログラムが読み込むモジュールは、`Control.DeepSeq.Internal` のほかに増えない。
  5 節の型のモジュールも読み込まないプログラムは、`Internal` も読み込まない。
- I5: 取り込んだソースと元のソースの違いは、`mtl.patch` と `deepseq.patch` に書いたものだけである。
- I6: `SPECIALIZE` の指定を足しても外しても、結果は変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `ReaderT Int (StateT Int (Either String))` の中の `ask`、`get`、`throwError` | GHC と同じ | I2 |
| `StateT` の外に `ExceptT` がある形と、中にある形の `throwError` | 状態が残るか、残らないかが GHC と同じ | I2 |
| `Control.Monad.State.Strict` と `Control.Monad.RWS.Strict` を import した `get` | あいまいにならない | I1 |
| `ioError e` を `catchError` で受ける | 捕まえる | I2 |
| `callCC` を `StateT` の中で使う | GHC と同じ | I2 |
| `rnf (error "1", error "2")` | `1` の例外 | I3 |
| ``[1, undefined] `seq` ()``、同じ値の `rnf` | `()`、例外 | I3 |
| 100 万個のリストの `rnf` | 終わる | I3 |
| `Generic` を導いた再帰する型の、空の `instance NFData T` | 奥まで求める | I2、I3 |
| `GHC.Generics` を import しない、空の `instance NFData T` | 4 節の誤り。GHC も `Generic T` が無い誤り | I2 |
| `Data.Map` だけを使うプログラム | `Internal` を読み込み、`Control.DeepSeq` は読み込まない | I4 |
| `main = print 1` | `Internal` も読み込まない | I4 |
| `State Int` と、型変数のままの `MonadState Int m => m ()` で呼ぶ `modify'` | 同じ結果 | I6 |

## 受けいれ条件

- A1: 段 2 の後、調査で使った九つの式の出力が、GHC と一致する。
- A2: 段 2 の後、0201 の mtl の名前の試験のうち、GHC が受け付けるプログラムのものが、`Monoid` の違いの一つを除いて通る。
  0201 が、クラスが無いための誤りを期待する試験は、GHC と同じ結果を期待するものに直し、この ADR の番号の名前に変える。
- A3: 段 2 の後、0201 の `modify'` を 10 万回つなぐプログラムの命令数が、置き換える前の 105% 以下である。
- A4: 段 1 の後、`main = print (Data.Map.size …)` のコンパイルの命令数が、段 1 の前の 103% 以下である。
- A5: 段 3 の後、空のインスタンスを持つプログラムの出力が、GHC と一致する。

- A6: 段 2 の後、`State` だけを使う小さなプログラムのコンパイルの命令数が、段 2 の前の 1.5 倍以下である。
  超えたら、クラスのインスタンスを変換子ごとのモジュールに分け、その変換子が読み込まれたときだけ読む形を、別の ADR で決める。
- A7: `main = print 1` と、`Data.Map` だけを使うプログラムの mcor は、各段の前後で変わらない。

A3、A4、A6、A7 は、結果を待たずに issue に記録する仕組みにつなぐ。
105%、103%、1.5 倍は、測った値ではなく、受け入れる上限として決めた。

## テスト設計

| 試験 | 中身 | 確かめるもの |
| --- | --- | --- |
| `adr0211_i2_mtl_programs_match_ghc` | 変換子の重ねかたを変えた小さなプログラム | I2、A1、A2 |
| `adr0211_i6_specialized_versions_agree` | `modify'` などを、指定の型と型変数のままで呼ぶ | I6 |
| `adr0211_i1_mtl_exports` | 24 個のモジュールの公開の名前を、GHC から写した一覧と比べる | I1 |
| `adr0211_i3_deepseq_order` | 例外を入れた値の、求める順と範囲 | I3 |
| `adr0211_i2_deepseq_generic` | 空のインスタンスと、その誤り | I2、A5 |
| `adr0211_i4_loaded_modules` | `Data.Map` だけのプログラムと、`main = print 1` が読み込むモジュールの一覧 | I4、A7 |
| `scripts/import-mtl.sh --check`、`scripts/import-deepseq.sh --check` | 作り直した結果と、コミットしたファイルが同じか | I5 |

GHC の出力は、試験のデータとしてコミットする。

## トレードオフ

### ソースを変えずに取り込む案

mtl の 3 個のファイルのために `DerivingVia` と `QuantifiedConstraints` を、deepseq のために `Generic1` とデータ族を足す形である。
GHC の写しは一行も変えなくて済む。
しかし、拡張を足す仕事のほうが、直す行よりずっと大きい。
`MonadAccum` と `MonadSelect` を使うパッケージは、調べた範囲に無い。
これらの拡張が別の理由で入れば、パッチを外せる。

### `Accum` と `Select` を、0201 の形のまま残す案

`Accum.hs` と `Select.hs` のパッチは要らない。
しかし、`look` や `select` だけがクラスのメソッドにならず、mtl と違うものが残る。
直しかたは機械的なので、置き換える。

### mtl を 0201 の形のままにする案

golem と peg-hs は、それで足りる。
しかし、mtl を使う 14 個のうち 12 個がクラスの名前を使うので、一般のパッケージは通らない。

### `NFData` のインスタンスを、全て `Control.DeepSeq` に置く案

`Internal` に分けなくて済む。
しかし、`Control.DeepSeq` が containers、text、bytestring、time、vector を全て読み込むことになり、`Int` の `rnf` だけを使うプログラムも重くなる。

### `Data.Map` などのインスタンスを、`Control.DeepSeq` が読み込まれたときだけ読む案

`NFData` の名前は `Control.DeepSeq` からしか得られないので、読まなくても、通るプログラムは変わらない。
使わないプログラムの費用は、ちょうど 0 になる。
しかし、型のモジュールごとに、インスタンスだけのモジュールと、読み込む組の表が要る。
`Internal` の費用は測定のばらつきに隠れる大きさなので、採らない。
A4 を超えたら、この形に変える。

### 一般のコードに役立つか

一般のコードに役立つ。
mtl のクラスは、変換子を重ねるアプリケーションの基本の書きかたである。
`Control.DeepSeq` は、157 パッケージのうち 44 個が使う。
golem-layout と peg-hs の閉包では、どちらも要らない。
優先順位は、`Control.DeepSeq` の段 1 が、mtl より高い。

## 参考文献

- [mtl 2.3.1](https://hackage.haskell.org/package/mtl-2.3.1)
- [deepseq 1.5.0.0](https://hackage.haskell.org/package/deepseq-1.5.0.0)
- [transformers 0.6.1.1](https://hackage.haskell.org/package/transformers-0.6.1.1)
