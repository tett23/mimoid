# ADR 0069: Haskell ベースライブラリの拡充と Enum と Bounded の導出

Status: superseded [{"part":"既存ベースライブラリモジュールの拡充のうち、`Double` の `Floating` の関数（`sqrt` を除く）を倍精度演算だけで計算する部分","by":["docs/adr/0181-match-ghc-floating-point-functions.md"],"kind":"replace"},{"part":"「Enum と Bounded の自動導出」と不変条件 I3 のうち、引数を持つ構築子が一つだけの型の `deriving Bounded` を誤りにする部分","by":["docs/adr/0261-derive-bounded-for-single-constructor-haskell-types.md"],"kind":"replace"}]

## 文脈

[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) は `peg-runtime` をコンパイルする範囲の最小のベースライブラリを `languages/haskell/lib/` に用意した。
しかし、Haskell の 10 ライブラリの `.lenient.files` に含まれる構文解析通過ファイル 1,814 件を単独コンパイルしたところ、標準 `base` の欠落モジュール（`Control.Applicative`、`Data.Monoid`、`Data.Semigroup`、`Data.Foldable`、`Data.Traversable`、`Data.Int`、`Data.Ix`、`System.IO.Unsafe` 等）、既存モジュールの欠落定義（`Data.Char.isPrint`、`Prelude.Floating`、`Control.Exception.Exception` インスタンス等）、および `deriving Enum` の未実装が主要な下ろしエラーとして現れた。

この ADR は、現行の中間表現と型推論基盤の上で意味論を損なわず提供できる `base` モジュール群と既存モジュールの欠落関数を拡充し、あわせて列挙型に対する `Enum` と `Bounded` の自動導出を追加する。

## 調査した事項

2026-12-15 の 10 ライブラリの検証において、4,186 ファイルの `import` 文（3,751 種類のモジュール）および 1,814 件の構文解析通過ファイルのコンパイル結果を調べ、次の事実を確認した。

- マニフェスト内にも組み込み `BASE_LIBRARY`（36 モジュール）にも存在しないモジュールが 382 種類あり、上位には `Control.Applicative`（546 件）、`Data.Monoid`（360 件）、`GHC.Generics`（334 件）、`Data.Foldable`（317 件）、`Data.Semigroup`（279 件）、`Data.Typeable`（265 件）、`Data.Int`（179 件）、`Data.Proxy`（169 件）、`Control.Arrow`（161 件）、`Data.Functor.Identity`（154 件）、`System.IO`（139 件）、`System.IO.Unsafe`（138 件）、`Data.Traversable`（133 件）、`Data.Kind`（116 件）、`Data.Bifunctor`（106 件）、`Control.Monad.Fail`（94 件）、`Data.Function`（77 件）、`Data.Ord`（61 件）、`Data.Functor`（58 件）、`Data.Void`（57 件）、`Data.Either`（50 件）、`Data.Ix`（43 件）が並ぶ。
- 構文解析を通過した 1,814 ファイルのうち、`unknown module` 以外のエラー 34 件には、既存モジュールの不足関数と不足クラス（`Data.Char.isPrint`、`Data.List.intercalate` と `sortBy`、`Data.IntSet.insert`、`Data.Set.unions` と `member`、`Data.Text.isInfixOf`、`Data.Text.Lazy.cons`、`Data.Maybe.maybeToList`、`Data.Bits.unsafeShiftR`、`Data.IORef.atomicModifyIORef'`、`Control.Monad.ST.Unsafe.unsafeInterleaveST`、`Data.Word.byteSwap16`、`Prelude.divMod`、`Prelude.Floating` と `**` と `realToFrac`、`GHC.Exts.IsList`）が含まれていた。
- `os-string-2.0.7` が `no instance for 'Exception ErrorCall'` で失敗しており、`Control.Exception` に `Exception` クラスとそのインスタンスが欠けていることを確認した。
- `crypton-asn1-types`、`jira-wiki-markup`、および `persistent` が `deriving Enum` で失敗しており、`languages/haskell/src/derive.rs` の 188 行目は現在 `Eq`、`Ord`、`Show` の 3 クラスだけを受け付けている。

## 実装すること

### 新規ベースライブラリモジュールの追加

`languages/haskell/lib/` と `languages/haskell/src/program.rs` の `BASE_LIBRARY` に次のモジュールを追加する。

