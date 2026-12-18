# ADR 0128: readWord32Array#・writeWord32Array#・copyMutableByteArray# のネイティブ PrimOp 化

Status: accepted-pending

## 文脈

[ADR 0120](0120-peghs-0136-parser-compilation.md) では、`Peg.Runtime.Internal` の `ChunkTable` が要求する `readWord32Array#`、`writeWord32Array#`、`copyMutableByteArray#`、`setByteArray#`、および `copyMutableArray#` を、既存の `PrimOp::BytesGet` / `BytesSet` / `ArrayGet` / `ArraySet` のループとして `languages/haskell/lib/GHC/Exts.hs` に実装し、単一 `PrimOp` 化を後続課題とした。

プロファイル調査の結果、現状のボトルネックの 70.2% はサンク化、`UnboxedTuples` のヒープ確保、`INLINE` 無視、および RC 更新であり、`readWord32Array_`（0.3%）と `writeWord32Array_`（0.2%）自体のリーフ CPU 時間は 1% 未満である。しかし、[ADR 0124](0124-haskell-inline-pragma-and-strict-let.md) から [ADR 0127](0127-perceus-rc-borrowing-and-freelist-optimization.md) によってサンク・タプル・RC 負荷が解消された後には、4 バイト分解・ビット演算ループと 1 要素ずつの再帰コピーがメモ表（`ChunkTable`）の新たなボトルネックとして顕在化する。

本 ADR は、[ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)〜[ADR 0127](0127-perceus-rc-borrowing-and-freelist-optimization.md) を前提としつつ、`readWord32Array#`、`writeWord32Array#`、および `copyMutableByteArray#`（あわせて `setByteArray#`・`copyMutableArray#`）をネイティブ `PrimOp` として IR と各バックエンドへ導入する設計を定める。

## 調査した事項

`languages/haskell/lib/GHC/Exts.hs:182-208` では、`readWord32Array#` が `i *# 4#` の位置から `prim'bytesGet` を 4 回呼び出し、`uncheckedShiftL#` と `or#` で 32 ビットワードを組み立てている。同様に `writeWord32Array#` は `prim'shiftRInt` と `and#` で 4 バイトに分解し、`prim'bytesSet` を 4 回連続で呼び出す。

また、`GHC/Exts.hs:139-147` の `copyMutableArray#`、`163-170` の `setByteArray#`、および `172-180` の `copyMutableByteArray#` は、いずれも末尾再帰関数 `go` で 1 要素または 1 バイトずつ読み書きを行っている。

`PrimOp` の定義と処理は、`crates/mimoid-ir/src/mcore.rs:79-93`（`PrimOp` 列挙型）と `791`、`crates/mimoid-ir/src/frontend_ir.rs:2882, 2953`（シリアライズ／デシリアライズ）、`crates/mimoid-ir/src/mssa.rs:2179, 3316, 6993, 9278, 9733, 9851`、`crates/mimoid-native/src/aarch64.rs:4794`、`crates/mimoid-native/src/x86_64.rs:4897`、および `crates/mimoid-wasm/src/wasm.rs:5923, 5933` に分散している。

## 実装すること

1. **前提条件の位置づけ**:
   - 本 ADR の実装は、[ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)（`INLINE`・正格 `let`）、[ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md)（`State#` と `UnboxedTuples` の非ボックス化）、[ADR 0126](0126-haskell-text-literal-utf8-and-builder-bulk-copy.md)（`copyBytes` 最適化）、および [ADR 0127](0127-perceus-rc-borrowing-and-freelist-optimization.md)（RC 借用最適化）を先行または並行前提とする。
