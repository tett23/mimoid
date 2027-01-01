# ADR 0341: 前の ADR が外した Haskell の型族、`Data`、拡張のうち、golem の依存先が使うものを足す

Status: accepted-pending

## 文脈

mimoid は、[golem](https://github.com/tett23/golem) と、golem が依存する Hackage のパッケージを、ソースを変えずにコンパイルすることを目指している。
これまでの拡張の ADR は、golem と peg-hs のソースが使うかどうかで範囲を決めた。
そのため、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)、[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md)、[ADR 0221](0221-support-the-rest-of-ghc2021.md)、[ADR 0198](0198-complete-haskell-text-and-bytestring.md) は、依存先だけが使うものを「実装しないこと」に置いた。

この ADR は、その「実装しないこと」のうち、依存先を通すのに要るものを足す。
標準ライブラリの名前は `.wip/0339-add-the-base-names-that-golem-uses.md`（提案中）が、GHC の内部の名前は `.wip/0340-add-the-ghc-internal-modules-and-primops-that-packages-use.md`（提案中）が足す。

`TemplateHaskell` と `GADTs` は、扱うかどうかがまだ決まっていない。
この ADR は、二つに触れず、二つが無くても成り立つ範囲だけを決める。

## 調査した事項

調査は 2026-12-26 に、aarch64 の macOS で行った。
golem は `296d12489`、mimoid は `1466f636`、GHC は 9.10.3 である。

### 使う所

数えかたは、0339 の「数えかた」と同じである。
「届く」は、その機能を使うモジュールを、直接か間接に取り込む golem のモジュールの数で、試験を除く 407 個のうちの数である。
文字列で数えたので、実際に止まる数の上限の目安である。

| 機能 | 届く | 使うパッケージ | 今の決定 |
| --- | ---: | --- | --- |
| `Data.ByteString.Builder.Extra` | 97 | blaze-builder、cereal、conduit、websockets など。golem の `golem-lsp` と `golem-pdf` | 0198 が足さない |
| `Data.Data` のモジュール | 92 | aeson、attoparsec、lens、primitive など | 0221 が別の ADR に任せた |
| 単射の注釈を持つ型族 | 91 | lsp、random、vector | 0183 が誤りにする |
| データ族 | 91 | barbies、generic-lens-core、hashable、vector | 0183 が誤りにする |
| `Data.ByteString.Builder.Prim` | 58 | aeson、blaze-builder、cborg、xml-conduit | 0198 が足さない |
| `deriving Data` | 52 | aeson、attoparsec、http-client、scientific など | 0221 が範囲から外した |
| 関連型の既定の定義 | 51 | adjunctions、barbies、lens、random など | 今は誤り |
| 型の上の自然数と文字列の計算 | 51 | basement、crypton、random、row-types など | 0183 が支えない |
| `encodeUtf8BuilderEscaped` | 47 | aeson、xml-conduit | 決めた ADR が無い |
| 標準ライブラリと同じ名前のモジュール | 47 | time-compat | 下に書く |
| `Data.ByteString.Builder.Internal` の `runBuilder` など | 40 | cborg、conduit | 決めた ADR が無い |
| 閉じた型族 | 27 | base64、co-log-core、crypton、generic-lens-core、row-types など | 0183 が誤りにする |
| 制約を返す型族 | 27 | barbies、base64、co-log-core、generic-lens-core、row-types | 0221 が誤りにする |
| `TypeError` | 25 | base64、basement、crypton、lens など | 決めた ADR が無い |
| `Data.Type.Bool` | 6 | basement、generic-lens-core | 決めた ADR が無い |
| ASCII でない名前と演算子、`UnicodeSyntax` | 6 | constraints、row-types、transformers-base | 0189 が使うと誤りにする |
| `OverloadedLabels`、`GHC.OverloadedLabels` | 4 | lsp、row-types | 0189 が誤りにする |
| `NegativeLiterals` | 4 | basement、lsp-types | 0189 と [ADR 0233](0233-resolve-haskell-prefix-negation-by-fixity.md) が誤りにする |
| `RebindableSyntax` | 3 | basement | 0189 が誤りにする |
| 演算子の右に続く `$` で、量化した引数を渡すこと | 3 | crypton-asn1-encoding | 下に書く |

golem 自身のソースが直接に使うのは、`Builder.Extra` だけである。
`Data.Vector.Generic`、`Unboxed`、`Storable`、`Primitive` のどれかを取り込むモジュールは、88 個に届く。
これらは vector のソースからコンパイルすることになるので、データ族と単射の注釈が要る。

### 今の誤り

