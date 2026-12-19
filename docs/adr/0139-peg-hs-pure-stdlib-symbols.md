# ADR 0139: peg-hs 向け純粋標準ライブラリ不足シンボルと Data.Map.Strict 再エクスポートの追加

Status: proposed

## 文脈

`mimoid` `5461df6169866caa2138de9234c82baba53793d2` と `tett23/peg-hs` `671b3a6e13bb5f19a1448b9944cf271add9ded14` の照合により、`peg-grammar`、`peg-codegen`、`peg-lsp` の全 30 ファイル（`src/*.hs`）はパースと安全な糖衣構文検査を通過し、参照するすべての外部モジュール名も `BASE_LIBRARY` に登録済みであることが確認できた。
[ADR 0135](0135-expand-hs-base-library-for-peg-hs.md) と [ADR 0137](0137-system-directory-and-io-error-for-peg-grammar.md) がモジュール単位の不足を解消したため、現在の残存ギャップは各モジュール内のシンボル不足に絞られている。

本 ADR は、コア IR やホストエフェクトの変更を一切要しない純粋標準ライブラリシンボル計 47 エントリ（新規定義 39 個：`Data.Text` 26 個、`Data.Map.Strict` 5 個、`Data.Set` 1 個、`Data.Char` 1 個、`Data.List` 2 個、`Data.ByteString` 純粋 4 個、および `Data.Map.Strict` の再エクスポート 8 個）の追加仕様を定める。
一方、`Data.ByteString` の入出力関数（`readFile`、`hGetSome`、`hPut`）、ネイティブ単独実行時のホストディスパッチ、および `BASE_LIBRARY` モジュールを `is_lib: true` でコンパイルする公開 API は別 ADR（[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)）で扱う。

## 調査した事項

`tett23/peg-hs`（`671b3a6e13bb5f19a1448b9944cf271add9ded14`）の `packages/{peg-grammar,peg-codegen,peg-lsp}/src/` にある全 Haskell ソースを、`mimoid`（`5461df6169866caa2138de9234c82baba53793d2`）の `languages/haskell/lib/` の公開エクスポート一覧と照合した。
その結果、純粋な不足シンボルは 6 モジュールにまたがる次の 47 エントリ（再エクスポート 8 件と新規定義 39 件）であることを実コードで確認した。

