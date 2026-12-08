# `mimoid` の設計原則、IR 体系、高速化手法、および LLVM への優位性の総括

本文書は、Emet、`Haskell`、および `Scala 3` を対象とした一連の PoC 実装（[ADR 0001](../adr/0001-ci-docs-only-and-time-budget.md) から [ADR 0010](../adr/0010-mold-native-link-boundary.md)）と、ベンチマーク計測および外部コンパイラ連携調査の結果を統合した技術総括である。
`mimoid` が採る設計原則、中間表現 `mCore` と `mSSA` の完全な命令一覧、実装済みの高速化手法と実測効果、および汎用 LLVM IR に対する優位性とトレードオフを、現行 `main` の実コードと実測記録に基づいて整理する。

## 設計原則

`mimoid` の設計は、言語レベルの制約と実装規律を組み合わせた 4 つの原則の上に成り立っている。
個別の最適化パスを増やす前に、これらの原則によって中間表現の複雑さと実行時分岐の源泉を構造的に抑えている。

### 1. 純粋第一級と不変ヒープの既定

`mimoid` は値とヒープオブジェクトを既定で不変として扱い、可変状態と外部副作用をエフェクト境界へ閉じ込める。
C および C++ を前提とする汎用バックエンドとは異なり、ローカル変数のアドレス取得、任意バイトのポインタ算術、Strict Aliasing 前提のメタデータ、および符号付きオーバーフローなどの未定義動作（UB）モデルをコア IR へ持ち込まない。
そのため、後段の最適化器は複雑なエイリアス証明や実行時ガード分岐を張らずに、純粋性と不変性を根拠として命令移動や分岐削減を確定できる。

### 2. Simple Made Easy と 1 責務分離

コンパイラの各段階は、互いに絡み合わない単純な責務へ切り分ける方針を採る（Rich Hickey「Simple Made Easy」および UNIX 哲学に基づく）。
具体的には、[src/mcore.rs](../../src/mcore.rs) が言語高水準の意味論（型クラス単相化、依存型消去、Algebraic Effect の 3 分類低下、サンク沈降と正格化、インライン展開、自動 CPS 変換）を受け持ち、[src/mssa.rs](../../src/mssa.rs) がブロック引数付き CFG-SSA 上での最適化、Perceus 参照カウント挿入、値種別推論、および統一トランポリン降格を担う。
さらにコード生成（[src/wasm.rs](../../src/wasm.rs)、[src/component.rs](../../src/component.rs)、[src/native/](../../src/native)）と複数オブジェクト結合リンカ境界（`linker/` の `mimoid-link`）を切り離すことで、表現の責務が層をまたいで漏れ出すのを防いでいる。

### 3. コア無依存性とセルフホスティング WASI 互換

[Cargo.toml](../../Cargo.toml) の `[dependencies]` は空のまま維持し、標準ライブラリだけで完結する構成を守っている。
この制約により、[build-compiler.sh](../../scripts/build-compiler.sh) が生成するネイティブ版 `mimoid` だけでなく `wasm32-wasip1` 版コンパイラ `mimoid.wasm` を含む第 1 級ターゲット 7 環境すべてを単一コードベースからビルドできる。
[ADR 0010](../adr/0010-mold-native-link-boundary.md) で導入した `rui314/mold` 連携も、ワークスペース外の独立クレート `linker/` と専用サブプロセス境界へ隔離することで、コアの依存ゼロ原則、WASI 互換性、および親プロセスの安全性を両立している。

### 4. ADR 先行、不変条件 TDD、および実測規律

すべての設計変更と機能追加は、`Status: proposed` の ADR を先に起票して不変条件（`I1` 以降）と境界入力表を定め、先に失敗テストを書いてから本体を実装する手順を採る。
性能とコード品質の改善は推測ではなく [benchmarks/](../../benchmarks) の共通 7 ワークロードと [run-benchmarks.sh](../../scripts/run-benchmarks.sh) を用いて実測し、結果を [docs/benchmarks/](../benchmarks) の不変スナップショットとして保存する。
さらに、`adr-guard` による過去 ADR と計測記録の改変防止と [docs/budgets.md](../budgets.md) の CI 時間予算 300 秒以下を組み合わせ、変更の妥当性とビルド軽快さを継続的に担保している。

## IR 一覧とパイプライン境界

現行 `main` のバックエンドは、フロントエンド AST から 2 段階の中間表現（`mCore` と `mSSA`）を経て、各ターゲットバイナリへ低下する（[src/lib.rs](../../src/lib.rs) の `compile_modules`）。

