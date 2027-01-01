# ADR 0183: golem と peg-hs が使う GHC 拡張の構文と意味に対応する

Status: superseded-pending {"changes":[{"part":"「型とデータ構造」の `Pred` の段落と、`Scheme` の `equalities` の段落","by":["docs/adr/0221-support-the-rest-of-ghc2021.md"],"kind":"replace"},{"part":"2 節の、型変数が現れてよい位置、誤りにするクラス、`newtype` を包む表現を変えないという段落、2 節と 5 節の導出したインスタンスの文脈、不変条件の表の `deriving newtype (Monad)` の行","by":["docs/adr/0221-support-the-rest-of-ghc2021.md"],"kind":"replace"},{"part":"7 節、8 節、10 節の制約の解きかた、9 節の型の演算子のうち種の `*`、10 節の、クラスの宣言とインスタンスの宣言の `~` を誤りにすること","by":["docs/adr/0221-support-the-rest-of-ghc2021.md"],"kind":"replace"},{"part":"「GHC と違う点」の `MonoLocalBinds`、`GeneralizedNewtypeDeriving`、`TypeFamilies` の `~` の行と、「実装しないこと」の、GHC2021 に含まれる拡張の項目","by":["docs/adr/0221-support-the-rest-of-ghc2021.md"],"kind":"replace"},{"part":"3 節の、`~` を付けたパターンを遅延のままにする文と、遅延パターンの構文を足す文","by":["docs/adr/0223-read-the-rest-of-haskell-2010-patterns.md"],"kind":"replace"},{"part":"「実装しないこと」のうち、`GHC.Exts` の演算を増やすこと（後の ADR の 4 節の表の分を足す）","by":["docs/adr/0204-compile-alex-and-happy-output.md"],"kind":"supplement"},{"part":"「実装しないこと」の Template Haskell の対象外に関する記述","by":["docs/adr/0365-prepare-explicit-haskell-splice-expansions.md"],"kind":"supplement"},{"part":"9 節の型の上の計算のうちリテラルの計算と、10 節の閉じた型族・データ族・単射の注釈の拒否","by":["docs/adr/0341-support-the-haskell-extensions-that-golem-packages-need.md"],"kind":"replace"}],"depends":["docs/adr/0180-identify-haskell-classes-by-qualified-name.md","docs/adr/0186-erase-haskell-newtype-constructors.md","docs/adr/0189-tell-the-haskell-frontend-which-extensions-are-on.md","docs/adr/0221-support-the-rest-of-ghc2021.md"]}

## 文脈

mimoid の Haskell フロントエンドで、golem と peg-hs のソースを変えずに動かすことを目指す。
どちらも、Haskell 2010 に無い GHC の拡張を多く使う。

指示者は、2026-12-22 に、対応する拡張の範囲を次のように決めた。

- golem と peg-hs が使う拡張のうち、`TemplateHaskell` と `GADTs` のほかを全部支える。
- golem は `TemplateHaskell` をファイルの埋め込みだけに使うので、専用の仕組みに置き換える。
  この置き換えは `tett23/golem ADR 0779`で決める。

この ADR は、対応する拡張ごとに、支える範囲と意味を決める。
拡張の指定を mimoid に渡す方法は [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) で、C の関数の呼び出し（`ForeignFunctionInterface` と `CApiFFI`）は [ADR 0184](0184-call-c-functions-from-haskell.md) で決める。

`GADTs` を対象から外すと、golem を変えないかぎり `golem` コマンドは動かない。
この結果は、調査の節の「GADTs を使う箇所」に書く。
golem の側で `GADTs` を避ける変更は、`tett23/golem ADR 0780`（提案中）で決める。

## 調査した事項

調べた版は、mimoid `469abcf`、golem `22a95e26a`、peg-hs `3d6b7f2`、GHC 9.10.3 である。
調査は 2026-12-22 に、macOS の aarch64 で行った。

### 使う箇所の数

golem の `modules/` の 967 個と、peg-hs の `packages/`、`conformance/`、`wasm/` などの 198 個、合わせて 1,165 個のファイルを、GHC 9.10.3 の構文解析器で読み、構文を実際に使うモジュールを数えた。
両方のリポジトリで git が追う Haskell のファイルは 1,380 個で、残りの 215 個は数えていない。
数えていないのは、golem の `experiments/`、`scripts/`、`docs/` の 157 個と、peg-hs の `verification/`、`docs/`、`examples/` の一部の 58 個である。
どれも、製品のコードとそのテストには入らない。
peg-hs の `verification/TemplatesTranslatedProbe.hs` は、表に無い `StandaloneDeriving`、`DeriveGeneric`、`DefaultSignatures` を使う。
`TemplateHaskell` だけは、この方法で数えられなかったので、文字列の検索で数えた。
「製品」は `src`、`app`、`shared`、`src-plugins` の下の、試験の道具のほかのモジュールで、golem に 348、peg-hs に 67 ある。
「試験」は残りで、golem に 619、peg-hs に 131 ある。