2. **`PrimOp` への 32 ビットワード配列演算および一括バイトコピーの追加**:
   - `PrimOp` に `BytesGetU32`（`ba`, `word32_idx` -> `u32`/`Int`）、`BytesSetU32`（`ba`, `word32_idx`, `val` -> `()`）、`BytesCopy`（`dst`, `doff`, `src`, `soff`, `len` -> `()`）、および `BytesFill`（`ba`, `off`, `len`, `byte_val` -> `()`）を追加する。
   - `frontend_ir.rs` のバイナリコード、`mcore.rs` の純度判定（`BytesGetU32` は読み取り、`BytesSetU32` / `BytesCopy` / `BytesFill` は `MutOrHostEffect`）、および `mssa.rs` の最適化・エスケープ解析を対応させる。
3. **バックエンド実装と `GHC.Exts` からの接続**:
   - `aarch64.rs`（`ldr w` / `str w`、一括コピー／埋め込みループまたは `memcpy`/`memset`）、`x86_64.rs`（`mov` 32 ビット、一括コピー／埋め込み）、および `wasm.rs`（`i32.load` / `i32.store`、`memory.copy` / `memory.fill` 相当）で各 `PrimOp` を実装する。
   - `languages/haskell/lib/GHC/Exts.hs` の `readWord32Array#`、`writeWord32Array#`、`copyMutableByteArray#`、`setByteArray#` を新設した `prim'` 経由で単一 `PrimOp` 呼び出しに置き換える。なお、範囲チェック（境界外アクセス時の既存のトラップ／エラー契約）は既存の `BytesGet` / `BytesSet` と同等に維持する。

## 実装しないこと

- 64 ビットワードや SIMD ベクトル単位の `MutableByteArray#` 演算の同時導入。
- ビッグエンディアン環境向けのバイトスワップ分岐（現在のターゲットである arm64、x86_64、WASM はすべてリトルエンディアンであり、従来の 4 バイト組み立てと一致する）。

## 型とデータ構造

`crates/mimoid-ir/src/mcore.rs` の `PrimOp` に以下のバリアントを追加する。

```rust
pub enum PrimOp {
    // ... existing variants ...
    BytesGetU32,
    BytesSetU32,
    BytesCopy,
    BytesFill,
}
```

- `BytesGetU32(bytes, word_idx)`: バイトオフセット `word_idx * 4` からリトルエンディアン 32 ビット符号なし整数を読み取り、`0..0xFFFF_FFFF` の整数値として返す。
- `BytesSetU32(bytes, word_idx, val)`: `val` の下位 32 ビットをバイトオフセット `word_idx * 4` へリトルエンディアンで書き込む。
- `BytesCopy(dst, doff, src, soff, len)`: `src[soff .. soff+len]` を `dst[doff .. doff+len]` へコピーする（`src == dst` の重複範囲を許容し、`memmove` 意味論とする）。
- `BytesFill(dst, off, len, byte_val)`: `dst[off .. off+len]` を `byte_val & 0xff` で埋める。

## 不変条件

- I1: `writeWord32Array# ba i w32 s` で書き込んだ任意の 32 ビット値（`0x00000000`、`0x12345678`、`0xFFFFFFFF`）を `readWord32Array# ba i s'` で読み戻すと、元の `w32` と一致し、隣接ワードを変更しない。
- I2: `readWord32Array#` と `writeWord32Array#` のメモリレイアウトはリトルエンディアンであり、`prim'bytesGet` 4 回分の結果（`b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)`）と一致する。
- I3: `copyMutableByteArray# src soff dst doff len s` は、`len == 0` で何もせず、`src` と `dst` が同一配列で領域が重なる場合でも上書き破損せずに正しいバイト列をコピーする。
- I4: `BytesGetU32`、`BytesSetU32`、`BytesCopy`、`BytesFill` は、`aarch64`、`x86_64`、`wasm` の全バックエンドおよびインタプリタで同一の結果と境界チェック動作を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `writeWord32Array# ba 0# 0xDEADBEEF##` 後のバイト列確認 | バイト `[0xEF, 0xBE, 0xAD, 0xDE]` が格納され、`readWord32Array#` が `0xDEADBEEF##` を返す | I1, I2 |
| `copyMutableByteArray# ba 0# ba 2# 4#`（同一配列重複） | `ba[2..6]` がコピー前の `ba[0..4]` と一致する | I3 |
| `copyMutableByteArray# src 0# dst 0# 0#` | コピー長 0 で `dst` が変化しない | I3 |
| `setByteArray# ba 1# 3# 0x1FF#` | `ba[1..4]` が `0xFF` で埋められ、`ba[0]` と `ba[4]` は不変 | I4 |

