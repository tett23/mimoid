# ADR 0153: `Prelude` への `traverse` と `Functor ((,) a)` 追加、および `Data.Map` と `Data.Text` の不足要素補完

Status: proposed

## 文脈

`tett23/emet` の `tett23/emet ADR 0118`（`peg-hs` コアパッケージの E2E 統合）では、`emet` `3cf2731a627e851acbb5dcfc5599eb0dffaf42d7`（内蔵 `mimoid` `c2a6c70f708031b8a52cf21888286bac3a3fe52b`）上の試作 `.worktrees/impl-adr-0118`（`CombinedHaskellProgram`）を `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8` に適用した。
その結果、`Peg.Codegen`（推移依存を含む 17 モジュール）、`Peg.Grammar.Import.Files`（2 モジュール）、`Peg.Lsp.Json` と `JsonParser`（5 モジュール）、`Peg.Lsp.Rpc`（6 モジュール）、`Labels`（18 モジュール）、`Lint`（5 モジュール）、`Format`（12 モジュール）、`Outline`（13 モジュール）、`Constructors`（19 モジュール）、および `HighlightDefinition`（2 モジュール）は `emet check` を終了コード 0 で通過した。

一方で、`peg-runtime`、`peg-grammar`、`peg-codegen`（`Peg.Codegen.Rust` を含む）、および `peg-lsp` 純粋部の全体を通じて、4 件の `mimoid-hs` 標準ライブラリ不足が残った。
それらは、`Prelude.traverse` の不在、`Prelude` の `Functor ((,) a)` インスタンス欠落、`Data.Map.Internal` の `Traversable (Map k)` インスタンス欠落、および `Data.Map.Strict.mapMaybe` の不在である。

さらに、上記 4 件に関わる `HighlightTextMate.hs`、`Incremental.hs`、`Interpret.hs`、および `Peg/Codegen/Rust.hs` を静的に読み調べたところ、`Data.Map.Strict` の `(!)` 再エクスポート漏れと、`Data.Text.map` の不在の 2 件も確認された。
そこで本 ADR（ベースコミット `c2a6c70f708031b8a52cf21888286bac3a3fe52b`）は、これら 6 件の最小限の補完設計を定める。

## 調査した事項

`tett23/mimoid` `c2a6c70f708031b8a52cf21888286bac3a3fe52b` と `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8` の実コードを確認した結果は次のとおりである。

### 1. `Prelude.traverse` とモジュール循環の制約

`tett23/peg-hs` では、次の 3 ファイルが `Data.Traversable` をインポートせずに `traverse` を呼び出している。

- `packages/peg-grammar/src/Peg/Grammar/HighlightTextMate.hs:53,87,106,148,424,426`（リストに対する `traverse`）
- `packages/peg-grammar/src/Peg/Grammar/Incremental.hs:160`（リストに対する `traverse`）
- `packages/peg-grammar/src/Peg/Grammar/Interpret.hs:551-554,589`（551 から 554 行目は `M.Map` に対する `traverse`、589 行目はリストに対する `traverse`）

したがって、`Prelude.traverse` をリスト単相の関数として追加しても `Interpret.hs:551-554` を通せないため、`Traversable t` に対する多相メソッドである必要がある。

しかし、`mimoid-hs` の `languages/haskell/src/program.rs:829-860`（`topo_order`）は、853 から 855 行目でモジュール間のインポート循環を `import cycle through module '...'` として拒否する。
現在の `languages/haskell/lib/Data/Traversable.hs:10-12` は `Prelude` と `Data.Foldable` をインポートし、`languages/haskell/lib/Data/Foldable.hs:17-20` は `Prelude`、`Control.Applicative`、および `Data.Monoid` をインポートしているため、`Prelude.hs` から `Data.Traversable` をインポートできない。

