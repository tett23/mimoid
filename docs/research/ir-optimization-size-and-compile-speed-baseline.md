# IR 最適化、生成コードサイズ、およびコンパイル速度の計測ベースライン

本記録は、[ADR 0027](../adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md) 統合後の `main`（コミット `d3ac8e3`）を対象に、生成コードの実行性能、バイナリサイズ、IR 最適化統計、およびコンパイル速度を実測した調査報告である。
標準ベンチマークハーネスと `--stats` に加えて、`--no-opt` 比較、セクションとシンボル別のサイズ分解、公開パス API ごとのコンパイル時間計測、および生成バイナリとコンパイラ本体のサンプリングプロファイルを追加で実施した。

計測の結果、改善すべきボトルネックは 3 点に集中していた。
まず生成コードの実行性能では、非末尾再帰トランポリン 1 段あたり約 4 回のヒープ確保と、ループ内定数および未参照仮想レジスタに対するデッドコード除去不足が支配的であった。
次にバイナリサイズでは、Wasm 出力におけるカスタムセクション `mimoid.abi.v1` の未使用コンストラクタ全出力（最小規模でも固定で約 `5.9` KB）と、CPS トランポリン群によるコード膨張（ARM64 `.text` の `56.3%`）が大部分を占めていた。
さらにコンパイル速度では、`mcore::optimize_core_program` がバックエンド全体の `55.4%` を消費し、コンパイラ全体のサンプリングでは `String` キーの `BTreeMap` と `BTreeSet` に由来する `memcmp` と `malloc` が上位を占めた。

## 計測環境と追加で用意した計測手法

すべての計測は Apple Silicon ARM64（macOS、`aarch64-apple-darwin`）上で、`CARGO_INCREMENTAL=0 cargo build --release --locked` でビルドした `target/release/mimoid` を用いて行った。

既存の [run-benchmarks.sh](../../scripts/run-benchmarks.sh) と `--stats` だけでは、サイズの内訳や最適化ありとなしの正味差、さらにパスごとのコンパイル時間を切り分けられない。
そのため、既存ハーネスに加えて以下の計測手法を組み合わせた。

| 観点 | 使用した手法とツール | 測定した対象 |
| --- | --- | --- |
| 実行速度とメモリ | [run-benchmarks.sh](../../scripts/run-benchmarks.sh)（Wasm: `node` と [driver.js](../../benchmarks/driver.js)、Native: `cc -O2` と [driver.c](../../benchmarks/driver.c)） | [workloads.json](../../benchmarks/workloads.json) 6 題と [cyclic_ones.json](../../benchmarks/cyclic_ones.json) 1 題 |
| 最適化の正味寄与 | `--no-opt` との A/B 比較（実行結果、サイズ、`--stats`、`--dump-mssa` 集計） | `workloads.json` と [showcase.emet](../../examples/showcase.emet) |
| バイナリサイズ構造 | Wasm バイナリのセクション別および関数番号別分解、ARM64 `.o` の `size -m`、`nm -n`、`otool -tV` | `workloads.json` 出力の `.wasm` と `.o`、および後述の分岐 50 段入力 `big_50` |
| 生成コードの負荷集中箇所 | `/usr/bin/sample`（Native 反復実行）、`node --cpu-prof`（Wasm、`200` us 間隔）、`otool -tV` 逆アセンブリ | `ADR 0027` 後に残存するホット関数とループ命令列 |
| コンパイル速度と規模特性 | 外部 Rust 計測バイナリ `pass_bench` による `1x`〜`250x` および単一関数 `50`〜`500` 分岐計測と `/usr/bin/sample` | 公開パス API の各所要時間とホット関数 |

## 計測 1: 実行性能、サイズ、および `--no-opt` 比較

通常最適化あり（`opt`）と `--no-opt` の比較では、現行最適化が効いているワークロードと未改善のまま残っている領域が明確に分かれた。

