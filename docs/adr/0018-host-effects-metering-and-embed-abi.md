# ADR 0018: 外部ホストエフェクト境界、決定論的燃料計量、ライブラリ組み込み ABI、および多倍長整数と有理数の接続方針

Status: superseded [{"part":"`ExactInt` の表現のうち「最大 64 ワード」と、`2^4096` を超えたら `NumericOverflow` で止める決定、および不変条件 I7 の範囲","by":["docs/adr/0185-remove-the-4096-bit-limit-of-exact-integers.md"],"kind":"replace"}]

## 文脈

`tett23/emet` を `tett23/golem`（Haskell と `wasmtime` 等を統合するホスト）へ組み込み、組版拡張や評価器から呼び出される Emet 関数を `mimoid` 経由でコンパイル実行する構成が求められている。さらに、`mimoid` 自身もコマンドライン実行ファイルとしてだけでなく、Rust クレートおよび C ABI ライブラリとして外部ホストから直接呼び出せる形態を整える必要がある。

現行の `mimoid` は [ADR 0011](0011-frontend-core-ir-boundary.md) と [ADR 0016](0016-binary-mcore-ir-and-crate-api.md) によって外部クレート依存ゼロかつ `--no-default-features` でビルド可能な `mcore-ir v1` バイナリ（`MCOR`）コンパイル基盤を確立している。しかし、組み込み実行に向けては、未処理の外部ホストエフェクト呼び出し、不透明ハンドル値、実行時燃料計量および再帰深さガード、Wasm およびネイティブのライブラリ出力形式と値往復 ABI、そして任意精度整数および有理数に関する境界定義の 4 領域に未定義の部分が残っている。

本 ADR は、`Cargo.toml` の `[dependencies]` を空のまま維持し `--no-default-features` 互換と `mcore-ir v1` 後方互換を壊さない制約の下で、ホスト組み込みに必要な IR 拡張、コンパイルオプション、ABI 規約、ライブラリ公開面、および [ロードマップ](../roadmap.md) との接続方針を定める。

## 調査した事項

現行 `main`（`0e6ad33`）の `mimoid` ソースコード、`tett23/emet`、および `tett23/golem` を調査し、次の一次事実を確かめた。

### `mimoid` 現行実装の境界

- **依存関係とクレート構成（[Cargo.toml](../../Cargo.toml)、[src/lib.rs](../../src/lib.rs)、[src/main.rs](../../src/main.rs)）**：[Cargo.toml](../../Cargo.toml)（1–13 行）は `[dependencies]` が空であり、`default = ["emet-frontend"]` と `emet-frontend = []` のみを定義する。[src/lib.rs](../../src/lib.rs)（96–253 行）は `compile_mcore_binary`、`compile_frontend_core`、`compile_frontend_cores` を公開するが、`EmitKind` は `Auto`、`Exe`、`Obj` のみでライブラリ出力種別を持たず、`compile_core_program`（220、226 行）は常に `mcore_ir` と `mssa_ir` のデバッグ文字列を生成する。すべての `process::exit` と標準出力操作は [src/main.rs](../../src/main.rs) に閉じており、バックエンド各モジュールにはプロセス終了副作用が存在しない。また、`c-abi` 相当の `extern "C"` エクスポートや C ヘッダは未定義である。
- **Algebraic Effect と Wasm インポート（[src/mcore.rs](../../src/mcore.rs)、[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)）**：[src/mcore.rs](../../src/mcore.rs)（9–14、731–785 行）は `Purity::{TotalPure, PartialPure, ReadOnlyEffect, MutOrHostEffect}` を持ち、関数やモジュール内で捕捉された `Handle` を静的展開する一方、捕捉されない `CoreExpr::Perform` は [src/mssa.rs](../../src/mssa.rs)（1173–1178 行）で `"unhandled algebraic effect operation '{op}'"` エラーとして拒否される。[src/wasm.rs](../../src/wasm.rs)（219–251 行）が生成する Section 2 インポートは `WasiP1` の `fd_write` および `proc_exit` と `ComponentCore` の `wasi_p2` および `env::memory` のみであり、`WasmFlavor::UnknownUnknown` ではホスト関数インポートを一切持たない。
- **ヒープオブジェクト配置、Wasm エクスポート、およびネイティブ出力（[src/wasm.rs](../../src/wasm.rs)、[src/native/mod.rs](../../src/native/mod.rs)、[src/native/macho.rs](../../crates/mimoid-native/src/macho.rs)、[src/native/elf.rs](../../crates/mimoid-native/src/elf.rs)）**：[src/wasm.rs](../../src/wasm.rs)（19–22、272–306、556–655、1993–2007、2294–2327 行）は `DATA_BASE = 1024` と 16 バイト先頭ヘッダ `[rc: i32, tag: u32, arity_or_len: u32, ptr_mask: u32]` を用い、`TAG_STRING = 0x5354_5200`（オフセット 8 にバイト長、オフセット 16 以降に 8 バイト境界パディング付き UTF-8 バイト列）および `TAG_CLOSURE = 0x434C_4F53` を定義する。`WasmFlavor::UnknownUnknown` は `_start` を省き `"memory"` と `func.is_pub || func.name == "main"` をエクスポートするが、線形メモリ確保関数（`rt_alloc`）、解放関数（`rt_rc_adjust`）、および型メタデータは外部公開されない。また `build_rt_rc_adjust`（628–649 行）は値が `DATA_BASE` 以上かつ 8 バイト境界整合（`(ptr & 7) == 0`）であればヒープポインタとみなして参照カウントを更新する。[src/native/mod.rs](../../src/native/mod.rs)（575–645 行）、[src/native/macho.rs](../../crates/mimoid-native/src/macho.rs)（24–58、314–354 行）、[src/native/elf.rs](../../crates/mimoid-native/src/elf.rs)（218–275 行）、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（431、454 行）は `MH_OBJECT`、`MH_EXECUTE`、`ET_REL`、`ET_EXEC` のみを出力でき、`.a` アーカイブ、共有ライブラリ（`MH_DYLIB`、`ET_DYN`）、およびホストコールバック呼び出し機構を持たない。
- **`mcore-ir v1` エンコーディングと数値表現（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)、[src/builtins.rs](../../src/builtins.rs)、[docs/roadmap.md](../roadmap.md)）**：[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)（10–14、1104–1125、1520–1560、1702–1914 行）は先頭 8 バイト `b"MCOR"`、`schema_version = 1`、`flags = 0` を必須とし、不一致時はエラーを返す。`ValType` タグは `0..=3`（`Scalar`、`HeapPtr`、`SmallInt`、`Unknown`）、`FrontendExpr` タグは `0..=22`、整数リテラルは `IntLit(i64)` のみである。[src/builtins.rs](../../src/builtins.rs)（4–9 行）には `ValType::SmallInt` が定義済みであるものの、コード生成は未接続である。[docs/roadmap.md](../roadmap.md)（32 行）は「多倍長有理数と一般ループの自動 SIMD ベクトル化」を単一項目として記載している。

