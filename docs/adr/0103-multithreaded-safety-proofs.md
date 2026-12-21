# ADR 0103: マルチスレッド動作保障の形式検証設計（TLA+ モデルおよび Lean 4 骨格）

Status: accepted

## 文脈

[ロードマップ](../roadmap.md)（21–23 行）は、Perceus 参照カウントの増減や再利用、Algebraic Effect ハンドラの継続処理、およびスレッド間の不変データ共有がマルチスレッド実行下でも安全に動作することを検証する課題として「マルチスレッドでの動作保障の証明」を掲げている。
並行状態のモデル検査に適した場面では TLA+ を用い、型安全性や純粋変換との接続には Lean 4 を併用して形式化する方針が定められている。

一方、[ADR 0095](0095-multithreaded-concurrent-runtime.md) は `Status: accepted-pending` として Wasm 共有メモリおよびネイティブターゲット向けの原子参照カウント、`THUNK_STATE_EVALUATING` によるスレッド安全サンク評価、および `WorkStealingDeque` を先行実装している。
しかし、[ADR 0095](0095-multithreaded-concurrent-runtime.md) の受けいれ条件 `A1` は先行課題である動作保障証明の TLA+ および Lean 4 不変条件との照合を要求しており、その形式検証モデルと証明骨格がまだ存在しない。

そのため、本 ADR ではマルチスレッド並行実行のインターリーブ検査を担う TLA+ モデルと、任意サイズの状態空間に対する型安全性と線形性を証明するための Lean 4 骨格および公理と定理の依存関係文書を定める。
本 ADR は `lean-dependencies` スキルの設計先行規則に従い、まず全補題と全定理を `by sorry` で仮置きした骨格と設計文書をレビュー対象として確定させる。

## 調査した事項

現行のマルチスレッド実装およびツール環境（[src/runtime.rs](../../crates/mimoid-ir/src/runtime.rs)、[src/mssa.rs](../../src/mssa.rs)、[src/mcore.rs](../../src/mcore.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)、および [src/lib.rs](../../src/lib.rs)）を調査し、次の一次事実を確かめた。

- [src/lib.rs](../../src/lib.rs)（220 行、238 行）の `CompileOptions.concurrency` は [src/mssa.rs](../../src/mssa.rs)（36–40 行）の `ConcurrencyMode` を保持し、既定値を `SingleThread` としている。
- [src/wasm.rs](../../src/wasm.rs) の `MultiThread` 経路では、`build_rt_drop_reuse`（1397–1458 行）が `atomic.load` で `rc == 1` 判定と `CAS(rc -> rc - 1)` を行い、`build_rt_rc_adjust`（1565–1633 行）が CAS ループで `Dup` と `Drop` を更新する。
  また、`emit_rc_zero_reclaim`（1694–2139 行）は減算前の値が `1` であった単一スレッドのみを呼び出し、スピンロック（2104–2136 行）下で `freelist` へ回収し、`MakeImmortal`（6239–6240 行）は原子ストアで `i32::MAX` を書き込む。
- [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) は `__mimoid_drop_reuse`（1330–1350 行）、`__mimoid_dup`（1377–1390 行）、および `__mimoid_drop`（1412–1427 行）に `ldaxrw` と `stlxrw` を使い、`SsaInst::DropReuse`（4808–4814 行）に `ldarw`、`MakeImmortal`（4902–4903 行）に `stlrw` を発行している。
  [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) は `__mimoid_drop_reuse`（1306–1326 行）、`__mimoid_dup`（1353–1366 行）、および `__mimoid_drop`（1388–1402 行）に `lock cmpxchg` を用い、インライン `DropReuse` 判定（4714 行）と `MakeImmortal`（4802 行）には x86 TSO の通常ロードとストアを用いている。
- 遅延サンク評価（[src/mssa.rs](../../src/mssa.rs) 29–32 行）について、[src/wasm.rs](../../src/wasm.rs)（2244–2617 行）、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（1866–2036 行）、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（1856–2021 行）は `UNFORCED` から `EVALUATING` への CAS 勝者 1 スレッドのみに評価させ、`owner_tid` 一致で自己循環エラーを検出し、完了後に `EVALUATED` を公開して待機スレッドに通知または再試行させる。
  ただし [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) の `EVALUATED` 書き込み（2009 行）は x86 TSO の通常 32 ビットストアを用いている。
