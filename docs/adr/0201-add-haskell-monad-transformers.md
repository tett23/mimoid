# ADR 0201: Haskell のモナド変換子を、transformers 0.6.1.1 のソースから作る

Status: superseded-pending [{"part":"5 節のモジュールと「mtl との違い」、I5 と、その境界の入力の、クラスが無い誤りと、`get` のあいまいの誤り","by":["docs/adr/0211-add-mtl-classes-and-control-deepseq.md"],"kind":"replace"},{"part":"6 節の手順 1 の、文脈を持たないインスタンスという条件","by":["docs/adr/0211-add-mtl-classes-and-control-deepseq.md"],"kind":"replace"}]

## 文脈

mimoid は、モナド変換子を持たない。
持っているのは、`Control.Monad.State.Strict` の、変換子でない `State` だけである。
このため、`StateT`、`ReaderT`、`ExceptT`、`WriterT` を使うプログラムは、どれもコンパイルできない。

golem は、`StateT` を `modules/golem-eval/src/Golem/Eval/Expr.hs` などで使い、`Writer` を `modules/golem-emet/src/Golem/Emet/Wasm.hs` で使う。
golem の全体が固定する外部の 157 パッケージのうち、36 が transformers のモジュールを import する。

この ADR は、transformers 0.6.1.1 の全てのモジュールを足す。
GHC 9.10.3 が持つ版である。
mtl の名前のモジュールは、クラスを使わない形で足す。
あわせて、`do` のパターンの失敗を、モナドの `fail` につなぐ。
今は、変換子のモナドでパターンが失敗すると、プログラムが異常終了するためである。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルドと、GHC 9.10.3（base 4.20.2.0、transformers 0.6.1.1、mtl 2.3.1）である。
コードの場所は、main `d38130c` の `languages/haskell/` の中のものである。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使われかた

157 パッケージのうち、試験も含むソースで import する数である。

| モジュール | パッケージ |
| --- | ---: |
| `Control.Monad.Trans.Reader` | 21 |
| `Control.Monad.Trans.Identity` | 20 |
| `Control.Monad.Trans.Class`、`.Except` | 18 |
| `Control.Monad.Trans.State.Strict` | 17 |
| `Control.Monad.Trans.Maybe` | 16 |
| `Control.Monad.Trans.RWS.Strict` | 15 |
| `Control.Monad.Trans.Writer.Strict` | 14 |
| `Control.Monad.Trans.State.Lazy`、`Data.Functor.Contravariant` | 12 |
| `Control.Applicative.Backwards`、`Data.Functor.Reverse`、`Control.Monad.Trans.State` | 11 |
| `Control.Monad.Trans.Cont`、`.RWS.Lazy`、`.Writer.Lazy` | 10 |
| そのほかの 9 モジュール | 1 から 9 |

mtl の名前のモジュールを import するのは 18 パッケージである。
そのうち 15 は、ソースに `MonadState`、`MonadReader`、`MonadError` などのクラスの名前がある。

golem の `modules/` と `verification/` が使うのは、mtl の `Control.Monad.State.Strict` と `Control.Monad.Writer.Strict`、transformers の `Control.Monad.Trans.Class` と `Control.Monad.Trans.State.Strict` である。
mtl のクラスの名前は使わない。

### 結果の違い

小さなプログラムを 15 本作り、GHC と比べた。
今の mimoid で出力が同じものは 1 本だった。

| プログラム | GHC | mimoid |
| --- | --- | --- |
| 変換子と mtl の名前を使う 8 本 | 動く | モジュールか型が無い誤り |
| `Data.Functor.Contravariant` | 動く | モジュールが無い誤り |
| `fmap (+ 1) (* 2) 5` | `11` | `no instance for 'Functor (-> Int)'` |
| `MonadFail m` の型変数の `do` で、`Just z <- a` が失敗する | `Nothing` | 終了コード 133 |
| 文脈を持つ `MonadFail` のインスタンスで、同じ失敗 | `Nothing` | 終了コード 133 |
| `Either String` の `do` の `Just z <- …` | 型の誤り | コンパイルが通り、終了コード 133 |
| `MonadState Int m => m Int` | 動く | `unsupported class context` |

関数の `Functor`、`Applicative`、`Monad` は、同じ宣言を利用者のモジュールに書くと、GHC と同じ結果になる。
基本ライブラリに宣言が無いだけである。

### `do` のパターンの失敗

失敗のときに呼ぶ式は、`src/lower.rs:3200` の `do_fail` が作る。