| ソース | 今の誤り |
| --- | --- |
| `type family F a where …` | `the closed type family 'F' is not supported (ADR 0183)` |
| 単射の注釈 | `the injectivity annotation of type family 'M' is not supported (ADR 0183)` |
| `deriving Data` | `deriving Data is not supported (ADR 0221)` |
| `import Data.ByteString.Builder.Extra` | `unknown module 'Data.ByteString.Builder.Extra'` |
| `NegativeLiterals`、`OverloadedLabels`、`RebindableSyntax` の宣言 | `extension … is not supported (ADR 0189)` |
| `α`、`≈` を名前や演算子に使う | 構文の誤り |

残りの二つは、決定ではなく、今の作りから来る誤りである。

- `` f n = n `seq` G $ \s k -> … `` は、`G` の欄が量化した型のとき、`a type variable cannot stand for the quantified type` の誤りになる。
  `G $ \s k -> …` だけなら通る。
  0183 の 7 節は「`f $ x` は `f x` と同じに検査する」と決めたが、`$` がほかの演算子の右に続くと、その扱いから外れる。
  crypton-asn1-encoding の `Data.ASN1.Get` の `ensure` がこの形である。
- time-compat の `Data.Time.Calendar.Types` を渡すと、`import cycle through module 'Data.Time.Calendar.Types'` の誤りになる。
  標準ライブラリの内部にも同じ名前のモジュールがある。
  渡したソースがそれを置き換え、標準ライブラリの `Data.Time.Calendar` が、渡したほうを取り込んで循環する。
  `Data.Map.Internal` という名前のモジュールを渡しても、標準ライブラリの中が誤りになる。

### GHC の結果

型族は次のとおりである。

| ソース | 結果 |
| --- | --- |
| `F Int = Bool; F (Maybe a) = a; F a = Char` で、`F Int`、`F (Maybe Int)`、`F Double` | `Bool`、`Int`、`Char` |
| 同じ形で、型変数のままの `F a` を `Char` として使う | 型の誤り。`a` が `Int` かもしれない |
| `E a a = Int; E a b = Char` で、`E a [a]` を `Char` として使う | 型の誤り |
| `Eqq a a = "same"; Eqq a b = "diff"` に、`Int Int`、`Int Bool` | `"same"`、`"diff"` |
| `Compat Int = Bool; Compat a = Bool` で、型変数のままの `Compat a` を `Bool` として使う | 通る。右辺が同じなら、上の等式を気にしない |
| `And` を `Data.Type.Bool` と同じ五つの等式で書き、`And a 'True` を `a` として使う | 通る |
| 制約を返す型族 `All Show '[a, b]` を文脈に書き、本体で `show` を使う | 通る |
| 使った型の結果が `TypeError` | 使った所で、書いた文面の誤り |
| `instance TypeError (…) => C (a -> b)` を使う | 使った所で、書いた文面の誤り |
| `x :: U Int` で、`U Int` が `TypeError` になる。`x` は使わない | 誤りにならない |
| 単射の注釈があり、二つの等式の右辺が同じ | 宣言の誤り |
| `data instance D Int` を二つ書く | 宣言の誤り |
| `2 + 3 * 4`、`5 - 2`、`Div 7 2`、`3 <=? 4`、`AppendSymbol "a" "b"` | `14`、`3`、`3`、`'True`、`"ab"` |
| `natVal` に `2 - 3`、文脈の `5 <= 4` | どちらも使った所の誤り |

`Data` は次のとおりである。
`data T a = A Int a | B { x :: a, y :: [a] } | a :+: a` を使った。

| 式 | 結果 |
| --- | --- |
| `dataTypeOf v` の表示 | `DataType {tycon = "Main.T", datarep = AlgRep [A,B,:+:]}` |
| `toConstr`、`constrFields`、`constrFixity`、`constrIndex` | `B`、`["x","y"]`、`Prefix`。`:+:` は `Infix`。番号は `1` から |
| `dataTypeOf (3 :: Int)` | `DataType {tycon = "Prelude.Int", datarep = IntRep}` |
| `toConstr` に、`Map`、`Text`、`Rational` の値 | `fromList`、`pack`、`:%` |
| 引数を持つ構築子に `fromConstr` | `fromConstr` の誤りの例外 |
| 構築子の無い型の `dataTypeOf` | `AlgRep []` |
| `data Ph a = Ph deriving Data` で、`Data` の無い型を `a` に当てて `toConstr`（GHC2021） | `Ph` |

残りは次のとおりである。

