# mimoid 仕様書

本文書は、`mimoid` の現在実装されている振る舞いを定める仕様書である。
未実装および今後の課題は [ロードマップ](roadmap.md) に記載し、設計判断の根拠と不変条件は各 ADR に記載する。
本文書の記述と ADR が食い違う場合は ADR を正とする。

## 全体構成

`mimoid` は外部クレート依存を持たない純粋 Rust（`Cargo.toml` の `[dependencies]` は空）のコンパイラ基盤であり、安定入力 IR 契約（バイナリ `mcore-ir v1` および `v2`）、静的リンク、最適化、およびコード生成バックエンドを提供する（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)）。
フロントエンド側は、`peg-hs`（`grammar/Emet.hpeg`）と任意機能 `emet-frontend`（`src/emet/` と `src/json.rs`）による Emet フロントエンド分離構成に加え、`languages/` 配下に `libpeghs v0.1.0-rc10` を組み込んだ Emet 外 6 言語の独立コンパイラプロジェクト群を備える（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0023](adr/0023-peghs-libpeghs-language-frontends.md)、[ADR 0024](adr/0024-native-callee-guard-and-six-language-sample-parity.md)）。
Rust 側コアと同一コードから 7 つの第 1 級ターゲットすべてへビルドでき、ネイティブバイナリ版（`target/compiler/mimoid`）と WASI 版コンパイラ（`target/compiler/mimoid.wasm`）の両方が同一の入力とオプションを受理する。

既定では `emet-frontend` 機能が有効であり、任意機能 `c-abi`（既定無効）を有効にすると [src/c_abi.rs](../src/c_abi.rs) と [include/mimoid.h](../include/mimoid.h) の `mimoid_version`、`mimoid_compile_mcore`、および `mimoid_free_result` を公開する（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
`--no-default-features` でビルドすると Emet 関連コードと `src/json.rs` を含めず、言語非依存バックエンドの公開 API（[src/lib.rs](../src/lib.rs) の `compile_mcore_binary`、`compile_mcore_binaries`、`link_mcore_binaries`、`link_frontend_modules`、`compile_frontend_core`、`compile_frontend_cores`、`CompileOptions::for_embedding`、`AbiManifest`、`CompileProfile`、`CompileErrorKind`、[src/profiler.rs](../src/profiler.rs) の計測型群、および [src/frontend_ir.rs](../src/frontend_ir.rs) の公開型）だけで動作する（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)、[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)）。

外部の静的リンカを利用したいネイティブ環境向けには、`rui314/mold` ライブラリ群で複数オブジェクトや外部ライブラリをリンクする独立クレート `linker/`（`mimoid-link`）をルートワークスペースから分離して備える（[ADR 0010](adr/0010-mold-native-link-boundary.md)）。

## Emet フロントエンド境界（`grammar/Emet.hpeg`、`src/json.rs`、`src/emet/`）

構文解析は [grammar/Emet.hpeg](../grammar/Emet.hpeg) を `peg-hs` で処理し、モジュール AST を純粋 JSON として標準出力へ出力する（[ADR 0002](adr/0002-emet-wasm-poc.md)）。
Emet AST の表現と標準組込定義、および `mcore-ir v1`（`FrontendCoreModule`）への降下は `emet-frontend` 機能配下の `src/emet/`（`ast.rs`、`builtins.rs`、`lower.rs`）と [src/json.rs](../src/json.rs) へ隔離し、既存の `compile_ast_json` および `compile_modules` も `FrontendCoreModule` を経由してバックエンドへ渡す（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)）。
また [src/json.rs](../src/json.rs) の `parse_json` は `JSON_MAX_DEPTH = 512`（トップレベルを `depth = 0` とし、`[` および `{` の開始ごとに `next_depth = depth + 1` を検証）を強制し、ネスト深さ超過時にスタックオーバーフローせず `Err(JsonError)` を返す（[ADR 0026](adr/0026-independent-coverage-fuzzing-and-input-hardening.md)）。
`tett23/golem` 既存の Emet 構文（`import`、`data`、`type`、型署名、等式、`where`、`case ... of`、ガード、三項演算子、`++`、レコード、文字列、文字、リスト、および数値リテラル、組み込みデータ型、組み込み関数名）に加え、`class` と `instance`（型クラス）、`(n :: Int) -> ...` と `{n :: Int | n > 0}`（依存型と精製制約）、および `effect`、`perform`、`handle ... with`、`resume`（ユーザー定義 Algebraic Effect）を受理する。

Emet の仕様として、`IO` および `unsafePerformIO` は持たず、すべての外部副作用およびユーザー定義効果は関数シグネチャの効果行（`<Eff | r>`）と Algebraic Effect 境界で表す。
また、再帰的な `import` 宣言は `mimoid` 側の `--source` と `--parser` オプション、またはドライバ `emetc` によりトポロジカル順に解決され、非 `pub` のトップレベル宣言は取り込みモジュール単位で名前を修飾して衝突を防ぐ。

## 中間表現と最適化パイプライン（`src/frontend_ir.rs`、`src/mcore.rs`、`src/mssa.rs`）

[src/frontend_ir.rs](../src/frontend_ir.rs) は、言語非依存の入力契約 `mcore-ir`（`FrontendCoreModule`）を決定論的バイナリ形式（マジック `b"MCOR"`、`version = 1` または `2`、`v1` は `flags = 0`、`v2` は `MCORE_BIN_FLAG_HOST_EFFECTS`、`MCORE_BIN_FLAG_BIGINT_LITS`、`MCORE_BIN_FLAG_LETREC`、`MCORE_BIN_FLAG_EXT_V2`、および `MCORE_BIN_FLAG_MUT_EXC_V2` の論理和、LEB128、ZigZag `i64`、重複排除 UTF-8 文字列テーブル、式ネスト深度上限 `4096`）または Rust クレート直接構築（`FrontendHostEffect`、`FrontendValType`、`FrontendRecBinding`、`BuiltinKind`、`Purity`、`CycleMode`、`HandlerKind`、`PrimOp`、および `ConstraintPred` を再エクスポート）として受理し、`validate` による前段検証のうえ内部表現 `CoreProgram` へ変換する（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0019](adr/0019-general-letrec-and-updatable-thunks.md)、[ADR 0020](adr/0020-float64-bitwise-and-string-primops.md)、[ADR 0021](adr/0021-mutable-arrays-loops-and-exceptions.md)）。
`v2` では `FrontendValType::HostOpaque`（タグ `4`）および `FrontendValType::Float64`（タグ `5`）、`FrontendExpr::HostOpaqueLit`（タグ `23`）、64 ワード上限（`MAX_EXACT_INT_WORDS = 64`、絶対値 `2^4096` 未満）の `FrontendExpr::BigIntLit`（タグ `24`）、`FrontendExpr::LetRec`（タグ `25`）、`FrontendExpr::FloatLit`（タグ `26`）、`FrontendExpr::While`（タグ `27`）、`FrontendExpr::Throw`（タグ `28`）、`FrontendExpr::TryCatch`（タグ `29`）、ビット演算とシフトと符号なし整数と IEEE-754 倍精度浮動小数点と拡張文字列および文字演算（タグ `14..=47`）、ならびに可変セルと可変配列とバイト配列（`RefNew`、`RefGet`、`RefSet`、`ArrayNew`、`ArrayLen`、`ArrayGet`、`ArraySet`、`BytesNew`、`BytesLen`、`BytesGet`、`BytesSet`、タグ `48..=58`）を受理し、`to_binary_bytes` は `v2` 要素と `host_effects` を使わないモジュールを自動で `v1` として書き出す。
複数モジュール結合には `link_frontend_modules` と `link_mcore_binaries`（およびコンパイルまで一括で行う `compile_mcore_binaries`）を備え、完全一致する共有定義を冪等に重複除去しつつ、タグ、本体、またはシグネチャが衝突する別定義を `CompileErrorKind::Validation` で拒否する（[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)）。
[src/mcore.rs](../src/mcore.rs) は `CoreProgram` を受け取って ANF と Join Point（`Join` と `Jump`）を核とする `mCore` 上で 4 段階純粋性階層（`TotalPure`、`PartialPure`、`ReadOnlyEffect`、`MutOrHostEffect`）を推論し、以下の変換と最適化を行う（[ADR 0002](adr/0002-emet-wasm-poc.md)）。

