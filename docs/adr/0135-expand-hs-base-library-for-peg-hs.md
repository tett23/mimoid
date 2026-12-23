# ADR 0135: peg-hs の純粋および準純粋パッケージ向け mimoid-hs BASE_LIBRARY 拡充と低水準 GHC/FFI 境界の分離

Status: superseded [{"part":"`Data.Array` の中身","by":["docs/adr/0205-add-haskell-arrays.md"],"kind":"replace"}]

## 文脈

[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) は、`peg-runtime` が使う標準ライブラリのサブセットを `mimoid-hs` の `BASE_LIBRARY`（`languages/haskell/src/program.rs:91-219`）へ追加した。
しかし、`tett23/emet` における `peg-hs` の `lang = "haskell"` 依存としての取り込み調査において、`peg-runtime` の非 `Cbor.Direct` 部分に加えて `peg-grammar`、`peg-codegen`、`peg-lsp` が参照する複数の標準モジュールが `BASE_LIBRARY` に不足していることが判明した。

不足しているモジュールには、純粋なデータ構造や文字列操作で完結するものと、GHC ランタイム固有の低水準プリミティブに依存するものが混在している。
そのため、Emet および `mimoid-hs` の前提で実装可能な標準モジュールの範囲を明確に定義し、実装対象外の低水準モジュールとの境界を分離する必要がある。

本 ADR は、`peg-hs` の純粋および準純粋パッケージ（`peg-runtime` の非 `Cbor.Direct` 部分、`peg-grammar`、`peg-codegen`、`peg-lsp`）が参照する標準モジュールのうち、`mimoid-hs` の `BASE_LIBRARY` へ追加するモジュール群と提供範囲を定める。
あわせて、`Peg.Runtime.Cbor.Direct` が参照する `GHC.IO` や `Foreign.*` などの低水準モジュール、および OS ファイルシステム操作を除外対象として規定する。

## 調査した事項

`mimoid`（`e1285a1d93d53512d983f63cc13548e9079f64`）の `languages/haskell/src/program.rs:91-219` には 61 個の標準モジュールが `BASE_LIBRARY` として登録されている。
一方、`tett23/peg-hs`（`671b3a6e13bb5f19a1448b9944cf271add9ded14`）の 4 パッケージ（`peg-runtime`、`peg-grammar`、`peg-codegen`、`peg-lsp`）の全 `import` 文を `BASE_LIBRARY` と照合したところ、不足モジュールは次の表のとおり 3 群に分かれた。

| 分類 | 不足モジュール | 参照元パッケージとファイル | 使用されている主なシンボル |
| --- | --- | --- | --- |
| 純粋計算とデータ構造 | `Data.ByteString.Char8` | `peg-grammar`（`Outline.hs`）、`peg-lsp`（`Rpc.hs`） | `pack`, `unpack`, `lines`, `filter`, `break`, `all` |
| 純粋計算とデータ構造 | `Data.Sequence` | `peg-lsp`（`Server.hs`） | `Seq`, `fromList`, `lookup`, `length` |
| 純粋計算とデータ構造 | `Text.Read` | `peg-lsp`（`Json.hs`, `Rpc.hs`） | `readMaybe` |
| 純粋計算とデータ構造 | `Numeric.Natural` | `peg-codegen`（`Peg/Codegen.hs`） | `Natural` |
| 純粋計算とデータ構造 | `Data.Graph` | `peg-grammar`（`Check.hs`, `Labels.hs`） | `SCC (..)`, `stronglyConnComp` |
| 純粋計算とデータ構造 | `Data.Map` | `peg-grammar`（`Interpret.hs`） | `Map`, `map`, `(!)` |
| 純粋計算とデータ構造 | `System.FilePath` | `peg-grammar`（`Import/Files.hs`） | `joinPath`, `splitDirectories`, `takeDirectory`, `(</>)` |
| テキスト入出力 | `Data.Text.IO` | `peg-lsp`（`Peg/Lsp.hs`） | `hPutStrLn`（`stderr` 向け） |
| 配列（`Cbor.Direct` 内にも出現） | `Data.Array` | `peg-runtime`（`Cbor/Direct.hs`） | `Array`, `listArray`, `(!)` |
| 配列（`Cbor.Direct` 内にも出現） | `Data.Array.Byte` | `peg-runtime`（`Cbor/Direct.hs`） | `ByteArray (..)` |
| OS ファイル操作 | `System.Directory` | `peg-grammar`（`Import/Files.hs`） | `doesFileExist`, `pathIsSymbolicLink` |
| OS ファイル操作 | `System.IO.Error` | `peg-grammar`（`Import/Files.hs`） | `isPermissionError` |
| 低水準 GHC と FFI | `GHC.IO`, `GHC.ForeignPtr`, `Foreign.*`, `Data.ByteString.Unsafe`, `Data.ByteString.Builder.Internal`, `Data.Text.Foreign` | `peg-runtime`（`Cbor/Direct.hs`） | `IO (..)`, `unIO`, `ForeignPtr`, `Ptr`, `Storable`, `allocaBytes`, `mallocBytes`, `reallocBytes`, `copyBytes` |

