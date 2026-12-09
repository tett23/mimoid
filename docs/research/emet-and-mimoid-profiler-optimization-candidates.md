# Emet 実行・コンパイルおよびフロントエンドのプロファイリング結果と高速化候補

本調査は、Emet ワークロードが示す遅延要因をプロファイラで実測し、実行速度とコンパイル速度の両面における高速化候補を整理した記録である。
調査対象は、`mimoid` が生成した Wasm とネイティブ実行バイナリ、`mimoid` コンパイラ本体のパイプライン、および `tett23/emet` フロントエンド（評価器、型検査器、およびコンパイラ境界）の 3 層である。

全 3 層の計測を通じて、主要なボトルネックは少数のホットパスにおける線形探索、不要なヒープ複製、および既定状態での文字列整形に集中していた。
そのため、`mimoid` 側の変更だけで解決できる候補（CLI の無条件 IR 文字列化抑止、ネイティブクロージャディスパッチの $O(1)$ テーブル化、条件分岐と即値演算の命令削減、FBIP 再利用判定のインライン化、および Wasm フリーリスト再利用）と、`tett23/emet` 側の変更を要する候補を明確に切り分けた。

## 計測環境と使用ツール

計測は 2026-12-10 に Apple Silicon ARM64（macOS 27.0 / `aarch64-apple-darwin`）環境で行った。
対象は `tett23/mimoid`（`main` `457d4ea` のリリースビルド `target/release/mimoid`）と隣接する `tett23/emet`（`~/.local/bin/emet` 0.1.0 リリースビルド）であり、`tett23/emet` は作業ツリーへ変更を加えず隔離した一時プロジェクト上で計測した。

| 対象層 | 主なワークロード | 使用した計測とプロファイリングの手段 |
| --- | --- | --- |
| 層 1: `mimoid` 生成バイナリ | `benchmarks/workloads.json`（[workloads.emet](../../benchmarks/workloads.emet)）および `benchmarks/cyclic_ones.json` | `./scripts/run-benchmarks.sh`、macOS `/usr/bin/sample`、`otool -tvV`、`node --cpu-prof`、および `wasmtime --profile=guest` |
| 層 2: `mimoid` コンパイラ本体 | `workloads.json` 300 倍複製入力（`5.9` MB、`12,600` 宣言、`1,200` CPS 関数）および変換済み `MCOR` | Python 実測タイマー、`/usr/bin/time -l`、macOS `/usr/bin/sample`、および `--stats` |
| 層 3: `tett23/emet` CLI | 61 モジュール構成（約 2,500 行）の `emet build`、および評価器ベンチを含む `emet test -j 1` | `/usr/bin/time -l` および macOS `/usr/bin/sample` |

## 層 1: `mimoid` 生成バイナリ（Wasm / ネイティブ）のプロファイル結果

### ベースライン実測値

標準ベンチマーク（`./scripts/run-benchmarks.sh` フル計測）では、非末尾再帰（`non_tail`）、リスト FBIP（`list_fbip`）、および数値ループ（`sum_loop` と `licm_loop`）に顕著なオーバーヘッドが確認された。

| ワークロード | Wasm 時間（Node.js） | Wasm メモリ増分 `mem_all` | ネイティブ ARM64 時間 | ネイティブ確保回数 / ヒット / 解放 |
| --- | --- | --- | --- | --- |
| `sum_loop`（`5,000,000`） | `18.3635` ms | `0` B | `8.2714` ms | `0` / `0` / `0` |
| `licm_loop`（`5,000,000`） | `21.5595` ms | `0` B | `9.5084` ms | `0` / `0` / `0` |
| `tree_fbip`（`iters=50`） | `1.8668` ms | `327,680` B | `0.7096` ms | `2,047` / `0` / `0` |
| `non_tail`（`50,000`） | `5.5717` ms | `35,586,048` B | `8.3732` ms | `197,957` / `148,463` / `148,468` |
| `lazy_unused`（`100,000`） | `0.0004` ms | `0` B | `0.0000` ms | `0` / `0` / `0` |
| `list_fbip`（`iters=200`） | `3.1501` ms | `262,144` B | `0.7764` ms | `1,201` / `0` / `0` |
| `cyclic_ones`（`10,000`） | `0.3355` ms | `0` B | `0.0422` ms | `1` / `0` / `0` |