- **型クラスの単相化展開**: 静的型が確定したクラスメソッド呼び出しを対応する `instance` 実装への直接呼び出しへ展開し、実行時の辞書引きを消去する。
- **依存型消去と制約抽出**: 値添字や証明引数を `Erased` として除去し、`Assume` へ抽出した条件を後段の分岐削除へ引き渡す。
- **Algebraic Effect の分類低下と静的越境降下**: ハンドラ本体を `TailResumptive`、`Abortive`、`GeneralCont` に分類し、同一関数内で完結する `TailResumptive` ハンドラは継続クロージャおよびバウンス表現を割り当てずに直接展開する（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)、[ADR 0017](adr/0017-tail-resumptive-unit-args-and-showcase-alignment.md)）。
  `TailResumptive` ハンドラは同一関数内展開と越境証拠渡しの双方で `h.params.len() <= args.len()`（`h.params = []` かつ `args = [UnitLit]` の `perform Op ()` を含む）の `Perform` だけを整合して処理し、余剰実引数は左から右の評価順を保った未使用 `Let`（`Purity::TotalPure`）として保持する。
  一方、`h.params.len() > args.len()`（実引数不足）の `Perform` は展開せず未捕捉エラーとする（[ADR 0017](adr/0017-tail-resumptive-unit-args-and-showcase-alignment.md)）。
  `Abortive` または `GeneralCont` を含む同一関数内の `Handle` では、`ret` 節を必要に応じて関数へリフティングしたうえで `If` と `Case` の各分岐へ `Handle` を押し下げ、`Let.body`、`Prim`、`MakeCon`、`App`、`BuiltinCall`、`Closure`、`CallClosure`、`Force` を左から右の評価順で走査して連続 `Perform` を反復展開する。
  関数境界を越える `Perform` に対しては静的コールグラフ解析で到達可能な操作だけを特定し、`TailResumptive` のみで捕捉される関数群は証拠クロージャ引数渡し、`GeneralCont` または `Abortive` を含む関数群は `__EffDone` と `__EffYield` の単一ショットバウンス表現へ降下して純粋関数を変更しないほか、入れ子 `Handle` が外側の `Handle`（`outer_ops` と `func_ops`）へ未捕捉操作を伝播する場合は内側ディスパッチャからもバウンス表現を返してバブルアップさせる（[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)）。
  同一ハンドラ内で 2 回以上 `Resume` するマルチショット継続は構造化エラーを返す一方、`Handle` 降下後に残存した未捕捉 `Perform` は `host_effects` 表に一致する宣言（`Purity` は `ReadOnlyEffect` または `MutOrHostEffect` のみ許可）がある場合に `SsaInst::HostCall` へ変換し、未宣言の `Perform` だけを `CompileErrorKind::UnhandledEffect` で拒否する（[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
- **値評価、サンク制御、木刈り込み、および記号索引高速化**: `where` ブロック内の相互参照および後方参照の依存順整列、非再帰小関数（32 ノード以下）の α 変換付きインライン展開と簡約の反復（最大 4 周、変化なし早期終了）、片側分岐や純粋束縛内側への条件付きサンク沈降、需要解析による正格化（ただし `CycleMode::Blackhole` は非再帰時も先行評価しない）、定数畳み込み、死滅分岐除去、手続き間純粋性伝播、および `optimize == true` 時に公開関数（`is_pub`、`"main"`、`"mimoid_entry"`）から到達できない非公開関数を除去する `prune_unreachable_funcs`（起点がない単体モジュールでは除去しない）を行う（[ADR 0008](adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0015](adr/0015-known-closure-and-constructor-unboxing.md)、[ADR 0019](adr/0019-general-letrec-and-updatable-thunks.md)、[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)）。
  コンパイラ内部の文字列比較と動的確保を抑えるため、[src/sym.rs](../src/sym.rs) の依存なしデータ構造群（FNV-1a オープンアドレス表を用いる `SymTable` と `SymMap`、連番識別子 `SymId`、および密な `BitSet`）を最適化パスとコード生成バックエンド（`src/mcore.rs`、`src/mssa.rs`、`src/wasm.rs`、および `src/native/`）へ適用し、`program_has_effects` による `Perform` と `Handle` の早期終了 AST 走査で効果不在モジュールの効果要約構築を省略し、`simplify_core` 系パスの変数置換および制約環境には内部構造体 `SimplifyScope` の環境共有を用いる（[ADR 0031](adr/0031-symbol-interning-and-dense-compiler-tables.md)）。
- **既知クロージャの直接化と既知コンストラクタ消去**: `Closure` リテラルおよび `Let` 束縛された既知クロージャへの `CallClosure` について、アリティ一致時は直接呼出し `App` へ書き換え、不足時はキャプチャ追記済み `Closure` へ正規化する（[ADR 0015](adr/0015-known-closure-and-constructor-unboxing.md)）。
  あわせて `MakeCon` およびその `Let` 束縛変数に対する `Case` を静的に解決してフィールドを束縛展開し、`If`、`Let`、`Assume`、または全枝が `MakeCon` を返す小規模 `Case`（継続 64 ノード以下かつ対象 128 ノード以下）への制限付き `Case` 押し下げによって中間確保を融合し、参照がゼロになった `Purity::TotalPure` の `Let` 束縛を除去する。
- **非末尾再帰の有界直接再帰と自動 CPS 変換**: 最適化後に残る再帰的な強連結成分（SCC）から非末尾の再帰呼出しおよび再帰内非末尾クロージャ適用を検出し、継続渡し形式 `f__cps(..., k)` へ変換して全再帰呼出しを末尾位置（`App { is_tail: true }` および `CallClosure { is_tail: true }`）へ揃える（[ADR 0004](adr/0004-auto-trampoline-fallback.md)）。その際、捕捉変数が複数の継続クロージャでは仲介コンストラクタを作らず `CoreExpr::Closure` へ複数 `captures` を直接保持する（[ADR 0032](adr/0032-cps-trampoline-frame-consolidation.md)）。
  非末尾クロージャ適用を含まない対象関数については、残余深さ上限（`DIRECT_DEPTH_LIMIT = 512`、`ValType::Scalar`）を引数に取る直接再帰版 `f__direct` を併せて生成し、公開入口 `f` から初期深さ `512` で呼び出して対象関数間の直接呼出しを `g__direct(..., depth_rem - 1)` として維持し、残余深さが `0` 以下になった時点で共有の `__tramp_id_closure` を渡して `f__cps` へ引き継ぐ（[ADR 0014](adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。
  自己末尾再帰および相互末尾再帰の SCC は対象外とし、深さカウンタや CPS 変換を挿入しない（[ADR 0004](adr/0004-auto-trampoline-fallback.md)、[ADR 0014](adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。

[src/mssa.rs](../src/mssa.rs) は `mCore` をブロック引数付き CFG-SSA（`mSSA`）へ低下させる。
この段階では、Tarjan の強連結成分（SCC）分解による一般 `LetRec` のトポロジカル降下と 32 バイト更新可能サンク `TAG_THUNK`（`0x5448_4E4B`、`Unforced` / `Blackhole` / `Evaluated` 状態機械、および再入 `ERR_CYCLIC_THUNK = 3` 停止）、循環データ構造を伴う `LetThunk` のフィールド後埋め（`StoreField`）と不死化（`MakeImmortal`）、自己末尾再帰および `While` 式の CFG ループ変換、相互末尾再帰の `TailCall` 維持、借用推論（`LoadField` 由来値の `DropReuse` 抑止を含む）、および同期例外 `Throw` と `TryCatch` の状態フラグ（`EXC_ACTIVE` と `EXC_VAL`）検査付き巻き戻しを行う（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0019](adr/0019-general-letrec-and-updatable-thunks.md)、[ADR 0021](adr/0021-mutable-arrays-loops-and-exceptions.md)）。
あわせて最適化パスとして、`Assume` に基づく恒真分岐畳み込み（`ConstraintElimination`）、純粋条件式の `Select` 化、`bb0 -> bb1` ループに対する非トラップかつ非確保の `TotalPure` 演算限定投機 LICM、支配関係に基づく CSE と 64 ビット定数畳み込み、64 ビットラップ整数加減算（`Add` および `Sub`）のループ不変式を含む再結合、未参照純粋命令と不変ループブロック引数を除去する `dce_ssa` および `prune_loop_block_args`、ならびに `Case`、`App`、および `CallClosure` の末尾文脈へ伝播する FBIP の `AllocReuse` 最適化を行う（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0008](adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0030](adr/0030-mssa-dce-reassociation-and-valtype-propagation.md)）。

最適化を有効にし、燃料計量を無効にしたコンパイルのデッド命令除去では、用途数が 0 になった除去可能命令を作業リストに入れる。
取り除いた命令のオペランドの用途数を更新し、最後に除去対象だけを取り除く。
残る命令の順序と削除判定は従来の反復方式と同じで、重複定義がある関数では反復方式を用いる（[ADR 0044](adr/0044-mssa-worklist-dead-instruction-elimination.md)）。

`mSSA` での値種別管理と参照カウント挿入では、半束結合および関数間固定点伝播に基づく仮想レジスタ `VReg` ごとの `ValType` 推論（`Scalar`、`Float64`、`HeapPtr`、`SmallInt`、`HostOpaque`、`Unknown`）を用いる（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0030](adr/0030-mssa-dce-reassociation-and-valtype-propagation.md)）。
`infer_vreg_types` は、`ValType::Scalar` と推論されたレジスタへの冗長な `Dup` および `Drop` 命令を削除して `rc_scalar_skipped` を計上し、`collect_live_vregs` で取得した生存レジスタのみを対象に `scalar_vregs`、`heap_ptr_vregs`、`small_int_vregs`、および `unknown_vregs` を集計する（[ADR 0030](adr/0030-mssa-dce-reassociation-and-valtype-propagation.md)）。
実際のコード生成では、Wasm 側が `ValType::Scalar` の `Dup` と `Drop` をスキップし、ネイティブ 4 ターゲット側が `may_be_heap_ptr` により `Scalar` と非ボックス化 `Float64` の両方で `dup` と `drop` を省略する。
そのほかの `VReg` に対しては Perceus 参照カウント命令（`dup`、`drop`、`drop_reuse`、`alloc_reuse`）と、ヘッダオフセット 12 のポインタビットマスク `ptr_mask`、および `__mimoid_dup` と `__mimoid_drop` による可変セル `TAG_MUTREF`、可変配列 `TAG_MUTARRAY`、およびバイト配列 `TAG_BYTEARRAY`（`ptr_mask = 0`）を含む再帰解放を挿入する（[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0020](adr/0020-float64-bitwise-and-string-primops.md)、[ADR 0021](adr/0021-mutable-arrays-loops-and-exceptions.md)）。