| 拡張 | golem の製品 | golem の試験 | peg-hs の製品 | peg-hs の試験 |
| --- | ---: | ---: | ---: | ---: |
| `ImportQualifiedPost` | 297 | 536 | 0 | 0 |
| `OverloadedStrings` | 291 | 602 | 42 | 41 |
| `LambdaCase`（`\case`） | 205 | 230 | 42 | 20 |
| `DerivingStrategies` | 179 | 73 | 0 | 0 |
| `TupleSections` | 78 | 49 | 0 | 0 |
| `BangPatterns` | 20 | 1 | 5 | 0 |
| `TypeApplications` | 9 | 4 | 0 | 2 |
| `MultiWayIf` | 8 | 3 | 2 | 0 |
| `TemplateHaskell` | 8 | 0 | 0 | 0 |
| `ScopedTypeVariables` のパターンの型注釈 | 7 | 8 | 7 | 3 |
| `CPP`（宣言の数） | 6 | 13 | 1 | 1 |
| `DeriveFunctor` | 4 | 0 | 0 | 0 |
| 先頭の `forall` | 3 | 0 | 1 | 0 |
| `RankNTypes`（型の中の `forall`） | 3 | 1 | 1 | 1 |
| `GADTs` の書きかたの構築子 | 2 | 0 | 0 | 0 |
| `PatternSynonyms` | 2 | 0 | 1 | 0 |
| `ViewPatterns` | 1 | 0 | 1 | 0 |
| `DataKinds` | 1 | 3 | 0 | 0 |
| `GeneralizedNewtypeDeriving` | 1 | 0 | 0 | 0 |
| `DeriveFoldable`、`DeriveTraversable` | 1 | 0 | 0 | 0 |
| `TypeFamilies`（`~` だけ） | 1 | 0 | 0 | 0 |
| `MagicHash`、`UnboxedTuples` | 0 | 0 | 2 | 0 |
| `UnboxedSums` | 0 | 0 | 1 | 0 |
| `StaticPointers` | 0 | 0 | 1 | 0 |
| `KindSignatures` | 0 | 2 | 0 | 0 |
| `ExistentialQuantification` | 0 | 1 | 0 | 0 |
| `TypeOperators` | 0 | 1 | 0 | 0 |
| `NumericUnderscores` | 0 | 0 | 0 | 3 |
| `OverloadedLists`、`Strict`、`StrictData`、`NoImplicitPrelude` | 0 | 0 | 0 | 1 |

`DuplicateRecordFields` は、golem の製品と試験の 1 モジュールずつが宣言する。
golem の多くの箇所が、少ないモジュールに集まる拡張もある。
import をたどると、`GeneralizedNewtypeDeriving` を使う `Golem.Length` には golem の 174 モジュールが、`DeriveFunctor` を使う 4 モジュールには 130 モジュールが依存する（自分を含む）。

golem が固定する peg-hs は、上の表の `3d6b7f2` ではなく、その祖先の `14cf6ae` である。
同じ方法で `14cf6ae` の `packages/`、`conformance/`、`wasm/` などを数えると、196 個のうち 66 個が製品、130 個が試験である。
`14cf6ae` の製品は、`MagicHash`、`UnboxedTuples`、`UnboxedSums`、先頭の `forall` を使わず、`BangPatterns` を使うのは 3 個、`LambdaCase` を使うのは 41 個である。
試験で違うのは、どちらも 1 個ずつ少ない `OverloadedStrings`（40 個）と `LambdaCase`（19 個）だけである。
表のほかの数は同じである。
`14cf6ae` だけが使う拡張は無いので、この ADR が支える拡張は、どちらの版に合わせても足りる。

### 今の mimoid の結果

拡張ごとに小さなプログラムを書き、GHC と mimoid の両方でコンパイルして動かした。
プログラムは 104 本で、出力と終了コードが一致したのは 31 本である。
ほかに、どちらも誤りにしたものが 2 本ある。

| 拡張 | 今の mimoid |
| --- | --- |
| `OverloadedStrings`、`ImportQualifiedPost`、`\case`、`MultiWayIf`、`TupleSections`、`ViewPatterns`、`PatternSynonyms`、`DuplicateRecordFields`、`NoImplicitPrelude`、`UnboxedSums` | GHC と一致した。`PatternSynonyms` は、レコードの形の同義語でフィールドを更新する式だけが誤りになる |
| `\cases` | 構文の誤り |
| `BangPatterns` | 引数と `let` の `!` は一致した。構築子、組、リストのパターンの中の `!` は無視され、**値が GHC と違う** |
| `DerivingStrategies` | `stock` は一致した。`deriving newtype (Show)` は `stock` と同じ出力になり、**値が GHC と違う**。`Eq`、`Ord`、`Show`、`Enum`、`Bounded` のほかのクラスは誤りになる |
| `DeriveFunctor`、`DeriveFoldable`、`DeriveTraversable` | 誤り |
| `TypeApplications` | 誤り |
| `ScopedTypeVariables` | パターンの型注釈と、局所の型注釈は一致した。クラスの制約を持つ型変数を式の型注釈に使う `(minBound :: a)` は誤りになる |
| `RankNTypes` | 制約の無い `forall` は一致した。`forall` の中に制約があるか、結果の型が `forall` の変数に決まる式は誤りになる。型の検査は緩く、GHC が拒む `app (\x -> x + 1)`（`app :: (forall a. a -> a) -> Int`）を受け付ける |
| `KindSignatures` | 型の引数の種の注釈は一致した。`type T :: Type -> Type` は構文の誤り |
| `ExistentialQuantification`、`GADTSyntax`、`TypeOperators`、`TypeFamilies`、`DataKinds` | 構文の誤り |
| `NumericUnderscores` | 誤り |
| `CPP` | 条件の分岐は一致した。`__LINE__` は誤りになる。出力の対象が Linux か wasm でも `darwin_HOST_OS` を定義し、**macOS の分岐を選ぶ** |
| `MagicHash`、`UnboxedTuples` | peg-runtime の 9 モジュールは、変えずにコンパイルできた。`quotRemInt#`、`>#`、`C#` は無い |
| `StaticPointers` | `GHC.StaticPtr` が無い |
| `OverloadedLists` | 型の誤り |
| `Strict`、`StrictData` | 無視され、**値が GHC と違う** |