```
AST JSON / ast::Module
  -> mcore::elaborate_and_optimize  (CoreProgram: 意味論正規化と高レベル最適化)
  -> mssa::lower_to_ssa             (SsaProgram: CFG-SSA 最適化と型推論と Perceus 挿入)
  -> mssa::lower_trampolines        (SsaProgram: 非末尾や Wasm PlainCall 向け Bounce 降格)
  -> wasm / component / native      (.wasm / .o / ET_EXEC / MH_EXECUTE)
  -> [任意] mimoid-link (mold)      (複数 .o と外部ライブラリ結合)
```

### 共通メタ表現（`ValType`、`Purity`、`PrimOp`）

両 IR を横断して参照される主な補助型は、[src/builtins.rs](../../src/builtins.rs) と [src/mcore.rs](../../src/mcore.rs) に定義されている。

| 型とファイル | 列挙値または構造 | 役割 |
| --- | --- | --- |
| `ValType`（`src/builtins.rs`） | `Scalar`, `HeapPtr`, `SmallInt`, `Unknown` | 半束 join により各 `VReg`、コンストラクタフィールド、仮引数の表現種別を区別し、スカラー RC 省略と `ptr_mask` 生成に使う（`SmallInt` は将来拡張用） |
| `Purity`（`src/mcore.rs`） | `TotalPure`, `PartialPure`, `ReadOnlyEffect`, `MutOrHostEffect` | 4 段階の純粋性順序を定め、非トラップかつ停止保証のある `TotalPure` 式だけに投機的 LICM と無条件分岐消去を許可する |
| `CycleMode`（`src/mcore.rs`） | `StrictCycleError`, `Blackhole` | 循環 `LetThunk` の扱い区分を表す |
| `HandlerKind`（`src/mcore.rs`） | `TailResumptive`, `Abortive`, `GeneralCont` | Algebraic Effect ハンドラの継続利用形態を 3 分類する |
| `ConstraintPred`（`src/mcore.rs`） | `GtZero`, `GeZero`, `NeZero` | 精製型や依存型から `Assume` へ抽出した整数制約を保持する |
| `PrimOp`（`src/mcore.rs`） | `Add`, `Sub`, `Mul`, `Div`, `Mod`, `Neg`, `Eq`, `Ne`, `Lt`, `Le`, `Gt`, `Ge`, `Append`, `StrEq` | 整数算術比較と文字列結合比較の基本演算を表す |

### 高レベル純粋 IR：`mCore`（[src/mcore.rs](../../src/mcore.rs)）

`CoreProgram` は `funcs: Vec<CoreFunc>` と `ctors: BTreeMap<String, CtorInfo>` で構成される。
`CoreFunc` は `name`、`is_pub`、`params`、`param_types`、`ret_type`、`erased_params`、`constraints`、`assumes`、`purity`、および `body: CoreExpr` を保持する。
式 `CoreExpr`（全 22 変種）の体系は次のとおりである。

| 分類 | `CoreExpr` 変種 | 意味と用途 |
| --- | --- | --- |
| 値と変数 | `Var`, `IntLit`, `BoolLit`, `StrLit`, `UnitLit`, `Erased` | 変数参照、即値定数、ユニット、および依存型消去後の証明引数プレースホルダ |
| 束縛と遅延 | `Let { purity }`, `LetThunk { cycle_mode }`, `Force` | 正格束縛、遅延計算または自己参照構造を許すサンク束縛、および強制評価 |
| 局所制御 | `Join { params, body, cont }`, `Jump { args }` | クロージャ確保を伴わずに分岐合流を表す共有継続（Join Point） |
| 演算と構造 | `Prim`, `MakeCon`, `Case`, `If`, `Assume` | 基本演算、データ構築、タグ分岐パターンマッチ、条件分岐、精製制約注入 |
| 関数とクロージャ | `App { is_tail }`, `BuiltinCall`, `Closure`, `CallClosure { is_tail }` | 飽和直接呼出し、組込関数呼出し、閉包生成、高階クロージャ呼出し |
| Algebraic Effect | `Perform`, `Handle`, `Resume` | エフェクト発行、3 分類対象となるハンドラ境界（`CoreHandler`）、継続再開 |

### 低レベル CFG-SSA IR：`mSSA`（[src/mssa.rs](../../src/mssa.rs)）

