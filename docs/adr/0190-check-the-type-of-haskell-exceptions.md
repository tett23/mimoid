# ADR 0190: Haskell の例外の型を調べ、組み込みの失敗を GHC と同じ型の例外にする

Status: superseded-pending {"changes":[{"part":"「捕まえない例外」の表に、標準出力への `SIGPIPE` の行を足し、`IOErrorType` に構築子を足すこと","by":["docs/adr/0196-write-haskell-handles-to-their-own-files.md"],"kind":"supplement"},{"part":"「捕まえない例外」の表に、子スレッドの扱いを足すこと","by":["docs/adr/0216-run-haskell-threads-and-processes.md"],"kind":"supplement"},{"part":"「捕まえない例外」の節の、捕まえない `UserInterrupt` が `1` で終わる決まりと、「関数」の節の `mask` の類の決まりを、安全点を置かないプログラムに限ること","by":["docs/adr/0250-stop-haskell-computation-at-safepoints.md"],"kind":"supplement"},{"part":"中間表現が止める失敗の終了コードが `133` であるという説明（例外の `1` は変えない）","by":["docs/adr/0234-report-runtime-failures-from-language-executables.md"],"kind":"replace"},{"part":"「範囲の外の引数」の表のうち、`toEnum 5 :: C`、`succ Z`、`pred X` の行の GHC の文面（例外になる条件と型は変えない）","by":["docs/adr/0297-add-the-instances-that-no-adr-covers.md"],"kind":"replace"}],"depends":["docs/adr/0173-make-haskell-fixed-width-integers-distinct-types.md","docs/adr/0180-identify-haskell-classes-by-qualified-name.md"]}

## 文脈

mimoid の Haskell は、例外を捕まえるときに、例外の型を調べない。
`fromException` は `unsafeCoerce` で値を読み替え、いつも `Just` を返す（`languages/haskell/lib/Control/Exception.hs:45`）。
そのため、`E` の例外を `F` の `catch` が捕まえ、誤った値を読むか、終了コード `139` で落ちる。

投げる側も、型を失う。
`throw` は、例外を文字列に変え、`ErrorCall` として投げる（同 87 行）。
`0` での除算やパターンの失敗も、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の実装の後を含めて `ErrorCall` なので、`ArithException` や `PatternMatchFail` としては捕まえられない。

この誤りは、[ADR 0186](0186-erase-haskell-newtype-constructors.md) の後に見えにくくなる。
0186 は `newtype` の包みを無くすので、違う型の例外を読んでも止まらず、別の型の値として読むことがある。

この ADR は、例外の値に型の情報を持たせ、`fromException` で調べる。
組み込みの失敗と、範囲の外で例外を投げる標準の関数も、GHC と同じ型の例外にそろえる。
ほかの ADR との順序は、次のとおりとする。

| ADR | 順序 |
| --- | --- |
| [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) | 先に実装する。クラスと型を、修飾した名前で区別する |
| [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)の「8. 存在型と `GADTSyntax`」 | 先に実装する。`SomeException` を存在型で書く |
| [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) | 先に実装する。除算の検査を使う |
| [ADR 0186](0186-erase-haskell-newtype-constructors.md) | 後に実装する |

## 調査した事項

調査は 2026-12-22 に、aarch64-apple-darwin で行った。
GHC は 9.14.1（`-O0`）である。
mimoid は、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) を実装する前の、試作用の実行形式である。
この実行形式のコミットは確かめていない。
ソースの行番号は `59f60d3` のものである。

### 型を調べないことによる違い

`E` は `data E = E Int`、`F` は `data F = F` で、どちらも `Exception` のインスタンスを持つ。

| プログラム | GHC | mimoid |
| --- | --- | --- |
| `throwIO (E 3)` を `E` で `try` する。`newtype E` でも同じ | `Left (E 3)` | 同じ |
| `throwIO (E 3)` を、内側は `F`、外側は `E` で `try` する | 外側が捕まえる | 終了コード `139` |
| 同じことを `catch` で書く | `E E 3` | 終了コード `139` |
| `throw (E 3)` を `evaluate` し、`E` で `try` する | `Left (E 3)` | 終了コード `139` |
| `error "boom"` を、内側は `E`、外側は `ErrorCall` で `try` する | 外側が捕まえる | 終了コード `139` |
| `fromException (toException (E 1)) :: Maybe ErrorCall` | `Nothing` | 終了コード `139` |
| `fail "f" :: IO ()` を `IOException` で `try` する | `Left user error (f)` | 終了コード `139` |

`SomeException` で捕まえるプログラムは、動く。
`error`、`head []`、パターンの失敗、`do` のパターンの失敗を、`SomeException` か、一致する型で捕まえた結果は同じだった。
`onException`、使わない `throw`、要素を使わない `length [throw (E 1), 2]` も同じだった。
同じサンクを二度求めると、二度とも同じ例外になることも同じだった。

### 表示と文面の違い

| 式 | GHC | mimoid |
| --- | --- | --- |
| `show (e :: SomeException)`（中は `E 3`） | `E 3` | `<<SomeException>>` |
| `displayException` を定義した型を `SomeException` で捕まえ、`displayException` を呼ぶ | 定義した文字列 | `SomeException` |
| `show (ErrorCall "boom")` | `boom` | `ErrorCall "boom"` |

### 無い名前

