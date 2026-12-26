# ADR 0221: GHC2021 の残りの拡張に対応し、クラスの制約の解決を GHC に合わせる

Status: superseded-pending {"changes":[{"part":"「多引数のクラスと、引数の無いクラス」の、関数従属を足さないとする文、「実装しないこと」の `FunctionalDependencies` と `DefaultSignatures`、`UndecidableInstances` の分類、受けいれ条件 A1 の例外の `MultiParamTypeClasses fundep` と `generic default`","by":["docs/adr/0210-add-functional-dependencies-and-default-signatures.md"],"kind":"replace"},{"part":"「実装しないこと」の Template Haskell の対象外に関する記述","by":["docs/adr/0365-prepare-explicit-haskell-splice-expansions.md"],"kind":"supplement"},{"part":"「実装しないこと」の `Data` の導出と制約を返す型族","by":["docs/adr/0341-support-the-haskell-extensions-that-golem-packages-need.md"],"kind":"replace"}],"depends":["docs/adr/0180-identify-haskell-classes-by-qualified-name.md","docs/adr/0186-erase-haskell-newtype-constructors.md","docs/adr/0189-tell-the-haskell-frontend-which-extensions-are-on.md"]}

## 文脈

mimoid の Haskell フロントエンドで、golem と peg-hs だけでなく、一般の Haskell のコードも、ソースを変えずに動かすことを目指す。
[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) は、対応する拡張を golem と peg-hs が使うものに限り、GHC2021 に含まれる `MultiParamTypeClasses`、`StandaloneDeriving`、`DeriveGeneric` などを外した。
この範囲では、GHC2021 を前提に書かれた一般のコードは動かない。

残りの拡張のうち、多引数のクラスは、クラスの制約の型と、インスタンスの選びかたを変える。
0183 は、量化した型、存在型、`~` を、今の制約の型と解決の仕組みの上に足すと決めている。
0183 を先に実装すると、その部分を作り直すことになる。
0183 の実装はまだ始まっていない。
そこで、この ADR は、残りの拡張を足すことに加えて、0183 の決定の一部を、実装の前に置き換える。

調査では、拡張とは別に、Haskell 2010 の範囲の不足も見つかった。
制約を持つ局所の関数を一般化しないこと、導出したインスタンスの文脈が違うこと、型が後で決まる制約を早く誤りにすることである。
どれも、同じ解決の仕組みの一部なので、ここで直す。

## 調査した事項

調べた版は、mimoid `469abcf`、GHC 9.10.3 である。
コードの場所は、mimoid `0731243` のものである。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 拡張ごとの結果

GHC 9.10.3 の `languageExtensions` が返す GHC2021 と Haskell2010 の拡張の一覧から、拡張ごとに小さなプログラムを作った。
制約の解決、既定化、導出、`GHC.Generics` を調べるプログラムも加え、全部で 188 本を GHC と mimoid で動かした。

| 結果 | 数 |
| --- | ---: |
| 出力が同じ | 61 |
| GHC では動き、mimoid では誤りになる | 89 |
| 両方とも誤りになる | 30 |
| GHC では誤りになり、mimoid では動く | 8 |

両方で動いて出力が違うものは無かった。
時間の制限までにコンパイルが終わらないものも、誤りに数えた。
89 本には、0183 と [ADR 0184](0184-call-c-functions-from-haskell.md) が足す拡張のプログラムも入る。

GHC2021 の拡張は、次の三つに分かれる。

| 状態 | 拡張 |
| --- | --- |
| 今の mimoid で動く | `ConstrainedClassMethods`、`DoAndIfThenElse`、`EmptyCase`、`EmptyDataDecls`、`EmptyDataDeriving`、`ExplicitForAll`、`FieldSelectors`、`ImplicitPrelude`、`ImportQualifiedPost`、`InstanceSigs`、`ListTuplePuns`、`MonomorphismRestriction`、`NamedFieldPuns`、`NamedWildCards`、`PatternGuards`、`PolyKinds`、`RelaxedPolyRec`、`TraditionalRecordSyntax`、`TupleSections`、`TypeSynonymInstances` |
| 0183 か 0184 が足す | `BangPatterns`、`DeriveFunctor`、`DeriveFoldable`、`DeriveTraversable`、`ExistentialQuantification`、`ForeignFunctionInterface`、`GADTSyntax`、`GeneralizedNewtypeDeriving`、`KindSignatures`、`NumericUnderscores`、`RankNTypes`、`ScopedTypeVariables`、`StandaloneKindSignatures`、`TypeApplications`、`TypeOperators` |
| どちらでも動かない | `BinaryLiterals`、`ConstraintKinds`、`DeriveDataTypeable`、`DeriveGeneric`、`DeriveLift`、`HexFloatLiterals`、`MultiParamTypeClasses`、`PostfixOperators`、`StandaloneDeriving`、`StarIsType` |

`FlexibleContexts` と `FlexibleInstances` は、一部だけが動く。
関数の制約とインスタンスの頭では使えるが、上位のクラスの制約と、型が後で決まる場合と、重なりの指定で誤りになる。
Haskell2010 だけに入る拡張は、`CUSKs`、`DatatypeContexts`、`DeepSubsumption` である。
`DatatypeContexts` は構文の誤りになり、`DeepSubsumption` の 1 例は動いた。
`CUSKs` は種の推論の拡張で、mimoid は種を検査しないので調べていない。

### 一般のコードでの使われかた

golem の全体が固定する外部のパッケージ 157 個のソースを、試験とベンチマークを除いて、正規表現で数えた。
数は目安で、書きかたによる数え漏れと数え過ぎがある。

| 使う形 | パッケージの数 |
| --- | ---: |
| 型の引数が二つ以上のクラスの宣言 | 31 |
| `deriving instance` | 40 |
| `Generic` の導出 | 39 |
| `Data` の導出 | 33 |
| インスタンスの文脈の `~` | 25 |
| 関数従属（`FunctionalDependencies`） | 22 |
| `DefaultSignatures` | 21 |
| `Generic1` | 18 |
| `Constraint` の名前 | 12 |
| 種の `*` | 10 |
| `OVERLAPPING` などの指定 | 9 |
| `Lift` の導出 | 8 |
| `newtype` による `Monad` の導出 | 8 |
| `DeriveAnyClass` | 4 |
| クラスの宣言の上位の制約の `~` | 4 |
| 制約の組の型の別名 | 3 |
| 引数の無いクラス | 3 |
| 2 進のリテラル | 2 |
| `default` の宣言 | 2 |
| `DatatypeContexts` | 1 |

16 進の浮動小数点数のリテラルは、見つからなかった。
型変数でない引数を持つ上位のクラスは、正規表現で数えられなかったが、contravariant と vector にある（vector の `class (G.Vector Vector a, M.MVector MVector a) => Unbox a` など）。
クラスの宣言の `~` の例は、mono-traversable の `class (IsSequence t, IsString t, Element t ~ Char) => Textual t` である。

### 制約の型と解決

今の mimoid の制約 `Pred` は、クラスの名前と、型を一つだけ持つ（`languages/haskell/src/types.rs:194`）。
この形が、次の所に広がっている。

| 場所 | 今の扱い |
| --- | --- |
| 制約を読む処理（`languages/haskell/src/infer.rs:829`） | 型の引数が一つでなければ、`unsupported class context` の誤り |
| クラスの宣言（同 `:3955`） | 最初の型の引数だけを読み、残りを読み捨てる |
| 上位のクラス（同 `:3968`） | クラスの名前だけを残し、型を捨てる |
| インスタンスの宣言（同 `:4071`） | 型の引数が一つでなければ、`unsupported instance head` の誤り |
| 公開の `HaskellInstanceSig`（`languages/haskell/src/program.rs:58`） | `head: Ty` の一つ |
| 公開の `resolve_instance`（同 `:109`） | クラスの名前と型の一つを受け取る |

上位のクラスの型を捨てるので、`class C [a] => K a` は `class C a => K a` として扱われる。
`instance K Int` は、GHC では `C [Int]` を求めるが、mimoid では `no instance for 'C Int'` になった。
互いを上位に持つ `class D a => C a` と `class C a => D a` を、GHC は誤りにするが、mimoid は受け付けた。

辞書は、上位のクラスの辞書を並べ、その後にメソッドを並べた値である（`languages/haskell/src/lower.rs:2270`）。
この形は、クラスの引数の数によらない。

解決の処理 `solve`（`infer.rs:1067`）は、束縛の組ごとに、残った制約を次のように扱う。

- 型の頭が構築子なら、インスタンスを宣言の順に探し、最初に当てはまるものを選ぶ。
  当てはまるものが無ければ、すぐに誤りにする。