`BangPatterns` の誤りは、golem の `Golem.Layout.Japanese` など 3 モジュールと、peg-hs の `Peg.Runtime.Cbor` が使う形に当たる。
golem の `Golem.Length` は、`deriving newtype (Eq, Ord, Show, Num)` を使う。
`Show` を `stock` として扱うと、長さの表示が `3` ではなく `Sp {unSp = 3}` になる。

`CPP` の定義は、対象によらず `aarch64_HOST_ARCH` と `darwin_HOST_OS` に固定している（`languages/haskell/src/cpp.rs:47-48`）。

### newtype の表現

mimoid は、`newtype` の構築子を、`data` の構築子と同じように値を包むセルにする。
このため、`coerce (3 :: Int) :: N` を含むプログラムは SIGSEGV で終わり、`f (N _) = 1` に `error` を渡すと、GHC の `1` ではなく止まる。
`coerce` を使うのは、golem の試験の道具 `Golem.TestSupport.Watchdog` だけである。

### GADTs を使う箇所

golem の製品で `GADTs` を宣言するのは、次の 3 モジュールである。

| モジュール | 使いかた | 枝ごとの型の絞り込みが要るか |
| --- | --- | --- |
| `Golem.Emet.Host`（golem-emet） | `data HostRequest a where` に 14 個の構築子を持ち、構築子ごとに結果の型 `a` が違う | 要る |
| `Golem.Evaluate.Bundled`（golem-evaluate） | `HostRequest a` を `case` で分け、枝ごとに違う型の値を返す | 要る |
| `Golem.Cli.Help`（golem-cli） | `data SomeParserInfo where SomeParserInfo :: ParserInfo a -> SomeParserInfo` | 要らない。GHC2021 に含まれる `GADTSyntax` と `ExistentialQuantification` で足りる |

`HostRequest` は、Emet で書いた組み込みのコマンドが、組版の側に処理を頼むための型である。
頼む側は `runHostRequest handler LookupImportExports` のように呼び、構築子ごとに違う型の結果を受け取る。

製品の 348 モジュールのうち 23 が、import をたどると `Golem.Emet.Host` に依存する。
その中には、`golem` コマンドの `Main`、`Golem.Driver`、`Golem.Evaluate`、`Golem.Lsp.Server`、wasm の入り口が含まれる。
したがって、`GADTs` を支えず golem も変えなければ、残りの 325 モジュールは対象になるが、`golem` コマンドは動かない。

golem の側で避ける方法として、`HostRequest` の構築子を、`BundledHandler` のレコードのフィールドに置き換える案がある。
たとえば `LookupImportExports :: HostRequest ImportLookup` は、`lookupImportExports :: state -> (Either Diagnostic ImportLookup, state, [Diagnostic])` になる。
2 モジュールを書き換えて試し、`golem` コマンドの `Main` から import をたどった 364 モジュールが GHC の型検査を通った。
詳しくは `tett23/golem ADR 0780`（提案中）に書く。

ただし、`Main` は `Golem.Lsp.Server` も import する。
このモジュールは `lsp-types` の `SMethod` を使い、その構築子は結果の型を狭める。
このため、`HostRequest` を書き換えても、LSP のサーバーを含む `golem` コマンドは、`GADTs` 無しでは動かない。
`lsp-types` と `lsp` は、レンズとインスタンスを Template Haskell の splice でも作る。
したがって、`GADTs` を支えるだけでは、LSP のサーバーは動かない。

golem の試験では、golem-lsp の 9 モジュールが `GADTs` を宣言する。
LSP のライブラリ `lsp-types` のメッセージの型を、パターンで分けるためである。
外部のパッケージでは、`aeson`、`JuicyPixels`、`binary`、`lsp-types` のソースが、結果の型を狭める構築子か、型の等しさを得る照合を使う。
`toml-parser` と `vector` のソースには、その使いかたは見つからなかった。

### ほかの重い拡張の使われかた

`TypeFamilies` は、golem の `Golem.Typeset.PdfDct` の `unpack :: (J.PixelBaseComponent pixel ~ Word8) => …` だけが使う。
`PixelBaseComponent` は、外部のパッケージ JuicyPixels のクラスが持つ関連型である。

`DataKinds` は、golem の製品では、`Proxy @"golem/planFileMove"` のような型の文字列だけに使われる。
使うのは `Golem.Lsp.Server` だけである。
試験には、昇格した構築子 `'M.Method_Initialize` もある。

`StaticPointers` は、peg-hs の `Peg.Hooks` だけが使う。
このモジュールは、Cabal のビルドの設定（`Distribution.*`）を import する。

`OverloadedLists`、`Strict`、`StrictData`、`NoImplicitPrelude` は、生成したパーサーが、どの拡張の下でも動くことを確かめる試験のモジュール `Fixture.Extensions` だけが使う。