`SsaProgram` は `funcs: Vec<SsaFunc>` と `ctors` から成り、各 `SsaFunc` は `params`、`borrowed_params`、`returns_bounce`、`step_func`、`vreg_types`、`ret_type`、`purity`、およびブロック引数形式の `blocks: Vec<SsaBlock>` を持つ。
`mSSA` では `phi` 命令を持たず、基本ブロック `SsaBlock` の `params: Vec<VReg>` に対して終端命令から実引数を渡す。
命令 `SsaInst`（全 22 変種）と終端命令 `SsaTerm`（全 6 変種）の完全一覧は次のとおりである。

| 分類 | 命令または終端 | 役割 |
| --- | --- | --- |
| 定数と算術 | `ConstInt`, `ConstBool`, `ConstStr`, `BinOp`, `UnOp`, `Select`, `Copy` | 即値ロード、二項および単項演算、分岐なし条件選択（`csel` / `cmovne`）、レジスタコピー |
| ヒープと循環 | `AllocCon`, `LoadTag`, `LoadField`, `StoreField`, `MakeImmortal` | コンストラクタ確保、タグとフィールド読出し、循環セル後埋め書込み、`rc = i32::MAX` 設定 |
| Perceus RC | `DropReuse`, `AllocReuse`, `Dup`, `Drop` | 所有解除と再利用トークン抽出、トークン消費再利用、参照カウント増減と再帰解放 |
| 呼出しと閉包 | `Call`, `MakeClosure`, `ClosureFlags`, `ApplyClosure`, `ApplyClosureStep`, `Builtin` | 直接呼出し、クロージャ生成とオフセット 20 フラグ検査、直接適用とトランポリン段階適用、組込 |
| 終端（`SsaTerm`） | `Br`, `CondBr`, `TailCall`, `TailApplyClosure`, `Return`, `Trap` | ブロック引数付き無条件/条件分岐、末尾関数呼出し、末尾クロージャ適用、返却、異常停止 |

### 実行時ヒープとトランポリンのバイナリ規約

全ターゲットの実行時レイアウトとタグ規約は、`mSSA` から機械語および Wasm へ共通で共有されている。

- **コンストラクタヘッダ（`16 + fields.len() * 8` バイト）**: オフセット 0 に参照カウント `rc: i32`（`i32::MAX` は不死）、オフセット 4 に `tag: u32`、オフセット 8 に `arity: u32`、オフセット 12 に `ValType::HeapPtr` フィールドを表す 32 ビット `ptr_mask: u32` を配置する。
- **クロージャヘッダ（`24 + captures.len() * 8` バイト）**: 共通 16 バイトヘッダの後続として、オフセット 16 に関数参照またはテーブル添字、オフセット 20 にトランポリン用ステップフラグ（`ClosureFlags` で参照）を配置し、`TAG_CLOSURE`（本体のみ解放）として扱う。
- **統一トランポリン用予約タグ**: `TAG_TRAMP_DONE = 0x5452_444E`、`TAG_TRAMP_MORE = 0x5452_4D52`、および `TAG_TRAMP_PACK = 0x5452_504B` を定義し、借用パックの誤解放を防ぐため `ptr_mask = 0` に固定している。

## これまでの PoC で実装および検証した高速化手法

`main` に順次取り込まれた最適化パス群は、`mCore` 上の意味論簡約、`mSSA` 上の SSA 最適化と Perceus メモリ管理、およびバックエンドのレジスタ割り付けとリンク分離の 4 群に分かれる。

### 1. 言語機能コストの事前消去（[ADR 0002](../adr/0002-emet-wasm-poc.md)、[ADR 0004](../adr/0004-auto-trampoline-fallback.md)）

- **型クラス単相化と依存型消去**: `specialize_typeclasses` が静的型から `instance` 実装への直接呼び出しへ展開し、`erase_unused_dependent_params` が未使用の証明と添字パラメータを除去するとともに精製制約を `Assume` へ抽出する。
- **Algebraic Effect の 3 分類直展開**: `lower_algebraic_effects` がハンドラを分類し、`TailResumptive` は継続クロージャを一切割り当てずに状態付きインライン処理へ変換する。
- **自動 CPS 変換と統一トランポリン**: 非末尾再帰 SCC を自動 CPS 変換したうえで、自己末尾再帰は `Br` ループへ、直接 TCO できない経路（Wasm `PlainCall` 時の相互末尾再帰、ネイティブの引数レジスタ上限 8 本または 6 本超の `TailCall`、および `TailApplyClosure`）だけを `lower_trampolines` で `Bounce` ループへ自動降格する。