- 型の頭がまだ決まっていない変数なら、外側の束縛に送るか、辞書の引数にするか、既定の型を当てる。

最初の規則のため、次のプログラムが誤りになる。

| プログラム | GHC | mimoid |
| --- | --- | --- |
| `instance C [Char]` の下の `(\x -> let r = c [x] in if x == 'a' then r else "") 'a'` | `a` | `no instance for 'C [t2]'` |
| `instance C [Char]` の下の、型注釈の無い `r x = c [x]` と `r 'a'` | `a` | `no instance for 'C [t1]'` |

### 局所の束縛の一般化

mimoid は、トップレベルの関数だけを、制約を持つ型に一般化する（`infer.rs` の `infer_scc` の `allow_params = top && has_args`）。
局所の関数は、制約の無い型変数だけを一般化する。

| プログラム | GHC | mimoid |
| --- | --- | --- |
| `let f x = x + 1 in (f (1 :: Int), f (2.5 :: Double))` | `(2,3.5)` | 型の誤り |
| `h :: Show a => a -> String` の中の、制約を持つ局所の `s` を二つの型で使う | 動く | 型の誤り |
| 再帰する局所の `sm` を `Int` と `Double` で使う | `(6,6.0)` | 型の誤り |
| 型注釈の無い、互いに再帰する `ev` と `od` | `(True,True)` | `unsupported: mutually recursive overloaded bindings without signatures` |
| `TypeFamilies` の下で、外側の引数を使う局所の関数を、二つの型で使う | 型の誤り | 型の誤り |
| `TypeFamilies` の下で、外側の変数を使わない局所の関数を、二つの型で使う | 動く | 型の誤り |

最後の二行は、GHC では `TypeFamilies` が `MonoLocalBinds` を有効にすることによる。

単相性の制限は、今の mimoid でも GHC と同じ結果になった。
制限は、互いに再帰する束縛の組の全体にかかる。
`let { f = g; g x = if x > 10 then x else f (x + 1) }` の `g` を二つの型で使うと、GHC は型の誤りにする。
`let n = 3 in n + 1.5`、後の使用で `Double` に決まるトップレベルの `n = 3`、`(a, b) = (1, 2)` を確かめた。
`NoMonomorphismRestriction` は効かない。

### 既定化と曖昧な型

| プログラム | GHC | mimoid |
| --- | --- | --- |
| `2 ^ 10` と `1 / 4` の表示 | `Integer` と `Double` に決まる | 同じ |
| `show (read "1")` | 曖昧な型の誤り | 同じ |
| 利用者のクラス `C` の `c 3`（`instance C Integer` がある） | 曖昧な型の誤り | 動く |
| 利用者のクラス `P` の `p (1 / 2)`（`instance P Double` がある） | 曖昧な型の誤り | 動く |
| 多引数のクラスの `conv 3 True`（`instance Conv Int Bool` がある） | 曖昧な型の誤り | クラスを読めない |
| `default (Double)` の下の `print 3` | `3.0` | 構文の誤り |
| `f :: Show a => Int` | 型注釈が曖昧な誤り | 使った所で、曖昧な型の誤り |
| `class C a where c :: Int` | 型注釈が曖昧な誤り | 動く |
| 型族 `F` の下の `f :: F a -> Int` | 型注釈が曖昧な誤り | 構文の誤り |
| `OverloadedStrings` と `default (T)` の下の `print "x"`（`T` は `IsString` を持つ） | `T "x"` | 構文の誤り |

### 循環する制約

次の三つのプログラムは、制約を解く途中で、同じ制約に戻る。
GHC は、辞書が自分を参照する形で解く。
mimoid は、どれも 300 秒の制限までにコンパイルが終わらなかった。

| プログラム | GHC |
| --- | --- |
| `instance B Int => A Int` と `instance A Int => B Int` | 動く |
| `instance Show (f (Fix f)) => Show (Fix f)` を、制約を持つ関数の中で使う | 動く |
| 上位のクラスの制約を通って戻る形 | 動く |

`deriving instance Show (f (Fix f)) => Show (Fix f)` も、GHC では動く。
mimoid は、`deriving instance` を読めない。

mimoid の辞書は、引数の辞書をサンクに包んで渡し、フィールドもサンクに包む（`languages/haskell/src/lower.rs:2247-2262`、`:4295` から）。
互いに参照する二つの値を `let` で作るプログラム（`programs.txt` の `knot two way simulation`）は、macOS の aarch64 で GHC と同じ結果になった。
このため、辞書を互いに参照するサンクとして作れば、新しい実行時の仕組みは要らない。
wasm では動かしていない。

### 解決の大きさ

`instance C (a, a) => C a` は、解くたびに型が 2 倍になる。
GHC 9.10.3 の既定の深さの上限（200）では、200 秒の制限までに終わらなかった。

### インスタンスの重なり

mimoid は、先に宣言したインスタンスが、後のインスタンスにも当てはまるときに、`duplicate instance` の誤りにする（`infer.rs:4103-4119`）。
`C [Char]`、`C [a]` の順に宣言すると誤りにならず、最初に当てはまるものを選ぶ。

| プログラム | GHC | mimoid |
| --- | --- | --- |
| `instance {-# OVERLAPPABLE #-} C [a]` と `instance C [Char]` で、`c "a"` と `c [True]` | `str`、`list` | `duplicate instance` |
| `instance C [a]` と `instance {-# OVERLAPPING #-} C [Char]` で同じ使用 | `str`、`list` | `duplicate instance` |
| 指定の無い `C [a]` と `C [Char]` で、`c [True]` | `list` | `duplicate instance` |
| 指定の無い `C [a]` と `C [Char]` で、`c "a"` | 重なりの誤り | `duplicate instance` |
| `OVERLAPPABLE` の `C [a]` と `C [Char]` の下の `f :: [a] -> String; f = c` | 重なりの誤り | `duplicate instance` |

最後の行では、`a` が後で `Char` になりうるので、GHC は `C [a]` を選ばない。
同じ `c x` を、`instance C [a]` のメソッドの中に書くと、GHC は受け付ける。
メソッドの中では、そのインスタンス自身の制約 `C [a]` を仮定できるからである。

### 導出の文脈

mimoid は、導出したインスタンスの文脈に、型の引数の全部を並べる（`languages/haskell/src/derive.rs` の `head`）。
GHC は、フィールドの型から文脈を求める。

| プログラム | GHC | mimoid |
| --- | --- | --- |
| `data P a = P Int deriving (Show, Eq)` で、`Show` の無い `N` の `P N` を表示する | `P 1` | `no instance for 'Show N'` |
| `data F f a = F (f a) deriving (Show)` の `F (Just 1)` | `F (Just 1)` | `no instance for 'Show Maybe'` |
| `data T f a = T (Maybe a) [f] deriving (Show)` | 動く | 同じ |
| `data H f g a = H (f (g a)) deriving (Show)` の `H (Just [1])` | `H (Just [1])` | `no instance for 'Show Maybe'` |
| `data G f = G (f Int) deriving (Show)` | 導出の所で、インスタンスが無い誤り | 使う所で、`no instance for 'Show Maybe'` |
| `newtype Fix f = Fix (f (Fix f)) deriving (Show)` | 導出の所で、インスタンスが無い誤り | 使う所で、`no instance for 'Show Maybe'` |

### `Generic` の表現

GHC 9.10.3 の `Generic` の導出について、次のことを確かめた。

- 5 個の構築子の和は、`(A + B) + (C + (D + E))` の木になる。
  5 個のフィールドの積も、同じ形の木になる。
- `datatypeName`、`conName`、`conIsRecord`、`selName`、`isNewtype`、`moduleName` は、宣言のとおりの値を返す。
- `infixr 3 :*` の中置の構築子の `conFixity` は、`Infix RightAssociative 3` である。
- 正格のフィールドの `selSourceStrictness` は `SourceStrict`、`selDecidedStrictness` は `DecidedStrict` である。
- `Main` モジュールの `packageName` は `main` である。

## 0183 の決定のうち置き換えるもの

この ADR は、0183 の次の部分を置き換える。
表に無い部分は、0183 のとおりに実装する。

