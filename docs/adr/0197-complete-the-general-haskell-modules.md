# ADR 0197: Haskell の `Prelude`、`Data.List`、`Data.Char` などの一般のモジュールを GHC に合わせる

Status: superseded-pending [{"part":"「基本ライブラリの構文木を、前もって作る」（10 節）のうち、木の元にする文、`MIMOID_FFI` で文が変わるモジュールの二つ目の木、ソースのハッシュ、節の書きかた","by":["docs/adr/0257-build-haskell-library-trees-after-cpp.md"],"kind":"replace"}]

## 文脈

mimoid の Haskell の基本ライブラリは、peg-runtime と試験が使う関数だけを、必要になった順に足してきた。
そのため、`Data.List` の `isPrefixOf`、`Control.Monad` の `join`、`Prelude` の `cycle` のような、ごくふつうの関数が無い。
`Data.Char` は ASCII だけを調べるので、`toUpper 'é'` が `'é'` のままになる。

golem-layout を mimoid で通すには、`Data.List` の 10 個を始め、これらのモジュールの関数が要る。
文字列の [ADR 0198](0198-complete-haskell-text-and-bytestring.md) も、`Data.Text` の大文字と小文字の変換を `Data.Char` に頼る。

この ADR は、一般の Haskell のコードが使う、データ構造と入出力のほかのモジュールを、GHC 9.10.3 に合わせる。
golem-layout が使う名前だけに絞らず、同じ仕組みで足せる公開の名前を全て足す。
あわせて、比較で見つかった、結果が黙って変わる不具合を直す。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルドと、GHC 9.10.3（base 4.20.2.0）である。
コードの場所は、main `d38130c` のものである。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 無い名前

GHC の公開の名前と、mimoid のモジュールから使える名前を比べた。

| モジュール | GHC の名前 | 無い名前 | 使うパッケージ |
| --- | ---: | ---: | ---: |
| `Prelude` | 259 | 43 | 全て |
| `Control.Monad` | 44 | 33 | 92 |
| `Control.Applicative` | 28 | 8 | 91 |
| `Data.List` | 121 | 99 | 67 |
| `Data.Semigroup` | 36 | 17 | 67 |
| `Data.Char` | 65 | 14 | 65 |
| `Data.Monoid` | 25 | 4 | 64 |
| `Data.Maybe` | 12 | 3 | 61 |
| `Data.Foldable` | 38 | 13 | 50 |
| `Data.Traversable` | 13 | 6 | 32 |
| `Data.String` | 7 | 5 | 31 |
| `Control.Arrow` | 30 | 24 | 31 |
| `Text.Read` | 41 | 34 | 24 |
| `Data.Function` | 9 | 1 | 22 |
| `Data.Ord` | 16 | 1 | 17 |
| `Numeric` | 46 | 44 | 17 |
| `Data.Functor`、`Data.Tuple` | 8、8 | 1、3 | |

「使うパッケージ」は、golem の全体が固定する外部の 157 パッケージのうち、そのモジュールを import する数である。

次のモジュールは、モジュールごと無い。
括弧の数は、import するパッケージの数である。

- `Data.Functor.Compose`（21）、`Data.Functor.Product`（20）、`Data.Functor.Classes`（16）、`Data.Functor.Sum`（13）、`Data.Functor.Const`（4）
- `Control.Monad.Fix`（18）、`Control.Category`（15）、`Control.Monad.Zip`（6）
- `Data.Bifoldable`（11）、`Data.Bitraversable`（9）、`Data.Foldable1`（6）
- `Text.ParserCombinators.ReadP`（7）、`Text.ParserCombinators.ReadPrec`（5）、`Text.Read.Lex`（3）
- `Data.Bool`（4）、`Data.Eq`（3）、`Text.Show`（3）

`Data.List` の 99 個の中には、`map` や `length` のように、`Prelude` にはある名前も入る。
`import qualified Data.List as L` と書いて `L.map` を使うと、`unknown function 'L.map'` になる。

golem-layout から届く 86 個のモジュールは、`Data.List` の `\\`、`groupBy`、`isInfixOf`、`isPrefixOf`、`maximumBy`、`minimumBy`、`stripPrefix`、`tails`、`zip4`、`zip5`、`Control.Monad` の `join`、`replicateM`、`zipWithM_`、`Data.Char` の `isAsciiLower`、`isLetter`、`Data.Functor` の `unzip`、4 個の組の `Show` を使う。

### 結果の違い

一般の関数を使う小さなプログラムを 86 本作り、GHC と比べた。

| 結果 | 数 |
| --- | ---: |
| 出力が同じ | 23 |
| GHC では動き、mimoid ではコンパイルの誤りになる | 41 |
| 両方で動くが、結果が違う | 18 |
| 両方とも誤りになる（プログラムの書き誤り） | 3 |
| GHC では誤りになり、mimoid では動く | 1 |

結果が違う 18 本のうち 4 本は、`head []` などの失敗の文面と終了コードの違いで、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) が扱う。
残りは、次の違いである。

