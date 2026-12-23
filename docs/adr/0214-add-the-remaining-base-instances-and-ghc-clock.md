# ADR 0214: Haskell の base のインスタンスの残りと、`GHC.Clock` を足す

Status: accepted-pending {"depends":["docs/adr/0173-make-haskell-fixed-width-integers-distinct-types.md","docs/adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md","docs/adr/0188-make-haskell-rational-exact.md","docs/adr/0190-check-the-type-of-haskell-exceptions.md","docs/adr/0196-write-haskell-handles-to-their-own-files.md","docs/adr/0197-complete-the-general-haskell-modules.md","docs/adr/0200-add-nonempty-and-foldable1.md","docs/adr/0208-read-the-clock-and-the-time-zone-in-haskell.md"]}

## 文脈

[ADR 0197](0197-complete-the-general-haskell-modules.md) は、base の一般のモジュールの名前とインスタンスを足す。
インスタンスは、足すものを文章の一覧で決めた。
その一覧に、`Semigroup (Maybe a)` が無い。
golem-layout では、この一つのために 20 個のモジュールがコンパイルできない。

一つを足すだけでは、次の漏れがまた後で見つかる。
この ADR は、GHC の base のインスタンスを機械で書き出し、mimoid と、ほかの ADR が足すものを引いた残りを、一度で決める。
同じ漏れを、試験で見つけられるようにもする。

`GHC.Clock` も足す。
[ADR 0202](0202-add-haskell-data-time-and-data-fixed.md) と [ADR 0208](0208-read-the-clock-and-the-time-zone-in-haskell.md) が外した小さなモジュールで、peg-hs のコマンドが使う。

## 調査した事項

調べた版は、mimoid main `e123a64` のリリースビルドと、GHC 9.10.3（base 4.20.2.0）である。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使う所

| 名前 | 使う所 | 止まるモジュールの数 |
| --- | --- | ---: |
| `Semigroup (Maybe Text)` | golem `506d9c2a2` の `modules/golem-project/src/Golem/Project/Style/Types.hs:3432` の `fromMaybe "" (c <> f)` | 20 |
| `GHC.Clock` の `getMonotonicTimeNSec` | peg-hs `758ba17` の `packages/peg-cli/app/WorkDir.hs:23,70` | 5 |

数は、golem-layout と peg-hs から届く 179 個のモジュールのうち、直接か依存先を通して止まるものである。

main では、次の誤りになる。

```text
haskell: no instance for 'Semigroup (Maybe [Int])' (in 'main')
```

### インスタンスの比較

GHC の対話環境に base の公開のモジュールを読み込み、61 個のクラスの `:info!` の出力から、インスタンスを取った。
公開のモジュールは 240 個で、このうちイベントの管理など、機械に近い 4 個は読み込んでいない。
1,461 個あった。
この取りかたには漏れがあり、下の「漏れの調べ直し」で補った。

mimoid の側は、`languages/haskell/lib` の `instance` と `deriving` の宣言を文字列で取った。
クラスの名前と、型の構築子の名前の組で比べた。