| 0183 の部分 | 0183 の決定 | この ADR の決定 |
| --- | --- | --- |
| 「型とデータ構造」の `Pred` の段落 | `Pred` は、クラスの名前と型の組のままにする。`HaskellInstanceSig` の `context` は変わらない | `Pred` は型の列を持つ。`HaskellInstanceSig` と `resolve_instance` も変える（「制約の型」） |
| 「型とデータ構造」の `Scheme` の `equalities` の段落 | 等しさの制約を `Scheme` だけに持つ。インスタンスの宣言の `~` は誤りなので、`context` から漏れる制約は無い | クラスとインスタンスも `equalities` を持つ |
| 2 節「`newtype` による導出」の、型変数が現れてよい位置と、型の構築子を取るクラスを誤りにする文 | 引数、結果、関数、リスト、組、`Maybe` だけに限る。`Monad` などは誤り | 役割の規則で決め、`Monad` なども導く（「導出」） |
| 2 節の「この ADR では、`newtype` を包む表現を変えない」から始まる段落 | [ADR 0186](0186-erase-haskell-newtype-constructors.md) が無くても実装する | 0186 を先に実装し、元の型のメソッドをそのまま使う |
| 2 節と 5 節の、導出したインスタンスの文脈 | 決めていない | フィールドの型から求める（「導出」） |
| 7 節、8 節、10 節の、制約の解きかた | 決めていない | 持ち越しと仮定の範囲の規則に従う（「制約の解決」） |
| 状態の行の `depends` | 0180 と 0189 | 0186 と、この ADR を加える（「0183 と合わせた実装の順」） |
| 9 節の型の演算子 | `*` を特に扱わない | 種の `*` を `Type` と読む（「種の `*`」） |
| 10 節の「クラスの宣言、インスタンスの宣言、量化した型の引数の中の `~` は、誤りにする」 | 三つとも誤り | クラスの上位の制約とインスタンスの文脈の `~` は受け付ける。量化した型の引数の中は誤りのまま。構築子の制約の `~` は、0183 に書かれていないので、`GADTs` が要る誤りと決める |
| 「GHC と違う点」の `MonoLocalBinds` の行 | 局所の束縛を今と同じく一般化する | GHC と同じ条件で、一般化を止める（「局所の束縛」） |
| 「GHC と違う点」の `GeneralizedNewtypeDeriving` の行 | 型の構築子を取るクラスは導けない | 導ける |
| 「GHC と違う点」の `TypeFamilies` の `~` の行 | 関数の型注釈だけで使える | クラスの上位の制約と、インスタンスの文脈でも使える |
| 「実装しないこと」の、GHC2021 に含まれる拡張の項目 | 足さない | この ADR で足すか、名前を挙げて拒む |
| 不変条件の表の `deriving newtype (Monad)` の行 | 誤り | 導く |

[ADR 0166](0166-expose-instances-in-haskell-interface.md) の次の部分も置き換える。

| 0166 の部分 | この ADR の決定 |
| --- | --- |
| `HaskellInstanceSig` の `head`、`resolve_instance` の引数 | 型の列にする |
| 「インスタンスを解く関数」の「照合は `find_instance` と同じ規則で行い、照合の処理を共有する。表の先頭から見て、最初に合ったインスタンスを選ぶ」 | 「インスタンスの選択」の規則で選ぶ。照合の処理は、これからも型推論と共有する |
| `HaskellDictError` と `HaskellInterface` の定義 | `Overlapping` と `family_instances` を加える（「型とデータ構造」） |
| 不変条件の表の「`C [Int]`、`C [a]` の順に宣言し、`C [Int]` を解く」の行の「先に宣言したインスタンス」 | 「インスタンスの選択」の規則に従う。重なりの指定が無ければ誤り |

採択するときに、0183 と 0166 のステータスに、この置き換えを記録する。

## 実装すること

### 制約の型

`Pred` は、クラスの修飾した名前と、型の列を持つ。
クラスの引数の数は、0 以上のどの数でもよい。
制約の引数の数がクラスの宣言と違えば、誤りにする。

上位のクラスは、クラスの名前ではなく、クラスの型変数を使った制約として持つ。
`class C [a] => K a` の `K` の辞書は、`C [a]` の辞書を持つ。
上位のクラスの循環は、GHC と同じく誤りにする。
上位の制約には、`Element t ~ Char` のような等しさも書ける。
クラスの制約を仮定すると、その等しさも仮定する。
インスタンスの宣言では、頭の型で等しさが成り立つことを確かめる。

インスタンスは、頭の型の列、文脈の制約、文脈の等しさ、重なりの指定を持つ。
メソッドの型は、クラスの型変数を宣言の順に先に並べ、メソッドの型変数を後に並べる。
0183 の `TypeApplications` は、この順に型を当てる。

辞書の形は変えない。
上位のクラスの辞書を宣言の順に並べ、その後にメソッドを並べる。
引数が一つのクラスだけを使うプログラムの辞書は、変更の前と同じである。
インスタンスのシンボルは、[ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) の形の、頭の型の部分に、型を順に `__` でつないで入れる。
引数が一つのときは、0180 のシンボルと同じになる。
二つのシンボルが同じになったときの扱いも、0180 に従う。

### 制約の解決

制約は、生まれた所の範囲と一緒に持つ。
範囲は、仮定する制約の組、仮定する等しさの組、その範囲で導入した固定の型変数を持つ。
範囲を作るのは、型注釈を持つ束縛と式、インスタンスのメソッド、量化した型の引数、存在型の構築子で分けた枝である。
インスタンスのメソッドの範囲は、文脈の制約と、そのインスタンス自身の制約を仮定する。
そのインスタンスの上位のクラスの辞書を作る範囲は、文脈の制約だけを仮定する。
自身の制約を仮定すると、作っている途中の辞書から、その上位の辞書を取り出してしまうからである。
範囲は入れ子になり、内側の制約は、外側の仮定も使える。

一つの制約を、次の順に解く。

1. 型の別名と型族の適用を、解けるだけ解く。
2. 同じ制約が仮定か、その上位のクラスにあれば、それを使う。
   内側の範囲の仮定を先に使う。
3. まだ決まっていない型変数を決めれば仮定と同じになりうるときは、持ち越す。
4. 「インスタンスの選択」の規則で、インスタンスを一つ選ぶ。
   選べたら、文脈の等しさを単一化し、文脈の制約を新しい制約として同じ範囲に加える。
5. 選べないときのうち、型変数が決まれば選べるようになるものは、持ち越す。
   そうでないものは、誤りの候補とする。

持ち越した制約は、その型変数のどれかが決まるたびに、もう一度解く。
誤りの候補は、その束縛の組の検査が終わってから報告する。
型の不一致の誤りがある組では、型の不一致を先に報告する。

仮定に等しさがある範囲の中では、その範囲の外で作った型変数を決めない。
決めかたが、その等しさに頼るかどうかにはよらない。
範囲の外の情報で決まるまで持ち越し、最後まで決まらなければ誤りにする。
ただし、その範囲で導入した型変数だけについての等しさは、数えない。

パターンで開いた辞書のクラスが、等しさを上位に持つと、この規則が効く。
`class (b ~ Int) => D b` の下で、`f t = case t of MkT _ -> True` は、次のとおりになる。
どれも GHC で確かめた。

| 構築子 | `f` の型注釈 | 結果 |
| --- | --- | --- |
| `data T b = D b => MkT b` | 無し | 誤り。結果の型を枝の中で決められない |
| `data T b = D b => MkT b` | `f :: T b -> Bool` | 動く |
| `data T = forall b. D b => MkT b` | 無し | 動く。`b` は枝の中だけの型変数である |

構築子の制約に `~` を直接に書いた `MkT :: (b ~ Int) => T b` は、結果の型を狭める構築子と同じ働きをする。
0183 が `GADTs` を拒むのに合わせ、`GADTs` の名前を挙げた 0183 の誤りにする。

### 循環する制約と、解決の上限

インスタンスの文脈を解く途中で、同じ範囲で解いている途中の制約と同じ制約が出たら、その制約の辞書を参照する。
辞書は、互いに参照するサンクの組として作る。
辞書のフィールドはサンクなので、辞書を作ること自体は止まらない。

型変数を含まない制約の循環する組は、[ADR 0162](0162-caf-global-thunk-cells.md) の CAF セルに置き、実行ごとに一度だけ作る。
型変数を含む組は、その辞書を引数に取る関数の中で、`let` で作る。
[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md) により、循環する値は解放されないので、後者は、関数を呼ぶたびにメモリを使う。

一度解いた制約の辞書は、同じ範囲の同じ制約に使い回す。

解決は、次のどれかを超えたら、誤りにして打ち切る。

- 文脈をたどる深さ。GHC の既定と同じく 200 とする。
- 一つの制約の型の、節の数。
- 一つの制約から始めて解いた制約の数。