| ソース | 結果 |
| --- | --- |
| `toLazyByteStringWith (untrimmedStrategy 10 20) empty` で 50 バイト | 塊は `10`、`20`、`20` |
| `toLazyByteStringWith (safeStrategy 10 20)` で 50 バイトと、後ろに 1 バイトの列 | 塊は `10`、`20`、`20`、`1` |
| 3 バイト、`flush`、4 バイト | 塊は `3`、`4` |
| 1 バイト、`byteStringInsert` で 3 バイト、1 バイト | 塊は `1`、`3`、`1` |
| `RebindableSyntax` で、`fromInteger` が見えない所に `1` を書く | `Not in scope: 'fromInteger'` |
| `RebindableSyntax` で、`negate`、`==`、`ifThenElse` を自分で定義する | `-x`、数のパターン、`if` が、その定義を使う |
| `RebindableSyntax` で、`>>=` を自分で定義する | `do` が、その定義を使う |
| `RebindableSyntax` で、`enumFromTo` を自分で定義し、`[1 .. 5]` を書く | `Prelude` のものを使う |
| `NegativeLiterals` で、``-7 `mod` 3``、`abs -1`、`2 + -1`、`x-1` | `2`、`1`、`1`、引き算 |
| `NegativeLiterals` で、`minBound == (-128 :: Int8)`、`-0.0` | `True`、負の零 |
| `OverloadedLabels` で、`#foo`、`#x'`、`#_b`、`#"with space"` | `fromLabel` に、その文字列の型を渡した値。`#Y` と `#3` も読める |
| `OverloadedLabels` で、`f#y`、`f #y` | どちらも、`f` に `#y` を渡す式 |
| `x₁`、`xʰ`、`é`（合成文字つき）、`x٣`、`xⅧ`、`x²`、`名`、`ª` を変数の名前にする | 通る |
| `ǅ` を構築子の名前にする | 通る |
| `₁x`、`x😀`、合成文字で始まる名前 | 誤り |
| `UnicodeSyntax` が無いソースの `∷` と `→` | 誤り |
| `UnicodeSyntax` が無いソースの演算子 `≈` | 通る |
| 標準の containers にもある `Data.Map.Internal` を自分で書き、`Data.Map` と一緒に使う | どちらも使える |

## 実装すること

2 節の `TypeError` を型族の結果に使うことは、1 節に依存する。
ほかの節は、独立に実装できる。

### 1. 型族

#### 閉じた型族

等式を、書かれた順に調べる。
適用 `F t1 … tn` は、次の両方が成り立つ最初の等式で書き換える。

- 等式の左辺が、適用に合う。
- それより上の等式のどれもが、適用と離れているか、選んだ等式と両立する。

離れているとは、適用の型変数に何を当てても、左辺と等しくならないことである。
適用の中にある、まだ解けない型族の適用は、新しい型変数とみなす。
同じ適用には、同じ変数を使う。
`a` と `[a]` のように、自分を含む型を当てれば合うものは、離れているとしない。

両立するとは、二つの等式の左辺を同じにする当てかたが無いか、当てた後の右辺が同じことである。

どの等式も選べないときは、今の型族と同じく、型が決まるまで等しさを持ち越す。
左辺には、同じ変数を二度書ける。
等式の右辺で、同じ型族を使える。
書き換えは、今と同じく 200 段を超えると誤りにする。

#### 制約を返す型族

型族の結果に `Constraint` を使え、その適用を文脈に書ける。

使う側では、適用を書き換え、出てきた制約の組を、書いた順に解く。
証拠は、組と同じ順に辞書を並べた一つの値として渡す。
空の組 `()` では、中身の無い値を渡す。
書き換えられない間は、ほかの制約と同じく持ち越し、最後まで残れば誤りにする。

関数の本体では、文脈の適用が書き換えられるときだけ、中の制約を仮定として使う。

#### データ族

`data family D a` と、`data instance`、`newtype instance`、クラスの中の `data` を読む。
インスタンスごとに、別の代数的データ型を作る。
`D t` が等しいのは、引数が等しいときだけである。

- 構築子の型は、インスタンスの頭の型を結果に持つ普通の構築子の型である。
- `newtype instance` は、[ADR 0186](0186-erase-haskell-newtype-constructors.md) と同じく、包まない。
- `deriving` と、インスタンスに対する単独の導出を使える。
- 二つのインスタンスの頭が重なれば、誤りにする。
- `where` で構築子の型を書く形は、結果の型がインスタンスの頭と同じときだけ受け付ける。

#### 単射の注釈

`type family F a = r | r -> a` の注釈を読む。

- 宣言では、二つの等式の右辺が同じになる当てかたがあれば、その下で、注釈が決めると言う引数も同じであることを確かめる。右辺が、型変数だけか、型族の適用なら誤りにする。
- 推論では、`F a ~ F b` から、決まる引数の `a ~ b` を導く。`F a ~ T` で、`T` に合う右辺を持つ等式が一つに決まれば、その左辺の引数を導く。

#### 関連型の既定の定義

クラスの中の `type T a = [a]` と `type instance T a = [a]` を、既定の定義として読む。
インスタンスが `T` を書かないとき、インスタンスの頭の型を当てて使う。

#### 自然数と文字列の計算

