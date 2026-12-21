# ADR 0098: 一般ループの自動 SIMD ベクトル化（Wasm SIMD、NEON、AVX2）

Status: accepted

## 文脈

[ロードマップ](../roadmap.md) は、純粋ループに対する NEON、AVX2、および Wasm SIMD の自動ベクトル化を未実装の課題として掲げている。現在、`mimoid` は自己末尾再帰を `mSSA` 上の単一ヘッダを持つループへ正規化し、分岐の `Select` 化、投機的ループ不変式移動（LICM）、共通部分式除去（CSE）、および整数再結合までは実行できる。しかし、ループ本体はすべてスカラー命令のまま Wasm およびネイティブ機械語へ低下しており、配列要素ごとの一括演算や数値畳み込みで SIMD 演算器を活用できていない。

一方で、[ADR 0018](0018-host-effects-metering-and-embed-abi.md) が定める燃料計量、ヒープ上限、およびホストエフェクト境界の契約を壊さずにベクトル化を導入する必要がある。特に、`SmallInt`（多倍長整数）経路、例外やトラップを起こし得る演算、およびポインタエイリアシングが否定できない可変配列に対しては、誤ったベクトル化や意味論の逸脱を防ぐ安全性ガードとスカラーフォールバックが不可欠となる。

本 ADR は、`mSSA` 上の純粋ループおよび境界付き配列走査ループを対象として、固定幅 SIMD IR 拡張、ベクトル化判定と安全性ガード、ならびに Wasm SIMD（`v128`）、AArch64 NEON（128 ビット）、および x86_64 AVX2（256 ビット）へのコード生成設計と不変条件を定める。

## 調査した事項

コードベースおよび既存文書を調査し、以下の一次事実を確認した。

