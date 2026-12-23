# ADR 0106: Darwin !as_exe 向けフリーリスト、閉じた単型データ型のアンボクシング伝播、および純粋数値ループへの自動 SIMD 拡張

Status: superseded [{"part":"macOS と Linux のライブラリの割り当てのうち、256 バイトを超え 64 KiB 以下の塊を、1 個ごとに `mmap` すること","by":["docs/adr/0222-allocate-large-blocks-from-spans.md"],"kind":"replace"}]

## 文脈

[ビルドおよび実行高速化の調査](../research/2026-12-17-build-and-runtime-speedup-survey.md) により、生成コードの実行速度には 3 つの主要なボトルネックが存在することが判明した。第一に、Darwin の `!as_exe` 出力（`EmitKind::Obj` および `EmitKind::StaticLib`）がメモリ確保と解放のたびに `_calloc` と `_free` を呼び出しており、`non_tail`（5 万段）で `42.7186` ms を要して Wasm（`1.3009` ms）の `32.8` 倍遅くなっている点である。

第二に、閉じた単型データ型を扱う再帰関数において、コンストラクタフィールドの型情報が失われて要素ごとのボックス化とアンボックス化が発生している点である。`list_fbip`（`9.4520` ms）の `rev_inc` では `ICons` の `Int` フィールドが `ValType::Unknown` として扱われ、反復ごとに `UnboxInt` と `BoxInt` のタグ分岐が挿入されている。

第三に、[ADR 0098](0098-general-loop-auto-simd-vectorization.md) で導入した `vectorize_loops_ssa` が配列やバイト配列のメモリアクセスを伴うループのみを対象としている点である。そのため `sum_loop` のような純粋スカラー数値ループ（Wasm `52.4026` ms）で SIMD 演算器を活用できていない。

そこで本 ADR は、これら 3 つの実行速度ボトルネック（調査報告の候補 R1、R2、R3）を解消する設計と不変条件、および受けいれ条件を定める。

## 調査した事項

作業ツリー（`/Users/tett23/.codex/worktrees/proposal-adrs/mimoid`）の該当ソースとベンチマーク定義を直接確認し、以下の一次事実を得た。