### `tett23/emet` と `tett23/golem` のホスト要求仕様

- **`tett23/emet` との整合**：`tett23/emet` の組み込み設計（`docs/adr/0024-embeddable-library-api-vfs-and-golem-c-abi.md`）および `MCOR` 生成器（`src/compiler/mcore_ir.rs`、`src/numeric.rs`）は、現在 `schema_version = 1`、`flags = 0` を出力して `i64` 超過を `E09001`、有理数を `E09002` で拒否し、最大ビット幅定数 `MAX_NUMERIC_BITS = 4096`、`Value::HostOpaque { type_tag: String, handle: u64 }`、保護対象ホスト効果一覧、および `allowed_effects` 検査を導入している。
- **`tett23/golem` の実行モデルと制限契約**：`tett23/golem`（`modules/golem-emet/src/Golem/Emet.hs`、`Eval.hs`、`Host.hs`、`Builtins.hs`、`Gm.hs`）は、`Host.*`（`declareImport`、`lookupImportExports`、`bindImport`、`readTable`、`tableBlock`、`reportDiagnostic`、`bindVariable`、`lookupFrameValue`、`evaluateBody`、`readPrintingContext`、`lookupPrintingStyle`、`registerNamedNote`、`referenceNamedNote`）、`File.read`、`Setting.*`、`Inline.call`、および非停止診断収集を組み込みとして持つ。このうち `Inline.call` や計数型 `Host.*` は子評価の消費手数 `cost` を返して親の上限へ加算し（負コスト時は `E06133`）、`HostReference` は別文脈へ持ち出せない不透明値として扱う。資源上限の既定値は `stepLimit = 100000000`（`Int64`）、フィルタ時は `min (maxBound :: Int64) (stepLimit + 10000 * bytes)`、非末尾呼び出し深さ上限は `depthLimit = 10000`（超過 `E04101`、末尾呼び出しは加算なし）である。数値は `Nat < Int < Rat`（絶対値・分子・分母とも `2^4096` 未満）を前提とし、最小組み込み演算として四則、剰余、床除算 `div`、冪乗 `**`、比較、および `String.fromNat`、`String.fromInt`、`String.fromRat` 等を持つ。また `golem-plugin`（`docs/golem-plugin/adr/0001-wasm-host-and-abi.md`）はサードパーティプラグインで任意 WASI を禁止し、ホスト管理の限定的な import/export と `wasmtime` 燃料およびメモリ上限（`256 MiB`）で隔離する方針を採る。

## 実装すること

### 1. `MCOR` v2 版管理と `mcore-ir v1` 後方互換（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)、[src/builtins.rs](../../src/builtins.rs)）

既存の `MCOR` v1（`schema_version = 1`、`flags = 0`）をそのまま受理する後方互換を維持しつつ、ホストエフェクトと拡張定数のための `schema_version = 2` を導入する。