一方、`languages/haskell/lib/Data/Foldable.hs:22-49` の `class Foldable t` の型シグネチャは、`Prelude.hs` で既に定義されている `Monoid`（342 行目）、`Eq`（212 行目）、`Ord`（217 行目）、`Num`（237 行目）、`Bool`、`Int`、およびリストだけで閉じている。
`Data.Monoid` の `Dual`、`Endo`、`Sum`、`Product`、`All`、`Any` は、`Data/Foldable.hs:20,39-40,48-49` のデフォルトメソッド本体でのみ使われている。
また、`languages/haskell/lib/Data/Functor.hs:11` および `languages/haskell/lib/Data/Monoid.hs:15` は、`Prelude` が定義する型クラスをそのまま再エクスポートする慣例を採用している。

なお、`Prelude.hs` は 8 行目で `module Prelude where` としており、現在次の名前をリスト単相（または `Foldable` 非依存）で定義している。

- `Foldable` と衝突する名前: `foldr`（115 行目）、`foldl`（119 行目）、`foldl'`（123 行目）、`length`（149 行目）、`null`（164 行目）、`foldMap`（979 行目）、`sum`（1006 行目）、`product`（1009 行目）、`maximum`（1012 行目）、`minimum`（1016 行目）、`elem`（1043 行目）
- `Traversable` と衝突する名前: `mapM`（985 行目）、`sequence`（993 行目）

`Foldable` と `Traversable` に含まれ、`Prelude.hs` にまだ存在しないメソッド名は `fold`、`toList`、`traverse`、および `sequenceA` である。
さらに、`languages/haskell/lib/Data/Traversable.hs:2-8` のエクスポート一覧は `Traversable (..)`、`for`、`forM`、`mapM`、`sequence` であり、`traverse` と `sequenceA` は `Traversable (..)` 経由でエクスポートされている。
なお、`languages/haskell/lib/Data/Foldable.hs` と `languages/haskell/lib/Data/Traversable.hs` 以外の標準ライブラリでこれらをインポートしているのは `languages/haskell/lib/Data/Sequence.hs:18-19` のみである。

### 2. `Prelude` の `Functor ((,) a)` インスタンス欠落

`tett23/peg-hs` の `packages/peg-grammar/src/Peg/Grammar/Interpret.hs:296,307,309-314,320` は、`mapAccumL` および `op` が返す `(Int, _)` ペアに対して `<$>` を適用し、619 行目では `OGroup [([Step], Maybe Int)]`（168 行目）のペアに対して `fmap` を適用している。
このうち試作では `no instance for 'Functor (,) Int'` が発生した。

これに対し、`languages/haskell/lib/Prelude.hs:792-880` のタプルインスタンスには 2 要素の `Eq`、`Ord`、`Show`（792 から 799 行目）しかなく、`Functor ((,) a)` は存在しない。

### 3. `Data.Map.Internal` の `Functor`、`Foldable`、`Traversable` 欠落

`tett23/peg-hs` の `packages/peg-grammar/src/Peg/Grammar/Interpret.hs:551-554` は、`M.filter` と `repetitions` が返す `M.Map` に対して `traverse (const newTable)` 等を呼び出している。
しかし、`languages/haskell/lib/Data/Map/Internal.hs:174-178` には `Eq (Map k a)` と `Show (Map k a)` のインスタンスしか存在せず、`Functor (Map k)`、`Foldable (Map k)`、および `Traversable (Map k)` のいずれもない。

また、`languages/haskell/lib/` 配下には `Data/Map.hs`、`Data/Map/Internal.hs`、および `Data/Map/Strict.hs` の 3 ファイルだけが存在し、`Data/Map/Lazy.hs` は存在しない。
実際、`Interpret.hs:60` が `ML` としてインポートしているモジュールは `Data.Map.Lazy` ではなく `Data.Map` である（`import qualified Data.Map as ML`）。

### 4. `Data.Map` の `mapMaybe` 不在