1. **Darwin `!as_exe` の外部インポートとヒープ管理経路（`src/native/aarch64.rs`、`src/native/mod.rs`）**：[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L830-L836) は `!emit_entry && !as_exe` かつ `NativeOsKind::Darwin` のときに `_calloc` と `_free` を `extern_imports` へ追加している。同ファイルの `emit_rt_helpers`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L887)）は `is_linux_lib = !as_exe && matches!(os, NativeOsKind::LinuxGnu | NativeOsKind::LinuxMusl)` と定義しており、Darwin `!as_exe` はこのフリーリスト経路に入らない。
2. **Linux `!as_exe` の 8 ビンフリーリスト実装と Darwin 経路との差異（`src/native/aarch64.rs`、`src/native/mod.rs`）**：`is_linux_lib` の `__mimoid_alloc`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L930-L1119)）と `__mimoid_drop`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L1517-L1583)）は、`NATIVE_FREELIST_BIN_SIZES`（`[16, 24, 32, 48, 64, 96, 128, 256]`、[src/native/mod.rs](../../src/native/mod.rs#L936)）、`DATA_OFF_FREELIST_BINS`（オフセット `128`、[src/native/mod.rs](../../src/native/mod.rs#L932)）、`NATIVE_ARENA_BYTES`（16 MiB、[src/native/mod.rs](../../src/native/mod.rs#L937)）、および `DATA_OFF_ARENA_HEAD`（オフセット `120`、[src/native/mod.rs](../../src/native/mod.rs#L931)）を用いて自己完結アロケータを実現している。一方 Darwin `!as_exe` の `__mimoid_alloc`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L1148-L1192)）は `_calloc` を、`__mimoid_drop`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L1584-L1613)）は `_free` を呼び出し、`__mimoid_reset_heap`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L2474-L2482)）はアリーナ解放やフリーリスト初期化を行わない。なお `as_exe` の Darwin 経路（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L1227-L1233)）は `MAP_PRIVATE | MAP_ANON`（`0x1002`）を指定して `bl_sym("_mmap")` を呼び出している。
3. **コンストラクタフィールドの型推論と均一表現ボックス化（`src/mssa.rs`、`src/builtins.rs`）**：[src/builtins.rs](../../src/builtins.rs#L37-L42) の `CtorInfo` は `tag`、`arity`、`field_names`、`field_types` を保持する。しかし [src/mssa.rs](../../src/mssa.rs#L5533-L5567) の `infer_func_vreg_types` は `AllocCon` と `AllocReuse` の結果を `ValType::HeapPtr` に、`LoadField` の結果を一律 `ValType::Unknown` に設定している。また `insert_uniform_boxing`（[src/mssa.rs](../../src/mssa.rs#L5911-L5980)）は引数 `_alloc_ctor_fields` を使用せず、`AllocCon` と `AllocReuse` の全フィールドに `ensure_uniform_vreg`（[src/mssa.rs](../../src/mssa.rs#L5743-L5767)）を適用して `ValType::Scalar` へ `BoxInt` を挿入し、参照側では `ensure_raw_vreg`（[src/mssa.rs](../../src/mssa.rs#L5769-L5803)）で `UnboxInt` を挿入している。
4. **純粋スカラー数値ループの SIMD 対象外条件（`src/mssa.rs`）**：`vectorize_loops_ssa`（[src/mssa.rs](../../src/mssa.rs#L7686-L7937)）は `bb0 -> bb1 -> body_bb -> bb1` の単一ヘッダかつ単一バックエッジのループを解析するが、7857 行および 7935–7937 行で `if !has_mem_op { return; }` により `ArrayGet`、`ArraySet`、`BytesGet`、`BytesSet` を含まない純粋スカラーループを無条件で除外している。さらに 7899–7904 行では帰納変数 `iv` 自身を演算オペランドに含む式を除外している。
5. **対象ワークロードの構造（`benchmarks/workloads.json`）**：[benchmarks/workloads.json](../../benchmarks/workloads.json#L1) において、`non_tail_mix` は深い非末尾再帰であり、`rev_inc` と `sum_ilist` は閉じた単型データ型 `IList`（`INil` および `ICons Int IList`）に対して `Int` フィールドの読み出しと再構築を繰り返す。また `sum_loop` は `n == 0` まで `n - 1` と `acc + n` を繰り返す純粋スカラー還元ループである。

## 実装すること

### 1. Darwin !as_exe 向け 8 ビンフリーリストと自己管理アリーナ（候補 R1）

Darwin の `!as_exe` 出力（`EmitKind::Obj` と `EmitKind::StaticLib`）において、`__mimoid_alloc` と `__mimoid_drop` の `_calloc` および `_free` 呼び出しを廃止し、Linux `!as_exe` と同等の 8 ビンフリーリストおよび 16 MiB バンプアリーナを導入する。Apple は macOS 上で生システムコール番号の ABI 安定性を保証しないため、Linux 経路の `svc`（`__NR_mmap` と `__NR_munmap`）の代わりに、`libSystem` が提供する `_mmap` と `_munmap` を `extern_imports` へ登録して `bl_sym` で呼び出す。

サイズ決定、16 バイト前置ヘッダ（`[block_size, NATIVE_ALLOC_COOKIE]` および `[mapped_bytes, NATIVE_ALLOC_COOKIE_MMAP]`）、`DATA_OFF_FREELIST_BINS` の 8 ビン（`[16, 24, 32, 48, 64, 96, 128, 256]`）、および `DATA_OFF_HEAP_USED` の加算と飽和減算の規約は [ADR 0099](0099-remove-calloc-free-libc-imports-from-native-libraries.md) と統一する。ただし、Darwin の `_mmap` 呼び出しでは `MAP_PRIVATE | MAP_ANON` として `0x1002` を渡し、失敗判定は戻り値が `u64::MAX`（`MAP_FAILED`）に等しいかで判定する。`__mimoid_reset_heap` は Darwin `!as_exe` でも `DATA_OFF_ARENA_HEAD` を辿って全アリーナを `_munmap` で解放し、ヒープ管理用オフセットと 8 ビンをすべて `0` にリセットする。

### 2. 閉じた単型データ型コンストラクタへのアンボクシング伝播（候補 R2）

`SsaProgram` 全体のコンストラクタ構築サイトとエスケープ境界を解析し、外部へ流出しない閉じた単型データ型のスカラーフィールドから `BoxInt` と `UnboxInt` を取り除く。コンパイラは `insert_shared_dups` 後かつ `infer_vreg_types` 前に、各コンストラクタタグごとにすべての `AllocCon` および `AllocReuse` の実引数型を集約する。

あるコンストラクタタグの特定フィールドについて、プログラム内の全構築サイトで格納される値が `ValType::Scalar` であり、かつそのコンストラクタが公開関数（`is_pub`）の引数や戻り値、クロージャ捕捉、ホスト呼び出し（`HostCall`）、または不滅化（`MakeImmortal`）へ到達しない場合、そのフィールドを `ClosedCtorFieldKind::RawScalar` と確定する。`infer_vreg_types` は、`src` が単一または閉じた単型データ型に由来し、対象フィールドが `RawScalar` である `LoadField { dst, src, index }` に対して、`dst` の型を `ValType::Scalar` として推論する。

`insert_uniform_boxing` は、`RawScalar` と確定したフィールドについて、`AllocCon` と `AllocReuse` で `ensure_uniform_vreg` を呼ばず `ensure_raw_vreg(..., ValType::Scalar)` で生の 64 ビット整数をそのまま格納する。対応する `LoadField` の出力は `ValType::Scalar` として下流の算術演算へ直接渡されるため、`UnboxInt` の挿入が不要になる。あわせてコード生成時のオブジェクトレイアウトにおいて、`RawScalar` フィールドの `ptr_mask` ビットを `0` に設定し、`__mimoid_drop` がスカラー整数値をポインタとして誤って再帰解放しないことを保証する。

### 3. 純粋スカラー数値ループへの自動 SIMD 拡張（候補 R3）

`vectorize_loops_ssa` の `if !has_mem_op { return; }` による早期リターンを改め、メモリアクセスを含まない純粋スカラー数値ループに対しても結合的な還元演算の自動ベクトル化を適用する。対象となるループは、単一ヘッダかつ単一バックエッジ（`bb0 -> bb1 -> body_bb -> bb1`）を持ち、ループ本体が `TotalPure` な整数演算（`Add`、`Sub`、`Mul`、`BitAnd`、`BitOr`、`BitXor`）のみで構成されるものとする。

帰納変数の認識は従来の `iv + 1`（条件 `iv < limit`）に加えて、`iv - 1` で減少するカウントダウンループ（条件 `iv == 0` での脱出または `iv > 0` での継続）へ拡張する。`sum_loop` のように還元式 `acc_next = acc + iv` が帰納変数 `iv` 自身の値を取り込むパターンでは、各レーンが独立した初期値（`+1` 増加時は `[0, 1, ...]`、`-1` 減少時は `[iv0, iv0 - 1, ...]`）とステップ定数ベクトル（`splat(+W)` または `splat(-W)`）を持つベクトル帰納変数 `vec_iv` を生成し、独立したレーン幅 `W` のベクトルアキュムレータへ並列蓄積する。

主ベクトルループは残余反復数がレーン幅 `W`（Wasm128 と NEON の `i64x2` では `2`、AVX2 の `i64x4` では `4`）以上の間だけ実行し、ループ出口で `SimdReduce` により全レーンの値を水平結合してスカラーアキュムレータへ合流させる。残余の `0..W-1` 回の反復、および初期反復数が最小ベクトル化閾値未満のケースは、既存のスカラーエピローグへそのまま引き継ぐ。

## 実装しないこと

- Darwin における生システムコール（`svc #0x80`）の直接発行は行わない。`libSystem` の `_mmap` と `_munmap` を用いることで OS アップデート時の ABI 破損を防ぐ。
- Darwin `!as_exe` のフリーリストおよびアリーナに対するマルチスレッド排他制御は本 ADR に含めず、[ADR 0095](0095-multithreaded-concurrent-runtime.md) の並行ランタイム設計に委ねる。
- 型引数を持つ多相データ型、および公開関数境界を越えて外部とやり取りされるコンストラクタのフィールド未ボックス化は行わない。
- 浮動小数点還元（`FAdd`、`FMul`）、`SmallInt`（多倍長整数）演算、`Div` や `Mod` を含むループの SIMD ベクトル化は行わない。

## 型とデータ構造

`src/native/mod.rs` の既存定数（`DATA_OFF_ARENA_HEAD`、`DATA_OFF_FREELIST_BINS`、`NATIVE_DATA_SIZE`、`NATIVE_ALLOC_COOKIE`、`NATIVE_ALLOC_COOKIE_MMAP`、`NATIVE_FREELIST_BIN_SIZES`、`NATIVE_ARENA_BYTES`）は変更せず、Darwin `!as_exe` 経路から共通参照する。

`src/mssa.rs` には閉じた単型データ型フィールドの判定結果と純粋スカラー還元ループのベクトル化計画を表す以下の型を追加する。

```rust
// src/mssa.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosedCtorFieldKind {
    Uniform,
    RawScalar,
}

/// コンストラクタの tag をキーとし、各フィールドの表現種別を保持するマップ
pub type CtorFieldLayoutMap = BTreeMap<u32, Vec<ClosedCtorFieldKind>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IvDirection {
    UpByOne,   // iv_next = iv + 1
    DownByOne, // iv_next = iv - 1
}

#[derive(Debug, Clone)]
struct ScalarLoopPlan {
    iv_param_idx: usize,
    iv_dir: IvDirection,
    trip_count_vreg: VReg,
    uses_iv_in_reduction: bool,
}
```

## 不変条件

- `I1`: Darwin `!as_exe`（`Obj` および `StaticLib`）が生成する `NativeObject` の `extern_imports` は `_calloc` と `_free` を含まず、`_mmap` と `_munmap` を含む。
- `I2`: Darwin `!as_exe` において、256 バイト以下のブロックを確保して `__mimoid_drop` で解放した直後に同サイズクラスを再確保すると、フリーリストから同一アドレスが再利用され、解放後の `__mimoid_heap_in_use` は `0` になり、`__mimoid_reset_heap` 後は全アリーナが解放されて全ビンが `0` になる。
- `I3`: Darwin `!as_exe` において、256 バイトを超える確保は `_mmap` でページ境界に切り上げたサイズを確保し、`__mimoid_drop` で `_munmap` により返却され、`_mmap` が `MAP_FAILED` を返した場合は `DATA_OFF_ERR` に `NATIVE_ERR_HEAP_LIMIT` を設定して `DATA_OFF_HEAP_USED` を増加させない。
- `I4`: 外部境界へエスケープせず全構築サイトが `ValType::Scalar` を格納する閉じた単型データ型フィールドでは、`LoadField` の推論型が `ValType::Scalar` になり、`AllocCon` と `AllocReuse` に `BoxInt` が挿入されず、生成コードの `ptr_mask` の該当ビットが `0` になる。
- `I5`: 公開関数境界へエスケープするコンストラクタ、または 1 箇所以上の構築サイトで `ValType::Scalar` 以外の値が格納されるフィールドは `ClosedCtorFieldKind::Uniform` に保たれ、従来の均一表現ボックス化を維持する。
- `I6`: 純粋スカラー数値ループを `vectorize_loops_ssa` で変換した後の実行結果は、すべての非負反復回数 `n >= 0` に対して変換前のスカラー実行結果とビット単位で一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| Darwin `!as_exe` での `0` バイト確保と解放 | 16 バイトビンへ切り上げ確保され、解放後フリーリストへ戻る | I1, I2 |
| Darwin `!as_exe` での `256` バイト確保と解放後の再確保 | 256 バイトビンから同一ポインタが再利用される | I2 |
| Darwin `!as_exe` での `257` バイト確保と解放 | `mapped_bytes = 4096` で `_mmap` され、解放時に `_munmap` される | I3 |
| 16 MiB を超える複数アリーナ確保後の `__mimoid_reset_heap` | 全連結アリーナが `_munmap` され、`HEAP_USED == 0` かつ全ビンが `0` | I2 |
| 閉じた `IList` の `rev_inc`（`ICons Int IList`） | `AllocCon` / `AllocReuse` に `BoxInt` が無く、`ptr_mask` は tail のみ `1` | I4 |
| 公開関数の戻り値にエスケープする単型コンストラクタ | フィールドが `Uniform` にフォールバックし、ボックス化を維持する | I5 |
| `sum_loop` への `n = 0`、`n = 1`、`n = 2`、`n = 3`、`n = 5_000_000` | 全ケースでスカラー結果 `n * (n + 1) / 2` とビット一致する | I6 |

## 受けいれ条件

- `A1`: Darwin `Obj` と `StaticLib` の `extern_imports` に `_calloc` と `_free` が含まれず、`benchmarks/driver.c` とリンクして `non_tail` を実行した結果が正しく、実行時間が導入前（`42.7186` ms）より短縮される。
- `A2`: `list_fbip` の `rev_inc` に関する `mSSA` IR および AArch64 逆アセンブリに `BoxInt`、`UnboxInt`、および `__mimoid_alloc` へのタグ分岐が含まれず、実行結果が既存値と一致する。
- `A3`: `sum_loop` の `mSSA` に `SimdSplat`、`SimdBinOp`、および `SimdReduce` が生成され、Wasm とネイティブ実行結果が `n * (n + 1) / 2` と一致し、既存の `cargo test` 全件が通過する。

## テスト設計

各不変条件と受けいれ条件に対応するテストを以下の命名で実装する。

- `adr0106_i1_darwin_lib_imports_mmap_without_calloc_free`: Darwin `Obj` と `StaticLib` の `NativeObject::extern_imports` が `_calloc` と `_free` を含まず、`_mmap` と `_munmap` を含むことを検証する。
- `adr0106_i2_darwin_lib_freelist_reuses_and_resets_arenas`: Darwin `StaticLib` をリンク実行し、256 バイト以下の確保と解放でアドレスが再利用され、`__mimoid_heap_in_use` が `0` に戻り、複数アリーナ確保後の `__mimoid_reset_heap` で全ビンと使用量が `0` に戻ることを検証する。
- `adr0106_i3_darwin_lib_large_mmap_and_limit_error`: Darwin `StaticLib` で 257 バイト以上の確保が `_mmap` と `_munmap` を経由すること、および上限超過時に `DATA_OFF_ERR` が `NATIVE_ERR_HEAP_LIMIT` となり使用量が増えないことを検証する。
- `adr0106_i4_closed_monomorphic_ctor_elides_boxing_and_ptr_mask`: 閉じた `IList` 相当の `mSSA` プログラムに対して `infer_vreg_types` と `insert_uniform_boxing` を実行し、`BoxInt` と `UnboxInt` が挿入されず `LoadField` の型が `ValType::Scalar` になること、および `ptr_mask` のスカラービットが `0` であることを検証する。
- `adr0106_i5_escaping_or_mixed_ctor_keeps_uniform_boxing`: 公開関数境界へエスケープするコンストラクタと `Unknown` 値が混在するコンストラクタで、`ClosedCtorFieldKind::Uniform` にフォールバックすることを検証する。
- `adr0106_i6_scalar_reduction_simd_matches_scalar`: `sum_loop` 相当の純粋スカラー還元ループ（増加型と減少型）を `n = 0, 1, 2, 3, 17, 100` で実行し、SIMD 変換前後で結果が一致することを検証する。
- `adr0106_a1_a2_a3_benchmark_workloads_correct_and_fast`: `workloads.json` の `non_tail`、`list_fbip`、`sum_loop` をコンパイルして実行し、結果の一致、`rev_inc` の `BoxInt` 除去、`sum_loop` の SIMD 命令生成、および `non_tail` の高速化を確認する。

## トレードオフ

- **R1 の自己管理アリーナ導入**: 16 MiB アリーナを事前に `_mmap` するため小規模実行時の仮想アドレス予約量は増えるが、毎回の `libSystem` ロックとフリーリスト走査を排除して Wasm と同等の確保速度を得られる。
- **R2 の閉じた単型データ型限定**: 公開関数境界では従来の均一 64 ビット表現を維持するため公開型には適用できないが、既存の FFI と埋め込み ABI の互換性を壊さず安全に導入できる。
- **R3 の純粋スカラー還元ベクトル化**: ループ前段の初期レーン構築と出口の水平還元コストが発生するため、最小反復閾値未満のループをスカラーエピローグへ流すことで小規模ループの速度低下を防ぐ。

## 参考文献

- [P1] `tett23/mimoid`、[docs/research/2026-12-17-build-and-runtime-speedup-survey.md](../research/2026-12-17-build-and-runtime-speedup-survey.md)、参照日: 2026-12-17。
- [P2] `tett23/mimoid`、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L830-L1615)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L2441-L2483)、[src/native/mod.rs](../../src/native/mod.rs#L931-L937)、参照日: 2026-12-17。
- [P3] `tett23/mimoid`、[src/mssa.rs](../../src/mssa.rs#L5162-L5988)、[src/mssa.rs](../../src/mssa.rs#L7686-L7937)、[src/builtins.rs](../../src/builtins.rs#L37-L42)、[benchmarks/workloads.json](../../benchmarks/workloads.json#L1)、参照日: 2026-12-17。
- [P4] [ADR 0098](0098-general-loop-auto-simd-vectorization.md) および [ADR 0099](0099-remove-calloc-free-libc-imports-from-native-libraries.md)、参照日: 2026-12-17。