## 実装すること

次の節の順に実装する。
先に、黙って値が違うものを直す。
次に、多くのモジュールが依存するものを足す。

どの拡張も、[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) の分類の「意味を切り替える」か「構文を足す」に入れる。
「構文を足す」拡張は、宣言が無くても受け付ける。
`StaticPointers` は `static` を予約語にするので、「意味を切り替える」に入れる。

### 1. パターンの中の `!`

構築子、組、リスト、レコード、ビューパターンの中の `!p` は、外側の照合が成功した後、左から順に、その値を求めてから `p` と照合する。
前の位置の照合が失敗すれば、後の位置の値は求めない。
`let` と `where` の最も外側の `!` は、今と同じである。

### 2. `newtype` による導出

`deriving newtype (C)` は、元の型の `C` のインスタンスを使うインスタンスを作る。
インスタンスの各メソッドは、元の型のメソッドを、クラスの型変数が現れる位置で包むか外して呼ぶ。
型変数が現れてよい位置は、引数か結果そのもの、関数の引数と結果、リスト、組、`Maybe` の中である。
ほかの位置に現れるメソッドを持つクラスと、`Monad` のように型の構築子を取るクラスは、誤りにする。
元の型に `C` のインスタンスが無ければ、導出の位置の誤りにする。

方法を書かない `deriving` は、GHC と同じ方法を選ぶ。
`newtype` の宣言では、`Show` と `Read` のほかの、`stock` で導けないクラスに `newtype` を使う。
`Show` は、方法を書かなければ `stock` である。

この ADR では、`newtype` を包む表現を変えない。
[ADR 0186](0186-erase-haskell-newtype-constructors.md)を先に実装したときは、メソッドを包み直さず、元の型のメソッドをそのまま使ってよい。
ただし、元の型の辞書を丸ごと使ってはならない。
辞書は、上位クラスの辞書を含むからである。
上位クラスの辞書は、どちらの場合も `newtype` のインスタンスから作る。
たとえば、`Eq N` を手で書き、`Ord` を `deriving newtype` で導いたときは、`Ord N` の辞書の中の `Eq` は、手で書いた方になる。

[ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) は、`deriving` に書けるクラスを `Prelude` の対応するクラスだけに限った。
この ADR は、その決定のうち、`newtype` の宣言の導出についての部分を置き換える。
`newtype` の方法で導くときは、スコープにあるどのクラスも、修飾した名前で引いて受け付ける。
`stock` の方法で導けるクラスは、`Prelude` のクラスと、この ADR が足す `Functor`、`Foldable`、`Traversable` だけである。

### 3. `Strict` と `StrictData`

`StrictData` を有効にしたモジュールの `data` の宣言では、全てのフィールドを `!` があるものとして扱う。
`~` を付けたフィールドは遅延のままにする。
`newtype` には効かない。

`Strict` を有効にしたモジュールでは、関数の引数、`let` と `where` の束縛、`case` の枝、ラムダのパターンの最も外側に、`!` があるものとして扱う。
パターンの中には効かない。
トップレベルの束縛には効かない。
`~` を付けたパターンは遅延のままにする。
このため、遅延パターン `~p` の構文も足す。
今の文法は、Haskell 2010 の機能である `~p` を読まない。

### 4. `CPP`

`HaskellCompileOptions` に、出力の対象 `target` を足し、`CPP` の定義を対象から決める。

| 対象 | 定義する名前 |
| --- | --- |
| `aarch64-apple-darwin` | `darwin_HOST_OS`、`aarch64_HOST_ARCH` |
| `aarch64-unknown-linux-gnu` | `linux_HOST_OS`、`aarch64_HOST_ARCH` |
| `x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl` | `linux_HOST_OS`、`x86_64_HOST_ARCH` |
| `x86_64-pc-windows-gnu` など、mimoid が出す Windows の対象 | `mingw32_HOST_OS`、`x86_64_HOST_ARCH` |
| `wasm32-*` | `wasi_HOST_OS`、`wasm32_HOST_ARCH` |

`wasm32` では、`WORD_SIZE_IN_BITS` などの大きさの定義を今と同じ 64 ビットの値のままにする。
mimoid の Haskell の `Int` は、wasm でも 64 ビットだからである。
wasm の GHC は `Int` を 32 ビットにするので、ここは GHC と違う。

`target` を省いたときは、コンパイラを動かす環境の対象とする。

`__LINE__` は、その行の番号に、`__FILE__` は、ソースのパスの文字列リテラルに置き換える。

### 5. `Functor`、`Foldable`、`Traversable` の導出

`deriving (Functor, Foldable, Traversable)` に対応する。
導出するのは、最後の型引数についてのインスタンスである。
最後の型引数が現れてよいフィールドの型は、その変数そのもの、組、ほかの型の最後の引数、関数の結果である。
`Foldable` と `Traversable` では、関数の型は誤りにする。
`Foldable` は `foldr`、`foldMap`、`null` を、フィールドの並びの順に作る。
最後の型引数が無い型と、ほかの型の最後でない引数に現れるフィールドは、GHC と同じく誤りにする。
関数の引数に現れるフィールドも誤りにする。

### 6. `TypeApplications` と型変数の範囲

`@` の前に空白があり、後に空白が無いとき、`@型` を型の適用として読む。
`x@p` のように前にも空白が無いときは、今と同じくアズパターンである。
今の mimoid は `x @p` をアズパターンとして読むので、この読みかたは変わる。