組み込み境界向けの特殊値表現として、`HostOpaque` は 24 バイトの不変オブジェクト `TAG_HOST_OPAQUE = 0x484F_5051`（`ptr_mask = 0`、オフセット 16 に生 `u64` ハンドル）として表し、ホスト境界で自動アンボックス化とボックス化を行う（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
一方、`ExactInt` 演算と `BigIntLit` は `SmallInt`（最下位ビット `1` の 63 ビット即値 `(n << 1) | 1` と最下位ビット `0` の `TAG_BIGINT = 0x4249_4E54` ヒープ表現）へ降下して `2^4096` 超過時に `NumericOverflow` 状態コードで停止し、有理数（`ExactRat`）は未実装のためホスト側境界として拒否する（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。

`lower_trampolines` は、Wasm `PlainCall` 時の `TailCall`、ネイティブ ABI レジスタ上限（AArch64 は 8 引数、x86_64 は 6 引数）を超える `TailCall`、および末尾クロージャ適用 `TailApplyClosure` といった直接 TCO できない経路を統合トランポリンへ自動降格する（[ADR 0004](adr/0004-auto-trampoline-fallback.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0032](adr/0032-cps-trampoline-frame-consolidation.md)）。
この降格では、単一ヒープ確保のバウンスクロージャ生成命令 `SsaInst::MakeBounceClosure`（ヘッダタグ `TAG_TRAMP_MORE`）、末尾呼び出し側ステップ関数 `{callee}__tramp_step`、末尾クロージャ適用側ステップ関数 `__tramp_apply_step_{arity}`、バウンス専用呼出 `SsaInst::ApplyBounce`、完了セル `TAG_TRAMP_DONE`、およびクロージャヘッダオフセット 20 のステップフラグ（`ClosureFlags` と `ApplyClosureStep`）を用いる（[ADR 0032](adr/0032-cps-trampoline-frame-consolidation.md)）。

最適化を有効にし、燃料計量を無効にしたコンパイルでは、トランポリン降下後に mSSA の制御フローを圧縮する。
入口から到達不能なブロックを削除し、引数をそのまま転送する空ブロックを除く。
分岐先の番号が分岐元より大きい無条件分岐は、流入辺が 1 本で、各引数と対応するパラメータの値種別が一致するときに両方のブロックを連結する。
変換後の mSSA をコード生成、IR ダンプ、プロファイルに用いる。
公開 ABI と Wasm のホストインポート一覧は維持する（[ADR 0034](adr/0034-mssa-cfg-compaction.md)）。

CI の比較では、目的とした合成入力での削減と、既存入力での利得を照合した。
既存入力での効果が限定的だった最適化は、次の理由で破棄した。
各候補の数値と生ログは [CI 計測と採否](benchmarks/2026-12-13-llvm-optimization-ci.md) に記録した。

- [ADR 0038](adr/0038-mssa-dominator-scoped-cse.md) の支配木 CSE は合成入力の重複を除いたが、入口テーブルの複製を減らした版でも既存入力のコンパイル時間を短縮できなかった。
- [ADR 0039](adr/0039-mssa-fixed-width-integer-identities.md) の固定幅整数の局所簡約は既存入力の出力を変えず、`choose512` のコンパイル時間が増えた。
- [ADR 0040](adr/0040-mssa-compose-forwarding-edges.md) の中継辺の引数合成、[ADR 0041](adr/0041-mssa-sink-common-scalar-tails.md) の共通スカラー末尾、[ADR 0043](adr/0043-mssa-dead-control-elimination.md) のデッド制御除去は合成入力で適用できたが、既存入力での削減を確認できなかった。
- [ADR 0042](adr/0042-mssa-jump-threading-without-cloning.md) のジャンプスレッディングは合成入力の分岐を減らしたが、既存入力の生成物は等しく、`workloads` の Wasm コンパイル時間が増えた。
- [ADR 0045](adr/0045-native-fallthrough-block-placement.md) の AArch64 ブロック配置は `.text` を 36 B 縮小したが、実行時間の短縮を判別できなかった。
- [ADR 0047](adr/0047-mssa-sparse-conditional-constant-propagation.md) の SCCP は `showcase` の Wasm を 11 B 縮小したが、標準入力の出力は等しく、`workloads` の Wasm コンパイル時間が増えた。

トランポリン降格とは別に、`lower_to_ssa_profiled` は `collect_reachable_ctors` により `SsaProgram.reachable_ctors` を設定し、`AbiManifest::from_ssa` は `__` で始まる内部名を除外しつつ到達可能なデータコンストラクタのみを `AbiManifest.ctors` へ出力する（[ADR 0029](adr/0029-reachable-abi-manifest-ctors.md)）。

フロントエンドから引き継いだ `Decl::Data`、循環展開付き `Decl::TypeAlias`、および `Decl::Sig` の各情報はコンストラクタフィールドと関数引数の `ValType` および関数純粋性 `Purity` として `CoreFunc` と `CtorInfo` 経由で `mSSA` へ渡される（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)）。
これに加えて `--dump-mssa` 先頭行および `--stats` へ各値種別分布と最適化統計（`inlined_calls`、`thunks_sunk`、`licm_hoisted`、`cse_eliminated`、`rc_drops_emitted`、`rc_scalar_skipped`）を出力し、`CompileOptions::enable_profiling == true` 時は `CompileOutput::profile` へパス時間 `PassTimingUs`、IR サマリ `IrProfileSummary`（全体の `ssa_blocks`、`regular` と `direct_rec` と `cps_tramp` の各カテゴリの `funcs`、`insts`、および `terms`、ならびに命令種別と終端種別の集計）、およびサイズ内訳を返す（[ADR 0008](adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)）。

## 第 1 級ターゲット 7 環境とコード生成（`src/wasm.rs`、`src/component.rs`、`src/native/`）

`mimoid` は外部 C コンパイラ、リンカ、および署名ツールに頼らず、単体バイナリおよび `mimoid.wasm` から以下の 7 つの第 1 級ターゲットへ出力を生成する（[ADR 0003](adr/0003-tier1-build-targets.md)）。

| `--target` | 既定（`--emit auto` / `exe`）の出力形式 | `--emit obj` / `staticlib` / `sharedlib` の出力形式 | 実行時 ABI とランタイム境界 |
| --- | --- | --- | --- |
| `wasm32-unknown-unknown` | コア Wasm モジュール（`.wasm`） | `_start` 無しライブラリ `.wasm` と `"mimoid.abi.v1"` | 線形メモリ RC（8 サイズクラスフリーリスト＋8B 前置ヘッダ）、`return_call`、ホスト import、燃料計量 ABI（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0027](adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)） |
| `wasm32-wasip1` | WASI Preview 1 コア Wasm（`.wasm`） | `StaticLib` と `SharedLib` で WASI と `_start` 除外 `.wasm` | `wasi_snapshot_preview1`（`fd_write`, `proc_exit`）と `_start`（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `wasm32-wasip2` | WebAssembly Component Model（`.wasm`） | （`StaticLib` / `SharedLib` / `Obj` は未対応） | `\0asm\x0d\x00\x01\x00`、`wasi:cli/stdout@0.2.0` と `wasi:cli/run@0.2.0`（[ADR 0003](adr/0003-tier1-build-targets.md)） |
| `aarch64-apple-darwin` | アドホック署名付き Mach-O 64bit `MH_EXECUTE` | `MH_OBJECT`（`.o`）、`ar`（`.a`）、`MH_DYLIB`（`.dylib`） | ARM64（`csel`, `b`）、`LC_DYLD_CHAINED_FIXUPS`、SHA-256 `LC_CODE_SIGNATURE`、ホストディスパッチ（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `aarch64-unknown-linux-gnu` | 静的 ELF64 `ET_EXEC`（`EM_AARCH64`） | `ET_REL`（`.o`）、`ar`（`.a`）、`ET_DYN`（`.so`） | ARM64（`csel`, `b`）、Linux `svc #0` システムコール、ホストディスパッチ（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `x86_64-unknown-linux-gnu` | 静的 ELF64 `ET_EXEC`（`EM_X86_64`） | `ET_REL`（`.o`）、`ar`（`.a`）、`ET_DYN`（`.so`） | System V AMD64（`cmovne`, `jmp rel32`）、Linux `syscall`、ホストディスパッチ（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `x86_64-unknown-linux-musl` | 静的 ELF64 `ET_EXEC`（`EM_X86_64`） | `ET_REL`（非 PLT `R_X86_64_PC32`, `.o`）、`ar`（`.a`）、`ET_DYN`（`.so`） | System V AMD64（`cmovne`, `jmp rel32`）、静的ターゲットノート付き（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |

Wasm の通常最適化では、燃料計量を無効にしている場合に、単純なダイヤ形と単一入口・単一ラッチの単純なループを直接構造化する。
ダイヤ形は `if`、ループは `block` と `loop` で出力し、分岐先のブロック引数は並列代入する。
直接構造化の条件を満たさない複数ブロック関数は、`pc` と `br_table` でディスパッチする。
公開 ABI とホストインポートは維持する（[ADR 0046](adr/0046-wasm-structured-simple-control-flow.md)）。

組み込み向け実行資源管理として `CompileOptions::limits: ResourceLimits`（既定 `MeteringMode::Disabled`、無追加命令）を備え、`Aggregated` または `Exact` 指定時には関数入口、ループバックエッジ、非末尾再帰（末尾呼び出しは深さ加算 `+0`）、および割り当て前検証を計量し、超過時は状態コード（`1 = StepLimitExceeded`、`2 = DepthLimitExceeded`、`3 = CyclicThunk`、`4 = HeapLimitExceeded`、`5 = HostEffectError`、`6 = NumericOverflow`）を記録して `TrapMode::WasmTrap` ではトラップ、ネイティブ向けの `TrapMode::StructuredError` ではシグナルを出さず安全に戻る（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0019](adr/0019-general-letrec-and-updatable-thunks.md)）。
あわせて `HostDispatchMode::{ContextTable, DirectExtern}`、`CompileOptions::symbol_prefix`、`__mimoid_alloc`、`__mimoid_dup`、`__mimoid_drop`、`__mimoid_reset_heap`、`__mimoid_set_limits`、`__mimoid_remaining_fuel`、`__mimoid_last_error`、`__mimoid_set_host_ctx`、および単一外部所有権移転規則（呼び出し元が `rc = 1` を渡して返却値を `__mimoid_drop` で解放）を公開する（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。