- [src/mssa.rs](../../src/mssa.rs)（7426 行、7643–7690 行）は `AllocReuse.guaranteed_unique` と `AllocCon.is_local` を解析し、各ターゲットは `is_local == true` のセルをスタック上へ配置して `rc = i32::MAX` を設定する（[src/wasm.rs](../../src/wasm.rs) 6077–6085 行、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) 4794–4797 行、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) 4699–4702 行）。
- [src/mcore.rs](../../src/mcore.rs) は `classify_handler_body`（698–707 行）と `is_valid_single_shot_handle`（1546–1548 行）で継続再開回数が `1` 以下の一回継続のみを許可し、`infer_expr_purity_with_funcs`（782–800 行）で `RefNew`、`RefSet`、`ArrayNew`、`ArraySet` 等の可変プリミティブを `Purity::MutOrHostEffect`（12–17 行）へ分類している。
- [src/runtime.rs](../../crates/mimoid-ir/src/runtime.rs) は Chase-Lev 型 `WorkStealingDeque`（7–12 行）に `push`（44–58 行）、`pop`（61–85 行）、および `steal`（88–108 行）を実装し、`WorkStealingPool::execute_all`（156–226 行）で全タスクを事前投入後に `std::thread::scope` で並列実行する。
- 本作業環境の Lean は `Lean (version 4.7.0, aarch64-apple-darwin, commit 6fce8f7d5cd1, Release)` であり、Java ランタイムは OpenJDK 27.0.1.1 が存在する一方、`tla2tools.jar` および `tlc` コマンドは未配置である。

## 実装すること

### 1. TLA+ 並行状態モデルの作成

`formal/MultithreadedRcAndThunk.tla` と `formal/MultithreadedRcAndThunk.cfg` を作成し、複数の実行主体が細粒度で割り込む並行プロトコルをモデル化する。
具体的には、原子 RC の `AtomicDup`、`AtomicDropDec`（`rc == 1 -> 0` の単一スレッド予約）、および `ReclaimCell` を別遷移に分離し、`DropReuseAttempt` と `FinishAllocReuse` で `rc == 1` の排他所有権を検証する。

さらに、`THUNK_STATE_EVALUATING` における `ForceClaimEval`、`ForceObserveEvaluating`（`owner_tid == t` による自己循環検出と他スレッド待機）、および `ForceCompleteEval` をモデル化する。
加えて、`WorkStealingDeque` の `DequePopBegin`、`DequePopCheck`、`DequePopSingleCas`、`DequeStealRead`、および `DequeStealCas` により最終要素 `top == bottom` の競合を含めて全タスクの過不足ない実行をモデル化し、正常終了状態 `AllDone` でのスタッタ遷移 `DoneStutter` を除きデッドロック検査を有効にする。

### 2. Lean 4 証明骨格と公理設計の作成

`formal/MultithreadedSafety.lean` を Lean 4.7.0 単体（外部ライブラリ依存なしの標準 `Init` のみ）で実行可能な形式検証モジュールとして作成する。
ハードウェアおよびフロントエンド境界から引き受ける仮定を 4 個の公理（`atomic_rmw_linearizable`、`frontend_purity_sound`、`thunk_cas_visibility`、`work_stealing_chase_lev_sound`）に限定する。

その上で、原子参照カウントと `DropReuse` 群（6 補題）、Algebraic Effect 一回継続所有権群（3 補題）、および不変データ共有とサンク群（4 補題）の合計 13 個のリーフ補題を並列証明可能な単位に分解し、3 個の中間結論定理（`atomic_rc_safety`、`effect_continuation_one_shot_safety`、`immutable_sharing_type_safety`）と最上位定理 `adr0103_multithreaded_runtime_safety` へ統合する。
設計レビュー完了前は、これら 17 個の補題と定理の証明をすべて `by sorry` で仮置きする。

### 3. 公理と定理の依存関係文書の作成

`docs/lean-dependencies-multithreaded.md` を作成し、`lean-dependencies` スキルと図の描き方に従って公理を上段に配置した縦の Mermaid 図（`flowchart TB`）を記録する。
`by sorry` 仮置き段階のため図示する辺が設計に基づく予定の依存関係である旨を明記し、公理の採用理由、各結論定理とリーフ補題の概要、主要定義、および `sorry` の位置一覧を添える。