```rust
i.class == "MonadFail" && i.context.is_empty() && i.head.head_con() == Some(&h)
```

`do_fail` は、`Monad` の辞書が具体的なインスタンスで、同じ型の `MonadFail` のインスタンスに文脈が無いときだけ、`fail` を呼ぶ。
それ以外では、実行時の誤りを出す。
`instance Monad m => MonadFail (MaybeT m)` は文脈を持つので、`MaybeT` の `do` は実行時の誤りになる。
型推論（`src/infer.rs:1832` の `PatBindStmt`）は、`MonadFail` の制約を足さない。

GHC は、失敗しうるパターンがあるときだけ、`MonadFail` の制約を足す。
GHC 9.10.3 で確かめた結果は、次のとおりである。

- 変数、組、構築子が一つの型の構築子、`newtype` の構築子、`~` の付いたパターン、`!` の付いた変数は、失敗しないものとして扱う。
- 構築子が一つでも、中にリテラルがあると、失敗しうるものとして扱う。
- パターンシノニムは、`COMPLETE` があっても、失敗しうるものとして扱う。

### transformers のソース

24 のモジュール、約 6,000 行で、前処理してコメントを除くと 2,708 行になる。
C の関数も、GHC の配列の表現も使わない。
ライセンスは、GHC と同じ BSD-3 の形のものである。

`__GLASGOW_HASKELL__` を定義せずに前処理すると、`Generic` の導出、`Typeable` の導出、`QuantifiedConstraints` が消える。
最後のものは、`MonadTrans` の次の上位の制約に使われている。

```haskell
class (forall m. Monad m => Monad (t m)) => MonadTrans t where
```

前処理の後のソースで、今の mimoid が読めない所は、次のものである。

| 原因 | 例 | 直す ADR |
| --- | --- | --- |
| 遅延パターン | `\ ~(a, s') -> (f a, s')` | [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) |
| インスタンスの頭の、修飾したクラスの名前 | `instance (Monad m) => Fail.MonadFail (MaybeT m)` | [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) |

### 型検査と実行

読めない所と、無い名前を使う所を書き換えた写しを作り、コンパイルして実行した。
書き換えは、差分で 539 行である。
書き換えたのは、次の所である。

- 遅延パターンを、`let` の束縛に変える。
- `Eq1`、`Show1`、`Eq2`、`Foldable1`、`MonadZip`、`Bifunctor` などのインスタンスと、`liftA2` などの、今のクラスに無いメソッドを除く。
- `MonadPlus`、`MonadFix`、`Contravariant`、`<**>` を、自分で書いて足す。
- `ReaderT` の `contramap` を、関数の `Functor` を使わない形に変える。

| プログラムが使うモジュール | GHC と比べた結果 |
| --- | --- |
| `Reader`、`Except`、`Maybe`、`Identity` | `do` のパターンが失敗する所で、終了コード 133。その前の出力は同じ |
| `State.Strict` | 同じ |
| `State.Lazy` で、`[1 ..]` を走査して前の 3 個を取る | GHC は `[1,3,5]`、mimoid は bus error |
| `Writer.Strict`、`Writer.Lazy`、`Writer.CPS` | 同じ |
| `Cont`、`Select`、`Accum` | 同じ |
| `RWS.Strict`、`RWS.Lazy`、`RWS.CPS` | 同じ |
| `Backwards`、`Lift`、`Constant`、`Reverse` | 同じ |

`State.Lazy` が落ちるのは、`newtype` の構築子のパターンが値を求めるためと見られる（推測）。
`StateT mf <*> StateT mx` のパターンが右の引数を求めると、無限のリストの走査が終わらない。
次のプログラムは、GHC では `1`、mimoid では異常終了になる。

```haskell
newtype W a = W { unW :: Int -> (a, Int) }
k :: W a -> Int
k (W _) = 1
main = print (k (undefined :: W Int))
```

[ADR 0186](0186-erase-haskell-newtype-constructors.md) が、この違いを直す。

### 速さと深さ

`modify'` を 10 万回つなぐ `State` のプログラムで測った。
機械の負荷が高かったので、3 回のうちの最小の CPU 時間（ユーザー）を示す。

