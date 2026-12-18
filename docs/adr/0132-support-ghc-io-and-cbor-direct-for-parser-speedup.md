# ADR 0132: GHC.IO および Peg.Runtime.Cbor.Direct 経路のサポートによるパーサー高速化

Status: accepted-pending

## 文脈

[2026-12-18 計測報告](../research/2026-12-18-post-adr0130-speed-and-heap-measurement.md)では、`ADR 0124`〜`0130` によって `Emet` パーサーの `peghs_parse_cbor_cst` が 3.03 倍（4 KB 入力で `5,489.47 ms → 1,809.31 ms`）に高速化された。
しかし、GHC `-O2` 実行（`92.82 ms`）と比較すると依然として約 19.5 倍の差がある。

現在の `mimoid` 向けビルド構成（[2026-12-18 計測報告](../research/2026-12-18-post-adr0130-speed-and-heap-measurement.md)の 14 行および 23 行）では、`peg-hs` の高速 CBOR エンコード経路である `Peg.Runtime.Cbor.Direct`（`Direct.hs`）を除外して `Peg.Runtime.Cbor` を使用している。
`Direct.hs` が依存する `GHC.IO`（`IO (..)` および `unIO`）、`ByteArray#` / `MutableByteArray#` ベースのゼロコピー操作、および低レベルバッファプリミティブを `mimoid` でコンパイル可能にすることで、中間 `Json` ツリーと `Builder` 構築のオーバーヘッドを削減し、パーサー全体のさらなる高速化を図る。

## 調査した事項

`peg-hs` の `/Users/tett23/repositories/src/github.com/tett23/peg-hs/packages/peg-runtime/src/Peg/Runtime/Cbor/Direct.hs`（以下 `Direct.hs`）と、`mimoid` の `languages/haskell/lib/` および `languages/haskell/src/` を照合し、不足している機能と表現差分を確認した。

1. **`GHC.IO`（`IO (..)` と `unIO`）**:
   - `Direct.hs:75` は `import GHC.IO (IO (..), unIO)` を行い、`Direct.hs:165, 221, 239` で `unIO m s` を呼び出し、`Direct.hs:236, 324, 329, 724` で `IO (\s0 -> (# s1, a #))` によって `State# RealWorld` を直接受け渡す。
   - 一方、`mimoid` の `languages/haskell/lib/Prelude.hs:15` は `IO a` を不透明な `data IO a` として定義しており、`GHC.IO` モジュール（`IO (..)` コンストラクタと `unIO`）を持たない。また、`languages/haskell/src/lower.rs:1734` は `prim'runIO` を `call_closure(force(next()), vec![unit()])` として降下している。
2. **`ByteString` / `Text` / `ByteArray#` の内部表現差分**:
   - `Direct.hs:20, 32, 650, 696` は、`Text (ByteArray ba#) (I# off#) (I# len#)`（`Data.Array.Byte.ByteArray`）および `BSI.BS (ForeignPtr addr# fpc) (I# len#)`（`GHC.ForeignPtr.ForeignPtr`）へ直接パターンマッチし、`copyByteArrayToAddr#`（`Direct.hs:698`）、`indexWord8Array#`（`Direct.hs:497, 516`）、`copyAddrToAddrNonOverlapping#`（`Direct.hs:645, 651`）、`keepAlive#`（`Direct.hs:651`）を用いる。
   - 一方、`mimoid` の `languages/haskell/lib/Data/ByteString/Internal.hs:19` は `data ByteString`（`TAG_BYTEARRAY` 相当）、`languages/haskell/lib/Data/Text/Internal.hs:18` は `data Text = Text Array Int Int` として定義されており、`Data.Array.Byte`、`GHC.ForeignPtr`、`Data.Text.Foreign`、`Data.ByteString.Builder.Internal`、および `Data.ByteString.Unsafe` は `languages/haskell/lib/` に存在しない。