次の名前は、使うとビルドの誤りになる。

- `Control.Exception` の `handle`、`bracket`、`finally`、`mask`、`catches` と `Handler`、`ArithException`、`PatternMatchFail`、`RecSelError`。
- `Prelude` の `ioError`、`foldr1`、`cycle`。`Data.Char` の `intToDigit`。
- モジュール `System.Exit` と `Data.Typeable`。

例外の階層を手書きするプログラムは、`data Top = forall e. Exception e => Top e` の行で構文の誤りになる。

`div 1 0` は `0` を返し、例外にならない。
これは [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) が直す。

### 捕まえない例外

| プログラム | GHC の終了コード | mimoid の終了コードと文面 |
| --- | --- | --- |
| `error "boom"`、`throwIO (E 3)`、パターンの失敗、`head []` | `1` | `133`、文面なし |
| `exitWith (ExitFailure 3)` | `3`、文面なし | ビルドの誤り |

mimoid は、入口で例外を捕まえた後、自分を参照するサンクを求めて止める（`languages/haskell/src/lower.rs:1162-1173,4019`）。

GHC の文面は、版によって違う。
9.10.3 は `c: boom` で始まり、9.14.1 は `c: Uncaught exception ghc-internal:GHC.Internal.Exception.ErrorCall:` の後に `boom` を書く。
どちらも、呼び出しの場所を後に続ける。
`ExitFailure` の値は、`256` と `300` で終了コード `255`、`-1` で `129` になった。

### 組み込みの失敗の型

GHC で、失敗する式を `SomeException` で捕まえ、中の型と `show` を表示した。
`<場所>` は、`a.hs:9:1-7` の形のソースの位置である。

| 失敗 | 型 | `show` |
| --- | --- | --- |
| `error`、`undefined`、`head []`、`read` の失敗 | `ErrorCall` | 渡した文字列、`Prelude.undefined` など |
| `div 1 0` | `ArithException` | `divide by zero` |
| `div minBound (-1)` | `ArithException` | `arithmetic overflow` |
| 関数、`case`、ラムダ、`let` のパターンとガードの失敗 | `PatternMatchFail` | `<場所>: Non-exhaustive patterns in function f` と改行 |
| 当てはまる節の無い `MultiWayIf` | `PatternMatchFail` | `<場所>: Non-exhaustive guards in multi-way if` と改行 |
| フィールドの無い値の更新 | `PatternMatchFail` | `<場所>: Non-exhaustive patterns in record update` と改行 |
| フィールドの無い値の選択 | `RecSelError` | `No match in record selector x` |
| 書かなかったフィールドの値 | `RecConError` | `<場所>: Missing field in record construction x` と改行 |
| 定義の無いメソッド | `NoMethodError` | `<場所>: No instance nor default method for class operation k` と改行 |
| `IO` の `fail` | `IOException` | `user error (f)` |
| `IO` の `do` のパターンの失敗 | `IOException` | `user error (Pattern match failure in 'do' block at <場所>)` |

mimoid では、`IO` の `fail` を含むこの表の全てが `ErrorCall` になる。
下ろしの `hs_error` が、`ErrorCall` のセルを直接作るためである（`lower.rs:1176`）。

### 範囲の外の引数

標準の関数に範囲の外の引数を渡し、`ErrorCall` で捕まえた。
`C` は `data C = X | Y | Z deriving Enum` である。

mimoid は、次の式で例外を投げない。

| 式 | GHC の文面 | mimoid |
| --- | --- | --- |
| `chr (-1)`、`toEnum (-1) :: Char` | `Prelude.chr: bad argument: (-1)` | 番号 `-1` の `Char` |
| `chr 0x110000`、`toEnum 0x110000 :: Char` | `Prelude.chr: bad argument: 1114112` | 番号 `1114112` の `Char` |
| `succ (maxBound :: Char)` | `Prelude.Enum.Char.succ: bad argument` | 番号 `1114112` の `Char` |
| `pred (minBound :: Char)` | `Prelude.Enum.Char.pred: bad argument` | 番号 `-1` の `Char` |
| `toEnum 1 :: ()` | `Prelude.Enum.().toEnum: bad argument` | `()` |
| `2 ^ (-1)` | `Negative exponent` | 終了コード `139` |

`chr 0xD800` は、GHC も mimoid も、番号 `55296` の `Char` を返す。

次の式は、文面だけが違う。

| 式 | GHC の文面 | mimoid の文面 |
| --- | --- | --- |
| `toEnum 2 :: Bool` | `Prelude.Enum.Bool.toEnum: bad argument` | `Enum.Bool.toEnum: bad argument` |
| `succ True` | `Prelude.Enum.Bool.succ: bad argument` | `Enum.Bool.toEnum: bad argument` |
| `pred LT` | `Prelude.Enum.Ordering.pred: bad argument` | `Enum.Ordering.toEnum: bad argument` |
| `toEnum 5 :: C` | `Enum.toEnum{C}: tag (5) is outside of enumeration's range (0,2)` | `toEnum: argument out of range` |
| `succ Z` | ``Enum.succ{C}: tried to take `succ' of last tag in enumeration`` | 同上 |
| `pred X` | ``Enum.pred{C}: tried to take `pred' of first tag in enumeration`` | 同上 |
| `[1, 2] !! (-1)` | `Prelude.!!: negative index` | `Prelude.!!: index too large` |
| `digitToInt 'z'` | `Char.digitToInt: not a digit 'z'` | `Data.Char.digitToInt: not a digit` |
| `fromJust Nothing` | `Maybe.fromJust: Nothing` | `Data.Maybe.fromJust: Nothing` |
| `Map.!` に無い鍵 | `Map.!: given key is not an element in the map` | `Data.Map.!: ...` |