| モジュール | 区分 | 件数 | シンボル一覧 | 主な参照元（`peg-hs`） |
| --- | --- | --- | --- | --- |
| `Data.Text` | 新規定義 | 26 | `all`, `any`, `breakOn`, `breakOnEnd`, `cons`, `count`, `drop`, `dropEnd`, `dropWhile`, `dropWhileEnd`, `filter`, `foldr`, `head`, `lines`, `span`, `split`, `splitAt`, `stripEnd`, `stripPrefix`, `stripStart`, `stripSuffix`, `take`, `takeWhile`, `takeWhileEnd`, `unwords`, `words` | `Peg/Grammar.hs:360`、`Peg/Grammar/Types.hs:200`、`Peg/Grammar/SelfHostedSupport.hs:20`、`Peg/Grammar/Assemble.hs:59,73,75,81,86,87,100,101,117,151,152,158,196,202,261,317,508,573,575,577`、`Peg/Grammar/Check.hs:806,811,814`、`Peg/Grammar/Format.hs:69,91,153,264,265,266,273,274,298,312`、`Peg/Grammar/Highlight.hs:267,277`、`Peg/Grammar/Incremental.hs:75,117,192,194,231`、`Peg/Grammar/Labels.hs:713,818,863`、`Peg/Grammar/Lint.hs:145,168,203`、`Peg/Grammar/Outline.hs:136,229`、`Peg/Codegen.hs:418,606,721,1138,1143`、`Peg/Lsp/JsonParser.hs:470`、`Peg/Lsp/Server.hs:344,462,571,756` |
| `Data.Map.Strict` | `Data.Map.Internal` から再エクスポート | 8 | `elems`, `fromList`, `keys`, `map`, `member`, `null`, `toAscList`, `toList` | `Peg/Grammar/Assemble.hs:432,436,437,440,443,455`、`Peg/Grammar/Check.hs:286,292,317`、`Peg/Grammar/HighlightTextMate.hs:25`、`Peg/Grammar/Incremental.hs:112`、`Peg/Grammar/Interpret.hs:209,358`、`Peg/Grammar/Templates.hs:87,202` |
| `Data.Map.Strict` | 新規定義 | 5 | `filter`, `fromListWith`, `fromSet`, `keysSet`, `mapWithKey` | `Peg/Grammar/Assemble.hs:338,341`、`Peg/Grammar/Check.hs:395`、`Peg/Grammar/HighlightDefinition.hs:121`、`Peg/Grammar/Interpret.hs:365,551,552`、`Peg/Grammar/Labels.hs:938`、`Peg/Lsp/Server.hs:324,325` |
| `Data.Set` | 新規定義 | 1 | `disjoint` | `Peg/Grammar/Check.hs:207,208`、`Peg/Codegen.hs:1442,1455,1461` |
| `Data.Char` | 新規定義 | 1 | `isAsciiUpper` | `Peg/Grammar/Assemble.hs:28,513` |
| `Data.List` | 新規定義 | 2 | `inits`, `mapAccumL` | `Peg/Grammar/Import/Files.hs:24,61`、`Peg/Grammar/Interpret.hs:62,288,295,307` |
| `Data.ByteString` | 新規定義 | 4 | `breakSubstring`, `isPrefixOf`, `null`, `splitAt` | `Peg/Grammar/Import/Files.hs:79`、`Peg/Lsp/Rpc.hs:72,74,83`、`Peg/Lsp.hs:58,69` |

各既存ライブラリの内部構造と既知の注意点を実コードで確認した結果は次のとおりである。

- `languages/haskell/lib/Data/Text.hs:1-27` は 24 シンボル（型 `Text` を含む）を公開し、`Data.Text.Internal`（`languages/haskell/lib/Data/Text/Internal.hs:18`）の `data Text = Text Array Int Int`（UTF-8 バイト配列、開始オフセット、バイト長）を内部表現に用いる。`strip`（`Data/Text.hs:151-152`）は実装済みだが、`stripStart` と `stripEnd` が未実装である。また、`T.cons` は `Peg/Grammar.hs:360`、`Peg/Grammar/Types.hs:200`、`Peg/Codegen.hs:1138,1143` の 4 箇所、`T.foldr` は `Peg/Grammar/SelfHostedSupport.hs:20`、`Peg/Lsp/JsonParser.hs:470` の 2 箇所で使用されている。
- `languages/haskell/lib/Data/Map/Strict.hs:3-16` は `Data.Map.Internal` をそのまま再エクスポートする薄いモジュールだが、`Map`, `empty`, `singleton`, `insert`, `insertWith`, `lookup`, `findWithDefault`, `delete`, `union` の 9 個しか公開していない。一方、`languages/haskell/lib/Data/Map/Internal.hs:5-27` は既に `null`（40 行目）、`member`（73 行目）、`toAscList`（111 行目）、`toList`（117 行目）、`elems`（120 行目）、`keys`（123 行目）、`fromList`（126 行目）、`map`（129 行目）を実装およびエクスポートしている。ただし、`Data/Map/Internal.hs:131` の `map` は値 `(f x)` を `prim'seq` で正格化しておらず、同ファイル 3-4 行目のコメント（「Values are forced before they are stored.」）と乖離がある。
- `languages/haskell/lib/Data/Map/Internal.hs:29-30` と `languages/haskell/lib/Data/Set/Internal.hs:26-27` はいずれも `Prelude` だけをインポートしており、相互依存はない。したがって、`Data.Map.Strict`（または `Data.Map.Internal`）が `Data.Set.Internal` をインポートして `fromSet` と `keysSet` を実装しても循環依存は発生しない。
- `languages/haskell/lib/Data/Set.hs:2-23` は `disjoint` を公開していない。照合時の `S.nameOfSyntaxKind` 等は別モジュールの別名 `S` への参照であり、`Data.Set` の不足は `disjoint` の 1 個のみである。
- `languages/haskell/lib/Data/Char.hs:2-23` は `isAscii`（82-83 行目）と `isUpper`（76-77 行目）を公開しているが、`isAsciiUpper` を公開していない。
- `languages/haskell/lib/Data/List.hs:2-23` は `inits` と `mapAccumL` を公開していない。
- `languages/haskell/lib/Data/ByteString.hs:3` は `ByteString`, `empty`, `pack`, `unpack`, `length`, `take`, `drop`, `stripPrefix` の 8 シンボルのみを公開しており、`breakSubstring`, `isPrefixOf`, `null`, `splitAt` を公開していない。