- `Control.Applicative`: `Applicative`、`Alternative`（`empty`、`(<|>)`、`some`、`many`）、`Const`、`ZipList`、`(<$>)`、`liftA2`、`optional`
- `Data.Semigroup` と `Data.Monoid`: `Semigroup`、`Monoid`（`mempty`、`mappend`、`mconcat`）、および `All`、`Any`、`Sum`、`Product`、`First`、`Last`、`Endo`、`Dual`
- `Data.Functor` と `Data.Functor.Identity`: `Functor`、`(<$>)`、`(<$)`、`($>)`、`(<&>)`、`void`、`Identity`
- `Data.Foldable` と `Data.Traversable`: `Foldable`、`Traversable`、基本インスタンス（`[]`、`Maybe`、`Either e`）、および `toList`、`traverse_`、`for_`、`sequenceA_`、`asum`、`for`、`forM`、`sequenceA`
- `Data.Bifunctor`、`Data.Either`、`Data.Tuple`、`Data.Function`、`Data.Ord`、`Data.Void`、`Data.Proxy`: 各標準型、型クラス、および補助関数（`bimap`、`first`、`second`、`either`、`lefts`、`rights`、`partitionEithers`、`isLeft`、`isRight`、`swap`、`on`、`(&)`、`fix`、`comparing`、`Down`、`absurd`、`vacuous`、`Proxy`）
- `Control.Arrow`、`Control.Monad.Fail`、`Control.Monad.IO.Class`: `Arrow`（`(->)` インスタンス）、`MonadFail`、`MonadIO`（`IO` インスタンス）
- `Data.Int`: `Int8`、`Int16`、`Int32`、`Int64`
- `Data.Ix`: `Ix` クラス（`range`、`index`、`inRange`、`rangeSize`）と `Int`、`Char`、`Bool`、`()`、`(a, b)`、`(a, b, c)` のインスタンス
- `Data.Coerce`: `coerce`（表現が一致する型変換を `unsafeCoerce` 経由で提供）
- `System.IO` と `System.IO.Unsafe`: `IO`、`putStr`、`putStrLn`、`print`、`unsafePerformIO`、`unsafeDupablePerformIO`（既存の `prim'runIO` で `IO a` を即時評価する）
- `Data.Kind` と `GHC.Stack`: `Type`、`Constraint`、`HasCallStack`

### 既存ベースライブラリモジュールの拡充

- `Prelude`: `Bounded` クラス（`Int`、`Char`、`Bool`、`Ordering`、`()` インスタンス）、`Floating` クラス（`pi`、`exp`、`log`、`sqrt`、`(**)`、`logBase`、`sin`、`cos`、`tan`、`asin`、`acos`、`atan`、`sinh`、`cosh`、`tanh`、`asinh`、`acosh`、`atanh` と `Double` インスタンス。`sqrt` は組込み `prim'sqrtDouble`、そのほかは倍精度演算上の実装）、`realToFrac`、`divMod`、`quotRem`、`Monoid` の `mappend` と `mconcat`、`Enum` の `Bool` と `Ordering` と `()` のインスタンスおよび `succ` と `pred` の既定実装、`Read` クラス最小定義（`readsPrec`、`read`）。既存の単相リスト関数（`length`、`foldr` 等）の型シグネチャは互換性のため維持する。
- `Data.Char`: `isPrint`、`isControl`、`isAscii`、`isOctDigit`、`isPunctuation`、`isSymbol`、`GeneralCategory`、`generalCategory`
- `Data.List`: `intercalate`、`intersperse`、`sortBy`、`sort`、`nub`、`group`、`find`、`elemIndex`、`lookup`、`transpose`、`unfoldr`、`splitAt`、`span`、`break`、`takeWhile`、`dropWhile`、`unzip`
- `Data.Maybe`: `maybeToList`、`catMaybes`、`mapMaybe`、`isJust`、`isNothing`、`fromJust`、`maybe`
- `Data.IntSet`: `insert`、`fromList`、`toList`、`foldl'`、`foldr`、`map`、`filter`、`intersection`、`difference`、`size`、`elems`
- `Data.Set`: `unions`、`member`、`notMember`、`insert`、`delete`、`null`、`size`、`intersection`、`difference`、`fromList`、`toList`、`map`、`filter`
- `Data.Text`: `isInfixOf`、`isPrefixOf`、`isSuffixOf`、`splitOn`、`strip`、`toLower`、`toUpper`、`replace`
- `Data.Text.Lazy`: `cons`、`snoc`、`pack`、`unpack`、`empty`、`null`、`length`、`append`、`concat`
- `Data.Bits`: `unsafeShiftR`、`unsafeShiftL`、`bit`、`testBit`、`setBit`、`clearBit`、`complementBit`、`popCount`、`finiteBitSize`、`bitSizeMaybe`、`rotateL`、`rotateR`、`complement`
- `Data.IORef`: `atomicModifyIORef`、`atomicModifyIORef'`
- `Control.Monad.ST.Unsafe`: `unsafeInterleaveST`
- `Data.Word`: `byteSwap16`、`byteSwap32`、`byteSwap64`
- `Control.Exception`: `Exception` クラス（`toException`、`fromException`、`displayException`）と `SomeException`、`ErrorCall` のインスタンス
- `GHC.Exts`: `IsList` クラス（`fromList`、`fromListN`、`toList`、`[a]` インスタンス）

