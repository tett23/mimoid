# ADR 0149: `mSSA` の HLIR と LLIR への分割、型推論統合、タグ付き即値最適化、および高速 RC パス

Status: superseded-pending [{"part":"「5. インライン RC 高速パス」のうち、`HeapPtr` の `Drop` で即値の検査を省く部分。例外で戻った呼び出しの結果には、省かない","by":["docs/adr/0218-check-the-tag-of-unwound-results.md"],"kind":"supplement"},{"part":"`Dup` と `Drop` の高速な経路が、`rc <= 0` を不滅か解放済みとして読み飛ばすこと","by":["docs/adr/0209-reclaim-cyclic-lazy-values.md"],"kind":"replace"}]

## 文脈

現行の `mSSA`（`crates/mimoid-ir/src/mssa.rs`）は、高レベルの意味解析と低レベルの表現降下を一つの `SsaInst` 列挙型（48 バリアント）と逆転したパス順序に混在させている。
この構造的破綻の結果、`2026-12-19` の監査計測では `peghs_direct` の全 `558,217` 仮想レジスタのうち `295,182` 個（`52.9%`）が `ValType::Unknown` のまま残り、`BoxInt` が `89,508` 件（`UnboxInt` `1,067` 件に対し `83.9:1`）も発行された。
同じ計測で実行時プロファイルの leaf サンプルでは、`__mimoid_drop`、`__mimoid_alloc_uninit`、`__mimoid_dup`、`_mimoid_free_cell` などのランタイム処理が `micro_sample` の `77.47%`、`peghs_direct` の `62.71%` を占め、`local_allocs` は `micro = 4`、`peghs_direct = 22`、`rc_scalar_skipped` は `0` にとどまった。

これらが同時に起きる原因は、`mSSA` の抽象境界とフェーズ順序にある。
第一に、`insert_shared_dups` と `analyze_uniqueness_and_branchless_reuse` が `infer_vreg_types` と `insert_uniform_boxing` より前に走り、さらに `compact_cfg` と `analyze_local_allocs` がパイプライン末尾に追いやられている。
第二に、`analyze_closed_ctor_fields_per_fn` が型推論と箱入れの 2 箇所で重複実行され、構築時に収集済みの `_alloc_ctor_fields` が破棄されている。
第三に、`stats.rc_scalar_skipped` の集計位置が `insert_perceus_rc` の前であるため実態を記録できず、`Force` や `LoadField` や `ApplyClosure` が過度に `ValType::Unknown` を生んでいる。
第四に、一様な表現（`ADR 0018`、`ADR 0053`、`ADR 0067`）の上で `BoxInt` が毎回 24 バイト確保のフォールバック分岐を出し、すべての `Dup` と `Drop` が関数呼び出し経由でポインタ範囲とアラインを検査している。
第五に、`compute_escaped_vregs_into` がループ逆辺の判定にブロック番号比較 `*target <= bb.id` を用い、さらに非逃避 `AllocThunk` を一律に逃避扱いしている。

本 ADR は、`mSSA` を高レベル型付き SSA（HLIR）と低レベル表現 SSA（LLIR）の 2 層へ分割してフェーズ順序を是正し、型推論と構築子レイアウト解析を統合したうえで、タグ付き即値最適化、RC 高速パスのインライン展開、および支配木に基づくエスケープ解析を定める。
なお、単一セルサンク化は [ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md)、所有権と再利用の統合は [ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md)、関数間例外解析は [ADR 0147](0147-interprocedural-may-throw-exception-analysis.md)、モジュール分割は [ADR 0150](0150-ir-module-decomposition-shared-analysis-and-frontend-ast.md) がそれぞれ担う。

## 調査した事項

現行コードベース（`62d0330`）の `crates/mimoid-ir/src/mssa.rs`、`crates/mimoid-ir/src/builtins.rs`、`crates/mimoid-ir/src/options.rs`、`crates/mimoid-native/src/aarch64.rs`、`crates/mimoid-wasm/src/wasm.rs`、および `src/lib.rs` を調べ、次の一次事実を確認した。

### 現行 `mSSA` の命令集合とフェーズ順序

`crates/mimoid-ir/src/mssa.rs:110-357` の `SsaInst` は合計 `48` バリアントを持ち、高レベル構築命令（`AllocCon`、`AllocThunk`、`Force`、`Call`、`MakeClosure`、`ApplyClosure`）と低レベル表現命令（`BoxInt`、`BoxF64`、`UnboxInt`、`UnboxF64`、`DecodeBits`、`Dup`、`Drop`、`DropReuse`、`AllocReuse`、`MakeBounceClosure`、`ApplyBounce`、`ExcCheck`、`MakeImmortal`）が混在している。

