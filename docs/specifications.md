# mimoid 仕様書

本文書は、`mimoid` の現在実装されている振る舞いを定める仕様書である。
未実装および今後の課題は [ロードマップ](roadmap.md) に記載し、設計判断の根拠と不変条件は各 ADR に記載する。
本文書の記述と ADR が食い違う場合は ADR を正とする。

## 全体構成

`mimoid` は外部クレート依存を持たない純粋 Rust（`Cargo.toml` の `[dependencies]` は空）の安定入力 IR 契約（バイナリ `mcore-ir v1` および `v2`）、最適化、およびコード生成バックエンドと、`peg-hs`（`grammar/Emet.hpeg`）および任意機能 `emet-frontend`（`src/emet/` と `src/json.rs`）による Emet フロントエンド分離構成で動作する（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
Rust 側コアと同一コードから 7 つの第 1 級ターゲットすべてへビルドでき、ネイティブバイナリ版（`target/compiler/mimoid`）だけでなく WASI 版コンパイラ（`target/compiler/mimoid.wasm`）としても同一の入力とオプションを受理する。
既定では `emet-frontend` 機能が有効であり、`c-abi` 機能（既定無効）を有効にすると [src/c_abi.rs](../src/c_abi.rs) と [include/mimoid.h](../include/mimoid.h) の `mimoid_version`、`mimoid_compile_mcore`、および `mimoid_free_result` を公開する（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
一方で、`--no-default-features` でビルドすると Emet 関連コードと `src/json.rs` を含めず言語非依存バックエンド（[src/lib.rs](../src/lib.rs) の `compile_mcore_binary`、`compile_frontend_core`、`compile_frontend_cores`、`CompileOptions::for_embedding`、`AbiManifest`、`CompileErrorKind`、および [src/frontend_ir.rs](../src/frontend_ir.rs) の公開型）だけで動作する（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
また、`rui314/mold` ライブラリ群を用いて複数オブジェクトや外部ライブラリをリンクしたいネイティブ環境向けに、ルートワークスペースから独立したクレート `linker/`（`mimoid-link`）を備える（[ADR 0010](adr/0010-mold-native-link-boundary.md)）。

## Emet フロントエンド境界（`grammar/Emet.hpeg`、`src/json.rs`、`src/emet/`）

構文解析は [grammar/Emet.hpeg](../grammar/Emet.hpeg) を `peg-hs` で処理し、モジュール AST を純粋 JSON として標準出力へ出力する（[ADR 0002](adr/0002-emet-wasm-poc.md)）。
Emet AST の表現と標準組込定義、および `mcore-ir v1`（`FrontendCoreModule`）への降下は `emet-frontend` 機能配下の `src/emet/`（`ast.rs`、`builtins.rs`、`lower.rs`）と [src/json.rs](../src/json.rs) へ隔離し、既存の `compile_ast_json` および `compile_modules` も `FrontendCoreModule` を経由してバックエンドへ渡す（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)）。
`tett23/golem` 既存の Emet 構文（`import`、`data`、`type`、型署名、等式、`where`、`case ... of`、ガード、三項演算子、`++`、レコード、文字列・文字・リスト・数値リテラル、組み込みデータ型、組み込み関数名）に加え、`class` と `instance`（型クラス）、`(n :: Int) -> ...` と `{n :: Int | n > 0}`（依存型と精製制約）、および `effect`、`perform`、`handle ... with`、`resume`（ユーザー定義 Algebraic Effect）を受理する。

Emet の仕様として、`IO` および `unsafePerformIO` は持たず、すべての外部副作用およびユーザー定義効果は関数シグネチャの効果行（`<Eff | r>`）と Algebraic Effect 境界で表す。
また、再帰的な `import` 宣言は `mimoid` 側の `--source` と `--parser` オプション、またはドライバ `emetc` によりトポロジカル順に解決され、非 `pub` のトップレベル宣言は取り込みモジュール単位で名前を修飾して衝突を防ぐ。

## 中間表現と最適化パイプライン（`src/frontend_ir.rs`、`src/mcore.rs`、`src/mssa.rs`）