後の二つの値は、段 2a で測って決め、仕様書に書く。
決めるときは、golem、peg-hs、調査のプログラムが使う最大の値の 10 倍より大きくし、超えたときに 10 秒以内に止まるようにする。
上限の誤りが出たら、ほかの候補を解き続けない。

`resolve_instance` は木を返すので、循環する辞書を返せない。
循環する制約には `TooDeep` を返す。
深さの上限 64 も、0166 のまま変えない。

### インスタンスの選択

GHC の利用者の手引きの規則に従う。

1. 制約に当てはまるインスタンスを全部集める。
2. 集めたものから、次の二つを満たす別の候補があるインスタンスを除く。
   別の候補の頭が、より特殊である。
   除くほうに `OVERLAPPABLE` か `OVERLAPS` があるか、別の候補に `OVERLAPPING` か `OVERLAPS` がある。
3. `INCOHERENT` でない候補がちょうど一つ残れば、それを選ぶ。
   残った候補が全て `INCOHERENT` なら、宣言の順で最初のものを選び、次の規則を見ずに終える。
   それ以外は、重なりの誤りにする。
   GHC は、`INCOHERENT` だけが残ったときにどれを選ぶかを決めていない。
4. 今は当てはまらないが、型変数を決めれば当てはまるインスタンスのうち、`INCOHERENT` でないものがあれば、選ばない。
   このとき、固定の型変数も、決まりうるものとして数える。
   まだ決まっていない型変数があれば持ち越し、固定の型変数だけなら重なりの誤りにする。
   仮定を先に使うので、`instance C [a]` のメソッドの中の `C [a]` は、この規則に当たらない。

`INCOHERENT` は `OVERLAPS` の働きも持つ。
頭が型変数の名前を除いて同じ二つのインスタンスは、今と同じく `duplicate instance` の誤りにする。
宣言の順は、`INCOHERENT` の場合のほかでは、結果に影響しない。

### 局所の束縛

局所の関数も、トップレベルの関数と同じ規則で一般化する。
制約を持つ型になった局所の関数は、辞書を引数に取る。
互いに再帰する束縛の組は、型注釈が無くても、組の全員が同じ制約の辞書を取る。

一般化するときは、一般化する型変数を含む制約を、辞書の引数にする。
`C [a]` のような、型変数だけでない制約も、インスタンスを選べなければ、そのまま推論した型に入れる。
一般化しない型変数だけの制約は、外側の束縛に持ち越す。

単相性の制限は、GHC と同じにする。
互いに再帰する束縛の組に、型注釈の無い、引数を書かない束縛か、パターンの束縛が一つでもあれば、組の全員について、制約を持つ型変数を一般化しない。
制約の無い型変数は一般化する。
`NoMonomorphismRestriction` が有効なら、この制限をしない。

`TypeFamilies`、`GADTs`、`MonoLocalBinds` のどれかが有効なら、局所の束縛のうち、閉じたものだけを一般化する。
閉じた束縛とは、自分の組の名前のほかに使う変数の全てが、次のどれかである束縛である。

- 型変数を外から受け取らない型の注釈を持つもの。その定義が外側の変数を使っていてもよい。
- トップレベルの束縛か、閉じた局所の束縛で、決まっていない型変数を型に残さないもの。

単相性の制限を受けたトップレベルの `n = 3` は、後の使用で型が決まるので、二つ目に当たらない。
型注釈を持つ束縛は、いつも一般化する。

一般化した局所の関数の使用が、全て同じ型と同じ辞書なら、下ろしは、その辞書を固定した一つの関数を作る。
結果は変わらず、今速く動いているプログラムに、辞書を渡す費用を足さないためである。
[ADR 0187](0187-call-local-haskell-functions-directly.md) の直接の呼び出しは、辞書の引数も数えて働く。

### 既定化

既定化は、トップレベルの束縛の組を全て検査した後と、一般化した型にも、外側の変数の型にも現れない型変数が残ったときに行う。
Haskell 2010 の 4.3.4 節の規則に従い、次の全てを満たす型変数だけを決める。

- その型変数は、`C a` の形の、引数が一つのクラスの制約だけに現れる。
- 少なくとも一つのクラスは、数値のクラスである。`OverloadedStrings` が有効なら、`IsString` でもよい。
- 全てのクラスは、GHC が標準のクラスとみなすものである。

GHC が標準のクラスとみなすものは、`Prelude` のクラスに `Ix`、`Alternative`、`MonadPlus`、`IsString` などを加えたものである。
正確な一覧は、実装のときに GHC 9.10.3 の `GHC.Builtin.Names` から写し、出所をコードに書く。

候補の型は、`default` の宣言があればその列、無ければ `Integer`、`Double` の順である。
全ての制約を満たす最初の候補を選ぶ。
`default ()` は、どの型も選ばない。
`default` の宣言は、一つのモジュールに一つだけ書ける。

どの候補にも決まらない型変数は、曖昧な型の誤りにする。
`c 3` のように、利用者のクラスが付いた型は、今は決まるが、GHC と同じく誤りに変わる。

型注釈の型から決まらない型変数があれば、宣言の所で誤りにする。
型族の引数だけに現れる型変数は、決まらない。
`f :: Show a => Int`、`f :: F a -> Int`（`F` は型族）、`class C a where c :: Int` のメソッドがこれに当たる。
`AllowAmbiguousTypes` が有効なら、この検査をしない。

### 誤りの位置と文面

どのプログラムを誤りにするかと、誤りの種類と、指す位置を GHC に合わせる。
文面は、GHC の文面を写さず、mimoid の今の文面を保つ。

位置は、制約を生んだ式、パターン、宣言の先頭の行と列である。
今の文面は、束縛の名前だけを `(in 'f')` のように示す。
これに、行と列を加える。

| 種類 | GHC の番号 | mimoid の文面 |
| --- | --- | --- |
| 当てはまるインスタンスが無い | GHC-39999 | `no instance for 'Show N'` |
| 仮定から導けない | GHC-39999 | `could not deduce 'Show a' from the context of the signature` |
| 曖昧な型 | GHC-39999 | `ambiguous type variable: cannot choose an instance for 'Show, Read'` |
| 重なり | GHC-43085 | `overlapping instances for 'C [Char]': C [a], C [Char]` |
| 制約の引数の数が違う | | `class 'Conv' takes 2 type arguments, but 1 is given` |
| 解決の上限 | | `solving 'C [a]' goes deeper than 200`、`solving 'C [a]' needs too large a type`、`solving 'C [a]' needs too many constraints` |

一つの組に誤りの候補が二つ以上あるときは、ソースの順で最初のものを報告する。

### 多引数のクラスと、引数の無いクラス

`class Conv a b where …`、`instance Conv Int String where …`、`class N where …` を読む。
多引数のクラスのインスタンスは、全ての引数の型で選ぶ。
関数従属は足さないので、一部の引数だけが決まった制約は、残りが決まるまで持ち越し、決まらなければ曖昧な型の誤りになる。

### `ConstraintKinds`

制約を表す型の別名を読む。
次の形に対応する。

- `type SE a = (Show a, Eq a)` のような、制約の組。組は入れ子にしてもよい。
- `type S = Show` のような、引数を省いたクラスの別名。
- `Constraint` の種の注釈。
- `data D (c :: Type -> Constraint) = D` のように、制約を型の引数に取り、制約としては使わない型。

別名は、制約を読むときに展開する。
`type Z a = (() :: Constraint)` のように、種を付けた空の組は、制約が無いことを表す。

型変数を頭に持つ制約（`forall a. c a => a -> b`）と、制約を返す型族は、誤りにする。
調べた 157 個のうち、`c a =>` の形を使うのは、constraints、row-types、reflection、contravariant の 4 個だけであった。

### 導出

導出したインスタンスの文脈は、フィールドの型から求める。
全てのフィールドの型に、導くクラスの制約を求め、インスタンスで簡単にした残りを文脈にする。
再帰する型では、文脈が変わらなくなるまで繰り返す。
残りの引数が、`Show a`、`Show (f a)`、`Show (f (g a))` のように、型変数とその適用だけでできていれば、文脈に入れる。
`Show N` や `Show (f Int)` のように型の構築子を含む残りがあれば、導出の所の `no instance` の誤りにする。
このため、`newtype Fix f = Fix (f (Fix f)) deriving (Show)` は誤りで、`deriving instance Show (f (Fix f)) => Show (Fix f)` と書く必要がある。

`StandaloneDeriving` の `deriving instance 文脈 => C T` は、書いた文脈をそのまま使う。
`deriving stock instance`、`deriving newtype instance` も読む。
`deriving instance Show (T Int)` のように、頭の型の引数を決めてもよい。
導く型の構築子が、全てスコープに無ければ誤りにする。