パイプラインの順序は `crates/mimoid-ir/src/mssa.rs:609-629` と `src/lib.rs:378-453` に分散しており、依存の向きが逆転している。
具体的には、`mssa.rs:611` で `insert_shared_dups` が実行され、次に `mssa.rs:616` で `analyze_uniqueness_and_branchless_reuse` が実行され、その後に `mssa.rs:620` で `infer_vreg_types`、`:621` で `insert_uniform_boxing`、`:623` で `insert_perceus_rc` が走る。
さらに `src/lib.rs:432` の `lower_trampolines` の後で `src/lib.rs:446` が `analyze_local_allocs` を呼び、同関数は `mssa.rs:425` の `lower_to_ssa` 内にも別経路として重複している。
`compact_cfg`（`mssa/cfg.rs:15-19`、`src/lib.rs:378-380`）は、これらすべての解析と変換が終わった後、コード生成直前にのみ実行される。

### `analyze_closed_ctor_fields_per_fn` 重複と `Unknown` 膨張

`crates/mimoid-ir/src/mssa.rs:6444-6448`（`infer_vreg_types_impl` 内）は `analyze_closed_ctor_fields_per_fn(program)` を呼び出し、直後の `crates/mimoid-ir/src/mssa.rs:7235`（`insert_uniform_boxing` 内）が同一関数を 2 回目呼び出す。
この際、`lower_func` が生成した `alloc_ctor_fields`（`mssa.rs:532, 562, 599`）は `mssa.rs:7232` で `_alloc_ctor_fields` として無視されている。

また、`peghs_direct` で `ValType::Unknown` が `295,182 / 558,217`（`52.9%`）に達する主因を `infer_func_vreg_types`（`mssa.rs:6835-6933`）で確認した。
第一に、`SsaInst::Force`（`:6843-6850`）は `src` が `HeapPtr`（`AllocThunk` の型は `:6839-6841` で `HeapPtr` になる）である場合、サンク本体の戻り型を参照せず一律 `ValType::Unknown` を推論する。
第二に、`SsaInst::LoadField`（`:6867-6884`）は `ClosedCtorFieldKind::RawScalar` のみを `Scalar` とし、残りをすべて `ValType::Unknown` に丸める。
第三に、`SsaInst::ApplyClosure`（`:6913-6915`）はクロージャ元が既知でも一律 `ValType::Unknown` を返す。
第四に、`SsaInst::BoxInt` と `BoxF64`（`:6885-6887`）が `dst` を `ValType::Unknown` に設定する。

### `stats.rc_scalar_skipped` と一様表現の実態

`stats.rc_scalar_skipped` を加算する箇所は、リポジトリ全体で `crates/mimoid-ir/src/mssa.rs:6633-6636`（`infer_vreg_types_impl` 内）の一箇所のみである。
ここは `insert_shared_dups` が先に入れた `Dup` や `Drop` を事後削除する数だけを数えており、実際の Perceus RC 挿入本体である `insert_perceus_rc_in_func`（`mssa.rs:8544-8780`）は `is_tracked`（`:8577-8579`）で非 RC 型をスキップする際に `rc_scalar_skipped` を一切更新しない。

また、一様表現に関する既存契約は次のとおりである。
[ADR 0018](0018-host-effects-metering-and-embed-abi.md)（`I7`）は、`ExactInt`（`ValType::SmallInt`）を最下位ビット `1` の 63 ビット符号付き即値 `(n << 1) | 1` と 8 バイト境界整合の `TAG_BIGINT` ヒープオブジェクト（最下位ビット `0`）のハイブリッド表現と定めた。
[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) と [ADR 0067](0067-uniform-value-comparisons-and-exactint-ops.md) は、一様な位置（`Unknown`、`HeapPtr`、`SmallInt`、`HostOpaque`）に対して 63 ビット整数即値 `(n << 1) | 1` と `TAG_BOXED_I64`（24 バイト）および `TAG_BOXED_F64`（24 バイト）を導入し、通常の比較演算には `DecodeBits` を挿入すると定めた。

現行の `crates/mimoid-ir/src/mssa.rs:7062-7086`（`ensure_uniform_vreg`）は、`ValType::Scalar` が一様な位置へ渡るたびに `SsaInst::BoxInt` を発行する。
`crates/mimoid-native/src/aarch64.rs:6566-6603` と `crates/mimoid-wasm/src/wasm.rs:7588-7657` の `BoxInt` 生成コードは、定数 `ConstInt` に対しても実行時範囲検査 `(n << 1) >> 1 == n` と 24 バイト確保（`__mimoid_alloc(24)`）の遅い分岐を毎回出力する。
さらに、`aarch64.rs:6604-6630` と `wasm.rs:7658-7703` の `BoxF64` は常に 24 バイトの `TAG_BOXED_F64` をヒープ確保する。

### 非インライン RC 呼出とエスケープ解析の欠陥

