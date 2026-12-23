# ADR 0199: Haskell の `Data.Map`、`Data.Set`、`Data.IntMap`、`Data.Sequence` などを、containers 0.7 のソースから作る

Status: accepted-pending

## 文脈

mimoid は、`Data.Map.Strict`、`Data.Set`、`Data.IntMap.Strict`、`Data.IntSet`、`Data.Sequence`、`Data.Graph` を持つが、公開の名前の一部しか無い。
`Data.Map` は `Data.Map.Strict` と同じ関数なので、値を先に求める。
そのため、表の中から自分の表を引く動的計画法のような、ごくふつうの書き方が異常終了する。

golem-layout は、`Data.Map.Strict` の 9 個、`Data.IntMap.Strict` の 5 個、`Data.IntSet` の 3 個の、足りない名前を使う。
ほかの ADR が全部入ったとき、この ADR で通るモジュールは 86 個のうち 11 個増える。

この ADR は、これらのモジュールを containers 0.7 に合わせる。
GHC 9.10.3 が持つ版である。
自分で書き足すのではなく、containers のソースを取り込む。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルドと、GHC 9.10.3（containers 0.7）である。
コードの場所は、main `d38130c` の `languages/haskell/` の中のものである。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 無い名前

| モジュール | 公開の名前 | 無い名前 | 使うパッケージ |
| --- | ---: | ---: | ---: |
| `Data.Map` | 134 | 112 | 33 |
| `Data.Set` | 69 | 48 | 19 |
| `Data.Sequence` | 86 | 75 | 17 |
| `Data.IntMap` | 119 | モジュールが無い | 16 |
| `Data.Tree` | 16 | モジュールが無い | 14 |
| `Data.IntSet` | 56 | 36 | 9 |
| `Data.Map.Strict` | 129 | 105 | 7 |
| `Data.IntMap.Strict` | 115 | 108 | 5 |
| `Data.Graph` | 33 | 27 | |

「使うパッケージ」は、golem の全体が固定する外部の 157 パッケージのうち、試験を除くソースでそのモジュールを import する数である。
`Data.Map.Lazy`、`Data.IntMap.Lazy`、`Data.Map.Merge.Strict`、`Data.Map.Merge.Lazy`、`Data.IntMap.Merge.Strict`、`Data.IntMap.Merge.Lazy` も無い。

golem-layout から届くモジュールが使う足りない名前は、次のとおりである。

- `Data.Map.Strict` の `adjust`、`fromDistinctAscList`、`lookupGE`、`lookupLE`、`lookupMax`、`notMember`、`size`、`traverseWithKey`、`unionWith`
- `Data.IntMap.Strict` の `elems`、`findWithDefault`、`fromDistinctAscList`、`fromList`、`lookupLE`
- `Data.IntSet` の `isSubsetOf`、`split`、`toAscList`
- `Map` の `Ord`、`Semigroup`、`Monoid`、`Set` の `Semigroup`、`Monoid`、`IntMap` の `Foldable`

### 結果の違い

小さなプログラムを 39 本作り、GHC と比べた。
出力が同じものは 4 本だった。
31 本は、名前、モジュール、インスタンスが無いためのコンパイルの誤りである。
両方で動いて結果が違うものは、次の 4 本である。

| 式 | GHC | mimoid |
| --- | --- | --- |
| `M.size (M.insert 1 (error "v") M.empty)`（`Data.Map`） | `1` | 終了コード 133 |
| `m = M.fromList [(i, … m M.! (i - 1) + m M.! (i - 2)) …]` でフィボナッチ数を求める（`Data.Map`） | `832040` | 異常終了 |
| `M.keys (M.fromList [(2, undefined), (1, undefined)])`（`Data.Map`） | `[1,2]` | 終了コード 133 |
| 無い鍵の `M.!` | 文面のある例外 | 終了コード 133 |

`Data.Map.Strict` でも、GHC の `fmap` は値を求めない。
`M.size (fmap (\_ -> error "f") m)` は、`Data.Map.Strict` を import しても `1` になる。

### 今の作り

- `Map` は、重みで釣り合いを取る木である（`lib/Data/Map/Internal.hs`、288 行）。
  `singleton` と `insertWith` は、`prim'seq` で値を求める。
  `Data.Map` も `Data.Map.Strict` も、この一つを公開する。
