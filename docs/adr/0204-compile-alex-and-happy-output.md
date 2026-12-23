# ADR 0204: alex と happy が作る Haskell のファイルを、そのまま通す

Status: accepted-pending

## 文脈

alex と happy は、字句解析器と構文解析器を作る道具である。
どちらも `.x` や `.y` のファイルから、Haskell のファイルを一つ作る。
Haskell で言語の処理系や設定ファイルの読み取りを書くときに、広く使われる。

golem-layout が使う toml-parser は、字句解析器を alex で、構文解析器を happy で作る。
今の mimoid は、その生成物を、構文の段で誤りにする。

生成物が使う機能の多くは、ほかの ADR が足す。
この ADR は、どの ADR も扱っていない残りを足す。
残りは、明示の波括弧の中の字下げ、`CPP` のマクロの引数、`MagicHash` の負の数とバイト列、`GHC.Exts` の演算である。
どれも、生成物だけの機能ではない。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルド、GHC 9.10.3、alex 3.5.4.2、happy 2.2 である。
コードの場所は、main `d38130c` の `languages/haskell/` の中のものである。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 生成物の形

toml-parser の字句解析器と構文解析器から、cabal が使う指定と、指定の無い形の、両方の生成物を作った。
cabal は、GHC のときに alex へ `-g`、happy へ `-agc` を渡す。

| 指定 | 表の持ちかた |
| --- | --- |
| `alex -g`、`happy -agc` | `"…"#` のバイト列。`indexInt16OffAddr#` などで引く |
| `alex`、`happy -a` | 一番上に置いた `Array Int Int`。`listArray` で作る |

golem の全体が固定する外部の 157 パッケージのうち、`.x` か `.y` を持つのは toml-parser だけである。
alex と happy を使うパッケージの多くは、処理系の側にあるためと見られる（推測）。

### 小さな生成物を動かした結果

`let`、四則、数、変数を持つ計算機を自分で書き、alex と happy に通した。
生成物を、下の表の書きかただけを書き換え、無い関数を仮のもので補うと、`-g` の版も、指定の無い版も、GHC と同じ出力になった。
足りないものは、この計算機の生成物では、次の節の表と、「段」に挙げるほかの ADR で尽きている。
書き換えの道具と、仮の関数は、`.wip/mimoid-0204/` の `fix.py`、`Exts0.hs`、`Arr0.hs` にある。

toml-parser の生成物は、型検査まで進めていない。
ほかの ADR が足すモジュールを、多く使うためである。

### この ADR が足すもの

| 機能 | 例 | 今の結果 |
| --- | --- | --- |
| 波括弧の中で、続きの行が項目より左にある | `case x of { v ->` の次の行に、字下げの浅い本体 | 構文の誤り |
| 関数の形のマクロの引数に、文字列か文字のリテラル | `TRACE("a")` | マクロを展開しない |
| 関数の形のマクロの呼び出しが、行をまたぐ | `ADD(1,` の次の行に `2)` | 同じ |
| 式の `-1#` | `_ -> -1#`、`g -1#` | 型の誤り。`3# +# -1#` と `(-1#)` は動く |
| パターンの `(-1#)` | `f (-1#) = …` | `no instance for 'Num Int#'`。括弧の無い `f -1# = …` は動く |
| `"…"#` の中の、128 から 255 の文字 | `"\xff\x80"#` | UTF-8 の 2 バイトになり、読む値が GHC と違う |
| `Int#` を持つ型の `deriving Show` | `data A = S Int# deriving Show` | `no instance for 'Show Int#'` |
| `GHC.Exts` の演算 | `tagToEnum#`、`negateInt#`、`indexInt16OffAddr#` | 名前が無い |
| `GHC.Err`、`GHC.Num` | happy の生成物が import する | モジュールが無い |

波括弧の中の字下げは、Haskell 2010 の決まりに反する。
明示の波括弧の中では、字下げは意味を持たない（Haskell 2010 の 10.3 節）。
array の `Data.Array.Base` と、base の `GHC.Arr` も、同じ書きかたのために構文の誤りになる。