`newtype` による導出は、0186 で `newtype` を包まない表現にした後に実装する。
表現が同じなので、元の型のメソッドを、包まずにそのまま新しい辞書に並べる。
上位のクラスの辞書は、0183 のとおり、`newtype` のインスタンスから作る。
多引数のクラスでは、最後の引数の型を `newtype` にする。
これにより、`Functor`、`Applicative`、`Monad`、`Alternative` なども導ける。

メソッドの型の中で、クラスの最後の型変数が現れてはならない位置は、GHC の役割の規則で決める。
次のどれかの引数に現れれば、誤りにする。

- 型変数を頭に持つ型の適用（`Traversable` の `f (t b)` など）。
- 型族の適用。
- 役割が `nominal` の型の引数（`Map` と `Set` の鍵など）。

型の引数の役割は、宣言から GHC と同じ規則で求め、`type role` の宣言があればそれに従う。

方法を書かない `deriving` のうち、`Read`、`Show`、`Generic`、`Data`、`Typeable`、`Lift` は、`newtype` の方法を選ばない。

### `DeriveGeneric`

`Generic` を導き、モジュール `GHC.Generics` を足す。
`Rep` は、0183 の 10 節の関連型として作る。
和と積の木は、数の半分で左右に分け、余りを右に置く。

`GHC.Generics` が公開するのは、次のものである。

- 型: `V1`、`U1`、`Par1`、`Rec1`、`K1`、`M1`、`:+:`、`:*:`、`:.:`、`Rec0`、`D1`、`C1`、`S1`、`R`、`D`、`C`、`S`、`Generically`
- クラス: `Generic`、`Datatype`、`Constructor`、`Selector`
- 種と値: `Meta`、`Fixity`、`FixityI`、`Associativity`、`SourceUnpackedness`、`SourceStrictness`、`DecidedStrictness`、`prec`

`Generic1`、`Rep1`、`from1`、`to1`、`Generically1` と、箱に入れない値の `URec` の仲間（`UInt`、`UChar` など）は、公開しない。
`import` で名前を指定すると、公開していない名前の誤りになる。

型の名前などの情報は、`'MetaData`、`'MetaCons`、`'MetaSel` を引数に持つ `M1` に入れる。
0183 の `DataKinds` と `KnownSymbol` を使い、`Datatype`、`Constructor`、`Selector` のインスタンスは、フロントエンドが用意する。
`packageName` は、いつも `main` を返す。
mimoid は、ソースがどのパッケージのものかを知らないためである。

基本のライブラリの型のうち、`Maybe`、`Either`、`Bool`、`Ordering`、リスト、`()`、7 個までの組に、`Generic` のインスタンスを足す。

### リテラル、後置の演算子、種の `*`

`BinaryLiterals` の `0b1011` と `0B1011` を読む。
0183 の `NumericUnderscores` は、`0b_1011` にも働く。

`HexFloatLiterals` の `0x1.8`、`0x1.8p1`、`0x1p10`、`0xF.FFp-4` を読む。
型は `Fractional a => a` で、値は、2 進の指数を使って正確に求めた有理数である。

`import Data.Kind (type Type)` のように、`import` と公開の一覧の名前の前の `type` を読む。
GHC2021 の `TypeOperators` が有効にする `ExplicitNamespaces` の機能で、mimoid は今は構文の誤りにする。

`PostfixOperators` では、`(e op)` を `(op) e` と同じに扱う。
`op` の型は、引数が一つの関数でもよい。

`StarIsType` が有効なら、種と型の中の `*` を `Type` と読む。
`NoStarIsType` が有効なら、`*` を型の演算子と読む。

`DatatypeContexts` の `data Eq a => T a = …` は、文脈を読み捨てる。
GHC は構築子に制約を付けるので、mimoid は GHC より多くのプログラムを受け付ける。

### 拡張の指定

[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) の分類に、次を加える。

| 分類 | 拡張 |
| --- | --- |
| 意味を切り替える | `MonomorphismRestriction`、`MonoLocalBinds`、`StarIsType`、`AllowAmbiguousTypes` |
| 構文を足す | `BinaryLiterals`、`ConstraintKinds`、`DatatypeContexts`、`DeriveGeneric`、`FlexibleContexts`、`FlexibleInstances`、`ExplicitNamespaces`、`HexFloatLiterals`、`MultiParamTypeClasses`、`NullaryTypeClasses`、`PostfixOperators`、`StandaloneDeriving`、`UndecidableInstances` |

「意味を切り替える」もののうち、`MonomorphismRestriction` と `StarIsType` は、宣言が無ければ有効である。
「構文を足す」拡張は、宣言が無くても受け付ける。

### 対応しないものの誤り

GHC2021 に入る拡張のうち、次のものは、使った所で名前を挙げて拒む。

| 使った形 | 文面 |
| --- | --- |
| `deriving (Lift)` | `deriving Lift needs TemplateHaskell, which is not supported (ADR 0221)` |
| `deriving (Data)` | `deriving Data is not supported (ADR 0221)` |
| `deriving (Generic1)` | `deriving Generic1 is not supported (ADR 0221)` |

`deriving (Typeable)` は、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) が読んで何もしないと決めている。

### 仕様書

[仕様](../specifications.md)に、制約の解決、インスタンスの選択、既定化、局所の束縛の規則、GHC2021 の拡張の対応の表、辞書を渡す約束の変更を書く。

## 一般のコードに役立つか

この ADR の項目は、全て一般の Haskell のコードに役立つ。
golem-layout だけのための項目は無い。
golem-layout が使うかどうかは、次のとおりである。
「使わない」は、golem-layout のソースと、それが直に使う toml-parser、prettyprinter に見つからなかったことを表す。

| 項目 | 一般のコード | golem-layout |
| --- | --- | --- |
| 多引数のクラス | 31 パッケージが宣言する。aeson、lens、vector、random などが使う | golem が使う外部の vector と primitive が宣言する。mimoid の側に `Data.Vector` を書けば要らない |
| 持ち越しとインスタンスの選択 | 型注釈の少ないコードの全般 | `Golem.Geometry` の `number` で要る |
| 局所の束縛の一般化 | Haskell 2010 の機能 | 要る所を調べていない |
| 既定化と曖昧な型 | Haskell 2010 の機能 | 要る所を調べていない |
| `~` を持つインスタンス | 25 パッケージ | toml-parser が使う |
| 重なりの指定 | 9 パッケージ | toml-parser が使う |
| 導出の文脈 | 使っていない型の引数を持つ型の全般 | 要る所を調べていない |
| `StandaloneDeriving` | 40 パッケージ | 使わない |
| `Monad` などの `newtype` による導出 | 8 パッケージ | toml-parser が使う |
| `DeriveGeneric` | 39 パッケージ | toml-parser と prettyprinter が使う |
| `ConstraintKinds` | 12 パッケージ | 使わない |
| 種の `*` | 10 パッケージ | 使わない |
| 型変数でない引数を持つ上位のクラス | contravariant、vector など | vector の `Unbox` が使う |
| クラスの宣言の `~` | 4 パッケージ | primitive が使う |
| `BinaryLiterals`、`HexFloatLiterals`、`PostfixOperators`、`DatatypeContexts` | 使う所は少ない。GHC2021 か Haskell2010 の全体に対応するために足す | 使わない |

## emet と実装中の ADR への影響

### mimoid の公開の型

`Pred`、`HaskellInstanceSig`、`HaskellDictError`、`resolve_instance` の形が変わる。
辞書の渡しかた（`scheme.preds` の順に、先頭の引数として渡す）と、`HaskellDict` の形は変わらない。

型変数を含まない制約について、`resolve_instance` は、文脈の `~` を、両辺が同じ型かで判定する。
文脈の `~` だけに現れる型変数があれば、等しさから決める。
型族を使う文脈も解けるように、`HaskellInterface` に型族の等式の表を加える。

### 0180

[ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) は実装中で、同じ `Pred`、`ClassInfo`、`InstInfo` のクラスの名前を、修飾した名前に変える。
この ADR の変更は、0180 をマージした後に始める。
0180 の、クラスの名前、スコープ、再公開の決定は変えない。

### emet

emet の三つの ADR への影響を、2026-12-23 の作業ツリーのコードで調べた。
0153 は実装の途中で、`3a849db` に、まだコミットしていない変更を載せた状態を読んだ。
0156 は、実装の作業ツリーが見つからなかったので、ADR の本文を読んだ。