## 実装すること

1. **`Data.Text`（`languages/haskell/lib/Data/Text.hs`）への 26 関数追加**:
   - 既存の UTF-8 内部表現 `Text Array Int Int` と `decodeAt` / `encodeChar` / `slice` / `isPrefixOf` / `isSuffixOf` / `uncons` を再利用して実装し、`Prelude` と衝突する名前（`all`, `any`, `drop`, `dropWhile`, `filter`, `foldr`, `head`, `lines`, `span`, `splitAt`, `take`, `takeWhile`, `unwords`, `words`）は `import Prelude hiding (...)` で隠す。
   - 構築・畳み込み・述語: `cons`、`foldr`、`head`（空文字列で `error "Data.Text.head: empty Text"`）、`all`、`any`、`filter`。
   - 分割・部分列: `take`、`drop`、`splitAt`、`takeWhile`、`dropWhile`、`span`、`dropEnd`、`takeWhileEnd`、`dropWhileEnd`。`n <= 0` の `take` / `takeWhile` 相当は空、`drop` / `dropEnd` は元値、`n >= length t` ではそれぞれ元値と空を返す。
   - 検索・接頭接尾辞: `breakOn`、`breakOnEnd`、`count`、`split`、`stripPrefix`、`stripSuffix`。`breakOn` / `breakOnEnd` / `count` が空の検索語を受け取った場合は GHC `text` パッケージと同じく `error` で停止する。`stripPrefix` と `stripSuffix` は一致しない場合 `Nothing` を返す。
   - 空白・行・単語: `stripStart`、`stripEnd`、`lines`、`words`、`unwords`。既存の `strip` は変更しないか、内部で `stripStart . stripEnd` と同値な結果を保つ。
2. **`Data.Map.Strict`（`languages/haskell/lib/Data/Map/Strict.hs`）と `Data.Map.Internal`（`languages/haskell/lib/Data/Map/Internal.hs`）の拡充**:
   - `Data.Map.Strict` のエクスポートリストに、既存の `Data.Map.Internal` の 8 関数（`elems`, `fromList`, `keys`, `map`, `member`, `null`, `toAscList`, `toList`）を追加する。
   - `Data.Map.Internal` に `filter`、`fromListWith`、`fromSet`、`keysSet`、`mapWithKey` を実装し、`Data.Map.Strict`（および互換のため `Data.Map` からの利用も阻害しないよう `Data.Map.Internal`）から公開する。
   - `Data.Map.Strict` の正格値規約に合わせるため、`Data.Map.Internal` の `map`、`mapWithKey`、`fromListWith`、`fromSet` は格納する値を `prim'seq` で正格化する。`fromListWith` は GHC `Data.Map.Strict` と同じく左から右へ畳み込み `f new old` の順序で結合する。`fromSet` と `keysSet` は `Data.Set.Internal` を `qualified` インポートして実装する。