| 版 | main `d38130c` | 0186 の試作 |
| --- | ---: | ---: |
| 今の `Control.Monad.State.Strict` | 0.27 秒 | 0.28 秒 |
| 写しの `StateT s Identity` | 0.67 秒 | 10 万回でスタックを使い切る |
| 中のモナドを `Identity` に固定した版。`Identity` の `>>=` は辞書から呼ぶ | 0.51 秒 | 0.45 秒 |
| 同じ版で、`Identity` のメソッドを直接に呼び、展開する | 測っていない | 0.36 秒 |
| 同じ版で、`>>=`、`pure`、`state` を `case` で手で書く | 0.53 秒 | 0.30 秒 |

試作は、[ADR 0186](0186-erase-haskell-newtype-constructors.md) の調査で作った、`newtype` の構築子を消すものである。
0186 だけでは、写しの遅さは直らない。
0186 と、中のモナドの固定と、`Identity` のメソッドの展開の三つが揃うと、CPU 時間は今の約 1.3 倍になる。
手で書くと、約 1.1 倍になる。

CPU 時間は負荷で揺れるので、命令数も測った。
カーネルの命令を含む数で、3 回の揺れは 0.4% より小さい。

| 版（0186 の試作） | 命令数 | 今との比 |
| --- | ---: | ---: |
| 今の `Control.Monad.State.Strict` | 98.4 億 | 1 |
| 中のモナドを `Identity` に固定した版 | 143.7 億 | 1.46 |
| 同じ版で、`Identity` のメソッドを直接に呼び、展開する | 136.9 億 | 1.39 |
| 同じ版で、`>>=`、`pure`、`state` を `case` で手で書く | 100.7 億 | 1.02 |

CPU 時間では 1.29 倍だった展開の版が、命令数では 1.39 倍になる。
2 万回でも、比は同じ 1.39 倍だった。

スタックが 8 MB のとき、試作で終わりまで動いた回数は、次のとおりである。

| 版 | 動いた | SIGSEGV |
| --- | ---: | ---: |
| 今の `State` | 10 万回 | 15 万回 |
| 写しの `StateT s Identity` | 3 万回 | 6 万回 |
| 中のモナドを固定し、展開した版、手で書いた版 | 10 万回 | 15 万回 |

main のリリースビルドでは、写しも 10 万回まで動いた。
測ったプログラムと固定した版と、命令数を読む `instr.py` は、`.wip/mimoid-0201/speed/` にある。

golem では、12 個の製品のモジュールが `Control.Monad.State.Strict` を import する。
golem-eval は、`type M = State St` を評価の土台にするので、`State` の速さが golem の速さに効く見込みである（推測）。
golem-layout から届く使用は、`Golem/Doc/Made.hs` の 1 か所と toml-parser だけである。

GHC の `{-# SPECIALIZE #-}` を、157 パッケージのうち 26 が書いている。
mimoid は、この指定を読み飛ばす。

## 実装すること

### 1. `do` のパターンの失敗を、`MonadFail` の `fail` にする

型推論は、`do` の `p <- e` で、`p` が失敗しうるとき、`MonadFail m` の制約を足す。
下ろしは、その制約の辞書の `fail` を呼ぶ。
`do_fail` の、インスタンスを探す処理は無くす。

失敗しないパターンは、次のものである。

- 変数、`_`、`~p`
- `!p`、`p :: t`、括弧の中の `p`、`x@p` で、`p` が失敗しないもの
- 組と、構築子が一つだけの型の構築子で、中のパターンが全て失敗しないもの

それ以外は、失敗しうるものとする。
パターンシノニムと、ビューパターンの中が失敗しうるものも、これに入る。
構築子が一つだけの型には、`newtype` を含む。

`fail` に渡す文字列は、今の `Pattern match failure in do expression` のままとする。
GHC の文字列には、ファイルの名前と行が付く。

`MonadFail` のインスタンスが無いモナドで、失敗しうるパターンを使うと、型の誤りになる。
今は通るプログラムが通らなくなるが、GHC も拒むプログラムである。

`IO` の `do` は、別の下ろしかたをするので、変えない。
例外の型は、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) が決める。

### 2. transformers のソースを取り込む

次の 24 のモジュールを、transformers 0.6.1.1 のソースから作り、`languages/haskell/lib/` に置く。

- `Control.Applicative.Backwards`、`Control.Applicative.Lift`
- `Control.Monad.Signatures`
- `Control.Monad.Trans.` の `Accum`、`Class`、`Cont`、`Except`、`Identity`、`Maybe`、`Reader`、`Select`
- `Control.Monad.Trans.RWS`、`.State`、`.Writer` と、それぞれの `Lazy`、`Strict`
- `Control.Monad.Trans.RWS.CPS`、`Control.Monad.Trans.Writer.CPS`
- `Data.Functor.Constant`、`Data.Functor.Reverse`