ネイティブ 4 ターゲットの機械語生成と Wasm コード生成では、最適化された共有ランタイムと静的データ配置を採用している。
ネイティブ 4 ターゲットでは [src/native/mod.rs](../src/native/mod.rs) の `BitSet` ベース共通 CFG 生存区間解析とリニアスキャン割り付け器（`allocate_linear_scan` および `allocate_linear_scan_excluding`）を用い（[ADR 0007](adr/0007-native-linear-scan-regalloc.md)、[ADR 0031](adr/0031-symbol-interning-and-dense-compiler-tables.md)）、`.text` 内 PC 相対の $O(1)$ ジャンプテーブル型 `__mimoid_dispatch` とバウンス専用アダプタ `__mimoid_apply_bounce` を備える（[ADR 0027](adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)、[ADR 0032](adr/0032-cps-trampoline-frame-consolidation.md)）。
インライン `DropReuse` 高速経路と 0 捕捉 `MakeClosure` の静的データ配置（ネイティブでは `immortal_vregs` 対象外を `.rodata` に、Wasm では静的データ領域に配置）はネイティブ 4 ターゲットと Wasm の双方に備え、AArch64 バックエンドでは比較分岐融合、フォールスルー省略、12 ビット即値演算展開、および `allocate_linear_scan_excluding` による即値吸収済み `ConstInt` レジスタ非物質化を行う（[ADR 0027](adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)、[ADR 0030](adr/0030-mssa-dce-reassociation-and-valtype-propagation.md)）。
AArch64 は `x13` と `x14`（caller-saved）および `x19`–`x28`（callee-saved）へ、x86_64 は `R10` と `R11` および `RBX` と `R12`–`R15` へ仮想レジスタを割り当て、呼出しを跨ぐ区間や事後参照オペランドは callee-saved またはスピルスロットへ配置し、ブロック遷移および多引数転送は並列コピー解決で整合を保つ。

## CLI とスタンドアロンコンパイラ生成（`scripts/build-compiler.sh`）

`mimoid compile <input|-> -o <out> [--input-format <auto|ast|ast-cbor|mcore-ir>] [--link-mcor <path>]... [--target <triple>] [--emit <auto|exe|obj|staticlib|sharedlib>] [--linker <internal|mold>] [--link-input <path>] [--link-arg <arg>] [--mimoid-link <path>] [--source <file.emet>] [--parser <emet-parse>] [--dump-mcore] [--dump-mssa] [--stats] [--profile] [--profile-json] [--no-tail-call] [--no-opt]` は、`MCOR` バイナリ形式の `mcore-ir v1/v2` モジュール（`--link-mcor` による複数バイナリ静的リンクを含む）、単体 Emet モジュール、またはインポート付き Emet モジュールをコンパイルする（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)、[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)）。
`--dump-mcore` および `--dump-mssa` のいずれも指定されないとき、`mimoid compile` は `opts.emit_ir_dumps = false` で実行して不要な IR 文字列整形を省く（ライブラリ既定の `CompileOptions::default().emit_ir_dumps = true` は維持、[ADR 0027](adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)）。
`--profile` または `--profile-json` を指定した場合は、[src/profiler.rs](../src/profiler.rs) によってパス別所要マイクロ秒（非 WASI `wasm32` でも安全に `0` を返すガード付き）、IR サマリ `IrProfileSummary`、および Wasm セクションとネイティブシンボルカテゴリ別サイズ内訳を stderr へ出力する（[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)）。

`mimoid link <in1.mcor> [<in2.mcor> ...] -o <out.mcor|->` は、複数の `MCOR` バイナリを決定論的に連結した単一の `MCOR` バイナリを生成する（[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)）。
`--input-format auto` では先頭 4 バイトが `b"MCOR"` であればバイナリ `mcore-ir` として処理し、`b"MCOR"` 以外の入力で `--no-default-features` ビルド時または廃止済み `mcore-ir` JSON（`schema_version` のみを持ち `decls` を持たない入力）が渡された場合、ならびに `--input-format mcore-ir` へ非 `MCOR` 入力や `--source` と `--parser` の併用が渡された場合は終了コード `2` で拒否する（[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)）。
`emet-frontend` 有効時は `mimoid lower-emet <input|-> -o <out.mcore|-> [--input-format <ast|ast-cbor>] [--source <file.emet>] [--parser <emet-parse>]` で Emet AST を `MCOR` バイナリ形式の `mcore-ir v1` へ変換でき、`--no-default-features` ビルド時に `ast` 入力や `lower-emet` が渡された場合は終了コード `2` で拒否する。

`--input-format ast-cbor` は Emet AST 1 モジュールを標準入力またはファイルから逐次復号する。
入力は `decls` に配列を持つマップで、確定長または不定長の配列、マップ、UTF-8 テキスト文字列を受け付ける。
CLI は復号した項目の後で EOF を確認してから出力する。
途中の EOF、不正な CBOR、末尾の余分なデータは終了コード 1 を返す。
`--link-mcor` との併用や `emet-frontend` の無効時は終了コード 2 を返す（[ADR 0035](adr/0035-streaming-cbor-ast-input.md)）。