- **ヘッダとフラグ規則**：`parse_frontend_core_binary` は `(version == 1, flags == 0)` と `(version == 2, flags & !0b11 == 0)` を受理する。`v2` の `flags` ビット 0 は `HAS_HOST_EFFECTS`、ビット 1 は `HAS_BIGINT_LITS` とし、ビット 2 から 15 の未定義ビットが非ゼロのときはエラーで拒否する。`FrontendCoreModule::to_binary_bytes` は、`host_effects` が空であり、`HostOpaque`、`HostOpaqueLit`、および `BigIntLit` を含まない場合に自動で `schema_version = 1` および `flags = 0` を書き出し、いずれかを含む場合に `schema_version = 2` と対応する `flags` を書き出す。
- **ホストエフェクト宣言表 `FrontendHostEffect`**：`v2` で `HAS_HOST_EFFECTS` が立っている場合、`builtins` 表の直後に `host_effects` 表をエンコードする。各要素は `eff: Option<String>`、`op: String`、`params: Vec<FrontendValType>`、`ret: FrontendValType`、`purity: Purity`（`ReadOnlyEffect` または `MutOrHostEffect` のみに限定し、`TotalPure` と `PartialPure` はデコード検証で拒否する）、`import_module: Option<String>`、`import_name: Option<String>`、および `metered: bool` を持つ。`v1` 入力またはビット 0 が `0` の入力では `host_effects` は空ベクタとして復元する。
- **`ValType` と `FrontendExpr` の追加タグ**：`ValType`（`FrontendValType`）へワイヤタグ `4` として `HostOpaque` を追加し、`FrontendExpr` へタグ `23` `HostOpaqueLit { type_tag: String, handle: u64 }` とタグ `24` `BigIntLit { neg: bool, words: Vec<u64> }`（リトルエンディアン 64 ビットワード列、要素数上限 `64` で `2^4096` 未満制約をデコード時に検証）を追加する。これら新タグは `schema_version = 2` でのみ許可し、`v1` ストリームに現れた場合はデコードエラーとする。既存の `FrontendExpr::Perform`（タグ `19`）は関数内効果とホスト効果の双方で共通利用する。

### 2. 外部ホストエフェクト・コールバック境界と `HostOpaque`（[src/mcore.rs](../../src/mcore.rs)、[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/mod.rs](../../src/native/mod.rs)）

プログラム内部で捕捉されない `CoreExpr::Perform` だけを `host_effects` 宣言表へ安全に結合し、純粋関数および閉じられた `Handle` に対する既存のゼロコスト最適化を劣化させずにホスト呼び出しへ降下させる。

```mermaid
flowchart TD
    P["CoreExpr::Perform { eff, op, args }"] --> H{"囲む Handle で捕捉されるか"}
    H -- "Yes" --> L["既存の静的 Handle 降下（TailResumptive / Abortive / GeneralCont）"]
    H -- "No" --> D{"host_effects 宣言に一致するか"}
    D -- "No" --> E["コンパイルエラー（unhandled algebraic effect operation）"]
    D -- "Yes" --> M["Purity 維持（ReadOnlyEffect / MutOrHostEffect）→ SsaInst::HostCall"]
    M -- "wasm32" --> W["Section 2 Func Import（WASI 不要の任意モジュール名）"]
    M -- "native" --> N["HostDispatchMode（DirectExtern または ContextTable）"]
```

- **解決優先順位と最適化保持**：[src/mcore.rs](../../src/mcore.rs) の `lower_algebraic_effects` までは既存と同一手順で処理し、プログラム内の静的 `Handle` が一致する場合は従来どおり `TailResumptive` 直接化、早期脱出、または単一ショット継続へ変換する。降下後に残存した `CoreExpr::Perform` のうち、`host_effects` 表に一致するもの（`eff` が `Some` なら `(eff, op)` 完全一致、なければ `op` 一致）だけを [src/mssa.rs](../../src/mssa.rs) の `SsaInst::HostCall` へ変換し、未宣言の `Perform` は従来どおり `"unhandled algebraic effect operation '{op}'"` として拒否する。
- **純度制約と最適化バリア**：`infer_expr_purity` および `SsaInst::is_pure` は、`HostCall` に対して宣言された `Purity`（`ReadOnlyEffect` または `MutOrHostEffect`）を返し、死滅コード除去、定数畳み込み、投機的 `LICM`、および `CSE` による並び替え・除去を禁止する。とくに `MutOrHostEffect` を境界として前後の `HostCall` の評価順を CFG 上で厳密に保存する。純粋関数および未捕捉効果を含まないブロックに対する既存最適化は一切抑制しない。
- **`HostOpaque` のメモリ表現と型安全性**：`mSSA` 以降で `ValType::HostOpaque` が `List HostOpaque` や `Maybe HostOpaque` 等の `ValType::Unknown` 多相コンテナへ格納された場合でも [src/wasm.rs](../../src/wasm.rs) の `build_rt_rc_adjust` 等が任意の `u64` ハンドルをヒープポインタと誤認しないよう、ランタイム上の `HostOpaque` 値は 24 バイトの不変ヒープオブジェクト `TAG_HOST_OPAQUE = 0x484F_5051`（先頭より `[0: rc (i32), 4: TAG_HOST_OPAQUE (u32), 8: type_tag_id (u32), 12: ptr_mask = 0 (u32), 16: handle (u64)]`）として管理する。`ptr_mask = 0` により Perceus 解放時に `handle` を再帰走査せず、同時に整数即値から `TAG_HOST_OPAQUE` への偽造を防ぐ。一方、外部ホストとの import またはコールバック関数の引数・戻り値境界では、宣言シグネチャに従って `[ptr + 16]` の生 `i64` ハンドルを取り出して渡し、戻り値の `i64` ハンドルを `TAG_HOST_OPAQUE` へ自動ボックス化する。これによりホスト側が線形メモリ確保を行わずに不透明ハンドルを返せるようにする。
- **ターゲット別の呼び出し規約と計数連携**：
  - `wasm32-*`：Section 2 に `import_module`（未指定時は `CompileOptions::host_import_module`、既定 `"golem_host"`）と `import_name`（未指定時は `op` の正規化名）を出力し、ホストからの明示的な宣言がない限り `wasi_snapshot_preview1` への暗黙依存を追加しない。`metered == true` かつ実行時燃料計量が有効な場合、仮引数末尾に消費手数書き戻し用の `cost_out_ptr: i32` を付与し、ホストが書き込んだ `i64` コストが残余燃料から減算され、負値の場合は `HostEffectError` として即座に異常終了する。
  - ネイティブ（`Obj`、`StaticLib`、`SharedLib`）：`CompileOptions` に `HostDispatchMode::{ContextTable, DirectExtern}` を設ける。静的リンク（`Obj`、`StaticLib`）では未解決外部シンボル `__mimoid_host_<op>` を直接呼ぶ `DirectExtern` も選択可能とし、動的ロード（`SharedLib` や Haskell FFI の `FunPtr` 連携）の既定となる `ContextTable` では、実行コンテキスト `MimoidExecCtx` 内の単一関数ポインタ `dispatch_host_effect(user_data, op_id, argv, argc, out_cost, out_err)` へディスパッチする。