[src/frontend_ir.rs](../src/frontend_ir.rs) は、言語非依存の入力契約 `mcore-ir`（`FrontendCoreModule`）を決定論的バイナリ形式（マジック `b"MCOR"`、`version = 1` または `2`、`v1` は `flags = 0`、`v2` は `MCORE_BIN_FLAG_HOST_EFFECTS` と `MCORE_BIN_FLAG_BIGINT_LITS` の論理和、LEB128、ZigZag `i64`、重複排除 UTF-8 文字列テーブル、式ネスト深度上限 `4096`）または Rust クレート直接構築（`FrontendHostEffect`、`FrontendValType`、`BuiltinKind`、`Purity`、`CycleMode`、`HandlerKind`、`PrimOp`、および `ConstraintPred` を再エクスポート）として受理し、`validate` による前段検証のうえ内部表現 `CoreProgram` へ変換する（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
`v2` では `FrontendValType::HostOpaque`（タグ `4`）、`FrontendExpr::HostOpaqueLit`（タグ `23`）、および 64 ワード上限（`MAX_EXACT_INT_WORDS = 64`、絶対値 `2^4096` 未満）の `FrontendExpr::BigIntLit`（タグ `24`）を受理し、`to_binary_bytes` はこれらと `host_effects` を使わないモジュールを自動で `v1` として書き出す。
[src/mcore.rs](../src/mcore.rs) は `CoreProgram` を受け取って ANF と Join Point（`Join` と `Jump`）を核とする `mCore` 上で 4 段階純粋性階層（`TotalPure`、`PartialPure`、`ReadOnlyEffect`、`MutOrHostEffect`）を推論し、以下の変換と最適化を行う（[ADR 0002](adr/0002-emet-wasm-poc.md)）。