`scripts/import-transformers.sh` が、[ADR 0199](0199-complete-haskell-containers.md) の 1 節と同じ手順で作る。
配布物の SHA-256 は `81d2548e0f100a174fba36b332c0efd7c960e79d3c21ad6e1ff5f538b992d725` である。
`__GLASGOW_HASKELL__` は定義しない。
0199 の `preprocess_with_defines` と `cpp_with_defines` が無ければ、この ADR で足す。

`scripts/transformers.patch` に入れてよい変更は、次のものだけである。

- 先に要る ADR が無い間、その名前とインスタンスを除くこと。
- 6 節の `SPECIALIZE` の指定を足すこと。
- 計測で遅いと分かった関数を、結果を変えずに書き直すこと。

`Generic` と `Data` のインスタンスは持たない。
`languages/haskell/lib/NOTICE` に、版、取り込んだファイル、変えた所、ライセンスの全文を書く。

### 3. `MonadTrans` の上位の制約

`MonadTrans` は、上位の制約を持たない。
`QuantifiedConstraints` を足さないためである（[ADR 0221](0221-support-the-rest-of-ghc2021.md)）。

`MonadTrans t` と `Monad m` だけから `Monad (t m)` を得るプログラムは、型の誤りになる。
transformers 0.6 より前の版でも通るプログラムは、`Monad (t m)` を自分で書いているので、通る。

### 4. `Data.Functor.Contravariant` を足す

base 4.20 の同じモジュールの公開の名前を、全て足す。
`Contravariant`、`phantom`、`>$<`、`>$$<`、`$<`、`Predicate`、`Comparison`、`defaultComparison`、`Equivalence`、`defaultEquivalence`、`comparisonEquivalence`、`Op` である。

インスタンスは、`GHC.Generics` の型のものを除き、base と同じにする。
[ADR 0197](0197-complete-the-general-haskell-modules.md) は、このモジュールを足さないものに挙げている。
この ADR は、transformers の 13 のモジュールが使うので足す。

### 5. mtl の名前のモジュール

次のモジュールを足す。

- `Control.Monad.State`、`.State.Lazy`、`.State.Strict`
- `Control.Monad.Writer`、`.Writer.Lazy`、`.Writer.Strict`、`.Writer.CPS`
- `Control.Monad.RWS`、`.RWS.Lazy`、`.RWS.Strict`、`.RWS.CPS`
- `Control.Monad.Reader`、`Control.Monad.Except`、`Control.Monad.Cont`、`Control.Monad.Select`、`Control.Monad.Accum`
- `Control.Monad.Trans`、`Control.Monad.Identity`

中身は、mtl 2.3.1 の同じモジュールの公開の名前のうち、クラスを除いたものである。
`get`、`put`、`ask`、`tell`、`throwError` などは、mtl ではクラスのメソッドである。
この ADR では、そのモジュールの変換子だけに使える関数とする。
`liftEither`、`tryError`、`mapError` などの、クラスの制約を持つ関数も、同じように型を固定する。

```haskell
-- Control.Monad.State.Strict
get :: Monad m => StateT s m s
-- Control.Monad.Except
throwError :: Monad m => e -> ExceptT e m a
```

`lift`、`MonadTrans`、`liftIO`、`MonadIO` も、mtl と同じモジュールから公開する。

mtl との違いは、次のとおりである。

- `MonadState s m =>` のような注釈は、クラスが無い誤りになる。
- `ReaderT r (StateT s m)` の中で `get` を使うには、`lift get` と書く必要がある。
  書かないと、型の誤りになる。
- `get`、`put`、`tell` などは、モジュールごとに別の関数である。
  `Control.Monad.State.Strict` と `Control.Monad.RWS.Strict` の両方を import して `get` を使うと、あいまいの誤りになる。
  mtl では同じメソッドなので、あいまいにならない。
- `Either e` で `throwError` を使うと、型の誤りになる。

どれもコンパイルの誤りになり、結果が GHC と違うことにはならない。
[仕様](../specifications.md)に、この違いを書く。

今の `Control.Monad.State.Strict` の `State` は、`StateT s Identity` の別名に変える。
今のモジュールは `when` も公開するが、mtl 2.3.1 は公開しないので、外す。

### 6. `SPECIALIZE` で、中のモナドが決まった版を作る

