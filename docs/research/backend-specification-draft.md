# `mimoid` 最適化コンパイラバックエンド仕様案

本文書は、[LLVM の最適化手法と純粋性と可変性制限による高速化の調査](llvm-optimizations-and-purity.md)、[対象言語とバックエンド構成の調査](target-languages-and-backend-architecture.md)、および [最適化手法の考案と LLVM パスの取捨選択に関する調査](optimization-techniques-and-llvm-triage.md) に基づいて初期設計を行い、その後 [ADR 0002](../adr/0002-emet-wasm-poc.md) から [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md) の採択結果および OCaml 5、F# 8、Koka 3.2.9 の 3 言語 PoC 評価を反映した改訂版仕様案である。
本文書は `docs/research/` に置く長期の仕様案（仮仕様）であり、現時点で実装済みの確定仕様は [仕様書](../specifications.md) と各 ADR（`docs/adr/`）を正とし、未実装の機能計画は [ロードマップ](../roadmap.md) で管理する。

## 設計目標と基本原則

`mimoid` は純粋関数型言語の特性を軸に分岐と投機的実行の負荷を削り、LLVM および外部クレート（`Cargo.toml` の `[dependencies]` は空）に依存しない純粋 Rust 実装として 7 つの第 1 級ターゲットへ同一の最適化基盤を提供する。
この目的のため、仕様案全体を通じて次の 5 つの原則を置く。