3. **`Data.Set`（`languages/haskell/lib/Data/Set.hs`）と `Data.Set.Internal`（`languages/haskell/lib/Data/Set/Internal.hs`）への `disjoint` 追加**:
   - `disjoint :: Ord a => Set a -> Set a -> Bool` を追加する。空集合を含む任意の一方が `Tip` なら `True` とし、小さい側の木を走査してもう一方で `member` がすべて `False` なら `True` を返す（または `null (intersection a b)` より早期終了できるよう直接再帰する）。
4. **`Data.Char`（`languages/haskell/lib/Data/Char.hs`）への `isAsciiUpper` 追加**:
   - `isAsciiUpper :: Char -> Bool` を `c >= 'A' && c <= 'Z'` として定義・公開する。
5. **`Data.List`（`languages/haskell/lib/Data/List.hs`）への `inits` と `mapAccumL` 追加**:
   - `inits :: [a] -> [[a]]` を `inits [] = [[]]`、`inits (x:xs) = [] : map (x :) (inits xs)` として定義・公開する。
   - `mapAccumL :: (s -> a -> (s, b)) -> s -> [a] -> (s, [b])` を左から右へ状態 `s` を伝播する定義で追加・公開する。
6. **`Data.ByteString`（`languages/haskell/lib/Data/ByteString.hs`）への純粋 4 関数追加**:
   - `null :: ByteString -> Bool`（`length b == 0`）、`splitAt :: Int -> ByteString -> (ByteString, ByteString)`（`take n b` と `drop n b`）、`isPrefixOf :: ByteString -> ByteString -> Bool`（`stripPrefix` と同じ先頭比較、コピー不要）、`breakSubstring :: ByteString -> ByteString -> (ByteString, ByteString)`（空の検索語は `(empty, haystack)`、見つからなければ `(haystack, empty)`）を実装・公開する。

## 実装しないこと

- `Data.ByteString` の入出力関数（`readFile`, `hGetSome`, `hPut`）および `System.IO.Handle` の `Stdin` 拡張（[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) で扱う）。
- `crates/` のコアコンパイラ、IR、MSSA 形式、バックエンド、およびホストエフェクトの変更。
- `Data.Text`、`Data.Map.Strict`、`Data.Set`、`Data.Char`、`Data.List`、`Data.ByteString` における、`peg-hs` が参照しない残りすべての GHC 標準 API の網羅実装。
- `Data.Map.Internal` の既存 9 関数（`Data.Map.Strict` で既に公開済みのもの）の意味変更や、木平衡化パラメータ（`delta = 3, ratio = 2`）の変更。
- `Data.Text` の `breakOn` / `stripPrefix` / `words` 等における `memchr` や SIMD などの低水準高速化最適化。

## 型とデータ構造

追加または再エクスポートする公開関数の型シグネチャは次のとおりである。
データ型の変更はない。