`cpp.rs` は、行を `"` と注釈で区切ってから、区切りごとに展開する（`src/cpp.rs:527-546`）。
マクロの呼び出しは、区切りの中だけで読む（`src/cpp.rs:664`）。
そのため、引数の途中に `"` か行の終わりがあると、呼び出しと見なさない。

GHC 9.10.3 の前処理の動きは、次のとおりである。
macOS の GHC が使う前処理の結果で、Linux では確かめていない。

| 入力（`#define FST(x,y) x`） | GHC |
| --- | --- |
| `FST("a,b","c")`、`FST("a)b","c")` | `"a,b"`、`"a)b"`。リテラルの中の `,` と `)` は区切りでない |
| `FST(','  , 1)` | `','` |
| `FST((1,2), 3)` | `(1,2)`。括弧の中の `,` は区切りでない |
| `FST([1,2],3)` | 引数が多すぎる誤り。角括弧は囲みに数えない |
| `FST(1 {- , -}, 2)` | 引数が多すぎる誤り。注釈の中の `,` も区切りである |
| `FST(x', 2)` | マクロを展開しない。`'` から文字のリテラルが始まると見る |
| 引数が 3 行にわたる `FST(1,…2)` | `1` |
| `#define ID(x) x` と構築子 `ID` で、`print (ID (1,2))` | `ID (1,2)`。名前と `(` の間に空白があると、展開しない |

最後の行を、今の mimoid は `1` と表示する。
空白を飛ばして展開し、多すぎる引数を捨てるためである。

### `GHC.Exts` の演算

生成物が使い、今の `GHC.Exts` に無いのは、`tagToEnum#`、`negateInt#`、`indexCharOffAddr#`、`indexInt16OffAddr#`、`indexInt32OffAddr#`、`int16ToInt#`、`int32ToInt#`、`narrow16Int#`、`narrow32Int#`、`ord#` である。
`indexWord8OffAddr#` は、157 パッケージのうち 9 が使う。
`GHC.Exts` を import するのは、48 パッケージである。

### 速さ

トークンが 51 個と 101 個の式を読ませ、命令数を測った。
カーネルの命令を含む数である。

| 版 | 51 個 | 101 個 |
| --- | ---: | ---: |
| `alex -g`、`happy -agc` | 3.2 億 | 6.2 億 |
| `alex`、`happy -a -g` | 166 億 | 330 億 |

指定の無い版が 50 倍かかるのは、一番上の表を、引くたびに作り直すためと見られる（推測）。
[ADR 0220](0220-evaluate-haskell-top-level-values-once.md) が、一番上の値を一度だけ評価するように変える。

どちらの版も、命令の多くはカーネルのものである。
値を求めるたびに、継続スタックの塊を `mmap` で取り、すぐに返すためと見られる（推測）。
[ADR 0222](0222-allocate-large-blocks-from-spans.md) が、これを直す。

## 実装すること

### 1. 明示の波括弧の中では、字下げを調べない

`{` で始めたブロックの中では、続きの行の列を調べない。
項目は、`;` か `}` で終わる。

`grammar/Haskell.hpeg` の `BraceEntries` は、項目の規則に、項目の列を渡している（`:70-79`）。
これを、どの列よりも左を表す `0` に変える。
波括弧の中に、波括弧の無いブロックを書いたときは、外側の字下げを `0` として、今の決まりで読む。

`BRest` は、`;` が無くても、次の行が左にあれば次の項目と見る（`:79`）。
この読みかたは GHC に無く、続きの行と区別できないので、外す。
`;` を書き忘れた `let { a = 1` と `b = 2 }` は、GHC と同じく誤りになる。

`where`、`let`、`do`、`of`、`class`、`instance`、`\case` の、全てのブロックに当てはめる。

### 2. `CPP` のマクロの呼び出しを、リテラルと行をまたいで読む

関数の形のマクロの名前の直後に `(` があるとき、対応する `)` までを、次の決まりで読む。

- 文字列のリテラルと、文字のリテラルは、一つのまとまりとして読む。
  中の `,`、`(`、`)`、マクロの名前は、何もしない。
- 丸括弧の中の `,` は、区切りでない。
  角括弧、波括弧、注釈の中の `,` は、区切りである。