`f @T` は、`f` の型の、最初のまだ決めていない型変数を `T` にする。
型変数の順序は、GHC と同じにする。

- 型注釈に `forall` があれば、その順である。
- 無ければ、型注釈に左から現れた順である。
  制約の中も数える。
- クラスのメソッドでは、クラスの型変数が先で、メソッドの型変数が後である。
- `data` のふつうの書きかたの構築子では、型の引数の順である。
- `where` の形の構築子では、書かれた型注釈の順である。
  `data P a b where P :: b -> a -> P a b` の `P @Int` は、`b` を `Int` にする。

`@_` は、その型変数を決めずに飛ばす。
型注釈の無い関数に `@T` を使うと、誤りにする。

`ScopedTypeVariables` では、先頭の `forall` で書いた型変数を、本体の式の型注釈と `@` の型の中でも使えるようにする。
その型変数の制約は、関数が受け取った辞書で満たす。

### 7. `RankNTypes`

型の中の `forall` を、今の「どの型とも合う型」ではなく、量化した型として扱う。
関数の引数と、構築子とレコードのフィールドに、量化した型を書ける。

- 量化した型の引数には、その型で検査した式を渡す。
  `forall` の変数を特定の型に決める式は、誤りにする。
- 量化した型の変数は、使う所ごとに新しい型を当てる。
- `forall a. C a => t` の値は、`C a` の辞書を引数に取る関数として渡す。
- 制約の無い量化した型の値の表現は、今と同じにする。
  peg-runtime の速さを変えないためである。
- `f $ x` は `f x` と同じに検査する。
  `runST $ do …` を通すためである。

量化した型を型変数に当てること（`Maybe (forall a. a)` など、`ImpredicativeTypes`）は、誤りにする。
関数の型の奥で量化を合わせること（`DeepSubsumption`）もしない。
どちらも、GHC 9.10.3 の GHC2021 では既定で無効である。

`Prelude` などの標準ライブラリで量化を外側に出して書いた `runST` などの型は、量化した型に書き直す。

`GHC.Exts.Any` は、利用者が名前を書いたときだけ、今と同じくどの型とも合う型として扱う。
`HaskellInterface` では、量化した型を新しい `Ty::Forall` で渡す。
今の Emet は `Any` を見て境界で扱えない型を見分けている（`tett23/emet ADR 0115`）ので、Emet が mimoid の版を上げるときに、`Ty::Forall` も同じく扱う必要がある。

### 8. 存在型と `GADTSyntax`

`data S = forall a. Show a => S a` と、`data S where S :: Show a => a -> S` の両方を読む。
構築子の制約の辞書は、構築子のフィールドの前に並べてセルに入れる。
パターンで分けた枝の中では、その辞書で制約を満たす。
存在型の変数が枝の外の型に出るときは、誤りにする。

`where` の形の構築子は、次の形だけを受け付ける。
結果の型が、宣言した型の構築子に、互いに違う型変数を並べたものである。
この形なら、`data` のふつうの書きかたに直せる。

結果の型の引数に型変数のほかを書いた構築子と、同じ型変数を二度書いた構築子は、`GADTs` が要る。
次の誤りにする。

```
constructor DeclareImport refines the result type to HostRequest (), which needs GADTs; GADTs is not supported (ADR 0183)
```

`HaskellCtorSig` に `is_existential` を足す。
辞書のフィールドを持つので、Emet などの呼び出し元は、この構築子の値を直接に作ることも分けることもしてはならない。

### 9. 種の注釈、型の演算子、`DataKinds`

`type T :: K` と `data T :: K where …`、型の中の `(t :: K)` を読む。
種は検査せず、書かれたものを捨てる。

型の演算子 `a + b` を、宣言と使う所で読む。
型の演算子には、同じ名前の優先順位の宣言を使う。

`DataKinds` では、型の中の文字列リテラル、自然数のリテラル、`'C`、昇格した構築子の名前を、引数の無い型として扱う。
同じ値のリテラルは、同じ型である。
型に同じ名前があるときは、`'` の無い名前を型とする。
`GHC.TypeLits` の `Symbol`、`KnownSymbol`、`symbolVal` を足し、文字列リテラルの型の `KnownSymbol` を満たす。
型の上の計算（`AppendSymbol`、`+` など）は支えない。

### 10. `~` と関連型

関数の型注釈の制約 `t1 ~ t2` に対応する。
クラスの宣言、インスタンスの宣言、量化した型の引数の中の `~` は、誤りにする。
呼ぶ側では、`t1` と `t2` が等しいことを求める。
関数の本体では、次の二つの形を仮定として使う。

- 片方が型変数なら、その変数をもう片方の型に置き換える。
- 片方が型族の適用なら、その適用をもう片方の型に書き換える。

どちらでもない形と、循環する形は、誤りにする。

`TypeFamilies` では、クラスの関連型と、トップレベルの `type family F a` と `type instance F T = U` に対応する。
同じ適用に当てはまるインスタンスが二つあれば、誤りにする。
閉じた型族（`type family F a where …`）、データ族、単射の注釈は、誤りにする。

### 11. `NumericUnderscores`

`1_000_000`、`0x_ff`、`1_0.0_1`、`1_e3` を、GHC と同じ値で読む。
`_` は、次の三つの位置に、続けていくつ書いてもよい。