### 3. 決定論的燃料計量（`stepLimit`）、再帰深さガード、およびヒープ上限（[src/lib.rs](../../src/lib.rs)、[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/mod.rs](../../src/native/mod.rs)）

無限ループ、深い非末尾再帰、および過大メモリ確保を実行時に決定論的かつ低オーバーヘッドで遮断する機構を `CompileOptions` から選択可能にする。

- **コンパイルオプション拡張**：[src/lib.rs](../../src/lib.rs) の `CompileOptions` へ `limits: ResourceLimits` を追加し、`ResourceLimits` に `metering: MeteringMode`（`Disabled`、`Aggregated`、`Exact`）、`default_step_limit: i64`（既定 `100_000_000`）、`default_depth_limit: u32`（既定 `10_000`、`0` で無制限）、`heap_limit_bytes: Option<u64>`、および `trap_mode: TrapMode`（`WasmTrap`、`StructuredError`）を持たせる。`CompileOptions::default()` では `metering = MeteringMode::Disabled` とし、既存の純粋ベンチマークと CLI 出力への実行時オーバーヘッドをゼロに保つ。
- **計量と深さ検査の挿入位置**：変換フェーズは `mSSA` へのトランポリン降下および `TailToLoop` の後（`Phase 4` 入口）に配置する。`Aggregated` モードでは関数入口、`TailToLoop` および一般ループのバックエッジ、トランポリンの `step` 反復、ならびに `AllocCon`、文字列連結、および `List.range` の動的生成サイズ計算位置へ重み付き燃料減算を挿入する。`Exact` モードでは燃料消費位置をまたぐ関数インライン展開と純粋式融合を抑制し、抽象機械と対応する単位で減算する。非末尾呼び出し（`Call`、`ApplyClosure`、`HostCall`）のみ入口で深さカウンタを `+1` し戻り時に `-1` する一方、末尾呼び出し（`TailCall`、`TailApplyClosure`、`TailToLoop`）は `+0` とし、`depth > depth_limit` で超過終了する。さらに `rt_alloc`（およびネイティブ確保ヘルパ）は `memory.grow` や `mmap` 実行前に `fuel` と `heap_limit_bytes` を事前検証する。
- **エラーコードと安全な停止方式**：終了状態コードとして `0 = Ok`、`1 = StepLimitExceeded`（Emet `E04100` 相当）、`2 = DepthLimitExceeded`（`E04101` 相当）、`3 = CyclicThunk`（`E04102` 相当）、`4 = HeapLimitExceeded`、`5 = HostEffectError`、`6 = NumericOverflow`（`2^4096` 超過等）を定義する。`TrapMode::WasmTrap` では状態コードをグローバル `$__mimoid_error` へ記録した直後に Wasm `unreachable` 命令を実行し、`wasmtime` 側がトラップ捕捉後に `__mimoid_last_error()` と `__mimoid_remaining_fuel()` を読み出して構造化エラーへ変換できるようにする。ネイティブ組み込み（とくに GHC Haskell FFI 上での `StaticLib` と `SharedLib`）では `ud2` や `brk` のハードウェアトラップがホストプロセス全体を終了させるため、`TrapMode::StructuredError` を既定とし、`MimoidExecCtx` 内のエラーフラグ検査と早期巻き戻し（所有値の解放またはアリーナ破棄を含む）によって呼び出し元へ構造化ステータスを安全に返す。

### 4. ホスト組み込み用ライブラリ出力モード、構造化値往復 ABI、および `mimoid` 自体のライブラリ利用（[Cargo.toml](../../Cargo.toml)、[src/lib.rs](../../src/lib.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/mod.rs](../../src/native/mod.rs)）

#### A. `mimoid` 自身のライブラリ化

- **Rust クレート公開面の拡充**：[Cargo.toml](../../Cargo.toml) の `[dependencies]` を空のまま保ちつつ、[src/lib.rs](../../src/lib.rs) から `FrontendCoreModule`、`FrontendHostEffect`、`ResourceLimits`、`MeteringMode`、`TrapMode`、`HostDispatchMode`、`AbiManifest`、および機械可読な `CompileErrorKind` を公開・再エクスポートする。`CompileOptions` には `emit_ir_dumps: bool`（ライブラリ組み込み用の高速設定 `CompileOptions::for_embedding()` では `false`）を設け、`compile_core_program` が毎回無条件に行う `mcore_ir` および `mssa_ir` テキスト整形コストを省略できるようにする。
- **任意機能 `c-abi` と静的および共有ライブラリビルド**：[Cargo.toml](../../Cargo.toml) の `[features]` にデフォルト無効の `c-abi = []` を追加し、`--no-default-features` ビルドの軽量性とゼロ依存を維持したまま、`#[cfg(feature = "c-abi")]` 配下に `src/c_abi.rs` およびヘッダ契約 `include/mimoid.h` を定義する。公開 C API 関数は `mimoid_compile_mcore`、`mimoid_free_result`、および `mimoid_version` とし、`cargo rustc --lib --no-default-features --features c-abi --crate-type staticlib`（または `cdylib`）によって外部の C と Haskell ホストから直接リンク可能にする。