```haskell
-- Data.Text
all          :: (Char -> Bool) -> Text -> Bool
any          :: (Char -> Bool) -> Text -> Bool
breakOn      :: Text -> Text -> (Text, Text)
breakOnEnd   :: Text -> Text -> (Text, Text)
cons         :: Char -> Text -> Text
count        :: Text -> Text -> Int
drop         :: Int -> Text -> Text
dropEnd      :: Int -> Text -> Text
dropWhile    :: (Char -> Bool) -> Text -> Text
dropWhileEnd :: (Char -> Bool) -> Text -> Text
filter       :: (Char -> Bool) -> Text -> Text
foldr        :: (Char -> b -> b) -> b -> Text -> b
head         :: Text -> Char
lines        :: Text -> [Text]
span         :: (Char -> Bool) -> Text -> (Text, Text)
split        :: (Char -> Bool) -> Text -> [Text]
splitAt      :: Int -> Text -> (Text, Text)
stripEnd     :: Text -> Text
stripPrefix  :: Text -> Text -> Maybe Text
stripStart   :: Text -> Text
stripSuffix  :: Text -> Text -> Maybe Text
take         :: Int -> Text -> Text
takeWhile    :: (Char -> Bool) -> Text -> Text
takeWhileEnd :: (Char -> Bool) -> Text -> Text
unwords      :: [Text] -> Text
words        :: Text -> [Text]

-- Data.Map.Strict (新規 5 + 再エクスポート 8)
elems        :: Map k a -> [a]
filter       :: (a -> Bool) -> Map k a -> Map k a
fromList     :: Ord k => [(k, a)] -> Map k a
fromListWith :: Ord k => (a -> a -> a) -> [(k, a)] -> Map k a
fromSet      :: (k -> a) -> Set k -> Map k a
keys         :: Map k a -> [k]
keysSet      :: Map k a -> Set k
map          :: (a -> b) -> Map k a -> Map k b
mapWithKey   :: (k -> a -> b) -> Map k a -> Map k b
member       :: Ord k => k -> Map k a -> Bool
null         :: Map k a -> Bool
toAscList    :: Map k a -> [(k, a)]
toList       :: Map k a -> [(k, a)]

-- Data.Set
disjoint     :: Ord a => Set a -> Set a -> Bool

-- Data.Char
isAsciiUpper :: Char -> Bool

-- Data.List
inits        :: [a] -> [[a]]
mapAccumL    :: (s -> a -> (s, b)) -> s -> [a] -> (s, [b])

-- Data.ByteString
breakSubstring :: ByteString -> ByteString -> (ByteString, ByteString)
isPrefixOf     :: ByteString -> ByteString -> Bool
null           :: ByteString -> Bool
splitAt        :: Int -> ByteString -> (ByteString, ByteString)
```

## 不変条件