`read` の失敗、`[1, 2] !! 5`、空のリストの `head`、`tail`、`last`、`init`、`maximum`、`minimum` は、文面も同じだった。

### golem と peg-hs が使う例外

golem `d28157602` と peg-hs `758ba17` の `.hs` を、注釈と文字列を除いて数えた。
試験、ベンチマーク、文書、適合試験のディレクトリを除いた、名前を含む行とファイルの数である。
名前だけで数えたので、同じ名前の別の関数（構文解析の `try` など）を含む。

| 名前 | golem（行、ファイル） | peg-hs（行、ファイル） |
| --- | --- | --- |
| `try` | 81、26 | 15、10 |
| `evaluate` | 47、13 | 8、4 |
| `bracket`、`bracket_` | 49、15 | 1、1 |
| `finally`、`onException` | 7、5 と 2、2 | 0 と 1、1 |
| `mask` の類 | 30、10 | 5、1 |
| `tryJust`、`catchJust`、`handleJust` | 4、2 | 0 |
| `throwIO` | 2、2 | 1、1 |
| `throw`、`ErrorCall`、`ArithException`、`PatternMatchFail`、`toException` | 0 | 0 |
| `SomeException` | 11、8 | 4、3 |
| `IOException`、`IOError` | 67、19 | 8、7 |
| `ioError`、`userError`、`isDoesNotExistError` の類 | 28、11 | 5、3 |
| `ExitCode` と構築子 | 147、14 | 87、12 |
| `exitWith`、`exitFailure`、`exitSuccess` | 11、9 | 2、2 |
| `SomeAsyncException`、`AsyncException`、`throwTo` の類 | 4、2 | 0 |
| `Exception` のインスタンス | 2、1 | 0 |

例外の型を区別しないと結果が変わる箇所は、次の三つである。

- `try` を `IOException` に絞り、ほかの例外を通す箇所（`golem-driver`、`golem-cli`、`GalleyCache.hs` など）。
- `fromException` で `SomeAsyncException` を除く `tryJust`（`golem-typeset` の `FigureColor.hs:81-87`）。
- `UserInterrupt` だけを捕まえる `tryJust`（`golem-cli` の `Repl.hs:326-364`）。

範囲の外の引数に関わる名前は、`chr` が golem で 27 行、peg-hs で 19 行、`digitToInt` が 4 行と 11 行、`!!` が 114 行と 14 行、`foldr1` と `foldl1` が 7 行と 7 行である。
この数は、注釈と文字列を除いていない。

`show` の結果は、`golem-plugin` の `Lock.hs:134` が、`SomeException` の値を利用者への文面に使う。
利用者の例外のインスタンスは、試験を支える `TimeLimit.hs` の二つだけである。

### 今の仕組み

- 中間表現の `Throw` は、どの値でも投げられる。`TryCatch` は、その値をそのまま渡す。値の形は、フロントエンドが決める。
- `Typeable` に当たる仕組みは無い。型推論の後の型は `Ty` で、構築子を文字列で持つ。利用者の型は `M.Color` のようにモジュールで修飾した名前、`Int` や `[]` は修飾しない名前である（[ADR 0166](0166-expose-instances-in-haskell-interface.md) の調査の 7）。
- インスタンスは、対象の型との照合で選び、前提の制約を続けて解く（`languages/haskell/src/infer.rs:959-978`）。
- ネイティブの実行形式は、C の `main` が `mimoid_entry` の戻り値を終了コードにする（`languages/common/src/cli.rs:345-348`）。標準エラー出力へは、`rt_hput_bytes` で書ける。

### 型の情報を持つ例外の試作

型の情報を値で持つ例外を、今の mimoid の上の Haskell のプログラムとして試作した。
投げる値を、型の名前の木、中身、文字列の組にし、捕まえる側で名前の木を比べた。
`newtype E`、`F`、`Q Int` と `Q Bool` を使う四つのプログラムで、一致する型だけが捕まえた。
辞書は手で書いたので、型推論が `Typeable` を解くことは試していない。

## 実装すること

### 例外の型を置くモジュール

例外の型、クラス、投げる関数を、新しいモジュール `GHC.Internal.Exception` に置く。
`Control.Exception`、`System.IO.Error`、`System.Exit`、`Data.Typeable`、`Prelude` は、ここから再公開する。

このモジュールは `Show` を使うので、`Prelude` の後に読む。
一方、`Prelude` の `error` と除算は、このモジュールの例外を投げる。
循環を避けるため、`Prelude` は組み込みの `prim'error` などを呼び、下ろしが、投げる値をこのモジュールの関数で作る式に変える。
プログラムの読み込みは、このモジュールをいつも含める。
使わない定義は、今の刈り込みで消える。

`ioError` と `userError` は、名前だけを `Prelude` から見えるようにする。
ほかの名前は、GHC と同じく `Prelude` から見えない。

### 型の情報