#### B. コンパイル成果物のライブラリ出力モード（`EmitKind` 拡張）

[src/lib.rs](../../src/lib.rs) の `EmitKind` を `{ Auto, Exe, Obj, StaticLib, SharedLib }` へ拡張する。

| ターゲット | `EmitKind` | 生成成果物 |
| --- | --- | --- |
| `Wasm32UnknownUnknown` | `Auto` / `StaticLib` / `SharedLib` / `Obj` | `_start` 無し・`"memory"` と公開関数・メモリ管理 ABI エクスポート付きライブラリ `.wasm` |
| `Wasm32Wasip1` | `StaticLib` / `SharedLib` | `_start` と WASI `proc_exit` 依存を省いたライブラリ `.wasm`（`Auto` / `Exe` は従来どおり実行可能 `.wasm`） |
| `Wasm32Wasip2` | `StaticLib` / `SharedLib` | 明確なエラーで拒否（WIT 複合 ABI は [ロードマップ](../roadmap.md) 33 行の範疇） |
| ネイティブ 4 種 | `StaticLib` | 純粋 Rust 生成の Unix `ar`（`!<arch>\n`）静的アーカイブ（`emit_*_obj` を内包、任意 `symbol_prefix` で衝突回避） |
| ネイティブ 4 種 | `SharedLib` | Darwin 向け `MH_DYLIB`、Linux 向け `ET_DYN` 共有ライブラリ（`pub` 関数、ABI ヘルパ、およびコンテキスト設定関数をエクスポート） |

すべてのターゲットにおいて `CompileOutput` は構造化された `AbiManifest`（公開関数名、引数と戻り値の `ValType` シグネチャ、コンストラクタ名とタグ表、ホストエフェクト定義一覧、`HostOpaque` 型タグ表）を返し、さらに Wasm ライブラリ出力では同一内容を ULEB128 バイナリエンコードした読み取り専用カスタムセクション `"mimoid.abi.v1"` を埋め込む。

#### C. 構造化値往復 ABI と所有権契約

ホストとコンパイル済みコード間での `ADT`、`List`、`String`、`HostOpaque` の受け渡しは、既存の [src/wasm.rs](../../src/wasm.rs) と [src/native/mod.rs](../../src/native/mod.rs) が採用する 8 バイト境界整合・16 バイト共通ヘッダ `[rc: i32, tag: u32, aux: u32, ptr_mask: u32]` をそのまま正準表現とする。

- **スカラ、文字列、コンストラクタ、および不透明値**：スカラ（`Int`、`Bool`、`Unit`）は 64 ビット符号付き値（`Bool` は `0` または `1`、`Unit` は `0`）で渡し、`String` は `TAG_STRING`（`aux = byte_len`、16 バイト目以降に UTF-8 バイト列）を用いる。`ADT`、`List`（[src/builtins.rs](../../src/builtins.rs) の `Nil` タグ `0`、`Cons` タグ `1`）、`Maybe`、`Either`、およびタプルは `MakeCon` 配置（`tag = ctor.tag`、`aux = arity`、16 バイト目以降に 8 バイト単位で各フィールド）に従い、`HostOpaque` は上述の `TAG_HOST_OPAQUE` 配置に従う。`TAG_CLOSURE`（クロージャオブジェクト）をホストへ直接返す、またはホストから注入する試みは ABI 境界で非対応エラーとして拒否する。
- **ホスト向けメモリ管理エクスポートと所有権規則**：ライブラリモードでは `__mimoid_alloc(i32) -> i32`、`__mimoid_dup(i64)`、`__mimoid_drop(i64)`、`__mimoid_set_limits`、`__mimoid_remaining_fuel`、`__mimoid_last_error`、および連続バッチ評価向けに初期ヒープ位置へ巻き戻す `__mimoid_reset_heap()`（ネイティブの静的および共有ライブラリでは `symbol_prefix` 付きの同等関数群）をエクスポートする。外部公開される関数入口の Perceus 所有権規約は「呼び出し元（ホスト）が入力ヒープ値を `rc = 1` で確保して所有権を関数へ譲渡し、戻り値として受け取った `HeapPtr` と `HostOpaque` の所有権（`rc >= 1`）をホスト側でデコード後に `__mimoid_drop` で解放する」単一規則に統一し、ライブラリモード時の `pub` エクスポート関数では外部境界に対する借用最適化を無効化または薄い所有権ラッパを生成して、ホスト側が引数別の `borrowed_params` ビットマスクを意識せずにリークと二重解放を防げるようにする。

### 5. 多倍長整数・有理数（`ExactInt` / `Rat`）の接続整理とフォールバック境界（[docs/roadmap.md](../roadmap.md) 連携）