`crates/mimoid-native/src/aarch64.rs:6041-6066` の `SsaInst::Dup` と `SsaInst::Drop` は、`vreg_types` が `may_be_heap_ptr()`（`crates/mimoid-ir/src/builtins.rs:19-24`、`Unknown` を含む）を返す限り毎回 `bl __mimoid_dup` と `bl __mimoid_drop` を呼び出す。
呼び出し先の `aarch64.rs:1468-1537` は、毎回 `x0 <= 0xFFF` 判定と `(x0 & 7) != 0` 判定と `rc <= 0` 判定と `rc == i32::MAX` 判定を関数呼び出しコスト付きで実行する。
一方、`crates/mimoid-ir/src/options.rs:255` の `CompileOptions::concurrency` の既定値は `ConcurrencyMode::SingleThread` であり、既定では原子命令（`ldaxrw`/`stlxrw`）は使われない。
Wasm 側も `crates/mimoid-wasm/src/wasm.rs:6974-6999` が毎回 `$rt_dup` と `$rt_drop`（`wasm.rs:1530-1620`）を呼び出している。

最後に、`crates/mimoid-ir/src/mssa.rs:9653-9678` の `compute_escaped_vregs_into` は、`SsaTerm::Br` と `CondBr` で `*target <= bb.id` を満たす遷移先の引数をすべて逃避扱いする。
加えて `mssa.rs:9732-9734` は `SsaInst::AllocThunk { closure, .. }` に対して無条件に `escaped_out.insert(*closure)` を実行しており、後続の逆向き伝播（`:9787-9841`）も `AllocThunk` の `dst` が非逃避の場合を区別していない。

## 実装すること

### 1. `mSSA` の HLIR と LLIR への 2 層分割とパス順是正

`crates/mimoid-ir/src/mssa.rs` の 48 バリアントを、抽象レベルに応じて **HLIR**（高レベル型付き SSA）と **LLIR**（低レベル表現 SSA）の二つの IR 型と明確な変換境界へ分割する。
パイプラインは次の順序で実行し、`src/lib.rs` の `compile_core_program_with_profile` と `mssa::lower_to_ssa` の経路差（`analyze_local_allocs` の二重配置など）を解消する。

```mermaid
flowchart TD
    C["CoreProgram (mCore)"] --> H1["HLIR 生成 (HlirProgram)\n高レベル命令のみ / alloc_ctor_fields 保持"]
    H1 --> H2["HLIR 1. compact_cfg\n到達不能除去とブロック結合を最初に実施"]
    H2 --> H3["HLIR 2. 関数内最適化\nif_convert / licm / cse / reassociate / DCE / SIMD"]
    H3 --> H4["HLIR 3. 例外解析 (ADR 0147)\n関数間 may_throw に基づく例外境界設定"]
    H4 --> H5["HLIR 4. 型推論と単一 closed ctor 解析\nalloc_ctor_fields 活用および Thunk/LoadField/Closure 精密化"]
    H5 --> H6["HLIR 5. エスケープと所有権および一意性 (ADR 0146)\nRPO と支配木ループ解析および借用と再利用候補確定"]
    H6 --> L1["HLIR -> LLIR 降下\nタグ付き即値、明示的 Box/Unbox、および単一セルサンク (ADR 0145)"]
    L1 --> L2["LLIR 1. Perceus RC + 再利用確定\nDup/Drop/DropReuse/AllocReuse 挿入 + rc_scalar_skipped 集計"]
    L2 --> L3["LLIR 2. トランポリン + 統一 local_allocs + 最終 compact_cfg"]
    L3 --> BG["Native / Wasm コード生成\nインライン RC 高速パスとエスケープアダプタ"]
```

- **HLIR（`HlirProgram` / `HlirFunc` / `HlirInst`）**: 定数、演算（`UnOp`、`BinOp`、`TriOp`、`Bytes*`、`Simd*`）、構築と参照（`AllocCon`、`LoadTag`、`LoadField`、`StoreField`）、高レベル遅延（`AllocThunk`、`Force`）、呼出とクロージャ（`Call`、`MakeClosure`、`ApplyClosure`、`Builtin`、`HostCall`）、制御とデータ（`Select`、`Copy`）、および例外（`ExcThrow`、`ExcCheck`、`ExcTake`）のみを持つ。
  `Dup`、`Drop`、`DropReuse`、`AllocReuse`、`BoxInt`、`BoxF64`、`UnboxInt`、`UnboxF64`、`DecodeBits`、`MakeBounceClosure`、`ClosureFlags`、`ApplyClosureStep`、`ApplyBounce`、`MakeImmortal` は HLIR に含めない。
- **LLIR（`LlirProgram` / `LlirFunc` / `LlirInst`）**: HLIR の非末尾および低レベル表現から降下し、即値タグ付け（`TagImm63`）と明示的箱入れ（`BoxInt`、`BoxF64`、`UnboxInt`、`UnboxF64`、`DecodeBits`）、単一セルサンク表現（`ADR 0145`）、Perceus RC（`Dup`、`Drop`、`DropReuse`、`AllocReuse`、`MakeImmortal`）、トランポリン命令（`MakeBounceClosure`、`ClosureFlags`、`ApplyClosureStep`、`ApplyBounce`）、および局所確保フラグ（`is_local`）を担う。
  トランポリン降下後の `analyze_local_allocs` は LLIR の単一箇所でのみ実行し、重複呼び出しを廃止する。