- 行の終わりは、空白と見る。
  ファイルの終わりまで `)` が無いときは、誤りにする。
- 引数の数が定義と違うときは、誤りにする。
- 名前と `(` の間に空白か行の終わりがあるときは、呼び出しと見ず、展開しない。
  今は空白を飛ばして展開するので、`ID (1,2)` の結果が変わる。

名前の中の `'`（`x'`）は、文字のリテラルの始まりと見ない。
GHC は、ここで展開をやめる。
mimoid は展開し、GHC が誤りにするものを通す。
この違いを、[仕様](../specifications.md)に書く。

呼び出しがまたいだ行の数だけ、展開の後に空の行を置き、行の数を変えない。
[ADR 0068](0068-haskell-cpp-and-library-syntax.md) の I1 を保つためである。

### 3. `MagicHash` のリテラル

- `-` の直後に、空白なしで数と `#` が続き、`-` の直前が項の終わりでないとき、全体を一つのリテラルとして読む。
  項の終わりは、名前、数、文字と文字列のリテラル、`)`、`]`、`}` が、空白なしで `-` に続く所である。
  直前が空白、行の初め、開き括弧、`,`、`;`、演算子なら、項の終わりではない。
  式でもパターンでも、同じである。
  `-1#`、`-1.5##`、`-1.5#` に当てはまる。
  `n -1#` は、GHC と同じく、`n` に `-1#` を渡す式になる。
  今は引き算と見るので、`(-)` を `Int#` に定義し直したプログラムでは動くが、GHC と同じ型の誤りに変わる。
  `n-1#` と `(n)-1#` は、GHC と同じく、二項の `-` である。
  この二つの結果は、今と変わらない。
  引き算は、ふつうは `n -# 1#` と書く。
- `"…"#` は、文字を 1 バイトずつ並べたものにする。
  255 より大きい文字は、GHC と同じく誤りにする。
- `deriving Show` は、`Int#`、`Word#`、`Char#`、`Double#`、`Float#` の引数を、GHC と同じ形で表示する。
  `Int#` は `3#`、`Word#` は `3##`、`Double#` は `1.0##` である。

`MagicHash` が無いファイルの読みかたは、変えない。

### 4. `GHC.Exts` に足す名前

| 種類 | 名前 |
| --- | --- |
| 列挙 | `tagToEnum#`、`dataToTag#` |
| `Int#` | `negateInt#`、`quotInt#`、`remInt#`、`quotRemInt#`、`>#`、`/=#`、`uncheckedIShiftL#`、`uncheckedIShiftRA#`、`uncheckedIShiftRL#` |
| `Word#` | `plusWord#`、`minusWord#`、`timesWord#`、`quotWord#`、`remWord#`、`xor#`、`neWord#`、`gtWord#`、`geWord#`、`leWord#` |
| 文字 | `ord#`、`chr#`、`eqChar#`、`neChar#` |
| 幅の変換 | `narrow8Int#`、`narrow16Int#`、`narrow32Int#`、`narrow8Word#`、`narrow16Word#`、`narrow32Word#` |
| 幅を持つ型との変換 | `int8ToInt#`、`int16ToInt#`、`int32ToInt#`、`int64ToInt#`、`word16ToWord#`、`word64ToWord#` と、それぞれの逆、`word16ToInt16#`、`int16ToWord16#`、`word32ToInt32#`、`int32ToWord32#` |
| バイト列を引く | `indexCharOffAddr#`、`indexWideCharOffAddr#`、`indexInt8OffAddr#`、`indexInt16OffAddr#`、`indexInt32OffAddr#`、`indexInt64OffAddr#`、`indexIntOffAddr#`、`indexWord8OffAddr#`、`indexWord16OffAddr#`、`indexWord32OffAddr#`、`indexWord64OffAddr#`、`indexWordOffAddr#` |
| 並べ替え | `byteSwap16#`、`byteSwap32#`、`byteSwap64#`、`byteSwap#` |