`GHC.TypeLits` と `GHC.TypeNats` に、`+`、`*`、`-`、`^`、`Div`、`Mod`、`Log2`、`CmpNat`、`CmpSymbol`、`AppendSymbol`、`<=?`、`<=` を足す。
引数が全てリテラルになったときに、計算する。
自然数の大きさに限りは無い。
結果が負になる引き算と、`0` での割り算は、書き換えずに残す。

リテラルでない引数についての算術の法則は使わない。
`(n + 1) - 1` は、`n` と等しいとしない。
これは GHC と同じである。

`Data.Type.Bool` に、`If`、`&&`、`||`、`Not` を、GHC と同じ等式の閉じた型族として置く。
型の等しさ `==` は、`Data.Type.Equality` の名前なので、ここでは足さない。

### 2. `TypeError`

`GHC.TypeLits` と `GHC.TypeError` に、`TypeError` と `ErrorMessage (Text, ShowType, :<>:, :$$:)` を、`GHC.TypeError` には加えて `Assert` を置く。

`TypeError m` は、書き換えられない型族とみなす。
解くべき制約か、合わせるべき型の先頭に `TypeError m` が現れたら、`m` を文面にした誤りにする。

- `Text s` は `s`、`ShowType t` は型の表示、`:<>:` はつなぎ、`:$$:` は改行である。
- 誤りは、`<ファイル>:<行>:<列>: <文面>` の形で、制約か型を生んだ所を指す。二行目からは、4 文字下げる。
- `ShowType` に、まだ決まらない型変数があれば、その名前を書く。

型注釈に書いただけで、使われない `TypeError` は、GHC と同じく誤りにしない。
インスタンスの文脈の `TypeError` は、そのインスタンスを選んだときだけ誤りになる。

### 3. `Data` の導出と `Data.Data`

`Data.Data` に、GHC と同じ次の名前を置く。

| 種類 | 名前 |
| --- | --- |
| クラス | `Data (..)`。メソッドは `gfoldl`、`gunfold`、`toConstr`、`dataTypeOf`、`dataCast1`、`dataCast2`、`gmapT`、`gmapQl`、`gmapQr`、`gmapQ`、`gmapQi`、`gmapM`、`gmapMp`、`gmapMo` |
| 型の表現 | `DataType`、`mkDataType`、`mkIntType`、`mkFloatType`、`mkCharType`、`mkNoRepType`、`dataTypeName`、`DataRep (..)`、`dataTypeRep`、`isAlgType`、`dataTypeConstrs`、`indexConstr`、`maxConstrIndex`、`isNorepType` |
| 構築子の表現 | `Constr`、`mkConstr`、`mkConstrTag`、`mkIntegralConstr`、`mkRealConstr`、`mkCharConstr`、`constrType`、`ConstrRep (..)`、`constrRep`、`constrFields`、`constrFixity`、`constrIndex`、`showConstr`、`readConstr`、`Fixity (..)`、`ConIndex` |
| 組み立て | `fromConstr`、`fromConstrB`、`fromConstrM` |
| 補助 | `tyconUQname`、`tyconModule` と、`Data.Typeable` の全て |

`Data.Typeable` には、`gcast1`、`gcast2`、`typeOf1` を足す。

`deriving Data`、`deriving stock Data`、単独の導出を受け付ける。
導くものは、GHC と同じ次の四つと、最後の引数の種が `Type` のときの `dataCast1` か `dataCast2` である。

- `gfoldl` は、構築子に、欄を左から順に当てる。
- `gunfold` は、`constrIndex` で構築子を選び、欄の数だけ当てる。
- `toConstr` は、書いた順の番号、名前、欄の名前、中置かどうかを持つ構築子の表現を返す。
- `dataTypeOf` は、モジュールの名前で修飾した型の名前と、構築子の表現の一覧を返す。

文脈は、型変数の使いかたで決める。

- 引数を取らない型として欄に現れる型変数には、`Data` を求める。
- どの欄にも現れない型変数には、`PolyKinds` が有効なら `Typeable` だけを、無効なら `Data` を求める。GHC は、前の場合に種を決めず、後の場合に `Type` とするからである。
- `f Int` のように引数を取る型変数があれば、単独の導出が要るという誤りにする。

単独の導出では、書かれた文脈を使う。

次の型に、`Data` のインスタンスを置く。

- base の `Bool`、`Char`、数の型、`Ordering`、`()` と 7 個までの組、リスト、`Maybe`、`Either`、`NonEmpty`、`Ratio`、`Natural`、`Ptr`、`ForeignPtr`、`Version`、`Data.Monoid` と `Data.Semigroup` の包み、`Identity`、`Const`、`Compose`、`Proxy`、`Fixed`、`Void`。
- `Map`、`Set`、`IntMap`、`IntSet`、`Seq`、`Tree`。
- `ByteString`、遅延の `ByteString`、`ShortByteString`、`Text`、遅延の `Text`。
- `Data.Time` の型と、標準ライブラリの `Data.Vector` の `Vector`。