### 4. [ADR 0095](0095-multithreaded-concurrent-runtime.md) の不変条件との契約対応

[ADR 0095](0095-multithreaded-concurrent-runtime.md) の `I1` から `I4` に対して、本 ADR の TLA+ 不変条件と Lean 4 定理が次のとおり対応することを定める。

| [ADR 0095](0095-multithreaded-concurrent-runtime.md) | 対応する TLA+ 不変条件 | 対応する Lean 4 定理 |
| --- | --- | --- |
| `I1`（原子 RC と単一解放） | `NoUseAfterFree`, `NoDoubleFree`, `DropReuseExclusivity`, `RcMatchesHeldRefs`, `NoMemoryLeak` | `atomic_rc_safety` |
| `I2`（サンク単一評価と循環検出） | `SingleThunkEvaluation`, `NoSelfDeadlock` | `thunk_single_eval_and_cycle_safe` |
| `I3`（非共有セルへの原子命令省略） | `isImmortal` 保護と局所性分離 | `local_alloc_never_escapes_thread` |
| `I4`（ワークスティーリング完了） | `WorkStealingExactExecution` | `work_stealing_chase_lev_sound`, `adr0103_multithreaded_runtime_safety` |

## 実装しないこと

- 本 ADR 段階での `by sorry` の実証明置換（`docs/lean-dependencies-multithreaded.md` の設計承認後に別変更で実施する）。
- `src/` 配下のコンパイラまたはランタイムコードの変更、および `Cargo.toml` への依存追加。
- マルチショット継続（`count_resumes > 1`）の並行複製や、`TAG_MUTREF` および `TAG_MUTARRAY` への暗黙ロック共有に関する安全性証明。

## 型とデータ構造

`formal/MultithreadedRcAndThunk.tla` の状態空間と `formal/MultithreadedSafety.lean` の主要型を以下の構成で定義する。

```lean
structure CellState where
  rc : Nat
  immortal : Bool
  alive : Bool
  freedCount : Nat

inductive ContPhase where
  | unresumed
  | consumed

inductive Purity where
  | totalPure
  | partialPure
  | readOnlyEffect
  | mutOrHostEffect

inductive ThunkState where
  | unforced
  | evaluating
  | evaluated
```

## 不変条件