さらに、`mimoid-hs` の既存の標準ライブラリ実装を確認した。
`Prelude.hs:17` は `type Integer = Int` を定義しており、任意精度整数ではなく 64 ビット符号付き整数を用いる。
`Prelude.hs:261-272` には `Read` 型クラスおよび `reads`、`read` が既に実装されている。
`Data.ByteString.hs` は `Data.ByteString.Internal` 上のバイト配列ラッパーとして実装され、`Data.Map.Strict.hs` は `Data.Map.Internal` を再エクスポートする薄いモジュールとして実装されている。
`System.IO.hs:1-9` は `Prelude` の `IO`、`putStr`、`putStrLn`、`print` のみを再エクスポートしており、`Handle` および `stderr` を持たない。

## 実装すること

`languages/haskell/lib/` に次のモジュールを追加し、`languages/haskell/src/program.rs` の `BASE_LIBRARY` へ登録する。
あわせて、関連する既存モジュール（`System.IO` および `Data.Map.Internal`）に最小限の補助定義を追加する。

1. **`Data.ByteString.Char8` の追加**:
   - 既存の `Data.ByteString`、`Data.ByteString.Internal`、および `Data.Char`（`ord`, `chr`）を用いて、`pack`、`unpack`、`length`、`take`、`drop`、`lines`、`filter`、`break`、`all`、`any`、`stripPrefix`、`empty`、`null` を純粋に実装する。
   - 文字とバイトの変換は ISO-8859-1 下位 8 ビット切り詰め（`fromIntegral (ord c) :: Word8`）とし、GHC の `bytestring` と同じ振る舞いにそろえる。
2. **`Data.Sequence` の追加**:
   - 2-3 フィンガーツリーまたは平衡二分木による永続シーケンス `Seq a` を純粋に実装する。
   - `empty`、`singleton`、`fromList`、`null`、`length`、`lookup`、`index`、`(<|)`、`(|>)`、`><`、および `Functor`、`Foldable`、`Traversable`、`Semigroup`、`Monoid`、`Eq`、`Show` インスタンスを提供する。
3. **`Text.Read` の追加**:
   - `Prelude` の `Read` 型クラスと `reads` を利用し、`readMaybe :: Read a => String -> Maybe a` および `readEither :: Read a => String -> Either String a` を実装する。
   - 既存の `read`、`reads`、`readsPrec` も再エクスポートする。
4. **`Numeric.Natural` の追加**:
   - `Prelude` の `type Integer = Int` 前提に合わせ、`newtype Natural = Natural Int` を定義する。
   - 構築（`fromInteger`）、減算（`(-)`）、`toEnum`、`pred` で負の値が生じた場合は `error "Arithmetic underflow"`（`Underflow`）を送出して非負不変条件を保つ。
   - `Eq`、`Ord`、`Num`、`Enum`、`Real`、`Integral`、`Show`、`Read` インスタンスを提供する。
5. **`Data.Graph` の追加**:
   - `SCC a`（`AcyclicSCC a | CyclicSCC [a]`）および `stronglyConnComp :: Ord key => [(node, key, [key])] -> [SCC node]` を Tarjan の強連結成分分解アルゴリズムで純粋に実装する。
   - トポロジカル順（逆ポストオーダー）の並び順と `flattenSCC`、`flattenSCCs` を提供する。