`tett23/peg-hs` の `packages/peg-codegen/src/Peg/Codegen/Rust.hs:1783` は ``M.mapMaybe (`M.lookup` messagesMap) messageMap`` を呼び出している。
これに対し、`languages/haskell/lib/Data/Map/Internal.hs:5-32`、`languages/haskell/lib/Data/Map/Strict.hs:3-26`、および `languages/haskell/lib/Data/Map.hs:2-24` のいずれにも `mapMaybe` は定義またはエクスポートされていない。
なお、`Rust.hs` の全 `M.` 参照を走査した範囲では、`M.mapMaybe` 以外に `Data.Map.Strict` から欠落している識別子は見つからなかった。

### 5. 静的確認で見つかった追加の不足 2 件

上記 4 ファイルの修飾付き参照とインポートを静的走査した結果、次の 2 件の欠落が追加で確認された。

- `Data.Map.Strict.(!)`: `Interpret.hs:577,578,581,606,607` が `M.!`（`M` は `Data.Map.Strict`）を呼び出している。`languages/haskell/lib/Data/Map/Internal.hs:17,87-90` には `(!)` が定義およびエクスポート済みで、`languages/haskell/lib/Data/Map.hs:12` も再エクスポートしているが、`languages/haskell/lib/Data/Map/Strict.hs:3-26` のエクスポート一覧から漏れている。
- `Data.Text.map`: `packages/peg-codegen/src/Peg/Codegen/Rust.hs:1815` が `T.map (\c -> if isIdentCh c then c else '_') t` を呼び出している。`languages/haskell/lib/Data/Text.hs:3-53` には `map` が定義されていない（同じファイル 185 行目と 188 行目の `toLower` および `toUpper` は `pack (P.map ... (unpack t))` を用いている）。

## 実装すること

### 1. `Foldable` と `Traversable` の `Prelude.hs` への移動と再エクスポート

`languages/haskell/lib/Data/Foldable.hs:22-75` の `class Foldable t` およびインスタンス（`[]`、`Maybe`、`Either a`）と、`languages/haskell/lib/Data/Traversable.hs:14-35` の `class (Functor t, Foldable t) => Traversable t` およびインスタンス（`[]`、`Maybe`、`Either a`）を `languages/haskell/lib/Prelude.hs` へ移動する。
これにより、`Prelude` は `Foldable (..)` と `Traversable (..)`（`traverse`、`sequenceA`、`mapM`、`sequence` を含む）を循環インポートなしで直接エクスポートする。

`Prelude.hs` 内の `class Foldable` のデフォルトメソッドは、`Data.Monoid` のラッパー型（`Dual`、`Endo`、`Sum`、`Product`）に依存しない形で記述する。
既存のリスト単相関数 `foldr`、`foldl`、`foldl'`、`foldMap`、`length`、`null`、`sum`、`product`、`maximum`、`minimum`、`elem`、`mapM`、および `sequence` は、`Foldable` と `Traversable` のクラスメソッドに置き換え、内部のリスト用実装は `listFoldr`、`listFoldl`、`listFoldl'`、`listLength`、`listElem` のような補助定義として保持する。

一方、`languages/haskell/lib/Data/Foldable.hs` と `languages/haskell/lib/Data/Traversable.hs` は、それぞれ `import Prelude (..., Foldable (..), ...)` および `import Prelude (..., Traversable (..), ...)` で同じ型クラスを取り込んで再エクスポートする（`Data.Functor` や `Data.Monoid` と同じ形）。
`Data.Foldable` の `traverse_`、`for_`、`sequenceA_`、`asum`、`concat`、`concatMap`、`and`、`or`、`any`、`all`、`notElem` および `Data.Traversable` の `for`、`forM`、`mapM`、`sequence` のエクスポート契約は維持する。

### 2. `Prelude.hs` への `Functor ((,) a)` インスタンス追加

`languages/haskell/lib/Prelude.hs:799`（`Show (a, b)` の直後）に、`instance Functor ((,) a)` を追加する。
実装は `fmap f (x, y) = (x, f y)` とし、第 1 要素を評価も変更もせず、第 2 要素に関数 `f` を適用する。