### 2. `analyze_closed_ctor_fields_per_fn` 重複廃止と `alloc_ctor_fields` 活用

`infer_vreg_types`（HLIR フェーズ 4）内で `analyze_closed_ctor_fields_per_fn` を 1 回だけ実行し、その戻り値である関数別構築子フィールドレイアウト `Vec<CtorFieldLayoutMap>` を `HlirTypeAnalysis` に保持して後続の表現降下（HLIR から LLIR）へそのまま渡す。
これにより、`mssa.rs:7235` の 2 回目実行を削除する。

さらに、`Core -> HLIR` 降下時に収集した `alloc_ctor_fields`（旧 `_alloc_ctor_fields`、`mssa.rs:7232`）を破棄せず、`analyze_closed_ctor_fields` および `infer_func_vreg_types` の初期シードとして使う。
各構築子タグのフィールドごとに、`RawScalar` だけでなく `ValType::HeapPtr`、`ValType::Float64`、`ValType::SmallInt`、`ValType::HostOpaque`、および `ValType::Bytes` を区別できる `ClosedCtorFieldKind::Exact(ValType)` へ拡張し、未知型との合流時のみ `Uniform`（`Unknown`）へ落とす。

### 3. `stats.rc_scalar_skipped` の正確な集計と `ValType::Unknown` 最小化

`stats.rc_scalar_skipped` は LLIR の `insert_perceus_rc_in_func` 内で更新する。
具体的には、エントリ引数、ブロック引数、命令の消費引数、および生存終了時の `Drop` 候補について、`!is_rc_managed_type(ty)`（`Scalar`、`Float64`、`Simd128`、`Simd256`、または静的タグ付き 63 ビット即値 `TaggedImm63`）により RC 命令発行をスキップした回数を加算し、`infer_vreg_types` 側の空振り集計（`mssa.rs:6635`）を置き換える。

あわせて、`peghs_direct` で `52.9%` を占める `ValType::Unknown` を削減するため、HLIR 型推論（旧 `infer_func_vreg_types`）を次の 4 点で精密化する。

1. **`Force` 戻り型の伝播**: `AllocThunk`（および `ADR 0145` の単一セルサンク）が指すサンク関数または元の式の `ValType` をサンク識別子表に保持し、`Force { dst, src }` で `src` の発生元が追跡できる場合はその戻り型（例: `HeapPtr`、`Scalar`、`Float64`）を `dst` に設定する。
2. **`LoadField` の精密型伝播**: 上記の `ClosedCtorFieldKind::Exact(ValType)` を参照し、`RawScalar` 以外の `HeapPtr` や `Float64` や `SmallInt` を `Unknown` に潰さず復元する。
3. **`ApplyClosure` 戻り型の伝播**: `MakeClosure` から単一または同一戻り型集合へ到達可能な `ApplyClosure` に対し、呼び出し先関数の `ret_type` 結合結果を伝播する。
4. **内部関数引数への型伝播拡大**: 非公開関数への直接 `Call`/`TailCall` に加え、ローカルに閉じたクロージャ（呼び出し箇所がすべて同一モジュール内で静的に把握できる関数）にも引数と戻り値の型結合を適用する。

### 4. タグ付き即値最適化と `ADR 0018` / `ADR 0053` / `ADR 0067` との整合

一様表現の `BoxInt` 過多（`89,508` 対 `UnboxInt 1,067`）を解消するにあたり、63 ビット LSB-1 タグ付き即値方式と NaN ボクシング方式を既存 ADR 契約と照合して評価した。
NaN ボクシングは 64 ビット浮動小数点数を非ボックス化できる反面、即値整数が 32 から 48 ビットへ縮小するため `ADR 0018 I7` の 63 ビット `SmallInt` 表現および `ADR 0067` の `ExactIsSmall` / `ExactSmallVal` / `ExactFromSmall` と衝突し、さらに全ヒープポインタ参照前に 48 ビットマスク（かつ 52/57 ビット空間やポインタ認証との干渉回避）を要求する。

これに対し、本 ADR では **`ADR 0018`、`ADR 0053`、および `ADR 0067` が定めた 63 ビット LSB-1 タグ付き即値 `(n << 1) | 1` と 8 バイト境界整合ポインタ（LSB `0`）の契約を維持**し、以下の LLIR 最適化によって不要な `BoxInt` とヒープ確保分岐を排除する。