`{-# SPECIALIZE #-}` と `{-# SPECIALISE #-}` を、関数とインスタンスで読む。
今は読み飛ばしている。

```haskell
instance Monad m => Monad (StateT s m) where
  {-# SPECIALIZE instance Monad (StateT s Identity) #-}
{-# SPECIALIZE modify' :: (s -> s) -> StateT s Identity () #-}
```

1. 指定された型を当てはめ、クラスの制約のうち、文脈を持たないインスタンスの辞書に決まるものを探す。
   一つでもあれば、その版の関数を作る。
   決まった制約は、版の引数から消す。
   残りの制約は、今と同じく、辞書の引数で受け取る。
   `instance Monoid w => Monad (WriterT w Identity)` の版は、`Monad m` の辞書を消し、`Monoid w` の辞書だけを受け取る。
2. 作った版の中では、決まった辞書のメソッドを、辞書を引かずに、インスタンスの関数の直接の呼び出しにする。
   `Identity` の `pure` と `>>=` は、`INLINE` を付けて、その場に展開する。
3. 呼び出しの側で、消した制約の辞書が同じ組に決まるとき、その版を呼ぶ。
   残りの制約の辞書は、そのまま渡す。
   `Monad (StateT s Identity)` の辞書を値として渡すときも、作った版のメソッドを入れた辞書を渡す。
   その辞書の中の上位のクラス（`Applicative`、`Functor`）の辞書も、同じ型の版があれば、それにする。

作った版と元の関数は、同じ結果を返す。
版の数は、書かれた指定の数より多くならない。
自動では増やさない。

#### 指定の読みかた

GHC が誤りにする指定は、mimoid も誤りにする。
GHC が受けいれる指定のうち、mimoid が版を作らないものは、読み飛ばす。

| 指定 | GHC 9.10.3 | mimoid |
| --- | --- | --- |
| そのモジュールで見えない名前 | 誤り（GHC-76037） | 誤り |
| 段の番号 `[1]`、`[~1]` | 読む | 番号を読み飛ばし、版を作る |
| `SPECIALIZE INLINE` | 読む | `INLINE` を読み飛ばし、版を作る |
| カンマで並べた型 | 読む | 型ごとに版を作る |
| `=>` で制約を残した型 | 読む | 残した制約を、辞書の引数にする |
| import した名前 | 読む | 読み飛ばす |
| 制約の無い関数 | 警告（GHC-35827） | 読み飛ばす |
| 制約を全て `=>` で残し、決まる制約が一つも無い型 | 誤りにしない | 読み飛ばす |
| 宣言と合わない型 | 誤り（GHC-83865） | 誤り |
| 制約が足りない型、インスタンスが無い型 | 誤り（GHC-39999） | 誤り |
| 消す制約の辞書の組が、前の指定と同じ | 読む | 先のものを使う |

誤りを調べるために、版を作らない指定も、型検査をする。
指定の型を、宣言の型を当てはめたものと照らし、残りの制約が、インスタンスか、`=>` で残した制約から決まることを確かめる。
import した名前の指定も、同じように調べてから読み飛ばす。

#### 取り込んだモジュールに足す指定

`scripts/transformers.patch` で、`StateT`（`Strict` と `Lazy`）、`ReaderT`、`WriterT`（`Strict` と `Lazy`）の `Functor`、`Applicative`、`Monad` のインスタンスと、`state`、`get`、`put`、`modify`、`modify'`、`gets`、`ask`、`asks`、`tell` に、`Identity` の指定を足す。
`WriterT` のインスタンスの指定は、`Monoid w =>` を残す。
`local` は、クラスの制約を持たないので、指定を足さない。

#### 手で書いた版への差し替え

作った版の中身を、同じモジュールの別の関数に差し替える指定を足す。

```haskell
{-# MIMOID_SPECIALIZE (>>=) :: StateT s Identity a -> (a -> StateT s Identity b) -> StateT s Identity b = bindStateIdentity #-}
```

- 形は、`{-# MIMOID_SPECIALIZE 名前 :: 型 = 関数 #-}` の一つだけである。
  メソッドも、この形で書く。
  クラスの型変数は、書かれた型から決める。
- `関数` は、同じモジュールの最上位の関数で、書かれた型と同じ型の注釈を持つ。
- 読むのは、`BASE_LIBRARY` のモジュールの中だけである。
  そこでは、名前が無い、型が合わない、版が作れない指定を、どれも誤りにする。
  利用者のファイルでは、GHC が知らないプラグマとして扱うのと同じく、読み飛ばす。