組み込み用 Emet コンパイルで必須となる数値正しさの保証と、実装コストの分離を行うため、[ロードマップ](../roadmap.md)（32 行）との接続境界を次の 2 段階で整理する。

- **最小必須拡張（`ExactInt` 4096 ビット未満境界とタグ配置）**：`ExactInt` は [src/builtins.rs](../../src/builtins.rs) の `ValType::SmallInt` を活用し、63 ビット符号付き整数即値 `(n << 1) | 1`（**最下位ビット `1`**）と 8 バイト境界整合されたヒープオブジェクト `TAG_BIGINT = 0x4249_4E54`（**最下位ビット `0`**、`[rc, TAG_BIGINT, word_len, sign_flag, limbs: u64...]`、最大 64 ワード）のハイブリッド表現を採用する。最下位ビットを即値側に割り当てることで、[backend-specification-draft.md](../research/backend-specification-draft.md)（116–117 行）のドラフト順とは異なり、既存の `build_rt_rc_adjust` 等が持つ `(ptr & 7) != 0` 判定が即値をヒープポインタと誤認せず安全に無視できる利点が生まれる。フロントエンドの範囲解析で 62 ビットまたは 64 ビットに収まることが確定した整数演算は従来どおり非ボックス化 `ValType::Scalar` へ低下させて劣化をゼロに抑え、それを超える範囲と `BigIntLit` のみ純粋 Rust 製 `u64` ワード配列ヘルパへ落とし、`2^4096` 超過時は `NumericOverflow` 状態コードで停止する。
- **`Rat`（`ExactRat`）および SIMD との分離とフォールバック境界**：[ロードマップ](../roadmap.md)（32 行）で一括りになっている多倍長有理数と一般ループの自動 SIMD ベクトル化は、本 ADR 採択・実装時の更新で関心事を分離する（Emet 組み込みでは SIMD ベクトル化は前提としない）。また `Rat`（既約分数と `String.fromRat` の `round17` 出力）については、純粋 `i64` および `ExactInt` ランタイム完成までの明確な **2 択フォールバック境界** を設ける。第一に、コンパイル時に `Rat` リテラルや実数有理除算を含む関数をコンパイラ入力検査で非対応エラーとして拒否し、ホスト（`tett23/golem` または `tett23/emet`）側の CEK 評価器へフォールバックする経路（現行 `tett23/emet` の `E09002` と同型）を正規維持する。第二に、整数および構造操作をネイティブ・Wasm 実行しつつ部分的に `Rat` を扱うモジュールに対しては、`ReadOnlyEffect` の `HostEffectDecl` として `__rat_add` 等をホスト提供効果として差し替えられるよう本 ADR のホスト境界を共通利用可能とする。

## 実装しないこと

- 既存 `mcore-ir v1` バイナリ（`schema_version = 1`、`flags = 0`）を破壊する互換性のないワイヤ形式変更。
- `Cargo.toml` の `[dependencies]` への外部クレート追加（`serde`、`wasm-encoder`、`num-bigint` 等を含め、引き続き純粋 `std` のみで実装する）。
- 本 ADR 段階でのフル機能ネイティブリンカ（複数 `.o` 結合や外部 C 動的ライブラリ解決を伴う [ADR 0010](0010-mold-native-link-boundary.md) の完了）および一般ループの自動 SIMD ベクトル化（[ロードマップ](../roadmap.md) 32 行の別工程として残す）。
- 同一ハンドラ内で複数回 `resume` するマルチショット代数エフェクトの解禁（[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) I3 を維持する）。
- ホスト側への未降下クロージャオブジェクト（`TAG_CLOSURE`）の直渡しまたは直接コールバック呼び出し。
- `Status: proposed` の本 ADR 起票時点での [ロードマップ](../roadmap.md) や [仕様書](../specifications.md) の先行書き換え（本 ADR が採択・実装された段階で同時に更新する）。

## 不変条件