- 数字と数字の間
- `0x`、`0o` の直後
- 指数の `e` の直前

ほかの位置に `_` を書いた形は、GHC と同じく数のリテラルとして読まない。

### 12. `\cases`

`\cases` は、いくつもの引数を取る枝を持つ関数である。
関数の定義をいくつも並べたときと同じ順に照合する。

### 13. `OverloadedLists`

有効にしたモジュールでは、リストの式と `[a ..]` の形を `GHC.IsList` の `fromListN`、`fromList` で、リストのパターンを `toList` で読む。
`GHC.IsList` のクラス `IsList` と、リスト、`Data.Map`、`Data.Set`、`NonEmpty` のインスタンスを足す。
要素の型は、上の関連型で書く。
型が決まらないときに、GHC と同じく、リストとは決めない。

### 14. `StaticPointers`

`StaticPointers` が有効なソースでだけ、`static` を予約語にする。
無効なソースでは、変数の名前として読む。

`static e` は、トップレベルの名前だけを使う式 `e` を取る。
型は、GHC と同じく `IsStatic p => p t` である。
局所の変数を使う `e` は誤りにする。
GHC は、局所の変数に依存しない `let` の変数も使えるが、mimoid では支えない。
`GHC.StaticPtr` の `StaticPtr`、`deRefStaticPtr`、`staticKey`、`staticPtrInfo`、`IsStatic` を足す。
`staticKey` の値は GHC と違ってよい。
同じプログラムの中では、`static` の位置ごとに違う値にする。
鍵から値を引く `unsafeLookupStaticPtr` は足さない。

### 15. レコードの形のパターン同義語の更新

`(T 1 2) {rb = 9}` のように、同義語のフィールドで更新する式は、同義語で分けてから、同義語で作り直す。
片方向の同義語のフィールドでの更新は、誤りにする。

### 支えないときの誤り

この ADR と [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) で支えない構文は、構文の誤りか、上で決めた誤りになる。
黙って違う意味に読むことはしない。
誤りの文面には、足りない拡張の名前を書く。

### 仕様書

`docs/specifications.md` に、拡張ごとの範囲と、GHC との違いの表を書く。

## GHC と違う点

| 拡張 | 違い |
| --- | --- |
| 全ての「構文を足す」拡張 | 宣言していなくても受け付ける |
| `KindSignatures`、`DataKinds` | 種を検査しない。GHC が種の誤りにするプログラムを受け付ける |
| `GADTs`、`TypeFamilies` に伴う `MonoLocalBinds` | 局所の束縛を今と同じく一般化する。GHC より多くのプログラムを受け付ける |
| `GeneralizedNewtypeDeriving` | 型の構築子を取るクラスは導けない |
| `DeriveFunctor` | 最後の型引数が関数の引数に現れる型は導けない。GHC は、引数の引数に現れる形を導く |
| `CPP` | wasm でも `Int` の大きさの定義は 64 ビットの値である |
| `MagicHash` | `GHC.Exts` の一部の演算だけがある |
| `StaticPointers` | `staticKey` の値が違う。`static e` の `e` で、閉じた `let` の変数を使えない |
| `TypeFamilies` の `~` | 関数の型注釈だけで使える |
| `PatternSynonyms` の `COMPLETE` | 読み飛ばす。mimoid は網羅の警告を出さない |

## 実装しないこと

- `TemplateHaskell`、`QuasiQuotes`、`GADTs`。
- `newtype` の値を包まない表現にすること。
  `coerce` が止まる誤りと、`newtype` のパターンが値を求めてしまう誤りは、[ADR 0186](0186-erase-haskell-newtype-constructors.md)で直す。
- 検証と実験のファイルだけが使う拡張。
  peg-hs の `verification/` を動かすかは、golem と peg-hs の製品が動いた後に決める。
- golem と peg-hs が使わない拡張。
  `StandaloneDeriving`、`MultiParamTypeClasses`、`DeriveGeneric`、`EmptyDataDeriving`、2 進のリテラルなど、GHC2021 に含まれるものも、使われていないので足さない。
- `GHC.Exts` の演算を増やすこと。
  peg-hs が使う演算は今もある。
- 外部のパッケージ（`lsp`、`JuicyPixels` など）が使う拡張。
- 足りない標準ライブラリの関数。
  拡張のために要るものだけを足す。
- `deriving (Read)`。
  Haskell 2010 の機能で、golem の試験の 2 モジュールが使う。

## 型とデータ構造

```rust
// languages/haskell/src/types.rs
pub enum Ty {
    Var(u32),
    Gen(u32),
    Con(String),
    App(Box<Ty>, Box<Ty>),
    /// `forall`-quantified argument or field type. Its variables are `Bound(depth, index)`.
    Forall(Box<Quantified>),
    Bound(u32, u32),
}

pub struct Quantified {
    pub nvars: u32,
    pub preds: Vec<Pred>,
    pub ty: Ty,
}

// languages/haskell/src/program.rs
pub struct HaskellCtorSig {
    pub name: String,
    pub arity: usize,
    pub fields: Vec<String>,
    pub scheme: Scheme,
    /// The constructor hides type variables, and dictionaries may precede its fields.
    pub is_existential: bool,
}

pub struct HaskellCompileOptions {
    // The fields of ADR 0189, and:
    /// The target whose names CPP defines. `None` is the host.
    pub target: Option<TargetTriple>,
}
```