1. **`TaggedImm63` 型の導入と静的即値化**: `ValType`（または LLIR 値表現タグ）に、一様位置と互換かつ常に LSB-1 の 63 ビット即値であることを表す `TaggedImm63`（非 RC 対象、`is_rc_managed_type == false`）を導入する。
2. **定数および狭範囲 `BoxInt` の `TagImm63` 昇格**: HLIR から LLIR への降下時に、`BoxInt` の入力が 63 ビット範囲に収まる定数 `ConstInt(c)`（`(c << 1) >> 1 == c`）であれば `ConstTaggedInt(((c << 1) | 1))`（1 命令）へ畳み込み、入力が 63 ビット以内と静的に判明した整数（`Bool`、文字比較結果、ビットマスク結果、小さいループ指標など）であれば分岐と `__mimoid_alloc(24)` フォールバックを持たない `TagImm63 { dst, src }`（`(src << 1) | 1`）へ降下する。
3. **範囲不明 64 ビット整数と `Float64` の境界限定**: 真に 64 ビット全幅をとり得る `Scalar` が `Unknown` 位置へ渡るときだけ従来の `BoxInt`（`TAG_BOXED_I64` フォールバック付き）を発行し、すでに `TaggedImm63` である値が `Unknown` 位置へ合流するときは再度の `BoxInt` を入れない。
   同様に、`TaggedImm63` から `Scalar` への取り出しは分岐なしの `UntagImm63`（算術右シフト 1 ビット）へ降下する。

### 5. インライン RC 高速パス（`rc == 1` および即値タグ検査）

`CompileOptions::concurrency == ConcurrencyMode::SingleThread`（`crates/mimoid-ir/src/options.rs:255` の既定値）のネイティブ AArch64（および将来対応の x86_64）コード生成で、`aarch64.rs:6041-6066` の無条件 `bl __mimoid_dup` / `bl __mimoid_drop` 呼び出しを次のインライン高速パスへ置き換える。
Wasm（`wasm.rs:6974-6999`）でも、`Unknown` 値に対する `(src & 1) != 0` 即値スキップを呼出側にインライン展開する（`wasm.rs:1530-1620` の共通本体はフォールバックと再帰解放に使用する）。

- **AArch64 `Dup` 高速パス（`SingleThread`）**: `ValType::Unknown` など即値混在の可能性がある場合は `tbnz rs, #0, done`（LSB `1` 即値を 1 命令でスキップ）と `cmp rs, #0xFFF; b.le done` を展開し、`ValType::HeapPtr` のように非即値ヒープポインタと判明している場合は即値検査自体を省く。
  続いて `[rs]` から 32 ビット `rc` を読み、`rc <= 0`（不滅および解放済み）または `rc == i32::MAX` ならスキップし、それ以外は `rc + 1` をその場で書き戻して関数呼び出しを発生させない。
- **AArch64 `Drop` 高速パス（`SingleThread`）**: 同様に既知 `HeapPtr` では即値検査を省き、`Unknown` では `tbnz rs, #0, done` と `<= 0xFFF` を検査したうえで `[rs]` の `rc` を読む。
  `rc > 1` かつ `rc != i32::MAX` であれば、関数呼び出しを行わずその場で `rc - 1` を書き戻す。
  `rc == 1` の場合だけ `__mimoid_drop_free`（または既存 `__mimoid_drop` の解放分岐）を末尾または通常呼び出しし、セル解放と子要素の再帰解放を実行する。
- **`MultiThread` モード**: `ConcurrencyMode::MultiThread` 時は従来どおり原子 CAS を含む `__mimoid_dup` / `__mimoid_drop` 呼び出しを維持する。

### 6. `compute_escaped_vregs_into` の RPO と支配木化および `AllocThunk` 扱い修正

`crates/mimoid-ir/src/mssa.rs:9653-9678` の `compute_escaped_vregs_into` における `*target <= bb.id` 比較を撤廃する。
代わりに HLIR で構築する逆ポストオーダー（RPO）と支配木（`dominates(target, bb)`）を用いて構造的なループバックエッジのみを検出し、さらにループ内で確保されてループ外および次反復へ生存しない値は非逃避のまま `is_local = true` を許可する。

あわせて、`crates/mimoid-ir/src/mssa.rs:9732-9734` の `SsaInst::AllocThunk { closure, .. } => escaped_out.insert(*closure);` を削除し、逆向き伝播ループ（`:9787-9841` 相当）の中で `if escaped_out.contains(*dst) { escaped_out.insert(*closure); }` とする。
これにより、関数内で閉じて強制され外部へ逃げない `AllocThunk`（および [ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md) の単一セルサンク）が局所確保（スタック割り当てまたはスカラ置換）の対象になれるようにする。

## 実装しないこと

- NaN ボクシングへの ABI 全面切り替え、および `ADR 0018 I7` の `SmallInt`（63 ビット即値 + `TAG_BIGINT`）と `ADR 0067` の `DecodeBits` 契約の変更。
- `TAG_BOXED_F64`（24 バイトヒープ確保）の 62 ビット浮動小数点圧縮などによる精度削減。
- Wasm32 における全 `Drop` 解放ループ（再帰解放ループ）の呼出側への全展開（`rc > 1` デクリメントと即値スキップ以外の解放本体は `$rt_drop` に残す）。
- `mssa.rs` の物理ファイル分割そのもの（本 ADR で HLIR と LLIR の論理境界と型を定義し、物理ディレクトリ分割は [ADR 0150](0150-ir-module-decomposition-shared-analysis-and-frontend-ast.md) と連携する）。