- **型クラスの単相化展開**: 静的型が確定したクラスメソッド呼び出しを対応する `instance` 実装への直接呼び出しへ展開し、実行時の辞書引きを消去する。
- **依存型消去と制約抽出**: 値添字や証明引数を `Erased` として除去し、`Assume` へ抽出した条件を後段の分岐削除へ引き渡す。
- **Algebraic Effect の分類低下と静的越境降下**: ハンドラ本体を `TailResumptive`、`Abortive`、`GeneralCont` に分類し、同一関数内で完結する `TailResumptive` ハンドラは継続クロージャおよびバウンス表現を割り当てずに直接展開する（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)、[ADR 0017](adr/0017-tail-resumptive-unit-args-and-showcase-alignment.md)）。
  `TailResumptive` ハンドラは同一関数内展開と越境証拠渡しの双方で `h.params.len() <= args.len()`（`h.params = []` かつ `args = [UnitLit]` の `perform Op ()` を含む）の `Perform` だけを整合して処理し、余剰実引数は左から右の評価順を保った未使用 `Let`（`Purity::TotalPure`）として保持する。
  一方、`h.params.len() > args.len()`（実引数不足）の `Perform` は展開せず未捕捉エラーとする（[ADR 0017](adr/0017-tail-resumptive-unit-args-and-showcase-alignment.md)）。
  `Abortive` または `GeneralCont` を含む同一関数内の `Handle` では、`ret` 節を必要に応じて関数へリフティングしたうえで `If` と `Case` の各分岐へ `Handle` を押し下げ、`Let.body`、`Prim`、`MakeCon`、`App`、`BuiltinCall`、`Closure`、`CallClosure`、`Force` を左から右の評価順で走査して連続 `Perform` を反復展開する。
  関数境界を越える `Perform` に対しては静的コールグラフ解析で到達可能な操作だけを特定し、`TailResumptive` のみで捕捉される関数群は証拠クロージャ引数渡し、`GeneralCont` または `Abortive` を含む関数群は `__EffDone` と `__EffYield` の単一ショットバウンス表現へ降下して純粋関数を変更しない（[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)）。
  同一ハンドラ内で 2 回以上 `Resume` するマルチショット継続は構造化エラーを返す一方、`Handle` 降下後に残存した未捕捉 `Perform` は `host_effects` 表に一致する宣言（`Purity` は `ReadOnlyEffect` または `MutOrHostEffect` のみ許可）がある場合に `SsaInst::HostCall` へ変換し、未宣言の `Perform` だけを `CompileErrorKind::UnhandledEffect` で拒否する（[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
- **値評価と正規化**: `where` ブロック内の相互参照および後方参照の依存順整列、非再帰小関数（32 ノード以下）の α 変換付きインライン展開と簡約の反復（最大 4 周、変化なし早期終了）、片側分岐や純粋束縛内側への条件付きサンク沈降、需要解析による正格化、定数畳み込み、死滅分岐除去、および手続き間純粋性伝播を行う（[ADR 0008](adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0015](adr/0015-known-closure-and-constructor-unboxing.md)）。
- **既知クロージャの直接化と既知コンストラクタ消去**: `Closure` リテラルおよび `Let` 束縛された既知クロージャへの `CallClosure` について、アリティ一致時は直接呼出し `App` へ書き換え、不足時はキャプチャ追記済み `Closure` へ正規化する（[ADR 0015](adr/0015-known-closure-and-constructor-unboxing.md)）。
  あわせて `MakeCon` およびその `Let` 束縛変数に対する `Case` を静的に解決してフィールドを束縛展開し、`If`、`Let`、`Assume`、または全枝が `MakeCon` を返す小規模 `Case`（継続 64 ノード以下かつ対象 128 ノード以下）への制限付き `Case` 押し下げによって中間確保を融合し、参照がゼロになった `Purity::TotalPure` の `Let` 束縛を除去する。
- **非末尾再帰の有界直接再帰と自動 CPS 変換**: 最適化後に残る再帰的な強連結成分（SCC）から非末尾の再帰呼出しおよび再帰内非末尾クロージャ適用を検出し、継続渡し形式 `f__cps(..., k)` へ変換して全再帰呼出しを末尾位置（`App { is_tail: true }` および `CallClosure { is_tail: true }`）へ揃える（[ADR 0004](adr/0004-auto-trampoline-fallback.md)）。
  非末尾クロージャ適用を含まない対象関数については、残余深さ上限（`DIRECT_DEPTH_LIMIT = 512`、`ValType::Scalar`）を引数に取る直接再帰版 `f__direct` を併せて生成し、公開入口 `f` から初期深さ `512` で呼び出して対象関数間の直接呼出しを `g__direct(..., depth_rem - 1)` として維持し、残余深さが `0` 以下になった時点で共有の `__tramp_id_closure` を渡して `f__cps` へ引き継ぐ（[ADR 0014](adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。
  自己末尾再帰および相互末尾再帰の SCC は対象外とし、深さカウンタや CPS 変換を挿入しない（[ADR 0004](adr/0004-auto-trampoline-fallback.md)、[ADR 0014](adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。

`src/mssa.rs` は `mCore` をブロック引数付き CFG-SSA（`mSSA`）へ低下させる。
この段階では、循環データ構造を伴う `LetThunk` のフィールド後埋め（`StoreField`）と不死化（`MakeImmortal`）、自己末尾再帰のループ変換、相互末尾再帰の `TailCall` 維持、`Assume` に基づく恒真分岐畳み込み（`ConstraintElimination`）、純粋条件式の `Select` 化、`bb0 -> bb1` ループに対する非トラップかつ非確保の `TotalPure` 演算限定投機 LICM、支配関係に基づく CSE と 64 ビット定数畳み込み、借用推論、および `Case` と `App` と `CallClosure` の末尾文脈へ伝播する FBIP の `AllocReuse` 最適化を行う（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0008](adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)）。
さらに半束結合に基づく各仮想レジスタ `VReg` の値種別推論 `ValType`（`Scalar`、`HeapPtr`、`SmallInt`、`HostOpaque`、`Unknown`）を用いてスカラー値の参照カウント操作を省略しつつ、Perceus 参照カウント命令（`dup`、`drop`、`drop_reuse`、`alloc_reuse`）およびヘッダオフセット 12 のポインタビットマスク `ptr_mask` とネイティブの `__mimoid_dup` および `__mimoid_drop` による再帰解放を挿入する（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
`HostOpaque` は 24 バイトの不変オブジェクト `TAG_HOST_OPAQUE = 0x484F_5051`（`ptr_mask = 0`、オフセット 16 に生 `u64` ハンドル）として表現してホスト境界で自動アンボックス化とボックス化を行い、`ExactInt` 演算と `BigIntLit` は `SmallInt`（最下位ビット `1` の 63 ビット即値 `(n << 1) | 1` と最下位ビット `0` の `TAG_BIGINT = 0x4249_4E54` ヒープ表現）へ降下して `2^4096` 超過時に `NumericOverflow` 状態コードで停止する一方、有理数（`ExactRat`）は未実装のためホスト側境界として拒否する（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
加えて `lower_trampolines` により、Wasm `PlainCall` 時の `TailCall`、ネイティブ ABI レジスタ上限（AArch64 は 8 引数、x86_64 は 6 引数）を超える `TailCall`、および末尾クロージャ適用 `TailApplyClosure` といった直接 TCO できない経路を、`AllocCon` ベースの `Bounce`（`TAG_TRAMP_DONE`、`TAG_TRAMP_MORE`、`TAG_TRAMP_PACK`）およびクロージャヘッダオフセット 20 のステップフラグ（`ClosureFlags`、`ApplyClosureStep`）を用いる統一トランポリンへ自動降格する（[ADR 0004](adr/0004-auto-trampoline-fallback.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)）。
あわせて `Decl::Data`、循環展開付き `Decl::TypeAlias`、および `Decl::Sig` から抽出したコンストラクタフィールドと関数引数の `ValType` および関数純粋性 `Purity` を `CoreFunc` と `CtorInfo` 経由で `mSSA` へ引き継ぎ、`--dump-mssa` 先頭行および `--stats` へ各値種別の分布と最適化統計（`inlined_calls`、`thunks_sunk`、`licm_hoisted`、`cse_eliminated`、`rc_drops_emitted`、`rc_scalar_skipped`）を出力する（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0008](adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)）。

## 第 1 級ターゲット 7 環境とコード生成（`src/wasm.rs`、`src/component.rs`、`src/native/`）

`mimoid` は外部 C コンパイラ、リンカ、および署名ツールに頼らず、単体バイナリおよび `mimoid.wasm` から以下の 7 つの第 1 級ターゲットへ出力を生成する（[ADR 0003](adr/0003-tier1-build-targets.md)）。

| `--target` | 既定（`--emit auto` / `exe`）の出力形式 | `--emit obj` / `staticlib` / `sharedlib` の出力形式 | 実行時 ABI とランタイム境界 |
| --- | --- | --- | --- |
| `wasm32-unknown-unknown` | コア Wasm モジュール（`.wasm`） | `_start` 無しライブラリ `.wasm` と `"mimoid.abi.v1"` | 線形メモリ RC、`return_call`、ホスト import、燃料計量 ABI（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `wasm32-wasip1` | WASI Preview 1 コア Wasm（`.wasm`） | `StaticLib` と `SharedLib` で WASI と `_start` 除外 `.wasm` | `wasi_snapshot_preview1`（`fd_write`, `proc_exit`）と `_start`（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `wasm32-wasip2` | WebAssembly Component Model（`.wasm`） | （`StaticLib` / `SharedLib` / `Obj` は未対応） | `\0asm\x0d\x00\x01\x00`、`wasi:cli/stdout@0.2.0` と `wasi:cli/run@0.2.0`（[ADR 0003](adr/0003-tier1-build-targets.md)） |
| `aarch64-apple-darwin` | アドホック署名付き Mach-O 64bit `MH_EXECUTE` | `MH_OBJECT`（`.o`）、`ar`（`.a`）、`MH_DYLIB`（`.dylib`） | ARM64（`csel`, `b`）、`LC_DYLD_CHAINED_FIXUPS`、SHA-256 `LC_CODE_SIGNATURE`、ホストディスパッチ（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `aarch64-unknown-linux-gnu` | 静的 ELF64 `ET_EXEC`（`EM_AARCH64`） | `ET_REL`（`.o`）、`ar`（`.a`）、`ET_DYN`（`.so`） | ARM64（`csel`, `b`）、Linux `svc #0` システムコール、ホストディスパッチ（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `x86_64-unknown-linux-gnu` | 静的 ELF64 `ET_EXEC`（`EM_X86_64`） | `ET_REL`（`.o`）、`ar`（`.a`）、`ET_DYN`（`.so`） | System V AMD64（`cmovne`, `jmp rel32`）、Linux `syscall`、ホストディスパッチ（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `x86_64-unknown-linux-musl` | 静的 ELF64 `ET_EXEC`（`EM_X86_64`） | `ET_REL`（非 PLT `R_X86_64_PC32`, `.o`）、`ar`（`.a`）、`ET_DYN`（`.so`） | System V AMD64（`cmovne`, `jmp rel32`）、静的ターゲットノート付き（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |

組み込み向け実行資源管理として `CompileOptions::limits: ResourceLimits`（既定 `MeteringMode::Disabled`、無追加命令）を備え、`Aggregated` または `Exact` 指定時には関数入口、ループバックエッジ、非末尾再帰（末尾呼び出しは深さ加算 `+0`）、および割り当て前検証を計量し、超過時は状態コード（`1 = StepLimitExceeded`、`2 = DepthLimitExceeded`、`4 = HeapLimitExceeded`、`5 = HostEffectError`、`6 = NumericOverflow`）を記録して `TrapMode::WasmTrap` ではトラップ、ネイティブ向けの `TrapMode::StructuredError` ではシグナルを出さず安全に戻る（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
あわせて `HostDispatchMode::{ContextTable, DirectExtern}`、`CompileOptions::symbol_prefix`、`__mimoid_alloc`、`__mimoid_dup`、`__mimoid_drop`、`__mimoid_reset_heap`、`__mimoid_set_limits`、`__mimoid_remaining_fuel`、`__mimoid_last_error`、`__mimoid_set_host_ctx`、および単一外部所有権移転規則（呼び出し元が `rc = 1` を渡して返却値を `__mimoid_drop` で解放）を公開する（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。

ネイティブ 4 ターゲットの機械語生成では、[src/native/mod.rs](../src/native/mod.rs) の共通 CFG 生存区間解析とリニアスキャン割り付け器（`allocate_linear_scan`）を用いる（[ADR 0007](adr/0007-native-linear-scan-regalloc.md)）。
AArch64 は `x13` と `x14`（caller-saved）および `x19`–`x28`（callee-saved）へ、x86_64 は `R10` と `R11` および `RBX` と `R12`–`R15` へ仮想レジスタを割り当て、呼出しを跨ぐ区間や事後参照オペランドは callee-saved またはスピルスロットへ配置し、ブロック遷移および多引数転送は並列コピー解決で整合を保つ。

## CLI とスタンドアロンコンパイラ生成（`scripts/build-compiler.sh`）

`mimoid compile <input|-> -o <out> [--input-format <auto|ast|mcore-ir>] [--target <triple>] [--emit <auto|exe|obj|staticlib|sharedlib>] [--linker <internal|mold>] [--link-input <path>] [--link-arg <arg>] [--mimoid-link <path>] [--source <file.emet>] [--parser <emet-parse>] [--dump-mcore] [--dump-mssa] [--stats] [--no-tail-call] [--no-opt]` で `MCOR` バイナリ形式の `mcore-ir v1/v2` モジュール、単体 Emet モジュール、またはインポート付き Emet モジュールをコンパイルする（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
`--input-format auto` では先頭 4 バイトが `b"MCOR"` であればバイナリ `mcore-ir` として処理し、`b"MCOR"` 以外の入力で `--no-default-features` ビルド時または廃止済み `mcore-ir` JSON（`schema_version` のみを持ち `decls` を持たない入力）が渡された場合、ならびに `--input-format mcore-ir` へ非 `MCOR` 入力や `--source` と `--parser` の併用が渡された場合は終了コード `2` で拒否する（[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)）。
さらに `emet-frontend` 有効時は `mimoid lower-emet <ast.json|-> -o <out.mcore|-> [--source <file.emet>] [--parser <emet-parse>]` で Emet AST を `MCOR` バイナリ形式の `mcore-ir v1` へ変換でき、`--no-default-features` ビルド時に `ast` 入力や `lower-emet` が渡された場合は終了コード `2` で拒否する。
既定の `--linker internal` では外部リンカを使わずに生成する。
このとき、ネイティブ 4 ターゲットかつ `--emit auto` または `--emit exe` の出力には Unix 上で実行権限（`0o755`）を付与し、`--emit obj`、`--emit staticlib`、`--emit sharedlib`、および `wasm32-*` ターゲットには実行権限を付けない（[ADR 0017](adr/0017-tail-resumptive-unit-args-and-showcase-alignment.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
一方、`--linker mold` を指定した場合は一時 `.o` ファイル（`EmitKind::Obj`）を生成したうえで独立バイナリ `mimoid-link`（`linker/Cargo.toml`、`rui314/mold` 固定リビジョン利用）をサブプロセス起動してリンクする（[ADR 0010](adr/0010-mold-native-link-boundary.md)）。
なお、Wasm ホスト実行、`wasm32-*` ターゲット、`--emit obj`、`--emit staticlib`、および `--emit sharedlib` との併用、`--linker internal` と `--link-input` や `--link-arg` の併用、ならびに `mimoid-link` 未検出時は無断フォールバックせず非ゼロ終了エラーを返す。
`--no-tail-call` を指定した場合も、Wasm の `return_call` 出力を抑止しつつ自動トランポリン変換を発動させることでスタック安全性を維持する（[ADR 0004](adr/0004-auto-trampoline-fallback.md)、[ADR 0014](adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。
`sh scripts/build-compiler.sh` を実行すると、`target/compiler/` にネイティブパーサ `emet-parse`、ネイティブバックエンド `mimoid`、WASI 版バックエンド `mimoid.wasm`、および統合ドライバ `emetc`（`--wasm-compiler` で `mimoid.wasm` 経由の実行に切り替え可能）が生成される（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0003](adr/0003-tier1-build-targets.md)）。

## 回帰ベンチマーク基盤と静的命令計量

[benchmarks/](../benchmarks) 配下に 7 種類の共通ワークロード（`workloads.emet` および `workloads.json` の 6 種と、循環 `LetThunk` を用いた無限リストワークロード `cyclic_ones.emet` および `cyclic_ones.json`）、8 段階フリーリスト計測付き C ドライバ `driver.c`、および Node.js 検証ドライバ `driver.js` を備える（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)）。
`sh scripts/run-benchmarks.sh`（または軽量検証用の `--quick`）で Wasm とホストネイティブの実測値およびコンパイル統計を取得でき、[src/native/mod.rs](../src/native/mod.rs) 公開の `measure_aarch64_text_metrics` で AArch64 機械語セクションの総命令数、ロードおよびストア命令数、分岐命令数を決定的に集計する。
初期ベースライン記録は `docs/benchmarks/` に保存する。

## CI 運用と実行時間予算

CI は [ADR 0001](adr/0001-ci-docs-only-and-time-budget.md) および [ADR 0005](adr/0005-golem-style-docs-ci-skip.md) に基づき、`.github/workflows/docs.yml`（`adr` ジョブによる `adr-guard` 検査）と `.github/workflows/ci.yml`（`changes`、`rust`、`ci` ゲート）の 2 ワークフローで構成する。
`scripts/ci/changed-paths.sh`、`scripts/ci/needs-build.sh`、`scripts/ci/docs-refs.sh`、および `scripts/ci/gate.sh` により、ビルドやテストの入力として明示されていない `docs/` 配下およびルート直下の Markdown または文書ファイルだけを変更した場合は `rust` ジョブをスキップして `ci` ゲートを通過させ、それ以外の変更ではフォーマット、Clippy、テスト、全 7 つの第 1 級ターゲットの `cargo check` を [予算一覧](budgets.md) に定めた 300 秒以内で完了する。