| emet の ADR | 影響 | 要る直し |
| --- | --- | --- |
| `tett23/emet ADR 0153`（`3a849db` と未コミットの変更） | `src/haskell_import.rs` の 3 か所が `Pred` の `ty` を読む | 2026 行からの `hs_scheme_to_emet` は、`args` の全部を `ClassConstraint` の `args` に写す。2423 行からの `hs_scheme_boundary_ineligible_reason` は、`args` の全部を調べる。2661 行からの、制約を持つ関数を拒む文面は、`args` を並べて書く |
| `tett23/emet ADR 0155`（`e8a8e79`） | 決定への影響は無い。利用者が Emet で書くクラスの選択を決めるもので、mimoid の `Pred` に触れない。しかし、同じ作業ツリーの `src/haskell_import.rs` は 0153 の前の形で、2180 行、2501 行、2590 行が `Pred` の `ty` を読む | 2501 行からの境界の検査と、2590 行からの構築子の制約の検査は、`args` の全部を調べる。2180 行は 0153 と同じに直す。0153 と 0155 の両方をマージした後に、残った所をもう一度調べる |
| `tett23/emet ADR 0156` | 無い。Emet の標準のクラスの選択を決めるもので、mimoid の `Pred` に触れない | 無い |

0153 と 0155 の作業ツリーは、`resolve_instance` と `HaskellInstanceSig` を使っていない。
emet の `ClassConstraint` は、型の列をすでに持つ。
このため、emet の直しは、mimoid の版を上げる変更の中の、上の表の所と、`HaskellInterface` を分解する所（0153 の 2629 行）である。

循環する辞書を CAF セルに置くと、mimoid の出力の `cafs` に行ができる。
emet は、Haskell の関数を改名するが、`cafs` の中の名前を変えない。
このため、`cafs` に行があるモジュールは、emet で `E09008` の誤りになり、ビルドできない。
`tett23/emet ADR 0159` が、`cafs` を正しく改名して写すようにする。
循環する辞書を作る段 2a は、emet が使う mimoid の版を上げる前に、`tett23/emet ADR 0159` の実装を要る。

0183 の `equalities` が空でない関数は、0183 のとおり、境界で扱えない関数として拒む。

## 0183 と合わせた実装の順

0183 の実装は、この ADR の採択を待ってから始める。
二つの ADR を、次の段に分けて、一つの流れで実装する。
段ごとに PR を分け、それぞれで既存の試験を通す。
期待値を書き換える試験は、「既存の試験の期待値」に書く。

| 段 | 内容 | 前に要るもの |
| ---: | --- | --- |
| 1 | 制約の型を変える（「制約の型」）。引数が一つのクラスの結果は変わらない | 0180 |
| 2a | 制約の解決とインスタンスの選択。多引数のクラス、上位のクラス、重なりの指定、循環する制約、解決の上限 | 段 1 |
| 2b | 局所の束縛と既定化、曖昧な型の検査 | 段 2a、0189 |
| 2c | 誤りの行と列 | 段 2b |
| 3 | 制約の解決に触れない拡張: 0183 の 1、3、4、11、12、15 節と、この ADR のリテラル、後置の演算子、`import` の `type`、`DatatypeContexts`、「拡張の指定」の分類 | 0189。段 1、2 と並行してよい |
| 4 | 0183 の 6、7、8 節: `TypeApplications`、`RankNTypes`、存在型と `GADTSyntax` | 段 2b |
| | [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)（例外の型） | 段 4 |
| | 0186（`newtype` を包まない表現） | 0190 |
| 5 | 導出: 文脈、`StandaloneDeriving`、`newtype`（0183 の 2 節）、`Functor` など（0183 の 5 節）、「対応しないものの誤り」の `Lift`、`Data`、`Generic1` | 段 2b、0186 |
| 6 | 0183 の 9、10 節と、クラスとインスタンスの `~`、`ConstraintKinds`、種の `*` | 段 4、0189 |
| 7 | `DeriveGeneric` | 段 5、6 |
| 8 | 0183 の 13、14 節: `OverloadedLists`、`StaticPointers` | 段 6 |

段 2a で、範囲の仮定に等しさを持てる形にしておく。
段 6 は、その等しさを作る構文と型族を足す。
段 6 は、0190 と 0186 を待たずに始めてよい。

変える所は、主に `infer.rs`（4793 行）と `lower.rs`（4429 行）である（mimoid `d38130c`）。
変える行の数は見積もっていない。

### 0190、0186 との順

0190 は、0183 の 8 節（存在型）だけを要る。
0190 の「文脈」の順序の表も、8 節だけを挙げている。
しかし、0190 の状態の行の `depends` は、0183 の全体を指す。
0183 の導出は 0186 を要り、0186 は 0190 を要るので、このままでは依存が循環する。
`depends` には節を書けないので、採択のときに、次のとおり直す。

| ADR | 今の `depends` | 直した `depends` |
| --- | --- | --- |
| 0190 | 0173、0180、0183 | 0173、0180。段 4 を先に実装することは、この節に書く |
| 0186 | 0190 | 変えない |
| 0183 | 0180、0189 | 0180、0186、0189、0221 |
| 0221 | | 0180、0186、0189 |

### 既存の試験の期待値

段 2a と段 2b は、GHC と違う結果を期待している試験を書き換える。

- `languages/haskell/tests/adr0166.rs:212` は、指定の無い `C [Int]` と `C [a]` で、先に宣言した `C [Int]` を選ぶことを確かめる。
  新しい規則では重なりの誤りになるので、`Overlapping` を期待する形と、`OVERLAPPING` を付けて `C [Int]` を選ぶ形の二つに書き換える。
- `languages/haskell/tests/e2e.rs:902` の `adr0049_i1_ambiguous_type_is_error` は、`print []` の誤りを確かめる。
  結果は変わらないが、文面に行と列が入るので、段 2c で確かめる。

ほかに変わる試験があるかは、調べていない。
書き換える試験は、GHC で動かした結果と合わせて、PR に一覧を書く。

## 実装しないこと

- `TemplateHaskell`、`QuasiQuotes`、`GADTs`。
  0183 が対象から外している。
- `DeriveLift`、`Data` の導出、`Generic1` の導出。
  `Lift` は `TemplateHaskell` の型を要る。
  `Data` は 33 パッケージが導くが、`Data.Data` のモジュールの全体が要るので、別の ADR で決める。
- `FunctionalDependencies`、`DefaultSignatures`、`DeriveAnyClass`、`DerivingVia`、`QuantifiedConstraints`。
  GHC2021 に入っていない。
  前の二つのどちらかを使うパッケージは、157 個のうち 34 個ある。
  aeson、lens、free、comonad、random、indexed-traversable などは、両方を使う。
  外部のパッケージを丸ごと動かすには、この二つを決める次の ADR が要る。
- 型変数を頭に持つ制約と、制約を返す型族。
- 種の検査。
  `PolyKinds`、`StandaloneKindSignatures`、`CUSKs` は、書かれた種を読むだけである。
- インスタンスの停止の条件の検査。
  GHC は `UndecidableInstances` が無いと `instance Show a => C a` を拒むが、mimoid は受け付ける。
- `CUSKs` の種の推論と、`NamedWildCards` の検査。
  GHC は型注釈の `_a` を穴とみなして誤りにするが、mimoid は型変数として読む。
- `ExtendedDefaultRules`。
- 網羅、重複、使っていない制約などの警告。

## 型とデータ構造

```rust
// languages/haskell/src/types.rs
pub struct Pred {
    /// The class, qualified by the declaring module (ADR 0180).
    pub class: String,
    pub args: Vec<Ty>,
}

pub struct ClassInfo {
    pub name: String,
    pub module: String,
    pub module_sym: String,
    /// The number of type parameters. They are `Gen(0)`, `Gen(1)`, ... in `supers` and `methods`.
    pub params: u32,
    pub supers: Vec<Pred>,
    pub equalities: Vec<(Ty, Ty)>,
    pub methods: Vec<(String, Scheme)>,
    pub defaults: Vec<(String, usize)>,
}

pub enum Overlap {
    None,
    Overlappable,
    Overlapping,
    Overlaps,
    Incoherent,
}

pub struct InstInfo {
    pub class: String,
    pub module: String,
    pub ngen: u32,
    pub heads: Vec<Ty>,
    pub context: Vec<Pred>,
    pub equalities: Vec<(Ty, Ty)>,
    pub overlap: Overlap,
    // `sym`, `methods` and `supers` do not change.
}

// languages/haskell/src/infer.rs
/// Where a constraint was born: what may be assumed there.
struct Scope {
    parent: Option<ScopeId>,
    givens: Vec<Given>,
    equalities: Vec<(Ty, Ty)>,
    /// Variables of a lower level are not decided from `equalities`.
    level: u32,
}

struct Wanted {
    id: usize,
    pred: Pred,
    scope: ScopeId,
    level: u32,
    /// The expression, pattern or declaration that needs the constraint.
    origin: SourcePos,
}

// languages/haskell/src/program.rs
pub struct HaskellInstanceSig {
    pub class: String,
    pub module: String,
    pub ngen: u32,
    pub heads: Vec<Ty>,
    pub context: Vec<Pred>,
    pub equalities: Vec<(Ty, Ty)>,
    pub overlap: Overlap,
    pub core_symbol: String,
}

/// `family args = result`, from `type instance` or an associated type.
pub struct HaskellFamilyInstance {
    pub family: String,
    pub ngen: u32,
    pub args: Vec<Ty>,
    pub result: Ty,
}

pub struct HaskellInterface {
    // The fields of ADR 0166, and:
    pub family_instances: Vec<HaskellFamilyInstance>,
}

pub enum HaskellDictError {
    NoInstance(Pred),
    OpenType(Pred),
    TooDeep(Pred),
    /// More than one instance applies, and none is the most specific.
    Overlapping(Pred),
}

impl HaskellInterface {
    pub fn resolve_instance(&self, class: &str, args: &[Ty]) -> Result<HaskellDict, HaskellDictError>;
}
```