- `union` は、右の表の要素を一つずつ入れる。
- `IntMap` は `Map Int` の `newtype` である（`lib/Data/IntMap/Strict.hs`）。
- `Seq` は、左右の釣り合いを取る木で、要素の数を持つ（`lib/Data/Sequence.hs`、156 行）。
  GHC のものは、フィンガーツリーである。

### containers 0.7 のソース

containers は、GHC でないコンパイラのための分岐を、`#ifdef __GLASGOW_HASKELL__` で持つ。
`__GLASGOW_HASKELL__` を定義せずに前処理すると、`MagicHash` の関数、`Data`、`Generic` のインスタンスと、ほとんどの融合の規則が消える。
残る import は、`Data.Sequence.Internal` の `GHC.Exts` と、`NFData` の `Control.DeepSeq` を除けば、基本ライブラリと、containers の自分の補助のモジュールだけになる。
C の関数は使わない。

mimoid の前処理（`cpp.rs`）の写しから `__GLASGOW_HASKELL__` の定義を外し、`DEFINE_PATTERN_SYNONYMS` を足して前処理した。
その結果を、mimoid に構文解析だけさせた。
行数は、`/usr/bin/cpp -traditional -undef` で前処理したものの値である。
読めない宣言は、パターンシノニムのほかは、どちらの前処理でも同じだった。
今の `cpp.rs` は `__GLASGOW_HASKELL__` をいつも `910` と定義し（`cpp.rs:29`）、外す引数も、前処理だけをする命令も無い。

| モジュール | 前処理の後の行数 | mimoid が読めない宣言と、その数 |
| --- | ---: | --- |
| `Data.Map.Internal` | 2,381 | 遅延パターン 2、修飾したクラスの名前 3 |
| `Data.Map.Strict.Internal` | 998 | 通る |
| `Data.Set.Internal` | 1,188 | 修飾したクラスの名前 1、`Lift` 1 |
| `Data.IntMap.Internal` | 2,251 | 修飾したクラスの名前 3、`Lift` 1 |
| `Data.IntMap.Strict.Internal` | 732 | 通る |
| `Data.IntSet.Internal` | 1,200 | 通る |
| `Data.Sequence.Internal` | 3,624 | 遅延パターン 2、修飾したクラスの名前 1、`default ()` 1、中置の構築子 2 |
| `Data.Tree` | 321 | 修飾したクラスの名前 1 |
| `Data.Graph` | 394 | 修飾したクラスの名前 2、`default ()` 1 |
| `Utils.Containers.Internal.StrictPair` | 29 | 中置の構築子 1 |
| そのほかの補助の 7 モジュール | | 通る |

読めない宣言は、宣言ごとに分けて探した。
原因は、次の五つだけだった。