### 3. `Data.Map.Internal` への `Functor`、`Foldable`、`Traversable` インスタンス追加

`languages/haskell/lib/Data/Map/Internal.hs:178`（`Show (Map k a)` の直後）に、`instance Functor (Map k)`、`instance Foldable (Map k)`、および `instance Traversable (Map k)` の 3 インスタンスを追加する。
`Foldable` と `Traversable` が `Prelude` へ移動するため、`Data.Map.Internal.hs` に新しい `import` 行を増やさずに定義できる。

各インスタンスは既存の `Data.Map.Internal` の木構造とキー昇順の走査順を保つ。
`Functor` は既存の `map` を再利用し、`Foldable` は `foldr` と `foldl` の双方を `toAscList` と同じキー昇順の値列に対する右畳み込みおよび左畳み込みとして定義し、`null` と `length` は既存の `Tip` 判定と `size` を使う。
`Traversable` の `traverse` は、左部分木、現在値、右部分木の昇順で `f` を適用し、得られた値を `prim'seq` で正格評価して既存の `Bin n k v l' r'` に格納する（`Data.Map.Internal.hs:4` の不変方針と一致）。

### 4. `Data.Map.Internal`、`Data.Map.Strict`、`Data.Map` への `mapMaybe` 追加

`languages/haskell/lib/Data/Map/Internal.hs` の `filter`（155 から 160 行目）の近傍に `mapMaybe :: (a -> Maybe b) -> Map k a -> Map k b` を追加する。
再構成には既存の `link` と `link2`（198 から 212 行目）を使用し、`Just y` の場合は `prim'seq y (link k y l' r')`、`Nothing` の場合は `link2 l' r'` を返すことで、平衡条件と `size` キャッシュを維持する。
あわせて、`Data.Map.Internal`、`Data.Map.Strict`、および `Data.Map` のエクスポート一覧に `mapMaybe` を追加する。

### 5. `Data.Map.Strict` への `(!)` 再エクスポート追加

`languages/haskell/lib/Data/Map/Strict.hs:10`（`findWithDefault` の直後）に、`(!)` を追加する。
実装は `Data.Map.Internal.hs:87-90` に既に存在する `(!)` をそのまま再利用する。

### 6. `Data.Text` への `map` 追加

`languages/haskell/lib/Data/Text.hs` に `map :: (Char -> Char) -> Text -> Text` を追加し、エクスポート一覧に載せる。
定義は同じファイルの `toLower` および `toUpper`（185 行目、188 行目）と同じく `map f t = pack (P.map f (unpack t))` とする。

## 実装しないこと

- 存在しない `Data.Map.Lazy` モジュールの新設、および `Data.Map.Internal` の `map` や `insert` の遅延化は、本 ADR の範囲外とする。
- `Data.Map.Internal` の `mapMaybeWithKey` および `traverseWithKey` の追加は、`peg-hs` の 4 ファイルで使用が確認されていないため見送る。
- 3 要素以上のタプルに対する `Functor`、または `(,) a` に対する `Foldable`、`Traversable`、`Applicative`、`Monad` の追加は、今回の統合に不要なため範囲外とする。
- `Prelude.hs` の `concat`、`concatMap`、`and`、`or`、`any`、`all`、`notElem` の `Foldable` 化（`Data.Foldable` 側の一般化版はそのまま維持する）は、変更を最小限に保つため範囲外とする。
- `languages/haskell/src/program.rs` の `topo_order` における循環インポート許可、または `infer.rs` への `Data.Traversable` 暗黙インポート追加は行わない。

## 型とデータ構造

追加または移動するクラスおよび関数シグネチャは次のとおりである。