既定の `--linker internal` では、外部リンカを使わずにコード出力を生成する。
ネイティブ 4 ターゲットかつ `--emit auto` または `--emit exe` の出力には Unix 上で実行権限（`0o755`）を付与し、`--emit obj`、`--emit staticlib`、`--emit sharedlib`、および `wasm32-*` ターゲットには実行権限を付けない（[ADR 0017](adr/0017-tail-resumptive-unit-args-and-showcase-alignment.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
`--linker mold` を指定した場合は、一時 `.o` ファイル（`EmitKind::Obj`）を生成したうえで独立バイナリ `mimoid-link`（`linker/Cargo.toml`、`rui314/mold` 固定リビジョン利用）をサブプロセス起動してリンクする（[ADR 0010](adr/0010-mold-native-link-boundary.md)）。
Wasm ホスト実行、`wasm32-*` ターゲット、`--emit obj`、`--emit staticlib`、および `--emit sharedlib` との併用、`--linker internal` と `--link-input` や `--link-arg` の併用、ならびに `mimoid-link` 未検出時は無断フォールバックせず非ゼロ終了エラーを返す。

コード生成とフロントエンド実行時の安全保証として、`--no-tail-call` 指定時も Wasm の `return_call` 出力を抑止しつつ自動トランポリン変換を発動させることでスタック安全性を維持する（[ADR 0004](adr/0004-auto-trampoline-fallback.md)、[ADR 0014](adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。
また [src/wasm.rs](../src/wasm.rs)、[src/native/aarch64.rs](../src/native/aarch64.rs)、および [src/native/x86_64.rs](../src/native/x86_64.rs) は未定義関数の直接呼び出しと末尾呼び出しをコンパイルエラー（`unknown function '...'` または `unknown tail callee '...'`）として拒否する（[ADR 0024](adr/0024-native-callee-guard-and-six-language-sample-parity.md)）。
`sh scripts/build-compiler.sh` を実行すると、`target/compiler/` にネイティブパーサ `emet-parse`、ネイティブバックエンド `mimoid`、WASI 版バックエンド `mimoid.wasm`、および統合ドライバ `emetc`（`--wasm-compiler` で `mimoid.wasm` 経由の実行に切り替え可能）が生成される（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0003](adr/0003-tier1-build-targets.md)）。

## `libpeghs` 組み込み 6 言語フロントエンド（`languages/`、`scripts/fetch-libpeghs.sh`、`scripts/build-languages.sh`）

Emet 外の 6 言語（Haskell、Scala 3、OCaml 5、F# 8、Koka 3、Idris 2）については、ルートワークスペースから分離した `languages/common`（`mimoid-lang-common`）および言語別独立クレート `languages/{haskell,scala3,ocaml,fsharp,koka,idris2}` を置き、`libpeghs v0.1.0-rc10`（`tett23/peg-hs`）と内蔵 `.hpeg` 文法（`grammar/*.hpeg`）を用いて外部公式コンパイラや `peg-hs` CLI なしに `FrontendCoreModule` へ低下してコンパイルする（[ADR 0023](adr/0023-peghs-libpeghs-language-frontends.md)、[ADR 0024](adr/0024-native-callee-guard-and-six-language-sample-parity.md)）。
`sh scripts/fetch-libpeghs.sh` はプラットフォームに応じた `libpeghs` アーカイブを取得して `SHA256SUMS` 検証のうえキャッシュ（既定 `languages/.libpeghs/0.1.0-rc10`、または `PEG_HS_SRC` からのソースビルド）へ展開し、`sh scripts/build-languages.sh` が各言語ディレクトリ内の `target/release/` へ単体バイナリ `mimoid-{hs,scala3,ocaml,fsharp,koka,idris2}`（入力ソース複数指定時の `link_frontend_modules` 結合、標準出力ホストシムリンク、および `--emit auto|exe|obj|staticlib|sharedlib|mcor` 対応）を生成する。

Haskell のフロントエンド（`mimoid-hs`）は、下ろしの前に、入力の全てのモジュールと、それらが取り込む標準のライブラリのモジュールを、取り込みの順にまとめて型検査する（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
推論は Haskell 98 の Hindley-Milner と単一引数の型クラスで、型の不一致、インスタンスの欠落、シグネチャより一般でない定義、数のクラスの既定（`Int`、次に `Double`）で決まらない曖昧な型変数、無限の型をエラーにする。
型のエラーがあると、コンパイルはエラーで止まり、出力を書かない。
入力に無い利用者のモジュールを取り込むと、`unknown module '<名前>'` のエラーになる。
明示した `import Prelude` や `import qualified Prelude as P` があると、GHC と同じく暗黙の `Prelude` の取り込みは無くなる。
`deriving` の `Eq`、`Ord`、`Show` は、インスタンスの宣言を生成して検査する。ほかのクラスの `deriving` はエラーになる。
入れ子の `forall` で量化した型変数は、どの型とも一致するものとして扱う。

名前は型の検査で解決し、解決できない名前はコンパイルのエラーにする（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
名前は、局所の束縛、そのモジュールの最上位の定義、取り込んだモジュールの公開の名前の順に探す。
どれにも見つからない名前は、関数の呼び出し、値としての参照、演算子、バッククォートの中置のいずれで使っても `unknown function '<名前>'` のエラーになる。
`M.noSuchFn` のような修飾した名前も同じ扱いで、別名 `M` が指すモジュールに公開の名前が無ければエラーになる。
エラーのとき、`mimoid-hs` は 1 で終わり、実行ファイルも MCOR も書かない。

利用者のモジュールから取り込んだ名前は、`import` の形に応じて解決する。
`import M (f)` は列挙した名前だけを、`import M` と `import M hiding (...)` は全ての修飾しない名前を、そのモジュールの公開の名前として扱う。
`import qualified M as L` や `import M qualified as L` の後の `L.f` は、修飾を外した `f` の公開の名前を指す。

`prim'` で始まる名前は標準のライブラリのために予約し、利用者のソースが型の宣言、関数の定義の左辺、ラムダのパターン、`do` の束縛でこの名前を定義するとコンパイルのエラー（`reserved name '<名前>'`）にする。

標準のライブラリは Haskell のソースで書いて `languages/haskell/lib/` に置き、バイナリに埋め込む。
下ろしは、利用者のモジュールと、それらが取り込む標準のライブラリのモジュールを、一つのモジュールにまとめて下ろす。
定義の無い型の宣言は、`prim'` で始まる予約の組み込みだけに許し、下ろしが中間表現の演算（整数と浮動小数点数の演算、参照、配列、バイト列、例外、`rt_putstr`）で実装する。
`prim'` で始まらない名前に定義が無いと、標準のライブラリの中でもエラーになる。
`Double` の `show` は GHC と同じ形にする。元の数に読み戻せる最短の桁を、`0.1` 以上 `10^7` 未満では小数で、ほかでは指数で書く。

標準のライブラリは、`Prelude` のほかに次のモジュールを持ち、peg-runtime と既存のプログラムが使う名前を公開する（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
`Prelude` の `foldMap` と `mconcat` はリストだけに定義し、`Foldable` のクラスは持たない。

| モジュール | 作り |
| --- | --- |
| `Control.Monad`、`Control.Exception`、`Control.Monad.State.Strict`、`Data.Char`、`Data.IORef` | 既存のプログラムが使う関数を置く。`IORef` は中間表現の参照で作る。 |
| `Control.Monad.ST`、`Control.Monad.ST.Unsafe`、`Data.STRef` | `ST s a` は `IO a` の `newtype` で、`runST` はその動作を値が要る所で実行する。`STRef` は `IORef` の `newtype` である。型の引数 `s` で状態のスレッドを分けることは検査しない。 |
| `Data.Map.Strict`、`Data.IntMap.Strict`、`Data.Set`、`Data.IntSet` | `Data.Map.Internal` と `Data.Set.Internal` の重み平衡木（containers と同じく delta = 3、ratio = 2）で作る。`IntMap` と `IntSet` は、`Int` を鍵にした木の `newtype` である。`Data.Map.Strict` と `Data.IntMap.Strict` は値を評価してから入れる。`union` は、両方にある鍵では左の値を残す。 |
| `Data.ByteString`、`Data.ByteString.Internal`、`Data.ByteString.Lazy`、`Data.ByteString.Builder` | `ByteString` は、ずらした位置を持たない中間表現のバイト列そのもので、作った後に書き換えない。`take` と `stripPrefix` は写しを作る。遅延の `ByteString` は正格のものの `newtype`、`Builder` はバイトの差分リストである。 |
| `Data.Text`、`Data.Text.Internal`、`Data.Text.Array`、`Data.Text.Unsafe` | `Text` は、text の版 2 と同じく、UTF-8 のバイト列（`Data.Text.Array` の `Array`、`ByteString` の別名）と開始の位置とバイトの数を持つ構築子 `Text` である。`pack` はサロゲートの符号位置を U+FFFD にする。`break` と `Data.Text.Unsafe` の `takeWord8`、`dropWord8` はバイト列を共有する。 |
| `Data.Text.Encoding`、`Data.Text.Encoding.Error` | Unicode 標準の表 3-7 に合うバイトの並びを、正しい UTF-8 とする。`decodeUtf8Lenient` は、正しくない並びの最大の部分ごとに U+FFFD を置く。 |
| `Data.Text.Lazy`、`Data.Text.Lazy.Builder` | 遅延の `Text` は正格のものの `newtype`、`Builder` は `Text` の差分リストである。 |
| `Data.Array.Unboxed` | `UArray Int e` は、境界と中間表現の配列の組である。`listArray` は要素を評価して入れる。添字は `Int` だけである。 |
| `Data.Word` | `Word8`、`Word16`、`Word32`、`Word64` は `Int` の別名で、型の幅で桁があふれない。`Data.ByteString.Builder` の `word8` などは、幅の分の下位のビットだけを書く。 |
| `Data.List`、`Data.Maybe`、`Data.Bits`、`Numeric`、`Data.String` | `sortOn` は安定な併合整列で、鍵を要素ごとに一度だけ計算する。`Data.Bits` の演算は `Int` だけに定義する。 |
| `GHC.Exts`、`Unsafe.Coerce` | `Any` は値の無い型で、`unsafeCoerce` は値を変えない。 |

下ろしは推論の結果に従う（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
型クラスは辞書で渡す。
インスタンスごとに辞書を作る関数とメソッドの関数を置き、クラスの制約を持つ最上位の関数は辞書を引数に取る。
名前の各出現には、推論した型に合う辞書を渡す。辞書のインスタンスが決まっていれば、そのインスタンスのメソッドの関数を直接呼ぶ。
`pure` と `return` は、推論した型の `Monad` のインスタンスのものを使う。
`do` は、そのブロックの型の `Monad` の辞書の `>>=` と `>>` に下ろす。ただし `IO` の `do` は、`IO` のインスタンスの `>>=` を展開した形に下ろす。
`do` の束縛のパターンが合わないと、そのモナドに `MonadFail` のインスタンスがあればその `fail` を呼び、無ければ実行時のエラーを起こす。
文字列のリテラルは文字のリスト（`[Char]`）にする。ただし `{-# LANGUAGE OverloadedStrings #-}` のあるモジュールでは、`Data.String` の `IsString` のインスタンスの `fromString` を文字のリストに適用した値にする。
値は遅延して評価する。関数の引数、構築子の欄、`let` と `where` の束縛はサンクにし、値が要る所で評価する。
`Int`、`Double`、`Char` の値は、生の 64 ビットの値を一つの欄に持つ箱（GHC の `I#`、`D#`、`C#` に当たる構築子 `_HsI`、`_HsD`、`_HsC`）に入れる。
箱の欄の型は、`Int` と `Char` では `Scalar`、`Double` では `Float64` とする。
バックエンドは、型が `Unknown` の値でも、値が 8 の倍数でヒープのアドレスの範囲にあればポインタとして参照の数を増減し評価するため、生の値をサンク、構築子の欄、多相の位置に置くと値が壊れるか、プログラムが落ちる。
箱に入れた値はヒープのオブジェクトなので、この誤認は起きない。この方法は、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md) が `HostOpaque` の値を箱に入れるのと同じである。
`prim'` の整数、浮動小数点数、文字の組み込みと、数と文字のリテラルのパターンの照合は、引数を評価して箱を開け、結果を箱に入れる。比較の結果の `Bool` は箱に入れない。
`Bool` と `()` は、どちらのバックエンドでもヒープのアドレスの範囲より小さい値なので、箱に入れない。
引数の無い最上位の定義は共有せず、参照するたびに評価する。
構築子で作った値は、バックエンドの欄の再利用（`DropReuse`）の対象から外す。バックエンドの参照の数は、サンクと変数で共有した値を数えないため、再利用すると共有した値を書き換える。
捕まえられなかった例外は、プログラムを実行時のトラップで止め、0 でない状態で終わらせる。ネイティブのバックエンドは捕まえられなかった例外から 0 で戻るため、下ろしは入口の関数で例外を捕まえて、自身を参照するサンクを評価する。

Haskell のフロントエンド（`mimoid-hs`）は、peg-hs が生成するパーサーと peg-runtime が使う次の構文を読む（[ADR 0048](adr/0048-haskell-syntax-for-peg-hs-generated-parsers.md)）。