3. **`Foreign.*` と `Addr#` / `Ptr` プリミティブ**:
   - `Direct.hs:34-37, 120-153` は `Foreign.Marshal.Alloc`（`allocaBytes`, `free`, `mallocBytes`, `reallocBytes`）、`Foreign.Marshal.Utils`（`copyBytes`）、`Foreign.Ptr`（`Ptr`, `castPtr`, `minusPtr`, `nullPtr`, `plusPtr`）、および `Foreign.Storable`（`peekByteOff`, `poke`, `pokeByteOff`）を用いて 24 バイト状態構造体と拡張可能バイトバッファを操作する。
   - `Direct.hs:38-73` は `GHC.Exts` の `Addr#`, `Ptr (..)`, `readAddrOffAddr#`, `readIntOffAddr#`, `writeIntOffAddr#`, `writeWord8OffAddr#`, `plusAddr#`, `minusAddr#`, `ltWord#`, `uncheckedShiftRL#`, `word8ToWord#`, `wordToWord8#`, `(<#)`, `(<=#)`, `(==#)`, `(>=#)` を使用する。
   - `mimoid` の `languages/haskell/lib/GHC/Exts.hs`（14〜41 行、183〜202 行）には `State#`、`MutableByteArray#`、`newByteArray#`、`copyMutableByteArray#` などが実装済みである一方、`Addr#`、`ByteArray#`、`Ptr (..)` およびオフセット付きメモリ読み書きプリミティブは未実装である。
4. **`Control.Exception` と `System.IO.Handle`**:
   - `Direct.hs:17, 76, 99, 135, 354` は `Control.Exception (onException)` および `System.IO (Handle)`（`hPutCbor`, `hPutParseResultCbor`）を含む。

## 実装すること

1. **`GHC.IO` モジュールと `IO (..)` / `unIO` のサポート**:
   - `languages/haskell/lib/GHC/IO.hs` を追加し、`languages/haskell/src/program.rs` に登録する。
   - `IO a` を `State# RealWorld -> (# State# RealWorld, a #)` と整合する形（または既存の `prim'runIO` / `State#` 消去規則である [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) と両立するラッパ・プリミティブ）として扱い、`IO (\s0 -> (# s1, a #))` と `unIO m s` が正しい順序で実行されて値と状態タプルを返すようにする。
2. **CBOR 直接エンコード経路に必要な `GHC.Exts` / `Data.*` / `Foreign.*` 基盤の整備**:
   - `GHC.Exts`（`languages/haskell/lib/GHC/Exts.hs`）へ `ByteArray#`、`indexWord8Array#`、`word8ToWord#`、`wordToWord8#`、`ltWord#`、`uncheckedShiftRL#`、`(<#)`、`(<=#)`、`(==#)`、`(>=#)`、および `Addr#` / `Ptr` 関連プリミティブ（`plusAddr#`, `minusAddr#`, `readIntOffAddr#`, `writeIntOffAddr#`, `readAddrOffAddr#`, `writeWord8OffAddr#`, `copyAddrToAddrNonOverlapping#`, `copyByteArrayToAddr#`, `keepAlive#` 等）を追加する。
   - `Data.Array.Byte`、`Data.Text.Foreign`、`Data.ByteString.Unsafe`、`Data.ByteString.Builder.Internal`、`GHC.ForeignPtr`、および `Foreign.Ptr` / `Foreign.Storable` / `Foreign.Marshal.Alloc` / `Foreign.Marshal.Utils` の必要サブセットを `languages/haskell/lib/` に実装する（または `mimoid` の `MutableByteArray#` / `TAG_BYTEARRAY` 上へ安全に写像する）。
   - `Control.Exception (onException)` および `System.IO (Handle)` の最小定義（`Direct.hs` コンパイルに要する型・スタブまたは既存定義への接続）を補完する。