### 2. 需要解析、小関数インライン展開、投機的 LICM、および CSE（[ADR 0008](../adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)）

- **条件付きサンク沈降と需要正格化**: `sink_conditional_thunks` が片側分岐または純粋束縛内側でのみ使われる `LetThunk` を需要側へ沈降させた後、`strictify_thunks` が確実到達な束縛だけを正格 `Let` へ昇格する。
  これにより `lazy_unused`（`x = 100000`）で先行実行されていた 100 万回ループが未使用分岐内へ落ち、ARM64 実測時間は `2.1470 ms` から `0.0000 ms` へ消滅した。
- **小関数インライン展開と手続き間純粋性伝播**: `inline_small_funcs` が 32 ノード以下の非再帰かつ非効果の小関数を α 変換付きで最大 2 周展開し、`simplify_core` による定数畳み込みと `ConstraintElimination` へ接続する。
  あわせて `propagate_interprocedural_purity` がコールグラフ上で `Purity` を高精度化する。
- **分岐なし化、投機的 LICM、および CSE**: `mSSA` 上で `if_convert_diamonds` が純粋条件分岐を `Select`（`csel` / `cmovne`）へ変換し、`licm_ssa` が `bb0 -> bb1` ループから非トラップかつ非確保の `TotalPure` 演算をプレヘッダへ巻き上げ、`cse_ssa` が支配木上の冗長計算を除去する。
  これにより `licm_loop`（500 万回）はレジスタ割付後の `14.1308 ms` から `8.1448 ms`（初期ベースライン `68.7090 ms` 比で約 8.4 倍）へ高速化した。

### 3. `ValType` 区別、FBIP 末尾再利用、Perceus `Drop`、および循環 `LetThunk`（[ADR 0006](../adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md)）

- **スカラー RC 省略と `ptr_mask` 再帰解放**: `ValType::Scalar` と推論された仮想レジスタに対する `Dup` / `Drop` の命令生成を全面省略し、コンストラクタヘッダオフセット 12 の `ptr_mask` と `__mimoid_dup` / `__mimoid_drop` によってヒープ参照だけを正確に辿って `free` へ返す（不死セル `rc == i32::MAX` と `TAG_TRAMP_*` は安全に除外する）。
- **テール保持型 FBIP 再利用（`AllocReuse` 伝播）**: `Case` の再利用分岐が `lower_tail_expr` と自己ループ `Br` を維持するよう修正し、さらに `App` と `CallClosure` の引数位置にある `MakeCon` へも `reuse_token` を 1 回限り伝播する。
  その結果、`list_fbip`（200 × 1000）では ARM64 確保回数が `201,201 回` から `1,201 回`（99.4% 減）、ピーク生存量が `6,435,216 B` から `35,216 B`（183 分の 1）、Wasm 合計メモリ増加量が `38,600,704 B` から `262,144 B`（147 分の 1、時間 `38.4957 ms` → `2.7814 ms`）へ劇的に削減された。
- **循環 `LetThunk` 対応**: `StoreField` と `MakeImmortal` によるダミーセル事前確保、環境束縛、およびフィールド書き戻しにより、`cyclic_ones`（1 万要素走査）が 1 セル（`32 B`、ARM64 `0.0304 ms`、Wasm `0.1620 ms`）で全 7 ターゲット動作に到達した。

### 4. ネイティブリニアスキャンレジスタ割り付けと `mold` 境界（[ADR 0007](../adr/0007-native-linear-scan-regalloc.md)、[ADR 0010](../adr/0010-mold-native-link-boundary.md)）

- **CFG 生存解析ベースのリニアスキャン**: [src/native/mod.rs](../../src/native/mod.rs) に共通 `allocate_linear_scan` を実装し、AArch64（`x13`–`x14` と `x19`–`x28`）および x86_64（`R10`–`R11` と `RBX` / `R12`–`R15`）で短寿命値、呼出し跨ぎ値、および呼出し後初期化オペランドを割り当て、ブロック引数を並列コピーで解決した。
  これにより `workloads.json` の AArch64 メモリ命令数は `1,934` から `930`（51.9% 減）へ半減し、`sum_loop`（500 万回）は `36.4182 ms` から `6.3782 ms` へ 5.7 倍高速化した。