クラス `Typeable` を加え、辞書を、型を表す値 `TypeRep` とする。
`TypeRep` は、構築子の修飾した名前と、適用の木である。
二つの型が等しいかは、木の形と名前の文字列で決める。
ハッシュ値だけでは決めない。

`Typeable` のインスタンスは、フロントエンドが作る。

| インスタンス | 作る単位 |
| --- | --- |
| `Typeable T` | `data`、`newtype`、組み込みの型（`Int`、`[]`、`->`、組など）の構築子ごとに一つ。前提は無い |
| `(Typeable f, Typeable a) => Typeable (f a)` | 全体で一つ |

この形は、今のインスタンスの照合だけで解ける見込みである（推測）。
実装の初めに、`Typeable (Maybe [Int])` を解いて確かめる。
`Typeable (Maybe [Int])` は、適用のインスタンスと、`Maybe`、`[]`、`Int` のインスタンスに分かれる。
利用者が `Typeable` のインスタンスを書くと、GHC と同じく誤りにする。
`deriving (Typeable)` は、読んで何もしない。

型の別名は、解く前に開く。
`newtype` は、元の型とは別の構築子として扱う。
`forall` を含む型の `Typeable` は、インスタンスが無い誤りにする。

一つのプログラムでは、モジュールの名前が一意なので、修飾した名前も一意である。
別々にコンパイルした成果物の間では、この保証が無い。
同じ名前のモジュールが同じ名前の型を宣言していると、違う型でも同じ型とみなす。

`Data.Typeable` は、`Typeable`、`TypeRep`、`Proxy`、`typeOf`、`typeRep`、`cast`、`eqT`、`gcast` を公開する。
`show` した `TypeRep` は、GHC と同じく、モジュールの名前を付けない。

### 例外の値

`Throw` が投げる値を、いつも `SomeException` にする。
`SomeException` は、中の型の `Exception` の辞書と、値を持つ。

| 関数 | 定義 |
| --- | --- |
| `toException` の既定 | `SomeException` で包む |
| `fromException` の既定 | 中の値を `cast` する。型が違えば `Nothing` |
| `SomeException` の `toException`、`fromException` | 引数をそのまま返す |
| `throw`、`throwIO` | `toException` の結果を投げる。文字列に変えない |
| `catch` | `fromException` が `Nothing` なら、同じ値を投げ直す |

`throw` は、値が求められたときに投げる。
`throwIO` は、動作を実行したときに投げる。

階層は、`toException` と `fromException` を書き換えれば、GHC と同じに作れる。
`SomeAsyncException` と `AsyncException` は、この方法で定義する。

`SomeException` の `showsPrec` と `displayException` は、中の値のものを呼ぶ。
`ErrorCall` の `show` は、渡した文字列そのものにする。

### 組み込みの失敗

下ろしの `hs_error` を、失敗の種類を受け取る形に変える。
失敗の枝は、今と同じく `Throw` の式のまま残し、投げる値だけを、種類ごとの関数の呼び出しで作る。
枝の全体を関数の呼び出しに変えてはならない。
`is_unlifted_con_expr` は、既定の枝が `Throw` であることを見て、`case` を先に計算してよいかを決めるからである（`languages/haskell/src/lower.rs:1024`、`1812`、`1825-1847`）。
`Throw` でなくなると、今は先に計算する式がサンクに変わりうる。

| 失敗 | 型 |
| --- | --- |
| `error`、`undefined`、標準ライブラリが `error` で書くもの | `ErrorCall` |
| パターン、ガード、`MultiWayIf`、フィールドの更新の失敗 | `PatternMatchFail` |
| フィールドの選択 | `RecSelError` |
| 書かなかったフィールド | `RecConError` |
| 定義の無いメソッド | `NoMethodError` |
| `IO` の `fail` と、`IO` の `do` のパターンの失敗 | `IOException`（`userError`） |
| 除数が `0` | `ArithException` の `DivideByZero` |
| `minBound` を `-1` で割る | `ArithException` の `Overflow` |
| 負の量のシフトと、`bit`、`setBit`、`clearBit`、`complementBit` の負の位置 | `ArithException` の `Overflow` |
| `Natural` が負になる | `ArithException` の `Underflow` |
| `Ratio` の分母が `0` | `ArithException` の `RatioZeroDenominator` |

最後の五つは、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)、[ADR 0175](0175-make-haskell-integer-exact.md)、[ADR 0188](0188-make-haskell-rational-exact.md)が、`ErrorCall` で投げると決めたものである。
この ADR は、その型だけを置き換え、文面と、投げる条件は変えない。
0175 か 0188 を後に実装するときは、初めからこの型で投げる。

`Integer` の `bit (-1)` などは、GHC では `heap overflow` の例外になる。
mimoid は 0175 のとおり `arithmetic overflow` とし、ここは GHC と違う。

文面は、GHC の文面から場所を除いたものとする。
`PatternMatchFail`、`RecConError`、`NoMethodError` の文面は、改行で終わる。
GHC 9.14.1 の `NoMethodError` の文面は、メソッドの名前を制御文字の `\CAN` と `\EM` で囲む。
mimoid は、この二つを出さない。

中間表現が止める失敗（[ADR 0170](0170-report-numeric-failures.md) の失敗 `6`、循環サンク、照合の内部の失敗）は、今と同じく捕まえられない。

### 範囲の外の引数