6. **`Data.Map` の追加**:
   - 既存の `Data.Map.Internal` を基盤とし、`Data.Map.Strict` が欠いている `map`、`(!)`、`elems`、`keys`、`toList`、`fromList`、`member`、`notMember` 等を `Data.Map.Internal` と `Data.Map` へ補完する。
7. **`System.FilePath` の追加**:
   - POSIX 形式の純粋パス操作（`(</>)`、`joinPath`、`splitDirectories`、`takeDirectory`、`takeFileName`、`takeExtension`）を文字列操作のみで実装する。
8. **`Data.Array` の追加**:
   - 既存の `Data.Array.Unboxed` と同じく `prim'arrayNew`、`prim'arraySet`、`prim'arrayGet`、`prim'runIO` を用いて、`Array i e`、`listArray`、`bounds`、`(!)`、`elems` を実装する。
9. **`Data.Array.Byte` の追加**:
   - `Data.ByteString.Internal` の `ByteString` または同等のマネージドバイト配列を内包する `newtype ByteArray = ByteArray ByteString`（GHC の生 `ByteArray#` 非公開版）として定義する。
   - 長さ取得やバイト読み出し等の純粋操作（`sizeofByteArray`、`indexByteArray`、`byteArrayFromList`）と `Eq` インスタンスを提供する。
10. **`System.IO` 最小 `Handle` 拡張と `Data.Text.IO` の追加**:
    - `System.IO` に最小のハンドル型 `Handle`（`stdout`、`stderr`）と `hPutStr`、`hPutStrLn` を追加し、`Data.Text.IO` で `putStr`、`putStrLn`、`hPutStr`、`hPutStrLn` を提供する。
    - `stderr` への出力が標準出力と混ざる環境またはランタイム未実装の間は、ランタイムプリミティブ（`prim'eputStr` 等）の追加までは `Handle` 抽象と純粋変換（`T.unpack`）の境界を保ち、コンパイルおよびリンクの成立を保証する。

## 実装しないこと

- `Peg.Runtime.Cbor.Direct` が参照する低水準 GHC および FFI モジュール群（`GHC.IO`、`GHC.ForeignPtr`、`Foreign.Ptr`、`Foreign.Storable`、`Foreign.Marshal.Alloc`、`Foreign.Marshal.Utils`、`Data.ByteString.Unsafe`、`Data.ByteString.Builder.Internal`、`Data.Text.Foreign`）の実装。
  `mimoid-hs` は Perceus RC ベースのマネージドヒープと MCore IR を用いるため、生ポインタ演算や GHC の `State# RealWorld`、`ByteArray#` 内部表現は再現しない。
- `Data.Array.Byte` における GHC 未ボックス化プリミティブ型 `ByteArray#` コンストラクタの露出。
- `System.Directory`（`doesFileExist`, `pathIsSymbolicLink`）、`System.IO.Error`（`isPermissionError`）、および `Data.Text.IO` の任意パスファイル入出力（`readFile`, `writeFile`）など、OS ファイルシステムプリミティブを要する機能の実装。
  これらは Emet のホスト側依存解決または後続の IO プリミティブ ADR へ委ねる。
- `Numeric.Natural` における 64 ビットを超える任意精度多倍長整数演算。
- `peg-clib`、`peg-hooks`、`peg-cli` が固有に参照する C FFI、Cabal フック、およびプロセス起動モジュール群の実装。

## 型とデータ構造

追加する主要な公開型とコンストラクタは次のとおりである。

```haskell
-- Numeric.Natural
newtype Natural = Natural Int

-- Data.Graph
data SCC vertex
  = AcyclicSCC vertex
  | CyclicSCC [vertex]

-- Data.Sequence
data Seq a = ...  -- 内部表現は 2-3 フィンガーツリーまたは平衡木（コンストラクタ非公開）

-- Data.Array
data Array i e = Array Int Int (Arr e)

-- Data.Array.Byte（GHC の ByteArray# は露出しない）
newtype ByteArray = ByteArray ByteString

-- System.IO
data Handle = Stdout | Stderr
```

## 不変条件