- `I1`: 本 ADR で追加する 6 モジュールの全 47 エントリ（`Data.Text` 26、`Data.Map.Strict` 13、`Data.Set` 1、`Data.Char` 1、`Data.List` 2、`Data.ByteString` 4）は `StrictHaskell2010` ポリシーのもとでコンパイルおよび型検査を通過し、既存の `BASE_LIBRARY` モジュールと循環依存を作らない。
- `I2`: `Data.Text` の追加関数はマルチバイト UTF-8 文字（2〜4 バイト）の途中でスライスを切断せず、文字単位の分割・計測・変換において GHC `text` パッケージと同じ境界振る舞い（`head` の空入力、`breakOn`/`breakOnEnd`/`count` の空検索語におけるエラー停止を含む）を満たす。
- `I3`: `Data.Map.Strict` の追加関数（`map`, `mapWithKey`, `fromListWith`, `fromSet`, `filter`）は値と木の平衡不変条件（`size` が要素数と一致し、`toAscList` がキー昇順）を保ち、`fromListWith` は `f new old` の順序で値を結合し、`keysSet` と `fromSet` は `Data.Set` とキー集合が一致する。
- `I4`: `Data.Set.disjoint`、`Data.Char.isAsciiUpper`、`Data.List.inits`、`Data.List.mapAccumL`、および `Data.ByteString.{breakSubstring, isPrefixOf, null, splitAt}` はそれぞれの標準定義の代数・境界条件（空入力、負数インデックス、範囲超過インデックス、非 ASCII 文字、重複なし/あり集合）を満たす。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `T.head T.empty`、`T.breakOn T.empty "abc"`、`T.breakOnEnd T.empty "abc"`、`T.count T.empty "abc"` | いずれも実行時エラーで停止する | `I2` |
| `T.take 1 "あいう"`、`T.dropEnd 1 "あいう"`、`T.splitAt 2 "a😀b"` | `"あ"`、`"あい"`、`("a😀", "b")` を返す（UTF-8 文字境界を壊さない） | `I2` |
| `T.take (-1) "ab"`、`T.drop 99 "ab"`、`T.splitAt 99 "ab"` | `""`、`""`、`("ab", "")` を返す | `I2` |
| `T.lines ""`、`T.lines "a\nb\n"`、`T.words "  a\tb\n "`、`T.unwords []` | `[]`、`["a", "b"]`、`["a", "b"]`、`""` を返す | `I2` |
| `T.stripPrefix "ab" "abc"`、`T.stripPrefix "ac" "abc"`、`T.stripSuffix "bc" "abc"` | `Just "c"`、`Nothing`、`Just "a"` を返す | `I2` |
| `T.breakOn "::" "a::b::c"`、`T.breakOnEnd "::" "a::b::c"`、`T.count "aa" "aaaa"` | `("a", "::b::c")`、`("a::b::", "c")`、`2` を返す | `I2` |
| `T.cons 'a' "bc"`、`T.foldr (:) "" "あa"` | `"abc"`、`"あa"` を返す | `I2` |
| `M.fromListWith (\new old -> new - old) [("a", 1), ("a", 10)]` | `M.lookup "a"` が `Just 9` を返す（`f new old`） | `I3` |
| `M.fromSet (\k -> k * 2) (S.fromList [1, 2])` と `M.keysSet M.empty` | `[(1, 2), (2, 4)]` と `S.empty` を返す | `I3` |
| `M.filter (> 1) (M.fromList [("a", 1), ("b", 2)])` と `M.mapWithKey (\k v -> k + v) (M.fromList [(1, 10)])` | `size == 1` の `[("b", 2)]` と `[(1, 11)]` を返す | `I3` |
| `S.disjoint S.empty S.empty`、`S.disjoint (S.fromList [1]) (S.fromList [2])`、`S.disjoint (S.fromList [1, 2]) (S.fromList [2, 3])` | `True`、`True`、`False` を返す | `I4` |
| `isAsciiUpper 'A'`、`isAsciiUpper 'Z'`、`isAsciiUpper 'a'`、`isAsciiUpper 'Ä'` | `True`、`True`、`False`、`False` を返す | `I4` |
| `inits []`、`inits [1, 2]`、`mapAccumL (\s x -> (s + x, s + x)) 0 [1, 2, 3]` | `[[]]`、`[[], [1], [1, 2]]`、`(6, [1, 3, 6])` を返す | `I4` |
| `BS.breakSubstring "" "abc"`、`BS.breakSubstring "z" "abc"`、`BS.breakSubstring "bc" "abcd"` | `("", "abc")`、`("abc", "")`、`("a", "bcd")` を返す | `I4` |
| `BS.null ""`、`BS.splitAt (-1) "ab"`、`BS.splitAt 5 "ab"`、`BS.isPrefixOf "ab" "abc"` | `True`、`("", "ab")`、`("ab", "")`、`True` を返す | `I4` |

## 受けいれ条件

- `A1`: `languages/haskell/tests/adr0139.rs` の全テストが Wasm32 ターゲットとネイティブターゲットの両方で通過し、`#[ignore]` および外部クレート依存の追加がゼロである。
- `A2`: `tett23/peg-hs`（`671b3a6e13bb5f19a1448b9944cf271add9ded14`）の `packages/{peg-grammar,peg-codegen,peg-lsp}/src/` における純粋外部シンボル照合において、[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) で扱う入出力シンボル（`Data.ByteString.{readFile, hGetSome, hPut}`）および `System.IO` のハンドル操作を除き、`Data.Text`、`Data.Map.Strict`、`Data.Set`、`Data.Char`、`Data.List`、`Data.ByteString` の不足シンボルがゼロになる。

## テスト設計

`languages/haskell/tests/adr0139.rs` を追加し、次の識別子名で自動テストを実装する。