| 式 | GHC | mimoid | 原因 |
| --- | --- | --- | --- |
| `1 + 2 & (* 2)` | `6` | **`5`** | `Data/Function.hs` に `infixl 1 &` の宣言が無い |
| `take 2 (fst (span (> 0) [1 ..]))` | `[1,2]` | 終わらない | `span` が、残りの結果を `case` で先に求める（`Prelude.hs:1231`） |
| `take 1 (fst (break (> 5) (1 : undefined)))` | `[1]` | 終了コード 133 | 同じ |
| `take 2 (fst (partition even [1 ..]))` | `[2,4]` | 異常終了（終了コード -10） | `partition` が、組を先に求める（`Data/List.hs:29-32`） |
| `print (((+ 1) &&& (* 2)) 3)` | `(4,6)` | 終了コード 133 | インスタンスの `(f &&& g) b = …` を読めない（[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の 5 節） |
| `foldl' (\_ x -> x) undefined [1]` | 例外 | `1` | 最初の値を求めない |
| `toUpper 'é'`、`isAlpha 'あ'`、`isSpace '\12288'` | `'É'`、`True`、`True` | `'é'`、`False`、`False` | ASCII だけを調べる（`Data/Char.hs`） |
| `isPrint '\8203'` | `False` | `True` | 制御文字のほかを全て印字できるとする |
| `generalCategory 'é'` | `LowercaseLetter` | `OtherLetter` | 127 より上を一つにまとめる |
| `words "a\12288b"` | `["a","b"]` | `["a\12288b"]` | 空白を ASCII と 160 だけとする |
| `show "\DEL\SO\&H"` | `"\DEL\SO\&H"` | `"\127\14H"` | 制御文字の名前を使わない |
| `print (Down 1)` | `Down 1` | `Down {getDown = 1}` | 導いたインスタンスを使う |

コンパイルの誤りになるもののうち、名前が無いことのほかの原因は、次のとおりである。

- `forM_`、`foldM`、`mapM_`、`sequence_`、`concat` は、リストだけを受け取る（`Control/Monad.hs`、`Prelude.hs:1146-1151`）。
  `forM_ (Just 1) print` と、`Map` への `mapM_` は型の誤りになる。
- `replicateM_` は `Monad` を求める。
  GHC は `Applicative` だけを求める。
- `liftA2` は `Applicative` のメソッドでない。
  `instance Applicative F where liftA2 = …` は誤りになる。
- 4 個以上の組に、`Show` と `Bounded` が無い。
  GHC は 15 個まで持つ。
- 関数と、組の `Semigroup` と `Monoid` が無いものがある。
- `Read` のインスタンスが、組、`Maybe`、`Ordering` などに無い。
  `Read` の `deriving` は、`deriving Read for 'T' is not supported` になる。
  `deriving Read` は Haskell 2010 の機能で、少なくとも 45 個のパッケージが使う。

### 演算子の優先順位

`infixl` などの宣言は、プログラムの全体で一つの表に入る（`program.rs:994` の `collect_fixities`、`infer.rs:3407` の `Fixities are program-wide`）。
表の鍵は、モジュールの名前を外した演算子だけである（`types.rs:346` の `fixity_of`）。

このため、二つのモジュールが同じ記号を違う優先順位で定義すると、片方の式の値が黙って変わる。
モジュール `A` に `infixl 9 <+>`、`B` に `infixr 1 <+>` を書き、どちらも引き算とした。

| 式 | GHC | mimoid（`A` を先に渡す） | mimoid（`B` を先に渡す） |
| --- | --- | --- | --- |
| `10 A.<+> 3 A.<+> 2` | `5` | **`9`** | `5` |
| `10 B.<+> 3 B.<+> 2` | `9` | `9` | **`5`** |

結果が、コマンドに渡すファイルの順で変わる。

### 隠れていない補助の関数

`Prelude.hs` には、公開の一覧が無い（1512 行）。
`prim'` で始まるもののほかに、補助の関数 74 個が、利用者のプログラムからそのまま見える。
`main = print (listFoldr (+) 0 [1, 2])` は、GHC では名前が無い誤りで、mimoid では `3` を出す。
利用者が同じ名前を定義したときは、利用者の定義を使うので、結果は変わらない。

### Unicode の表

GHC 9.10.3 の `unicodeVersion` は 15.1.0 である。
GHC の答えを 1,114,112 個の全ての文字で書き出し、表の大きさを測った。

- `generalCategory`、`toUpper`、`toLower`、`toTitle`、`isUpperCase`、`isLowerCase` の答えの組は、211 種類である。
- 文字の番号を 32 個ずつの塊に分け、塊の番号の表も 32 個ずつに分けると、同じ塊は 603 個、番号の表は 67 個になり、全体で 25,760 バイトになる。
- `isUpper` は `UppercaseLetter` か `TitlecaseLetter`、`isLower` は `LowercaseLetter` と、全ての文字で一致した。
- `isUpperCase` は 120 文字、`isLowerCase` は 311 文字で、種別から決まる答えと違う。
- 空白は 22 文字だけである。

GHC の表のソースは、`GeneralCategory.hs` だけで 3,203,348 バイトある。
mimoid は、`"…"#` のリテラルを `readWord8OffAddr#` で読める。
`"a\0b\127z"#` の 5 バイトを読むと、`[97,0,98,127,122]` になった。

### コンパイルの時間

`main = print 1` を `--emit mcor` で書き出す CPU 時間は、1.9 秒から 2.2 秒だった。
構文の誤りがあるプログラムは、0.07 秒で終わる。
機械の負荷が高いときの値で、比べるためだけに使う。

コンパイラを `sample` で 1 ミリ秒ごとに調べ、時間の内訳を測った。

| プログラム | 標本の数 | ソースの読み込みと構文解析 | 型推論、下ろし、最適化など |
| --- | ---: | ---: | ---: |
| `main = print 1` | 2,195 | 2,109（96%） | 86（4%） |
| 今の `Data.Map.Strict` を使う | 3,163 | 2,917（92%） | 246（8%） |
| containers の `Data.Map.Strict` の写しを使う（2 ミリ秒ごと） | 3,190 | 3,038（95%） | 152（5%） |

どのプログラムでも、基本ライブラリのソースを、毎回初めから構文解析している（`program.rs:750-770`）。
`main = print 1` では、構文解析器の中が 1,921、その結果の JSON を木に戻す所が 161 だった。

このため、基本ライブラリに関数を足すと、使わないプログラムのコンパイルも遅くなる。
`Prelude.hs` は、公開の名前を全て持つので、特に効く。

基本ライブラリのソースは、全部で 6,342 行、186,516 バイトである。
`CPP` を使うものは無い。

構文木を小さな形式で書き出す試作をした。
空白とコメントを除いた節は 199,421 個で、libpeghs が返す JSON は 37,388,314 バイトになる。

| 値 | 大きさか時間 |
| --- | ---: |
| 下の「10」の形式の、83 個のモジュールの合計 | 776,462 バイト（ソースの 4.2 倍） |
| うち `Prelude` | 263,229 バイト |
| 合計を zlib で縮めたもの | 137,289 バイト |
| 全ての木を読み、文字列と行の番号を作り、ソースのハッシュを計算する時間 | 24 から 30 ミリ秒 |
| `Prelude` に関数を一つ足すごとに、Git の pack（ソースも含む）が増える量 | 609 から 1,573 バイト |
| 今の `mimoid-hs` | 7,649,264 バイト |

節の文字列は、全てソースの同じ区間と一致した。

型推論は、読み込んだモジュールの全ての関数の本体を調べ、全てを下ろす。
使わない関数を外すのは、下ろした後の `prune_unreachable_funcs` である（`crates/mimoid-ir/src/mcore/prune.rs:138`）。
`lower.rs:311` の `reachable_funcs` は、任意のホスト効果を残すかを決めるだけである。

### 標準入力

`Data.ByteString` の `hGetSome` は、標準入力から読める分だけを読む。
これを使って、`getLine` と、遅延して読む `getContents` を、利用者のモジュールとして試作した。
`GHC.IO` の `unIO` で、`IO` の動作を、値を求めるときまで遅らせた。
`hello`、`ab` を送り、2 秒後に `cde` を送ると、1 行ごとの結果が、入力の届いた順に出た。
GHC は、`getContents` の後の `getLine` に `<stdin>: hGetLine: illegal operation (handle is semi-closed)`、`readIO "x"` に `user error (Prelude.readIO: no parse)` を返す。
1 バイトずつ読む試作で、20 万バイトの処理に、CPU 時間で 3.0 秒（うち 2.3 秒がシステム）かかった。

### GHC のソース

| ソース | 行数（コメントを除く） |
| --- | ---: |
| `GHC/Internal/Data/OldList.hs` | 641 |
| `GHC/Internal/List.hs` | 585 |
| `GHC/Internal/Data/Foldable.hs` | 374 |
| `GHC/Internal/Data/Traversable.hs` | 168 |
| `GHC/Internal/Unicode.hs` | 163 |
| `GHC/Internal/Control/Monad.hs` | 118 |

`OldList.hs` は、`CPP`、`NoImplicitPrelude`、`MagicHash` を使い、融合の規則と `build`、`INLINE` の行を含めて 97 行が GHC の最適化のためのものである。
ライセンスは BSD-3 である。

## 実装すること

### 実装の段

次の段に分け、段ごとに PR を分ける。

| 段 | 内容 | 前に要るもの |
| ---: | --- | --- |
| 1 | 1 節。今ある演算子の、足りない優先順位の宣言も入れる | 無い |
| 2 | 10 節。基本ライブラリの構文木を、前もって作る | 無い |
| 3 | 2 節から 6 節、8 節、9 節、11 節。4 節の `readPrec` と `readListPrec`、5 節の `Read` のインスタンスを除く | 段 2、mimoid [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md)、[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) |
| 4 | 7 節と、段 3 で除いたもの | 段 3、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の 7 節 |

段 1 は、値が黙って変わる不具合を直すので、ほかの全てより先に入れる。
変えるのは優先順位の表だけで、名前もインスタンスも足さない。
段 1 の後に、単項の `-` を優先順位で解く [ADR 0233](0233-resolve-haskell-prefix-negation-by-fixity.md) が続く。
0233 は、段 2 以降を待たない。
段 2 は、段 3 で基本ライブラリが大きくなっても、コンパイルが遅くならないようにする。

### 1. 演算子の優先順位を定義ごとに持つ

優先順位の表の鍵を、演算子の名前から、定義そのものに変える。
トップレベルの演算子とクラスのメソッドの鍵は、定義したモジュールと名前の組である。
`let`、`where`、引数、パターンで束縛した演算子の鍵は、束縛ごとに違う番号である。
式とパターンの演算子は、名前を解決した先の定義の優先順位を使う。
`let` と `where` の中の `infixl` の宣言は、同じ組の束縛だけに効く。
クラスのメソッドの優先順位は、クラスの中と外のどちらの宣言でもよい。
宣言の無い演算子は `infixl 9` とする。

`standard_fixities` の組み込みの表は無くし、基本ライブラリのソースに宣言を書く。
基本ライブラリの全ての演算子と、バッククォートで使う関数の優先順位を、GHC と同じにする。

違う優先順位の演算子を並べられないとき（`a == b == c` など）は、今と同じ扱いとする。

### 2. `Prelude` の公開の一覧

`Prelude.hs` に、GHC の `Prelude` の公開の名前の一覧を書く。
一覧は、利用者のモジュールから import するときだけ効く。
基本ライブラリのモジュールは、今と同じく、一覧に無い名前も使える。
フロントエンドが、名前で直に参照するもの（`Prelude.Int` など）は変えない。

ほかの基本ライブラリのモジュールも、GHC の公開の名前のほかを公開しない。
今の余分な名前を使うプログラムは、`unknown function` になる。

### 3. 遅延と正格を GHC に合わせる

`span`、`break`、`partition` は、先頭の結果を、残りを求めずに返す。
組の残りは、`let` のパターンか [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の `~` で受ける。
`foldl'` は、最初の値も求める。

新しく足す関数も、引数をどこまで求めるかを GHC に合わせる。
特に、`transpose`、`inits`、`tails`、`groupBy`、`mapAccumL`、`zipWith3`、`cycle`、`permutations`、`subsequences`、`scanl` は、無限のリストで先頭から取り出せる。

### 4. `Foldable`、`Traversable`、`Applicative` の一般化

`Prelude`、`Control.Monad`、`Data.List`、`Data.Foldable` の同じ名前は、同じ一つの関数とする。
`import` の組み合わせで曖昧にならないためである。

| 関数 | 今の型 | 直した型 |
| --- | --- | --- |
| `mapM_`、`forM_` | `Monad m => (a -> m b) -> [a] -> m ()` | `(Foldable t, Monad m) => (a -> m b) -> t a -> m ()` |
| `sequence_`、`foldM`、`foldM_`、`msum` | リストだけ | `Foldable t` |
| `forM`、`mapM`、`sequence` | リストだけのものがある | `(Traversable t, Monad m)` |
| `concat`、`concatMap`、`and`、`or`、`any`、`all`、`notElem` | `Prelude` ではリストだけ | `Foldable t` |
| `replicateM`、`replicateM_`、`filterM`、`zipWithM`、`zipWithM_` | `Monad` か、無い | `Applicative` |

クラスには、GHC と同じ次のメソッドを足す。

- `Applicative` に `liftA2`。
  `<*>` と `liftA2` は、互いを使う既定の定義を持つ。
- `Foldable` に `foldMap'`、`foldr'`、`foldr1`、`foldl1`
- `Semigroup` に `stimes`
- `Monoid` に `mconcat`
- `Read` に `readPrec`、`readListPrec`

`Semigroup` の `sconcat` は、`NonEmpty` を受け取るので、[ADR 0200](0200-add-nonempty-and-foldable1.md) で足す。

### 5. インスタンス

GHC の同じモジュールが持つインスタンスのうち、次を足す。

- 組: `Eq`、`Ord`、`Show`、`Read`、`Bounded` を 15 個まで。
  `Semigroup` と `Monoid` を 5 個まで。
  `Functor`、`Foldable`、`Traversable`、`Applicative`、`Monad` を、GHC と同じ個数まで。
- 関数: `Semigroup`、`Monoid`、`Functor`、`Applicative`、`Monad`、`MonadFix`
- `Read`: `()`、組、`Maybe`、`Either`、`Ordering`、`Char` と `String`、`Word` など、`Show` を持つ基本の型
- `Data.Monoid`、`Data.Semigroup`、`Data.Functor.*`、`Data.Ord` の型: GHC と同じクラス
- `Down` の `Show` と `Read`: `Down 1` の形

インスタンスは、GHC と同じモジュールを import したときに見えるようにする。

### 6. `Data.Char` と文字の表示

Unicode 15.1.0 の表を、`GHC.Unicode.Tables` という内部のモジュールに置く。
表は `"…"#` のリテラル三つで、文字の番号から、211 種類の記録の番号を引く二段の表と、記録の表である。
記録は、種別、大文字と小文字と題字への差、`isUpperCase`、`isLowerCase` を持つ。

- 表を引く前に、番号が 0 から 1,114,111 の中にあるかを調べ、外なら `NotAssigned` とする。
  今の `chr (-1)` は、番号 -1 の `Char` を作れるためである。
  [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) を実装した後は、外の番号は現れないので、この検査を外してよい。
- 番号 127 までは、表を引かずに答える。
- `isSpace` と、`Prelude` の `words` は、表を使わず、22 個の空白を比べて決める。
  `print` や `words` だけを使うプログラムに、表を入れないためである。
- `Prelude` の `lex` は、表を使う。
  `lex "\955x y"` が `"\955x"` を一語と読むように、ASCII の外の英字を見分けるためである。
  このため、`lex` を通る `read` を使うプログラムは、表を含む。
- 全ての述語と `generalCategory`、`toUpper`、`toLower`、`toTitle` は、GHC と全ての文字で一致させる。
  `toUpper` は 1 文字から 1 文字への変換で、`'ß'` は変わらない。

表は、`scripts/gen-haskell-unicode.py` が、Unicode 15.1.0 の `UnicodeData.txt` と `DerivedCoreProperties.txt` から作る。
入力のファイルは、版と SHA-256 を固定して取得する。
作った表はコミットし、ビルドのときには取得しない。

`show` は、`Char` と `String` の制御文字を、GHC と同じ名前（`\DEL`、`\SO` など）で書く。
`\SO` の後に `H` が続けば `\SO\&H`、数字の書き方の後に数字が続けば `\200\&1` とする。
`showLitChar`、`lexLitChar`、`readLitChar` を足す。

### 7. `Read` と `Text.Read`

`Text.ParserCombinators.ReadP`、`Text.ParserCombinators.ReadPrec`、`Text.Read.Lex` を足し、`Read` の既定の定義を GHC と同じ互いの呼び合いにする。
`readsPrec` だけ、`readPrec` だけのどちらのインスタンスも動く。

`Int`、`Double`、`Float` などの数は、`ReadPrec` を通らない今の速い読み取りを残す。
その字句は、[ADR 0181](0181-match-ghc-floating-point-functions.md) と [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) に従う。

`deriving Read` を足す。
普通の構築子、レコード、中置の構築子の全てを、GHC の導くインスタンスと同じ形で読む。
`StandaloneDeriving` でも使える。

`ReadP` は、`RankNTypes` を使う。
`Read` の `readPrec` と `readListPrec` のメソッドと、5 節の `Read` のインスタンスも、この節と一緒に足す。
段 3 までは、今の `readsPrec` と `readList` だけのクラスを使う。

### 8. モジュールと名前

調査の「無い名前」の表と一覧のモジュールに、GHC の公開の名前を全て足す。
ただし、次の名前は、ほかの ADR が足す。

| 名前 | 行き先 |
| --- | --- |
| `readFile`、`writeFile`、`appendFile` | [ADR 0196](0196-write-haskell-handles-to-their-own-files.md) |
| `IOError`、`ioError`、`userError`、`errorWithoutStackTrace` | [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) |
| `RealFrac` とそのメソッド、`^^`、`readFloat`、`readSigned`、`fromRat` | [ADR 0188](0188-make-haskell-rational-exact.md) |
| `atan2`、`decodeFloat` など `RealFloat` のメソッド、`showFFloat` など小数の表示 | [ADR 0181](0181-match-ghc-floating-point-functions.md) |
| 型の等しさ `~` | [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の 10 節 |
| `sconcat`、`Data.Foldable1` のように `NonEmpty` を使う名前 | [ADR 0200](0200-add-nonempty-and-foldable1.md) |

それらの ADR が、この ADR より後に実装されるときは、その名前だけを後で足す。

`Data.Functor.Classes` のクラスは、GHC では `(forall a. Eq a => Eq (f a)) => Eq1 f` のような上位のクラスを持つ。
mimoid は `QuantifiedConstraints` を持たないので、上位のクラスを付けない。
このため、`Eq1 f` だけから `f a` の `==` を使う関数は、誤りになる。

### 9. ソースの取り込みかた

関数の本体は、base 4.20.2.0 のソースから、関数ごとに写して使う。
融合の規則、`build`、`CPP`、`MagicHash` のための行は写さず、Haskell 2010 の範囲に直す。
並べ替え、`permutations`、`transpose` のように、計算の順と結果の順が決まっているものは、式を変えない。

`languages/haskell/lib/NOTICE` に、写した元の版、ファイル、BSD-3 の全文と、Unicode の表のライセンスを書く。

基本ライブラリは、`include_str!` で `mimoid-hs` に埋め込まれる（`program.rs:204`）。
BSD-3 は、バイナリの配布にも表示を求める。
このため、`NOTICE` を、配布物の `licenses/mimoid-hs-base.NOTICE` に入れる。
`scripts/package-compilers.sh` が写し、`scripts/check-compiler-archive.sh` が、あることを確かめる。
[ADR 0198](0198-complete-haskell-text-and-bytestring.md) と [ADR 0199](0199-complete-haskell-containers.md) が写すソースの表示も、同じ `NOTICE` に書く。

### 10. 基本ライブラリの構文木を、前もって作る

基本ライブラリのモジュールごとに、構文木のファイルを作り、ソースの隣に置いてコミットする。
`lib/Data/List.hs` の木は、`lib/Data/List.cst` である。
`mimoid-hs` は、ソースと同じく、木も `include_bytes!` で埋め込む。

木は、インスタンスを導く前のものとする。
導くインスタンスの文脈は、[ADR 0221](0221-support-the-rest-of-ghc2021.md) により、型推論で決まるためである。
インスタンスの導出は、今と同じく、木を読んだ後に行う。
今の導出は、インスタンスのソースを文字列で作り、構文解析器で読む。
この部分は変えないので、`deriving` を持つ基本ライブラリのモジュールでは、導いたインスタンスを読むときに構文解析器を呼ぶ。

ファイルの先頭に、次の五つを書く。

| 項目 | 決めかた |
| --- | --- |
| 形式の版 | 形式を変えたら上げる定数 |
| 書き出すコードの版 | 木に残す節や、除く節を変えたら上げる定数 |
| libpeghs の版 | `languages/common/link.rs` が固定するコミットの番号 |
| ソースのハッシュ | `.hs` の中身 |
| 文法のハッシュ | `Haskell.hpeg` の中身 |

コンパイルのときは、五つが全て今の値と同じなら、木を読む。
一つでも違うか、途中で切れているときは、ソースを構文解析する。
開発の途中でソースや文法だけを直しても、結果は正しく、遅くなるだけである。
`peghs_version` は、どのコミットでも `peghs 0.1.0.0` を返しうるので、版には使わない。

木を作る命令は、`cargo run --example gen_base_trees` とする。
作り直した木がコミットしたものと同じかを、毎回の CI の試験で確かめる。

形式は、先頭、規則の名前の表、前順に並べた節である。
規則の名前の表は、文法に出る順とし、ソースを直しても変わらないようにする。
空白とコメントの節は、今の読み取りと同じく除く。

節は、次の数を、7 ビットずつの可変長の整数で並べる。

1. 規則の番号を 4 倍し、文字列の節なら 1、名札があれば 2 を足したもの。
   名札があれば、その長さと文字列が続く。
2. 前の節の終わり（最初の子なら、親の始まり）からの位置の差。
3. 長さ。
4. 文字列の節でなければ、子の数。

位置を差で持つので、ソースの途中を直しても、後の節は変わらず、Git に積もる分が小さい。
節の文字列は、ソースの同じ区間から取る。
一致しない節があれば、木を作る命令が誤りにする。
行と列は、ソースの改行の位置から求める。

基本ライブラリでは `CPP` を使わない。
対象ごとに木が変わらないようにするためである。

利用者のモジュールは、今と同じく構文解析する。
emet は、自分の構文解析器を渡して、次の二つの入口を呼ぶ。

- `compile_program_with_parser_and_options`
- `compile_base_library_module_with_parser_and_options`

どちらでも、基本ライブラリのモジュールは木から読み、そのソースには、渡された構文解析器を呼ばない。
導いたインスタンスを読むときは、渡された構文解析器を呼ぶ。
木が今の値と合わないときは、渡された構文解析器でソースを読む。
このため、emet の取り込みも同じだけ速くなる見込みである（推測）。

### 11. 標準入出力の `Prelude` の関数

[ADR 0196](0196-write-haskell-handles-to-their-own-files.md) は、`getLine` を後の ADR に残し、`getContents` と `interact` を実装しない。
`getChar`、`putChar`、`readIO`、`readLn` には触れていない。
どれも Haskell 2010 の `Prelude` の関数なので、この ADR で足す。

- `putChar c` は、`putStr [c]` と同じにする。
- `getChar` と `getLine` は、`hGetSome` で 1 バイトずつ読む。
  先に読みすぎると、後の `Data.ByteString` の読み取りが、その分を失うためである。
- `getContents` は、最大 4,096 バイトずつ、求められたときに読む。
  入力が届けば、最後まで待たずに、届いた分を返す。
  呼んだ後に、ほかの関数で標準入力を読むと、`illegal operation (handle is semi-closed)` の `IOException` にする。
- `interact f` は、`getContents >>= putStr . f` とする。
- `readIO` と `readLn` は、読めないときに、GHC と同じ文面の `IOException` を投げる。
- 終わりでの `getChar` と `getLine` は、`end of file` の `IOException` を投げる。
  `System.IO.Error` に、`isEOFError` を足す。

文字は UTF-8 で読む。
不正なバイトがあれば、`invalid argument (cannot decode byte sequence starting from 255)` のような `IOException` を投げる。
0196 を実装した後は、`stdin` の `Handle` の符号に従い、同じ関数を `hGetChar`、`hGetLine`、`hGetContents` としても使える。
0196 の決定は変えない。

### 仕様書

[仕様](../specifications.md)の基本ライブラリの節で、次を直す。

- 標準のライブラリのモジュールの一覧と、公開の名前の決まり。
- 優先順位を、定義ごとに持つこと。
- `Data.Char` の Unicode の版。

### ほかの ADR との関係

- [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) を先に実装する。
  `Control.Arrow` の不具合は 0223 が直し、この ADR は名前を足す。
- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) が先に入っていれば、11 節の失敗は、その型と文面に従う。
  後なら、今の `IOException` を使い、0190 の実装で直す。
- mimoid [ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md)（採択済み、main に未マージ）は、使わない基本ライブラリの関数を、下ろした後に落とす。
  この ADR が足す名前が出力に残らないようにするのは、0178 である。
  段 3 より先に、0178 が main に入っていることを要る。
- [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) は、クラスを定義したモジュールで区別する。
  1 節は、同じ考えを演算子の優先順位に当てはめる。
- [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md)、[ADR 0174](0174-keep-local-constructor-fields-alive.md)、[ADR 0176](0176-split-thunks-only-on-captured-children.md)、[ADR 0177](0177-remove-extra-dup-from-call-cse.md)、[ADR 0184](0184-call-c-functions-from-haskell.md) から [ADR 0187](0187-call-local-haskell-functions-directly.md)、[ADR 0222](0222-allocate-large-blocks-from-spans.md) とは、重なる決定が無い。
- [ADR 0221](0221-support-the-rest-of-ghc2021.md) は、導くインスタンスの文脈を型推論で決める。
  10 節の木は導出の前のものなので、どちらを先に実装してもよい。
- 文字列の型は [ADR 0198](0198-complete-haskell-text-and-bytestring.md)、`Map` と `Set` は [ADR 0199](0199-complete-haskell-containers.md) で扱う。

## 実装しないこと

- `Data.List.NonEmpty` と `Data.Foldable1`。
  [ADR 0200](0200-add-nonempty-and-foldable1.md) で足す。
- `GHC.Base`、`GHC.List`、`GHC.Show`、`GHC.Read` などの GHC の内部のモジュール。
- `Data.Complex`、`Data.Fixed`、`Data.Version`、`Data.Functor.Contravariant`。
  同じ仕組みで足せるが、golem-layout には要らず、量を抑えるために分ける。
- `Generic`、`Data`、`Typeable` のインスタンス。
- GHC の融合の規則。
- 部分関数の警告（`head` の `-Wx-partial`）。

## 型とデータ構造

```rust
// languages/haskell/src/types.rs
/// The definition that an operator resolves to.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum FixityKey {
    /// The defining module and the unqualified name.
    Global(String, String),
    /// A local binding, by the number of the binding.
    Local(u32),
}
pub type Fixities = BTreeMap<FixityKey, (u8, Assoc)>;
```

```haskell
-- languages/haskell/lib/GHC/Unicode/Tables.hs (generated)
module GHC.Unicode.Tables (charRecord, recordCategory, recordUpper, recordLower, recordTitle, recordFlags) where

-- | The number of the record of a character: 0 to 210.
charRecord :: Int -> Int
recordCategory, recordUpper, recordLower, recordTitle, recordFlags :: Int -> Int
```

```haskell
class Functor f => Applicative f where
  pure :: a -> f a
  (<*>) :: f (a -> b) -> f a -> f b
  liftA2 :: (a -> b -> c) -> f a -> f b -> f c
  (*>) :: f a -> f b -> f b
  (<*) :: f a -> f b -> f a

class Read a where
  readsPrec :: Int -> ReadS a
  readList :: ReadS [a]
  readPrec :: ReadPrec a
  readListPrec :: ReadPrec [a]
```

`HaskellInterface` の形は変えない。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 演算子の優先順位は、その演算子の定義だけで決まり、ほかのモジュールと、ファイルを渡す順では変わらない。
- I2: 基本ライブラリの演算子の優先順位は、GHC と同じである。
- I3: 利用者のモジュールから見える基本ライブラリの名前は、GHC の同じモジュールの公開の名前に含まれる。
- I4: 足した関数は、引数を GHC より多くも少なくも求めない。
- I5: 二つのモジュールが公開する同じ名前が、GHC で同じ実体なら、mimoid でも同じ実体である。
- I6: `Data.Char` の関数は、全ての文字で GHC と一致する。
- I7: `read (show x)` は、`Show` と `Read` を導いた型の、有限の値で `x` に等しい。
- I8: `Data.Char` の述語にも `lex` にも届かないプログラムは、Unicode の表を含まない。
- I9: 4 節の関数は、GHC の型で使える全ての `Foldable`、`Traversable`、`Applicative` の型で動く。
- I10: 前もって作った木から読んだ結果は、ソースを構文解析した結果と同じである。
- I11: `getContents` は、求められた分より先の入力を待たない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `A` と `B` の `<+>` の例を、二つの順で渡す | `5` と `9` | I1 |
| `let infixr 0 +++; (+++) = (-) in 5 +++ 3 +++ 1` | `3` | I1 |
| トップレベルが `infixl 6 +++`、`let` の中が `infixr 5 +++` の引き算で、`10 +++ 3 +++ 1` | 外は `6`、`let` の中は `8` | I1 |
| `1 + 2 & (* 2)` | `6` | I2 |
| GHC の `:info` で得た、全ての公開の演算子の優先順位 | 一致 | I2 |
| `listFoldr (+) 0 [1, 2]` | 名前が無い誤り | I3 |
| `take 2 (fst (span (> 0) [1 ..]))`、`break`、`partition` | GHC と同じ | I4 |
| `foldl' (\_ x -> x) undefined [1]` | 例外 | I4 |
| `take 3 (map head (transpose [[1 ..], [2 ..]]))` のような無限の入力 | GHC と同じ | I4 |
| `import Data.List` と `import Data.Foldable` の両方がある `foldl'`、`all` | 曖昧でない | I5 |
| `forM_ (Just 1) print`、`Applicative` だけの型の `replicateM_` | 動く | I9 |
| 0 から 1,114,111 の全ての文字に、`Data.Char` の全ての関数 | GHC と同じ | I6 |
| `show "\DEL\SO\&H\200\&1"` | GHC と同じ | I7 |
| `data T = A \| B Int \| C { x :: Int }` に負の数、入れ子、レコード | 元の値 | I7 |
| `main = print 1` の mcor | 表が無い | I8 |
| `main = print (read "1" + 1)`、`isAlpha` を使うプログラムの mcor | 表がある | I8 |
| `isAlpha (chr (-1))`（0190 の前） | `False` | I6 |
| 1 行ごとに待つ入力への `interact (unlines . map reverse . lines)` | 1 行ごとに出る | I11 |
| 空の入力の `getLine`、最後の改行が無い入力 | `isEOFError` の例外、最後の行 | I11 |
| 全ての基本ライブラリのモジュールの、木とソース | 同じ構文木 | I10 |
| 先頭の五つの項目を一つずつ変えた木、途中で切れた木 | ソースから読み、同じ mcor | I10 |
| emet の二つの入口に、呼ばれた数を数える構文解析器を渡す | 基本ライブラリのソースでは 0 回（導いたインスタンスは数えない） | I10 |

## 受けいれ条件

- A1: 86 本のプログラムのうち、GHC が受け付けるものの出力が、GHC と一致する。
  0181、0188、0190、0196、[ADR 0200](0200-add-nonempty-and-foldable1.md) に移した名前を使うものは、その ADR の後で確かめる。
- A2: 「実装すること」の 8 節の全ての名前について、GHC の型を注釈にした参照が、mimoid で型検査を通る。
- A3: A1 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A4: `main = print 1` の mcor は、0178 を入れた後で、段 3 の前から 5% を超えて増えない。
  コンパイルの CPU 時間は、段 2 の後で今の 0.5 倍以下、段 4 の後でも今を超えない。
  この時間は、導いたインスタンスを読む時間を含む。
- A5: 100 万個のリストへの `mapM_`、`span`、`sort`、`foldl'` の CPU 時間を、変更の前後で記録する。
  `mapM_` と `sort` は 10% を超えて遅くならない。
- A6: peg-runtime の既存の試験が通る。
- A7: 配布物の `licenses/` に `NOTICE` があることを、`scripts/check-compiler-archive.sh` が確かめる。
- A8: 段 2 の後で、`.cst` の合計は、基本ライブラリのソースの 5 倍を超えない。
  `mimoid-hs` は、段 2 の前後で 1 MiB を超えて増えない。

A4 と A5 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

86 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0197/programs.txt` にある。
`languages/haskell/tests/fixtures/base/` に移し、GHC の出力を隣に置く。

`languages/haskell/tests/adr0197.rs` に、次の試験を置く。

- `adr0197_i1_fixities_are_per_definition`: ファイルの順を入れ替えて比べる。
- `adr0197_i2_library_fixities_match_ghc`: GHC から書き出した表と比べる。
- `adr0197_i3_only_public_names_are_visible`: 公開の名前の表と、モジュールごとに比べる。
- `adr0197_i4_laziness`: 引数の各部分に `undefined` を置き、求めるかを GHC の答えと比べる。
- `adr0197_i5_same_entities`: モジュールの組を import し、同じ名前を使う。
- `adr0197_i6_every_character`: 全ての文字の答えのハッシュを、GHC のものと比べる。
- `adr0197_i7_read_show_round_trip`: 型を作って確かめる。
- `adr0197_i8_no_table_without_data_char`
- `adr0197_i9_generalised_functions`: `Maybe`、組、`Map`、利用者の型で、4 節の関数を使う。
- `adr0197_i10_trees_match_the_sources`: 全てのモジュールの木を作り直して比べる。
  壊した木を渡し、ソースから読むことも確かめる。
- `adr0197_i11_lazy_stdin`: 子のプロセスに、間を空けて入力を渡す。

GHC の答えは、試験のときに GHC を呼ばず、コミットしたファイルから読む。

## トレードオフ

### GHC のソースをそのまま埋め込むか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| base のファイルをそのまま埋め込む | `GHC.Internal` の多数のモジュール、`CPP`、組み込みの関数、起動の順の仕組みが要る | 融合の規則が無いと、`build` を通る分だけ遅くなる見込み（推測） | BSD-3 の表示 |
| 関数ごとに写す（この案） | 版を上げるときに、写した関数を見直す | 今の `Prelude` と同じ形になる | BSD-3 の表示 |
| 全て自分で書く | 計算の順と遅延の違いを、自分で見つける必要がある | 同じ | 無し |

全て自分で書いた今の `span` と `partition` が、遅延の点で GHC と違っていた。
写すほうが、違いが入りにくい。

### 一般のコードに役立つか

足す名前の大半は、golem-layout が使わない。
しかし、`Control.Monad` は 157 パッケージのうち 92、`Data.List` は 67 が使う。
golem-layout が使う名前だけを足せば小さく済むが、ほかのプログラムで同じ不足が続く。
このため、モジュールを単位にして揃える。

### Unicode の表の持ち方

Rust の標準ライブラリの `char` の関数を実行時の部品から呼ぶ案もある。
表を持たずに済むが、Unicode の版が Rust の版で変わり、GHC と一致しなくなる。
範囲の並びを二分探索する案は、種別だけで 4,009 個の範囲があり、1 文字ごとに 12 回ほどの比較が要る。
二段の表は、25,760 バイトで、3 回の読み取りで済む。

### `span` を遅延にする費用

`span` を遅延にすると、要素ごとに遅延の値を作るので、全て使うプログラムは遅くなる見込みである（推測）。
今の `span` は、長い一致で再帰が深くなり、無限のリストで終わらない。
値が正しいことを優先し、費用を A5 で記録する。

### コンパイルを速くする方法

| 案 | 減る見込みの時間 | 費用 |
| --- | --- | --- |
| 構文木を前もって作る（この案） | `main = print 1` の標本の 9 割 | 木のファイルと、作り直しの確かめ |
| 使わない本体を型推論しない | 標本の 1 割より小さい | インスタンス、既定のメソッド、フロントエンドが名前で参照する関数を、全てたどる処理 |
| 型推論の結果も前もって作る | 上の二つの和 | 型とインスタンスの表の形式と、版の管理 |
| 構文解析器を速くする | 測っていない | 利用者のソースにも効くが、別のリポジトリの仕事になる |

使われる本体と辞書だけを調べる案は、始めに考えていたが、測ると型推論の割合が小さかった。
木を埋め込めば、残る時間は型推論と木の読み込みになる。
足りなければ、後の ADR で、型推論の結果も前もって作る。

木をコミットする代わりに、ビルドのときに作る案もある。
リポジトリに木を置かずに済むが、積もる分は、`Prelude` の一度の変更で 2 KB より小さい。
しかし、emet は構文解析器の無い設定で `mimoid-hs` をビルドするので、その場で作れない。

### 余分な名前を隠すこと

隠すと、今の `listFoldr` などを使うプログラムは動かなくなる。
GHC では元から動かないので、GHC と合わせるほうを取る。

## 参考文献

- [Haskell 2010 Language Report](https://www.haskell.org/onlinereport/haskell2010/) の 4.4.2 節（優先順位の宣言）、9 章（`Prelude`）、11 章（導くインスタンス）
- [base 4.20.2.0](https://hackage.haskell.org/package/base-4.20.2.0)
- [ghc-internal 9.1003.0](https://hackage.haskell.org/package/ghc-internal-9.1003.0)
- [Unicode 15.1.0 Character Database](https://www.unicode.org/Public/15.1.0/ucd/)
- [Unicode License v3](https://www.unicode.org/license.txt)