等しさの制約は、`Pred` に入れず、`Scheme` に別に持つ。

```rust
pub struct Scheme {
    pub ngen: u32,
    pub preds: Vec<Pred>,
    /// The `t1 ~ t2` constraints of the signature.
    pub equalities: Vec<(Ty, Ty)>,
    pub ty: Ty,
}
```

`Pred` は、クラスの修飾した名前と型の組のままである（[ADR 0180](0180-identify-haskell-classes-by-qualified-name.md)）。
このため、[ADR 0166](0166-expose-instances-in-haskell-interface.md) の `HaskellInstanceSig` の `context: Vec<Pred>` は変わらない。
インスタンスの宣言の中の `~` は誤りにするので、`context` から漏れる制約も無い。
`Scheme` を読む呼び出し元は、`equalities` が空でない関数を、境界で扱えない関数として拒む必要がある。

## 不変条件

- I1: パターンのどの位置の `!` も、外側の照合が成功したときにだけ、その値を求める。
- I2: `deriving newtype (C)` で作ったメソッドの結果は、引数を元の型に外してから元の型のメソッドを呼び、結果を包んだ値に等しい。
  `C` の上位クラスのメソッドは、`newtype` のインスタンスのものである。
- I3: `Strict` と `StrictData` の下のプログラムは、意味が同じになる位置に `!` を書き、二つの拡張を外したプログラムと、結果が等しい。
- I4: 同じソースと対象の組について、`CPP` が選ぶ分岐は、コンパイラを動かす環境によらない。
- I5: 導出した `fmap`、`foldr`、`traverse` は、手で書いた同じ形のインスタンスと結果が等しい。
- I6: `f @T` の型は、`f` の型の最初の型変数を `T` に置き換えた型である。
- I7: 量化した型の引数に渡した式の型は、`forall` の変数を特定の型に決めない。
- I8: 存在型の構築子をパターンで分けた枝の型には、隠した型変数が現れない。
- I9: 結果の型を狭める構築子を含むソースは、コンパイルに成功しない。
- I10: `_` を含む数のリテラルの値は、`_` を除いたリテラルの値に等しい。
- I11: 等しさの制約を満たさない呼び出しは、コンパイルに成功しない。
- I12: `StaticPointers` が無効なソースで、`static` は変数の名前である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `f (Just !a) = 1` に `Just (error "x")` | 例外 | I1 |
| `f (Just !a) = 1; f Nothing = 0` に `Nothing` | `0` | I1 |
| `f (0, !a) = 1; f _ = 2` に `(1, error "x")` | `2` | I1 |
| `f (P !a !_)` に、2 番目が `error` の値 | 例外 | I1 |
| `deriving newtype (Show)` の `A 3` と `[A 3]` | `3` と `[3]` | I2 |
| `deriving stock (Show)` の `A 3` | `A 3` | I2 |
| `deriving newtype (Num)` の `A 1 + 2` | `A 3` に当たる値 | I2 |
| `f :: Ord a => a -> a -> Bool; f x y = x == y` に、手で書いた `Eq N`（いつも `False`）と `deriving newtype (Ord)` を持つ `N 1` と `N 1` を渡す | `False` | I2 |
| `deriving newtype (Monad)` | 誤り | I2 |
| `Strict` の下の、使わない引数の `error` | 例外 | I3 |
| `Strict` の下の、`(a, b)` の使わない `b` の `error` | 例外にならない | I3 |
| `Strict` の下の、`~x` の使わない `error` | 例外にならない | I3 |
| Linux を対象にした `#if defined(darwin_HOST_OS)` | 偽の分岐 | I4 |
| 構築子の無い型の `Functor` | 何も写さないインスタンス | I5 |
| 関数のフィールドを持つ型の `Foldable` | 誤り | I5 |
| `maxBound @Int` | `9223372036854775807` | I6 |
| `f @_ @Int` | 2 番目の型変数だけが決まる | I6 |
| 型注釈の無い関数の `@Int` | 誤り | I6 |
| `P @Int 1 'c'`、`P :: b -> a -> P a b` | `b` が `Int`、`a` が `Char` | I6 |
| `StaticPointers` が無効なソースの `f static = static + 1` | 変数として読む | I12 |
| 自分のクラス `C` の `deriving newtype (C)` | 元の型のインスタンスを使う | I2 |
| `app (\x -> x + 1)`、`app :: (forall a. a -> a) -> Int` | 誤り | I7 |
| `showBoth show 1 True`、引数の型は `forall a. Show a => a -> String` | `1True` | I7 |
| `f (S a) = a`、`S` は存在型の構築子 | 誤り | I8 |
| `data E a where I :: Int -> E Int` | 決めた文面の誤り | I9 |
| `data S where S :: Show a => a -> S` | 受け付ける | I8, I9 |
| `1_000`、`1__0`、`0x__ff`、`1_e3` | `1000`、`10`、`255`、`1000.0` | I10 |
| `1_`、`_1`、`1_.0` | 数のリテラルとして読まない | I10 |
| `(a ~ Int) => a -> Int` に `True` | 誤り | I11 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、期待のとおりになる。
- A2: 調査に使ったプログラムのうち、この ADR が支える範囲のものが、aarch64-apple-darwin と wasm32-wasip1 で GHC 9.10.3 と同じ出力と終了コードになる。
- A3: peg-hs の `peg-runtime` の 9 モジュールが、変えずにコンパイルでき、`Peg.Runtime.Internal` を使う計測の時間が、変更の前の 1.05 倍以下である。
  これは実装のときに一度だけ確かめる条件で、続けて守る予算にはしない。