この差を正しく読むため、両モードで動くパスの違いを先に確認しておく。
`--no-opt` 時、フロントエンドに近い [mcore.rs](../../src/mcore.rs) の `optimize_core_program` は `lower_algebraic_effects` と非末尾再帰を CPS 変換する `rewrite_non_tail_recursion` のみを実行し、`run_phase1_passes`（型クラス単相化、サンク沈降と正格化、インライン展開を含む `simplify_core`、依存型引数消去）と `prune_unreachable_funcs` を省略する（`src/mcore.rs:326-343`、`813-885`）。
一方、中間の [mssa.rs](../../src/mssa.rs) の `lower_to_ssa` は `--no-opt` でも末尾呼出しループ化、Perceus 参照カウントと FBIP 再利用挿入、および `infer_vreg_types` を実行したまま、分岐融合の `if_convert_diamonds`、ループ不変式移動の `licm_ssa`、および共通部分式除去の `cse_ssa` だけを省略する（`src/mssa.rs:271-347`）。

| 項目またはワークロード | `opt`（`main` `d3ac8e3`） | `--no-opt` | 差分と備考 |
| --- | --- | --- | --- |
| `workloads.json` Wasm サイズ | `19,204` B | `19,840` B | `-636` B（`-3.2%`） |
| `workloads.json` ARM64 `.o` サイズ | `20,239` B | `21,152` B | `-913` B（`-4.3%`） |
| ARM64 `.text` 総命令 / メモリ / 分岐（`.text` シンボル数） | `3,321` / `1,150` / `531`（`115` シンボル） | `3,459` / `1,127` / `583`（`120` シンボル） | 総命令 `-4.0%`、分岐 `-8.9%` |
| `sum_loop`（500 万回）Wasm / Native | `9.9509` ms / `3.2218` ms | `9.7788` ms / `3.2258` ms | `opt` との速度差はほぼなし |
| `licm_loop`（500 万回）Wasm / Native | `13.0178` ms / `4.8464` ms | `13.1241` ms / `9.6060` ms | Native は `helper_step` 展開と LICM で `1.98` 倍高速 |
| `tree_fbip`（50 × 2047）Wasm / Native | `1.1976` ms / `0.4024` ms | `1.2563` ms / `0.3970` ms | Native 確保 `2,047` 回、Wasm `mem_all` `393,216` B（変化なし） |
| `non_tail`（5 万段）Wasm / Native | `1.5093` ms / `2.1270` ms | `1.7036` ms / `2.3536` ms | Wasm `mem_all` `11,862,016` B、Native `197,957` 確保（変化なし） |
| `lazy_unused`（`x = 100000`）Wasm / Native | `0.0002` ms / `0.0000` ms | `1.9466` ms / `0.6578` ms | サンク正格化と不要分岐評価の回避により計算が消滅 |
| `list_fbip`（200 × 1000）Wasm / Native | `1.5668` ms / `0.2688` ms | `1.3961` ms / `0.2692` ms | Native 確保 `1,201` 回、Wasm `mem_all` `327,680` B（変化なし） |

次に、単体ベンチマークの `cyclic_ones`（1 万段、`opt`）を同じ環境で測ると、Wasm は `8,924` B（`0.0927` ms）、ARM64 `.o` は `4,214` B（`0.0106` ms、`1` 回確保）であった。
以上より、実行時間とヒープ消費で改善余地が大きい対象は `non_tail`、`sum_loop`、`licm_loop`、`list_fbip`、および `tree_fbip` に絞られる。

## 計測 2: IR 最適化統計（`--stats` と `--dump-mssa`）