- **`mold` ライブラリ連携の独立境界**: ルート無依存のまま `linker/`（`mimoid-link`）が `mold-elf` と `mold-macho` を利用して Mach-O と ELF64 をリンクでき、ベンチマーク結合等の複数オブジェクト生成も純粋 Rust リンカライブラリで実行できる。

### 共通 7 ワークロードの実測推移（`aarch64-apple-darwin` / Wasm）

[docs/benchmarks/](../benchmarks) に記録した 4 時点のスナップショット（初期ベースライン、`ADR 0007` 後、`ADR 0008` 後、`ADR 0009` 後）の比較は次のとおりである。

| 指標 / ワークロード | 初期（[ADR 0006](../benchmarks/2026-12-08-baseline.md)） | RegAlloc 後（[ADR 0007](../benchmarks/2026-12-08-regalloc.md)） | Inline+LICM 後（[ADR 0008](../benchmarks/2026-12-08-inlining-licm.md)） | 循環+Perceus 後（[ADR 0009](../benchmarks/2026-12-08-cyclic-perceus.md)） |
| --- | --- | --- | --- | --- |
| AArch64 静的命令（総数 / メモリ） | `3692` / `1934` | `3113` / `930` | `3176` / `1004` | `3481` / `1101` |
| `sum_loop`（ARM64 / Wasm） | `36.4182 ms` / `14.9623 ms` | `6.3782 ms` / `12.9111 ms` | `8.3352 ms` / `15.4690 ms` | `8.4576 ms` / `18.2478 ms` |
| `licm_loop`（ARM64 / Wasm） | `68.7090 ms` / `19.4511 ms` | `14.1308 ms` / `18.2418 ms` | `8.1448 ms` / `24.6498 ms` | `8.4996 ms` / `23.5473 ms` |
| `lazy_unused`（ARM64 / Wasm） | `6.6776 ms` / `2.9895 ms` | `2.1470 ms` / `3.1536 ms` | `0.0000 ms` / `0.0003 ms` | `0.0000 ms` / `0.0004 ms` |
| `list_fbip` ARM64 確保 / 時間 / ピーク | `201201 回` / `2.3124 ms` / `6435216 B` | `201201 回` / `4.9996 ms` / `6435216 B` | `201201 回` / `2.5270 ms` / `6435216 B` | `1201 回` / `0.7282 ms` / `35216 B` |
| `list_fbip` Wasm 時間 / 初回メモリ | `42.3517 ms` / `6422528 B` | `32.7715 ms` / `6422528 B` | `38.4957 ms` / `6422528 B` | `2.7814 ms` / `65536 B` |
| `tree_fbip` ARM64 ピーク（hits / frees） | `25511296 B`（0 / 0） | `25511296 B`（0 / 0） | `25511296 B`（0 / 0） | `6860048 B`（`478966` / `478972`） |
| `non_tail` ARM64 ピーク（hits / frees） | `6400160 B`（0 / 0） | `6400160 B`（0 / 0） | `6400160 B`（0 / 0） | `1600192 B`（`149999` / `150004`） |
| `cyclic_ones`（ARM64 / Wasm） | コンパイル不可 | コンパイル不可 | コンパイル不可 | `0.0304 ms`（`1 回`, `32 B`）/ `0.1620 ms` |

## LLVM に対する `mimoid` の優位性とトレードオフ

一連の調査（[不要な LLVM IR 要素の整理](llvm-ir-unneeded-elements.md) と [OSS ライブラリコンパイル検証](oss-libraries-compilation-trial.md)）と上記実装から、関数型言語特化バックエンドとして LLVM IR に対して得られる構造的優位性は 4 点に集約される。

### 1. 不変性と純粋性による解析コストとガード分岐の消滅

LLVM は C/C++ のポインタ別名参照と可変メモリを前提とするため、`LICM`、`GVN`、および `DCE` を動かす前に高コストな `AliasAnalysis` と `MemorySSA` 走査、あるいは不変性推論パス（`FunctionAttrs` / `Attributor`）を回し、証明できなければ `LoopVersioning` の実行時重複検査分岐を挿入する。
対照的に `mimoid` では、`mCore` と `mSSA` 自体が「不変ヒープと 4 段階 `Purity`」および「`Assume` による精製制約」を型および命令レベルで保持するため、`TotalPure` 式への投機的 LICM、CSE、および `Select` 化をエイリアス検査分岐なしで即座に確定できる。
さらに不変オブジェクトを前提とするため、世代別 GC のライトバリア分岐やロック分岐も不要になる。