3. **`Peg.Runtime.Cbor.Direct` のコンパイルとバイト一致検証**:
   - `Direct.hs` を無修正（または最小限の `mimoid` 向け互換範囲の明記）で `mimoid-hs` によりコンパイルし、`renderParseResultCbor` の出力が `Peg.Runtime.Cbor.renderCbor . Peg.Runtime.Json.parseResultJson` とバイト単位で一致することを検証する。

## 実装しないこと

- `Handle` を使う実ファイル I/O（`hPutCbor` / `hPutParseResultCbor`）の OS ファイルディスクリプタ実装の全面追加（純粋バイト列経路 `renderParseResultCbor` の動作に必要な範囲を超えない）。
- `Foreign.Marshal.Alloc` の任意 C FFI ポインタ演算に対するサンドボックス外任意アドレスアクセスの許可（Wasm32 ターゲットおよびネイティブターゲットの境界規約に従う）。
- `Direct.hs` 以外の `peg-hs` 上流モジュールの全面書き換え。

## 型とデータ構造

`GHC.IO` および `Direct.hs` で使用する `Addr#` / `Ptr` / バッファ表現は、以下のいずれかの設計で整合させる。

1. **`IO a` と `GHC.IO` の整合**:
   - `IO a` を `newtype IO a = IO (State# RealWorld -> (# State# RealWorld, a #))` とするか、既存 `Prelude.IO` との互換のため `GHC.IO` に `IO` パターン・スマートコンストラクタ相当と `unIO :: IO a -> State# RealWorld -> (# State# RealWorld, a #)` を用意する。
   - [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) により `State# s` 幽霊トークンは消去されるため、展開後は余分なトークン確保を生じない。
2. **`Addr#` / `Ptr Word8` / `MutableByteArray#` の表現**:
   - ネイティブのヒープ管理（Perceus RC と `__mimoid_heap_in_use()`）および Wasm32 線形メモリとの整合を保つため、`mallocBytes` / `reallocBytes` / `allocaBytes` はオフヒープ C バッファ（または管理下の `TAG_BYTEARRAY` ベース＋オフセット）として表現し、`free` / `cleanup` で確実に解放する。

## 不変条件

- I1: `GHC.IO` の `IO (\s -> (# s', a #))` と `unIO` を組み合わせた計算を `unsafeDupablePerformIO`（または `prim'runIO`）で評価したとき、状態依存の副作用（配列・バッファ書き込み）が記述順にすべて実行されて期待値 `a` を返す。
- I2: `ByteArray#` / `MutableByteArray#` / `Addr#` に対する `writeWord8OffAddr#`、`writeIntOffAddr#`、`readIntOffAddr#`、`copyByteArrayToAddr#`、`copyAddrToAddrNonOverlapping#`、および `indexWord8Array#` が、空長（`0` バイト）、境界長（1 バイト、23/24 バイト、255/256 バイト、65535/65536 バイト）、およびマルチバイト UTF-8 `Text` で正しいバイト列を読み書きする。
- I3: `Peg.Runtime.Cbor.Direct.renderParseResultCbor` が生成する CBOR バイト列は、空 CST、エラーなし CST、エラーあり CST のいずれでも従来の `Peg.Runtime.Cbor.renderCbor . Peg.Runtime.Json.parseResultJson` と 1 バイトも違わず一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `IO (\s -> case unIO act s of (# s', x #) -> (# s', x + 1 #))` | `act` の副作用が 1 回実行され、`x + 1` を返す | I1 |
| `0` バイト、1 バイト、24 バイト、256 バイトの `Text` / `ByteString` を `pokeText#` / `pokeBS#` / `pokeHeadOf#` で書き出す | CBOR 重大型ヘッダと UTF-8 / バイト列が仕様どおりに書き出される | I2 |
| 空入力・4 KB 正常入力・20 KB 構文エラー入力を `Direct.renderParseResultCbor` でエンコードする | 従来の `renderCbor . parseResultJson` の出力バイト列と完全一致する | I1, I2, I3 |