### Enum と Bounded の自動導出

`languages/haskell/src/derive.rs` に `Enum` と `Bounded` の導出規則を追加する。

- すべてのデータ構成子の引数が 0 個である型に対して、`Enum`（`fromEnum` と `toEnum`）と `Bounded`（`minBound` は先頭構成子、`maxBound` は末尾構成子）のインスタンスを生成する。
- 引数を持つデータ構成子が 1 つでも含まれる型に `deriving Enum` または `deriving Bounded` を指定した場合は、従来どおり明示的なコンパイルエラーを返す。

## 実装しないこと

- `GHC.Generics`（`Generic` 自動導出を含む）、`Data.Typeable`、`Data.Data`、`GHC.TypeLits`、`Text.Printf`、および `Foreign.Ptr` と `Foreign.Storable` を使う低水準ポインタ演算。
- 実際の C ライブラリまたはランタイムへの FFI 呼び出し（`foreign import` と `foreign export`）。
- 既存の数値表現とクラス辞書の全面改訂（[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の `Boxed` 撤去は別作業で扱う）。

## 不変条件

- `I1`: 追加したすべてのベースライブラリモジュールが `BASE_LIBRARY` として型検査を通り、既存のベースライブラリの型と既存プログラムの挙動を壊さない。
- `I2`: `Floating`、`Data.Ix`、`Data.Char`、`Data.List`、`Data.Bits`、`Data.Set`、`Data.IntSet`、`Data.Text`、`Data.Word`、`Control.Exception`、`System.IO.Unsafe` の追加関数とインスタンスが、GHC 相当の値を返す。
- `I3`: 引数なし構成子のみの型に対する `deriving (Enum, Bounded)` は、`fromEnum` が 0 始まりの宣言順を返し、`toEnum` が対応する構成子を返し、`minBound` と `maxBound` が先頭と末尾の構成子を返す。引数あり構成子を含む型への適用はエラーになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 新規ベースライブラリモジュール群をすべて `import` する空の `main` | コンパイルが成功する | `I1` |
| `sqrt 2.0`、`2.0 ** 3.0`、`sin 0.0`、`cos 0.0`、`exp 0.0`、`log 1.0` | `sqrt` 約 `1.414`、`8.0`、`0.0`、`1.0`、`1.0`、`0.0` | `I2` |
| `Ix.range ((0, 0), (1, 1))` と `Ix.index ((0, 0), (1, 1)) (1, 0)` | `[(0,0),(0,1),(1,0),(1,1)]` と `2` | `I2` |
| `Control.Exception.toException (ErrorCall "x")`、`unsafePerformIO (pure 42)`、`byteSwap16 0x1234` | `SomeException` として `catch` できる、`42`、`0x3412` | `I2` |
| `data Color = Red \| Green \| Blue deriving (Eq, Show, Enum, Bounded)` の `[minBound .. maxBound]` と `map fromEnum [Red, Blue]` | `[Red,Green,Blue]` と `[0,2]` | `I3` |
| `data Bad = Bad Int deriving Enum` | コンパイルエラー | `I3` |

## 受けいれ条件

- `A1`: 境界の表の各項目を確かめるテストがネイティブと Wasm の両方で通る。
- `A2`: 既存の `languages/haskell` テスト、Clippy、および `adr-guard` がすべて通る。
- `A3`: 10 ライブラリの検証を再実行し、単独コンパイルの通過数やエラー内訳の改善を確認する。

## テスト設計

`languages/haskell/tests/e2e.rs` に、`adr0069_i1_*`、`adr0069_i2_*`、`adr0069_i3_*` の名前でテストを先に書いて失敗を確かめてから実装する。
出力を確かめるテストは `assert_hs_runs` を用いてネイティブと Wasm の両方で実行する。

## トレードオフ

`base` の一部機能（`Floating` の初等関数や `Data.Char` の Unicode 一般カテゴリ判定）は、コンパイラのバックエンドへ新しい `PrimOp` を追加する代わりに既存の `PrimOp::FSqrt` と倍精度演算上の Haskell 実装で提供する。
バックエンドと全言語 ABI を変更せずに Haskell 側の表現力を広げられる反面、超越関数の末尾ビット精度や非 ASCII 文字の `generalCategory` の網羅範囲は限定される。

## 参考文献

- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md)
- [ADR 0068](0068-haskell-cpp-and-library-syntax.md)