| 行き先 | 数 |
| --- | ---: |
| main に同じ組がある | 237 |
| 0197 の 5 節 | 362 |
| [ADR 0221](0221-support-the-rest-of-ghc2021.md) の `GHC.Generics` の型。`Generic1` に使う型など、0221 が公開しないものも含む | 189 |
| [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の整数の型 | 115 |
| [ADR 0175](0175-make-haskell-integer-exact.md)、[0181](0181-match-ghc-floating-point-functions.md)、[0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)、[0188](0188-make-haskell-rational-exact.md)、[0190](0190-check-the-type-of-haskell-exceptions.md)、[0200](0200-add-nonempty-and-foldable1.md)、[0201](0201-add-haskell-monad-transformers.md)、[0202](0202-add-haskell-data-time-and-data-fixed.md)、[0203](0203-add-haskell-text-printf.md)、[0205](0205-add-haskell-arrays.md) | 186 |
| [ADR 0215](0215-add-data-version-and-paths-modules.md) の `Version` | 4 |
| 実行時の設定、スレッド、`Foreign` の番地、型の表現など、mimoid が持たない型 | 145 |
| 残り | 223 |

0197 の 5 節は、`Data.Monoid`、`Data.Semigroup`、`Data.Functor.*`、`Data.Ord` の型に「GHC と同じクラス」を持たせると決めている。
このため、`Down` や `Identity` などの分は、`Eq1` や `Storable` も含めて 0197 に数えた。
行き先は、ADR の文章を読んで、型とクラスごとに割り当てた。

残りの 223 個から、「実装しないこと」に書く 51 個を除くと、172 個である。
35 個の型にわたる。
調べ直しで見つけた 27 個を足すと、199 個、43 個の型になる。

0197 は `MonadFix`、`MonadZip`、`Data.Functor.Classes`、`Data.Bifoldable` のクラスを足すが、`Maybe` やリストにそのインスタンスを足すことは書いていない。
クラスだけがあって、使える型が無いことになる。

この比べかたは、名前だけを見る。
`Data.Monoid` の `First` と `Data.Semigroup` の `First` を区別しない。
main では `Int8` などが別名なので、組が有っても、動きが GHC と同じとは限らない。
漏れの有無は、下の 3 節の試験で確かめる。

### 漏れの調べ直し

クラスの `:info!` は、その時までに GHC が読み込んだインターフェースのインスタンスだけを出す。
公開のモジュールを全て import しても、型を定義する内部のモジュールは、要るまで読み込まれない。
このため、クラスを一度ずつ調べるだけでは、一部が出ない。

改めて選んだ 61 個のクラスで、調べかたごとの数を比べた。

| 調べかた | 数 |
| --- | ---: |
| クラスを一度ずつ調べる | 1,450 |
| 同じことを繰り返し、増えなくなるまで調べる | 1,511 |
| 先に公開の型 597 個を `:info!` で調べ、その後でクラスを調べる | 2,217 |

三つ目で増えたものの大半は、`CInt` など C の型で、約 600 個ある。
`Eq (IORef a)`、`Ix IOMode`、`Ord ErrorCall` も、三つ目だけに出た。

増えた分と、上の表で行き先を決めたものを、ADR の文章ともう一度比べた。
mimoid に型があるか、採択済みの ADR が型を足すのに、インスタンスを足すとどの ADR にも書いていないものは、次の 31 個である。

| 型 | クラス | 扱い |
| --- | --- | --- |
| `Either`、2 個から 5 個の組 | `Bifoldable1`。0200 は、クラスを足すが、インスタンスを置く型を書いていない | 足す |
| `ZipList`、`ByteArray` | `IsList`。0183 の 13 節の一覧に無い | 足す |
| `IOMode` | `Eq`、`Ord`、`Show`、`Read`、`Enum`、`Ix`。0196 は型だけを書いている | 足す |
| `BufferMode` | `Eq`、`Ord`、`Show`、`Read`。同じ | 足す |
| `TextEncoding` | `Show`。同じ | 足す |
| `ArithException`、`AsyncException` | `Eq`、`Ord`。0190 は型だけを書いている | 足す |
| `ExitCode` | `Eq`、`Ord`、`Read`。同じ | 足す |
| `ErrorCall` | `Ord` | 足す |
| `Handler` | `Functor` | 足す |
| `IORef`、`STRef` | `Eq` | 足さない |
| `CallStack` | `Show`、`IsList` | 足さない |

### 試作

今の main にあるクラスと型の分から 21 個を、利用者のモジュールに書いて動かした。
同じプログラムからインスタンスを除いたものを、GHC で動かして比べた。

| 試したインスタンス | 結果 |
| --- | --- |
| `Semigroup` と `Monoid` の `Maybe`、`()`、`IO`、`Semigroup` の `Either` | 11 行の出力が一致 |
| `Proxy` の `Semigroup`、`Monoid`、`Foldable`、`Traversable`、`Alternative` | 一致 |
| `ZipList` の `Foldable`、`Traversable`、`Alternative` | 一致 |
| `Semigroup` の `Void` と `ST s a`、3 個の組の `Bifunctor` | 一致。`Void` は、コンパイルだけを確かめた |
| `Ix` の `Ordering` と 4 個の組、`Storable Bool` | 一致。`Storable Bool` は、コンパイルだけを確かめた |

`Alternative IO` は、`userError` が main に無いので、コンパイルできない。
0190 が `userError` を足す。

GHC の動きのうち、書き誤りやすいものを確かめた。

| 式 | GHC の結果 |
| --- | --- |
| `Left undefined <> Right 'x'` | `Right 'x'`。左の中身を求めない |
| `ioError (userError "a") <\|> empty` を `IO` で動かす | `user error (mzero)` の例外 |
| `evaluate (div 1 0) <\|> pure 5` を `IO` で動かす | `divide by zero` の例外。`IOException` のほかは捕まえない |
| `sizeOf` の `Bool`、`Char`、`()`、`Ratio Int` | 4、4、0、16 |

### 単調に進む時計

`GHC.Clock` は、`getMonotonicTimeNSec :: IO Word64` と `getMonotonicTime :: IO Double` だけを公開する。
後のものは、前の値を 10 の 9 乗で割る。

GHC の実行時のライブラリ（`ghc-9.10.3-release` の `rts/posix/GetTime.c`、`rts/posix/Clock.h`、`rts/win32/GetTime.c`）は、次の時計を読む。

| OS | 時計 |
| --- | --- |
| Linux、macOS | `clock_gettime` の `CLOCK_MONOTONIC` |
| Windows | `QueryPerformanceCounter` |

macOS で、`getMonotonicTimeNSec` を二度呼ぶ間に、ほかの時計を読んだ。

| 時計 | 値（ナノ秒） |
| --- | ---: |
| `getMonotonicTimeNSec`（前） | 74,094,788,698,000 |
| `CLOCK_UPTIME_RAW` | 53,414,069,253,333 |
| `CLOCK_MONOTONIC` | 74,094,820,891,000 |
| `CLOCK_MONOTONIC_RAW` | 74,104,006,493,375 |
| `getMonotonicTimeNSec`（後） | 74,094,823,723,000 |

前と後の間に入るのは、`CLOCK_MONOTONIC` だけである。
ソースのとおり、macOS の GHC は `CLOCK_MONOTONIC` を読んでいる。
macOS のヘッダーでは、この時計の番号は 6 である（`_time.h:159`）。

golem の全体が固定する外部の 157 パッケージに、`GHC.Clock` を使うものは無い。
`System.CPUTime` は、splitmix と random が import する。
random は、ベンチマークだけで使う。
splitmix は、GHC では C の関数で初めの値を作り、`getCPUTime` を呼ばない（`splitmix.cabal` の `SPLITMIX_INIT_C`）。

## 実装すること

### 1. インスタンス

次のインスタンスを足す。
定義は base 4.20.2.0 のソースから写し、`NOTICE` は 0197 の 9 節に従って書く。

| 型 | クラス |
| --- | --- |
| `Maybe` | `Semigroup`、`Monoid`、`MonadPlus`、`MonadFix`、`MonadZip`、`Eq1`、`Ord1`、`Show1`、`Read1` |
| リスト | `MonadPlus`、`MonadFix`、`MonadZip`、`Eq1`、`Ord1`、`Show1`、`Read1` |
| `Either` | `Semigroup`、`MonadFix`、`Bifoldable`、`Bifoldable1`、`Bitraversable`、`Eq1`、`Ord1`、`Show1`、`Read1`、`Eq2`、`Ord2`、`Show2`、`Read2` |
| `()` | `Semigroup`、`Monoid`、`Storable` |
| `IO` | `Semigroup`、`Monoid`、`Alternative`、`MonadPlus`、`MonadFix` |
| `ST s` | `Semigroup`、`Monoid`、`MonadFix`、`Show` |
| 2 個の組 | `Bifoldable`、`Bitraversable`、`Eq1`、`Ord1`、`Show1`、`Read1`、`Eq2`、`Ord2`、`Show2`、`Read2` |
| 3 個と 4 個の組 | 2 個の組と同じものと、`Bifunctor` |
| 5 個から 7 個の組 | `Bifunctor`、`Bifoldable`、`Bitraversable` |
| 2 個から 5 個の組 | `Bifoldable1` |
| 4 個から 15 個の組 | `Ix` |
| `->` | `Category`、`ArrowChoice`、`ArrowApply`、`ArrowLoop` |
| `Kleisli m` | `Category`、`Arrow`、`ArrowZero`、`ArrowPlus`、`ArrowChoice`、`ArrowApply`、`ArrowLoop`、`Functor`、`Applicative`、`Monad`、`Alternative`、`MonadPlus` |
| `ArrowMonad a` | `Functor`、`Applicative`、`Monad`、`Alternative`、`MonadPlus` |
| `WrappedMonad m` | `Functor`、`Applicative`、`Monad`、`Alternative` |
| `WrappedArrow a b` | `Functor`、`Applicative`、`Alternative` |
| `ZipList` | `Foldable`、`Traversable`、`Alternative`、`Read`、`IsList` |
| `Proxy` | `Semigroup`、`Monoid`、`Foldable`、`Traversable`、`Alternative`、`MonadPlus`、`MonadZip`、`Ix`、`Read`、`Eq1`、`Ord1`、`Show1`、`Read1` |
| `Solo` | `Eq`、`Ord`、`Show`、`Read`、`Bounded`、`Enum`、`Ix`、`Semigroup`、`Monoid`、`Functor`、`Foldable`、`Traversable`、`Applicative`、`Monad`、`MonadFix`、`MonadZip`、`Eq1`、`Ord1`、`Show1`、`Read1` |
| `Void` | `Semigroup`、`Ix`、`Read` |
| `Ordering` | `Ix` |
| `GeneralCategory` | `Ix`、`Read` |
| `Bool` | `Bits`、`FiniteBits`、`Storable` |
| `Char`、`Ratio a` | `Storable` |
| `Data.Array.Byte` の `ByteArray` | `Ord`、`Semigroup`、`Monoid`、`IsList` |
| `IOMode` | `Eq`、`Ord`、`Show`、`Read`、`Enum`、`Ix` |
| `BufferMode` | `Eq`、`Ord`、`Show`、`Read` |
| `TextEncoding` | `Show` |
| `ArithException`、`AsyncException` | `Eq`、`Ord` |
| `ExitCode` | `Eq`、`Ord`、`Read` |
| `ErrorCall` | `Ord` |
| `Handler` | `Functor` |

型そのものが無いとき（`Kleisli`、`Solo` など）は、0197 が型を足した後に足す。
クラスが無いときも同じである。
ほかの ADR の実装が、表のインスタンスを先に足していれば、この ADR では足さず、一覧の行だけを `have` にする。

前提の制約は、GHC と同じにする。
たとえば `Semigroup a => Monoid (Maybe a)` は `Monoid a` を求めず、`Semigroup (Either a b)` は前提を持たない。

インスタンスは、0197 の 5 節の決まりのとおり、GHC と同じモジュールを import したときに見えるようにする。

利用者のソースが、足したインスタンスと同じものを自分で定義していると、二つが重なる。
GHC でも重複の誤りになるので、除ける仕組みは作らない。

### 2. `GHC.Clock`

ホスト効果 `rt_monotonic_now` を足す。
引数は無く、決まった時点からのナノ秒を `i64` で返す。
読めないときは、`i64` の最小の値を返す。
宣言の形、`purity`、使わないプログラムに出さないことは、0208 の `rt_clock_now` と同じにする。

| 作りかた | 対象 | 読みかた |
| --- | --- | --- |
| `mimoid-hs` の `shim.c` | macOS、Linux | `clock_gettime(CLOCK_MONOTONIC)` |
| 同じ | Windows | `QueryPerformanceCounter` と `QueryPerformanceFrequency` |
| `EmitKind::Exe` | Linux AArch64、x86_64 | 0208 と同じシステムコール。時計の番号は 1 |
| 同じ | macOS AArch64 | 0208 と同じ `_clock_gettime`。時計の番号は 6 |
| 同じ | Windows x86_64 | 非対応。読めないときの値を返す |
| wasm32、[ADR 0196](0196-write-haskell-handles-to-their-own-files.md) の `Wasi` | wasm32-wasip1 の実行形式 | `clock_time_get`（時計の番号 1） |
| wasm32、0196 の `Import` | ほかの wasm32 | `golem_host.rt_monotonic_now` を読み込む |

Windows では、数を周波数で割った商と余りを別々にナノ秒へ直し、足す。
先に 10 の 9 乗を掛けると、64 ビットを超えるためである。

`getMonotonicTimeNSec` は、読めないときに、0208 の 2 節と同じ `unsupported operation` の `IOException` を投げる。
0 を返して続けることはしない。
`getMonotonicTime` は、GHC と同じ式で `getMonotonicTimeNSec` から作る。

wasm の試験の道具（`languages/common/src/harness.rs`）は、`process.hrtime.bigint()` を返す。

emet の `golem_host` の一覧には、`rt_clock_now` と同じく、emet が mimoid の版を上げる PR で `rt_monotonic_now` を足す。

### 3. インスタンスの一覧の試験

GHC の base のインスタンスの一覧を、`languages/haskell/tests/data/base-instances.tsv` に置く。
一行に、クラス、インスタンスの宣言、行き先を書く。
同じ名前の型が二つ以上あるとき（`Data.Monoid` と `Data.Semigroup` の `First` など）は、型に公開のモジュールの名前を付けて分ける。

| 行き先 | 意味 |
| --- | --- |
| `have` | mimoid にある |
| `pending <ADR の番号>` | その ADR が足す |
| `excluded <理由>` | 足さない |

`scripts/list-base-instances.py` が、GHC 9.10.3 の `:info!` から一覧を作る。
先に公開の型を全て調べ、その後でクラスを調べる。
クラスは、数が増えなくなるまで繰り返す。
クラスの一覧も、公開のモジュールの名前から作り、手で選ばない。
「実装しないこと」に書いたクラスは除く。
既にある行の行き先は残し、新しい行の行き先は空にする。
CI では GHC を動かさず、コミットした一覧だけを読む。

試験は、`have` の全ての行について、そのインスタンスを求める関数を一つのプログラムに書き、`mimoid-hs` でコンパイルする。
行き先が空の行があれば、失敗とする。

`pending` の ADR を実装する PR は、その ADR の行を `have` に変える。
この ADR の最後の段の PR は、この ADR を指す `pending` が残っていないことを確かめる。

### 段

| 段 | 内容 | 前に要るもの |
| ---: | --- | --- |
| 1 | 3 節の一覧と試験。1 節のうち、main にあるクラスと型だけで書けるもの。`Semigroup` と `Monoid` の `Maybe`、`Semigroup` の `Either` を含む | 無い |
| 2 | 1 節のうち、`Bits`、`FiniteBits`、`Storable` のもの | 0173。`Storable (Ratio a)` は 0188 も |
| 3 | 1 節の `Alternative IO`、0190 の型のもの（`ExitCode` の `Read` を除く）と、2 節。wasm の `Wasi` の行を除く | 0190、0173、0208 の段 1 |
| 4 | 1 節の残り。段 5 のものを除く | 0197 の段 3。`Bifoldable1` は 0200、`IsList` は 0183 の 13 節も |
| 5 | `Read`、`Read1`、`Read2`、0196 の型のものと、2 節の `Wasi` の行 | 0197 の段 4、0196 の段 2 |

段 1 は、ほかの ADR を待たない。
20 個のモジュールを止めている穴は、この段で無くなる。
`MonadPlus IO` は、`MonadPlus` を足す段 4 で足す。

### 仕様書

[仕様](../specifications.md)の標準のライブラリの節に、`GHC.Clock` と、インスタンスの一覧の場所を書く。
ホスト効果の一覧に `rt_monotonic_now` を足す。

### ほかの ADR との関係

- 0197 の 5 節の一覧に、1 節のインスタンスを補う。
  0197 の一覧は変えない。
- 0183 の 13 節、0190、0196、0200 が足すクラスと型に、1 節のインスタンスを補う。
- 0202 と 0208 の「実装しないこと」のうち、`GHC.Clock` を、この ADR が足す。
  `System.CPUTime` は外したままとする。

## 実装しないこと

比べた中で、次の 55 個のインスタンスは足さない。

- `Data.Complex` の `Complex` の 17 個。
  モジュールが無く、0181 の `RealFloat` のメソッドが先に要る。
  157 パッケージのうち 15 個が使うので、モジュールごと別の ADR で足す。
- `:~:`、`:~~:`、`Coercion` の分。
  型の等しさの証拠を扱うモジュール（`Data.Type.Equality`、`Data.Type.Coercion`）を足す ADR に任せる。
- `GHC.Generics` の型の `Foldable`、`MonadZip` などのうち、比較の道具が型の名前を読み取れず、残りに数えたもの。
  0221 が決める。
- `Ptr` の `Ord` と `Show`。
  mimoid の `Ptr` は番地ではない（0205 の調査）。
- `MutableByteArray`、`IORef`、`STRef` の `Eq`。
  中身ではなく、同じ置き場所かを調べる操作が要る。
- `CallStack` の `Show` と `IsList`。
  mimoid の `CallStack` は、呼び出しの場所を持たない（`languages/haskell/lib/GHC/Stack.hs`）。
- 関数の `Show`。
  GHC でも、`Text.Show.Functions` を import したときだけ見える。

ほかに、次のことをしない。

- `System.CPUTime`。
  調べた範囲で、GHC で動くときに製品のコードから呼ぶものが無い。
- 0221 の `Generic`、0190 の `Typeable`、`Data` のインスタンスの一覧。
  フロントエンドが作るものや、mimoid が持たないもので、`:info!` の比較に入れていない。
- base のほかのパッケージ（containers、text など）のインスタンスの一覧。
  それぞれの ADR が決めている。

## 型とデータ構造

```haskell
module GHC.Clock (getMonotonicTime, getMonotonicTimeNSec) where

getMonotonicTimeNSec :: IO Word64
getMonotonicTime     :: IO Double
```

一覧の行の例は、次のとおりである。
区切りはタブである。

```text
Semigroup	Semigroup a => Semigroup (Maybe a)	have
Eq1	Eq1 Maybe	pending 0214
Semigroup	Semigroup (Data.Monoid.First a)	have
Show	Show (a -> b)	excluded Text.Show.Functions only
```

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 1 節のインスタンスは、GHC 9.10.3 と同じ値を返し、同じ所まで引数を求める。
- I2: `Alternative IO` の `<|>` は、`IOException` だけを捕まえる。
- I3: 一覧の全ての行に、行き先がある。
  `have` の行は、mimoid でコンパイルできる。
- I4: `getMonotonicTimeNSec` は、一つのプロセスの中で、前の呼び出しより小さい値を返さない。
- I5: 時計を読めない環境では `IOException` になり、作った値を返さない。
- I6: `GHC.Clock` の関数に届かないプログラムの出力は、`rt_monotonic_now` を含まない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Just "a" <> Nothing <> Just "b"` | `Just "ab"` | I1 |
| `Left undefined <> Right 'x'` | `Right 'x'` | I1 |
| `mconcat [putStrLn "a", putStrLn "b"]` | `a`、`b` の順に出る | I1 |
| `ZipList [1,2] <\|> ZipList [7,8,9]` | `[1,2,9]` | I1 |
| `index ((0,0,0,0),(1,2,3,4)) (1,1,2,3)` | `93` | I1 |
| `sizeOf` の `Bool`、`Char`、`()`、`Ratio Int` | 4、4、0、16 | I1 |
| `ioError (userError "a") <\|> pure 1` | `1` | I2 |
| `evaluate (div 1 0) <\|> pure 5` | `divide by zero` の例外 | I2 |
| `(mempty :: Maybe [Int])` と、`Monoid` を持たない `Semigroup` の型の `mempty :: Maybe T` | `Nothing` | I1 |
| `ExitFailure 1 == ExitFailure 1`、`length [ReadMode ..]` | `True`、`4` | I1 |
| `empty :: IO ()` | `user error (mzero)` | I1、I2 |
| 行き先が空の行を足した一覧 | 試験が失敗する | I3 |
| `getMonotonicTimeNSec` を続けて二度 | 後の値が前の値以上 | I4 |
| 値が変わるまで `getMonotonicTimeNSec` を繰り返す | 終わる | I4 |
| `rt_monotonic_now` が `i64` の最小の値を返すホスト | `IOException` | I5 |
| `main = print 1` | 出力に `rt_monotonic_now` が無い | I6 |

## 受けいれ条件

- A1: 段 1 の後、`Golem/Project/Style/Types.hs` の誤りから `Semigroup (Maybe …)` が無くなる。
- A2: 段 5 の後、一覧に、この ADR を指す `pending` の行が無い。
- A3: 1 節のインスタンスを使うプログラムの出力が、GHC 9.10.3 と一致する。
- A4: 段 3 の後、peg-hs の `WorkDir.hs` の誤りから `GHC.Clock` が無くなる。
- A5: 段 3 の後、`shim.c`、`EmitKind::Exe`、wasm の `Import` の三つで `getMonotonicTimeNSec` が動く。

- A6: `main = print 1` の mcor の大きさは、mimoid [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) を入れた後で、各段の前後で変わらない。
  コンパイルの CPU 時間は、0197 の A4 の上限を超えない。

A3 と A6 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

| 試験 | 中身 | 確かめるもの |
| --- | --- | --- |
| `adr0214_i3_listed_instances_compile` | `have` の行を一つのプログラムにしてコンパイルする。行き先が空の行を足した一覧も試す | I3、A2 |
| `adr0214_i1_semigroup_and_laziness` | `Maybe`、`Either`、`()`、`IO`、`ST` の値と、求める範囲 | I1 |
| `adr0214_i2_io_alternative` | `<\|>` と `empty` の例外の種類と文面 | I2 |
| `adr0214_i1_values_match_ghc` | `Ix` の組、`Bifunctor`、`Foldable` などの小さな値を、GHC の出力の写しと比べる | I1、A3 |
| `adr0214_i4_clock_does_not_go_back` | 二度の読み取りと、値が変わるまでの繰り返しを、A5 の三つの作りかたで動かす | I4、A5 |
| `adr0214_i5_unreadable_clock_is_an_exception` | `i64` の最小の値を返すホスト | I5 |
| `adr0214_i6_no_import_without_clock` | 使わないプログラムと、import だけをするプログラム | I6 |

GHC の出力は、試験のデータとしてコミットする。
CI では GHC を動かさない。

## トレードオフ

### `Semigroup (Maybe a)` だけを足す案

変更は小さい。
しかし、残りの 198 個は、使うコードに出会うたびに見つかり、そのたびに ADR が要る。
同じ仕組みで足せるものを分ける利点は無いので、採らない。

### 一覧と試験を作らず、文章だけで決める案

0197 はこの形で、`Maybe` の `Semigroup` が漏れた。
一覧は 2,200 行ほどになり、行き先を人が決める手間がかかる。
ただし、C の型のように、まとめて決められるものが多い。
その代わり、`pending` の数で、ほかの ADR の残りも見える。

### インスタンスを足すと、コンパイルが遅くなる

`Prelude` のソースが増えるので、使わないプログラムのコンパイルも遅くなりうる。
0197 の 10 節が、構文木を前もって作り、構文解析の時間を除く。
段 1 は 0197 より先に入れるので、その間は構文解析の時間が増える。

段 1 で `Prelude.hs` に足す `Maybe`、`Either`、`()`、`IO` の分を、17 行の利用者のモジュールに書き、`main = print 1` から import して測った。
測ったのは、main に近いリリースビルドと、負荷の高い手元である。

| 値 | 足さない | 足す |
| --- | ---: | ---: |
| `--emit mcor` の CPU 時間（5 回） | 2.16 から 2.38 秒 | 2.03 から 2.22 秒 |
| mcor の大きさ | 181,865 バイト | 184,844 バイト |

足したほうが短いので、時間の差は、測定のばらつきに隠れる大きさである。
mcor は 1.6% 増えた。
今の main は、使わない基本ライブラリの関数を出力から落とさないためで、mimoid [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) が入れば落ちる見込みである（推測）。
`Ix` の大きい組や `Kleisli` などは、`Prelude` ではないモジュールに置くので、そのモジュールを読み込まないプログラムには関わらない。

### `rt_clock_now` に時計の番号を渡す案

ホスト効果が一つで済む。
しかし、0208 は採択されていて、`rt_clock_now` の引数は無いと決めている。
変えると、emet と wasm のホストの約束も変わる。
実装は、時計の番号だけが違う小さな関数なので、別の名前で足す。

### `getMonotonicTimeNSec` を `rt_clock_now` で作る案

新しいホスト効果は要らない。
しかし、時刻の同期で値が戻ることがあり、GHC の約束と違う。
経過時間を測るプログラムが、負の時間を出すことになるので、採らない。

### 一般のコードに役立つか

一般のコードに役立つ。
`Maybe` の `<>` と `foldMap`、`IO` の `<>`、`ZipList` は、教科書にも出る基本の機能である。
`MonadFix` や `Eq1` は、ライブラリの作者が使う。
`GHC.Clock` は、処理の時間を測る小さなプログラムに役立つ。
優先順位は、段 1 が高く、`Kleisli` や `ArrowMonad` は低い。

## 参考文献

- [base 4.20.2.0](https://hackage.haskell.org/package/base-4.20.2.0)
- [`GHC.Clock`](https://hackage.haskell.org/package/base-4.20.2.0/docs/GHC-Clock.html)
- [GHC 9.10.3 の `rts/posix/GetTime.c`](https://github.com/ghc/ghc/blob/ghc-9.10.3-release/rts/posix/GetTime.c)
- [GHC 9.10.3 の `rts/win32/GetTime.c`](https://github.com/ghc/ghc/blob/ghc-9.10.3-release/rts/win32/GetTime.c)
- [WASI preview 1](https://github.com/WebAssembly/WASI/blob/main/legacy/preview1/docs.md)