## 受けいれ条件

- A1: `languages/haskell` の `adr0132` テスト群が `I1` から `I3` をすべて満たし、既存全言語テストに退行がない。
- A2: `Peg.Runtime.Cbor.Direct` を含めてコンパイルした `Emet` パーサーが、既存の 4 KB 入力（`a275c32349f9fcf0.emet`）および 20 KB 入力（`92b581dc8bb18a45.emet`）で従来経路と同一の CBOR バイト列を出力し、実行時間を計測・記録できる。

## テスト設計

`languages/haskell/tests/` に以下の識別子名でテストを追加する。

- `adr0132_i1_ghc_io_constructor_and_unio_preserve_effect_order`: `GHC.IO (IO(..), unIO)` を用いて複数の `State# RealWorld` 更新を連結し、`unsafeDupablePerformIO` で実行したときに順序どおりの副作用と結果が得られることを検証する。
- `adr0132_i2_addr_and_bytearray_primitives_match_cbor_encoding`: `Addr#` / `ByteArray#` / `Ptr` の読み書き・コピー・シフト・比較プリミティブを用いて 0 バイト、1 バイト、24 バイト、256 バイト境界の CBOR エンコードをテストし、期待バイト列と一致することを検証する。
- `adr0132_i3_cbor_direct_matches_legacy_cbor_bytes`: `Peg.Runtime.Cbor.Direct.renderParseResultCbor`（相当の最小 `SyntaxNode` / `SyntaxError` フィクスチャ）を `mimoid-hs` でコンパイル・実行し、従来の `renderCbor . parseResultJson` 出力とバイト一致することを検証する。
- `adr0132_a2_emet_parser_with_cbor_direct_speedup`: `Peg.Runtime.Cbor.Direct` を有効化した `Emet` パーサーの静的ライブラリをビルドし、4 KB / 20 KB 入力での CBOR 一致と速度・ヒープ残留を計測する（結合検証）。

## トレードオフ

`Direct.hs` をそのままコンパイル可能にするため `GHC.IO` と `Foreign.*` / `Addr#` プリミティブを `mimoid` 側へ追加する方式は、`peg-hs` 上流コードを分岐させずに GHC `-O2` 向けの最適化済み実装（メタデータ事前走査・`writeWith#` による直接書込）をそのまま取り込める利点がある。
一方、`mimoid` 専用の `Direct` 代替モジュールを別途維持する案は、上流 `peg-hs` との乖離と二重保守を生む。
ただし、`Foreign.Marshal.Alloc` による生ポインタ管理（`mallocBytes` / `reallocBytes` / `free`）は Wasm32 ターゲットとネイティブのヒープ計測（`__mimoid_heap_in_use()`）と独立するため、リーク防止のためテストで `cleanup` / `free` 経路の解放を必ず検証する。

## 参考文献

- [Emet パーサー速度・ヒープ残留および全言語テスト計測（2026-12-18）](../research/2026-12-18-post-adr0130-speed-and-heap-measurement.md)
- [ADR 0125: State# 幽霊トークン消去と UnboxedTuples / UnboxedSums の非ボックス化](0125-unboxed-tuples-sums-and-state-token-elimination.md)
- [ADR 0128: ネイティブ Word32 配列プリミティブとバルクコピーの最適化](0128-native-word32-array-and-bulk-copy-primops.md)
- `/Users/tett23/repositories/src/github.com/tett23/peg-hs/packages/peg-runtime/src/Peg/Runtime/Cbor/Direct.hs:11-78, 118-350, 488-725`
- `languages/haskell/lib/Prelude.hs:15`
- `languages/haskell/lib/GHC/Exts.hs:54-57, 135-203`
- `languages/haskell/lib/Data/ByteString/Internal.hs:19`
- `languages/haskell/lib/Data/Text/Internal.hs:18`
- `languages/haskell/src/lower.rs:1734`