フィールドの名前と `Scope` の持ちかたは案で、実装のときに変えてよい。
公開の型（`program.rs` と `types.rs` の `Pred`）の形は、この ADR の決定である。

## CLI の呼び出しとヘルプ

オプションは変えない。
拡張は、0189 の `-X` で渡す。

## 不変条件

- I1: GHC が受け付け、この ADR と 0183 が支える機能だけを使うプログラムを、mimoid は受け付け、出力が GHC と同じである。
- I2: 選ぶインスタンスは、`INCOHERENT` の指定が無ければ、インスタンスの宣言の順と、制約を解く順によらない。
- I3: 制約を満たす型が一つに決まるプログラムの結果は、その型を型注釈に書き足しても変わらない。
- I4: 局所の束縛と、同じ定義を型注釈を付けてトップレベルに移したものは、外側の変数を使わないかぎり、同じ型で使える。
- I5: 引数を書かない、型注釈の無い束縛の値は、`MonomorphismRestriction` の下では、高々 1 回だけ計算される。
- I6: 既定化が選ぶ型は、`default` の宣言か既定の列にある型だけである。数値のクラスの制約が無い型変数と、標準でないクラスの制約を持つ型変数は、既定化で決まらない。
- I7: 導出したインスタンスの文脈は、フィールドの型から求まる制約だけを含む。
- I8: `newtype` で導いたメソッドの結果は、元の型のメソッドの結果に等しい。上位のクラスは、`newtype` のインスタンスを使う。
- I9: `to (from x)` は `x` に等しい。
- I10: 型変数を含まず、前提をたどる深さが 64 以下で、循環しない制約について、`resolve_instance` は、型推論が選ぶインスタンスの木を返す。
- I11: 引数が一つのクラスだけを使い、局所の束縛を二つ以上の型で使わないプログラムの mCore は、段 1 から段 2b の前後で、シンボルの名前を除いて変わらない。
- I12: 制約の解決は、どの入力でも、上限の誤りを出すか、解き終わる。
- I13: 同じ範囲で同じ制約に戻る解決は、辞書が自分を参照する形で成功する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `class N where n :: Int` と `instance N` | `n` が使える | I1 |
| `conv (3 :: Int) :: String` と `:: Bool` | 結果の型で、別のインスタンスを選ぶ | I1 |
| `length (conv (3 :: Int))` | 曖昧な型の誤り | I6 |
| `instance C [Char]` の下の `\x -> let r = c [x] in if x == 'a' then r else ""` | 受け付ける | I3 |
| `instance (a ~ Char) => C [a]` の下の `(\x -> c [x]) 'a'` | 受け付ける | I3 |
| `C [a]` と `C [Char]` を、二つの順に宣言する | 同じ結果 | I2 |
| 指定の無い `C [a]` と `C [Char]` の `c "a"`、`c [True]` | 重なりの誤り、`C [a]` | I2 |
| `OVERLAPPABLE` の `C [a]` と `C [Char]` の下の `f :: [a] -> String; f = c` | 重なりの誤り | I2 |
| `class (Element t ~ Char) => T t` の下の `T t =>` を持つ関数で、`Element t` の値を `Char` として使う | 受け付ける | I1 |
| `instance {-# OVERLAPPABLE #-} C [a]` のメソッドの中の `c x`（`x :: [a]`） | 自分のインスタンスを使う | I1 |
| 指定の無い `C [Int]` と `C [a]` をこの順に宣言した `c [1 :: Int]` | 重なりの誤り | I2 |
| `(read :: Read a => String -> a) "1" :: Int` | `1` | I1 |
| `class (b ~ Int) => D b` と `data T b = D b => MkT b` の下の `f t = case t of MkT _ -> True`。型注釈の有無を変える | 注釈が無ければ誤り、`f :: T b -> Bool` があれば動く | I1 |
| 同じ `f` で、`data T = forall b. D b => MkT b` | 注釈が無くても動く | I1 |
| `MkT :: (b ~ Int) => T b` | `GADTs` が要る誤り | I1 |
| 二つのモジュールの、同じ頭のインスタンス | `duplicate instance` | I2 |
| `let f x = x + 1` を `Int` と `Double` で使う | 受け付ける | I4 |
| `let (+++) = (+)` を `Int` と `Double` で使う | 型の誤り | I5 |
| 同じものに `NoMonomorphismRestriction` | 受け付ける | I4 |
| `TypeFamilies` の下で、外側の引数を使う局所の関数を二つの型で使う | 型の誤り | I1 |
| `GADTs` を宣言しただけのモジュールで、同じもの | 型の誤り | I1 |
| `MonoLocalBinds` の下で、型注釈を持つ局所の `g` を使う `h` を二つの型で使う。`g` は外側の引数を使う | 受け付ける | I1 |
| `MonoLocalBinds` の下で、トップレベルの `n = 3` を使う `h` を二つの型で使う | 型の誤り | I1 |
| `let { f = g; g x = … f … }` の `g` を `Int` と `Double` で使う | 型の誤り | I5 |
| `v 1 True`、`V` は多引数のクラスで `instance V Integer Bool` | 曖昧な型の誤り | I6 |
| `OverloadedStrings` と `default (T)` の下の `print "x"` | `T "x"` | I6 |
| 型族 `F` の下の `f :: F a -> Int` | 型注釈の誤り | I6 |
| `c 3`、`C` は利用者のクラスで `instance C Integer` | 曖昧な型の誤り | I6 |
| `default (Double)` の下の `print 3`、`default ()` の下の `print 3` | `3.0`、曖昧な型の誤り | I6 |
| `f :: Show a => Int` | 型注釈の誤り。`AllowAmbiguousTypes` があれば受け付ける | I6 |
| `data P a = P Int deriving Show` の `P N`、`N` に `Show` が無い | `P 1` | I7 |
| `data R a = R a [R a] deriving Show` | 文脈は `Show a` の一つ | I7 |
| `data T = T N deriving Show`、`N` に `Show` が無い | 誤り | I7 |
| `data H f g a = H (f (g a)) deriving Show` | 文脈は `Show (f (g a))` | I7 |
| `data G f = G (f Int) deriving Show`、`newtype Fix f = Fix (f (Fix f)) deriving Show` | 誤り | I7 |
| `newtype P a = P (Maybe a) deriving (Functor, Applicative, Monad)` | 受け付ける | I8 |
| `newtype` による `Traversable` の導出 | 誤り | I8 |
| 構築子が 0 個、1 個、2 個、5 個の型の `Generic` | `V1`、和の無い形、`:+:` が一つ、左 2 個と右 3 個 | I9 |
| フィールドが 0 個、1 個、5 個の構築子の `Generic` | `U1`、`S1` が一つ、左 2 個と右 3 個 | I9 |
| `resolve_instance` に、引数の数が違う型の列 | `NoInstance` | I10 |
| 文脈が大きくなり続けるインスタンス | 深さの誤り | I12 |
| `instance C (a, a) => C a` の `c 'a'` | 型の大きさの誤り。10 秒以内に止まる | I12 |
| 文脈が二つに分かれ続けるインスタンス | 制約の数か深さの誤り。10 秒以内に止まる | I12 |
| `deriving instance Show (f (Fix f)) => Show (Fix f)` の `print (Fix (Just (Fix Nothing)))` | `Fix (Just (Fix Nothing))` | I13 |
| `Fix` の `Eq` と `Ord` を同じ形で導き、`<` と `==` を使う | GHC と同じ | I13 |
| `instance B Int => A Int` と `instance A Int => B Int` | 動く | I13 |
| 制約を持つ関数の中で作る、循環する辞書 | GHC と同じ | I13 |
| 上位のクラスの制約を通って戻る形 | GHC と同じ | I13 |
| `resolve_instance` に、循環する制約 | `TooDeep` | I10, I12 |
| `0b1011`、`0B1`、`0b_11`、`0b`、`0b2` | `11`、`1`、`3`。後の二つは 2 進のリテラルとして読まない | I1 |
| `0x1.8p1`、`0x0.1`、`0x1p10`、`0xF.FFp-4` | `3.0`、`0.0625`、`1024.0`、`0.999755859375` | I1 |
| `(3 !)`、`(!) :: Int -> Int` は階乗 | `6` | I1 |