「範囲の外の引数」の二つの表の式を、GHC と同じ文面の `ErrorCall` にする。
どれも、範囲を調べて `error` を呼ぶだけで書ける。

- `chr` と `Char` の `toEnum` は、`0` から `0x10FFFF` までを受け付ける。サロゲートも許す。
- `Char` の `succ` と `pred` は、端の値で例外にする。
- `deriving` した `Enum` は、型の名前と、番号の範囲を文面に入れる。
- `foldr1`、`foldl1`、`cycle`、`intToDigit` を足し、同じ決まりにする。文面は、`Prelude.foldr1: empty list`、`Prelude.foldl1: empty list`、`Prelude.cycle: empty list`、`Char.intToDigit: not a digit 16` の形である。

次の二つは、ほかの ADR のとおりとする。

- `Int` と固定幅の型の `succ`、`pred`、`toEnum` は、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)。
- `^` の負の指数は、[ADR 0175](0175-make-haskell-integer-exact.md)。

標準ライブラリの中で、範囲に入ると分かっている変換は、調べない `prim'chr` を使う。
UTF-8 の復号と、`Data.ByteString.Char8` が当たる。
`Data.ByteString.Char8` は、今は `chr` を使うので、`prim'chr` に変える。

### 関数

`Control.Exception` に、次の名前を GHC と同じ型と意味で足す。

- `handle`、`catchJust`、`handleJust`、`tryJust`、`catches`、`Handler`
- `bracket`、`bracket_`、`bracketOnError`、`finally`
- `mask`、`mask_`、`uninterruptibleMask`、`uninterruptibleMask_`
- `ArithException`、`PatternMatchFail`、`RecSelError`、`RecConError`、`NoMethodError`、`AsyncException`、`asyncExceptionToException`、`asyncExceptionFromException`

mimoid には、ほかのスレッドから届く例外が無い。
そのため、`mask` の類は、渡された動作をそのまま実行する。

後始末の中で例外が起きたら、GHC と同じく、後の例外を投げる。

`System.IO.Error` には、`userError`、`catchIOError`、`tryIOError`、`isUserError`、`isAlreadyExistsError`、`isAlreadyInUseError`、`doesNotExistErrorType`、`alreadyExistsErrorType` を足す。
`IOException` の `show` は、GHC の形にする。
`/x: openFile: does not exist (No such file or directory)` と、`user error (u)` が、その例である。
`mkIOError` の型は、GHC と同じ `IOErrorType -> String -> Maybe Handle -> Maybe FilePath -> IOError` にする。
これは、[ADR 0137](0137-system-directory-and-io-error-for-peg-grammar.md) の「実装すること」の 2 が決めた 3 引数の型を置き換える。
`Handle` の型は、`GHC.Internal.Exception` より先に読むモジュールへ移し、`System.IO` から再公開する。

`System.Exit` には、`ExitCode`、`exitWith`、`exitFailure`、`exitSuccess`、`die` を置く。
`ExitCode` は例外で、`exitWith` はそれを投げる。
`exitWith (ExitFailure 0)` は、GHC と同じく `IOException` を投げる。

### 捕まえない例外

`mimoid-hs` が作るネイティブの実行形式は、捕まえない例外を次のとおりに終える。

| 例外 | 標準エラー出力 | 終了コード |
| --- | --- | --- |
| `ExitSuccess` | 書かない | `0` |
| `ExitFailure n` | 書かない | `n` が `1` から `255` なら `n`、ほかは `255` |
| ほか | `mimoid: uncaught exception <型>: <文面>` と改行 | `1` |

`<型>` は `Main.E` のような修飾した名前、`<文面>` は `displayException` の結果である。
文面が改行で終わるときは、改行を足さない。

文面を求める途中で別の例外が起きたら、文面の代わりに `(exception while showing the message)` と書く。
捕まえない `UserInterrupt` も「ほか」に入り、`1` で終わる。
GHC の実行形式は、シェルから見て `130` で終わるので、ここは違う。

文面は、65536 文字までで切る。
終わらない文字列で、止まらなくなるのを防ぐためである。

`_hs_main` が例外を捕まえて文面を書き、終了コードを返す。
`mimoid_entry` は、Haskell 専用のものを作り、その値を返す。
共有の `make_mimoid_entry` は、呼んだ関数の結果を捨てて `0` を返す（`languages/common/src/ir.rs:504-524`）ので、使えない。
ほかの言語が使うので、共有の関数は変えない。
中間表現とランタイムも変えない。
文面は、`putStr` と同じ変換で UTF-8 にし、`rt_hput_bytes` で書く。

wasm とライブラリでも、`mimoid_entry` は同じ値を返す。
その値を終了コードにするかは、呼び出すホストが決める。

emet は `_hs_main` を使わないので、Haskell の捕まえない例外は、[ADR 0167](0167-report-uncaught-exceptions.md) の失敗 `9` と終了コード `70` のままである。
`exitWith` も例外なので、emet から呼ぶと、渡した値によらず `70` で終わる。

### 文書

[仕様](../specifications.md)に、例外の型、組み込みの失敗の表、捕まえない例外の扱い、GHC と文面が違う所を書く。

## 実装しないこと