`--stats` が出力する [OptimizationStats](../../src/mcore.rs#L244-L267) と `--dump-mssa` の命令集計からは、インライン展開後の型精度低下、大量の CPS トランポリン命令、およびスカラー RC 省略の未発火が観測された。
実プログラム側の比較値として、型クラス、依存型、および Algebraic Effect を含む [showcase.emet](../../examples/showcase.emet) を [compile-emet-wasm.sh](../../scripts/compile-emet-wasm.sh) でコンパイルした結果（Wasm サイズ `8,922` B）も併記する。

| 指標 | `workloads.json`（`opt`） | `workloads.json`（`--no-opt`） | `showcase.emet`（`opt`） |
| --- | --- | --- | --- |
| Wasm バイトサイズ | `19,204` B | `19,840` B | `8,922` B |
| 関数数（`fcm` → `mCore` → `mSSA`） | `20` → `35` → `51` | 未計測 → 未計測 → `53` | 未計測 |
| `mSSA` 基本ブロック / `SsaInst` / `SsaTerm` | `172` / `442` / `172` | `174` / `468` / `174` | 未計測 |
| `inlined_calls` / `licm_hoisted` / `cse_eliminated` | `6` / `43` / `43` | `0` / `0` / `0` | `7` / `2` / `6` |
| `thunks_strictified` / `thunks_sunk` | `1` / `1` | `0` / `0` | `5` / `0` |
| `dicts_eliminated` / `erased_dependent_args` / `branches_eliminated` | `0` / `0` / `0` | `0` / `0` / `0` | `1` / `1` / `6` |
| `tail_resumptive_handlers` / `general_cont_handlers` | `0` / `0` | `0` / `0` | `1` / `1` |
| `loops_lowered` / `cps_functions_converted` / `trampolines_lowered` | `11` / `4` / `12` | `11` / `4` / `12` | `1` / `0` / `0` |
| `reuse_allocs` / `rc_drops_emitted` / `rc_scalar_skipped` | `6` / `40` / `0` | `6` / `40` / `0` | `0` / `0` / `0` |
| `ValType`（`Scalar` / `HeapPtr` / `SmallInt` / `Unknown`） | `284` / `162` / `0` / `137` | `313` / `162` / `0` / `96` | `50` / `2` / `0` / `4` |

`workloads.json`（`opt`）の `mSSA` 全体（`SsaInst` `442` 個と `SsaTerm` `172` 個の計 `614` 命令）を関数カテゴリ別に分けると、CPS トランポリン関数群（`29` 関数）が `379` 命令（`61.7%`）を占めた。
残りの内訳は、通常関数等（`18` 関数）が `138` 命令（`22.5%`）、直接再帰版（`4` 関数）が `97` 命令（`15.8%`）である。
主な命令種別を見ると、`SsaInst` は `BinOp` `96`、`ConstInt` `93`、`LoadField` `62`、`AllocCon` `44`、`Drop` `40`、`Call` `37`、`LoadTag` `24`、`MakeClosure` `19`、`ApplyClosure` `13` であり、`SsaTerm` は `Br` `64`、`Return` `54`、`CondBr` `45`、`TailCall` `9` であった。

一方で、`ValType` 集計では `opt` によって `unknown_vregs` が `96`（`25` 関数）から `137`（`36` 関数、全仮想レジスタ `583` 個の `23.5%`）へ増加し、`rc_scalar_skipped` は `0` のまま残った。
`Unknown` が多い上位関数は `mk_tree__direct`（`7`）、`inc_tree__direct`（`7`）、`non_tail_mix__direct`（`6`）、および `__tramp_k_43`（`6`）であった。
さらに `licm_loop` の `mSSA` ダンプを見ると、CSE で置換されて未参照になった `v25` が関数ヘッダに `v25:Unknown` として残存していることも分かった。

## 追加計測 A: バイナリサイズ構造の内訳

出力バイナリのサイズ増加要因を特定するため、Wasm バイナリのセクション別および関数番号別サイズと、ARM64 `.o` のシンボル別サイズを分解した。

まず Wasm バイナリ（`19,204` B）では、`Code` セクション（`12,535` B、`65.3%`）に次いでカスタムセクション `Custom(mimoid.abi.v1)` が `6,095` B（全体の `31.7%`）を占めた。
残りのメタデータセクション群（`Type`、`Function`、`Table`、`Memory`、`Global`、`Export`、`Element`、および `Data`）は合計 `574` B（`3.0%`）にとどまる。
実際、1 関数だけの人工ワークロード（後述の分岐 50 段テスト `big_50`）でも `.o` は `4,801` B であるのに対し、Wasm は `11,013` B に達し、そのうち `5,886` B（`53.4%`）を `mimoid.abi.v1` が占めた。

この固定約 `5.9` KB の原因を調べるため `AbiManifest` を集計したところ、`workloads.json` の独自コンストラクタは `Leaf`、`Node`、`INil`、および `ICons` の `4` 個のみであるにもかかわらず、`abi_ctors` が `343` 個記録されていた。
これは、[src/lib.rs](../../src/lib.rs#L277-L286) の `AbiManifest::from_ssa` が未使用の組み込みコンストラクタ `339` 個を含む `ssa.ctors` の全要素を無条件にエンコードし、[src/wasm.rs](../../src/wasm.rs#L955-L961) がライブラリモードでそれを書き出しているためである。

コード領域側では、CPS トランポリンとアダプタによる関数数の増加が支配的であった。
ARM64 `.o` の `__TEXT,__text`（`13,284` B、総シンボル数 `115`）のカテゴリ別内訳を以下に示す。

| シンボルカテゴリ | シンボル数 | 占有バイト数 | `.text` 全体に占める割合 | 上位シンボル例 |
| --- | --- | --- | --- | --- |
| `cps_tramp`（`__tramp_*` または `__cps`） | `29` | `7,484` B | `56.3%` | `_inc_tree__cps__tramp_step`（`616` B）、`_sum_tree__cps__tramp_step`（`528` B） |
| `user`（通常関数） | `18` | `1,924` B | `14.5%` | `-` |
| `runtime_or_entry`（ランタイムと入口） | `14` | `1,840` B | `13.9%` | `-` |
| `direct_rec`（直接再帰複製） | `4` | `1,056` B | `7.9%` | `_inc_tree__direct`（`384` B） |
| `adapter`（`__mimoid_adapter_*`） | `50` | `980` B | `7.4%` | `-` |

Wasm の `Code` セクション（`113` 関数、本体計 `12,378` B）でも関数インデックス順で上位を占めたのは、ランタイムの `__mimoid_alloc`（関数 `[0]`、`338` B）よりも、非公開の内部関数 `[49]`（`620` B）、`[50]`（`522` B）、`[33]`（`485` B）、および `[48]`（`484` B）など、同じく CPS トランポリンを多く含む関数群であった。

## 追加計測 B: `ADR 0027` 後に残る実行時ボトルネックと命令列

`ADR 0027` によってディスパッチのテーブル化と FBIP 高速経路インライン化が導入された状態に対し、ARM64（`/usr/bin/sample`）、Wasm（`node --cpu-prof`）、および `otool -tV` で残余ボトルネックを再計測した。

### ネイティブと Wasm のホットスポット

まず `non_tail` では、ARM64 の `__mimoid_dispatch` が `14` サンプル（`5` サンプル以上の集計計 `1,140` のうち約 `1.2%`）まで下がった一方、`calloc`、`free`、`__mimoid_alloc`、および `__mimoid_drop` 等の確保解放処理が合計 `1,086` サンプル（表示計 `1,140` の `95.3%`）を占めた。
これは `5` 万段の非末尾再帰で `197,957` 回の確保（1 段あたり約 `4` 回）が残っているためである。
Wasm の `node --cpu-prof` でも、`non_tail_mix__cps__tramp_step`（関数 `[51]`）が全 `22,728` サンプル中 `21,178`（`93.2%`）、`non_tail_mix__cps`（関数 `[39]`）が `735`（`3.2%`）を占めており、継続と環境の生成負荷が支配している。

次に `list_fbip` と `tree_fbip` では、ARM64 の `list_fbip`（表示計 `1,611`）で `rev_inc` が `1,543` サンプル、`tree_fbip`（表示計 `1,582`）で `inc_tree__direct` が `1,489` サンプルとなり、ランタイム確保はそれぞれ数パーセントにとどまった。
Wasm の `run_list_fbip` でも、`repeat_rev_inc`（関数 `[28]`）が全 `2,626` サンプル中 `1,904`（`72.5%`）、`rev_inc`（関数 `[26]`）が `637`（`24.3%`）を占めた。
Wasm 側では、`list_fbip` の線形メモリ増分が `327,680` B、`tree_fbip` の線形メモリ増分が `393,216` B 残っており、再利用対象の構築側を含めたメモリ使用量とループ本体命令密度が次の標的になる。

最後に `licm_loop` と `sum_loop` では、ARM64 が関数本体（`licm_loop` は表示計 `1,656` の全 `1,656` サンプル、`sum_loop` は表示計 `1,646` のうち `1,569` サンプル）に集中し、Wasm の `run_licm_loop` でも `licm_loop`（関数 `[15]`）が全 `3,177` サンプル中 `3,141`（`98.9%`）を占めた。
なお、Wasm で `licm_loop` の `opt` と `--no-opt` の差がほぼ無い（`13.02` ms 対 `13.12` ms）のは、V8 JIT が実行時に `helper_step` の展開とループ不変式の巻き上げを独自に行っているためと推察される。

### 逆アセンブリ（`otool -tV`）で確認した無駄な命令とレジスタ圧迫

`OPT` 版と `NO_OPT` 版の ARM64 逆アセンブリを比較すると、不要な定数レジスタ確保と式結合の不足が具体的に見つかった。
`OPT` 版 `_sum_loop`（`25` 命令）は `NO_OPT` 版（`21` 命令）より命令が増えている。
プロローグで `x19`、`x20`、および `x21` をスタック退避したうえで `mov x19, #0x0` と `mov x20, #0x1` を実行しているが、ループ内では `cbnz x14` と `sub x21, x14, #0x1` が即値を使うため `x19` と `x20` は一度も読まれず、末尾には不要なレジスタ間コピー `mov x14, x21` も残っていた。

一方、`OPT` 版 `_licm_loop`（`57` 命令）では、`x19` から `x27` まで `9` 本の呼び出し先保存レジスタを退避している。
対応する `mSSA` ダンプを見ると、定数式 `a*3+b*7`（`v16`）、`a*2+b*5`（`v22`）、および `(a+b)*(a+b)`（`v26`）をループ外へ移動できたものの、これらを単一の不変値 `v16 - v22 + v26` へ再結合できていない。
そのためループ本体に `3` 個の算術命令が残り、さらにループ内で一度も使われない引数 `a`（`v5`）と `b`（`v6`）もループヘッダのブロック引数から消去されていない。

## 追加計測 C: コンパイル速度（パス別内訳と規模スケーリング）

`mimoid` にはパスごとの内部タイマー出力がまだ無いため、外部 Rust 計測プログラム `pass_bench` を用意して、各公開 API の経過時間（ms）と `/usr/bin/sample` によるホット関数を実測した。

各列名と計測した公開 API の対応は以下のとおりである。

| 列名 | 計測対象の公開 Rust API と設定 |
| --- | --- |
| `parse_json` | `emet::ast::parse_module_json` |
| `emet_lower` | `emet::lower::lower_module_to_frontend_core` |
| `mcore_opt` | `mcore::optimize_core_program(..., true)` |
| `mcore_noopt` | `mcore::optimize_core_program(..., false)` |
| `ssa_lower` | `mssa::lower_to_ssa(..., true, ...)` |
| `tramp_w` | `mssa::lower_trampolines`（Wasm 向け） |
| `wasm_emit` | `wasm::emit_wasm_with_options`（`CompileOptions::for_embedding()`） |
| `nat_emit` | `native::emit_native_with_options`（`EmitKind::Obj`） |
| `ir_dumps` | `core_opt.to_string()` と `ssa_wasm.to_string()` の合計時間 |
| `e2e_fcm_wasm` | `compile_frontend_core`（`CompileOptions::for_embedding()`、IR ダンプ無効） |

### 関数数スケーリング（`1x` から `250x`）

`workloads.json` を名前衝突しないよう複製した `1x`〜`250x`（`20`〜`5,000` 関数）に対する各段階の所要時間は以下のとおりである。

| 規模（`fcm` → `mSSA` 関数数） | `parse_json` | `emet_lower` | `mcore_opt` | `mcore_noopt` | `ssa_lower` | `tramp_w` | `wasm_emit` | `nat_emit` | `ir_dumps` | `e2e_fcm_wasm` |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `1x`（`20` → `51`） | `0.48` ms | `0.67` ms | `0.92` ms | `0.17` ms | `0.30` ms | `0.07` ms | `0.12` ms | `0.57` ms | `0.19` ms | `1.16` ms |
| `25x`（`500` → `1,179`） | `4.12` ms | `2.30` ms | `10.15` ms | `3.09` ms | `3.07` ms | `1.41` ms | `2.35` ms | `6.61` ms | `3.69` ms | `16.62` ms |
| `100x`（`2,000` → `4,704`） | `15.02` ms | `9.45` ms | `38.62` ms | `11.92` ms | `11.53` ms | `4.87` ms | `9.68` ms | `26.61` ms | `14.63` ms | `70.95` ms |
| `250x`（`5,000` → `11,754`） | `44.75` ms | `25.01` ms | `103.61` ms | `33.15` ms | `29.69` ms | `15.04` ms | `26.61` ms | `67.92` ms | `36.75` ms | `186.91` ms |

関数数の増加に対して、各パスは `25x` から `250x`（`10` 倍）でおおむね `10` 倍前後に収まっており、全体としてほぼ線形にスケールした。
しかし絶対時間で見ると、`mcore_opt` がバックエンド全体（`e2e_fcm_wasm` `186.91` ms）の `55.4%`（`103.61` ms、うち最適化固有コストが `+70.46` ms）を占め、`nat_emit`（`67.92` ms）は `wasm_emit`（`26.61` ms）の `2.55` 倍を要した。
加えて、`CompileOptions::default()` の既定値は `emit_ir_dumps: true` であるため、`for_embedding()`（[src/lib.rs](../../src/lib.rs#L208-L233)）を使わないライブラリ呼び出しでは `250x` で `ir_dumps`（`36.75` ms、`12,883,233` 文字の生成）が余分に発生する。

### 1 関数内分岐スケーリング（分岐 `50` / `200` / `500` 段）

関数数を `1` 本に固定し、関数内部の条件分岐段数だけを増やしたときのパス別所要時間も測った。

| 入力（`ssa_funcs=1`） | `parse_json` | `mcore_opt` | `mcore_noopt` | `ssa_lower` | `wasm_emit` | `nat_emit` | `e2e_fcm_wasm` |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `big_50`（`50` 段） | `0.17` ms | `0.25` ms | `0.05` ms | `0.10` ms | `0.05` ms | `0.13` ms | `0.46` ms |
| `big_200`（`200` 段） | `0.43` ms | `0.56` ms | `0.11` ms | `0.17` ms | `0.14` ms | `0.26` ms | `0.96` ms |
| `big_500`（`500` 段） | `1.17` ms | `1.40` ms | `0.26` ms | `0.60` ms | `0.34` ms | `0.67` ms | `2.42` ms |

`200` 段から `500` 段（`2.5` 倍）へ増やすと、`ssa_lower` が `0.17` ms から `0.60` ms（`3.53` 倍）とわずかに超線形な伸びを見せたものの、絶対時間は `1` ms 未満に収まっていた。

### コンパイラ本体の CPU プロファイル（`250x` 反復）

`pass_bench`（`250x` を `15` 回連続実行）に対する `/usr/bin/sample` では、変換アルゴリズムそのものよりも文字列比較と動的メモリ確保が上位を占めた。
共通ライブラリ内のトップオブスタック上位は `_platform_memcmp`（`247` とスタブ `45` の計 `292`）、`malloc` と `free` 関連（`_xzm_free_tc` `139`、`_xzm_malloc_tc` `114`、`_malloc_zone_malloc` `75`、`_free` `63`、フリーリストと微小確保とスタブ等を含め計 `520` 超）、および `_platform_memmove`（`92`）であった。
`mimoid` 側の関数では `mssa::infer_vreg_types`（`39`）、`wasm::emit_wasm_with_flavor`（`39`）、`mcore::prune_unreachable_funcs`（`34`）、`mcore::lower_algebraic_effects`（`29`）、`fmt::Write::write_str`（`28`）、`json::Parser::parse_string`（`23`）、`mcore::simplify_core`（`17`）、`BTreeMap<String, ...>` の挿入と破棄（合計 `40`）、`native::aarch64::emit_aarch64_program_with_options`（`15`）、`mssa::lower_trampolines`（`13`）、および `mcore::rewrite_non_tail_recursion`（`13`）が並んだ。

## 計測から導かれる改善候補と今後必要な追加計測

以上の実測データから優先度の高い改善候補を 5 点に整理する。

1. **生成コードサイズ（即効性最大）**: [src/lib.rs](../../src/lib.rs#L277-L286) の `AbiManifest::from_ssa` で未使用の組み込みコンストラクタ `339` 個を除外し、モジュール内で到達可能なコンストラクタだけを記録する。これだけで `workloads.json` の Wasm サイズ（`19,204` B）を約 `3` 割、`big_50` の Wasm サイズ（`11,013` B）を半減近くまで圧縮できる見込みがある。
2. **コンパイル速度（最重要）**: `mcore`、`mssa`、`wasm`、および `native` の各層で `String` キーの `BTreeMap` と `BTreeSet` を生成と破棄している処理（特に `prune_unreachable_funcs`、`lower_algebraic_effects`、`simplify_core`、`infer_vreg_types`）を、`u32` シンボル ID と密な `Vec` 添字へ置換する。また既定の `CompileOptions::default()` でも明示要求時だけ `emit_ir_dumps` を有効化する設計へ見直すか、用途別に `CompileOptions::for_embedding()` の利用を徹底する。
3. **生成コードの数値ループと DCE**: `mSSA` に単純なデッドコード除去（`ConstInt` や CSE 後の未参照定義 `v25` の削除）、`BinOp` の定数再結合（`licm_loop` の不変式結合）、および不変ループブロック引数の除去を追加する。加えて、AArch64 コード生成で `cbz` や `sub #imm` に吸収済みの `ConstInt` にはレジスタを割り当てない（定数物質化の遅延）ことで、`_sum_loop` の余分なスタック退避（`x19` と `x20`）と `mov` コピーを解消する。
4. **CPS トランポリンの確保とコード膨張**: `non_tail` の確保回数 `197,957` 回（表示サンプルの `95.3%`）と `cps_tramp` によるコード膨張（ARM64 `.text` の `56.3%`）を同時に抑えるため、`TAG_TRAMP_MORE`（`src/mssa.rs:14`）および `TAG_TRAMP_PACK` の `AllocCon`、`MakeClosure` による継続クロージャ、ならびに `__TrampEnv`（`src/mcore.rs:9816`）の環境パックの統合や、直接再帰しきい値の見直しを検討する。
5. **`ValType` 推論と RC 最適化**: `opt` 適用後に `unknown_vregs` が `96` から `137` へ増え、`rc_scalar_skipped` が `0` になっている原因（インライン展開後の型伝播漏れと死んだ仮想レジスタ残存）を `infer_vreg_types` で修正する。

今後の最適化作業では、さらに 2 種類の計測を自動化しておくと効果を正確に検証できる。
第一に、`mcore::optimize_core_program` 内部の個別フェーズと `mssa::lower_to_ssa` 内部（SSA 変換、LICM、CSE、型推論、Perceus、レジスタ割り付け）のラップタイムを計測用フラグまたは小ハーネスで出力できるようにする。
第二に、`workloads.json` に加えて Emet および `languages/` 各言語（Haskell、Scala 3、OCaml、F#、Koka、Idris 2）の代表 `.mcor` 入力に対するコンパイル時間、`unknown_vregs` 比率、およびバイナリサイズの回帰集計を整え、マイクロベンチへの過学習を防ぐ。