中の作りを見せない型では、GHC の版と同じ構築子の名前（`fromList`、`pack` など）を使う。

使わないプログラムの費用を増やさないため、インスタンスは `Data.Data` の側に置く。
`Data.Map` を取り込むだけのプログラムは、`Data.Data` を読まない。
`Data.Data` は、プログラムが使うモジュールの型についてだけ、インスタンスを読む。

### 4. バイト列の `Builder` の残り

次の三つのモジュールを足す。

- `Data.ByteString.Builder.Prim` に、bytestring 0.12.2.0 が公開する名前の全て。
- `Data.ByteString.Builder.Prim.Internal` に、`FixedPrim`、`BoundedPrim`、`size`、`sizeBound`、`runF`、`runB`、`fixedPrim`、`boundedPrim`、`(>$<)`、`(>*<)` など、同じ版の名前。
- `Data.ByteString.Builder.Extra` に、同じ版の名前の全て。

`FixedPrim` と `BoundedPrim` は、GHC と同じく、大きさと、番地に書く関数の組である。

```haskell
data FixedPrim a = FP !Int !(a -> Ptr Word8 -> IO ())
data BoundedPrim a = BP !Int !(a -> Ptr Word8 -> IO (Ptr Word8))
```

`primFixed` と `primBounded` は、残りが足りなければ新しい塊を求めてから書く。
`primMapByteStringBounded` などの列の関数は、一つの塊に続けて書く。

`toLazyByteStringWith` の塊の分けかたは、GHC と一致させる。
`Data.ByteString.Builder.Internal` には、`runBuilder`、`runBuilderWith`、`AllocationStrategy`、`untrimmedStrategy`、`safeStrategy`、`customStrategy` を足す。
`Data.Text.Encoding` には、`encodeUtf8Builder` に並べて `encodeUtf8BuilderEscaped` を足す。

`intHost` などの host の仲間は、低いほうのバイトから書く。
mimoid の対象は、どれもこの並びだからである。

### 5. `RebindableSyntax`、`NegativeLiterals`、`OverloadedLabels`

三つを、宣言を受け付ける拡張に移す。
どれも、意味を変える拡張として、宣言したモジュールだけに効かせる。

**`RebindableSyntax`** は、`NoImplicitPrelude` を含む。
次の構文は、その位置で見える名前を使う。
見える名前が無ければ、`Not in scope` の誤りにする。

| 構文 | 使う名前 |
| --- | --- |
| 整数、小数のリテラル | `fromInteger`、`fromRational` |
| 文字列（`OverloadedStrings` があるとき）、ラベル | `fromString`、`fromLabel` |
| 数のパターン | `==` と、上の名前。負の数では `negate` も |
| `-x` | `negate` |
| `if` | `ifThenElse` |
| `do` | `>>=`、`>>`、`fail` |

`[a ..]` などの範囲と、リストの内包表記は、変えない。
`deriving` が作るコードも変えない。

見える名前の型は、標準のものと違ってよい。
式は、名前を関数として当てた式と同じに検査する。

**`NegativeLiterals`** では、`-` の直後に数のリテラルが続き、`-` の直前が、名前、リテラル、閉じ括弧のどれでもないとき、二つを一つのリテラルとして読む。
値は、`negate (fromInteger n)` か `negate (fromRational r)` である。
パターンでも同じに読む。

**`OverloadedLabels`** では、`#` の直後に名前、数字、文字列のどれかが続くとき、ラベルとして読む。
`#` の直前が何かは問わない。
`f#y` は、`f` にラベル `#y` を渡す式になる。
`#x` は `fromLabel @"x"` である。
`GHC.OverloadedLabels` に、`class IsLabel (x :: Symbol) a where fromLabel :: a` を置く。

### 6. `$` の検査

`f $ x` を `f x` と同じに検査する決まりを、演算子の並びを優先順位で組み直した後の、全ての `$` に当てはめる。
ほかの演算子の右、括弧の中、別の `$` の右でも同じである。

GHC が誤りにする `G . id $ …` と `G $! …` は、今と同じく誤りにする。
`ImpredicativeTypes` は、使うパッケージが無いので足さない。

### 7. ASCII でない名前と `UnicodeSyntax`

名前と演算子の文字を、Unicode の一般カテゴリで分ける。

| カテゴリ | 扱い |
| --- | --- |
| `Lu`、`Lt` | 大文字。構築子、型、モジュールの名前を始める |
| `Ll`、`Lo` | 小文字。変数の名前を始める |
| `Lm`、`Mn`、`Nd`、`No`、`Nl` | 名前の二文字目からだけ使える |
| `Pc`、`Pd`、`Po`、`Sm`、`Sc`、`Sk`、`So` | 演算子の文字 |
| ほか | 名前にも演算子にも使えない |