- I1: 任意のマルチスレッド参照カウント操作列と `DropReuse` 実行において、`rc == 1` を観測した唯一の `Drop` のみがセルを 1 回だけ解放し、`DropReuse` 勝者が存在する間は他スレッドの保持数が `0` である（TLA+ `NoUseAfterFree`、`NoDoubleFree`、`DropReuseExclusivity`、`RcMatchesHeldRefs`、`NoMemoryLeak` および Lean `atomic_rc_safety`）。
- I2: 同一サンクに対する複数スレッドの同時 `Force` は高々 1 回しか評価を実行せず、評価中スレッドと同一スレッドの再入のみが自己循環エラーを報告し他スレッドは待機後に同一結果を観測する（TLA+ `SingleThunkEvaluation`、`NoSelfDeadlock` および Lean `thunk_single_eval_and_cycle_safe`）。
- I3: ワークスティーリングキューへ投入された有限個のタスクは、`pop` と `steal` の最終要素競合下でも欠落も重複もなく各 1 回だけ実行され、終了条件 `AllDone` 到達前にデッドロックしない（TLA+ `WorkStealingExactExecution`、`CHECK_DEADLOCK TRUE` および Lean `work_stealing_chase_lev_sound`）。
- I4: 単一ショット継続トークンはスレッド間移譲後も高々 1 回しか `Resume` されず、スレッド間共有対象値は `mutRef` と `mutArray` を含まず、局所割当セル（`isLocal == true`）は共有対象から除外される（Lean `effect_continuation_one_shot_safety` および `immutable_sharing_type_safety`）。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Threads = {1, 2}`, `Cells = {1}` での同時 `AtomicDup`, `AtomicDropDec`, `DropReuseAttempt`, `TransferRef` | 解放後参照、二重解放、およびメモリリークが発生せず、`reusedBy` 取得時は他スレッド保持数が `0` である | I1 |
| `Thunks = {1, 2}`, `CyclicThunk = 2` への 2 スレッド同時 `Force` | 非循環サンク 1 は評価回数 `1` で `EVALUATED` となり、循環サンク 2 は自己循環エラーで停止しデッドロックしない | I2 |
| `Tasks = {1, 2}` に対する `DequePopBegin`/`Check`/`SingleCas` と `DequeStealRead`/`Cas` の全インターリーブ | 全到達状態で各タスクの実行回数が `1` 以下であり、`phaseDone` 到達時は全タスクの実行回数が `1` である | I3 |
| `isLocal = true` 値、`Purity.totalPure` 値、および `TransferContOwner` 後の `ContToken` | `isLocal` は共有不可、純粋値は可変タグ非含有、継続は移譲先スレッドで 1 回のみ消費される | I4 |

## 受けいれ条件

- A1: `lean formal/MultithreadedSafety.lean` が Lean 4.7.0 で構文および型エラーなし（終了コード `0`）で受理される。
- A2: `tla2tools.jar` を配置した環境で `java -jar "$TLA2TOOLS_JAR" -workers 1 -config MultithreadedRcAndThunk.cfg MultithreadedRcAndThunk.tla` を実行し、`CHECK_DEADLOCK TRUE` および全不変条件が反例なしで通過する（本環境では `tla2tools.jar` 未配置のため未確認であり、実行手順と未実行理由を記録する）。
- A3: [docs/lean-dependencies-multithreaded.md](../lean-dependencies-multithreaded.md) の設計レビュー承認後、全 17 件の `by sorry` を実証明へ置き換えて `sorryAx` 依存がゼロであることを確かめ、[ADR 0095](0095-multithreaded-concurrent-runtime.md) の `A1` と照合する。
- A4: `adr-guard check-status` および `adr-guard check-numbers` が通過する。

## テスト設計

- **Lean 4 骨格検査**: リポジトリルートで `lean formal/MultithreadedSafety.lean` を実行し、終了コード `0` かつ `declaration uses 'sorry'` 以外の警告や型エラーが存在しないことを確かめる。
  将来の実証明完了後は `lean-dependencies` スキルの抽出スクリプトにより全結論定理の `axioms` 一覧に `sorryAx` が含まれないことを検証する。
- **TLA+ モデル検査**: `formal/` ディレクトリで `java -jar "$TLA2TOOLS_JAR" -workers 1 -config MultithreadedRcAndThunk.cfg MultithreadedRcAndThunk.tla` を実行し、`Threads = {1, 2}`, `Cells = {1}`, `Thunks = {1, 2}`, `CyclicThunk = 2`, `Tasks = {1, 2}` の有限構成で全状態探索が通過することを検証する。
- **ADR 整合検査**: `adr-guard check-status && adr-guard check-numbers` を実行し、ステータス表記と連番一意性を検証する。

## トレードオフ

- 並行インターリーブ探索を TLA+ に委ね、任意サイズの状態空間と型安全性および線形性の不変量証明を Lean 4 に分離することで、単一ツールで両者を扱う場合に比べて状態爆発と形式化コストを抑制できる。
  一方、TLA+ の抽象遷移と Lean 4 の公理境界（特に `work_stealing_chase_lev_sound` および `atomic_rmw_linearizable`）の整合は両者の仕様照合により維持する必要がある。
- 証明実装の前に `by sorry` 骨格と予定依存図を先に確定することで、13 個のリーフ補題を独立に並列証明できる利点がある反面、実証明に着手する前に設計レビュー工程を経る必要がある。

## 参考文献

- [ロードマップ](../roadmap.md)
- [ADR 0093: `mCore` における一般化 Evidence Passing と単発再開エフェクト最適化の統合](0093-mcore-generalized-evidence-passing.md)
- [ADR 0095: Wasm 共有メモリおよびネイティブ向けの原子参照カウントとマルチスレッド並行ランタイム](0095-multithreaded-concurrent-runtime.md)
- [Lean 依存関係設計文書（マルチスレッド動作保障）](../lean-dependencies-multithreaded.md)
- Chase, D., & Lev, Y. (2005). Dynamic Circular Work-Stealing Deque. *SPAA 2005*.