- `adr0139_i1_compile_all_added_symbols`: 6 モジュールの全 47 エントリを参照する最小プログラムが `StrictHaskell2010` の下で型検査とコンパイルを通過することを検証する（`I1`）。
- `adr0139_i2_text_utf8_boundaries_and_operations`: マルチバイト UTF-8 文字を含む入力に対する `take`, `drop`, `splitAt`, `dropEnd`, `takeWhile`, `dropWhile`, `takeWhileEnd`, `dropWhileEnd`, `span`, `filter`, `cons`, `foldr`, `all`, `any`, `lines`, `words`, `unwords`, `stripStart`, `stripEnd`, `stripPrefix`, `stripSuffix`, `breakOn`, `breakOnEnd`, `count`, `split` の結果と、空入力エラー停止（`head`, `breakOn`, `breakOnEnd`, `count`）を検証する（`I2`）。
- `adr0139_i3_map_strict_reexports_and_new_functions`: `Data.Map.Strict` の再エクスポート 8 関数と新規 5 関数（`filter`, `fromListWith`, `fromSet`, `keysSet`, `mapWithKey`）の結合順、平衡性、`Data.Set` 相互変換、および値正格化を検証する（`I3`）。
- `adr0139_i4_set_char_list_and_bytestring_pure`: `Data.Set.disjoint`、`Data.Char.isAsciiUpper`、`Data.List.{inits, mapAccumL}`、および `Data.ByteString.{breakSubstring, isPrefixOf, null, splitAt}` の各境界入力を検証する（`I4`）。
- `adr0139_a2_peg_hs_pure_symbol_gaps_zero`: `peg-hs` が利用可能な環境（または期待シンボル一覧アサーション）で、6 モジュールの純粋シンボルがすべてエクスポートリストに含まれることを検証する（`A2`）。

## トレードオフ

`Data.Text` の `lines`、`words`、`filter`、`takeWhileEnd` などを既存の `unpack` / `pack` 経路で実装すれば記述は短くなるが、長い入力では文字リストの中間割り当てが生じる。
しかし、`mimoid-hs` の `Data.Text` には既に `decodeAt` と `slice`（`Data.Text.Internal.hs:48-60`）が備わっているため、スライスで済む操作（`take`, `drop`, `splitAt`, `takeWhile`, `dropWhile`, `span`, `stripPrefix`, `stripSuffix`, `breakOn`, `breakOnEnd` 等）は `slice` を使い、`filter` や `cons` など新規バイト列が必要な操作のみ UTF-8 エンコードを行う方針が性能と保守性の均衡に優れる。

`Data.Map.Internal.map` を `prim'seq` で正格化する変更は、遅延値を保持したい `Data.Map`（非正格）利用者に対して意味差を生む可能性がある。
ただし、`languages/haskell/lib/Data/Map/Internal.hs:3-4` は元より「Values are forced before they are stored.」と明記しており、`Data.Map.Strict` と `Data.Map` の両方が `Data.Map.Internal` を共有しているため、コメント通りの正格評価にそろえる方が一貫性を保てる。

## 参考文献

- [ADR 0135: peg-hs の純粋および準純粋パッケージ向け mimoid-hs BASE_LIBRARY 拡充と低水準 GHC/FFI 境界の分離](0135-expand-hs-base-library-for-peg-hs.md)
- [ADR 0137: peg-grammar 向け System.Directory と System.IO.Error および IOException 最小対応](0137-system-directory-and-io-error-for-peg-grammar.md)
- `languages/haskell/lib/Data/Text.hs:1-179`（`mimoid` `5461df6169866caa2138de9234c82baba53793d2`）
- `languages/haskell/lib/Data/Text/Internal.hs:1-70`
- `languages/haskell/lib/Data/Map/Strict.hs:1-16` および `languages/haskell/lib/Data/Map/Internal.hs:1-196`
- `languages/haskell/lib/Data/Set.hs:1-26` および `languages/haskell/lib/Data/Set/Internal.hs:1-180`
- `languages/haskell/lib/Data/Char.hs:1-139`
- `languages/haskell/lib/Data/List.hs:1-103`
- `languages/haskell/lib/Data/ByteString.hs:1-64`
- `tett23/peg-hs` `671b3a6e13bb5f19a1448b9944cf271add9ded14`: `packages/{peg-grammar,peg-codegen,peg-lsp}/src/`