試作では、展開だけの版が命令数で 1.39 倍になり、A4 の上限を超えた。
そのため、`Strict` の `StateT s Identity` の `>>=`、`pure`、`state` は、はじめから、この指定で手で書いた版にする。

段 3 に進む前に、写しの元のソースで測り、A4 と A5 を満たすことを確かめる。
満たさないときは、段 3 で `Control.Monad.State.Strict` を置き換えない。
今の `State` を残し、`StateT` は `Control.Monad.Trans.State.Strict` から使う。
そのときは、golem の、`Control.Monad.State.Strict` から `StateT` を使うファイルは通らない。

### 段

| 段 | 入れるもの | 先に要るもの |
| --- | --- | --- |
| 1 | 1 節 | [ADR 0221](0221-support-the-rest-of-ghc2021.md) の段 1 |
| 2 | 2 節から 4 節、6 節 | 段 1 と、下の表の全て |
| 3 | 5 節 | 段 2 と、A4、A5 |

段 1 を 0221 の段 1 の後にするのは、0221 が制約の型を変え、この ADR が足す `MonadFail` の制約もその型になるためである。
入力の表の `~(Just d)` は、0223 が入ってから試験に足す。

| 先に要る ADR | 理由 |
| --- | --- |
| [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) | 修飾したクラスの名前を読む |
| [ADR 0186](0186-erase-haskell-newtype-constructors.md) | `State.Lazy` などの遅延と、変換子の速さ |
| [ADR 0197](0197-complete-the-general-haskell-modules.md) の段 3 | `Data.Functor.Classes`、`MonadPlus`、`MonadFix`、`MonadZip`、`<**>`、関数の `Functor` と `Monad` |
| [ADR 0200](0200-add-nonempty-and-foldable1.md) | `Backwards`、`Lift`、`Reverse`、`IdentityT` の `Foldable1` |
| [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) | 遅延パターンを読む |

`Read` と `Read1` のインスタンスは、0197 の段 4 の後に足す。
0200 が遅れるときは、`Foldable1` のインスタンスをパッチで除いて、段 2 を先に入れてよい。

### 仕様書

[仕様](../specifications.md)の Haskell の基本ライブラリの節に、次を書く。

- 足したモジュールと、transformers の版
- `MonadTrans` に上位の制約が無いこと
- mtl の名前のモジュールの、クラスが無いことによる違い
- `do` のパターンの失敗の扱い
- `SPECIALIZE` の扱いと、6 節の表

### ほかの ADR との関係

- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) が足した `Control.Monad.State.Strict` の中身を置き換える。
- 0197 の「実装しないこと」の `Data.Functor.Contravariant` を、この ADR が足す。
- 0199 とは、取り込みの手順と `NOTICE` を共有する。
  どちらを先に入れてもよい。

## 実装しないこと

- mtl のクラス（`MonadState`、`MonadReader`、`MonadWriter`、`MonadError`、`MonadCont`、`MonadRWS`、`MonadSelect`、`MonadAccum`）と、その `Class` のモジュール。
  mtl の宣言は `FunctionalDependencies` を使い、0221 は、それを足さない。
  足すときは、別の ADR で決め、5 節のモジュールを本物の mtl に置き換える。
- transformers 0.6 で無くなった `Control.Monad.Trans.Error` と `Control.Monad.Trans.List`。
  使うのは 10 と 11 のパッケージだが、GHC 9.10.3 の版には無い。
- `Generic`、`Generic1`、`Data` のインスタンス。
- `QuantifiedConstraints`。

## 型とデータ構造

```haskell
-- languages/haskell/lib/Control/Monad/Trans/State/Strict.hs (from transformers 0.6.1.1)
newtype StateT s m a = StateT { runStateT :: s -> m (a, s) }
type State s = StateT s Identity
```

型推論が下ろしに渡す表に、失敗しうる `p <- e` の文から、`MonadFail` の制約の番号への対応を足す。
`do_raw` と同じ形で、鍵は文のノードである。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: `do` のパターンが失敗すると、そのモナドの `fail` が 1 回だけ呼ばれる。
- I2: `MonadFail` の制約は、失敗しうるパターンがあるときだけ付く。
- I3: 24 のモジュールの公開の関数の結果は、transformers 0.6.1.1 と一致する。
- I4: `Lazy` のモジュールは、結果の組を先に求めない。
  `Strict` のモジュールは、束縛のたびに組を求める。