## 型とデータ構造

`crates/mimoid-ir/src/builtins.rs` の `ValType` および HLIR と LLIR の主要定義を次のように整理する。

```rust
// crates/mimoid-ir/src/builtins.rs (LLIR 表現詳細化)
pub enum ValType {
    Scalar,
    HeapPtr,
    SmallInt,
    TaggedImm63, // LSB=1 の 63 ビット即値のみ（RC 対象外かつ一様位置と互換）
    HostOpaque,
    Float64,
    Bytes,
    Simd128,
    Simd256,
    Unknown,
}

// HLIR: 高レベル型付き SSA (crates/mimoid-ir/src/mssa.rs / hlir)
pub enum HlirInst {
    ConstInt { dst: VReg, val: i64 },
    ConstBool { dst: VReg, val: bool },
    ConstStr { dst: VReg, text: String },
    HostOpaqueLit { dst: VReg, type_tag: String, handle: u64 },
    BigIntLit { dst: VReg, neg: bool, words: Vec<u64> },
    ConstFloat { dst: VReg, bits: u64 },
    UnOp { dst: VReg, op: PrimOp, arg: VReg },
    BinOp { dst: VReg, op: PrimOp, lhs: VReg, rhs: VReg },
    TriOp { dst: VReg, op: PrimOp, arg0: VReg, arg1: VReg, arg2: VReg },
    BytesCopy { dst: VReg, dst_bytes: VReg, dst_off: VReg, src_bytes: VReg, src_off: VReg, len: VReg },
    BytesFill { dst: VReg, dst_bytes: VReg, off: VReg, len: VReg, byte_val: VReg },
    Select { dst: VReg, cond: VReg, then_val: VReg, else_val: VReg },
    AllocCon { dst: VReg, tag: u32, fields: Vec<VReg> },
    LoadTag { dst: VReg, src: VReg },
    LoadField { dst: VReg, src: VReg, index: usize },
    StoreField { obj: VReg, byte_offset: usize, val: VReg },
    AllocThunk { dst: VReg, func: String, captures: Vec<VReg>, result_traced: bool },
    Force { dst: VReg, src: VReg },
    ExcThrow { val: VReg },
    ExcCheck { dst: VReg },
    ExcTake { dst: VReg },
    Call { dst: VReg, func: String, args: Vec<VReg> },
    MakeClosure { dst: VReg, func: String, captures: Vec<VReg> },
    ApplyClosure { dst: VReg, closure: VReg, args: Vec<VReg> },
    Builtin { dst: VReg, name: String, args: Vec<VReg> },
    HostCall {
        dst: VReg, eff: Option<String>, op: String,
        import_module: Option<String>, import_name: Option<String>,
        args: Vec<VReg>, arg_types: Vec<ValType>, ret_type: ValType,
        purity: Purity, metered: bool,
    },
    Copy { dst: VReg, src: VReg },
    SimdSplat { dst: VReg, width: SimdWidth, elem: SimdElem, scalar: VReg },
    SimdIota { dst: VReg, width: SimdWidth, elem: SimdElem },
    SimdLoad { dst: VReg, width: SimdWidth, elem: SimdElem, base_ptr: VReg, index: VReg, header_bytes: u32 },
    SimdStore { width: SimdWidth, elem: SimdElem, base_ptr: VReg, index: VReg, header_bytes: u32, val: VReg },
    SimdBinOp { dst: VReg, width: SimdWidth, elem: SimdElem, op: SimdBinOpKind, lhs: VReg, rhs: VReg },
    SimdReduce { dst: VReg, width: SimdWidth, elem: SimdElem, op: SimdReduceKind, vec: VReg },
    SimdExtractLane { dst: VReg, elem: SimdElem, vec: VReg, lane: u8 },
}

pub enum ClosedCtorFieldKind {
    Exact(ValType),
    Uniform,
}
```

`LlirInst` は既存の低レベル命令に加え、分岐なし即値タグ操作 `ConstTaggedInt { dst, raw_bits }`、`TagImm63 { dst, src }`、および `UntagImm63 { dst, src }` を持つ。
`TaggedImm63` に対して `ValType::may_be_heap_ptr()` と `ValType::trace_in_ptr_mask()` はいずれも `false` を返し、`is_rc_managed_type` も `false` を返す。

## 不変条件