```haskell
-- languages/haskell/lib/Prelude.hs（Data.Foldable と Data.Traversable から移動）
class Foldable t where
  fold :: Monoid m => t m -> m
  foldMap :: Monoid m => (a -> m) -> t a -> m
  foldr :: (a -> b -> b) -> b -> t a -> b
  foldl :: (b -> a -> b) -> b -> t a -> b
  foldl' :: (b -> a -> b) -> b -> t a -> b
  toList :: t a -> [a]
  null :: t a -> Bool
  length :: t a -> Int
  elem :: Eq a => a -> t a -> Bool
  maximum :: Ord a => t a -> a
  minimum :: Ord a => t a -> a
  sum :: Num a => t a -> a
  product :: Num a => t a -> a

class (Functor t, Foldable t) => Traversable t where
  traverse :: Applicative f => (a -> f b) -> t a -> f (t b)
  sequenceA :: Applicative f => t (f a) -> f (t a)
  mapM :: Monad m => (a -> m b) -> t a -> m (t b)
  sequence :: Monad m => t (m a) -> m (t a)

instance Functor ((,) a) where
  fmap f (x, y) = (x, f y)
```

```haskell
-- languages/haskell/lib/Data/Map/Internal.hs
instance Functor (Map k) where
  fmap = map

instance Foldable (Map k) where
  foldr _ z Tip = z
  foldr f z (Bin _ _ x l r) = foldr f (f x (foldr f z r)) l
  foldl _ z Tip = z
  foldl f z (Bin _ _ x l r) = foldl f (f (foldl f z l) x) r
  null Tip = True
  null _ = False
  length = size

instance Traversable (Map k) where
  traverse _ Tip = pure Tip
  traverse f (Bin n k x l r) =
    (\l' x' r' -> prim'seq x' (Bin n k x' l' r')) <$> traverse f l <*> f x <*> traverse f r

mapMaybe :: (a -> Maybe b) -> Map k a -> Map k b
mapMaybe _ Tip = Tip
mapMaybe f (Bin _ k x l r) =
  let l' = mapMaybe f l
      r' = mapMaybe f r
  in case f x of
       Just y  -> prim'seq y (link k y l' r')
       Nothing -> link2 l' r'
```

```haskell
-- languages/haskell/lib/Data/Text.hs
map :: (Char -> Char) -> Text -> Text
map f t = pack (P.map f (unpack t))
```

## 不変条件