- I1: 本 ADR で追加する全 10 モジュール（`Data.ByteString.Char8`, `Data.Sequence`, `Text.Read`, `Numeric.Natural`, `Data.Graph`, `Data.Map`, `System.FilePath`, `Data.Array`, `Data.Array.Byte`, `Data.Text.IO`）は `BASE_LIBRARY` に登録され、`StrictHaskell2010` ポリシーのもとでコンパイルおよび型検査を通過し、純粋モジュール群の操作が標準ライブラリの意味論（負値 `Natural` のアンダーフロー停止、強連結成分の分解、`readMaybe` のパース失敗時 `Nothing` 等）を満たす。
- I2: `Peg.Runtime.Cbor.Direct` の低水準モジュール群（`GHC.IO`, `Foreign.Ptr`, `Foreign.Storable`, `Foreign.Marshal.*`, `Data.ByteString.Unsafe`, `Data.Text.Foreign`, `GHC.ForeignPtr`, `Data.ByteString.Builder.Internal`）および OS ファイルシステムモジュール（`System.Directory`, `System.IO.Error`）は `BASE_LIBRARY` に含まれず、それらを `import` したプログラムは未実装の誤動作を起こさず `unknown module` 診断で拒否される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空バイト列 `BC.pack ""` への `BC.lines` と `BC.all isSpace` | `[]` および `True` を返す | I1 |
| 空シーケンス `Seq.empty` と 1 要素以上への `Seq.lookup` / `Seq.length` | 空では `Nothing` / `0`、範囲外インデックスでは `Nothing` を返す | I1 |
| `readMaybe "42" :: Maybe Int` と `readMaybe "abc" :: Maybe Int` と余剰文字 `"42x"` | `Just 42`、`Nothing`、`Nothing` を返す | I1 |
| `fromInteger 0 :: Natural`、境界減算 `0 - 1 :: Natural`、負値リテラル `(-1) :: Natural` | `0` は正常値、`0 - 1` と負値リテラルは実行時エラー（アンダーフロー）で停止する | I1 |
| 空グラフ `stronglyConnComp []` と循環を含む 3 頂点グラフ | 空グラフでは `[]`、循環グラフでは `CyclicSCC` を含むトポロジカル順リストを返す | I1 |
| `Data.Map` における `empty` への `(!)` と要素あり `Map` への `map` | 存在しないキーへの `(!)` はエラーで停止し、`map` は全値に関数を適用した `Map` を返す | I1 |
| `System.FilePath` における `takeDirectory "a"` と `"a" </> "b"` | `"."` および `"a/b"` を返す | I1 |
| `Data.Array` の空範囲 `(1, 0)` と単一要素 `(0, 0)` への `listArray` と範囲外 `(!)` | 範囲外添字はエラーで停止し、範囲内要素は期待値を返す | I1 |
| `Data.Array.Byte` の `byteArrayFromList []` と `[65, 66]` への `sizeofByteArray` / `indexByteArray` | 長さ `0` と `2`、添字 `0` で `65` を返す | I1 |
| `import GHC.IO` または `import Foreign.Ptr` を含むプログラム | `BASE_LIBRARY` 未登録のため `unknown module` 診断でコンパイルを拒否する | I2 |

## 受けいれ条件

- A1: `languages/haskell/tests/adr0135.rs` の全テストが Wasm32 ターゲットおよびネイティブターゲットで通過する。
- A2: `peg-hs` の非 `Cbor.Direct` モジュール（`peg-runtime`、`peg-grammar`、`peg-codegen`、`peg-lsp`）の外部 `import` のうち、OS ファイルシステム操作（`System.Directory`、`System.IO.Error`）を除くすべての純粋および準純粋モジュールが `BASE_LIBRARY` 上で解決できる。

## テスト設計

`languages/haskell/tests/adr0135.rs` を追加し、次の識別子名で自動テストを実装する。