- 構築子の引数は、`data` と `newtype` の宣言の行より深く字下げした位置だけで読む。宣言の行と同じか浅い字下げの次の行は、次の宣言である。
- `data`、`newtype`、`type`、`class` の型の引数と `instance` の型も、宣言の行より深く字下げした位置だけで読む。このため、構築子の無い `data T a` の次の行の型の宣言は、次の宣言として読む（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
- 型の位置の `[]` は、リストの型構築子である（`instance Functor []`）。
- `deriving` のクラス名は、修飾した名前（`P.Eq`）でもよい。
- 修飾した演算子（`P..`、`P.<*>`、`P.==`）は、中置と区間 `(P.op)` の両方で使える。
- 構築子の引数とレコードのフィールドの型は、正格の印 `!` を付けてよい。構築子の引数は構築の前に評価されるので、下ろしは印を捨てる。
- 型は `forall s.` で量化してよい。量化は型の検査に使わない。
- レコードの構築 `C {f = e}`、更新 `e {f = e'}`、パターン `C {f = p}` を読む。
- as パターン `v@p` を読む。
- `case` の選択肢より浅く字下げした `where` は、`case` を含む関数の `where` として読む。
- 関数の定義と `case` の選択肢の `where` は、その定義か選択肢の行の字下げより深い位置だけで読む。このため、`where` を持つ選択肢の後の、選択肢より浅い `where` は、`case` を含む関数の `where` として読む。

これらの構文は次のように下ろす。

- 修飾した名前と演算子は、`import` が持ち込んだ修飾（モジュールの名前と `as` の名前）を外した名前に解決する。構築子とレコードのフィールドは、修飾を外した名前で探す。変数と演算子は、修飾が標準のライブラリのモジュールのものなら修飾を外した名前で組み込みの照合を探し、利用者のモジュールのものなら修飾を外した名前の公開の関数を呼ぶ。標準のライブラリの修飾で組み込みの照合に無い名前は、上に書いたとおり `unknown function` のエラーになる。また、下ろしが修飾した名前で照合する `Data.Map`、`Data.Map.Strict`、`Data.Set` の修飾は外さない。
- レコードの構築は、フィールドを宣言の順に並べた構築子の適用になる。指定しなかったフィールドがあると、構築子の引数は構築の前に評価されるので、構築のときに `ErrorCall` を投げる。更新は、指定したフィールドを全て持つ構築子ごとに値を分解し、そのフィールドだけを差し替えて組み直す。パターンは、指定したフィールドの位置にそのパターンを、他の位置に `_` を置いた構築子のパターンになる。レコードの構文で宣言しなかった構築子には、`C {}` だけを使える。
- `do` の中の `p <- e` で `p` が変数の他のパターン（タプル、構築子、`_`）のときは、受け取った値を `p` と照合し、`p` の変数を後の文に束縛する。照合に失敗したときは `ErrorCall` を投げて止まる。

peg-hs `6643a41` の `peg-hs gen` が Emet の文法から作るモジュールと、同じ版の peg-runtime の `Peg/Runtime/Internal.hs` を `mimoid-hs` が構文エラーなしに読むかは、`sh scripts/check-peg-hs-syntax.sh <peg-hs のクローン> <Emet.hpeg> [<peg-hs の CLI>]` で確かめる。
同じ版の peg-runtime の `src` の全てのモジュール（ファイルと標準出力に書く `hPutCbor` を除く）と、Emet の文法から作るモジュールを入力にした `mimoid-hs --emit mcor` が 0 で終わるか（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md) の A2）は、`sh scripts/check-peg-runtime-mcor.sh <peg-hs のクローン> <Emet.hpeg> [<peg-hs の CLI>]` で確かめる。

Scala 3、F#、OCaml、Idris 2、Koka のフロントエンドは、下ろし方を持たない宣言を捨てずに、コンパイルのエラーにする（[ADR 0051](adr/0051-report-unsupported-declarations-in-language-frontends.md)）。
宣言の並びを走査する箇所は、届いた宣言を、下ろす宣言、コードを出さない宣言（型の別名、型の宣言、`import`、`open`、結合の宣言、処理系への指示、`data` のように構築子を登録するだけの宣言、本体の定義を持たない `class` など、Idris 2 の `failing` の塊）、下ろせない宣言に分け、ソースで最初の下ろせない宣言を `` <ファイル>:<行>:<列>: unsupported declaration `<規則の名前>` `` の形で報告する。
このとき CLI は 1 で終わり、出力ファイルを作らない。
CLI は、構文エラーなど `compile_source` が返す他のエラーにも `<ファイル>: ` を頭に付ける。

Scala 3、F#、OCaml、Idris 2、Koka のフロントエンドは、全ての記号をモジュールの完全な名前で修飾し、名前を全ての入力ファイルの公開の名前の表から解決する（[ADR 0052](adr/0052-module-qualified-symbols-and-import-resolution.md)）。
モジュールの名前は、Scala 3 では `package` の句と囲む `object`、F# では `namespace` と `module`、Idris 2 と Koka では `module` の見出し（無ければファイルの名前）、OCaml ではファイルの名前の頭を大文字にしたものである。
関数と構築子の記号はモジュールの名前で修飾し、ラムダなど下ろしが作る名前は `<モジュール>__f<入力の番号>__<名前>` の形にする。
構築子のタグは修飾した名前から作り、組み込みの構築子（`None`、`Some`、`Just`、`Nil` など）のタグは変えない。
CLI は、全ての入力を構文解析し、各ファイルの公開の名前を集めて表を作ってから、各ファイルを下ろす。
修飾しない名前は、局所の束縛、同じモジュール、`import` と `open` で持ち込んだ名前、同じパッケージや名前空間のほかのファイル、組み込みの名前の順に探す。
同じ強さで二つのモジュールから持ち込んだ名前を使うと `ambiguous name` のエラーに、どこにも見つからない名前は `` <行>:<列>: unresolved name `<名前>` `` のエラーになり、推測した記号は出さない。
入力に無いモジュールを `import` や `open` で名指すと `` unknown module `<名前>` `` のエラーになる。
ただし、言語ごとに決めた標準のライブラリのモジュール（`scala.*`、`System.*`、`List`、`Prelude`、`Data.*`、`std/*` など）は、入力に同じ名前のモジュールが無ければ読み飛ばす（Koka は埋め込んだソースにも無いときだけ）。
非公開の名前（Scala 3 と F# の `private`、Idris 2 の `export` の無い定義、Koka の `pub` の無い定義）は、ほかのモジュールから見えない。

Koka のフロントエンドは、下ろしの前に式の型を検査し、多重定義と暗黙の引数を型で選ぶ（[ADR 0061](adr/0061-koka-type-directed-overloads-and-implicit-parameters.md)）。
検査は、最上位の関数の型の宣言があればそれを使い、無ければ本体から推論して一般化し、効果の行は読み飛ばす。
修飾子を付けて定義した名前（`fun int/show`）は、修飾した名前（`int/show`）のほかに、修飾しない名前（`show`）の候補にもなる。
上の順で名前が最初に見つかったところに同じ名前の関数が複数あれば、すぐには `ambiguous name` にせず、引数の型と期待する結果の型に合う候補をちょうど一つ選ぶ。
二つ以上が合えば `ambiguous name` のエラーに、一つも合わなければ `` <行>:<列>: no overload of `<名前>` for `<型>` `` のエラーになる。
修飾した名前は、その修飾子に合うモジュールか修飾子の定義だけから選び、`x.f(...)` と `x.f` は、`f(x, ...)` と `f(x)` と同じに選ぶ。
呼び出しが `?name : T` の形の引数を与えなければ、呼び出しの位置で見える `name` のうち `T` に合う定義を同じ選び方で選んで渡し、選んだ定義の暗黙の引数も再帰的に選ぶ。
この再帰は 8 段までで、超えると `` implicit parameter `?<名前>` is nested deeper than 8 `` のエラーになる。
名前で照合する組み込みの関数は、ハンドラーの節の `resume` と `resume-shallow` だけである。
上の順で同じモジュールに候補があっても、どれも合わなければ、`import` したモジュールの候補からも選ぶ。
`default/` の修飾子を持つ定義（`default/show/println`）は、ほかに合う候補が無いときだけ選ぶ。
既定の値を持つ引数（`precision : int = -21`）を呼び出しが与えなければ、定義したモジュールが作る既定の値の関数を呼んで渡す。
関数を受ける引数（`fn(x) ...`、括弧の中の `{ ... }`、呼び出しの後ろに続く関数）の本体は、呼ぶ関数を選んだ後に、その引数の型で検査する。
`int`、`float64`、`bool`、`char` 以外の型（`int64` など）の二項演算子と、文字列の `++` 以外の演算子は、`(+)` のような名前の多重定義から型で選ぶ。

Koka のフロントエンドは、標準のライブラリを、実行ファイルに埋め込んだ koka-lang/koka `6ae3355` の `lib/std` のソース（`languages/koka/lib/`、Apache License 2.0、`NOTICE`）から下ろす（[ADR 0058](adr/0058-koka-standard-library-from-source-and-top-level-values.md)）。
埋め込むのは `std/core`、`std/num`、`std/os`、`std/data`、`std/time`（構文解析できない `timezone` と `ut1` を除く）と `std/text/parse` である。
プログラムは、`std/core` を除く全てのモジュールが暗黙に `import` する `std/core` と、入力が `import` したモジュールを、推移的に得る。
入力に同じ名前のモジュールがあれば入力を使い、埋め込んだソースにも入力にも無い `std` のモジュールだけを上の決まりで読み飛ばす。
`pub import` は持ち込んだモジュールの公開の名前を再び公開し、その名前は [ADR 0061](adr/0061-koka-type-directed-overloads-and-implicit-parameters.md) の多重定義の候補になる。
ライブラリの定義は、入力を下ろした後に、呼ばれるものだけを、推移的に、そのモジュールの文脈で下ろす。
`struct` は頭を大文字にした名前の構築子（`yield-context` は `YieldContext`）を定義し、構築子が一つの型の名前の付いたフィールドは `<型>/<フィールド>` の取り出しの関数になる。
`std/core/types` のリスト、`maybe`、組の構築子は、組み込みの構築子のタグを使う。