- ソースの場所を文面に入れることと、`HasCallStack` の呼び出しの場所。`Control.Exception` の `ErrorCallWithLocation`、`ExceptionContext`、`displayExceptionWithInfo` も足さない。
- 非同期の例外を届けること。`throwTo`、`killThread`、`timeout`、`forkIO`、`MVar`、Ctrl-C を `UserInterrupt` にすることを含む。golem の製品のコードは `forkIO` と `MVar` を使うので、別の ADR が要る。
- スタックとヒープが足りないことを、例外にすること。
- `assert` と `AssertionFailed`、`ArrayException`、`TypeError`、`BlockedIndefinitelyOnMVar`。
- `Data.Dynamic`、`Type.Reflection`、`Data.Data`。
- `ExitFailure` の負の値を、GHC と同じ終了コードにすること。
- ファイルの操作の失敗を増やすことと、`hPutStr stderr` が標準出力へ書く今の誤りを直すこと。[ADR 0196](0196-write-haskell-handles-to-their-own-files.md)（提案中）で扱う。この ADR は例外の型と `show` だけを決め、`die` は標準エラー出力へ直接書く。
- Haskell の例外を Emet から捕まえること。
- 別々にコンパイルした成果物の間で、モジュールと名前が同じで中身の違う型を見分けること。

## 型とデータ構造

```haskell
-- GHC.Internal.Exception
data TypeRep
  = Prim'TyCon String String      -- モジュール、名前
  | Prim'TyApp TypeRep TypeRep

class Typeable a                   -- 辞書は TypeRep。インスタンスはフロントエンドが作る

class (Typeable e, Show e) => Exception e where
  toException      :: e -> SomeException
  fromException    :: SomeException -> Maybe e
  displayException :: e -> String

data SomeException = forall e. Exception e => SomeException e

newtype ErrorCall        = ErrorCall String
newtype PatternMatchFail = PatternMatchFail String
newtype RecSelError      = RecSelError String
newtype RecConError      = RecConError String
newtype NoMethodError    = NoMethodError String

data ArithException
  = Overflow | Underflow | LossOfPrecision | DivideByZero | Denormal | RatioZeroDenominator

data SomeAsyncException = forall e. Exception e => SomeAsyncException e
data AsyncException     = StackOverflow | HeapOverflow | ThreadKilled | UserInterrupt

data ExitCode = ExitSuccess | ExitFailure Int
```

`Prim'TyCon` の二つの文字列は、中間表現の文字列の定数で持ち、比べるときにリストを作らない。

```rust
// languages/haskell/src/lower.rs
enum Failure {
    ErrorCall,
    PatternMatch,
    RecSel,
    RecCon,
    NoMethod,
    UserError,
    DivideByZero,
    Overflow,
    Underflow,
    RatioZeroDenominator,
}

/// `E::Throw` を返す。投げる値は、GHC.Internal.Exception の種類ごとの関数で作る。
fn hs_failure(kind: Failure, msg: &str) -> E;
```

`HaskellInterface` の `HaskellDict` の形は変わらない。
`Typeable` のインスタンスも、辞書を作る関数のシンボルと、前提の辞書で表せるからである。
`instances` の表では、今あるインスタンスの後に並べる。
表は、型の構築子の数と 1 だけ長くなる。

## 不変条件

- I1: `fromException` は、投げた値の型が求める型と、I4 の意味で等しいときだけ `Just` を返す。階層のために `fromException` を書き換えた型では、その定義に従う。
- I2: `catch`、`try`、`handle` は、型の違う例外を、同じ値のまま外側へ通す。
- I3: `throw` と `throwIO` で投げた値を同じ型で捕まえると、投げた値が得られる。
- I4: 一つのプログラムとして読み込んだモジュールの間で、二つの型の `TypeRep` は、型の別名を開いた後の型が等しいときだけ等しい。同じ名前で、宣言したモジュールが違う型は等しくない。
- I5: 組み込みの失敗は、「組み込みの失敗」の表の型の例外になり、`show` は、GHC の文面から場所を除いたものと等しい。`NoMethodError` の文面は、名前を囲む制御文字も除く。
- I6: 範囲の外の引数は、GHC と同じ文面の `ErrorCall` になる。範囲の中の結果は変わらない。
- I7: `bracket`、`finally`、`onException` は、本体が例外で終わっても、後始末を一度だけ実行する。
- I8: 捕まえない例外で終わるネイティブの実行形式は、「捕まえない例外」の表のとおりに終わる。例外の前に書いた標準出力は失われない。
- I9: 例外を使わない式の値と、求める順は、この ADR の前と同じである。使わない `throw` と `error` は、例外にならない。
- I10: ほかの言語のフロントエンドの出力と、中間表現の形式は変わらない。
- I11: 例外の値と辞書は、捕まえて使い終わると解放される。型が合わずに投げ直した回数によらない。

