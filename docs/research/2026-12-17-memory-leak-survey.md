# mimoid 生成コードにおけるメモリリークの調査（Emet 報告の原因特定と実測）

## 概要

本調査は、Emet 側から報告された「`mimoid` コンパイル成果物でのメモリリーク」の原因を、`emet` リポジトリ（`.worktrees/impl-adr-0071`）と `mimoid` 本体（`main` `b7bca979`）のコード調査、IR 確認、および `StaticLib`（AArch64）と `Wasm` の `__mimoid_heap_in_use()` 実測により特定した記録である。

調査の結果、メモリリークの主因は次の 2 点であることが判明した。
1. **汎用 Perceus `Drop` 挿入パスの欠如**：`src/mssa.rs` で `SsaInst::Drop` を発行しているのは `lower_trampolines` のバウンスセルと `insert_pub_bytes_param_rc` の公開関数 `ValType::Bytes` 引数のみであり、再利用先のない `Case` で破棄されるコンストラクタ（中間リスト、CST、ペア等）、ローカル `BytesNew` / `StrLit`、`MakeClosure`、`AllocThunk`、および `BoxInt` / `BoxF64` の最終使用後に `Drop` が生成されない。
2. **`__mimoid_drop` における `TAG_CLOSURE` と `TAG_TRAMP_MORE` のキャプチャ未解放**：`src/native/aarch64.rs`、`src/native/x86_64.rs`、および `src/wasm.rs` の `__mimoid_drop` は、`[ptr + 12]` が `ptr_mask` ではなく `total_arity` であるため子要素走査を省略して本体のみを解放し、クロージャおよびトランポリンが捕捉した環境（`[ptr + 24 + ...]`）をすべてリークさせている。

`StaticLib`（AArch64）および `Wasm` での再現実測では、100 要素リストの構築・消費で `3,216` B（全量）、クロージャの捕捉解放で `64` B 中 `32` B、非インライン高階呼び出しで `64` B、ローカル `BytesNew(10)` 破棄で `32` B のリークを観測した。

## 範囲と方法

- **対象**：`tett23/mimoid`（`main` `b7bca979`、`src/mssa.rs`、`src/native/aarch64.rs`、`src/native/x86_64.rs`、`src/wasm.rs`）および `tett23/emet`（`.worktrees/impl-adr-0071` の `src/parser_backend.rs`）
- **実測方法**：`target/release/libmimoid.rlib` を用いて最小再現モジュールを `StaticLib`（`aarch64-apple-darwin`）および `wasm32-unknown-unknown` へコンパイルし、実行前後で `__mimoid_heap_in_use()` を計測した。

## 詳細

### 1. Emet 側の境界確認

| 項目 | 確認した事実 | 根拠 | 限界 |
| --- | --- | --- | --- |
| Emet パーサ呼び出し経路 | `alloc_bytearray` で `rc = 1` の `TAG_BYTEARRAY` を確保して `peghs_parse_cbor_cst(bytes)` に渡し、戻り値タプルを `DropGuard` で `__mimoid_drop` している | `emet/.worktrees/impl-adr-0071/src/parser_backend.rs:129-133, 162-198, 205-218` | Emet 側の自動 `heap_in_use` リークテストは未実装 |

### 2. mimoid 側で特定したリーク原因