- A4: golem のモジュールのうち、足りないライブラリに依存せず、`TemplateHaskell`、`GADTs`、C の関数の呼び出しに依存しないものを [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) の指定でコンパイルし、拡張を理由とする誤りが 0 個になる。
- A5: 既存の試験が通る。

## テスト設計

`languages/haskell/tests/adr0183.rs` に、不変条件ごとの試験を置く。
期待する値は、GHC 9.10.3 の出力を定数として書く。

| 拡張 | 試験 | 見るもの |
| --- | --- | --- |
| `BangPatterns` | `adr0183_i1_nested_bang_patterns` | 構築子、組、リスト、レコード、ビューパターンと、位置の全ての組 |
| `DerivingStrategies`、`GeneralizedNewtypeDeriving` | `adr0183_i2_newtype_deriving` | `Eq`、`Ord`、`Show`、`Num`、利用者のクラス |
| `Strict`、`StrictData` | `adr0183_i3_strict_and_strict_data` | 束縛の種類ごとの有効と無効 |
| `CPP` | `adr0183_i4_cpp_follows_the_target` | 全ての対象での分岐 |
| `DeriveFunctor` など | `adr0183_i5_derived_functor_foldable_traversable` | golem の `BlockOf` と `ItemOf` と同じ形の、互いに再帰する型 |
| `TypeApplications` | `adr0183_i6_type_application_order` | 関数、メソッド、構築子の型変数の順 |
| `ScopedTypeVariables` | `adr0183_i6_scoped_variables_in_annotations` | golem の `asEnum` と同じ形 |
| `RankNTypes` | `adr0183_i7_quantified_arguments_and_fields` | golem の `runTimedSpan` と `bookHasInline`、peg-runtime の `runST` の形 |
| 存在型、`GADTSyntax` | `adr0183_i8_existential_constructors` | 二つの書きかたの一致 |
| `GADTs` | `adr0183_i9_refining_constructors_are_errors` | golem の `HostRequest` の形 |
| `NumericUnderscores` など | `adr0183_i10_numeric_literals` | 正しい形と誤りの形 |
| `~`、`TypeFamilies` | `adr0183_i11_equality_constraints` | golem の `unpack` と同じ形の関連型 |
| `DataKinds` など | `adr0183_a2_type_level_literals` | `symbolVal (Proxy @"golem/x")` |
| `OverloadedLists` | `adr0183_a2_overloaded_lists` | `Fixture.Extensions` と同じ拡張の組 |
| `StaticPointers` | `adr0183_i12_static_is_a_name_without_the_extension` | 有効と無効での `static` |
| `StaticPointers` | `adr0183_a2_static_pointers` | `deRefStaticPtr` の値と、局所の変数の誤り |
| `\cases`、同義語の更新 | `adr0183_a2_cases_and_record_synonym_update` | 調査のプログラム |

A3 は `scripts/check-peg-runtime-mcor.sh` と、今ある peg-hs の計測で確かめる。
A4 は、golem の版を固定し、モジュールごとの誤りを拡張によるものとそうでないものに分けるスクリプトで確かめる。

## トレードオフ

### `GADTs` を外すこと

`GADTs` を外すと、型の推論に「枝ごとに違う型の等しさ」を持ち込まずに済む。
代わりに、golem の 23 モジュールが対象から外れ、`golem` コマンドは golem を変えるまで動かない。
この ADR の `~` は、関数の型注釈に書いた等しさだけを扱い、枝ごとの等しさは扱わない。
そのため、後で `GADTs` を足すときは、推論を広げる変更が別に要る。

golem の `HostRequest` に限れば、mimoid で支えるより、golem でレコードに書き換えるほうが小さい（`tett23/golem ADR 0780`、提案中）。
しかし、LSP のサーバーを動かすには、`lsp-types` のために `GADTs` と Template Haskell の両方が要る。

### `newtype` を包まない表現にする案

包まない表現なら、`deriving newtype` は、元の型のメソッドを並べ直した辞書を作るだけになる。
`Monad` なども導け、`coerce` も直る。
しかし、`HaskellInterface` を使う Emet は、`newtype` を構築子のセルとして読むので、同時に変える必要がある。
この変更は [ADR 0186](0186-erase-haskell-newtype-constructors.md)に分け、この ADR はそれを待たずに実装できるようにする。

### 使われていない拡張も足す案

GHC2021 の全てを支えれば、拡張の一覧の説明が短くなる。
しかし、試験と意味の決定が増え、golem と peg-hs が動く時期は早まらない。

### 使う所の少ない拡張まで支えること

`StaticPointers` を支えても、`Peg.Hooks` は Cabal のライブラリが無いので動かない。
`OverloadedLists` と `Strict` は、一つの試験のためだけに要る。
`DataKinds` は、golem-lsp が外部の `lsp` を使えるようになるまで役に立たない。
指示者の決定に従って範囲に入れるが、実装の順は後にする。

## 参考文献

- [GHC 9.10.3 User's Guide: Language extensions](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts.html)
- [Practical type inference for arbitrary-rank types](https://www.microsoft.com/en-us/research/publication/practical-type-inference-for-arbitrary-rank-types/)