`Int8#`、`Int16#`、`Int32#`、`Int64#` は `Int#` の、`Word16#`、`Word64#` は `Word#` の別名とする。
今の `Word8#` と `Word32#` と同じ形である。
幅を狭める変換は、値を幅に収める。
GHC が型の誤りにする `Int16#` と `Int#` の混同は、mimoid では通る。
この違いを、仕様書に書く。

`indexInt16OffAddr#` などは、低いほうのバイトから読む。
対象の三つは、全てこの並びである。
引く位置は、管理されたバイト列の範囲を調べる。

`tagToEnum#` は、結果の型が、引数を持たない構築子だけの型に決まる所で使える。
決まらない所と、ほかの型では、GHC と同じくコンパイルの誤りにする。
範囲の外の数を渡したときの結果は、GHC と同じく決めない。

`quotInt#`、`remInt#`、`quotRemInt#`、`quotWord#`、`remWord#` の 0 での除算、最小値の `-1` での除算、64 以上の `unchecked…` のシフトは、GHC では結果が決まっていない。
mimoid は、これを調べない。
[ADR 0170](0170-report-numeric-failures.md) の I8 のとおり、止まらずに、どのターゲットでも同じ値を返す。
0 での除算を例外にするのは、`quot` などの、`#` の付かない関数である。

配列の演算（`indexIntArray#`、`unsafeFreezeArray#` など）は、[ADR 0205](0205-add-haskell-arrays.md) が足す。

### 5. `GHC.Err` と `GHC.Num`

| モジュール | 公開の名前 |
| --- | --- |
| `GHC.Err` | `error`、`errorWithoutStackTrace`、`undefined` |
| `GHC.Num` | `Num(..)`、`subtract`、`quotRemInteger`、`Integer`、`Natural` |

[ADR 0197](0197-complete-the-general-haskell-modules.md) は、`GHC.` で始まる内部のモジュールを足さないとした。
この二つは、happy の生成物が必ず import するので、例外とする。
`GHC.Err` の `absentErr` と、`GHC.Num` が公開する `Integer` の内部の関数は、足さない。

### 段

| 段 | 入れるもの | 先に要るもの |
| --- | --- | --- |
| 1 | 1 節と 2 節 | 無し |
| 2 | 3 節と 4 節 | [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) |
| 3 | 5 節 | [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)（`errorWithoutStackTrace`）、[ADR 0175](0175-make-haskell-integer-exact.md)（`Natural`） |

生成物が動くには、ほかに次の ADR が要る。

| ADR | 生成物が使うもの |
| --- | --- |
| [ADR 0197](0197-complete-the-general-haskell-modules.md) | `Data.Bool`、`Text.Show`、`Data.List` の `insert` |
| [ADR 0205](0205-add-haskell-arrays.md) | `Data.Array` の `array` と遅延した要素、`Data.Array.Base` の `unsafeAt` |
| [ADR 0220](0220-evaluate-haskell-top-level-values-once.md) | 指定の無い版の表を、一度だけ作る |
| [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) | `` a `HappyStk` b `` のパターン |

### 仕様書

[仕様](../specifications.md)の Haskell の節に、次を書く。

- 明示の波括弧の中の字下げの扱い
- マクロの引数の読みかたと、`x'` の扱いの違い
- `GHC.Exts` に足した名前と、幅を持つ型が別名であること
- alex と happy の生成物が通ることと、確かめた版

### ほかの ADR との関係

- [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) は、`GHC.Exts` の演算を増やすことを、実装しないことに挙げた。
  この ADR が、4 節の表の分を足す。
- [ADR 0184](0184-call-c-functions-from-haskell.md) は、`Addr#` の読みかたを、C の番地と管理されたバイト列に分ける。
  4 節の引く演算は、管理されたバイト列の側に足し、0184 が入るときに両方に対応させる。
- `-1#` を一つの字句とする決まりは、この ADR が決める。
  [ADR 0233](0233-resolve-haskell-prefix-negation-by-fixity.md) は、前置の `-` を優先順位で解く。
  一つの字句になった `-1#` は、0233 の前置の `-` に当たらない。
  0233 を先に入れるときは、3 節の初めの項目を、0233 と一緒に入れる。
- [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) の `-D` で渡した名前も、2 節の決まりで展開する。