| ID | 原因 | 該当箇所 | メカニズム |
| --- | --- | --- | --- |
| L1 | 汎用 Perceus `Drop` 挿入の欠如 | `src/mssa.rs:587-596, 1751-1798, 4854, 4867, 6984-7124` | `SsaInst::Drop` がバウンスセルと公開 `ValType::Bytes` 引数にしか生成されない。`DropReuse` も `Case` 内の同アリティ `AllocCon` がある場合のみ発行され、`analyze_local_allocs` で `is_local = true` 化できないヒープ値はすべて未解放となる |
| L2 | `__mimoid_drop` でのクロージャ捕捉解放漏れ | `src/native/aarch64.rs:1443-1451`、`src/native/x86_64.rs:1417-1425`、`src/wasm.rs:1793-1809` | `TAG_CLOSURE` と `TAG_TRAMP_MORE` のヘッダ `[ptr + 12]` が `total_arity` であるため子要素走査をスキップして本体だけ `do_free` へ分岐し、`[ptr + 24 + i * 8]` のキャプチャ要素が全量リークする |
| L3 | `MakeImmortal` と `Exe` の境界仕様 | `src/mssa.rs:1473, 1504, 1677-1707`、`src/native/aarch64.rs:1440` | 自己参照サイクル用の `MakeImmortal`（`rc = i32::MAX`）は永続不死化される。また `EmitKind::Exe`（`as_exe == true`）はバンプアロケータであり解放を行わない |

### 3. 実測結果（`StaticLib` AArch64 および `Wasm`）

| 再現ケース | IR 上の観察 | StaticLib リーク量 | Wasm リーク量 |
| --- | --- | ---: | ---: |
| `leak_list(100)`（100 要素 `Cons` リスト構築後に `sum_list` で消費） | `rc_drops_emitted = 0` | `3,216` B（`100 * 32B + 16B` 全量） | `3,216` B |
| `make_clo(10)` 呼び出し後にホストから `__mimoid_drop(clo)` | `SPair`（32 B）を捕捉したクロージャ（32 B）の本体のみ解放 | `32` B（確保 `64` B 中） | `32` B |
| `test_closure_call(10)`（非インライン高階呼び出し） | クロージャと捕捉値が解放されない | `64` B | `64` B |
| `test_bytes_concat(10)`（ローカル `BytesNew(10)` 確保後に `BytesLen` で破棄） | ローカル `BytesNew` に `Drop` 未発行 | `32` B | `32` B |

## 修正方針の提案（優先度順）

1. **優先度 P0（汎用 Perceus RC 挿入パスの実装）**：`src/mssa.rs` に、全 `HeapPtr`、`Bytes`、および `Unknown` 仮想レジスタに対する生存区間解析と、最終使用後・非到達分岐・非借用引数の `Drop` 挿入および複数回使用前の `Dup` 挿入パスを実装する（既存の `is_local` 最適化と統合し、スタック確保対象は除外する）。
2. **優先度 P0（`__mimoid_drop` でのクロージャ捕捉解放）**：`aarch64.rs`、`x86_64.rs`、および `wasm.rs` の `__mimoid_drop` で `TAG_CLOSURE` と `TAG_TRAMP_MORE` の `[ptr + 8]`（`cap_count`）分のフィールド `[ptr + 24 + i * 8]` を再帰 `__mimoid_drop` する（またはキャプチャ型マスクを保持しスカラーを除外して解放する）。
3. **優先度 P1（回帰テストの追加）**：Emet パーサ相当のリスト、CST、クロージャ、および `Bytes` の複合ワークロードを `StaticLib` と `Wasm` で実行し、実行後の `__mimoid_heap_in_use() == 0` を検証するテストを追加する。

## 参考文献

- [P1] `tett23/mimoid`（`b7bca979`）、[src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L587-L596)、[src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L1751-L1798)、[src/mssa.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/mssa.rs#L6984-L7124)、[src/native/aarch64.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/native/aarch64.rs#L1443-L1451)、[src/native/x86_64.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/native/x86_64.rs#L1417-L1425)、[src/wasm.rs](file:///Users/tett23/repositories/src/github.com/tett23/mimoid/src/wasm.rs#L1793-L1809)、参照日: 2026-12-17。
- [P2] `tett23/emet` `.worktrees/impl-adr-0071`（`09d804ec` 上の未コミット試作）、`src/parser_backend.rs:129-133, 162-198, 205-218`、参照日: 2026-12-17。