ASCII の文字の扱いは変えない。
`_` は小文字、`'` と、`MagicHash` の `#` は、今と同じである。
カテゴリの表は、`Data.Char` の `generalCategory` と同じ版の Unicode から作る。
名前の正規化はしない。
`é` の二通りの書きかたは、GHC と同じく別の名前である。

記号の綴りは、仕様書の表のまま、`_x<文字コードの 16 進>z` を使う。

`UnicodeSyntax` があるソースでは、次の記号も読む。
無いソースでは、演算子の文字として読むので、GHC と同じく構文の誤りになる。

| 記号 | 同じ意味 | 記号 | 同じ意味 |
| --- | --- | --- | --- |
| `∷` | `::` | `→` | `->` |
| `⇒` | `=>` | `←` | `<-` |
| `∀` | `forall` | `★` | `*`（種） |

線形の矢印と、`Arrows` の記号は読まない。

### 8. 標準ライブラリと同じ名前のモジュール

モジュールを、名前だけでなく、出どころと名前の組で区別する。
出どころは、標準ライブラリか、渡したソースである。

- 標準ライブラリのモジュールの import は、いつも標準ライブラリのモジュールを指す。
- 渡したソースの import は、同じ名前の渡したソースがあればそれを、無ければ標準ライブラリのモジュールを指す。
- 暗黙の `Prelude` も、同じ決まりに従う。

二つのモジュールの型、クラス、関数は、別のものである。
名前が同じでも、混ぜて使うと型の誤りになる。
GHC で、パッケージの中のモジュールが、別のパッケージの同じ名前のモジュールを隠すときと同じである。

渡したソースが標準ライブラリと同じ名前で、標準ライブラリのほうもプログラムに残るときだけ、標準ライブラリのほうの記号に、出どころを表す印を付ける。
渡したソースの記号は変えない。

渡したソースどうしの同じ名前は、今と同じく誤りにする。
`external_symbols` が持つモジュールの扱いは変えない。

### 9. 仕様書と、前の ADR のステータス

[仕様書](../specifications.md)の、拡張の一覧、`TypeFamilies` の項目、名前の文字の決まり、標準ライブラリの表、同じ名前のモジュールの決まりを直す。

採択のときに、次の置き換えを `Status:` に記録する。

- 0183 の 9 節の、型の上の計算を支えないとする文のうち、リテラルの計算。10 節の、閉じた型族、データ族、単射の注釈を誤りにする文。
- 0189 の「宣言を拒む」の例の `RebindableSyntax` と `NegativeLiterals`。不変条件の表の `RebindableSyntax` の行。
- 0198 の「実装しないこと」の `Data.ByteString.Builder.Prim` と `Data.ByteString.Builder.Extra`。
- 0221 の「実装しないこと」の、`Data` の導出と、制約を返す型族。
- 0233 の、`NegativeLiterals` に対応しないこと。`LexicalNegation` は、対応しないまま残す。

## 実装しないこと

- `TemplateHaskell`、`QuasiQuotes`、`GADTs`。扱うかどうかを、別に決める。
  `Data.Type.Equality` の `:~:` と、枝ごとに結果の型が違うデータ族の構築子も、これを待つ。
- `DeriveAnyClass`（届く数 255）、`QuantifiedConstraints`（52）、`DerivingVia`（49）、`ImplicitParams`（4）。
  インスタンスの作りかたと制約の解きかたを変えるので、別の ADR で決める。今と同じ誤りのままにする。
- `Generic1` の導出。0221 が外したままにする。
- `LexicalNegation`、`ImpredicativeTypes`、`TypeData`、`LinearTypes`、`RequiredTypeArguments`、`Arrows`。使うパッケージが無い。
- 型族の引数の種の検査。0221 と同じく、書かれた種を読むだけである。
- 算術の法則を使う型検査のプラグイン。
- `Unsatisfiable`。使うパッケージが無い。
- `Data` のインスタンスを使った、mimoid の側の最適化。

## 型とデータ構造

```rust
// languages/haskell: 型族
enum FamilyKind { Open, Closed, Data }
struct Family {
    name: String,
    arity: usize,
    kind: FamilyKind,
    returns_constraint: bool,
    /// 注釈が決めると言う引数の位置。注釈が無ければ空
    injective: Vec<usize>,
    /// 書かれた順の等式。閉じた型族では、順番に意味がある
    equations: Vec<Equation>,
}
struct Equation {
    vars: Vec<String>,
    lhs: Vec<Ty>,
    rhs: Ty,
    /// 閉じた型族で、両立しない上の等式の番号
    conflicts: Vec<usize>,
}

// モジュールの出どころ
enum Origin { Library, Source }
struct ModuleId { origin: Origin, name: String }
```