期待する値は、終了コード `1` の文面と、「場所を除く」と書いたものを除いて、GHC 9.14.1（`-O0`）の結果である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `throwIO (E 3)` を、内側は `F`、外側は `E` で `try` する。`newtype E` でも試す | `Left (E 3)` | I1, I2 |
| `throw (E 3)` を `evaluate` し、`E` で `try` する | `Left (E 3)` | I3 |
| `P (1 :: Int)` を、内側は `P Bool`、外側は `P Int` で `try` する | `Left (P 1)` | I1, I4 |
| モジュール `M` と `N` の `E`。`M.E` を投げ、内側は `N.E`、外側は `M.E` で `try` する | 外側が捕まえる | I2, I4 |
| `type T = E` とし、`E` を投げて `T` で `try` する | 捕まえる | I4 |
| `fromException (toException (E 1)) :: Maybe ErrorCall` | `Nothing` | I1 |
| `A` が `Top` の下にあり、`B` がその兄弟のとき、`A` を `Top`、`B`、`A` で `try` する | `Top` と `A` は捕まえ、`B` は通す | I1, I2 |
| `UserInterrupt` を、`SomeAsyncException`、`IOException`、`AsyncException` で `try` する | 1 番目と 3 番目が捕まえる | I1, I2 |
| `throwIO (toException (toException (N 2)))` を `N` で `try` する | `Left (N 2)` | I3 |
| `show (toException (ErrorCall "s"))` | `s` | I3 |
| `cast 'a' :: Maybe Int`、`typeRep` の `Maybe [Int]` | `Nothing`、`Maybe [Int]` | I4 |
| `div 1 0`、`div minBound (-1)` を `ArithException` で `try` する | `divide by zero`、`arithmetic overflow` | I5 |
| `div 1 0` を、内側は `ErrorCall`、外側は `SomeException` で `try` する | 外側が捕まえる | I2, I5 |
| `f 0 = 1` に `1` を渡し、`PatternMatchFail` で `try` する | `Non-exhaustive patterns in function f` と改行（場所を除く） | I5 |
| `fail "f"` と、`IO` の `do` の `Just x <- return Nothing` を `IOException` で `try` する | `user error (f)`、`user error (Pattern match failure in 'do' block)`（場所を除く） | I5 |
| `x B`（`x` は `B` に無いフィールド） | `RecSelError` の `No match in record selector x` | I5 |
| `chr 0x10FFFF`、`chr 0xD800`、`chr 0` | 番号 `1114111`、`55296`、`0` の `Char` | I6 |
| `chr 0x110000`、`chr (-1)` | `Prelude.chr: bad argument: 1114112`、`Prelude.chr: bad argument: (-1)` | I6 |
| `succ '\x10FFFF'`、`pred '\0'` | 「範囲の外の引数」の表の文面 | I6 |
| `toEnum 2 :: C`、`toEnum 3 :: C`、`toEnum (-1) :: C` | `Z`、`tag (3)` と `tag (-1)` を含む文面 | I6 |
| `[1, 2] !! 1`、`[1, 2] !! 2`、`[1, 2] !! (-1)` | `2`、`Prelude.!!: index too large`、`Prelude.!!: negative index` | I6 |
| `bracket` の本体と後始末の両方が投げる | 後始末の例外 | I7 |
| ``throwIO (N 1) `finally` throwIO (N 2)`` | `N 2` | I7 |
| `putStrLn "a"` の後の `throwIO (E 3)` | 標準出力 `a`、`mimoid: uncaught exception Main.E: E 3`、終了コード `1` | I8 |
| `exitWith (ExitFailure 3)`、`ExitFailure 255`、`ExitFailure 256`、`exitSuccess` | 終了コード `3`、`255`、`255`、`0`。文面なし | I8 |
| `throwIO (ErrorCall (error "nest"))` | `(exception while showing the message)` を含む文面、終了コード `1` | I8 |
| `length [throw (E 1), 2]` | `2` | I9 |
| `try (return (throw (E 1)))` | `Right`。中の値は、求めたときに投げる | I9 |
| `try (evaluate [throw (E 1)])` | `Right` | I9 |
| ``try (throwIO (E 1) `seq` return ())`` | `Right ()` | I9 |
| ``try (throw (E 1) `seq` return ())`` | `Left (E 1)` | I9 |
| `data R = R { x :: Int, y :: Int }` の `r = R { x = 1 }` を `evaluate` し、`x r` を求める | 例外にならない。`x r` は `1` | I9 |
| 同じ `r` の `y r` を、`RecConError` で `try` する | `Missing field in record construction y` と改行（場所を除く） | I5, I9 |
| ライブラリで、`E` を `F` で捕まえようとして通し、`E` で捕まえて投げ直し、外側で捕まえた後の `__mimoid_heap_in_use()` | `0` | I11 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、aarch64-apple-darwin と x86_64-unknown-linux-gnu のネイティブで期待のとおりになる。I8 のほかは、wasm でも同じになる。
- A2: 「調査した事項」の「型を調べないことによる違い」の 7 個のプログラムが、GHC と同じ出力と終了コードになる。
- A3: 既存の試験が通る。捕まえない例外で止まることを確かめる試験は、終了コード `1` と文面を期待するように直す。`mkIOError` を 3 引数で呼ぶ `languages/haskell/tests/adr0137.rs` の 216 行と 353 から 356 行は、4 引数に直す。
- A4: `main = putStrLn "a"` の実行形式の大きさと、`mimoid-hs` のビルドの時間を、変更の前後で `docs/benchmarks/` に記録する。大きさの増加は 64 KiB 以下とする（仮の値）。
- A5: `Data.Text` の `unpack` と、`map chr` を 100 万文字に適用する時間を、変更の前後で記録する。`unpack` は 5% を超えて遅くならない。

## テスト設計

`languages/haskell/tests/adr0190.rs` に次の試験を置く。
I8 のほかは、ネイティブと wasm の両方で動かす。