埋め込んだソースの `extern` は、修飾した Koka の名前（`std/core/int/int-add`）で `languages/koka/src/externs.rs` の表を引き、mimoid の組み込みの演算を組み合わせた関数に下ろす。
表に無い `extern` は、それを呼ぶ式か関数の値として使う式で `` <行>:<列>: unsupported extern `<名前>` `` のエラーになり、使わなければ下ろせる。
入力のファイルの `extern` は、下ろせない宣言である。
`std/core/hnd` の `yielding` は常に偽であり、ハンドラーは [ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md) のハンドラーに下ろす。
`finally(fin, action)` は Koka のソースから下ろさず、`action` が正常に戻るときと例外で抜けるときの両方で `fin` を一度だけ呼び、例外で抜けるときは `fin` の後に同じ例外を投げ直す（[ADR 0065](adr/0065-koka-int-finally-and-float-show-match-koka.md)）。
ハンドラーの操作が再開せずに抜けるときは、`fin` は走らない。
`std/core/exn` の `throw-exn` は mimoid の例外を投げ、`final ctl throw-exn` の節はそれを捕まえる。
`int` は常に mimoid の正確な整数（`ExactInt`）であり、上限は `2^4096` である（[ADR 0065](adr/0065-koka-int-finally-and-float-show-match-koka.md)）。
`int` の演算は、二つの値がともに即値なら 64 ビットの演算で、そうでなければ正確な整数の演算で計算する。
`int` を `int64`、`int32`、`ssize_t`、`char` などに変える `extern` は、値を 64 ビットの範囲に丸めてから渡し、それらから `int` を返す `extern` の結果は正確な整数にする。
`int` の `/` と `%` は、`std/core/int` の `(/)` と `(%)` と同じユークリッドの除算であり、0 での除算は商が 0、余りが割られる数になる。
`int64` の演算は 64 ビットで、`int32` の演算は 32 ビットで折り返す。
`float64` の `show-fixedx` と `show-expx` は、koka-lang/koka `6ae3355` の `kk_double_show_fixed` と `kk_double_show_exp` と同じ文字列を返す（[ADR 0065](adr/0065-koka-int-finally-and-float-show-match-koka.md)）。
精度が負のときは、読み戻すと元の値になる最短の指数表記の桁を使い、値の 2 進の正確な値を正確な整数で偶数への丸めをする。

最上位の `val x = e` は、引数を持たない関数 `x` として名前を持つ。
入口（`main`）を持つプログラムでは、入口が `main` の前に、入力の全ての `val` と、プログラムが読むライブラリの `val` の右辺を、モジュールの依存の順と宣言の順に、ちょうど一度だけ評価する。
`val` は、入口が置く末尾で再開するハンドラーの操作で読み、入口のほかの関数は外へ公開しない。
入口を持たないプログラムでは、`val` を読むたびに右辺を評価し、右辺が純粋でない `val` を読む式は `` <行>:<列>: unsupported expression `<名前>` `` のエラーになる。
右辺が純粋とは、`fn`、ハンドラー、`with`、`var`、局所の関数を含まず、右辺の名前が全て、構築子、`True`、`False`、または同じモジュールの定義のうち効果の無い（`total` の）結果の型を宣言した関数か `extern`、同じく純粋な `val` であることである。

OCaml のフロントエンドは、修飾も `open` も無い構築子が上の順で見つからないとき、全ての入力のモジュールに同じ名前の公開の構築子が一つだけあれば、その構築子に解決する（[ADR 0054](adr/0054-ocaml-constructors-from-other-modules-without-qualification.md)）。
二つ以上あれば `` ambiguous constructor `<名前>` `` のエラーにし、候補のモジュールを名前の順に添える。
この段は、関数と値の名前、レコードのフィールドには使わない。

OCaml、F#、Idris 2、Scala 3 のフロントエンドは、入れ子のモジュールと名前空間を下ろす（[ADR 0056](adr/0056-nested-modules-and-namespaces-in-language-frontends.md)）。
下ろす形は、OCaml の `module M = struct ... end` と `module M : S = struct ... end`、F# の `namespace`（一つのファイルに複数、`namespace rec`、`namespace global`）と入れ子の `module M =`、Idris 2 の `namespace N`、Scala 3 の `object` の中の `object` と `package a { ... }` である。
入れ子のモジュールの完全な名前は、外のモジュールの完全な名前に入れ子の名前を足したもので、中の定義の記号と構築子のタグはこの名前で修飾する。
F# の `namespace` も `module` の見出しも無いファイルは、ファイル名の語幹の先頭を大文字にした名前のモジュールになる。
修飾しない名前は、今いるモジュールから外側のモジュールへ順に探し、内側の名前が外側の名前を隠す。
修飾した参照 `N.f` の `N` は、今いるモジュールから外側へ順に入れ子のモジュールを探してから、上の順で探す。
入れ子の中の `open` と `import` は、その入れ子の終わりまで効く。
Idris 2 の同じファイルの二つの `namespace` が同じ名前を定義し、修飾せずに使うと `ambiguous name` のエラーになる。
F# の `[<AutoOpen>]` を付けた `module` は、外の `namespace` か `module` を `open` すると一緒に `open` され、同じ名前空間のほかのファイルからは `open` せずに使える。
OCaml の `include M` は、`M` が入力か入れ子のモジュールなら `M` の公開の名前を今のモジュールの名前として `M` の記号のまま持ち込み、`include struct ... end` は中の定義を今のモジュールに直接書いたものとして下ろす。
OCaml のシグネチャと F# の `[<RequireQualifiedAccess>]` は、公開の範囲と修飾の強制に使わない。
OCaml のファンクター、`module rec`、第一級のモジュールは、下ろせない宣言のまま残る。

Idris 2 のフロントエンドは、下ろす前に、最上位の定義、実装のメソッド、既定のメソッドの本体を、宣言の型に照らして検査する（[ADR 0057](adr/0057-type-checking-for-idris2-records-and-interfaces.md)）。
型の項、単一化、`interface` の実装の解決は、言語に依らない共通の部品（`languages/common/src/types.rs`）に置く。
暗黙の引数は単一化で決めるメタ変数にし、決まらない整数のリテラルは `Int` に、決まらないリストの構文は `List` にする。
型の中の関数の呼び出しは、一つの節の `Type` を返す定義を一段だけ展開し、ほかは型の検査を諦めて「決まらない」型にする。
決まらない型の式は今までどおり下ろす。
型の引数（`(a : Type)`、`{a : Type}`）と多重度 `0` の引数（`(0 n : Nat)`）は、下ろした関数の引数に含めず、呼び出しでも渡さない。
宣言と食い違う型が分かった式は `<行>:<列>: type mismatch` のエラーに、レコードのフィールドかメソッドの選択に要る型が決まらない式は `` <行>:<列>: cannot determine the type for `<名前>` `` のエラーに、当てはまる実装の無い制約は `` <行>:<列>: no implementation of `<interface>` for `<型>` `` のエラーになる。

Idris 2 の `record` は、構築子が一つの `data` と、フィールドごとの射影の関数に下ろす。
`constructor` の節が無い `record` の構築子は、ソースから名指せない `__mk<R>` である。
`f r`、`r.f`、`(.f)`、`R.f` と更新 `{ f := v, g $= h } r` は、`r` の型の `record` を選ぶ。
暗黙のフィールド（`{x : T}`）を持つ `record` と、入れ子の更新（`{ a.b := v }`）は下ろさない。

Idris 2 の `interface` は、親の辞書とメソッドを順に並べた辞書の構築子に下ろす。
実装は、制約の辞書を受け取って辞書を返す関数に、制約を持つ関数は辞書を先頭の引数で受け取る関数に下ろす。
メソッドの呼び出しと制約を持つ関数の呼び出しは、検査した型から解決した辞書を使う。
名前を付けた実装（`[name]`）は `@{name}` で明示したときだけ使い、実装が定義しないメソッドには既定の実装を入れる。
宣言した `interface` のメソッドは、同じ名前の組み込みの関数（`show`、`pure` など）より先に見つかる。
ほかのモジュールの公開の `interface`、実装、`record`、関数の型も、名前の表で渡して解決に使う。
プログラムが宣言していない `interface`（`Show` など）の実装は、下ろせない宣言のまま残る。

Idris 2 の `parameters` と `using` の塊は、中の定義に引数と制約を足した最上位の定義として下ろす（[ADR 0062](adr/0062-idris2-parameters-blocks-and-determining-parameters.md)）。
`parameters` の塊の中の定義は、塊の引数を宣言の型の先頭に持ち、明示の引数は明示の引数に、暗黙の引数は暗黙の引数に、`auto` の引数は制約になる。
入れ子の塊では、外の塊の引数が内の塊の引数より前に来る。
塊の外からの呼び出しは塊の明示の引数を明示して渡し、塊の中の呼び出しは、呼び出す側と呼ばれる側が共に入る塊の明示の引数を、同じ順に先頭に渡す。
型の引数と多重度 `0` の引数は、ほかの引数と同じく、下ろした関数の引数に含めない。
`using` の塊の中の宣言は、塊の `名前 : 型` のうち名前が宣言の型に現れるものを多重度 `0` の暗黙の引数に、塊の制約のうち変数が宣言の型に現れるものを宣言の制約にする。
塊の中に置けるのは関数の型の宣言と定義と、コードを出さない宣言だけで、`data`、`record`、`interface`、実装などは下ろせない宣言として報告する。
節の引数が宣言の型の明示の引数より少ない一つの節の定義（`sh = show`）は、残りの引数に右辺を適用する関数として下ろす。