`HaskellInterface` の型族の等式の表は、`kind`、`injective`、等式の順番を持つように変える。

## 不変条件

- I1: 閉じた型族の適用を書き換えた結果は、型変数に後からどの型を当てても変わらない。
- I2: 同じ適用は、書き換える順番に関わらず、同じ型になる。
- I3: データ族の二つの適用が等しいのは、引数が等しいときだけである。
- I4: 単射の注釈から導く等しさは、注釈を確かめた宣言の下で、いつも正しい。
- I5: 制約を返す型族の証拠は、使う側と関数の本体で、同じ順に並ぶ。
- I6: `TypeError` は、解くか合わせる必要がある所に現れたときだけ、書いた文面の誤りになる。
- I7: 導いた `Data` は、`gfoldl` で分けて同じ構築子で組み直すと、元の値に戻る。`indexConstr (dataTypeOf x) (constrIndex (toConstr x))` は `toConstr x` に等しい。
- I8: `Builder` の出力は、塊の分けかたに関わらず同じバイト列である。`toLazyByteStringWith` の塊の長さは、GHC と同じである。
- I9: 三つの拡張は、宣言したモジュールのほかの読みかたと意味を変えない。
- I10: 演算子の並びの中の `f $ x` は、括弧を付けた `(f x)` と、同じ型になる。
- I11: 標準ライブラリのモジュールの意味は、渡したソースに関わらず同じである。
- I12: ASCII だけで書かれ、この ADR の機能を使わないソースの中間表現は、この ADR の前と同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「GHC の結果」の型族の表の全ての行 | 表のとおり。誤りの行は、行と列の付いた誤り | I1, I2, I3, I4, I5, I6 |
| `F a` が決まらないまま関数に渡り、後で `a` が `Int` に決まる | `F Int` として書き換わる | I1, I2 |
| 閉じた型族の等式が `0` 個、`1` 個、上の等式が全てに合う | 書き換わらない、書き換わる、下の等式は使われない | I1 |
| 自分を呼び続ける型族 | 200 段を超えた誤りで終わる | I2 |
| 制約を返す型族が、`()`、一つ、三つ、入れ子の組を返す | 中の制約の全てを使える | I5 |
| `data instance` と `newtype instance` を混ぜ、`deriving (Eq, Show)` を付ける | GHC と同じ表示 | I3 |
| `^`、`-`、`Div` に、`0` と `2^64` を超える数 | GHC と同じ値。決まらないものは残る | I2 |
| 「GHC の結果」の `Data` の表の全ての行 | 表のとおり | I7 |
| 欄の無い構築子、欄が 20 個の構築子、構築子の無い型、使わない型変数を持つ型を導く | GHC と同じ結果 | I7 |
| 塊の大きさ `1`、`10`、`20` と、出力の長さ `0`、`1`、`50`、塊の境目をまたぐ 4 バイトの文字 | GHC と同じ塊の長さと中身 | I8 |
| `BoundedPrim` で、引用符、制御文字、ASCII でない文字を逃がす | GHC と同じバイト列 | I8 |
| 三つの拡張のそれぞれの「GHC の結果」の行 | 表のとおり | I9 |
| `x-1`、`f -1`、`(-1)`、`[-2]`、パターンの `-1`、`f#y`、`f # y`、`(#)` を、拡張の有無で読む | 有るときも無いときも GHC と同じ | I9 |
| `RebindableSyntax` のモジュールが、無いモジュールの関数を呼ぶ | 呼ばれた側の意味は変わらない | I9 |
| `` n `seq` G $ \s k -> … ``、`id $ G $ …`、`G . id $ …` | 前の二つは通る。最後は誤り | I10 |
| 7 節の表のカテゴリごとに一文字ずつを、名前の先頭、途中、演算子に置く | GHC と同じ成否 | I12 |
| `UnicodeSyntax` の有無で、`∷`、`→`、`∀` を書く | 読める、構文の誤り | I9 |
| time-compat の `Data.Time.Calendar.Types` と `Data.Time.Calendar` を一緒に使う | 循環の誤りにならず、`2026-12-26` を表示する | I11 |
| 自分の `Data.Map.Internal` と、標準の `Data.Map` を一緒に使う | どちらも動く | I11 |

## 受けいれ条件

- A1: 不変条件の表の入力が、aarch64-apple-darwin、x86_64-unknown-linux-gnu、wasm32-wasip1 で期待のとおりになる。
- A2: 3 節と 4 節の名前を、GHC の型を注釈にして参照すると、型検査を通る。
- A3: 次のモジュールが、ソースを変えずに `--emit mcor` で通る。`Data.Base64.Types`、`Data.Vector.Generic.Base`、`Data.Vector.Unboxed.Base`、`Data.ASN1.Get`、`Data.Aeson.Encoding.Builder`、`Control.Monad.Base`、`Data.Time.Calendar.Compat`、`Basement.Imports`。
- A4: `Data.Data` を使わないプログラムのコンパイルの命令数が、この ADR の直前の 1.05 倍を超えない（仮の値）。
- A5: 既存の試験が通る。