- I1: `Prelude.traverse`、`Prelude.sequenceA`、`Prelude.mapM`、および `Prelude.sequence` は、`Data.Traversable` の同名クラスメソッドと同一の型クラス `Traversable` に属し、循環インポートを発生させない。
- I2: `Data.Traversable` または `Data.Foldable` をインポートしたモジュールは、`Prelude` の `Foldable`、`Traversable`、`traverse`、`sequenceA`、`mapM`、`sequence` と名前衝突しない。
- I3: `fmap f (x, y)` は `(x, f y)` を返し、第 1 要素 `x` を評価も変更もしない。
- I4: `Map k` の `Functor`、`Foldable`、`Traversable` インスタンスは、キーの昇順（`toAscList` と同じ順）で要素を処理し、`traverse` が返す `Map k b` は入力と同じキー集合およびノード数 `size` を保持し、値を格納前に正格評価する。
- I5: `Data.Map.Strict.mapMaybe`（および `Data.Map.mapMaybe`、`Data.Map.Internal.mapMaybe`）は、`f x` が `Just y` を返すエントリだけを集めた `fromList [(k, y) | (k, x) <- toAscList m, Just y <- [f x]]` と等しく、各ノードの `size` キャッシュと平衡条件（`sl + sr <= 1`、または `sr <= 3 * sl` かつ `sl <= 3 * sr`）を保つ。
- I6: `Data.Map.Strict.(!)` は `Data.Map.Internal.(!)` と同一であり、存在するキーでは対応値を返し、存在しないキーではエラー `"Data.Map.!: given key is not an element in the map"` で停止する。
- I7: `Data.Text.map f t` は `Data.Text.pack (Prelude.map f (Data.Text.unpack t))` と等しく、空テキストやマルチバイト UTF-8 文字でも文字境界を保つ。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Data.Traversable` をインポートせずに `traverse (\x -> Just (x + 1)) [1, 2, 3]` と `traverse (const (Just 0)) (M.fromList [(1, "a"), (2, "b")])` | 前者は `Just [2, 3, 4]`、後者は `Just (M.fromList [(1, 0), (2, 0)])` | I1, I4 |
| `import Data.Foldable (toList)` と `import Data.Traversable (for, Traversable)` を併用して `traverse` と `toList` を呼ぶ | 名前衝突せずコンパイルが通り期待値を返す | I1, I2 |
| `snd (fmap (+ 1) (undefined, 41))` および `(+ 1) <$> (10, 41)` | 前者は `fst` を評価せず `42`、後者は `(10, 42)` | I3 |
| `traverse (\x -> Just x) M.empty` | `Just M.empty`（`size == 0`） | I4 |
| `M.fromList [(1, "a"), (2, "b"), (3, "c")]` に効果ログ付きで `traverse` を適用 | キー `1`、`2`、`3` の昇順で効果が実行され、`size == 3` の `Map` を返す | I4 |
| `M.mapMaybe Just M.empty`、`M.mapMaybe (const Nothing) m`、`M.mapMaybe (\x -> if x > 1 then Just (x * 10) else Nothing) (M.fromList [(1, 1), (2, 2), (3, 3)])` | 順に `M.empty`、`M.empty`、`M.fromList [(2, 20), (3, 30)]` | I5 |
| `M.fromList [(k, k) | k <- [1..20]]` に対して一部キーだけを残す `M.mapMaybe` | `toAscList` が期待値と一致し `size` も一致 | I5 |
| `M.fromList [("a", 1)] M.! "a"` および `M.empty M.! "a"` | 前者は `1`、後者はエラー終了 | I6 |
| `T.map (\c -> if c == '-' then '_' else c) (T.pack "a-bあ-c")` と `T.map id T.empty` | 前者は `T.pack "a_bあ_c"`、後者は `T.empty` | I7 |

## 受けいれ条件

- A1: `mimoid` ルートおよび `languages/haskell`（`mimoid-hs`）で `cargo test --locked --all-targets`（既存テスト `tests/e2e.rs:1426-1427`、`tests/adr0135.rs:62` および新規 `tests/adr0153.rs` を含む）が通過する。
- A2: `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8` の `HighlightTextMate.hs:53,87,106,148,424,426`、`Incremental.hs:160`、`Interpret.hs:296,307,309-314,320,551-554,577-578,581,589,606-607,619`、および `Peg/Codegen/Rust.hs:1783,1815` を模したプログラムが `mimoid-hs` でコンパイルおよび実行できる。
- A3: `Data.Map.Internal` を共有する `Data.Map` と `Data.Map.Strict` の双方が `Functor`、`Foldable`、`Traversable`、`mapMaybe`、および `(!)` を提供する。

## テスト設計

- `languages/haskell/tests/adr0153.rs` を追加し、次の統合テストを実装する。
  - `adr0153_i1_i2_prelude_traverse_no_cycle_or_clash`: `Data.Traversable` を明示インポートしない状態での `traverse` / `sequenceA` / `mapM` / `sequence`（リストと `Map`）、および `Data.Foldable` / `Data.Traversable` 併用時の名前衝突なしを検証する。
  - `adr0153_i3_pair_functor_fmap_lazy_fst`: `(,) a` の `fmap` と `<$>`、および第 1 要素に `undefined` を置いたときの非評価を検証する。
  - `adr0153_i4_map_functor_foldable_traversable_order`: 空 `Map` と複数要素 `Map` に対する `fmap`、`foldr`、`foldl`、`toList`、`null`、`length`、および効果順（昇順）を保つ `traverse` を検証する。
  - `adr0153_i5_map_maybe_empty_drop_all_partial`: 空 `Map`、全要素削除、一部削除、および 20 要素からの間引きを `Data.Map.Strict` と `Data.Map` の双方で検証する。
  - `adr0153_i6_map_strict_bang_operator`: `Data.Map.Strict.(!)` のヒット時値取得と欠損時エラーを検証する。
  - `adr0153_i7_text_map_empty_and_multibyte`: `Data.Text.map` の空テキスト、ASCII 置換、およびマルチバイト UTF-8 文字混在時の境界維持を検証する。
  - `adr0153_a2_peg_hs_patterns`: `HighlightTextMate`、`Incremental`、`Interpret`（ペアの `<$>`、`M.filter` への `traverse`、`M.!`、`OGroup` の `fmap`）、および `Rust`（`M.mapMaybe`、`T.map`）相当の最小コードがコンパイルおよび実行できることを検証する。

## トレードオフ

`Prelude.traverse` を提供する案として、`languages/haskell/src/infer.rs` に `Data.Traversable` の暗黙インポートを特別に追加する案もある。
しかし、その案では `import Prelude (traverse)` が解決できず、`program.rs:856` の `topo_order` とも整合しない特例が増える。
`class Foldable` と `class Traversable` を `Prelude.hs` へ移動して `Data.Foldable` と `Data.Traversable` から再エクスポートする案は、GHC `base` の構成および既存 `Data.Functor` / `Data.Monoid` の慣例に一致し、循環インポートなしで `Prelude.traverse` を多相化できる。

`Traversable (Map k)` で値を正格評価するかどうかについては、`containers` の `Data.Map.Internal` は遅延評価だが、`mimoid-hs` は `Data.Map` と `Data.Map.Strict` の双方が単一の `Data.Map.Internal` を共有し、先頭コメント（4 行目）で値の正格格納を方針としている。
本 ADR は既存方針に合わせて `prim'seq` による正格格納を採るが、`ST` や `Maybe` の `traverse` では動作上の支障はない。