- I1: HLIR の命令列には `Dup`、`Drop`、`DropReuse`、`AllocReuse`、`BoxInt`、`BoxF64`、`UnboxInt`、`UnboxF64`、`DecodeBits`、およびトランポリン命令が含まれず、`compact_cfg` 完了後に型推論と所有権解析が実行される。
- I2: 一つのコンパイル呼び出しにおいて `analyze_closed_ctor_fields_per_fn` は高々 1 回しか実行されず、`alloc_ctor_fields` の型情報は `LoadField` の型推論へ引き継がれる。
- I3: `ValType::Scalar`、`ValType::Float64`、`ValType::TaggedImm63`、`ValType::Simd128`、または `ValType::Simd256` の値が `insert_perceus_rc` で RC 命令発行を免除されるとき、`Dup` および `Drop` が生成されず、免除件数が `stats.rc_scalar_skipped` に正確に反映される。
- I4: `TaggedImm63` と `TagImm63` を含む一様位置の値は常に `(n << 1) | 1` であり、`ADR 0018 I7`、`ADR 0053`、および `ADR 0067` の即値とポインタの判別規則ならびに `verify_uniform_representation` を満たす。
- I5: AArch64（`ConcurrencyMode::SingleThread`）のインライン RC 高速パスは、共有オブジェクト（`rc > 1` かつ `rc != i32::MAX`）、一意オブジェクト（`rc == 1`）、不滅オブジェクト（`rc == i32::MAX`）、およびタグ付き即値（LSB `1` または `<= 0xFFF`）のすべてについて、`__mimoid_dup` / `__mimoid_drop` の関数呼び出し版と同一の最終参照カウントおよび解放結果を生む。
- I6: `compute_escaped_vregs_into` はブロック番号の大小ではなく支配木上のループバックエッジのみでループ持ち越し逃避を判定し、外部へ流出しない `AllocThunk`（およびそのクロージャ）を逃避扱いしない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 到達不能ブロックと転送ブロックを含む HLIR 関数 | `compact_cfg` が型推論前にそれらを除去し、HLIR に低レベル RC や Box 命令が現れない | I1 |
| `MakeCon` フィールドに `HeapPtr` と `Scalar` を持つ閉じた構築子 | `analyze_closed_ctor_fields_per_fn` が 1 回だけ呼ばれ、`LoadField` がそれぞれの型を復元する | I2 |
| `Scalar`、`TaggedImm63`、`Float64` のみのループ関数 | `Dup` と `Drop` が 0 件であり、`stats.rc_scalar_skipped > 0` が記録される | I3 |
| 63 ビット定数 `42` と 64 ビット境界値 `i64::MAX` を多相 `Cons` へ渡す | `42` は `ConstTaggedInt` / `TagImm63` になりヒープ確保せず、`i64::MAX` のみ `TAG_BOXED_I64` で保持されて `ADR 0067` 等価比較が一致する | I4 |
| `rc = 1`、`rc = 2`、`rc = i32::MAX`、および `(42 << 1) | 1` に対する AArch64 `Dup` / `Drop` | `rc = 2` はインラインで増減し、`rc = 1` の `Drop` のみ解放経路に入り、即値と不滅値は無変更で抜ける | I5 |
| ループ内ブロック ID が入口より小さい非ループ合流と、関数内で閉じて `Force` される `AllocThunk` | 非ループ合流の `AllocCon` や非逃避 `AllocThunk` が不当に逃避扱いされない | I6 |

## 受けいれ条件

- A1: `crates/mimoid-ir` の `mssa` に HLIR と LLIR の型分離、再配列されたパイプライン、`analyze_closed_ctor_fields_per_fn` の 1 回化、`alloc_ctor_fields` 活用、`stats.rc_scalar_skipped` 修正、`TaggedImm63` と `TagImm63`、および RPO と支配木ベースのエスケープ解析を実装する。
- A2: `crates/mimoid-native/src/aarch64.rs`（および `crates/mimoid-wasm/src/wasm.rs` の即値ガード）に `SingleThread` インライン RC 高速パスを実装し、`MultiThread` モードおよび既存の `ADR 0018` / `ADR 0053` / `ADR 0067` テストが全件通過する。
- A3: `I1` から `I6` を検証する単体および結合テスト（`adr0149_i1_*` から `adr0149_i6_*`）が `cargo test --workspace` で通過する。
- A4: `peghs_direct` と `micro` を再計測し、`Unknown` VReg 比率の大幅低下、`BoxInt` 命令数およびヒープ確保の削減、`rc_scalar_skipped > 0`、`local_allocs` 増加、および `__mimoid_dup` / `__mimoid_drop` 実行時サンプル比率の減少を `docs/benchmarks/` へ記録し、`docs/specifications.md` を更新する。

## テスト設計

`crates/mimoid-ir/tests/adr0149.rs` および `crates/mimoid-native/tests/adr0149.rs` を追加し、以下の識別子名で各不変条件を検証する。