### ネイティブ AArch64 プロファイル（`/usr/bin/sample` と `otool -tvV`）

ネイティブバイナリを 2 秒間反復実行して `sample` で採取した結果、3 種類のホットスポットが観測された。

1. **`non_tail` での `__mimoid_dispatch` 集中**：トップオブスタック上位は `_mimoid_dispatch`（`637` サンプル・全体の約 47%）、`calloc`（`256`）、`_platform_memset`（`118`）、`__tramp_k_43__tramp_step`（`109`）、`_mimoid_drop`（`82`）、`free`（`58`）、および `__tramp_apply_step_1`（`57`）であった。[src/native/aarch64.rs](../../src/native/aarch64.rs#L2909-L2923) の `emit_closure_dispatch`（および [src/native/x86_64.rs](../../src/native/x86_64.rs#L3013-L3026)）は `fn_id == 0 .. count - 1` を先頭から線形に比較分岐している。`workloads.json` には 50 個の適応ラッパ `__mimoid_adapter_0..49` があり、`__tramp_k_43` に到達するまで毎回 40 回以上の比較分岐が走るため、関数数 $N$ に対して計算量が $O(N)$ に悪化していた。
2. **`tree_fbip` と `list_fbip` での外部呼出し `__mimoid_drop_reuse`**：`list_fbip` では `rev_inc`（`1,079` サンプル）に次いで `__mimoid_drop_reuse`（`447` サンプル・約 27%）と `calloc`（`124`）が上位に入った。`tree_fbip` でも `inc_tree__direct`（`1,412`）に次いで `__mimoid_drop_reuse`（`159`）が第 2 位である。[src/native/aarch64.rs](../../src/native/aarch64.rs#L3711-L3718) および [src/native/x86_64.rs](../../src/native/x86_64.rs#L3912-L3919) は `SsaInst::DropReuse` を毎回外部呼出しにしているため、単独所有（`rc == 1`）の高速経路でもレジスタ退避と復帰の費用を支払っている。
3. **`sum_loop` のループ本体 8 命令と 3 分岐**：`sum_loop` の逆アセンブリでは、比較命令（[src/native/aarch64.rs](../../src/native/aarch64.rs#L3573-L3596)）が結果を `cset` で汎用レジスタへ書き戻し、直後の `SsaTerm::CondBr`（[src/native/aarch64.rs](../../src/native/aarch64.rs#L4299-L4332)）が `cbz` に続けて 2 つの無条件分岐 `b` を出力していた。さらに `ConstInt`（[src/native/aarch64.rs](../../src/native/aarch64.rs#L3247-L3252)）で定数 `0` と `1` を呼び出し先保存レジスタ（`x19` と `x20`）へロードしてから `sub`（[src/native/aarch64.rs](../../src/native/aarch64.rs#L3565-L3566)）と `mov` を実行しているため、本来 3 命令と 1 分岐で済むループが 8 命令と 3 分岐に膨張し、`8.2714` ms を要している。

### Wasm プロファイル（`node --cpu-prof` と `wasmtime --profile=guest`）

Wasm 側では、`node --cpu-prof` と `wasmtime --profile=guest`（100 us 間隔）の両方で一致した結果が得られた。[src/wasm.rs](../../src/wasm.rs#L60-L74) と出力モジュールの `Exports` 表（`0: __mimoid_alloc`, `9: __mimoid_dup`, `10: __mimoid_drop`, `12: sum_loop`）から、関数 `1` は `__mimoid_drop_reuse`、関数 `10` は `__mimoid_drop` に対応する。

- **`non_tail` での `wasm-function[0]`（`__mimoid_alloc`）集中と 35.59 MB 消費**：`wasmtime --profile=guest` では `wasm function 0`（`__mimoid_alloc`）が `50.0%`（17/34）、`wasm function 10`（`__mimoid_drop`）が `8.8%`（3/34）を占めた。[src/wasm.rs](../../src/wasm.rs#L1046-L1126) の `build_rt_alloc`（および [src/wasm_embed.rs](../../src/wasm_embed.rs#L238-L367) の `build_rt_alloc_checked`）は単調増加のバンプ確保専用であり、`__mimoid_drop`（[src/wasm.rs](../../src/wasm.rs#L1192-L1315)）が解放済み領域を再利用しないため、`non_tail(50000)` の反復で `35,586,048` B（35.59 MB）の `memory.grow` を発生させている。
- **`list_fbip` と `tree_fbip` での `wasm-function[1]`（`__mimoid_drop_reuse`）と過剰境界検査**：`wt_list.json` では `wasm function 26`（`70.6%`）に続き `wasm function 1`（`__mimoid_drop_reuse`）が `29.4%` を占めた。また `build_rt_rc_adjust`（[src/wasm.rs](../../src/wasm.rs#L1211-L1258)）は、`ptr >= $heap_ptr` で上限確認済みであるにもかかわらず毎回 `memory.size`（`0x3F 0x00`）を実行している。
- **CPS トランポリンの確保密度（Wasm とネイティブ共通）**：`non_tail(50000)` は直接再帰上限 `512` を超えた約 `49,488` 段の `__cps` 経路（[src/mcore.rs](../../src/mcore.rs#L9441-L9680)）で、ネイティブ側だけで `197,957` 回（1 段あたり約 `4` 回：`Closure` や `__TrampPack` と `__TrampMore` 等のラッパ）のヒープ確保を発生させている。

### 層 1 の高速化候補

- **候補 M1（優先度：最高）**：Native `__mimoid_dispatch`（AArch64 と x86_64）の $O(N)$ 線形比較列を `.text` 内 PC 相対ジャンプテーブル（$O(1)$）へ置換する。外部再配置を増やさず PIC（Position-Independent Code）、Mach-O、ELF、および内部リンカのすべてと互換性を保てる。
- **候補 M2（優先度：高）**：Wasm `__mimoid_alloc` と `__mimoid_drop` に 8 段階サイズクラス別フリーリストを追加し、`non_tail` 一時オブジェクトを再利用して `mem_all` と `memory.grow` 回数を抑制する。同時に `build_rt_rc_adjust` から重複する `memory.size` 呼び出しを除去する。
- **候補 M3（優先度：高）**：AArch64 で「比較命令 + `CondBr`」を単一 `b.cond` へ融合し、`CondBr` の次ブロックフォールスルー省略と 12 ビット小即値演算（`add`, `sub`, `cmp`）の即値命令化を導入してタイトループを短縮する。
- **候補 M4（優先度：高）**：FBIP の `DropReuse`（`src != 0 && rc == 1`）高速経路をインライン化し、`list_fbip` と `tree_fbip` の 27〜29% を占める関数呼出し費用を取り除く。
- **候補 M5（優先度：中、中期課題）**：`__cps` 経路で継続クロージャと `__TrampMore` / `__TrampPack` を統合し、段あたり約 4 回のヒープ確保を削減する。

## 層 2: `mimoid` コンパイラ本体のプロファイル結果

### ベースライン実測値

`benchmarks/workloads.json` を名前衝突しないように 300 倍へ拡大した大規模入力（`5.9` MB JSON、`12,600` 宣言、最適化後 `3,300` ループ展開と `1,200` CPS 変換）に対する `target/release/mimoid` の処理時間は次のとおりである。

| コマンド（入力と出力） | 所要時間（ms） | 主な処理範囲 |
| --- | --- | --- |
| `mimoid lower-emet huge_workloads.json -o t1.mcor` | `566.9` ms | JSON 解析、Emet AST 降下、および `MCOR` エンコード |
| `mimoid compile t1.mcor -o t2.wasm` | `1,853.1` ms | `MCOR` デコード、MCore 最適化、MSSA 降下、および Wasm 生成 |
| `mimoid compile t1.mcor -o t2.o --emit obj` | `1,920.6` ms | `MCOR` デコード、MCore 最適化、MSSA 降下、および AArch64 / Mach-O 生成 |
| `mimoid compile huge_workloads.json -o t1.wasm` | `3,893.6` ms | 上記全段一括（Wasm） |
| `mimoid compile huge_workloads.json -o t1.o --emit obj` | `4,116.1` ms | 上記全段一括（ネイティブ `.o`） |

### プロファイルから判明したボトルネック

1. **CLI が `--dump-mcore` と `--dump-mssa` 未指定時も全 IR 文字列を整形して破棄している**：`mimoid compile huge_workloads.json -o huge.wasm`（ダンプフラグ無し）の `sample`（`357` サンプル）では、`compile_frontend_core` が `163` サンプル（全体の 45.7%）を占め、そのうちの **`72` サンプル（バックエンドの 44.2%、コンパイル全体の 20.2%）** が未出力の `SsaProgram::Display` 文字列整形であった。[src/lib.rs](../../src/lib.rs#L219) で `CompileOptions::default()` が `emit_ir_dumps: true` を設定している一方、[src/main.rs](../../src/main.rs#L266-L270) が `--dump-mcore` や `--dump-mssa` 未指定時もそれを `false` に落としていない（ライブラリ既定値 `emit_ir_dumps: true` は `tests/` の統合テスト群が前提としている）。
2. **`BTreeMap<String, _>` と式ツリーの動的確保と解放**：`sample` のトップオブスタックでは `_xzm_free_tc`（`42`）、`_platform_memmove`（`27`）、`_free`（`19`）、`BTreeMap<String, usize>::insert`（`7`〜`24`）、および `emit_macho_obj`（`16`）が上位にある。[src/mssa.rs](../../src/mssa.rs) や [src/wasm.rs](../../src/wasm.rs) の環境とシンボル表が `String` キーの `BTreeMap` に依存しているため、規模拡大時に文字列比較（`_platform_memcmp`）と再均衡の費用が増大する。

### 層 2 の高速化候補

- **候補 C1（優先度：最高）**：[src/main.rs](../../src/main.rs#L266-L270) で `--dump-mcore` または `--dump-mssa` が要求されたときだけ `opts.emit_ir_dumps = true` とし、通常 CLI コンパイルでの無用な IR 文字列整形をゼロにする。ライブラリ既定値 `CompileOptions::default().emit_ir_dumps = true` は既存テスト互換のため維持する。
- **候補 C2（優先度：中）**：[src/mssa.rs](../../src/mssa.rs) や [src/wasm.rs](../../src/wasm.rs) の `BTreeMap<String, _>` を文字列インターン済み `u32` ID とベクタ添字へ段階的に置換し、`String::clone` と `memcmp` を減らす。

## 層 3: `tett23/emet`（フロントエンド・評価器・境界）のプロファイル結果

### ベースライン実測値

隔離テストプロジェクト上で `~/.local/bin/emet`（リリースビルド）を計測した結果、評価器（`emet test`）とパッケージビルド（`emet build`）の双方で明確な計算量ボトルネックが観測された。

| 対象コマンドと計測内容 | 実測時間 | 備考 |
| --- | --- | --- |
| `emet test -j 1`（`sum_loop 50000 0`） | `744.4` ms | `1` 反復あたり約 `15` us（`mimoid` ネイティブ版比で約 9,000 倍低速） |
| `emet test -j 1`（`fib 30`） | `34,159.2` ms | 約 34.16 秒 |
| `emet test -j 1`（`repeat_sum 50 (mk_tree 10)`） | `4,110.3` ms | 約 4.11 秒 |
| `emet build src/Main.emet`（61 モジュール・約 2,500 行） | `4,460` ms real | `5.217` × 10^9 命令 retired、最大常駐メモリ `69.3` MB |

### プロファイルから判明したボトルネック

1. **評価器での毎呼出し `Program::top_env()` 再構築（[eval.rs](../../../emet/src/eval.rs#L992-L1006)、[eval.rs](../../../emet/src/eval.rs#L3011-L3015)）**：`emet test` の `sample` 上位には `malloc` と `free` 系（計 `1,192` サンプル以上）、`eval_subcall_with_host`（`202`）、`step_eval`（`111`）、`BTreeMap<String, RuntimeVal>::insert`（`86 + 66 + 32`）、`Expr::clone`（`75`）、`drop_glue<RuntimeVal>`（`49`）、`Program::top_env`（`41`）、および `BigNat::mul`（`28`）が並んだ。`step_invoke_fn`（3014 行）がトップレベル関数を呼ぶたびに `self.program.top_env()` を呼び出し、標準ライブラリを含む全関数を収めた `BTreeMap<String, RuntimeVal>` を毎回構築・複製・破棄していた。さらに `eval_binop` と `BigNat` が小さな `Int` / `Nat` 演算ごとにもヒープベクタを確保している。
2. **型検査器での `TypeEngine::resolve` による $O(S^2)$ 木複製（[typesys.rs](../../../emet/src/typesys.rs#L2686)、[typesys.rs](../../../emet/src/typesys.rs#L2853-L2883)）**：`emet build`（`sample` 計 `1,470` サンプル）の 46.9%（`690` サンプル）が `lower_package_to_mcore_with_provider` であり、その最大要因（`348` サンプル = 全体の 23.7%）が型検査 `check_project_with_provider` である。とくに `collect_all_row_meta_ids`（2853 行）が再帰ノードごとに `self.resolve(ty)` を呼んで `Ty` 部分木全体を毎回複製するため、全サンプルの **45.6%（約 `670 / 1,470`）が `malloc` と `free`** に費やされている（`libpeghs` 構文解析 `syntax::parse_module` は `91` サンプル = 6.2% のみ）。
3. **インプロセス `mimoid` 境界での `MCOR` 往復と二重最適化（[compiler/mod.rs](../../../emet/src/compiler/mod.rs#L246-L251)、[compiler/mcore_ir.rs](../../../emet/src/compiler/mcore_ir.rs#L177)）**：`emet build` の 41.5%（`610 / 1,470`）は `compile_mcore_bytes_with_mimoid` → `mimoid::compile_mcore_binary`、9.0%（`133 / 1,470`）は `emit_mcore_ir_from_lowered_with_host` であった。`emet` と `mimoid` はライブラリリンクされている（[emet/Cargo.toml](../../../emet/Cargo.toml#L14)）にもかかわらず、`emet` は独自の `FrontendCoreModule`（`mcore_ir.rs` 177 行）へ変換して `to_binary_bytes()`（978 行、`85` サンプル）でバイナリ化したあと、即座に `mimoid::compile_mcore_binary` へ渡して `mimoid::FrontendCoreModule`（[src/frontend_ir.rs](../../src/frontend_ir.rs)）へ再デコード（`decode_expr` `19` サンプル）し、さらに双方で最適化を二重実行している。また、エントリから未参照の他モジュール関数も一括で降下・シリアライズしている。

### 層 3 の高速化候補（`tett23/emet` 側への提案）

なお、`tett23/emet` の LSP 16 ms 予算および PR CI 300 s 予算については既に `tett23/emet` 側で `tett23/emet ADR 0030` が起票されているため、ここでは LSP 以外の評価器・型検査器・ビルド境界に関する候補を整理する。

- **候補 E1（優先度：最高）**：`eval.rs` の `Program::top_env()` を初期化時に 1 回だけ `Rc<Env>`（または不変参照）として構築・共有し、`step_invoke_fn` の呼び出し毎の全トップレベル関数複製を廃止する。合わせて `Machine::new_sub` での `effective_config` クローン（`eval.rs` 1910–1925 行）と `target_type_hints` の無制限増加を抑える。
- **候補 E2（優先度：高）**：`eval.rs` と `numeric.rs` に `i64` / `u64` インライン表現（SmallInt fast-path）を導入し、範囲内の整数演算で `BigNat` / `BigInt` のヒープ確保を省く。中長期的には `emet test` の純粋スイートを `mimoid` 経由でコンパイル実行する高速パスも検討できる。
- **候補 E3（優先度：最高）**：`typesys.rs` の `collect_all_row_meta_ids` および同種のメタ変数収集走査で `self.resolve(ty)` の複製呼び出しをやめ、`Ty::Meta(id)` だけをユニオンファインド表から参照辿りする非複製走査へ書き換える。
- **候補 E4（優先度：高）**：`tett23/emet` が内蔵 `mimoid` クレートを呼び出す標準経路（`--emetc` や `--emit mcore-ir` 以外）において、`MCOR` バイト列往復を省いて `emet` 側 IR から直接 `mimoid::FrontendCoreModule` を構築（または型を直接共有）し、`mimoid::compile_frontend_core` へ渡して二重最適化と未参照関数の降下を省く。

## 今後の進め方（リポジトリ別の起票方針）

以上の探索結果に基づき、両リポジトリで影響範囲が独立した項目へ分けて進める。

- **`tett23/mimoid`（本リポジトリ）**：層 2 の CLI IR ダンプ抑止（候補 C1）と層 1 の実行時・コード生成高速化（候補 M1 から M4）を [ADR 0027](../adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md) として起票・実装する。候補 M5（CPS トランポリン確保統合）と候補 C2（シンボル整数インターン化）は次期最適化として切り離す。
- **`tett23/emet`（別リポジトリ）**：`tett23/emet` 側では別作業が並行しているため作業ツリーへの競合を避け、本調査の候補 E1 から E4 を `tett23/emet` 側の次期最適化 ADR 候補として引き継ぐ構成とする。

## [ADR 0027](../adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md) 実装後の実測結果

[ADR 0027](../adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)（CLI ダンプ抑止、Native $O(1)$ ジャンプテーブル、AArch64 分岐融合と即値演算、FBIP `DropReuse` インライン高速経路、および Wasm サイズクラス別フリーリスト）の実装後（コミット前作業ツリー、`cargo test --all-features --all-targets` `127` 件通過）、プロファイルとベンチマークを再計測した。

- **Native `__mimoid_dispatch`（`non_tail` `sample`）**：`_mimoid_dispatch` のトップオブスタックサンプル数は `637` サンプル（全体の約 47%）から `75` サンプル（約 5.2%）へ約 8.5 分の 1 に減少した。
- **AArch64 `sum_loop` 逆アセンブリ（`otool -tvV`）**：ループ本体が 8 命令・3 分岐から 5 命令・2 分岐（`cbnz` + `sub #1` + `add` + `mov` + `b`）へ縮小し、`run_sum_loop` の実測時間も `8.2714` ms から最小 `6.6208` ms へ短縮した（なお `list_fbip` も `0.7764` ms → `0.4340` ms、`cyclic_ones` も `0.0422` ms → `0.0184` ms へ改善した一方、計測時ホストの `load averages` が `168.85` と高負荷だったため Wasm ループ等の一部壁時計時間はばらついた）。
- **Wasm `non_tail` メモリ増分（`./scripts/run-benchmarks.sh`）**：初回確保 `mem_first` は `5,898,240` B から `1,966,080` B へ、5 反復累計 `mem_all` は `35,586,048` B から `11,862,016` B へちょうど 3.0 倍（66.7%）削減された（Wasm `non_tail` 実行時間も `5.5717` ms → `3.0465`〜`3.8879` ms）。
- **CLI コンパイル命令数（`/usr/bin/time -l`、`300` 倍 `t1.mcor` → Wasm）**：`--dump-mcore --dump-mssa` 有効時 `3,405,852,647` 命令に対し、ダンプ指定なしの通常 CLI コンパイルは `2,716,292,207` 命令（`689.6` × 10^6 命令・`20.2%` 削減）へ減少した。