## 参考文献

- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0069](0069-haskell-base-library-expansion-and-deriving.md)
- [ADR 0135](0135-expand-hs-base-library-for-peg-hs.md)
- [ADR 0152](0152-haskell-tuple-ord-eq-and-ascii-mnemonic-escapes.md)
- `tett23/mimoid` `c2a6c70f708031b8a52cf21888286bac3a3fe52b`: `languages/haskell/lib/Prelude.hs:8,115-125,149-166,212-240,316-347,792-880,978-994,1006-1018,1043-1046`、`languages/haskell/lib/Data/Foldable.hs:2-75`、`languages/haskell/lib/Data/Traversable.hs:2-35`、`languages/haskell/lib/Data/Functor.hs:11`、`languages/haskell/lib/Data/Monoid.hs:15`、`languages/haskell/lib/Data/Sequence.hs:18-19`、`languages/haskell/lib/Data/Map/Internal.hs:4-36,42-44,87-90,155-178,198-212,229-232`、`languages/haskell/lib/Data/Map/Strict.hs:3-29`、`languages/haskell/lib/Data/Map.hs:2-27`、`languages/haskell/lib/Data/Text.hs:3-53,185,188`、`languages/haskell/src/program.rs:92,829-860`、`languages/haskell/src/infer.rs:3003-3004,3246-3248`
- `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8`: `packages/peg-grammar/src/Peg/Grammar/HighlightTextMate.hs:53,87,106,148,424,426`、`packages/peg-grammar/src/Peg/Grammar/Incremental.hs:160`、`packages/peg-grammar/src/Peg/Grammar/Interpret.hs:60,168,296,307,309-314,320,551-554,568-571,577-578,581,589,606-607,619`、`packages/peg-codegen/src/Peg/Codegen/Rust.hs:1783,1815`
- `tett23/emet ADR 0118`、`tett23/emet ADR 0124`
- Haskell 2010 / GHC `base` (`Prelude`, `Data.Foldable`, `Data.Traversable`, `Data.Functor`, `Data.Map.Strict`, `Data.Text`)