- `adr0149_i1_hlir_llir_boundary_and_phase_order`: HLIR 生成直後に `compact_cfg` が実行され、HLIR 命令に低レベル RC や箱入れ命令が含まれないこと、ならびに `analyze_local_allocs` がトランポリン後に 1 回だけ実行されることを検証する。
- `adr0149_i2_single_closed_ctor_analysis_and_alloc_ctor_fields_seed`: 閉じた構築子レイアウト解析の実行回数が 1 回であり、`alloc_ctor_fields` 経由で `HeapPtr` と `Float64` と `Scalar` の各 `LoadField` 型が復元されることを検証する。
- `adr0149_i3_rc_scalar_skipped_counts_non_rc_and_reduces_unknown`: スカラー、`TaggedImm63`、および `Float64` の値ならびに `Force`/`LoadField`/`ApplyClosure` を含むプログラムで `stats.rc_scalar_skipped > 0` が計上され、`Unknown` VReg 数が減少することを検証する。
- `adr0149_i4_tagged_imm63_avoids_boxed_i64_alloc_and_preserves_adr0067`: `ConstInt(42)` や 63 ビット境界値と `i64::MAX` を混在させた多相リストおよび `DecodeBits` 比較を Wasm とネイティブで実行し、前者がヒープ確保なしで動作し後者が `TAG_BOXED_I64` で正しく比較されることを検証する。
- `adr0149_i5_aarch64_inline_rc_fastpath_matches_runtime_semantics`: AArch64（`SingleThread` と `MultiThread` 双方）で `rc = 1`、`rc > 1`、`rc = i32::MAX`、およびタグ付き即値の `Dup`/`Drop` を実行し、リークおよび誤解放がないことと関数呼び出し回数の削減を確認する。
- `adr0149_i6_escape_analysis_uses_dominator_loops_and_allows_local_thunk`: ブロック ID が逆順の非ループ CFG 合流と関数内で完結する `AllocThunk` が、それぞれ `is_local` 候補として残る一方、真の支配木バックエッジ越しに生存する割り当ては確実に逃避扱いされることを検証する。

## トレードオフ

NaN ボクシングを採らず 63 ビット LSB-1 タグ付き即値を維持する判断は、任意の `Float64` が `Unknown` 位置へ漏れた場合に引き続き 24 バイトの `TAG_BOXED_F64` ヒープ確保を残す。
しかし、NaN ボクシングでは 63 ビット `SmallInt`（`ADR 0018 I7`）が壊れて `ExactInt` の高速パスが失われるほか、すべてのヒープポインタ参照でタグマスクが必要になる。
HLIR で `Unknown` 比率（現在 `52.9%`）を下げて型付き `Float64` 経路を保ちつつ、整数境界のみ `TaggedImm63` で無分岐化する方が、既存 ABI 互換性と実行速度の双方で優れる。

AArch64 での RC 高速パスインライン展開は、各 `Dup` / `Drop` 地点に数命令の分岐を展開するため、コードサイズがわずかに増加する可能性がある。
ただし、`micro` と `peghs_direct` の計測では `Dup` と `Drop` の合計サンプルが約 `28%` から `32%` を占めており、さらに `Unknown` 削減、`TaggedImm63` 化、および所有権統合（[ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md)）によって `Dup`/`Drop` の発行点数自体が大幅に減るため、呼出先への分岐と範囲検査を除く効果の方がコードサイズ増を上回る。

なお、本 ADR に記載する実行時 CPU とメモリ削減効果の定量的見込みは現時点では未計測の推定であり、実測は受けいれ条件 `A4` のベンチマーク記録で確定する。

## 参考文献

- [2026-12-19 IR監査報告](../research/2026-12-19-ir-architecture-and-hotspot-audit.md)
- [ADR 0018: 外部ホストエフェクト境界、決定論的燃料計量、ライブラリ組み込み ABI、および多倍長整数と有理数の接続方針](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0053: 型の分からない位置の値を一様な表現にして、整数をポインタと取り違えない](0053-uniform-representation-for-values-in-untyped-positions.md)
- [ADR 0067: 一様な値の比較は中身のビット列で行い、ExactInt の表現操作を SmallInt に揃える](0067-uniform-value-comparisons-and-exactint-ops.md)
- [ADR 0145: 単一セルサンク、直接関数呼出、およびエスケープ関数限定アダプタ](0145-single-cell-thunk-direct-call-and-escape-adapters.md)
- [ADR 0146: Perceus 所有権の統合、再利用制約の解除、および _hcon 偽装の撤廃](0146-perceus-ownership-unification-reuse-and-remove-hcon.md)
- [ADR 0147: 関数間 may_throw 解析による例外チェック局所化](0147-interprocedural-may-throw-exception-analysis.md)
- [ADR 0150: IR モジュール分割、共通解析マネージャ、およびフロントエンド AST 整理](0150-ir-module-decomposition-shared-analysis-and-frontend-ast.md)
- `crates/mimoid-ir/src/mssa.rs:110-357, 420-428, 609-629, 6435-6660, 6835-6939, 7062-7086, 7230-7250, 8186-8191, 8544-8780, 9653-9841`
- `crates/mimoid-ir/src/builtins.rs:4-34`
- `crates/mimoid-ir/src/options.rs:237, 255`
- `crates/mimoid-native/src/aarch64.rs:1468-1537, 6041-6066, 6566-6651`
- `crates/mimoid-wasm/src/wasm.rs:1530-1620, 6974-6999, 7588-7731`
- `src/lib.rs:378-453`