1. **純粋第一級と不変既定**: 値とヒープオブジェクトは既定で不変とし、可変状態と外部副作用は明示的なエフェクト境界の内側へ閉じ込める。
2. **純粋性と停止性の分離**: 副作用がないこと（`PartialPure`）と、トラップや非停止を起こさず投機実行や削除が安全であること（`TotalPure`）を IR の属性として厳密に区別する。
3. **2 段階 IR による責務分離**: 高レベル関数型最適化は型付き ANF と Join Point から成る `mCore` で完結させ、参照カウント、ループ化、ベクトル化、および低レベルスカラ最適化は SSA 形式の `mSSA` で行う。
4. **Perceus と再利用（FBIP）の主軸化**: トレーシング GC のライトバリア分岐を避けるため、借用推論とドロップ直後の破壊的再利用を伴う決定論的参照カウントを既定のメモリ管理とする。
5. **相互末尾呼び出しとスタック安全性の第一級保証**: 末尾呼び出し最適化（TCO）および非末尾再帰に対する有界直接再帰と自動トランポリンフォールバックを、最適化の任意オプションではなくバックエンドと IR 構造が保証する不変条件として扱う（[ADR 0004](../adr/0004-auto-trampoline-fallback.md)、[ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。

## パイプライン全体構成

`mimoid` のコンパイルパイプラインは、言語非依存の安定入力契約 `mcore-ir v1`（[ADR 0011](../adr/0011-frontend-core-ir-boundary.md)）を介したフロントエンド接続層と 3 つのバックエンド層から構成する。
現在、Emet フロントエンド（`--features emet-frontend`）に加え、外部 PoC として OCaml 5、F# 8、および Koka 3.2.9 が `mcore-ir v1` へ接続済みであり、Haskell（GHC Core / STG）および Scala（Scala Native NIR）は今後の接続予定である。

```mermaid
flowchart TD
    F1["Emet AST / Core\n(任意機能 emet-frontend)"] --> M0
    F2["実証済み PoC 群\n(OCaml 5 / F# 8 / Koka 3.2.9)"] --> M0
    F3["計画中フロントエンド\n(GHC Core / Scala NIR)"] --> M0

    M0["安定入力契約: mcore-ir v1\n(FrontendCoreModule / --no-default-features 分離)"] --> L1
    L1["Layer 1: mCore\nTyped ANF + Join Points + Purity Lattice\n(単相化 / Effect 低下 / 既知クロージャ直接化 / Case-of-MakeCon / 有界直接再帰+CPS)"]
    L1 -- "Phase 2: ValType 推論, Borrow 推論, Perceus RC + FBIP Reuse, 統一トランポリン" --> L2

    L2["Layer 2: mSSA\nCFG-SSA (Block Args) + 隔離 MemorySSA 構想\n(TailToLoop / ConstraintElim / 投機 LICM / GVN-CSE / 構想: Vectorize)"]
    L2 -- "Phase 4: リニアスキャン割り付け, ABI とバイナリ出力" --> N1
    L2 -- "Phase 4: Wasm 構造化制御, 線形メモリ RC" --> W1

    N1["Layer 3a: Native\nx86_64 / aarch64\n(ELF / Mach-O, TailCC, 任意 mold リンク)"]
    W1["Layer 3b: WebAssembly\nunknown / wasip1 / wasip2\n(return_call, 線形メモリ RC)"]
```

コンパイラ本体は外部 C/C++ ライブラリ（LLVM を含む）に依存しない純粋 Rust クレートとして実装済みであり、ネイティブバイナリ版に加えて WASI 版コンパイラ（`mimoid.wasm`）としても同一の入力とオプションを受理する（[ADR 0002](../adr/0002-emet-wasm-poc.md)、[ADR 0003](../adr/0003-tier1-build-targets.md)）。
一方、複数オブジェクト結合や外部 C ライブラリの動的リンクが必要なネイティブ環境向けには、ルートワークスペースから独立した別クレート `linker/`（`mimoid-link`、`rui314/mold` 利用）を切り出して境界を隔離している（[ADR 0010](../adr/0010-mold-native-link-boundary.md)）。

## Layer 1: 高レベル純粋 IR（`mCore`）仕様案

`mCore` はフロントエンドの型検査済み表現を受け取り、高レベルの関数型最適化を行うための型付き A-Normal Form（Typed ANF）ベースの IR である。

### 型体系

`mCore` の型は、値表現の大きさと可変性の有無を明確に分離する。

| 分類 | 型表現 | 説明 |
| --- | --- | --- |
| 固定幅スカラ | `Bool`, `Char`, `I8..I64`, `U8..U64`, `F32`, `F64`, `Unit` | レジスタまたは Wasm スタック上の非ボックス化スカラ値 |
| 任意精度数値 | `ExactInt`, `ExactRat` | Emet の $2^{4096}$ 未満数値など。低下時にタグ付き Small-Int とヒープ表現のハイブリッドへ展開する |
| 直積と直和 | `Tuple(T...)`, `Adt(Id, Variants)` | 不変のタプルおよび代数的データ型。非ボックス化候補として表現サイズを保持する |
| 不変列 | `Slice<T>`, `ImmBytes` | 文字列や不変配列のスライスおよび参照共有ビュー |
| 関数と遅延 | `Fn(Args -> Ret, Purity, Effects)`, `Thunk<T, CycleMode>` | 直接呼び出し可能関数、クロージャ、および明示的遅延計算 |
| 隔離可変と効果 | `MutCell<T>`, `EffectToken<Row>` | `MutOrHostEffect` の内側だけで操作を許す可変参照と線形効果トークン |
| 消去項と証明 | `Erased`, `Assume(Constraint)` | 依存型から引き継ぐ実行時ゼロサイズ項および不変条件制約 |
| 継続と証拠 | `Evidence<Eff>`, `Cont<A, B>` | Algebraic Effect のハンドラ証拠と限定継続クロージャ |

### 構文要素と Join Point

`mCore` の式はすべての部分式が変数に束縛される ANF 形式を採り、評価順序を構文上固定する。

- **`Let(x, e1, e2)`**: `e1` を正格評価して `x` に束縛し、`e2` を評価する。
- **`LetThunk(x, cycle_mode, e1, e2)`**: `e1` を遅延サンクとして割り当て、初回 `Force(x)` 時に評価してメモ化する。循環を伴う `LetThunk` については、`mSSA` 低下時にフィールド後埋め（`StoreField`）と不死化（`MakeImmortal`）で表現する方式を採る（[ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md)）。`cycle_mode` のうち、`StrictCycleError`（Emet `where` 向け）は自己参照をエラーとして扱い、`Blackhole`（Haskell 向け設計案）は停止しない計算として扱う。
- **`Join(j, params, body, cont)` と `Jump(j, args)`**: 末尾位置にある制御合流点（Join Point）を関数束縛と同等の語彙で表す。`Jump` はスタックフレームを積まない局所分岐であり、`Case` 内の重複コードを合流させつつ末尾呼び出し性を保つ。
- **`Case(scrutinee, alts, default)`**: コンストラクタタグ、リテラル、または Small-Int タグによる網羅的分岐を行う。
- **`App(callee, args)` と `TailApp(callee, args)`**: 関数適用と明示的な末尾呼び出し。相互再帰を含む末尾位置は必ず `TailApp` として表現する。
- **`Prim(op, args)` と `EffectOp(token, op, args)`**: 純粋プリミティブ演算およびホストエフェクト境界を伴う操作。
- **`Perform(eff, op, args)` と `Handle(body, eff, handlers, ret_clause)`**: ユーザー定義 Algebraic Effect の発生とハンドラ境界。`handlers` は `resume` の利用形態により `TailResumptive`、`Abortive`、または `GeneralCont` へ分類する。同一関数内ハンドラでは `If` と `Case` の各分岐へ `Handle` を押し下げ、関数境界を越える `Perform` は静的コールグラフ解析で到達可能な操作だけを特定して `TailResumptive` 群へ証拠クロージャ引数を、`GeneralCont` または `Abortive` を含む群へ `__EffDone` と `__EffYield` の単一ショットバウンス表現を適用し、未捕捉 `Perform` と同一ハンドラ内複数回 `Resume` を構造化エラーとして拒否する（[ADR 0012](../adr/0012-general-handle-branches-and-dynamic-effects.md)）。マルチショット継続（複数回 `Resume` 時の `dup` 複製）は将来の拡張案として残す。
- **`Assume(pred, body)`**: 依存型の添字制約や証明型から抽出した不変条件（例：`n > 0`、`i < len`）。実行命令は生成せず、`mSSA` の `ConstraintElimination` へ引き渡す。

### 純粋性、停止性、およびエフェクトの 4 段階階層

`mCore` のすべての関数とプリミティブ演算には、次の 4 段階の純粋性属性（Purity Lattice）のどれか一つを付与する。

| 属性 | 書き込みと I/O | トラップ、非停止、循環エラー | DCE（未使用削除） | CSE（重複統合） | 投機移動（未到達分岐前） | 分岐なし化（`select` 化） |
| --- | --- | --- | --- | --- | --- | --- |
| `TotalPure` | なし | 起こさない（有限時間停止を保証） | 可 | 可 | 可 | 可 |
| `PartialPure` | なし | 起こし得る（ゼロ除算、範囲外、循環、上限超過） | 不可（または厳密互換外のみ要証明） | 支配領域内で可 | 不可（必ず到達する位置のみ可） | 条件付き不可 |
| `ReadOnlyEffect` | 読取のみ | 起こし得る | 不可 | 不変区間内で可 | 不可 | 不可 |
| `MutOrHostEffect` | あり | 起こし得る | 不可 | 不可 | 不可 | 不可 |

手続き間解析はこの属性をボトムアップの不動点計算で伝播し、ある関数内のすべての式が `TotalPure` かつ再帰の減少尺度が静的に確認された場合、その関数自体を `TotalPure` へ昇格させる。
また、ユーザー定義 Algebraic Effect を処理する `Handle` 式は、その内部のハンドラ実装が外部 I/O や `MutOrHostEffect` を含まず当該エフェクト行を閉じた場合、外側から見て `TotalPure` または `PartialPure` へ純粋性を回復（Effect Masking）する。

## Layer 2: 中レベル SSA IR（`mSSA`）仕様案

`mSSA` はターゲット非依存の低レベル最適化とメモリ管理の明示化を行う制御フローグラフ型 SSA（CFG-SSA）である。

### ブロック引数形式とメモリ分離

制御フローは基本ブロックのグラフで表し、LLVM の `phi` 命令の代わりにブロック引数（Block Arguments）を採用する。
ブロック終端命令は `Br`、`CondBr`、`Switch`、`TailCall`、`Return`、`Trap` の 6 種とする。

ヒープ参照は型レベルで 2 系統に分離する。
第一は **不変参照（`ImmRef<T>`）** であり、初期化後に内容が書き換わらないため、ロード命令は不変ロードとして扱われ、`AliasAnalysis` および `MemorySSA` の追跡対象から除外される。
第二は **隔離可変参照（`MutRef<T>`）** であり、`EffectToken` を受け取る関数内にのみ出現を許し、この参照に対する読み書きだけに局所的な `MemorySSA` を構築する。

### Perceus 参照カウントと借用命令

`mSSA` では自動 GC の暗黙ルート追跡を置かず、すべてのヒープオブジェクト寿命と参照種別を明示命令および `ValType`（`Scalar`、`HeapPtr`、`SmallInt`、`Unknown` の半束結合推論）で管理する（[ADR 0006](../adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md)）。

- **引数所有権モード（`Owned` / `Borrowed`）**: 関数引数が所有権を受け取るか（呼び出し先が `drop` 責務を負う）、読み取り専用の借用か（呼び出し元が寿命を保証し `dup` と `drop` を省く）をシグネチャに持たせる。
- **`dup(r)`**: 参照 `r` の参照カウントを 1 増やす。`ValType::Scalar` と推論された値に対する `dup` は完全に省略し、`SmallInt` に対しては即値タグ判定を挟む。ネイティブ環境では `__mimoid_dup` ヘルパへ展開する。
- **`drop(r)`**: 参照 `r` の参照カウントを 1 減らし、`0` になったときコンストラクタヘッダ（オフセット 12 のポインタビットマスク `ptr_mask`）に従ってポインタフィールドだけを再帰的に解放する（[ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md)）。ネイティブ環境では `__mimoid_drop` ヘルパを使用する。
- **`drop_reuse(r) -> ReuseToken?` と `AllocReuse`**: `r` の参照カウントが `1` であればフィールド解放後に再利用トークンとして保持し、`Case`、`App`、および `CallClosure` の末尾文脈へ伝播させてメモリを割り当て直さずその場へ `ctor` とフィールドを書き込む（FBIP、[ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md)）。
- **統一トランポリン降格表現**: 直接 TCO できない `TailCall`（Wasm `PlainCall` 時やネイティブ ABI レジスタ上限超過時）および `TailApplyClosure` に対して、`AllocCon` ベースの `Bounce`（`TAG_TRAMP_DONE`、`TAG_TRAMP_MORE`、`TAG_TRAMP_PACK`）とクロージャヘッダオフセット 20 のステップフラグ（`ClosureFlags`、`ApplyClosureStep`）へ統一的に降格する（[ADR 0004](../adr/0004-auto-trampoline-fallback.md)、[ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0013](../adr/0013-aarch64-obj-trampoline-perceus-crash-fix.md)）。

### Small-Int ハイブリッドと不変メタデータ通過

任意精度数（`ExactInt` / `ExactRat`）の `mSSA` 表現は、既定で 64 ビットワードのタグ付き表現（ポインタ下位ビットまたは最下位ビットを利用）とする。

- **最下位ビット `0`**: 上位 63 ビットを符号付き整数即値（範囲 $-2^{62} \dots 2^{62}-1$）として扱う。
- **最下位ビット `1`**: 上位ビットをタグ付きヒープヘッダへの `ImmRef` ポインタ（多倍長整数または有理数分子分母ペア）として扱う。

範囲解析で演算結果が 63 ビットに収まることが静的に確定した式は、タグ付けとオーバーフロー分岐を持たない生の `I64` 演算へ低下させる。
また、Emet の `Carried` 退避データのように関数本体が内部を読まない不透明パラメータは、コピーや再構築を行わず `Borrowed` の `ImmRef` としてそのまま通過させる。

## 最適化パイプライン仕様案

最適化パイプラインは 4 つのフェーズを順に実行する。
以下の表では、[ADR 0002](../adr/0002-emet-wasm-poc.md) から [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md) までで実装済みのパスに「実装済み」と付記し、今後の拡張として計画中の項目には「計画案」と明記する。

| フェーズ | IR 層 | 主な最適化パス | 目的と LLVM 取捨選択の位置づけ |
| --- | --- | --- | --- |
| Phase 1 | `mCore` | 1. 事前正規化、依存型消去（`Erased` と `Assume`）、およびローカル簡約（実装済み）<br>2. 型クラス辞書展開、選択的単相化、脱機能化、および Call Arity（実装済み + 継続強化）<br>3. Algebraic Effect 分類、分岐押し下げ、および静的越境降下（単一ショット、実装済み）と Effect Masking（実装済み）<br>4. 需要解析と条件付きサンク沈降、および小関数インライン展開（32 ノード以下、実装済み）<br>5. 既知クロージャ直接化、部分適用融合、`Case-of-MakeCon` と制限付き `Case-of-Case`（継続 64・対象 128 ノード以下）、および `TotalPure` DCE（実装済み）<br>6. 有界直接再帰 `f__direct`（上限 512）と共有 `__tramp_id_closure` + `f__cps` 自動 CPS 変換（実装済み）<br>7. 限定スコープ Aegraph（計画案） | 関数型特有の分岐、辞書とモナドの割り当て、および既知クロージャ間接ジャンプを最大 4 周の不動点反復で消滅させる中核段階（[ADR 0008](../adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0012](../adr/0012-general-handle-branches-and-dynamic-effects.md)、[ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)、[ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md)） |
| Phase 2 | `mCore` → `mSSA` | 1. ANF と Join Point の CFG-SSA 化、および循環 `LetThunk` の `StoreField` と `MakeImmortal` 化（実装済み）<br>2. `ValType` 半束結合推論と Small-Int 範囲特化低下（実装済み + 拡張余地）<br>3. Borrow 推論と Perceus `dup` / `drop`（`ptr_mask` 付き）および末尾文脈伝播型の `AllocReuse`（実装済み）<br>4. 統一トランポリン降格 `lower_trampolines`（実装済み）<br>5. `MutOrHostEffect` 境界のみへの局所 `MemorySSA` 構築（計画案） | 高レベル意味論を破壊せず、GC ライトバリアや大域エイリアス解析に依存しない決定論的メモリ管理へ落とす（[ADR 0006](../adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0013](../adr/0013-aarch64-obj-trampoline-perceus-crash-fix.md)） |
| Phase 3 | `mSSA` | 1. 自己末尾再帰のループ変換（`TailToLoop`、実装済み）<br>2. 支配木ベース CSE と 64 ビット定数畳み込み、および `Assume` に基づく `ConstraintElimination`（実装済み）<br>3. `TotalPure` 条件式の `Select` 化（実装済み）<br>4. `bb0 -> bb1` 非トラップかつ非確保 `TotalPure` 限定の投機 `LICM`（実装済み）<br>5. `LoopVectorize` / `SLPVectorizer` / `JumpThreading` / `MergeFunctions`（計画案） | LLVM から採用および再設計したスカラとループ最適化を実行する。`LoopVersioning` と全プログラム `AliasAnalysis` は不採用とし、実行時エイリアス検査分岐なしで最適化を行う（[ADR 0008](../adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)） |
| Phase 4 | `mSSA` → Target | 1. 共通リニアスキャンレジスタ割り付け `allocate_linear_scan` と並列コピー解決（実装済み）<br>2. ターゲット固有表現（`TailCC`、`cmov`/`csel`、Wasm `return_call` と構造化制御）への低下（実装済み）<br>3. 計量コードの挿入またはループ集約（計画案） | ターゲット制約を満たす最終出力へ変換する（[ADR 0003](../adr/0003-tier1-build-targets.md)、[ADR 0007](../adr/0007-native-linear-scan-regalloc.md)） |

Phase 1 の値簡約と既知クロージャ／コンストラクタ最適化は、最大 4 周の不動点反復（変化なしで早期終了）として実装済みである（[ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md)）。
一方、Phase 3 の循環反復や一般ループの自動 SIMD ベクトル化は今後の拡張課題（[ロードマップ](../roadmap.md)）として位置づける。

## フロントエンド接続境界と各言語の接続仕様

[ADR 0011](../adr/0011-frontend-core-ir-boundary.md) により、バックエンドの正規入力契約を言語非依存 JSON 表現 `mcore-ir v1`（`FrontendCoreModule`）として確定した。
Emet 関連コードは任意機能 `emet-frontend`（`src/emet/`）配下に隔離されており、`--no-default-features` でビルドした `mimoid` は外部フロントエンド言語向けの純粋バックエンド単体として動作する。

### Emet（`tett23/golem`、`emet-frontend` で実装済み基盤）

Emet フロントエンドは `tett23/golem` の `Core`（`CFun`、`CBind`、`CExpr`、`CPat`）と、今後追加される型クラス、依存型、およびユーザー定義の任意の Algebraic Effect を含む拡張構文を入力として受け取る。

```mermaid
flowchart LR
    H["Handle / Perform\n(ユーザー定義 Effect)"] --> C{"resume の位置と回数"}
    C -- "末尾で 1 回のみ" --> TR["Tail-Resumptive\n直接呼び出し / 状態引数化\n(継続捕捉なし)"]
    C -- "呼ばない" --> AB["Abortive\n直和型 Result 早期脱出"]
    C -- "非末尾または複数回" --> GC["General / Multi-Shot\nCPS 限定継続 + Perceus dup"]
    TR --> M["Effect Masking\n閉じた pure ハンドラなら TotalPure / PartialPure へ回復"]
    AB --> M
    GC --> M
```

- **評価戦略の写像**: 関数引数は左から右へ `Let` で正格束縛し、`&&` と `||` のみ `Case` に展開して短絡評価を保つ。`where` 内の 0 引数 `CBind` は初期状態で `LetThunk(StrictCycleError)` に変換し、Phase 1 の需要解析で必ず到達かつ自己循環しないことが証明されたものだけ正格 `Let` へ昇格させる。自己循環の可能性がある束縛には `Pending | Busy | Done` 相当の状態検査を残し、循環時のエラー `E04102` を保存する。
- **型クラスの扱い**: `class` と `instance` による制約付き多相関数は、フロントエンドの型推論および整合性検査後に辞書構造体引数渡しへ脱糖して `mCore` へ渡す。静的型が確定した呼び出しでは Phase 1 の単相化と `SpecConstr` により辞書構造体を解体し、実行時コストゼロの直接呼び出しへ展開する。
- **依存型の扱い**: 値添字付きデータ型、依存関数型、および証明項は型検査と全域性検査を終えた時点で `Erased` として消去し、添字や精製条件から導かれる等式および不等式（例：`n > 0`、`xs` の長さ一致）だけを `Assume` ノードとして `mCore` へ残す。`mSSA` の `ConstraintElimination` はこの `Assume` を使って配列境界検査やゼロ除算検査の分岐を削除する。
- **ユーザー定義 Algebraic Effect の扱い**: Emet 既存の開いた行多相 `< ... | r >` 上でユーザーが定義した任意の `effect` と `handle` を `Perform` / `Handle` として受理する。Tail-Resumptive ハンドラ（`State` や `Reader` 等）は継続オブジェクトを作らず状態引数の直接受け渡しへ変換し、一般ハンドラ（`Choice` 等）は CPS 継続クロージャへ低下させて Perceus RC で複数回 `resume` 時の共有を管理する。なお、外部 I/O（`File.read` や `Host.*`）はユーザー定義ハンドラで偽装できない組み込みホスト効果行（`ReadOnlyEffect` / `MutOrHostEffect`）として別枠で保護する。
- **任意精度数とサイズ上限**: `Nat <: Int <: Rat`（$2^{4096}$ 未満）は `ExactInt` / `ExactRat` に写像し、Small-Int 範囲外ではランタイム多倍長ヘルパへ切り替える。オーバーフロー時は $2^{4096}$ 制約に基づくエラーを返す。リストと文字列の生成プリミティブは [golem ADR 0223](https://github.com/tett23/golem/blob/main/docs/adr/0223-emet-sizes-before-building-values.md) に従い、構築前に生成サイズを計算して残余ステップ上限と照合する。
- **エフェクト境界**: `File.read`（引数リテラル限定、最大 64 MiB）と `Inline.spanOf` / `Block.spanOf` 等の環境参照は `ReadOnlyEffect` として扱い、診断追記（`unknownEmojiShortcode` 等）と `Host.*` 同梱コマンドエフェクトは `MutOrHostEffect` として直列化する。
- **決定論的計量モード**: コンパイルオプションで次の 2 モードを切り替えられるようにする。
  - `ExactMetered`: 既存の CEK 抽象機械（`Eval.hs`）と同一のステップ消費単位、`stepLimit`（通常 `100,000,000` `Int64`、フィルタ `min(Int64::MAX, 100,000,000 + 10,000 * bytes)`）、および非末尾呼び出し深さ上限 `10,000`（`E04101`）を厳密に保持する。このモードではステップ消費位置をまたぐコード移動やステップ消滅を伴う融合を無効化し、高速化を非ボックス化、Small-Int 即値化、Perceus 再利用、ディスパッチ解消、および分岐なし命令選択で達成する。
  - `AggregatedMetered`: 純粋式の融合や DCE を全面許可した上で、ループ先頭、関数入口、および再帰呼び出し境界に重み付きステップ加算を集約する。無限計算の停止保証を維持しつつ、計量分岐そのものの回数を大幅に削減する。

### 実証済み外部 3 言語 PoC（OCaml 5、F# 8、Koka 3.2.9）

`mcore-ir v1` の汎用性を確かめるため、OCaml 5.5.2（`compiler-libs` `Lambda` IR 接続）、F# 8（`FSharp.Quotations` リフレクション接続）、および Koka 3.2.9（`--showicore` Core IR 接続）についてリポジトリ外で PoC 変換器を構築し、Wasm と ARM64 実行を実機検証した（[OCaml 5 の PoC 評価](ocaml5-poc-evaluation.md)、[F# 8 と Koka 3.2.9 の PoC 評価](fsharp-and-koka-poc-evaluation.md)、[ADR 0014 と ADR 0015 統合後の 3 言語 PoC 再計測結果](adr0014-0015-poc-benchmark-comparison.md)）。
この検証から得られたフロントエンド設計上の確定知見は次のとおりである。

- **Algebraic Effect の共通写像**: 3 言語いずれの効果およびモナド計算式も、`mcore-ir v1` の `Handle`、`Perform`、`Resume`、または `Closure` 適用と代数的データ型として表現でき、[ADR 0012](../adr/0012-general-handle-branches-and-dynamic-effects.md) と [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md) の最適化により同一のバイナリへ収束する。
- **F# コンピュテーション式と短命オブジェクト**: F# の `MaybeBuilder` 等が生成するタプル引数、Option ボックス、および継続クロージャは、変換器側で特別な脱糖を行わず `MakeCon`、`Case`、`Closure`、`CallClosure` のまま `mcore-ir v1` へ渡しても、バックエンドの Phase 1（[ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md)）が純粋算術の直線コードへ完全にアンボクシングできる。ただし、実プロジェクトを網羅するには `Quotations`（`[<ReflectedDefinition>]` 必須）ではなく `FSharp.Compiler.Service`（Tast）経由への移行が必要である。
- **OCaml のミュータブル循環構築と Koka の局所変数**: OCaml 5 の `let rec ones = Cons (1, ones)` が生成する `caml_alloc_dummy` と `caml_update_dummy` のような正格言語のバックパッチ循環や、Koka の局所可変変数 `local-var` と多態エフェクトの `@open` 強制には、`mcore-ir v1` 側の表現拡張またはフロントエンド側での変換規約が必要になる。

### 計画中：Haskell（GHC Core / STG 相当）

Haskell フロントエンドは GHC Core（System FC）または STG 相当の入力を受け、次の境界で `mCore` へ写像する。

- すべての遅延式は初期状態で `LetThunk(Blackhole)` に写像し、GHC 側の需要解析情報がある場合はそれを取り込んで `mCore` の `TotalPure` / `PartialPure` および正格 `Let` へ直接変換する。
- 型クラス辞書は通常レコード引数として受け取り、Phase 1 の単相化と脱機能化および `SpecConstr` によって静的ディスパッチへ解決する。
- `IO` および `ST` モナドの実世界トークン（`State# s`）は `EffectToken` と `MutOrHostEffect` へ変換し、`MutVar#` や可変配列操作だけを隔離領域内の `MutRef` として扱う。

### 計画中：Scala（Scala Native NIR 相当）

Scala フロントエンドは Scala Native の NIR 相当の高レベル SSA 入力から構築する。

- `case class`、不変コレクション、および副作用を持たない純粋メソッドは `ImmRef` と `TotalPure` / `PartialPure` へ分類し、非エスケープ領域にある一時オブジェクトは `mCore` の非ボックス化と `SROA` 相当変換で消滅させる。
- `var` フィールド、可変配列、および動的例外送出は `MutOrHostEffect` 境界に閉じ込め、局所 `MemorySSA` の対象に限定する。
- 例外処理はゼロコスト巻き戻しテーブルに頼らず、境界内の直和型戻り値（成功値または例外オブジェクト）へ変換し、呼び出し元のハンドラが存在しない関数では `TotalPure` / `PartialPure` の高速経路を保つ。

## 第 1 級ターゲット 7 環境のコード生成仕様案

### 共通の呼出規約方針

`mimoid` が生成するモジュール内部の関数呼び出しには、プラットフォーム標準の C ABI とは別の **内部末尾呼び出し規約（`TailCC`）** を用いる。
`TailCC` は引数渡しに十分なレジスタを割り当て、呼び出し先がスタックフレームを安全に再利用（引数領域のサイズ調整または末尾ジャンプ時のリターンアドレス保持）できる規約とする。
外部ホストや標準ライブラリ、および WASI 境界と接するエクスポート関数およびインポートラッパのみ、プラットフォーム標準 ABI（System V AMD64、AAPCS64、Darwin ARM64、または Wasm C/Component ABI）との変換アダプタを生成する。

### ネイティブ 4 ターゲットとリンカ境界

対象は `x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-gnu`、`aarch64-apple-darwin` の 4 環境であり、共通生存区間解析と `allocate_linear_scan` によるレジスタ割り付けおよび機械語エンコードを純粋 Rust で実装済みである（[ADR 0003](../adr/0003-tier1-build-targets.md)、[ADR 0007](../adr/0007-native-linear-scan-regalloc.md)）。

- **分岐なし命令選択**: `mSSA` の `Select` 命令は `x86_64` では `cmov` へ、`aarch64` では `csel` へ優先して割り当て、分岐予測ミスの発生源を削減する。
- **相互末尾呼び出し**: `TailCall` 命令はレジスタ上限（AArch64 は 8 引数、x86_64 は 6 引数）以内でスタックフレームを破棄して無条件ジャンプ命令（`jmp` / `b`）へ低下させ、上限を超える多引数末尾呼出しは自動トランポリンへフォールバックする（[ADR 0004](../adr/0004-auto-trampoline-fallback.md)）。
- **バイナリ出力形式と外部リンク境界**: 単一オブジェクト向けには ELF64 または Mach-O 64bit（`LC_DYLD_CHAINED_FIXUPS` とアドホック `LC_CODE_SIGNATURE` 付き）を直接出力する。一方、複数 `.o` 結合や外部ライブラリリンクが必要な場合は `--emit obj` 出力と独立バイナリ `mimoid-link`（`linker/`、`rui314/mold` 利用）のサブプロセス連携を用いる（[ADR 0010](../adr/0010-mold-native-link-boundary.md)）。

### WebAssembly 3 ターゲット

対象は `wasm32-unknown-unknown`、`wasm32-wasip1`、`wasm32-wasip2` の 3 環境であり、全ターゲットへの直接バイナリ生成を実装済みである（[ADR 0002](../adr/0002-emet-wasm-poc.md)、[ADR 0003](../adr/0003-tier1-build-targets.md)）。

- **構造化制御フロー変換**: `mSSA` の CFG を Stackifier 系アルゴリズムによって Wasm の構造化制御構文（`block`、`loop`、`if`、`br`、`br_if`、`br_table`）へ変換する。
- **末尾呼び出しの実現**: Wasm Tail Call 拡張（`return_call` および `return_call_indirect`）を既定の出力とし、`--no-tail-call` 指定時には統一トランポリンへフォールバックする（[ADR 0004](../adr/0004-auto-trampoline-fallback.md)、[ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。
- **メモリ管理と WASI 境界**: ヒープ管理は線形メモリ（Linear Memory）上の Perceus 参照カウントを主軸とし、3 ターゲットで単一のヒープ表現とコード生成ロジックを共有する。現在の `wasm32-wasip2` は `wasi:cli/run@0.2.0` スカラー境界を実装しており、Canonical ABI で複合 WIT 型（`string`、`list`、`record`、`variant`）を自動変換する拡張は [ロードマップ](../roadmap.md) で管理する。なお、将来 WasmGC を別途ターゲットとする場合は別の出力バックエンドとして追加する。

## 検証仕様と性能評価基準

初期フェーズの検証ゲートは実装済みであり、将来の最適化拡張に際しても以下の仕組みを基準として維持する。

### 正確性検証

1. **IR 不変条件と自己検証テスト**: `mCore` と `mSSA` の変換パスに対しては、`tests/` 配下の ADR 単位統合テスト（構造化エラー検査、Perceus の解放後参照および二重解放防止、深さ上限 512 を超える `__cps` フォールバック、非エスケープ対エスケープクロージャの境界検証）で保証する。
2. **Differential Testing（Emet と PoC 比較）**: `emetc` と既存参照出力、`mimoid` と `mimoid.wasm` 間の出力一致（[ADR 0011](../adr/0011-frontend-core-ir-boundary.md)）、および 3 言語 PoC におけるネイティブ処理系との実行結果完全一致を検証済みである。
3. **メモリ安全性と TCO 検証**: `--emit obj` 出力を `cc -O2` でリンクした実機実行上で `__mimoid_drop` とトランポリンの整合性を検証し（[ADR 0013](../adr/0013-aarch64-obj-trampoline-perceus-crash-fix.md)）、100,000 回以上の相互再帰および深さ 50,000 の非末尾再帰テストでスタック溢れが起きないことを確かめている。

### 性能評価の主要指標と予算

`benchmarks/` ハーネスと `scripts/run-benchmarks.sh` を用いた継続計測（[ADR 0006](../adr/0006-benchmark-harness-and-mssa-valtype.md)）に加え、[予算一覧](../budgets.md) と PoC 比較で次の指標を運用する。

- **静的命令予算（決定論的ゲート）**: `measure_aarch64_text_metrics`（[src/native/mod.rs](../../src/native/mod.rs)）により、`adr0007_i4_aarch64_workloads_mem_insns_at_most_1160` をはじめとするロード・ストア命令数および総命令数の回帰をテスト内で常時監視する。
- **実行時指標**: 3 言語 PoC 再計測（[adr0014-0015-poc-benchmark-comparison.md](adr0014-0015-poc-benchmark-comparison.md)）では、木構造 1000 回とエフェクトまたは計算式 100k の Wasm および ARM64 実行時間、ならびに `--stats` の再利用数、インライン化数、除去分岐数を評価した。今後ハードウェアカウンタ（分岐予測ミス数等）と実行時間ベース予算の追加を検討する。

## 未決事項（今後の ADR で確定すべき論点）

初期仮仕様に挙げていた論点のうち、ターゲットコード生成の外部依存ゼロ境界は [ADR 0003](../adr/0003-tier1-build-targets.md)、[ADR 0007](../adr/0007-native-linear-scan-regalloc.md)、および [ADR 0010](../adr/0010-mold-native-link-boundary.md) で確定し、遅延サンクの循環データ構造は [ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md) で決定済みとなった。
また、有界直接再帰による木構造再帰の高速化と既知クロージャ・コンストラクタのアンボクシングは [ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md) と [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md) で解消した。

現時点で残る未決事項は次のとおりである。

1. **Emet 既定計量モードの位置づけ**: `ExactMetered` と `AggregatedMetered` のどちらを `mimoid` の Emet 向け既定モードとするか、および `tett23/golem` 側の ADR で許容される計量誤差の契約。
2. **正格言語の可変循環構築とマルチスレッド原子 RC**: OCaml の `caml_alloc_dummy` と `caml_update_dummy` に代表されるインプレース書き換え循環、および Scala 可変循環の `mcore-ir v1` 表現可否と、マルチスレッド実行における原子参照カウントと動作保障証明（[ロードマップ](../roadmap.md)）。
3. **Small-Int タグ配置の拡張と多倍長有理数・SIMD**: 現在の 64 ビット中心設計から任意精度有理数（`ExactRat`）ランタイムおよび NEON / AVX2 / Wasm SIMD 自動ベクトル化へ拡張する際のタグ配置と表現規約（[ロードマップ](../roadmap.md)）。
4. **ネイティブ処理系との木構造再帰残差（約 2 倍から 4 倍）および深い `__cps` 経路の扱い**: 浅い木構造ベンチマークでなお残るネイティブ対比 2 倍から 4 倍の差（ヒープ割り当て方式や命令レベルインライン化の改善余地）と、深さ 512 超の `__cps` フォールバック経路のさらなる高速化要否。
5. **本番フロントエンド群の接続仕様**: Haskell（GHC Core / STG）、Scala（NIR）、および外部 PoC 言語の本番拡張（F# `FSharp.Compiler.Service` Tast 接続、Koka `local-var` と多態エフェクト、マルチショット `Resume`）に対する個別 ADR 策定。
