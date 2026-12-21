# ADR 0007: ネイティブ（AArch64 と x86_64）リニアスキャンレジスタ割り付け

Status: accepted

## 文脈

現在の [ADR 0003](0003-tier1-build-targets.md) で実装した AArch64 および x86_64 バックエンドは、すべての `mSSA` 仮想レジスタ（`VReg`）を関数入口でスタックスロットへ退避し、命令ごとにメモリからロードして演算結果を再びストアする方式を採っている。
[初期ベンチマーク記録](../benchmarks/2026-12-08-baseline.md)では、`workloads.json` の AArch64 静的命令数 `3692` 本のうち過半数に近い `1934` 本がメモリアクセス命令（ロードおよびストア）であり、算術ループ `sum_loop`（36.42 ms）と `licm_loop`（68.71 ms）で WebAssembly 版より遅くなる主因となっている。
[試作評価 V1](../research/ir-optimization-and-mold-evaluation.md)では、AArch64 向けのリニアスキャンレジスタ割り付けだけでメモリアクセス命令を半減させ、`sum_loop` で 4.6 倍の高速化を確認した。

本 ADR では、`mimoid` の次の実装段階として、CFG 生存区間解析に基づく共通のリニアスキャンレジスタ割り付け器と並列コピー解決を AArch64 および x86_64 バックエンドへ導入する設計を定める。

## 調査した事項

現行コードベース（`main` コミット `aab7e82` 時点）のネイティブバックエンドを確認し、次の 5 点を一次事実として把握した。