A3 は、それぞれのモジュールが使う、ほかの ADR の機能が入った後に確かめる。
`TemplateHaskell` か `GADTs` に届くモジュールは、A3 から外し、二つの扱いが決まってから戻す。
A4 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

`languages/haskell/tests/adr0341.rs` に、次の試験を置く。

- `adr0341_i1_i2_closed_families_reduce_as_ghc_does`
- `adr0341_i3_data_families_are_injective`
- `adr0341_i4_injectivity_is_checked_and_used`
- `adr0341_i5_constraint_families_pass_their_dictionaries`
- `adr0341_i6_type_errors_show_their_text`
- `adr0341_i7_derived_data_rebuilds_values`
- `adr0341_i8_builder_chunks_match_ghc`
- `adr0341_i9_extensions_change_only_their_module`
- `adr0341_i10_dollar_is_application_everywhere`
- `adr0341_i11_library_modules_ignore_sources`
- `adr0341_i12_plain_sources_do_not_change`
- `adr0341_a2_names_have_ghc_types`
- `adr0341_a3_package_modules_compile`

I1 と I2 は、小さな型族を並べ、当てる型を変えて、GHC の結果を記録したファイルと比べる。
`離れている` と `両立する` の判定は、型の組を全て並べられる大きさ（深さ 2 まで）で、当てはまる型を総当たりした答えと比べる単体試験も置く。
I8 は、塊の大きさと出力の長さの組を、GHC の結果を記録したファイルと比べる。

A3 のソースは、版を固定した写しから、必要なファイルだけを試験の入力に置く。

## トレードオフ

### 一つの ADR にまとめること

型族、`Data`、`Builder`、構文の拡張は、互いに関わりが少ない。
分けると、前の ADR の置き換えの記録が、それぞれに散らばる。
この ADR は、依存先を通すために範囲を広げるという一つの理由でまとめ、節ごとに実装と確かめができるようにした。

### 閉じた型族の書き換えを遅らせること

上の等式が離れているかを調べると、書き換えが遅くなる。
順番に見て、最初に合う等式で書き換えるだけなら速い。
しかし、型変数が後で決まったときに結果が変わり、間違った型のプログラムを黙って通す。
書き換えに使わない等式の番号を先に求めておき、調べる数を減らす。

### 標準ライブラリと同じ名前のモジュール

今は、渡したソースで標準ライブラリのモジュールを置き換えられる。
この決定の後は、標準ライブラリの中からは、置き換えたものが見えない。
たとえば、本物の text を渡すと、標準ライブラリの `Data.Text` を返す関数の結果を、渡した `Data.Text` の関数に渡せなくなる。
型の誤りになるので、黙って違う動きにはならない。

置き換えを続け、循環するときだけ標準ライブラリを使う案もある。
その案では、渡すファイルの組によって、標準ライブラリの意味が変わる。

### `Data` のインスタンスの置き場所

GHC は、`Data` のインスタンスを型のモジュールに置く。
同じにすると、`Data.Map` を使う全てのプログラムが、`Data.Data` を読む。
`Data.Data` の側に置くと、使わないプログラムの費用は変わらない。
代わりに、標準ライブラリの型を足すときに、`Data.Data` の側も直す必要がある。

### `Builder.Prim` を番地で書くこと

GHC と同じ、番地に書く関数の組にすると、cborg のように中の作りを使うパッケージも通る。
mimoid に合った、値を返す形にすれば速くできるかもしれない（推測）が、`runF` と `runB` の型が変わり、これらのパッケージが通らない。

## 参考文献

- GHC 9.10.3 の User's Guide（<https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/>）の `TypeFamilies`、`TypeFamilyDependencies`、`RebindableSyntax`、`NegativeLiterals`、`OverloadedLabels`、`UnicodeSyntax`、`Custom compile-time errors`
- Richard A. Eisenberg、Dimitrios Vytiniotis、Simon Peyton Jones、Stephanie Weirich「Closed Type Families with Overlapping Equations」POPL 2014（<https://doi.org/10.1145/2535838.2535856>）
- base 4.20.2.0（<https://hackage.haskell.org/package/base-4.20.2.0>）の `Data.Data`、`Data.Type.Bool`、`GHC.TypeLits`
- bytestring 0.12.2.0（<https://hackage.haskell.org/package/bytestring-0.12.2.0>）の `Data/ByteString/Builder/Prim.hs`、`Data/ByteString/Builder/Prim/Internal.hs`、`Data/ByteString/Builder/Internal.hs`