| 原因 | 例 | 直す ADR |
| --- | --- | --- |
| 遅延パターン | `Just ~((_, x), t') -> …` | [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) |
| インスタンスの頭の、修飾したクラスの名前 | `instance Foldable.Foldable (Map k)` | [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) |
| `default ()` | `Data.Graph`、`Data.Sequence.Internal` | [ADR 0221](0221-support-the-rest-of-ghc2021.md) |
| 中置の構築子の宣言 | `data ViewL a = EmptyL \| a :< Seq a` | [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の 6 節 |
| `deriving instance Lift a => …` | `Set` と `IntMap` | この ADR で除く |

`infixl 9 \\` の行は、行末の `\\` を前処理が行の継続と読み、`infixl 9 \` に壊した。
調べるときに、先にコメントを除いたためである。

`Data.Sequence` の `Empty`、`:<|`、`:|>` は、パターンシノニムで、`DEFINE_PATTERN_SYNONYMS` があるときだけ定義される。
その四つの宣言は、上の表の数に入れていない。
mimoid は、`pattern (:<|) :: …` と `pattern x :<| xs <- (viewl -> …)` のどちらも、構文の誤りにする。
演算子の名前を持つパターンシノニムを読めないためである。

### 型検査と実行

今の mimoid が読めない宣言を、手で書き換えた写しを作り、型検査と実行を試した。
モジュールの名前には `Real.` を付け、今の基本ライブラリと並べた。

書き換えたのは、次の所である。

- 中置の構築子を、前に置く構築子に変える。
- 遅延パターンを、選ぶ関数に変える。
- `Eq1`、`NFData`、`Category`、`Read`、`Lift` などのインスタンスと、`stimes`、`intersections` を除く。
- クラスの文脈を持つ局所の型の注釈（`go :: Ord k => …`）を除く。
  今は `unsupported: local signature with a class context for 'go'` の誤りになる。
- `Arg`、`liftA2`、`guard` と、`countTrailingZeros` などのビットの関数を、自分で書いて足す。
- `Proxy#` を `()` に変える。

| モジュール | 型検査 | 実行 |
| --- | --- | --- |
| `Data.Set.Internal` | 通る | `union` と `valid` が GHC と同じ |
| `Data.Map.Internal` | 通る | 遅延の `insert`、`union`、自分を引く `fromList` が GHC と同じ |
| `Data.Map.Strict.Internal` | 通る | `fromListWith`、`unionWith`、`difference`、`lookupLE`、`elemAt`、`valid` などが GHC と同じ |
| `Data.IntSet.Internal`、`Data.IntMap.Internal` | 通る（mcor まで作れる） | **ネイティブの出力で、`unknown join point` の誤り** |
| `Data.Sequence`、`Data.Tree`、`Data.Graph` | 試していない | |

最後の誤りは、containers に限らない mimoid の不具合である。
次のプログラムで起きる。

```haskell
data T = B !T | N
f :: Int -> T -> T
f k (B l) | k > 9 = N
          | otherwise = B (f k l)
f k N = B N
main = case f 1 (B N) of { B (B N) -> print 1; _ -> print 2 }
```

ガードで場合を分け、正格なフィールドに自分の再帰の結果を入れると、`unknown join point '_next_2426'` になる。
`!` を外すか、ガードを `if` に変えると通る。
再帰を外した形でも通るので、`crates/mimoid-ir/src/mcore/tailrec.rs` の、末尾でない再帰の書き換えに原因があると見られる（推測）。

`IntSet` は、`__GLASGOW_HASKELL__` を定義しないと、`lowestBitMask` の定義が消え、使う所だけが残る。
containers の、GHC でないコンパイラのための分岐の誤りである。

### 速さと大きさ

10 万個の `Int` の鍵を `insert` し、10 万回 `lookup` するプログラムで測った。

| | 今の `Data.Map.Strict` | 写し |
| --- | ---: | ---: |
| 実行の CPU 時間（ユーザー、2 回ずつ） | 2.24、2.27 秒 | 2.10、2.01 秒 |
| コンパイルの CPU 時間（`--emit mcor`） | 2.2 から 2.6 秒 | 5.4 から 7.9 秒 |
| mcor の大きさ | 212,720 バイト | 603,204 バイト |
| 実行形式の大きさ | 4,234,968 バイト | 10,187,704 バイト |
| 使わない関数を落とした静的ライブラリの大きさ | 148,496 バイト | 308,640 バイト |

コンパイルの時間が増えるのは、ほとんどが構文解析である。
標本の 95% が、ソースの読み込みと構文解析だった（0197 の「コンパイルの時間」）。
写しは、`main = print 1` だけでも 10,170,184 バイトの実行形式になる。
使わない関数が、出力に残るためである。

最後の行は、`insert` と `lookup` を使う関数を一つだけ `--export` に指定した値である。
export を指定すると、使わない関数が落ちる。
0178 の効果を見積もるために使った。
0178 は基本ライブラリの関数だけを落とすので、利用者のモジュールとして渡す写しでは、0178 そのものの効果は測れない。

ライセンスは、GHC と同じ BSD-3 の形のものである。

`NonEmpty` は、`Data.Set` の `intersections`、`Data.Tree` の `Foldable1` のインスタンス、`Data.Graph` の `NECyclicSCC` だけが使う。
`Data.Map`、`Data.IntMap`、`Data.IntSet`、`Data.Sequence` は使わない。

## 実装すること

### 1. containers のソースを取り込む

次のモジュールを、containers 0.7 のソースから作り、`languages/haskell/lib/` に置く。

- `Data.Map`、`Data.Map.Lazy`、`Data.Map.Strict`、`Data.Map.Merge.Lazy`、`Data.Map.Merge.Strict` と、その `Internal`
- `Data.Set` と、その `Internal`
- `Data.IntMap`、`Data.IntMap.Lazy`、`Data.IntMap.Strict`、`Data.IntMap.Merge.Lazy`、`Data.IntMap.Merge.Strict` と、その `Internal`
- `Data.IntSet` と、その `Internal`
- `Data.Sequence` と、その `Internal`、`Internal.Sorting`
- `Data.Tree`、`Data.Graph`
- `Data.Containers.ListUtils`
- 使われる `Utils.Containers.Internal.*`

作りかたは、`scripts/import-containers.sh` に書く。

1. 固定した版の配布物を取得し、SHA-256 を確かめる。
2. `__GLASGOW_HASKELL__` を定義せず、`DEFINE_PATTERN_SYNONYMS` を定義して前処理する。
   基本ライブラリの版の条件は、base 4.20 とする。
   前処理には、mimoid の `cpp.rs` を使う。
   `cpp.rs` に、初めの定義の組を渡せる `preprocess_with_defines` を足し、`cargo run --example cpp_with_defines` から呼ぶ。
   今の `preprocess` の動きは変えない。
   機械にある `cpp` の違いで、結果が変わらないようにするためである。
3. 前処理の後で、長い文書のコメントを除く。
   前に除くと、行末の `\\` が壊れる。
   版権の表示は残す。
   `{-# LANGUAGE CPP #-}` も除く。
   残すと、mimoid が前処理をもう一度行い、行末の `\\` が壊れる。
4. `scripts/containers.patch` を当てる。
5. 段ごとに、先に要る ADR が全て入った後、その段のモジュールを型検査する。

作ったファイルはコミットする。
ビルドのときには、取得も前処理もしない。
版を上げるときは、同じスクリプトを動かし、差分を見る。

手順の 5 で通らないモジュールがあれば、原因の機能を先に足す。
その機能が、一般のコードに要らないものなら、パッチで書き換える。
それでも通らないモジュールは、取り込まず、今の実装に関数を書き足す案に戻し、[仕様](../specifications.md)にそのことを書く。

`scripts/containers.patch` に入れてよい変更は、次のものだけである。

- `Lift`、`NFData`、`Data`、`Generic` のインスタンスと、融合の規則を除くこと。
- 先に要る ADR が無い間、5 節の表の名前とインスタンス（`Read`、`IsList` を含む）を除くこと。
  `Data.Graph` は、その間、取り込まずに今の実装を残す。
- GHC のときだけ有効になる分岐のうち、結果の遅延に関わるものと、`IntSet` の `lowestBitMask` と 64 ビットの数えかたを戻すこと。
- `Proxy#` を使う所を、`USE_MAGIC_PROXY` が無いときの分岐に変えること。
- 計測で遅いと分かった関数を、mimoid の組み込みの関数で書き直すこと。

`languages/haskell/lib/NOTICE` に、版、取り込んだファイル、変えた所、ライセンスの全文を書く。

### 2. 遅延と正格

`Data.Map` と `Data.Map.Lazy` は値を求めず、`Data.Map.Strict` は値を求める。
`IntMap` も同じである。
`Map` と `IntMap` の型は、遅延と正格で一つである。
`Functor` と `Traversable` のインスタンスは、どちらから使っても値を求めない。
鍵は、いつも求める。

今の `Data.Map` で値を先に求めることを当てにしたプログラムは、遅延の値をためてメモリを多く使うようになりうる。
GHC と同じ振る舞いである。

peg-runtime は `Data.Map.Strict` を使うので、今と変わらない。

### 3. 表現

- `Map` と `Set` は、今と同じ、重みで釣り合いを取る木である。
  木の形も containers と同じになる。
- `IntMap` と `IntSet` は、containers の、鍵のビットで分ける木にする。
  今の `Map Int` の `newtype` はやめる。
- `Seq` は、フィンガーツリーにする。

`union`、`difference`、`intersection` などは、木を分けて進む containers の方法になり、要素を一つずつ入れるより速い見込みである（推測）。

### 4. インスタンス

containers が持つもののうち、次を持つ。
`Eq`、`Ord`、`Show`、`Read`、`Semigroup`、`Monoid`、`Functor`、`Foldable`、`Traversable`、`Eq1` などの `Data.Functor.Classes` のクラス、`IsList`、`IsString`（`Seq`）、`Applicative`、`Monad`、`Alternative`、`MonadPlus`、`MonadFix`、`MonadZip` である。

`IsList` は [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の 13 節（`OverloadedLists`）の後に足す。

### 5. 名前

調査の表のモジュールの、公開の名前を全て持つ。
ただし、次のものは後で足す。

| 名前 | 理由 |
| --- | --- |
| `Set.intersections`、`Data.Graph` の `NECyclicSCC` とその関数、`Tree` の `Foldable1` | [ADR 0200](0200-add-nonempty-and-foldable1.md) の後 |
| `Read` と `Read1` のインスタンス | [ADR 0197](0197-complete-the-general-haskell-modules.md) の段 4 の後 |
| `NFData` のインスタンス | `Control.DeepSeq` を足す ADR の後 |
| `Data`、`Lift` のインスタンス | mimoid は、これらのクラスを持たない（[ADR 0221](0221-support-the-rest-of-ghc2021.md)） |

`Data.Graph` は、0200 までは今の実装を残す。
containers 0.7 の `SCC` が、`NonEmpty` を構築子に持つためである。

`Data.Map` の `insertWith'` のように、GHC で使うといつも型の誤りになる古い名前は、足さない。
mimoid でも、名前が無い誤りになる。
そのためだけに使う `Utils.Containers.Internal.TypeError` も、`DataKinds` が要るので取り込まない。

### 6. 演算子のパターンシノニム

[ADR 0136](0136-haskell-pattern-guards-pattern-synonyms-and-view-patterns.md) のパターンシノニムに、演算子の名前を持つものを足す。

- 型の注釈 `pattern (:<|) :: …`
- 中置の定義 `pattern x :<| xs <- …` と、`where` の中の `x :<| xs = …`
- 前に置く定義 `pattern (:<|) x xs <- …`
- バッククォートで挟んだ名前の、中置の定義
- 公開と import の一覧の `pattern (:<|)` と、`Seq (.., (:<|))` のような、型に付けた公開

使う側の優先順位は、`infixr` などの宣言に従う。
[ADR 0198](0198-complete-haskell-text-and-bytestring.md) の `Data.Text` の `:<` と `:>` も、この節を使う。

### 7. 例外の文面

`M.!`、`M.findMin`、`S.elemAt` などの文面は、containers のソースのとおりになる。
例外の型は `ErrorCall` で、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) に従って標準エラーに書く。

### 仕様書と、ほかの ADR

[仕様](../specifications.md)の、`Data.Map` と `Data.IntMap` の表現の行と、標準のライブラリのモジュールの一覧を直す。

この ADR を採択したら、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の「モジュールごとの作り」のうち、平衡木を自分で書き、表の関数だけを置くという決定を、この ADR が置き換える。

次の段に分け、段ごとに PR を分ける。

| 段 | 取り込むもの | 前に要るもの |
| ---: | --- | --- |
| 1 | `Data.Map` と `Data.Set` の全て、`Data.Containers.ListUtils` | 下の表のうち、0229 のほかの全て |
| 2 | 6 節と、`Data.Sequence`、`Data.Tree` | 段 1 |
| 3 | `Data.IntMap` と `Data.IntSet` の全て | 段 1、[ADR 0229](0229-lift-nested-join-points-in-cps-recursion.md) |
| 4 | `Read` のインスタンス、`Data.Graph`、`NonEmpty` を使う名前 | 段 1 と 2、0197 の段 4、0200 |

段 4 の三つは、要る ADR が揃った順に入れてよい。
段 3 までの間、`Data.IntMap.Strict` と `Data.IntSet` は今の実装を使い続ける。
今の `Data.IntMap.Strict` は、`Data.Map.Internal` の関数を呼び、その関数が値を求めることに頼っている。
段 1 で `Data.Map.Internal` は値を求めない版に替わるので、同じ段で、`Data.IntMap.Strict` の import を `Data.Map.Strict.Internal` に替える。

先に要るものは、次のとおりである。

| ADR | 使うもの |
| --- | --- |
| [ADR 0197](0197-complete-the-general-haskell-modules.md) の段 1 から 3 | `Data.Functor.Classes`、`Data.Foldable` と `Data.Semigroup` の残り、`Arg`、優先順位、前もって作る構文木 |
| [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) | `instance Foldable.Foldable Set` のような、修飾したクラスの名前 |
| [ADR 0221](0221-support-the-rest-of-ghc2021.md) の段 2b | クラスの文脈を持つ局所の型の注釈、`default ()` |
| [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) | `BangPatterns` の残り、`ScopedTypeVariables` |
| [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) | 遅延パターン、中置の構築子の宣言（`StrictPair`、`ViewL`、`ViewR` が使う）、普通の構築子を挟むパターン |
| [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) | `Word` と、`FiniteBits` の `countLeadingZeros`、`countTrailingZeros`。`IntMap` のビットの計算が使う |
| mimoid [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md)（採択済み、main に未マージ） | 使わない関数を出力から落とす |
| [ADR 0229](0229-lift-nested-join-points-in-cps-recursion.md) | 「型検査と実行」の `unknown join point` を直す。`IntMap` と `IntSet` だけが要る |

`NonEmpty` は、`Map`、`IntMap`、`IntSet`、`Seq` には要らない。
このため、段 1 から 3 は 0200 を待たない。

### emet への影響

emet は、Haskell の型を、`hs::Data::Map::Strict::Map` のように、公開するモジュールの名前で指す。
中では、定義したモジュールの名前を使う。

| 型 | 今の定義 | この ADR の後 |
| --- | --- | --- |
| `Map` | `Data.Map.Internal` | 同じ |
| `Set` | `Data.Set.Internal` | 同じ |
| `IntMap` | `Data.IntMap.Strict` の `newtype` | `Data.IntMap.Internal` の `data` |
| `IntSet` | `Data.IntSet` の `newtype` | `Data.IntSet.Internal` の `data` |
| `Seq` | `Data.Sequence` | `Data.Sequence.Internal` の `newtype` |

emet の側で、`Data.IntMap.Strict.IntMap` のような定義の名前を直に書いた所は無いかを、版を上げるときに確かめる。
コンパイルの時間は、0197 の段 2 の構文木を使うので、大きくは増えない見込みである（推測）。

[ADR 0198](0198-complete-haskell-text-and-bytestring.md) は、`:<` と `:>` のためだけに、この ADR の 6 節を要る。
この ADR は、0198 を要らない。
[ADR 0186](0186-erase-haskell-newtype-constructors.md) は、`Seq` の `Elem` のような `newtype` の包みを消し、速さに効く。
[ADR 0187](0187-call-local-haskell-functions-directly.md) は、`insert` の中の `go` のような局所の関数の呼び出しを速くする。
[ADR 0174](0174-keep-local-constructor-fields-alive.md) から [ADR 0177](0177-remove-extra-dup-from-call-cse.md)、[ADR 0181](0181-match-ghc-floating-point-functions.md)、[ADR 0184](0184-call-c-functions-from-haskell.md)、[ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md)、[ADR 0188](0188-make-haskell-rational-exact.md)、[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md)、[ADR 0222](0222-allocate-large-blocks-from-spans.md) とは、重なる決定が無い。

## 実装しないこと

- 版を選べるようにすること。
  containers 0.7 だけを持つ。
- unordered-containers の `HashMap` など、containers に無い型。
- GHC の融合の規則と、`ptrEq` による、変わらない部分木の共有。
  `ptrEq` は、前処理で、いつも `False` を返す形になる。
  結果は変わらず、メモリの使いかただけが変わる。

## 型とデータ構造

```haskell
-- languages/haskell/lib/Data/Map/Internal.hs (from containers 0.7)
type Size = Int
data Map k a = Bin !Size !k a !(Map k a) !(Map k a) | Tip
```

`HaskellInterface` の形は変えない。
`Map` の構築子のフィールドのうち、値は遅延のままで、今と同じである。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: `Data.Map` と `Data.IntMap` の関数は値を求めず、`Strict` の関数は、GHC が求める所で求める。
- I2: `valid` は、公開の関数で作った全ての `Map` と `Set` で `True` である。
- I3: 公開の関数の結果は、containers 0.7 と一致する。
- I4: 鍵が等しいときに残す鍵は、GHC と同じである。
- I5: `scripts/import-containers.sh` をもう一度動かすと、コミットしたファイルと同じものができる。
- I6: 表の形を持つモジュールを import しないプログラムの出力は、変わらない。
- I7: 演算子のパターンシノニムは、同じ中身の、文字の名前のパターンシノニムと、同じに働く。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Data.Map` の `insert 1 (error "v")` の `size` | `1` | I1 |
| `Data.Map.Strict` の同じもの | 例外 | I1 |
| `Data.Map.Strict` の `fmap` と `M.map` に、値で失敗する関数 | `1`、例外 | I1 |
| 自分の表を引く `M.fromList` | `832040` | I1 |
| 昇順、降順、無作為の順の挿入と削除を 1 万回 | `valid` が `True` | I2 |
| 空の表、一つの要素、同じ鍵の重なりを、二つの表を取る全ての関数に渡す | GHC と同じ | I3 |
| `IntMap` と `IntSet` に、負の鍵、`minBound`、`maxBound` | 昇順に並ぶ | I3 |
| `fromAscList` に、順でない入力 | GHC と同じ | I3 |
| `insert` と `insertWith` と `union` に、`==` で等しいが区別できる鍵 | GHC と同じ鍵 | I4 |
| `f (x :<\| xs)`、`x :<\| xs` の式、別のモジュールからの import | GHC と同じ | I7 |
| `Seq` の `index`、`splitAt`、`insertAt` に、範囲の外の番号 | GHC と同じ | I3 |

## 受けいれ条件

- A1: 39 本のプログラムのうち、その段までに取り込んだモジュールだけを使うものの出力が、GHC と一致する。
  段 4 の後で、39 本が全て一致する。
- A2: 5 節の名前のうち、その段までに取り込んだものについて、GHC の型を注釈にした参照が、型検査を通る。
- A3: A1 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A4: 10 万個の要素の `Map Int`、`IntMap`、`Set`、`Seq` で、挿入、検索、`union`、`foldl'` の CPU 時間を、それぞれを取り込む段の前後で記録する。
  `Map` の挿入と検索は、変更の前の 1.1 倍を超えない。
- A5: `Data.Map.Strict` を import する小さなプログラムのコンパイルの CPU 時間は、0197 の段 2 を入れる前の今の時間を超えない。
  使わない関数を落とした実行形式は、「速さと大きさ」の `insert` と `lookup` のプログラムで、0178 を入れた後の、段 1 の直前から 256 KiB を超えて増えない。
  この上限は、上の 160,144 バイトの差から決めた仮の値である。
  段 1 の PR で測り、超えるときは issue に記録する。
- A6: peg-runtime の既存の試験が通り、peg-runtime の計測が 5% を超えて遅くならない。

A4 から A6 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

39 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0199/programs.txt` にある。
`languages/haskell/tests/fixtures/containers/` に移し、GHC の出力を隣に置く。

`languages/haskell/tests/adr0199.rs` に、次の試験を置く。

- `adr0199_i1_lazy_and_strict_values`: 段 1 から、`Data.IntMap.Strict` の `insert 1 (error "v")` が例外になることも確かめる。
- `adr0199_i2_trees_stay_valid`
- `adr0199_i3_matches_containers`: 作った操作の列を、GHC の答えのファイルと比べる。
- `adr0199_i4_which_key_is_kept`
- `adr0199_i5_import_script_is_reproducible`: 取得が要るので、毎回の CI ではなく、手で動かす。
- `adr0199_i6_no_change_without_containers`
- `adr0199_i7_operator_pattern_synonyms`

## トレードオフ

### 取り込むか、書き足すか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| 前処理したソースを取り込む（この案） | スクリプトをもう一度動かす。約 1 万 3 千行が増える | GHC のために整えたアルゴリズムを使える。mimoid での速さは A4 で確かめる | BSD-3 の表示 |
| 今の実装に書き足す | 700 個近い名前を自分で書き、試験する | 今の速さを保てる | 無し |
| ビルドのときに取得する | リポジトリは小さい。取得の失敗で、ビルドが止まる | 同じ | BSD-3 の表示 |

[ADR 0198](0198-complete-haskell-text-and-bytestring.md) では、text と bytestring を取り込まない。
C の関数と GHC の配列の表現に頼り、mimoid の境界の表現と合わないためである。
containers は、C の関数も、GHC の表現も要らない。
このため、同じ比べかたで、答えが逆になる。

### 一般のコードに役立つか

`Data.Map` は 157 パッケージのうち 33、`Data.Set` は 19、`Data.Sequence` は 17 が使う。
遅延の `Data.Map` が正しくなることは、パッケージに限らず、教科書に載るようなプログラムにも効く。
`Merge` と `Tree` は、golem-layout には要らないが、取り込みでは費用が変わらない。

### `IntMap` を `Map Int` のままにする案

コードが減るが、`IntMap` を選ぶ理由である速さが得られない。
`Data.IntMap.Internal` の構築子を使うパッケージも読めない。

## 参考文献

- [containers 0.7](https://hackage.haskell.org/package/containers-0.7)
- [Data.Map.Internal のソース（containers 0.7）](https://hackage.haskell.org/package/containers-0.7/docs/src/Data.Map.Internal.html)