## 実装しないこと

- alex と happy を、mimoid から動かすこと。
  生成物を作るのは、利用者のビルドの道具である。
- alex と happy を、mimoid でコンパイルすること。
- happy の `--glr` と、`-d`（跡を表示する指定）の生成物を確かめること。
- バイトの並びが逆の対象。

## 型とデータ構造

```haskell
-- languages/haskell/lib/GHC/Exts.hs
type Int16# = Int#
indexInt16OffAddr# :: Addr# -> Int# -> Int16#
tagToEnum# :: Int# -> a   -- the frontend checks that a is an enumeration
```

`tagToEnum#` は、型推論が結果の型を下ろしに渡す。
下ろしは、型の構築子の表から、数で構築子を選ぶ式を作る。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 明示の波括弧の中の改行と字下げを変えても、プログラムの意味は変わらない。
- I2: 波括弧の無いブロックの読みかたは、変わらない。
- I3: マクロの展開の結果は、`x'` を引数に含むものを除き、GHC 9.10.3 と同じ字句の列になる。
- I4: 前処理の前と後で、行の数は同じである。
- I5: `-1#` は、式でもパターンでも、値が -1 の一つのリテラルである。
- I6: `"…"#` の `n` 番目のバイトは、`n` 番目の文字の番号である。
- I7: 4 節の演算の結果は、GHC 9.10.3 と一致する。
  GHC で結果の決まらない入力は、止まらず、どのターゲットでも同じ値を返す。
- I8: alex と happy の生成物は、書き換えずに通り、GHC と同じ出力になる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `f x = case x of { v ->` の次の行に、2 桁の字下げで `v + 1 }` | 動く | I1 |
| `do { a <-`、改行、`return 3 ; print a }` | 動く | I1 |
| `where { y =`、改行、1 桁の字下げで `x * 2 ; z = 1 }` | 動く | I1 |
| `let { a = 1`、改行、`b = 2 } in a`（`;` が無い） | 構文の誤り | I1 |
| 波括弧の中に、波括弧の無い `do` | 字下げで区切る | I1、I2 |
| `FST("a,b","c")`、`FST("a)b","c")`、`FST(','  , 1)` | `"a,b"`、`"a)b"`、`','` | I3 |
| `FST([1,2],3)`、`FST(1 {- , -}, 2)` | 引数の数の誤り | I3 |
| `ID (1,2)`（`ID` はマクロと構築子の両方） | 展開しない | I3 |
| `ADD(1,`、改行、`2)` の次の行の型の誤り | 元の行の番号を示す | I4 |
| `case x of { -1# -> 5# ; _ -> -1# }`、`g (-1#) = 1`、`g -1#` | 動く | I5 |
| `(-)` を `-#` に定義し直した `n-1#`、`(n)-1#`、`n - 1#`（`n = 5#`） | `4` | I5 |
| 同じ定義の `n -1#` | 型の誤り | I5 |
| `"\x00\xff\x80\x41"#` を `indexWord8OffAddr#` で引く | `0`、`255`、`128`、`65` | I6 |
| `"\x100"#` | 誤り | I6 |
| `indexInt16OffAddr# "\xff\xff\x01\x80"# 1#` | `-32767` | I7 |
| `tagToEnum# (3# ># 2#) :: Bool` | `True` | I7 |
| `tagToEnum# 0# :: Int` | 誤り | I7 |
| `narrow16Int# 40000#`、`narrow32Int# 4294967295#` | `-25536`、`-1` | I7 |
| `quotInt# 7# 0#`、`uncheckedIShiftL# 1# 64#` | 止まらず、三つのターゲットで同じ値 | I7 |
| `[F, S 3#, S -4#]` の表示 | `[F,S 3#,S -4#]` | I7 |
| 計算機の生成物を、`-g` の版と指定の無い版で | GHC と同じ | I8 |

## 受けいれ条件