- I1（`MCOR` 版管理と後方互換）：既存の `schema_version = 1`、`flags = 0` の `MCOR` バイナリはすべて変更なしでデコードおよびコンパイルでき、v2 拡張機能（`host_effects`、`HostOpaque`、`HostOpaqueLit`、`BigIntLit`）を用いない出力は `v1` として直列化され、未定義フラグやサイズ上限超過（`BigIntLit` の 64 ワード超、純度 `TotalPure` 指定のホスト効果）は明確なエラーで拒否される。
- I2（ホストエフェクトと純粋コード非回帰）：プログラム内で閉じられた `Handle` と純粋関数は従来と同一の最適化（`TailResumptive` インライン展開とアンボクシング）を維持し、未捕捉 `Perform` のうち `host_effects` 宣言済み操作のみが `Purity` 制約（とくに `MutOrHostEffect` の評価順序保存）を守って Wasm Section 2 インポートまたはネイティブホスト呼び出しへ降下され、未宣言 `Perform` はコンパイルエラーとなる。
- I3（`HostOpaque` 安全性）：`ValType::HostOpaque` は `List HostOpaque` や `Maybe HostOpaque` 等の `ValType::Unknown` 経路を通過して Perceus `dup` や `drop` を受けてもアドレス誤認によるメモリ破壊を起こさず、`TAG_HOST_OPAQUE` の識別タグと `type_tag_id` を保持したままホスト境界へ生 `i64` ハンドルとして往復できる。
- I4（決定論的燃料・深さ・ヒープ境界）：`MeteringMode::Disabled` 時には既存と同一の無追加命令バイナリが生成され、`Aggregated` または `Exact` 有効時には無限ループ、制限超過再帰（末尾再帰を除外した非末尾深さのみ加算）、過大割り当て、および負のホスト申告コストがいずれも `StepLimitExceeded`（1）、`DepthLimitExceeded`（2）、`HeapLimitExceeded`（4）、または `HostEffectError`（5）の決定的状態コードで停止し、ネイティブ `StructuredError` 時にはホストプロセスをクラッシュさせずに戻る。
- I5（組み込み出力と値往復 ABI）：`Wasm32UnknownUnknown` およびライブラリ指定の出力は `_start` や無用な WASI インポートを含まず、線形メモリ上で `String`、`ADT`、`List`、`HostOpaque` を正規レイアウトに従って構築・読み出し・`__mimoid_drop` 解放でき、ネイティブ `StaticLib` と `SharedLib` も同一の値配置と外部所有権移転規則を満たす。
- I6（ゼロ依存と `mimoid` ライブラリ利用）：`Cargo.toml` の `[dependencies]` が空のまま既定ビルド、`--no-default-features`、`--features c-abi`、および Rust クレート呼び出しのすべてが外部ツールやプロセス終了副作用なしでコンパイル・動作し、`AbiManifest` がすべてのエクスポート・型タグ情報を正確に反映する。
- I7（`ExactInt` 境界と `SmallInt` 安全性）：`BigIntLit` および `SmallInt`（最下位ビット `1` 即値と `TAG_BIGINT` ヒープ値のハイブリッド）が `ValType::Unknown` を経由しても `rt_rc_adjust` と衝突せず、64 ワード（`2^4096` 未満）範囲の加算・減算・乗算・比較の境界および範囲外オーバーフロー停止が正しく動作する。

| 入力条件 | 期待結果 | 不変条件 |
| --- | --- | --- |
| 既存の `MCOR` v1（`version = 1, flags = 0`）バイナリと未定義フラグ `flags = 0x80` 付き v2 | v1 は無変更で成功し、`0x80` フラグと `65` ワード `BigIntLit` はエラーになる | I1 |
| 同一モジュール内の閉じた `State.get` と、`host_effects` 宣言済み `Host.readTable` と未宣言 `Bad.op` | `State.get` はゼロコスト直列化、`Host.readTable` は順序保存ホスト呼び出し、`Bad.op` はエラーになる | I2 |
| `HostOpaque` 値（値 `4096` 等、8 バイト境界整数に似た数値）を `Cons` と `Just` に包んで複製・破棄後、別ホスト操作へ返送 | クラッシュせず同一の `handle` と `type_tag_id` が維持され、参照カウント `0` で安全に解放される | I3 |
| 無限再帰（非末尾と末尾）、`default_depth_limit = 100`、`default_step_limit = 1000`、過大 `List.range` | Wasm では `unreachable` 後に状態コード `1`/`2`/`4` が取得でき、ネイティブ `SharedLib` ではシグナル終了せず構造化エラーが返る | I4 |
| `EmitKind::StaticLib` と `SharedLib` と Wasm ライブラリで `List Int`、`String`、および `HostOpaque` を `__mimoid_alloc` 経由で渡し受け取り後に `__mimoid_drop` | 期待値が往復し、連続呼び出しでヒープリークおよび二重解放が発生しない | I5 |
| `cargo test --no-default-features`、`cargo test --all-features`（`c-abi` 含む）、外部 Rust クレートから `compile_mcore_binary` 呼び出し | 外部依存ゼロかつプロセス終了副作用なしで全件成功する | I6 |
| `2^62` を跨ぐ `BigIntLit` 演算と `2^4096` を超える演算、および `Rat` フォールバック境界入力 | 前者は `SmallInt` 即値から `TAG_BIGINT` へ透過昇格し、後者は数値超過エラーまたはホストフォールバック境界で拒否される | I7 |

## 受けいれ条件