## 受けいれ条件

- A1: 調査に使った 188 本のうち、「実装しないこと」に当たるもののほかの全てで、GHC と mimoid の出力が一致し、GHC が拒むものは mimoid も同じ種類の誤りで拒む。
- A2: A1 のプログラムが、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A3: 0183 の A3（`peg-runtime` の計測が 1.05 倍以下）を、段 2b と段 5 の後に確かめる。
  これは実装のときに確かめる条件で、続けて守る予算にはしない。
- A4: 次のモジュールのコンパイルの `user` 時間を、段 2a の前と段 2b の後に 5 回ずつ測る。
  モジュールごとの中央値の和が、前の 1.2 倍以下である。
  これも、実装のときに一度だけ確かめる。
  - peg-hs の `peg-runtime` の 9 モジュール。
  - golem の `Golem.Layout.Hyphenation`、`Golem.Parser.SourceSettings`、`Golem.Project.Position`、`Golem.Syntax.Span`、`Golem.Syntax.Text`、`Golem.Unicode.CharClass`、`Golem.Unicode.FontMatchTable`。
- A5: 「既存の試験の期待値」で書き換えるもののほか、既存の試験が通る。

A1 で GHC と違ってよいのは、次の 11 本である。
名前は `programs.txt` のものである。

| プログラム | 理由 |
| --- | --- |
| `NamedWildCards plain` | 型注釈の `_a` を穴とみなさない |
| `undecidable tyvar head` | 停止の条件を検査しない |
| `DeriveLift`、`DeriveDataTypeable`、`generic1` | 導出を拒む |
| `constraint var headed` | 型変数を頭に持つ制約を拒む |
| `MultiParamTypeClasses fundep` | `FunctionalDependencies` を足さない |
| `generic default` | `DefaultSignatures` を足さない |
| `equality pattern outer variable`、`equality pattern outer variable annotated` | 構築子の制約の `~` を拒む |
| `printf literal` | `Text.Printf` がまだ無い。足した後は、曖昧な型の誤りになる |

`Typeable cast` は、0190 の後に一致する。
`depth limit small` は、GHC では深さの誤り、mimoid では型の大きさの誤りでよい。

## テスト設計

188 本のプログラムを、`languages/haskell/tests/fixtures/ghc2021/` に置く。
それぞれの隣に、GHC 9.10.3 の出力か、誤りの種類を書いたファイルを置く。
この ADR を起案した作業ツリーの `.wip/mimoid-0221/` に、`programs.txt`、`compare.py`、今の結果の `results.txt` がある。

`languages/haskell/tests/adr0221.rs` に、次の試験を置く。

| 試験 | 見るもの |
| --- | --- |
| `adr0221_i1_programs_match_ghc` | 188 本の比較 |
| `adr0221_i2_instance_order_does_not_matter` | 重なりのプログラムの宣言の順を、全ての並びに変えて比べる |
| `adr0221_i3_annotations_do_not_change_results` | 持ち越しのプログラムに、決まった型の注釈を足して比べる |
| `adr0221_i4_local_and_top_level_functions_agree` | 局所の関数をトップレベルに移して比べる |
| `adr0221_i5_restricted_bindings_are_shared` | 引数を書かない束縛が、二度計算されないこと |
| `adr0221_i6_defaulting` | 表の既定化の入力と、`default` の宣言 |
| `adr0221_i7_derived_contexts` | `HaskellInterface` の `instances` の `context` を見る |
| `adr0221_i8_newtype_deriving_of_monads` | 状態モナドと、手で書いた上位のクラス |
| `adr0221_i9_generic_round_trip` | 構築子とフィールドの数を、0 から 9 まで変える |
| `adr0221_i10_resolve_matches_inference` | 多引数のクラス、重なり、`~`、型族を含むインスタンス |
| `adr0221_i11_single_parameter_output_is_unchanged` | 代表のプログラムの mCore を、段 1 の前に採ったものと、シンボルの名前を除いて比べる。0180 の試験と同じ方法である |
| `adr0221_i12_solving_terminates` | 深くなる文脈、大きくなる文脈、枝分かれする文脈が、それぞれの上限で止まること |
| `adr0221_i13_cyclic_dictionaries` | 表の循環する制約を、aarch64-apple-darwin と wasm32-wasip1 で動かす |
| `adr0221_errors_name_the_place` | 「誤りの位置と文面」の表の種類ごとに、行と列 |
| `adr0221_unsupported_deriving_is_named` | 「対応しないものの誤り」の表 |

A4 の結果は、段 2b の PR に書く。

## トレードオフ

### 0183 をそのまま実装し、後で直す案

0183 を先に実装すれば、golem と peg-hs は早く動く。
しかし、量化した型、存在型、`~`、導出は、どれも制約の型と解決を使う。
後で `Pred` を変え、持ち越しを足すと、これらの下ろしと試験も直すことになる。
0183 の実装がまだ始まっていない今なら、順を変えるだけで済む。

### 多引数のクラスだけを足し、解決の仕組みを変えない案

`Pred` を型の列にするだけなら、変更は小さい。
しかし、多引数のクラスでは、引数の一部だけが先に決まることが多い。
持ち越しが無いと、`conv 3 :: String` のような式も、検査の順によって誤りになる。

### 局所の束縛を一般化しない案

GHC の `MonoLocalBinds` のように、局所の束縛をいつも一般化しなければ、推論は単純になる。
しかし、GHC2021 の既定では一般化するので、`let f x = x + 1` を二つの型で使う Haskell 2010 のプログラムが動かないままになる。

### 利用者のクラスの既定化を残す案

今の mimoid は、`c 3` のような式を受け付ける。
GHC に合わせると、今動くプログラムが誤りになる。
しかし、残すと、GHC が拒むプログラムに mimoid だけの意味を与える。
GHC に渡すと動かないコードを書けることになるので、GHC に合わせる。
`printf "%d" 3` のように、GHC でも拒まれる形だけが影響を受ける。

### `Pred` を型として持つ案

制約を `Ty` の一種にすれば、`ConstraintKinds` の型変数の制約（`c a`）も、同じ形で表せる。
しかし、全ての制約の処理が、頭がクラスかを調べることになる。
使うパッケージは 157 個のうち 4 個だけなので、クラスの名前を持つ形を選ぶ。
後で足すときは、`class` を、クラスの名前か型変数かの列挙に変える。

### 循環する制約を誤りにする案

循環を見つけて誤りにするだけなら、辞書の下ろしを変えずに済む。
しかし、`Fix` のような再帰する型の `Show` や `Eq` は、この形でしか書けない。
今の mimoid では、この形のコンパイルが終わらないので、どちらにしても循環を見つける処理は要る。

### この案の費用

制約を持ち越すので、誤りの報告は、束縛の組の検査が終わるまで遅れる。
持ち越した制約を、型変数が決まるたびに解き直すので、コンパイルの時間が増えうる。
待っている型変数ごとに制約を引けるようにし、A4 で時間を確かめる。

## 参考文献

- [GHC 9.10.3 User's Guide: Control over which extensions are on](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/control.html)
- [GHC 9.10.3 User's Guide: Instance declarations and resolution](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/instances.html)
- [GHC 9.10.3 User's Guide: Let-generalisation](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/let_generalisation.html)
- [GHC 9.10.3 User's Guide: Generic programming](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/generics.html)
- [Haskell 2010 Language Report](https://www.haskell.org/onlinereport/haskell2010/) の 4.3.4 節（曖昧な型と既定化）、4.5.5 節（単相性の制限）
- [OutsideIn(X): Modular type inference with local assumptions](https://www.microsoft.com/en-us/research/publication/outsideinx-modular-type-inference-with-local-assumptions/)