- I5: mtl の名前のモジュールを使い、型検査が通るプログラムの結果は、mtl 2.3.1 と一致する。
- I6: `scripts/import-transformers.sh` をもう一度動かすと、コミットしたファイルと同じものができる。
- I7: `SPECIALIZE` と `MIMOID_SPECIALIZE` の指定を足しても外しても、結果は変わらない。
- I8: 失敗しうるパターンの `do` も、足したモジュールも使わないプログラムの出力は、変わらない。
- I9: GHC 9.10.3 が誤りにする `SPECIALIZE` の指定（無い名前、宣言と合わない型、制約が足りない型）は、誤りになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `MaybeT IO` の `do` で、`Just z <- pure Nothing` | `Nothing` | I1 |
| `MonadFail m =>` の関数の中の同じ `do` を、`Maybe` と `[]` で呼ぶ | `Nothing`、`[]` | I1 |
| `Either String` の `do` で、`Just z <- …` | 型の誤り | I2 |
| `Either String` の `do` で、組、`newtype`、構築子が一つの型、`!e` | 動く | I2 |
| 同じ `do` の `~(Just d)`（0223 の後） | 動く | I2 |
| 構築子が一つの型の中のリテラル、`COMPLETE` のあるパターンシノニム | 型の誤り | I2 |
| `State.Lazy` で `[1 ..]` を `traverse` し、前の 3 個を取る | `[1,3,5]` | I4 |
| `fst (runState (state (const undefined) >> return 1) 0)` を、`State.Lazy` と `State.Strict` で | `1`、例外 | I4 |
| `catchE` の中の `throwE`、`callCC` の外への脱出、`shift` と `reset` | GHC と同じ | I3 |
| `Writer.CPS` と `Writer.Strict` の `listen`、`censor` | GHC と同じ | I3 |
| `StateT Int (Either String)` で `lift (Left "big")` | `Left "big"` | I5 |
| `MonadState Int m => m Int` | クラスが無い誤り | I5 |
| `.State.Strict` と `.RWS.Strict` を import し、`get` を使う | あいまいの誤り | I5 |
| `SPECIALIZE` の付いた関数を、指定の型、別の型、型変数のまま呼ぶ | 同じ結果 | I7 |
| `WriterT (Sum Int) Identity` と、`Monoid w` を型変数のまま残した `WriterT w Identity` | 指定の無いときと同じ結果 | I7 |
| `StateT s Identity` の `>>=`、`pure`、`state` を、手で書いた版と元の定義で | 同じ結果。状態と値が `undefined` のときも同じ | I7 |
| 6 節の表の、読み飛ばす指定 | コンパイルでき、同じ結果 | I7 |
| `{-# SPECIALIZE nope :: Int -> Int #-}`（`nope` は無い） | 誤り | I9 |
| `f :: (Show a, Eq a) => a -> a` に `{-# SPECIALIZE f :: Int -> Char #-}` | 型の誤り | I9 |
| 同じ `f` に `{-# SPECIALIZE f :: a -> a #-}` | `Show a` のインスタンスが無い誤り | I9 |
| 利用者のファイルの `MIMOID_SPECIALIZE` | 読み飛ばす | I7 |

## 受けいれ条件

- A1: 15 本のプログラムのうち、段までに入れたものを使うものの出力が、GHC と一致する。
  `MonadState` を使う 1 本は、クラスが無い誤りになる。
  `Either String` のパターンの失敗の 1 本は、型の誤りになる。
- A2: 2 節から 4 節の公開の名前を、GHC の型を注釈にして参照すると、型検査を通る。
  5 節の名前は、この ADR の型を注釈にして確かめる。
- A3: A1 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A4: `modify'` を 10 万回つなぐプログラムの命令数（カーネルを含む）は、段 3 の後に、段 3 の直前の 1.35 倍を超えない。
  上限は、展開だけの版の CPU 時間の比が、試作で 1.29 倍だったことから決めた。
  手で書いた版は、試作の命令数で 1.02 倍である。
  CPU 時間でなく命令数を使うのは、負荷で揺れないためである。
- A5: 同じプログラムは、スタックが 8 MB のとき、10 万回まで動く。
- A6: `languages/haskell/tests/e2e.rs` の、今の `State` を使う試験が、変えずに通る。
- A7: 足したモジュールを import しない `main = print 1` のコンパイルの CPU 時間が、段 2 の前後で 5% を超えて増えない。