- [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（1173–1217 行）の `emit_ssa_func` は、`num_vregs` 個分の 8 バイト領域をフレームへ確保して `slot_of(v)` で全 `VReg` をスタック配置し、各命令の冒頭と末尾で `T0`–`T2`（`x9`–`x11`）経由のロードおよびストアを繰り返している。同ファイルのレジスタ定義（9–19 行）では、命令選択が使う一時レジスタは `T0`、`T1`、`T2`（`x9`–`x11`）とオフセット計算用の `T6`（`x15`）であり、caller-saved の `x13` と `x14`（`T4`、`T5`）と callee-saved の `x19`–`x28` が関数本体で未使用である。
- [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（1128–1176 行）の `emit_ssa_func` も同様に、全 `VReg` を `[RBP - (v + 1) * 8]` のスタック枠へ割り当て、`RAX`、`RCX`、`RDX` を作業レジスタとして毎回メモリ読み書きを行っている。同ファイルのレジスタ定義（9–21 行）およびコード生成（1179–1539 行）では、caller-saved の `R10` と `R11` および callee-saved の `RBX` と `R12`–`R15` が `emit_ssa_inst` と `emit_ssa_term` の範囲で未使用である。
- 両アーキテクチャともに、`SsaInst::AllocCon`（aarch64 1325–1330 行、x86_64 1279–1284 行）、`SsaInst::AllocReuse`（1336–1350 行、1290–1305 行）、`SsaInst::MakeClosure`（1374–1404 行、1329–1359 行）、および複数引数 `SsaInst::ApplyClosure` / `ApplyClosureStep`（1560–1581 行、1518–1539 行）は、命令内部で `__mimoid_alloc` や `__mimoid_apply1` といったランタイム関数を呼び出した**後**に `fields`、`captures`、あるいは残りの `args` を参照する。
- [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（1583–1599 行）および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) の `emit_branch_assign` は、現在 `tmp_slot` / `tmp_disp` を介してブロック引数をコピーしている。レジスタ割り付け後にブロック引数同士や自己ループ変数間で直接コピーを行うと循環参照（たとえば `swap(a, b)`）で値が上書きされる危険がある。
- [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（1503–1523 行）および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（1459–1479 行）の `SsaTerm::TailCall` は、AArch64 で 8 引数以下、x86_64 で 6 引数以下の場合にフレーム破棄後に `b` または `jmp` で末尾跳躍するため、callee-saved レジスタ復元は引数レジスタ設定の後かつフレーム破棄の前に安全に行う必要がある。

## 実装すること

本 ADR では、IR 構造（`mCore` と `mSSA`）を変更せず、ネイティブコード生成層だけを対象として以下の 4 項目を実装する。

### 1. 共通 CFG 生存区間解析とリニアスキャン割り付け器（`src/native/mod.rs`）

[src/native/mod.rs](../../src/native/mod.rs) に、ターゲット固有のレジスタ集合だけを受け取って各 `VReg` の配置計画を返す共通割り付け器を新設する。

```rust
pub enum RegLoc {
    Reg(u8),
    Stack(usize), // スピルインデックス（ターゲット側でフレーム内オフセットへ変換）
}

pub struct RegAllocConfig<'a> {
    pub caller_saved: &'a [u8],
    pub callee_saved: &'a [u8],
    pub direct_tail_arg_limit: usize,
}
```

割り付けアルゴリズムは次の 3 段階で実行する。

1. **基本ブロック単位の後向き生存解析**: 各 `SsaBlock` の `blk_uses` と `blk_defs`（ブロック仮引数 `bb.params` および命令出力 `dst`）を構築し、後続ブロックからの不動点反復で `live_in` と `live_out` を求める。
2. **命令内 3 点位置による区間構築**: 各命令を「事前参照点（`pos + 1`）」「呼出し発生点（`pos + 2`）」「事後参照および定義点（`pos + 3`）」の 3 点でモデル化し、全 `VReg` の生存区間 `[start, end]` と `call_positions`（呼出し発生点一覧）を集計する。入口仮引数 `func.params` および未使用ブロック仮引数には、同じプロローグで同時定義された後続仮引数と物理レジスタが衝突しないよう、最低長さ 1 以上（`[pos, pos + 1]`）の区間を与える。
3. **呼出し跨ぎ区分付きリニアスキャン**: 区間開始順で走査し、任意の呼出し発生点 `cp` に対して `start < cp && cp < end` を満たす区間（`crosses_call`）には `callee_saved` のみを候補とする。`crosses_call == false` の短寿命区間には `caller_saved` を優先し、空きが無ければ `callee_saved` を割り当てる。レジスタ枯渇時は同グループ内のアクティブ区間から最長終了位置のものを選択し、新規区間より長ければ入れ替えて古い区間を `Stack(spill_idx)` へ退避する。

### 2. 呼出し前参照と後参照の厳密分離および並列コピー解決

命令種別ごとの使用位置および呼出し判定の規則を次のとおり定める。

| 命令または終端 | 事前参照（`pre_uses`） | 内部呼出し有無（`is_call`） | 事後参照（`post_uses`） |
| --- | --- | --- | --- |
| `Const*`、`UnOp`、`LoadTag`、`LoadField`、`ClosureFlags`、`Copy`、`Select` | オペランドすべて | `false` | （なし） |
| `BinOp` | `lhs`, `rhs` | `Append` と `StrEq` のみ `true` | （なし） |
| `Call` | `args` | `true` | （なし） |
| `AllocCon`、`MakeClosure` | （なし） | `true`（`__mimoid_alloc`） | `fields` / `captures` |
| `AllocReuse` | `token` | `true`（条件付き `__mimoid_alloc`） | `fields` |
| `DropReuse`、`Dup`、`Drop` | `src` | `true` | （なし） |
| `ApplyClosure`、`ApplyClosureStep` | `closure` | `true`（`__mimoid_apply1*`） | `args` |
| `Builtin` | `args` | ランタイム関数呼び出し時 `true` | （なし） |
| `Return`、`Br`、`CondBr` | 戻り値、分岐条件、引数 | `false` | （なし） |
| `TailCall` | `args` | `args.len() > direct_tail_arg_limit` 時 `true` | （なし） |
| `TailApplyClosure` | `closure` | `true` | `args` |

`AllocCon`、`AllocReuse`、`MakeClosure`、および `ApplyClosure` の `post_uses` が関数内の他要素でも生きている場合はもちろん、同じ命令の `is_call` 発生点を跨ぐ形（`start < cp < end`）に置かれるため、割り付け器が自動的に `callee_saved` またはスピル領域へ退避し、呼出し中の物理レジスタ破壊を防ぐ。

ブロック遷移時の `emit_branch_assign` および多引数転送（`Call`、`TailCall` のレジスタ引数準備）では、転送元と転送先がいずれも物理レジスタまたは混在であっても値が壊れないよう、ターゲットの一時スクラッチレジスタまたは一時退避スロットを用いた安全な並列コピー解決（自己代入スキップ、循環時は一時退避経由で解く）を実装する。

### 3. AArch64 バックエンド（`src/native/aarch64.rs`）のレジスタ対応

[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) に次の割り付け設定を適用する。

- **レジスタ集合**: `caller_saved = &[13, 14]`（`x13`, `x14`）、`callee_saved = &[19, 20, 21, 22, 23, 24, 25, 26, 27, 28]`（最大 10 本）、`direct_tail_arg_limit = 8`。`x9`–`x11`（`T0`–`T2`）および `x15`（`T6`）は命令内スクラッチ専用として割り付け対象から除外する。
- **フレーム配置とプロローグ／エピローグ**: 使用した `callee_saved` レジスタ（`plan.used_callee`）の数だけ `[sp + save_base]` に領域を確保し、プロローグで退避し、`Return` および `TailCall` 時に必ず復元してから `ldp_fp_lr_post()` を実行する。直接 `TailCall`（8 引数以下）では、まず全引数 `x0..x7` を一時退避または非干渉順で用意した後に、`x9` 等を壊さず `used_callee` を復元してから `ldp_fp_lr_post()` と `b` を実行する。
- **ロードおよびストア命令の置き換え**: 演算、比較、分岐、およびフィールド読み書きでオペランドと出力先が `RegLoc::Reg(r)` なら直接物理レジスタを渡し（必要に応じて `mov_reg` のみ、同一レジスタなら命令自体を省略）、`RegLoc::Stack(slot)` の場合のみ `ldr_sp_off` と `str_sp_off` を出力する。

### 4. x86_64 バックエンド（`src/native/x86_64.rs`）のレジスタ対応

[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) に次の割り付け設定を適用する。

- **レジスタ集合**: `caller_saved = &[R10, R11]`（`10, 11`）、`callee_saved = &[3, 12, 13, 14, 15]`（`RBX, R12, R13, R14, R15` の 5 本）、`direct_tail_arg_limit = 6`。既存の `idiv_r`/`udiv_r`/`setcc_rax` 等が固定利用する `RAX`、`RCX`、`RDX` と引数レジスタ `RDI`、`RSI`、`R8`、`R9` は命令内スクラッチ専用として割り付け対象から除外する。
- **レジスタエンコード拡張確認**: [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) の REX プレフィックスおよび SIB（特に `R12` がベースまたはインデックスになる場合の ModRM/SIB や `REX.B` ビット設定）に誤りがないかを既存の `rex_w` および `emit_modrm_disp32` と合わせて単体テストと結合テストで確認する。`emit_modrm_disp32`（229–235 行）は `(base & 7) == 4` で SIB を正しく出す仕様になっているが、レジスタ間演算の `mov_rr`、`add_rr`、`imul_rr`、`cmp_rr`、`cmovne_rr` で `R12`–`R15`（上位 8 本）を用いたエンコードもすべて機械語検査する。
- **フレーム配置と 16 バイト整列**: 使用した `callee_saved` レジスタを `[RBP - save_base - i * 8]` に保存および復元し、`frame_size` を従来どおり 16 バイト境界へ切り上げる。`TailCall`（6 引数以下）時は、引数レジスタ `ARG_REGS` 設定の安全性を損なわない手順で `used_callee` を復元してから `epilogue()` と `jmp` を発行する。

## 実装しないこと

- グラフ彩色（Chaitin-Briggs）やループネスト深度重み付きスピル、および割り付け後のコピーコアレッシングの高度化（本 ADR では単純かつ決定的なリニアスキャンを採り、レジスタ割付導入の基盤と大幅なメモリアクセス削減を先に確立する）。
- 浮動小数点と SIMD レジスタ（`d0..d31` および `xmm0..xmm15`）の割り付け（現 `mSSA` は汎用 64 ビット値中心であるため対象外とする）。
- `mCore` インライン展開、条件付きサンク沈降、および投機的 LICM/CSE（後続の最適化 ADR）、ならびに Perceus 解放実装と循環 `LetThunk`（後続のメモリ回収 ADR）。
- WebAssembly（ローカル変数インデックス割り付け）への変更。

## 不変条件

- I1: 任意の `SsaFunc` に対して `allocate_linear_scan` が返す `RegLoc` の長さは `func.num_vregs` と一致し、同一時点で生存区間が重なる異なる 2 つの `VReg` へ同じ物理レジスタが割り当てられない（ただし `end_a <= start_b` で終了と開始が接する半開区間の再利用は許容する）。
- I2: 呼出し境界を跨ぐすべての `VReg`（`start < cp && cp < end`、および `AllocCon` / `AllocReuse` / `MakeClosure` / `ApplyClosure` / `TailApplyClosure` の事後参照オペランドを含む）は `caller_saved` に割り当てられず、必ず `callee_saved` または `RegLoc::Stack` へ配置される。
- I3: AArch64（`x13, x14, x19..=x28`）および x86_64（`R10, R11, RBX, R12..=R15`）のすべての関数において、呼び出し規約上の callee-saved レジスタが呼び出し前後および直接 `TailCall` 経路を含めて破壊されず、多数の生存変数によるスピル発生時およびブロック引数の循環入れ替え（並列コピー）時でも正しい実行結果を返す。
- I4: [benchmarks/workloads.json](../../benchmarks/workloads.json) に対する AArch64 `.text` のメモリアクセス命令数（`measure_aarch64_text_metrics` の `mem_insns`）は [初期ベースライン記録](../benchmarks/2026-12-08-baseline.md)の `1934` 本と比べて少なくとも 40% 以上減少（`1160` 本以下）する。
- I5: 既存の全結合テスト（`poc_adr0002`、`poc_adr0003`、`trampoline_adr0004`、`benchmark_and_valtype_adr0006`）および全 7 つの第 1 級ターゲットでのコンパイルが回帰なく成功し、[Cargo.toml](../../Cargo.toml) の依存ゼロ制約を維持する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 互いに重なる 15 個以上の生存変数と `Call` 境界を持つ関数 | AArch64（`12` 本超）および x86_64（`7` 本超）で超過分が `Stack` へスピルされ、生存区間重複で同じ物理レジスタが二重割り当てされない | I1, I2, I3 |
| `AllocCon`、`AllocReuse`、および `MakeClosure` のオペランドが他の生存変数と競合する関数 | オペランドが呼出しを跨ぐ `callee_saved` または `Stack` へ置かれ、`__mimoid_alloc` 後に正しいフィールド値が格納される | I2 |
| 未使用仮引数を含む多引数関数と並列交換ループ（例: `fib` 相当や `sum_loop`） | 未使用引数が有効引数と物理レジスタ衝突せず、ブロック引数間の同時スワップで値が化けない | I1, I3 |
| レジスタ上限以内の直接 `TailCall`（AArch64 は 8 引数、x86_64 は 6 引数）の実引数をすべてレジスタ上に持つ関数 | `callee_saved` 復元で引数レジスタが上書きされず末尾跳躍後に期待値を返す | I3 |
| `benchmarks/workloads.json`（6 ワークロード）および全既存テスト | AArch64 `mem_insns <= 1160` を達成し、Wasm、ARM64、および x86_64（機械語と Linux 検証）すべて期待結果を返す | I4, I5 |

## 受けいれ条件

- A1: `tests/regalloc_adr0007.rs` に `adr0007_i1_...` から `adr0007_i5_...` のテストを実装し、区間重複チェック、呼出し跨ぎ（`AllocCon`/`MakeClosure`/`ApplyClosure`）保証、スピル強制および並列コピー交換、AArch64 実機（`aarch64-apple-darwin`）での実行検証、x86_64 REX/R12–R15 命令エンコードと `objdump` / 静的検証、および `workloads.json` の `mem_insns <= 1160` をすべて通過する。
- A2: `sh scripts/run-benchmarks.sh` を実行して V1 相当の計測結果を `docs/benchmarks/` に新しいスナップショットとして記録し、[初期ベースライン記録](../benchmarks/2026-12-08-baseline.md) からの `mem_insns` 削減と `sum_loop` および `licm_loop` の高速化を確認する。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、全 7 ターゲットの `cargo check`、`sh scripts/ci/docs-refs.sh`、`sh scripts/ci/test.sh`、および `adr-guard` がすべて成功する。

## テスト設計

- **TDD 手順**: 実装前に `tests/regalloc_adr0007.rs` へ `adr0007_i1_...` から `adr0007_i5_...` のテスト（`RegLoc` と `allocate_linear_scan` のテストおよび `mem_insns <= 1160` アサーションを含む）を先に追加し、API 未定義または現行 `mem_insns == 1934` による失敗を確認してから、[src/native/mod.rs](../../src/native/mod.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) を実装する。
- **I1–I3（レジスタ割り付け健全性と ABI 整合）**: AArch64 については実際に生成した `aarch64-apple-darwin` 実行ファイルをホスト上で実行し、深いスピル（20 変数超）、並列交換ループ、部分適用クロージャ、`AllocCon` と `AllocReuse` の複合、および直接 `TailCall` をテストする。x86_64 については `R12`–`R15`、`RBX`、`R10`、および `R11` が割り付けられる関数の ELF64 オブジェクトを出力して `objdump -d`（または命令バイト検査）で正しい REX/SIB エンコード、プロローグ保存、エピローグ復元、および `TailCall` 命令順序を確認する。
- **I4 と A2（命令数と実測検証）**: `adr0007_i4` で `measure_aarch64_text_metrics` の `mem_insns <= 1160` を自動検証し、実装完了後に `sh scripts/run-benchmarks.sh` でフル計測して結果を `docs/benchmarks/` へ保存する。

## トレードオフ

- **グラフ彩色ではなくリニアスキャンを採用する理由**: コンパイル時間予算 300 秒（[ADR 0001](0001-ci-docs-only-and-time-budget.md)）と純粋 Rust の単純性を優先し、$O(V \log V)$ で動作するリニアスキャンを選択した。また、AArch64 は callee-saved 10 本、x86_64 は 5 本という十分な空きレジスタと全 CFG 後の線形化に基づく生存区間解析を組み合わせることで、スピル発生頻度を十分低く抑えられる。
- **x86_64 における固定作業レジスタの除外**: `RAX`、`RCX`、`RDX` を割り付け対象に含めない設計により、使用可能な物理レジスタは 7 本（`R10`, `R11`, `RBX`, `R12`–`R15`）に制限される。しかし、除算、シフト、および条件セット命令の暗黙レジスタ退避やライブレンジ分割の複雑さを完全に排除でき、正確性と保守性が大幅に向上する。

## 参考文献

- [IR 設計と高速化最適化および `mold` ライブラリ利用の試作評価](../research/ir-optimization-and-mold-evaluation.md)
- [回帰ベンチマーク初期ベースライン（2026-12-08）](../benchmarks/2026-12-08-baseline.md)
- [ADR 0003: 第 1 級ターゲット 7 環境へのスタンドアロンバイナリ直接生成](0003-tier1-build-targets.md)
- [ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入](0006-benchmark-harness-and-mssa-valtype.md)
- Massimiliano Poletto and Vivek Sarkar, *Linear Scan Register Allocation*, ACM TOPLAS 21(5), 1999.