決定の引数（`| a`）を持つ Idris 2 の `interface` は、ほかの `interface` と同じく辞書の型に下ろす（[ADR 0062](adr/0062-idris2-parameters-blocks-and-determining-parameters.md)）。
その制約は、決定の引数の位置の型だけで実装を選び、ほかの引数の型を選んだ実装の頭から単一化で決める。
使う定義の宣言の制約に、決定の引数の位置の型が同じものがあれば、実装より先にその制約の辞書を選ぶ。
決定の引数の位置の型に当てはまる実装が二つ以上あれば、使う箇所で `` <行>:<列>: ambiguous implementation of `<interface>` for `<型>` `` のエラーにし、使わなければエラーにしない。

6 言語のフロントエンドは、入れ子の深い構文木と、UTF-8 でないソースを受け付ける（[ADR 0059](adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md)）。
`libpeghs` が返す構文木の JSON は、入れ子の段数に上限を持たない専用の読み手（`languages/common/src/peghs.rs` の `read_cst_json`）で読み、構文木の形でない JSON はエラーにする。
外から来る JSON の 512 段の上限（[ADR 0026](adr/0026-independent-coverage-fuzzing-and-input-hardening.md)）は変えない。
CLI と `compile_program` は、構文解析から下ろしまでを 512 MiB のスタックを持つスレッドで動かし、構文木の節は再帰せずに捨てる。
OCaml のフロントエンドは、256 個を超える式を並べた `;` の並びを半分ずつに分けて下ろし、式の入れ子を mimoid の中間表現の上限（4096 段）の内に収める。
CLI は、UTF-8 として正しくないソースを Latin-1 として読み、各バイトを同じ番号の文字にした文字列を構文解析に渡す。
このとき、`<ファイル>: warning: decoded as Latin-1` を、ファイルごとに一回の実行で一度だけ標準エラーに出す。
OCaml のフロントエンドは、Latin-1 として読んだファイルの文字と文字列のリテラルを元のバイトに戻し、`print_char` は 1 バイトを書く。
ほかの言語は、リテラルを読み替えた後の文字のまま扱う。

F#、Idris 2、Koka、Scala 3 の文法は、ライブラリの検査で構文解析を通らなかった次の構文を読む（[ADR 0060](adr/0060-grammar-gaps-found-by-the-library-trial.md)）。
足した構文は、同じ意味の今ある構文と同じに下ろし、足した構文を使わないソースの構文木は変わらない。
同じ ADR の Haskell の再エクスポート（`module M (module N)`）は、まだ読まない。

- F#: `else` の次の行の `if` の後に同じ字下げの文が続くときは、その `if` を `else` の本体のブロックの最初の文として読む。文が続かないときは、今までどおり `elif` の枝として読む。
- F#: 能動パターンの名前は、括弧と `|` のあいだに空白を置いてよい（`let ( |A|B| ) n = ...`、シグネチャの `val ( |A|B| ) : ...`）。
- Idris 2: `let` で束縛する局所の関数の節は、`let` の列より右の `where` のブロックを持ってよい（`do` の中と、`let ... in` の両方）。
- Koka: `with override<...>` は、効果の注釈を持つハンドラーとして読む。
- Koka: 字下げを戻した行から始まる `fn(...)` は、直前の呼び出しの後置のラムダとして読む。その行は、`fn` と同じ列の `}` か、`fn` より浅い行で閉じる（`std/time/timezone.kk` の `(try ... fn(exn) ... })`）。
- Scala 3: 型の位置の `A with B` を、`A & B` と同じ段の複合型として読む。下ろしは、`&` と同じく型を使わない。
- Scala 3: 括弧の中では、改行の後の `(...)` と `{...}` を、直前の式に続く引数の並びとして読む。

Koka、Scala 3、F# のフロントエンドは、関数の値を渡す引数とパターンを、次のとおり下ろす（[ADR 0063](adr/0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md)）。
Koka の呼び出しの後に続く後置のラムダ（`fn(...) ...`）と中括弧の塊（`{ ... }`）は、括弧の引数の後に続く最後の引数になる。
Scala 3 の複数の引数の並びを持つ関数は、全ての並びの引数を一つの並びにした関数に下ろし、全ての並びを渡す呼び出しを一つの呼び出しに、一部の並びだけを渡す呼び出しを残りの並びを順に受け取る関数の値にする。
Scala 3 の中括弧の塊の引数（`f(41) { y => y + 1 }`）は、括弧の引数と同じに扱う。
並びの大きさは、ほかのファイルの関数には名前の表の隠れた名前（`%lists:`）で渡し、局所の `def` にも当てはめる。並びの大きさが分からないときと、引数が並びの途中で終わるときの一部の呼び出しは、`unsupported expression` のエラーにする。
F# の `let (|A|B|) x = ...` は、`A` と `B` をこのモジュールの外から見えない構築子として宣言し、節のパターン全体が能動パターンの場合だけ、定義を照合する値に当てた結果をその構築子で照合する。
照合に失敗した節は、後の節に移る。
部分の能動パターン（`(|A|_|)`）は `Some` の照合に、`Div 3 x` の `3` のような引数は値に下ろし、ほかのパターンの中の能動パターンは `unsupported pattern` のエラーにする。
Koka の呼び出しの後置と、Scala 3 の引数の並びで、下ろしが知らない種類の構文木の節は、`` <ファイル>:<行>:<列>: unsupported expression `<規則の名前>` `` のエラーにする。

## リリース用コンパイラの配布

GitHub Release は、`aarch64-apple-darwin` と `x86_64-unknown-linux-gnu` 向けに `mimoid-<tag>-<host>.tar.gz` を配布する。
各アーカイブには Emet の `emetc` と補助ファイル、および `mimoid-{hs,scala3,ocaml,fsharp,koka,idris2}` が含まれる。
各アーカイブはタグが指すコミットからビルドし、展開後に 7 言語のコンパイルで検証する。
公開前に両ホストのアーカイブと `SHA256SUMS` をリリースの下書きへ添付する（[ADR 0036](adr/0036-seven-language-compiler-release-assets.md)）。

## 回帰ベンチマーク基盤と静的命令計量

[benchmarks/](../benchmarks) 配下に 7 種類の共通ワークロード（`workloads.emet` および `workloads.json` の 6 種と、循環 `LetThunk` を用いた無限リストワークロード `cyclic_ones.emet` および `cyclic_ones.json`）、8 段階フリーリスト計測付き C ドライバ `driver.c`、および Node.js 検証ドライバ `driver.js` を備える（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)）。
`sh scripts/run-benchmarks.sh`（または軽量検証用の `--quick`）で Wasm とホストネイティブの実測値およびコンパイル統計を取得できる。
静的機械語とコンパイル内訳の計測では、[src/native/mod.rs](../src/native/mod.rs) 公開の `measure_aarch64_text_metrics` で AArch64 機械語セクションの総命令数、ロードおよびストア命令数、および分岐命令数を決定的に集計でき、`mimoid compile` に `--profile` または `--profile-json` を渡せばパス別時間と成果物サイズの内訳を本体だけで計測できる（[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)）。
初期ベースライン記録およびその後の計測スナップショットは `docs/benchmarks/` に保存する。

## CI 運用、実行時間予算、および独立ファジング（`fuzz/`、`scripts/fuzz.sh`）

CI は [ADR 0001](adr/0001-ci-docs-only-and-time-budget.md)、[ADR 0005](adr/0005-golem-style-docs-ci-skip.md)、[ADR 0025](adr/0025-per-language-independent-ci-filtering.md)、および [ADR 0026](adr/0026-independent-coverage-fuzzing-and-input-hardening.md) に基づき、`.github/workflows/docs.yml`（`adr` ジョブによる adr-guard v0.14.0 の検査。[ADR 0033](adr/0033-update-adr-guard-to-v0.14.0.md)）と `.github/workflows/ci.yml`（`changes`、`rust`、`languages` の各ジョブと `ci` ゲート）の 2 ワークフローで構成する。
`scripts/ci/changed-paths.sh`、`scripts/ci/needs-build.sh`（既定、`--languages`、および `--list`）、`scripts/ci/docs-refs.sh`、および `scripts/ci/gate.sh` により、ビルドやテストの入力として明示されていない文書ファイル（ルートおよび `languages/<lang>/` 配下直下の `README*` と `*.md` や `docs/?*` と `languages/*/docs/?*`）または独立ファジングパッケージ `fuzz/` 配下だけを変更した場合は `rust` と `languages` の両ジョブをスキップし、`changes` ジョブ内のスクリプトおよび参照検査だけは常に実行する。
`languages/<lang>/` の非文書ファイルのみを変更した場合は該当言語クレートだけ（`languages/common/` や `scripts/fetch-libpeghs.sh` または `scripts/build-languages.sh` の変更時は `common` と全 6 言語クレート）を `languages` マトリクスで検証して `rust` ジョブを省略する。
それ以外のルート変更では `rust` ジョブでフォーマット、Clippy、テスト、全 7 つの第 1 級ターゲットの `cargo check` を実行し、触れていない言語クレートは再ビルドせず、[予算一覧](budgets.md)に定めた 300 秒以内で完了する。
カバレッジ駆動ファジングはルートパッケージのゼロ外部依存制約を守るため空の `[workspace]` を持つ独立パッケージ [fuzz/Cargo.toml](../fuzz/Cargo.toml)（`fuzz_mcore_binary`、`fuzz_mcore_structured`、`fuzz_json_and_emet_ast`、`fuzz_c_abi`）と補助スクリプト [scripts/fuzz.sh](../scripts/fuzz.sh)（`build`、`--smoke`、`run`、`repro`、`list`）へ分離し、長時間の連続ファジングは通常 PR CI では実行せず、`tests/fuzz_regression_adr0026.rs`（[ADR 0026](adr/0026-independent-coverage-fuzzing-and-input-hardening.md)）の決定論的回帰テストで常時検証する。