A4 と A5 は、段 3 に進む条件なので、段 3 の PR で確かめる。
A7 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

15 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0201/programs.txt` にある。
`languages/haskell/tests/fixtures/transformers/` に移し、GHC の出力を隣に置く。

`languages/haskell/tests/adr0201.rs` に、次の試験を置く。

- `adr0201_i1_do_failure_calls_fail`
- `adr0201_i2_monad_fail_only_for_failable_patterns`
- `adr0201_i3_matches_transformers`
- `adr0201_i4_lazy_and_strict_state`
- `adr0201_i5_mtl_names_without_classes`
- `adr0201_i6_import_script_is_reproducible`: 取得が要るので、毎回の CI ではなく、手で動かす。
- `adr0201_i7_specialized_versions_agree`
- `adr0201_i8_no_change_without_transformers`
- `adr0201_i9_invalid_specialize_is_an_error`

## トレードオフ

### 取り込むか、自分で書くか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| 前処理したソースを取り込む（この案） | スクリプトをもう一度動かす。約 2,700 行が増える | 6 節の指定で、今の `State` の 1.02 倍（試作の命令数） | BSD-3 の表示 |
| 同じ名前を自分で書く | 24 のモジュールのインスタンスと持ち上げの関数を、自分で書いて試験する | 6 節の指定が要ることは変わらない | 無し |
| golem が使う `StateT` と `Writer` だけを書く | 小さい | 同じ | 無し |

型は、`StateT` の構築子まで公開されているので、自分で書いても同じ定義になる。
自分で書く利点は、ライセンスの表示が要らないことだけである。

### 一般のコードに役立つか

2 節は、一般のコードに役立つ。
transformers のモジュールは、157 パッケージのうち 36 が使う。

1 節も、一般のコードに役立つ。
利用者が書いた、文脈を持つ `MonadFail` のインスタンスにも効く。

5 節は、golem には足りるが、一般のコードには足りない。
mtl を使う 18 パッケージのうち 15 が、クラスの名前を使うためである。
パッケージに頼らない小さなプログラムは、クラスが無くても通るものが多いと見られる（推測）。

### `State` を遅くしない方法

| 案 | 命令数（今の `State` を 1 とする） | 問題 |
| --- | ---: | --- |
| `SPECIALIZE` で版を作り、`>>=`、`pure`、`state` は手で書いた版にする（この案） | 1.02 | 版の選びかたと、差し替えの指定を、フロントエンドに足す |
| `SPECIALIZE` で版を作り、`Identity` のメソッドを展開するだけ | 1.39 | A4 の上限を超える |
| `Identity` の辞書のメソッドを展開するだけ | 測っていない | `StateT` の `>>=` は、中のモナドを引数で受け取るので、展開する相手が決まらない |
| 重なりの指定で、`Monad (StateT s Identity)` の手書きのインスタンスを足す | 1.02 | 中のモナドがまだ決まらない所で、GHC なら決まるインスタンスが選べなくなり、型の誤りが増える。`get` などの関数には効かない |
| 今の `State` を、別の型のまま残す | 1 | 下の節 |

`SPECIALIZE` は、GHC の構文で、既に書いているパッケージにも効く。
そのため、これを選ぶ。

### 5 節を入れず、mtl を待つ案

一つのモジュールの中身を二度変えなくて済む。
ただし、`FunctionalDependencies` が入るまで、golem の、`StateT` か `Writer` を使うファイルが通らない。
5 節の関数は、mtl のメソッドを一つの型に固定したものなので、これで通るプログラムのほとんどは、mtl に置き換えても通り、同じ結果になる見込みである（推測）。
例外は、`Monoid` でない型を `tell` するだけのプログラムのような、mtl のほうが制約の多いものである。

### 今の `State` を、変換子と別の型のまま残す案

今の速さを保てる。
しかし、`State s` を `StateT s Identity` として使うプログラムが、型の誤りになる。
`state`、`get`、`put` も、`State` と `StateT` で別の関数になってしまう。

## 参考文献

- [transformers 0.6.1.1](https://hackage.haskell.org/package/transformers-0.6.1.1)
- [mtl 2.3.1](https://hackage.haskell.org/package/mtl-2.3.1)
- [Data.Functor.Contravariant（base 4.20）](https://hackage.haskell.org/package/base-4.20.2.0/docs/Data-Functor-Contravariant.html)
- [Haskell 2010 Report: 3.14 Do Expressions](https://www.haskell.org/onlinereport/haskell2010/haskellch3.html)