- `adr0135_i1_bytestring_char8_and_text_read_and_filepath`: `Data.ByteString.Char8`（`pack`, `unpack`, `lines`, `break`, `all`）、`Text.Read`（`readMaybe` の成功、失敗、および余剰文字境界）、および `System.FilePath`（`takeDirectory`, `(</>)`, `splitDirectories`, `joinPath`）を組み合わせた最小プログラムを実行し、期待出力を検証する。
- `adr0135_i1_sequence_graph_map_and_arrays`: `Data.Sequence`（空および範囲外 `lookup`、`fromList`、`length`）、`Data.Graph`（空グラフおよび循環と非循環が混在するグラフの `stronglyConnComp`）、`Data.Map`（`fromList`, `map`, `(!)`）、`Data.Array`（`listArray`, `bounds`, `(!)`）、および `Data.Array.Byte`（`byteArrayFromList`, `sizeofByteArray`, `indexByteArray`）を実行し、期待出力を検証する。
- `adr0135_i1_natural_arithmetic_and_underflow_guard`: `Numeric.Natural` の正常加算、乗算、およびゼロ境界と、`0 - 1 :: Natural` のアンダーフロー停止を検証する。
- `adr0135_i1_text_io_and_system_io_handle`: `System.IO` の `Handle`（`stdout`, `stderr`）と `Data.Text.IO.hPutStrLn` を用いたプログラムがコンパイルおよび実行を通過することを検証する。
- `adr0135_i2_low_level_cbor_direct_and_os_fs_modules_rejected`: `GHC.IO`、`Foreign.Ptr`、`Data.ByteString.Unsafe`、`System.Directory` のそれぞれを `import` した最小プログラムが、`unknown module` 診断でコンパイル拒否されることを検証する。
- `adr0135_a2_peg_hs_non_direct_imports_resolved`: `peg-hs` の非 `Cbor.Direct` パッケージ（`peg-runtime`、`peg-grammar`、`peg-codegen`、`peg-lsp`）が参照する外部 `import` のうち、`System.Directory` および `System.IO.Error` を除く全モジュール名が `BASE_LIBRARY` に含まれることを検証する。

## トレードオフ

`Numeric.Natural` を 64 ビット符号付き整数（`Int`）の非負ラッパーとして実装する案は、GHC の任意精度 `Natural` と異なり $2^{63}$ 以上の整数を扱えない制約がある。
しかし、`mimoid-hs` の `Prelude` が既に `type Integer = Int` を前提としているため、`Natural` のみへ多倍長整数ライブラリを持ち込むと `fromIntegral` や既存の `Integral` 境界と型表現が乖離する。
`Peg.Codegen` での主な用途は非負カウンタと状態インデックスであるため、現行 `Int` 基盤の非負ガード付き `newtype` が最も一貫性と実装コストの均衡に優れる。

`Data.Array.Byte` において GHC の `ByteArray#` 内部表現を露出せず `ByteString` ベースの `newtype ByteArray` とする案は、`Cbor.Direct` のような未ボックス化プリミティブ直結コードとは互換性を持たない。
一方、`Cbor.Direct` は同時に `GHC.IO` や `Foreign.*` にも依存するため、`ByteArray#` だけを追加してもコンパイルできない。
純粋なバイト配列型としての互換性だけを提供し、低水準メモリ操作を除外する境界の方が、MCore のメモリモデルと安全性を保てる。

`Data.Text.IO` と `System.IO` で `Handle`（`stdout`, `stderr`）と `hPutStrLn` までを対象とし、`System.Directory` や任意パス `readFile` / `writeFile` を本 ADR から除外する案は、`Peg.Grammar.Import.Files` をそのまま取り込めない制約を残す。
しかし、ファイルシステム操作はランタイムのシステムコール境界およびサンドボックス権限設計と不可分であり、標準ライブラリ拡充の純粋モジュール群と切り離して別 ADR で設計する方が依存関係が明確になる。

## 参考文献

- `tett23/emet` 調査報告書: `docs/research/2026-12-18-peg-hs-haskell-import-coverage.md`（`tett23/peg-hs` `3ec8b813e6fa09bebc828864abd2239418058e99` / `671b3a6e13bb5f19a1448b9944cf271add9ded14`）
- [ADR 0049: Haskell のフロントエンドに、peg-runtime が使う標準のライブラリと型クラスの意味を足す](0049-haskell-base-library-for-peg-runtime.md)
- `languages/haskell/src/program.rs:91-219`（`BASE_LIBRARY` 定義、`mimoid` `e1285a1d93d53512d983f63cc13548e9079f64`）
- `languages/haskell/lib/Prelude.hs:17, 261-272`
- `languages/haskell/lib/System/IO.hs:1-9`
- `languages/haskell/lib/Data/Map/Internal.hs` および `languages/haskell/lib/Data/Map/Strict.hs`
- `languages/haskell/lib/Data/ByteString.hs` および `languages/haskell/lib/Data/Array/Unboxed.hs`