## 受けいれ条件

- A1: `mimoid` の全バックエンド（`aarch64`、`x86_64`、`wasm`）および `frontend_ir` ラウンドトリップテストがパスする。
- A2: `GHC.Exts.readWord32Array#`、`writeWord32Array#`、`copyMutableByteArray#`、`setByteArray#` の呼び出しが 1 バイト／1 ワードのループを展開せず、単一 `PrimOp` として MCOR へコンパイルされる。
- A3: `I1` から `I4` を検証する単体テストおよびバックエンド横断テストが追加され、すべてパスする。

## テスト設計

`crates/mimoid-ir/tests/`、`crates/mimoid-native/tests/`、`crates/mimoid-wasm/tests/`、および `languages/haskell/tests/` に以下のテストを追加する。

- `adr0128_i1_i2_word32_array_roundtrip_little_endian`: `writeWord32Array#` と `readWord32Array#` で境界値（`0`、`0x12345678`、`0xFFFFFFFF`）を読み書きし、隣接ワード非破壊とリトルエンディアン表現を検証する。
- `adr0128_i3_copy_mutable_byte_array_overlap_and_zero`: 同一配列上の前方・後方重複コピーおよび長さ 0 コピーを検証する。
- `adr0128_i4_cross_backend_bytes_primops`: `BytesGetU32`、`BytesSetU32`、`BytesCopy`、`BytesFill` を `aarch64`、`x86_64`（ビルド対象環境）、`wasm` で実行し結果一致を検証する。
- `adr0128_a2_ghc_exts_single_primop_lowering`: `GHC.Exts` の対象関数がループではなく単一 `PrimOp` へローワリングされることを IR 検査で確認する。

## トレードオフ

`PrimOp` の追加は、`frontend_ir.rs`、`mcore.rs`、`mssa.rs`、および各バックエンド（`aarch64.rs`、`x86_64.rs`、`wasm.rs`）のすべてに実装とテストを求めるため変更範囲が広い。そのため、独立した最適化として先行させるとサンクや RC のオーバーヘッドに埋もれて効果が薄い。

本 ADR は [ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)〜[ADR 0127](0127-perceus-rc-borrowing-and-freelist-optimization.md) の後に適用することで、`ChunkTable` の 32 ビット配列アクセスとバイトコピーを本来の単一命令コストまで引き下げる。また、`BytesCopy` は [ADR 0126](0126-haskell-text-literal-utf8-and-builder-bulk-copy.md) の `Data.ByteString.Internal.copyBytes` からも共通利用できるため、重複実装を避けられる。

## 参考文献

- `languages/haskell/lib/GHC/Exts.hs`（139-208 行）
- `crates/mimoid-ir/src/mcore.rs`（79-93, 791 行）
- `crates/mimoid-ir/src/frontend_ir.rs`（2882, 2953 行）
- `crates/mimoid-ir/src/mssa.rs`（2179, 3316, 6993, 9278, 9733, 9851 行）
- `crates/mimoid-native/src/aarch64.rs`（4794 行）
- `crates/mimoid-native/src/x86_64.rs`（4897 行）
- `crates/mimoid-wasm/src/wasm.rs`（5923-5933 行）
- [ADR 0120](0120-peghs-0136-parser-compilation.md)
- [ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)
- [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md)
- [ADR 0126](0126-haskell-text-literal-utf8-and-builder-bulk-copy.md)
- [ADR 0127](0127-perceus-rc-borrowing-and-freelist-optimization.md)
- `peg-hs` `docs/research/2026-12-18-mimoid-parser-bottleneck.md`（優先度 6）