1. **ロードマップおよび既存 ADR の位置づけ（[docs/roadmap.md](../roadmap.md#L32)、[ADR 0018](0018-host-effects-metering-and-embed-abi.md#L102-L108)、[ADR 0027](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md#L14-L49)）**：[docs/roadmap.md](../roadmap.md#L32) は純粋ループに対する NEON、AVX2、および Wasm SIMD の自動ベクトル化を明記している。[ADR 0018](0018-host-effects-metering-and-embed-abi.md#L102-L108) は多倍長有理数と一般ループの自動 SIMD ベクトル化を別工程へ分離しており、Emet 組み込みでは SIMD を必須前提としない。[ADR 0027](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md#L14-L49) はディスパッチのジャンプテーブル化、AArch64 分岐融合、および Wasm フリーリストを導入したが、SIMD 命令エンコーディングは扱っていない。
2. **既存リサーチの方針（[llvm-ir-unneeded-elements.md](../research/llvm-ir-unneeded-elements.md#L54)、[optimization-techniques-and-llvm-triage.md](../research/optimization-techniques-and-llvm-triage.md#L92-L95)、[backend-specification-draft.md](../research/backend-specification-draft.md#L131-L135)）**：ARM SVE や RISC-V RVV のような可変長スケーラブルベクタ型は不採用とし、Wasm128、AArch64 NEON、および x86_64 AVX2 の固定幅 SIMD を対象とする方針が整理されている。また、`TotalPure` および不変データまたは非重複配列を前提とした `LoopVectorize` 相当の変換を `mSSA` 上で行う設計が提案されている。
3. **`mSSA` のループ表現と最適化パイプライン（[src/mssa.rs](../../src/mssa.rs#L66-L250)、[src/mssa.rs](../../src/mssa.rs#L504-L527)、[src/mssa.rs](../../src/mssa.rs#L638-L660)、[src/mssa.rs](../../src/mssa.rs#L2874-L2998)、[src/builtins.rs](../../src/builtins.rs#L4-L12)）**：`lower_func`（638–660 行）は自己末尾再帰を `bb0 -> bb1` のヘッダ付きループへ低下させ、`licm_ssa`（2874–2998 行）はこの `bb0 -> bb1` 構造とバックエッジを認識して不変命令を `bb0` へ巻き上げる。`optimize_ssa_func`（504–527 行）は `if_convert_diamonds`、`licm_ssa`、`cse_ssa_impl`、`reassociate_int_ops_impl`、`prune_loop_block_args_and_dce` を順に実行する。しかし、`ValType`（[src/builtins.rs](../../src/builtins.rs#L4-L12)）および `SsaInst`（[src/mssa.rs](../../src/mssa.rs#L66-L250)）には固定幅ベクタ型や SIMD 演算命令が存在しない。
4. **Wasm バックエンドのエンコーディングと配列レイアウト（[src/wasm.rs](../../src/wasm.rs#L28-L35)、[src/wasm.rs](../../src/wasm.rs#L2407-L2517)、[src/wasm.rs](../../src/wasm.rs#L4927-L4980)）**：[src/wasm.rs](../../src/wasm.rs#L28-L30) に定義されている値型は `VALTYPE_I32`（`0x7F`）と `VALTYPE_I64`（`0x7E`）のみであり、`v128`（`0x7B`）および `0xFD` プレフィックスの SIMD 命令出力は未実装である。`build_rt_array_new`（2407–2517 行）により、`TAG_MUTARRAY` は 16 バイトヘッダ（参照カウント、`TAG_MUTARRAY`、要素数 `len`、予約領域）の直後オフセット 16 から 8 バイト単位で要素が連続配置されることを確認した。
5. **ネイティブバックエンドの命令エンコーダ（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L266-L320)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs#L231-L290)）**：`ArmAsm`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L266-L320)）には `fmov_d_x` や `fadd_d` などのスカラー浮動小数点命令が実装されているが、NEON 128 ビットベクタ命令は未実装である。`X64Asm`（[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs#L231-L290)）には `movq_xmm_r` や `addsd` などのスカラー SSE2 命令が実装されているが、VEX プレフィックスおよび AVX2 の 256 ビット `ymm` 命令は未実装である。また両バックエンドとも、`ArrayGet` および `ArraySet` はランタイムヘルパ関数呼び出し経由で処理している。

## 実装すること

### 1. ベクトル化対象のループと演算

本 ADR で自動ベクトル化の対象とするループは、`mSSA` 上で `bb0 -> bb1` の単一ヘッダおよび単一バックエッジを持ち、ループ本体の全命令が `TotalPure`（または事前に範囲証明済みの配列読み書き）で構成される正規化ループに限定する。

ベクトル化を適用する演算パターンは、次の 3 種類とする。第一に、連続した誘導変数 `i = i + 1` に沿った配列またはバイト配列の要素ごとのマップ演算（`Add`、`Sub`、`Mul`、`BitAnd`、`BitOr`、`BitXor`、`FAdd`、`FSub`、`FMul`、`FNeg`、`FAbs`）である。第二に、結合律と単位元を持つ整数加算、整数乗算、ビット演算（`BitAnd`、`BitOr`、`BitXor`）、およびスカラー最小や最大を含む還元ループである。第三に、`BytesNew` や `ArrayNew` に続く一括初期化およびバイト配列コピーのイディオムである。

各ターゲットのネイティブレーン幅と要素型は、Wasm SIMD（`v128`）および AArch64 NEON が 128 ビット幅（`i64x2`、`f64x2`、`i32x4`、`i8x16`）、x86_64 AVX2 が 256 ビット幅（`i64x4`、`f64x4`、`i32x8`、`i8x32`）とする。単一ループ内で扱う要素型が混在する場合は、最小要素幅に合わせるかベクトル化を見送る。

### 2. 安全性ガードとスカラーフォールバック

ベクトル化パス `vectorize_loops_ssa` は、変換前に以下の安全性ガードをすべて検証し、一つでも満たさない場合は元のスカラー `SsaFunc` を無変更で保持する。

1. **純粋性と例外不在の検査**：ループ本体に `HostCall`、`ApplyClosure`、`Force`、`ExcThrow`、`Div`、`Mod`、`SmallInt` 演算、および未証明の `ArrayGet` や `ArraySet` が含まれる場合、ベクトル化を中止する。`FAdd` と `FMul` の還元は IEEE 754 浮動小数点の丸め順が結合的でないため、高速浮動小数点還元を明示的に許可するフラグが無い限りベクトル還元から除外する（要素ごとの `FAdd`、`FSub`、`FMul` マップ演算は結果がビット一致するため許可する）。
2. **エイリアシング検査と非重複証明**：入力配列と出力配列の両方がループ内で参照される場合、同一ベース `VReg` かつ同一オフセットへの読み書き、あるいは不変配列からの読み取りのみであればエイリアシングなしと判定する。異なる可変配列への書き込みと読み取りが同一型で重複の可能性を否定できない場合は、ベクトルループの手前（プレヘッダ）に `src_ptr + byte_len <= dst_ptr || dst_ptr + byte_len <= src_ptr` の実行時非重複検査を挿入し、重複時はスカラーフォールバックループへ分岐する。
3. **境界チェック巻き上げと余り要素エピローグ**：配列やバイト配列への添字アクセス `idx` が帰納変数 `i` の線形関数 `base + i` であり、ループ終了条件が `i < limit` かつ `limit <= len` をプレヘッダで一括検証できる場合のみ、ループ本体内の個別境界チェックを除去する。要素数がレーン幅 `W`（NEON と Wasm128 は 2 または 16、AVX2 は 4 または 32）で割り切れない場合、主ベクトルループ（`i + W <= limit`）の後にスカラーエピローグ（`i < limit`）を必ず接続する。配列の要素数が `W` 未満の場合も主ベクトルループを 0 回通過してスカラーエピローグのみを実行する。
4. **計量および実行時 CPU 機能検査**：燃料計量（`MeteringMode`）が有効な場合、ベクトルループ 1 反復あたりの燃料減算コストを `W` 回のスカラー反復と等価または安全側（切り上げ）に設定し、燃料枯渇時のトラップ到達保証を保つ。x86_64 ネイティブ出力では、ターゲットが AVX2 を常時仮定できない環境向けに `cpuid`（`EAX=7, ECX=0` の `EBX` ビット 5）による実行時分岐をプレヘッダに配置し、非対応 CPU ではスカラー版へフォールバックする。

### 3. `mSSA` の IR 拡張とバックエンド低下

`src/builtins.rs` の `ValType` に固定幅ベクタを表す `Simd128` と `Simd256` を追加し、`src/mssa.rs` の `SsaInst` にターゲット非依存の SIMD 中間命令群を追加する。最適化パイプライン `optimize_ssa_func` では、`reassociate_int_ops_impl` と `prune_loop_block_args_and_dce` の直後に `vectorize_loops_ssa` を配置し、その後段で死滅したスカラー誘導変数や一時レジスタを除去する。

各バックエンドでは以下のとおり機械語とバイトコードへ低下させる。

- **Wasm SIMD（[src/wasm.rs](../../src/wasm.rs)）**：`VALTYPE_V128`（`0x7B`）と `0xFD` プレフィックス命令エンコーダ（`v128.load`、`v128.store`、`i64x2.splat`、`i64x2.add`、`f64x2.add`、`i8x16.add`、`i64x2.extract_lane` 等）を追加する。`TAG_MUTARRAY` のヘッダ 16 バイトを考慮し、ベースアドレスへ `16` を加算したオフセットから 128 ビット単位で読み書きする。
- **AArch64 NEON（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)）**：`ArmAsm` に `ld1`、`st1`、`dup`、`add_2d`、`sub_2d`、`mul_4s`、`fadd_2d`、`fmul_2d`、`addv`、および `umov` の NEON エンコーダを追加する。既存のレジスタ割付器（`RegAllocPlan`）の汎用レジスタと分離し、ベクトルレジスタ `v0..v7`（呼び出し規約上のスクラッチ領域）を SIMD 一時レジスタとして割り当てる。
- **x86_64 AVX2（[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）**：`X64Asm` に 2 バイトおよび 3 バイト VEX プレフィックスエンコーダ（`vmovdqu`、`vpbroadcastq`、`vpaddq`、`vaddpd`、`vmulpd`、`vextracti128` 等）を追加し、`ymm0..ymm7` を用いて 256 ビット幅で処理する。関数末尾またはスカラー復帰前には `vzeroupper` を発行し、SSE 状態遷移ペナルティを防ぐ。

## 実装しないこと

- ARM SVE、SVE2、RISC-V RVV などの可変長スケーラブルベクタ命令セットへの対応。
- 不規則なストライドアクセスに対するギャザー（`vpgatherqq`）とスキャッター命令の生成。
- 浮動小数点還元（`FAdd`、`FMul`）に対する既定での非結合的並べ替え（明示的オプション指定時のみ許可）。
- `SmallInt`（多倍長整数）および `ExactRat`（多倍長有理数）演算の SIMD ベクトル化。
- 外側ループの多面体変換や、自己末尾再帰以外の任意非構造化ループのベクトル化。

## 型とデータ構造

`src/lib.rs` の `CompileOptions` に SIMD 有効化フラグを追加し、`src/builtins.rs` と `src/mssa.rs` に以下の型および命令バリアントを追加する。

```rust
// src/lib.rs
pub struct CompileOptions {
    // ... 既存フィールド ...
    pub enable_simd: bool, // CompileOptions::default() では true、埋め込み制限時は false 指定可
}

// src/builtins.rs
pub enum ValType {
    Scalar,
    HeapPtr,
    SmallInt,
    HostOpaque,
    Float64,
    Bytes,
    Simd128,
    Simd256,
    Unknown,
}

// src/mssa.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdWidth {
    W128,
    W256,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdElem {
    I8,
    I32,
    I64,
    F64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdBinOpKind {
    Add,
    Sub,
    Mul,
    BitAnd,
    BitOr,
    BitXor,
    FAdd,
    FSub,
    FMul,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdReduceKind {
    Add,
    BitAnd,
    BitOr,
    BitXor,
}
```

`SsaInst` には以下のベクタ命令バリアントを追加する。

```rust
pub enum SsaInst {
    // ... 既存バリアント ...
    SimdSplat {
        dst: VReg,
        width: SimdWidth,
        elem: SimdElem,
        scalar: VReg,
    },
    SimdLoad {
        dst: VReg,
        width: SimdWidth,
        elem: SimdElem,
        base_ptr: VReg,
        index: VReg,
        header_bytes: u32,
    },
    SimdStore {
        width: SimdWidth,
        elem: SimdElem,
        base_ptr: VReg,
        index: VReg,
        header_bytes: u32,
        val: VReg,
    },
    SimdBinOp {
        dst: VReg,
        width: SimdWidth,
        elem: SimdElem,
        op: SimdBinOpKind,
        lhs: VReg,
        rhs: VReg,
    },
    SimdReduce {
        dst: VReg,
        width: SimdWidth,
        elem: SimdElem,
        op: SimdReduceKind,
        vec: VReg,
    },
    SimdExtractLane {
        dst: VReg,
        elem: SimdElem,
        vec: VReg,
        lane: u8,
    },
}
```

`verify_uniform_representation` は `Simd128` および `Simd256` がループ外部への汎用ボックス化境界やクロージャ捕捉へ漏出しないこと（ループ内で完結し、必要に応じて `SimdReduce` または `SimdExtractLane` でスカラーへ戻されること）を検査する。

## 不変条件

- I1: 任意の純粋ループに対してベクトル化を適用した Wasm、AArch64、および x86_64 の実行結果は、同一入力に対してベクトル化無効（`enable_simd = false`）のスカラー実行結果とビット単位で一致する。
- I2: 配列長 `N` が `0`、`1`、`W - 1`、`W`、および `W + 1`（`W` はレーン幅）のいずれであっても、境界チェックとスカラーエピローグにより範囲外メモリアクセスおよび要素取りこぼしが発生しない。
- I3: 入力配列と出力配列が同一領域または部分的に重複している場合、安全性ガードが実行時非重複検査でスカラーフォールバックを選択し、前方依存によるデータ破壊を起こさない。
- I4: `SmallInt`、ホストエフェクト呼び出し、`Div`、または `ExcThrow` を含むループはベクトル化対象から除外され、既存の例外と多倍長整数セマンティクスが保たれる。
- I5: 燃料計量（`MeteringMode`）有効時、ベクトルループの消費燃料はスカラーループと同等以上として計上され、有限燃料制限下で非停止や制限超過のすり抜けが起きない。
- I6: x86_64 ネイティブ出力は、`cpuid` により AVX2 非対応環境を検出した場合に安全にスカラー経路へフォールバックし、不正命令（`SIGILL`）を起こさない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空配列（要素数 `0`）のマップおよび還元ループ | 主ベクトルループを 0 回通過し、初期値または空配列を返す | I1, I2 |
| 要素数 `1` および `W - 1` の短配列 | スカラーエピローグのみが実行され、範囲外読み書きを起こさずスカラー結果と一致する | I1, I2 |
| 要素数 `W`（ちょうど収まる）の配列 | 主ベクトルループが 1 回実行され、エピローグを 0 回通過して一致する | I1, I2 |
| 要素数 `W + 1`（一つあふれる）の配列 | 主ベクトルループ 1 回とエピローグ 1 回が実行され、全要素が正しく処理される | I1, I2 |
| 同一配列へのオーバーラップコピー（`dst = src` かつ後方参照） | プレヘッダの非重複検査でスカラーフォールバックが選ばれ、元値が破壊されない | I3 |
| `Div` または `SmallInt` 演算を含むループ | ベクトル化パスが変換を拒否し、スカラー `SsaFunc` のまま正しく実行される | I4 |
| 燃料上限がループ反復数より小さい計量付き実行 | ベクトル実行時も燃料制限に到達してトラップまたはエラーを返す | I5 |
| AVX2 無効を模擬した CPUID 条件での x86_64 実行 | スカラーフォールバック経路が選ばれ、不正命令なしで正しい結果を返す | I6 |

## 受けいれ条件

- A1: `cargo test --locked --all-targets` および `cargo test --locked --all-features --all-targets` の全テストがパスし、既存テストに退行がない。
- A2: 新設する統合テスト群が I1 から I6 および境界入力表のすべてのケースを Wasm（`wasmtime`）、AArch64、および x86_64 エンコーディング検証で自動テストする。
- A3: 配列要素ごとの加算および内積相当の純粋還元ベンチマーク（要素数 `100_000` 以上）において、Wasm SIMD および実行ホストのネイティブターゲット（AArch64 NEON または x86_64 AVX2）で、`enable_simd = false` と比較して実行時間が短縮されている。

## テスト設計

実装に先立ち、統合テストファイル `tests/auto_simd_vectorization_adr0098.rs` を作成して失敗を確認した後に実装する。テスト識別子名は次のとおりとする。

- `adr0098_i1_vectorized_map_and_reduce_match_scalar_bit_exact`（整数算術、ビット演算、および `f64` 要素ごと演算で Wasm とネイティブ出力がスカラーと一致することを検証）
- `adr0098_i2_boundary_lengths_zero_one_exact_and_plus_one`（長さ `0`、`1`、`W - 1`、`W`、`W + 1` の配列で境界外アクセスなしに結果が一致することを検証）
- `adr0098_i3_overlapping_arrays_fallback_to_scalar`（部分重複または同一配列への書き込みで実行時非重複検査が働き、データが破壊されないことを検証）
- `adr0098_i4_impure_or_small_int_loops_are_not_vectorized`（`Div`、`HostCall`、`SmallInt` を含むループで `Simd*` 命令が生成されないことを検証）
- `adr0098_i5_metered_vector_loop_respects_fuel_limit`（計量有効時に燃料不足で正しくトラップし、計量消費がスカラーと整合することを検証）
- `adr0098_i6_x86_64_cpuid_guard_emits_scalar_fallback`（x86_64 バイナリに `cpuid` 検査とスカラー分岐が含まれ、AVX2 バイト列が VEX エンコーディング規則に従うことを検証）
- 手動ベンチマーク確認（A3）：実装後に配列マップおよび還元ベンチマークを `enable_simd = true` と `false` で比較計測し、結果を `docs/benchmarks/` へ記録する。

## トレードオフ

- `mSSA` へターゲット非依存の `Simd*` 命令を追加し `v0..v7` や `ymm0..ymm7` を専用スクラッチとして扱う設計は、汎用レジスタ割付器（`RegAllocPlan`）を全面改修するよりも実装が単純であり、ループ外へのベクタ値漏出を防ぐだけで安全性を保てる。一方で、レジスタ圧が高い複雑な多重計算ではスピルが増える可能性があるため、スピルが避けられないループはベクトル化対象外とする。
- 実行時エイリアス検査（`LoopVersioning` 相当）を「異なる可変配列が重複し得る場合」にのみ限定して挿入する設計は、不変配列中心の純粋コードで分岐をゼロに保ちつつ、可変配列の安全性を損なわない利点がある。その反面、重複し得る 2 つの可変配列を扱うループではコードサイズが約 2 倍に増える。
- Wasm SIMD は 128 ビット固定、x86_64 は AVX2 の 256 ビット（非対応時はスカラー）と割り切ることで、SSE4.2 向けの中間 128 ビットバックエンド維持コストを省く。

## 参考文献

- [ロードマップ](../roadmap.md)
- [ADR 0018: 外部ホストエフェクト・燃料計量・埋め込みライブラリ ABI](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0027: 実行時ディスパッチ・分岐コード生成・Wasm アロケータ・CLI ダンプ抑止による高速化](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)
- [LLVM の最適化手法と純粋性と可変性制限による高速化の調査](../research/llvm-optimizations-and-purity.md)
- [LLVM 最適化パスの取捨選択と mimoid 特化最適化設計](../research/optimization-techniques-and-llvm-triage.md)
- [LLVM IR の要素のうち mimoid で不要なものの整理](../research/llvm-ir-unneeded-elements.md)
- WebAssembly Fixed-Width SIMD Specification: <https://webassembly.github.io/spec/core/appendix/index-instructions.html>
- ARM Architecture Reference Manual for A-profile architecture (NEON / Advanced SIMD): <https://developer.arm.com/documentation/>
- Intel 64 and IA-32 Architectures Software Developer's Manual (AVX2 / VEX Encoding): <https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html>