- A1：本 ADR 採択後、[Cargo.toml](../../Cargo.toml)、[src/lib.rs](../../src/lib.rs)、[src/builtins.rs](../../src/builtins.rs)、[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)、[src/mcore.rs](../../src/mcore.rs)、[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、および [src/native/mod.rs](../../src/native/mod.rs) に段階的または一括で実装を完了する。
- A2：TDD に従って I1 から I7 を検証する結合テストスイート（Wasm 実行およびホストネイティブ `StaticLib` / `SharedLib` リンクと C ABI テストを含む）を追加し、既定フィーチャ、`--no-default-features`、および `--features c-abi` のすべてで通過する。
- A3：実装完了と同時に [仕様書](../specifications.md) および [ロードマップ](../roadmap.md)（32 行の有理数と SIMD の分離更新および `ExactInt` / ホスト組み込み達成項目の反映）を更新する。
- A4：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、7 ターゲット向け `cargo check`、および `adr-guard` と `sh scripts/ci/docs-refs.sh` の全検査が通過する。

## テスト設計

- **TDD 手順**：実装前に、まず `v2` ホストエフェクト表デコード失敗（I1）、未捕捉宣言済み `Perform` 拒否失敗（I2）、`ResourceLimits` 設定不能または燃料未計量による無限ループ未停止（I4）、`EmitKind::StaticLib` / `SharedLib` 未実装エラー（I5）を失敗テストとして書き、段階ごとに実装して赤から緑へ通す。
- **`MCOR` 版管理テスト（I1）**：既存の `v1` テストフィクスチャをそのまま `compile_mcore_binary` へ渡してバイト完全一致または結果一致を確かめ、`flags` 未予約ビット、`TotalPure` 指定 `HostEffectDecl`、および `65` ワード超の `BigIntLit` が構造化エラーになることを検証する。
- **ホスト境界、計数コールバック、および `HostOpaque` 検証（I2, I3）**：ローカルの最小 `wasmtime` または既存の Node/WASI と C ハーネスを使い、同一プログラム内で閉じた `State` ハンドラが `HostCall` を含まない純粋コードへ展開されること、`MutOrHostEffect` を跨ぐ 2 回のホスト呼び出し順序が保存されること、ポインタ境界紛らわしい `handle = 0x1000` の `HostOpaque` が `List` を経て `dup`/`drop` されても破壊されないこと、および `metered = true` のホストコールバックが返した消費手数で燃料切れになることを確かめる。
- **燃料、深さ、およびヒープ上限検証（I4）**：末尾再帰ループ（燃料切れ `1` で停止し深さ超過しない）、非末尾再帰（`depthLimit` 超過 `2` で停止）、巨大 `List.range`（確保前に `1` または `4` で拒否）を Wasm（`TrapMode::WasmTrap`）とネイティブ（`TrapMode::StructuredError`）双方で実行して検証する。
- **ライブラリ出力、値往復 ABI、および `c-abi` 検証（I5, I6）**：生成した `.a` と共有ライブラリ（`.dylib` または `.so`）をシステムの C コンパイラ（または `dlopen` ハーネス）でテストドライバとリンクし、ホスト側から文字列と整数のリストを構築して渡し、戻り値の連結リストを走査した後に解放してリークやクラッシュがないことを確かめる。同時に `c-abi` 有効で `libmimoid` から `mimoid_compile_mcore` を呼ぶテストを通す。
- **`ExactInt`、`SmallInt`、および `Rat` の境界検証（I7）**：`-2^62` から `2^62 - 1` 境界を跨ぐ乗算と `BigIntLit`（100 桁整数等）を `List` 内へ格納して `dup`/`drop` した後に正しい値が取り出せること、および `2^4096` 超過時に `NumericOverflow` になることを確かめる。

## トレードオフ

- **1 つの包括 ADR として境界全体を先行定義する理由**：外部ホストエフェクト、`stepLimit`、ライブラリ ABI、および `ExactInt` の 4 領域はいずれも `MCOR` ヘッダ版管理、`ValType` タグ番号、ヒープヘッダ配置、および `CompileOptions` 設計を共有するため、個別に起こすとワイヤ形式と ABI タグが競合する危険がある。全体契約を本 ADR で確定させた上で、実装時には `ExactInt` 詳細や `SharedLib` リンカ拡張を段階別に検証する運用をとる。
- **`HostOpaque` を 24 バイトヒープオブジェクト（ホスト境界で生 `i64` 変換）にする理由**：常に生 `u64` 値のまま扱う設計に比べ、多相コンテナ（`List` や `Maybe`）へ入れた際にのみ 24 バイトのボックス化コストが生じるが、既存の `ValType::Unknown` における `(ptr & 7) == 0` ポインタ判定を壊さず、整数偽造不能性（`type_tag_id` 保有）を完全に保てる。
- **`SmallInt` の最下位ビットを即値側 `1`・ポインタ側 `0` とする理由**：[仕様案](../research/backend-specification-draft.md) の記述順（即値 `0`・ポインタ `1`）をそのまま採ると、`ValType::Unknown` 上で既存の `(ptr & 7) == 0` 判定が偶数の大きな即値をヒープポインタと誤認する恐れがあり、さらにすべてのヒープ読み込みでタグ剥がし（アンタギング）命令が必要になる。即値 `1`・ポインタ `0` に反転することで、既存の 8 バイト境界ヒープポインタをアンタギング無しで直接参照でき、`Unknown` 経路の `rt_rc_adjust` とも衝突しない。
- **`mimoid` の C ABI 公開をデフォルト無効の `c-abi` フィーチャに隔離する理由**：`Cargo.toml` の `[lib] crate-type` に無条件で `staticlib` と `cdylib` を並べると、通常の Rust クレートテストや `--no-default-features` ビルドのたびにリンク時間が延びる。任意フィーチャ `c-abi` と明示的なライブラリビルド手順へ分離することで、通常の Rust フロントエンド利用と独立 C FFI 利用の双方をゼロ外部依存で両立できる。

## 参考文献

- [ADR 0010: `rui314/mold` 参照によるネイティブリンカ統合境界と純粋 Rust 直接生成との責務分離](0010-mold-native-link-boundary.md)
- [ADR 0011: 言語非依存フロントエンド IR 境界（`mcore-ir v1`）と Emet 分離](0011-frontend-core-ir-boundary.md)
- [ADR 0012: Handle 内分岐と関数境界を越える一般 Algebraic Effect の静的降下](0012-general-handle-branches-and-dynamic-effects.md)
- [ADR 0016: バイナリ形式 mcore-ir の採用、mcore-ir JSON の破棄、およびクレート直接入力 API の整備](0016-binary-mcore-ir-and-crate-api.md)
- [設計・実装仕様案（`mCore` / `mSSA` / 最適化パイプラインおよび言語接続仕様）](../research/backend-specification-draft.md)
- [ロードマップ](../roadmap.md)