- `adr0190_i1_from_exception_checks_the_type`
- `adr0190_i2_other_types_pass_through`
- `adr0190_i3_thrown_value_is_kept`
- `adr0190_i4_type_reps_distinguish_modules_and_arguments`
- `adr0190_i5_builtin_failures_have_ghc_types`
- `adr0190_i6_out_of_range_arguments_throw`
- `adr0190_i7_cleanup_runs_once`
- `adr0190_i8_uncaught_exceptions_set_the_exit_code`
- `adr0190_i9_unused_failures_do_not_throw`
- `adr0190_i11_rethrown_values_are_released`

I2 と I3 は、`data` と `newtype` の両方で動かす。
[ADR 0186](0186-erase-haskell-newtype-constructors.md) の実装の後も、同じ試験を使う。
I10 は、ほかのフロントエンドの既存の試験で確かめる。

期待する文面は、GHC の出力から作り、版を試験のファイルに記す。

## トレードオフ

### 型の情報の持ち方

型ごとに 64 ビットの番号を付け、番号だけを比べる方法は速い。
しかし、番号が重なると、別の型の値を読む誤りに戻る。
例外を捕まえる回数は少ないと見込む（推測）ので、名前を比べる。

辞書の番地を比べる方法は、`P Int` のような適用した型で使えない。
辞書を、使う場所ごとに作るためである。

### 投げる値の形

組み込みの失敗だけを、種類の番号と文字列の小さいセルにし、捕まえる側で変換する案もあった。
`Prelude` は例外のモジュールに頼らずに済む。
しかし、`Throw` の値が二つの形になり、捕まえる全ての場所に変換が要る。
値の形は一つにする。

その代わり、例外を使わないプログラムでも、例外のモジュールを読む。
ビルドの時間がどれだけ延びるかは計っていない。

### 終了コード

[ADR 0167](0167-report-uncaught-exceptions.md) は、捕まえない例外の終了コードを `70` にそろえた。
同じ ADR は、フロントエンドが自分で作る実行形式を範囲の外とし、[ADR 0170](0170-report-numeric-failures.md) は、言語の終了コードに合わせることを別の ADR に任せた。
Haskell では GHC の `1` に合わせる。
`ExitCode` を使う golem と peg-hs のコマンドが、そのまま動くためである。

中間表現が止める失敗の終了コードは、`mimoid-hs` の実行形式では `70` にならない。
ホスト効果を使うモジュールは、`StaticLib` にして C の `main` とリンクし（`languages/common/src/cli.rs:57-93`）、停止命令で止まるためである。
aarch64-apple-darwin では、シェルから見た終了コードは `133` である。
`1` とは違うので、捕まえない例外と見分けられる。
ただし、`exitWith (ExitFailure 133)` とは見分けられない。

文面は、GHC に合わせない。
GHC の文面は版によって変わり、プログラムの名前とソースの場所を含むからである。

### 場所の無い文面

パターンの失敗の場所を出さないので、利用者は、関数の名前だけで原因を探すことになる。
場所を入れるには、GHC と同じ範囲の数えかたと、ソースのパスを下ろしに渡すことが要る。
golem と peg-hs は、この文面を読んで分岐しない。

### 範囲を調べる費用

`chr` は、呼ぶたびに比較が一つ増える。
標準ライブラリの復号は調べない組み込みを使うので、構文解析の速さは変わらない見込みである（推測）。
A5 で確かめる。

### ほかの言語と emet への影響

`Throw` に入れる値は、言語ごとのフロントエンドが決める。
Koka は文字列など、OCaml は構築子、F# と Scala は式の値を投げていて、この ADR はどれも変えない。

emet から見て変わるのは、三つである。

- `Typeable` のインスタンスが、`HaskellInterface` の表に増える。
- `Exception e =>` を持つ関数の辞書に、`Typeable` が上位のクラスとして入る。
- Haskell の `chr` などが、範囲の外で例外を投げる。emet のプログラムは、失敗 `9` で止まる。

emet は、`System.IO.Handle` を名前で拒む（emet `3859b87` の `src/haskell_import.rs:2420`）ので、emet が使う mimoid の版を上げるときに、移した先の `Handle` の名前をその一覧に足す。

emet が `ErrorCall` のセルの形に頼る箇所は、emet `4d3ab5a` の `.rs` と `.hs` を検索した範囲では無い。

## 参考文献

- [仕様](../specifications.md)
- [ADR 0021](0021-mutable-arrays-loops-and-exceptions.md)
- [ADR 0137](0137-system-directory-and-io-error-for-peg-grammar.md)
- [ADR 0166](0166-expose-instances-in-haskell-interface.md)
- [ADR 0167](0167-report-uncaught-exceptions.md)
- [ADR 0170](0170-report-numeric-failures.md)
- [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)
- [ADR 0175](0175-make-haskell-integer-exact.md)
- [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md)
- [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)
- [ADR 0186](0186-erase-haskell-newtype-constructors.md)
- [ADR 0188](0188-make-haskell-rational-exact.md)
- [ADR 0196](0196-write-haskell-handles-to-their-own-files.md)（提案中）
- Simon Marlow, "An Extensible Dynamically-Typed Hierarchy of Exceptions", Haskell Workshop 2006（本文は未取得）
- [Control.Exception](https://hackage.haskell.org/package/base/docs/Control-Exception.html)（未取得。値は手元の GHC で確かめた）