- A1: 14 本のプログラムの出力が、GHC と一致する。
- A2: 計算機の、`alex -g` と `happy -agc` の生成物と、`alex` と `happy -a -g` の生成物が、書き換えずに通り、GHC と同じ出力になる。
- A3: toml-parser 2.0.2.0 の `Lexer.x` と `Parser.y` の生成物が、上の表の ADR と、toml-parser が使うほかのモジュールが入った後、書き換えずに型検査を通る。
- A4: A1 と A2 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A5: 計算機でトークンが 4001 個の式を読む命令数を、二つの版で記録する。
  0220 が入った後、指定の無い版は、`-g` の版の 3 倍を超えない。

A2 は、段 3 と、上の表の ADR が全て入ってから確かめる。
A3 と A5 は、結果を待たずに issue に記録する仕組みにつなぐ。
A5 の 3 倍は、測った値から決めたものではなく、表を作り直していないことを確かめるための上限である。

## テスト設計

14 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0204/programs.txt` にある。
計算機の元のファイルと生成物は、同じ場所の `calc/` にある。
`languages/haskell/tests/fixtures/alex-happy/` に移し、GHC の出力を隣に置く。
CI は、コミットした生成物を使い、alex と happy を動かさない。

`languages/haskell/tests/adr0204.rs` に、次の試験を置く。

- `adr0204_i1_newlines_inside_braces`
- `adr0204_i1_missing_semicolon_is_an_error`
- `adr0204_i2_layout_blocks_are_unchanged`
- `adr0204_i3_macro_arguments_match_ghc`
- `adr0204_i4_line_numbers_after_multi_line_calls`
- `adr0204_i5_negative_unboxed_literals`
- `adr0204_i6_addr_literal_bytes`
- `adr0204_i7_exts_operations`
- `adr0204_i8_calculator_with_and_without_ghc_tables`

I1 には、波括弧で書いたプログラムの改行の後の字下げを、乱数で変えても、同じ構文木になる試験も置く。

## トレードオフ

### 生成物を通すか、生成物を避けるか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| 生成物をそのまま通す（この案） | 文法、前処理、`GHC.Exts` の演算を足す。どれも生成物のほかでも使える | 表をバイト列で持つ | 無し |
| `GHC` でない形の生成物だけを通す | 3 節と 4 節の多くが要らない | 0220 の後は、値を箱に入れた配列を引く | 無し |
| toml-parser の構文解析器を、手で書き直す | mimoid は変わらない。toml-parser の版を上げるたびに直す | 決められる | ISC の表示 |

cabal は、GHC のときに `-g` を付ける。
利用者のプロジェクトで、mimoid のために別の生成物を作らずに済むように、`-g` の版を通す。

生成物は、利用者のファイルとして渡される。
mimoid に、alex と happy のソースは入らない。

### 一般のコードに役立つか

一般のコードに役立つ。
1 節は、Haskell 2010 の決まりであり、array と base のソースにも要る。
2 節は、条件つきの跡の表示など、`CPP` を使うコードによくある形である。
4 節の演算は、`GHC.Exts` を直接に使う 48 パッケージの一部にも要る。
5 節だけは、happy の生成物のほかでは、あまり使われない。

### `Int16#` などを、別の型にする案

GHC と同じ誤りを出せる。
ただし、今の `Word8#` と `Word32#` の別名も変える必要があり、`GHC.Exts` の全ての演算の型を見直すことになる。
結果は変わらないので、別名のままにする。

### 波括弧の中で、`;` の無い項目を残す案

今通っているプログラムを、誤りに変えずに済む。
しかし、次の行が、前の項目の続きか、新しい項目かを決められない。
GHC で通るプログラムは変わらないので、外す。

## 参考文献

- [Haskell 2010 Report: 10.3 Layout](https://www.haskell.org/onlinereport/haskell2010/haskellch10.html)
- [alex 3.5.4.2](https://hackage.haskell.org/package/alex-3.5.4.2)
- [happy 2.2](https://hackage.haskell.org/package/happy-2.2)
- [GHC User's Guide: Magic hash](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/magic_hash.html)
- [GHC.Exts（base 4.20）](https://hackage.haskell.org/package/base-4.20.2.0/docs/GHC-Exts.html)
- [toml-parser 2.0.2.0](https://hackage.haskell.org/package/toml-parser-2.0.2.0)