### 2. 高レベル語彙（Perceus、サンク、エフェクト、TCO）の欠落防止

汎用 LLVM IR へ直接低下させた場合、ADT のコンストラクタアリティ、借用パラメータ境界、サンクの遅延需要、`TailResumptive` エフェクト、および「直前の `Case` で一意所有が壊れたセルを末尾の `AllocCon` へ破壊的再利用できる」という高レベル情報が、`ptr`、`alloca`、`invoke`、および関数境界の背後に散逸する。
`mimoid` はこれらを `mCore`（`LetThunk`、`Join`、`Handle`）と `mSSA`（`ValType`、`DropReuse`、`AllocReuse`、`ptr_mask`、`TAG_TRAMP_*`）の一次語彙として保持し続けるため、`list_fbip` で確認した確保数 99.4% 減と Wasm メモリ 147 分の 1 削減のような最適化を IR の設計そのままから自然に引き出せる。

### 3. 巨大な IR 仕様とランタイム制約からの解放とコンパイル速度

[不要な LLVM IR 要素の整理](llvm-ir-unneeded-elements.md) で特定したとおり、`mimoid` は `phi`、`alloca`、`getelementptr`、`ptrtoint`/`inttoptr`、`undef`/`poison`/`nsw`、`invoke`/`landingpad`/Windows SEH、`@llvm.coro.*`、`@llvm.gc.*`、および数十種の C ABI 属性と ODR リンケージをすべて持ち込まない。
この引き算により、`mimoid` 本体は外部依存ゼロかつ `src/` 配下 19,317 行の純粋 Rust コードに収まり、WASI 版 `mimoid.wasm` としても動作し、さらに [OSS ライブラリコンパイル検証](oss-libraries-compilation-trial.md) では GHC 公式 25 ファイル（`89.74 ms`）、Scala 3 公式 25 ファイル（`39.91 ms`）、および Scala 3 OSS 13 ライブラリ 1,870 ファイル（`5,964 ms`）という高速なバックエンド変換を達成している。

### 4. 現時点で LLVM が優位な領域（明示的なトレードオフ）

一方で、汎用バックエンドとしての LLVM が現時点で明らかに優位な領域も存在する。
第一に、密な数値計算ループに対する `LoopVectorize` と `SLPVectorizer` による SIMD 自動ベクトル化、および浮動小数点数と多段のグラフ彩色レジスタ割り付けは、`mimoid` では未実装または今後の [ロードマップ](../roadmap.md) 課題である。
第二に、`tree_fbip` や `non_tail` のような非末尾再帰は、現行の統一トランポリンが再帰 1 段ごとに CPS 継続とバウンスセルをヒープ確保するため（`tree_fbip` ARM64 で `18.1554 ms`、確保回数 `692,832 回`）、通常のコールスタックを使える小規模かつ浅い非末尾再帰に対する直接呼出し温存や選択的アンボックス化が今後の性能課題として残っている。
第三に、任意 C/C++ コードとの密な混在コンパイルや多種多様なターゲット固有組込命令の生成では LLVM が広範な資産を持つため、`mimoid` は「純粋関数と不変データが支配的な領域で最大効果を発揮し、C/システム境界は `--emit obj` と `mimoid-link`（`mold`）で繋ぐ」位置づけを明確に保っている。

## 参考文献

- [仕様書](../specifications.md)
- [ロードマップ](../roadmap.md)
- [LLVM の最適化手法と純粋性と可変性制限による高速化の調査](llvm-optimizations-and-purity.md)
- [最適化手法の考案と LLVM パスの取捨選択に関する調査](optimization-techniques-and-llvm-triage.md)
- [`mimoid` において不要な LLVM IR 要素と必要な特有最適化の整理](llvm-ir-unneeded-elements.md)
- [`mimoid` 最適化コンパイラバックエンド仕様案](backend-specification-draft.md)
- [IR 設計と高速化最適化および `mold` ライブラリ利用の試作評価](ir-optimization-and-mold-evaluation.md)
- [Haskell と Scala 3 の OSS ライブラリを用いたコンパイル検証](oss-libraries-compilation-trial.md)
- [回帰ベンチマーク計測（2026-12-08: 循環 LetThunk、FBIP 末尾再利用、Perceus drop 後）](../benchmarks/2026-12-08-cyclic-perceus.md)
- [ADR 0002](../adr/0002-emet-wasm-poc.md) 〜 [ADR 0010](../adr/0010-mold-native-link-boundary.md)
