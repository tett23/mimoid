# Lean の公理と定理の依存関係（マルチスレッド動作保障）

- 調べたコミット: `ca9cef7d0cd6b239d9e4de8a809817299f6ca929`
- Lean のバージョン: `Lean (version 4.7.0, aarch64-apple-darwin, commit 6fce8f7d5cd1, Release)`
- 範囲: `formal/MultithreadedSafety.lean`（モジュール `Mimoid.Formal.Multithreaded`）
- 更新した日付: `2026-12-19`

全 17 定理・補題の実証明が完了し、`sorry`・`admit`・`sorryAx` への依存はいずれも 0 件であることを Lean 4.7.0 の `#print axioms` で検証済みである。また、`formal/MultithreadedRcAndThunk.tla` の TLC 2.19 モデル検査（`CHECK_DEADLOCK TRUE`、`Threads={1,2}`、`Cells={1}`、`Thunks={1,2}`、`CyclicThunk=2`、`Tasks={1,2}`）は `169,905` 生成状態 / `22,680` 相異状態・エラー 0 件で完了した。

## 公理の一覧

`Mimoid.Formal.Multithreaded` では、ハードウェアのメモリモデル、コンパイラフロントエンドの純粋性解析、および外部ランタイムのワークスティーリング契約に対応する 4 個の公理を採用する。Lean の標準公理（`propext`、`Quot.sound`、`Classical.choice`）は、実証明の実装時に標準の論理演算や存在記号の展開に伴って導入される見込みである。

| 公理名 | 命題の概要 | 採用理由（なぜ証明せずに仮定するか） | 由来 | 依存する定理数 |
| --- | --- | --- | --- | --- |
| `atomic_rmw_linearizable` | 任意の整形式な並行 RC スケジュールは Acquire-Release 可視性を持つ逐次 `RcTrace` へ線形化できる | Wasm Threads と AArch64 および x86_64 の原子 CAS/RMW 命令のメモリモデル仕様はハードウェアおよびターゲットランタイム側の前提であり、純粋 Lean モデル内で導出できない | `formal/MultithreadedSafety.lean:176` | 2（`atomic_rc_safety` 経由で `adr0103_multithreaded_runtime_safety`） |
| `frontend_purity_sound` | `totalPure` または `partialPure` と推論された値は `mutRef` と `mutArray` を含まない | `infer_expr_purity_with_funcs`（`src/mcore.rs:782-805`）が可変参照プリミティブを `MutOrHostEffect` に分類するというコンパイラフロントエンド契約を表すため | `formal/MultithreadedSafety.lean:292` | 3（`pure_expr_excludes_mut_cells` 経由で 2 定理） |
| `thunk_cas_visibility` | `THUNK_STATE_EVALUATING` の CAS と Release/Acquire 公開がサンク単一評価と自己循環検出を保つ | 共有メモリ上の Wasm `atomic.wait32`/`notify` およびネイティブ `stlrw`/`ldarw` の実行時可視性はハードウェア同期プリミティブの公理的性質であるため | `formal/MultithreadedSafety.lean:302` | 3（`thunk_single_eval_and_cycle_safe` 経由で 2 定理） |
| `work_stealing_chase_lev_sound` | `WorkStealingPool::execute_all` は `0..n-1` の全タスクを 1 回ずつ実行し合流後に結果を可視化する | Chase-Lev deque の命令順序規則は `formal/MultithreadedRcAndThunk.tla` の TLC 検査対象プロトコルとして分離検証し、Lean 側へ契約として接続するため | `formal/MultithreadedSafety.lean:319` | 1（`adr0103_multithreaded_runtime_safety`） |

## モジュールの依存図

対象範囲のモジュールは単一の `Mimoid.Formal.Multithreaded`（`formal/MultithreadedSafety.lean`）のみであるため、モジュール間の実線依存はない。現在、`sorry` に感染している定理・補題は 0 個である。

凡例:
- 点線 `-.->`: 公理依存（公理を最初に持ち込む定理のみへ引く）
- 実線 `-->`: 定理間の参照（依存先から使う側へ引く）

```mermaid
flowchart TB
  subgraph axioms["公理"]
    ax1["atomic_rmw_linearizable"]
    ax2["frontend_purity_sound"]
    ax3["thunk_cas_visibility"]
    ax4["work_stealing_chase_lev_sound"]
  end
  m1["Mimoid.Formal.Multithreaded"]
  ax1 -.-> m1
  ax2 -.-> m1
  ax3 -.-> m1
  ax4 -.-> m1
```

## モジュールごとの節

### `Mimoid.Formal.Multithreaded`

#### 目的

本モジュールは、`mimoid` のマルチスレッド並行ランタイム（[ADR 0095](adr/0095-multithreaded-concurrent-runtime.md)）が前提とする安全契約のうち、任意個数のヒープセルとスレッドに対する原子参照カウントの線形性、Algebraic Effect の一回継続所有権、および不変データ共有の型安全性を形式化し、[ADR 0103](adr/0103-multithreaded-safety-proofs.md) の設計に沿って証明するための骨格を提供する。

#### 結論の定理

本モジュールには、3 個の中間結論定理とそれらを統合する 1 個の最上位結論定理があり、現在はすべて実証明が完了し、`sorryAx` 依存は 0 件である。

- **`atomic_rc_safety`**（`formal/MultithreadedSafety.lean:1013`）
  - 概要: 整形式な初期ヒープ `h0` から任意の並行スケジュール `sched` を実行した終了状態 `hFinal` において、解放後参照の不在（`NoUseAfterFree hFinal`）と二重解放の不在（`NoDoubleFree hFinal`）が成り立つことを示す。
  - なぜ必要か: [ADR 0095](adr/0095-multithreaded-concurrent-runtime.md) の不変条件 I1（`rc == 1 -> 0` 単一解放と `DropReuse` 排他性）および [ADR 0103](adr/0103-multithreaded-safety-proofs.md) の不変条件 I1 の数学的保証を与えるためである。

- **`effect_continuation_one_shot_safety`**（`formal/MultithreadedSafety.lean:1022`）
  - 概要: 単一ショット検証済みハンドラから捕捉された継続トークンを `TransferContOwner` で別スレッドへ移譲して 1 回 `ResumeOnce` したとき、実行スレッドが移譲先と一致し、かつ 2 回目の再開が存在しないことを示す。
  - なぜ必要か: [ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md) および [ADR 0093](adr/0093-mcore-generalized-evidence-passing.md) が定める一回限りの限定継続制約が、マルチスレッド環境下のタスク移動でも競合や二重再開を起こさないこと（[ADR 0103](adr/0103-multithreaded-safety-proofs.md) の不変条件 I4）を示すためである。

- **`immutable_sharing_type_safety`**（`formal/MultithreadedSafety.lean:1035`）
  - 概要: スレッド間共有可能と判定された値 `IsShareableAcrossThreads v` が `mutRef` および `mutArray` を含まず、共有サンクの `ThunkStep` が `ThunkSafeInvariant` と `evalCount ≤ 1` を保つことを示す。
  - なぜ必要か: [ADR 0095](adr/0095-multithreaded-concurrent-runtime.md) の不変条件 I2 および I3、ならびに [ADR 0103](adr/0103-multithreaded-safety-proofs.md) の不変条件 I2 と I4（不変データ共有とサンク単一評価性）を保証するためである。

- **`adr0103_multithreaded_runtime_safety`**（`formal/MultithreadedSafety.lean:1050`）
  - 概要: 原子参照カウント安全性、一回継続所有権、不変共有およびサンク安全性、ならびに `WorkStealingPool` の過不足ないタスク実行契約を単一の連言として統合した最上位定理である。
  - なぜ必要か: ロードマップ「マルチスレッドでの動作保障の証明」（`docs/roadmap.md:21-23`）と [ADR 0095](adr/0095-multithreaded-concurrent-runtime.md) の受けいれ条件 A1 の照合対象となる総合結論である。

#### 補題

すべての補題は設計レビュー後に並列で実証明へ置き換えられるよう、グループ単位に独立したリーフ補題として配置してある。

| 名前 | 命題の概要 | 使われる先 | 行 |
| --- | --- | --- | --- |
| `dup_preserves_rc_invariant` | `RcStep (.dup tid cid)` が `ValidHeapState` を保存する | `atomic_rc_safety` | 853 |
| `drop_nonzero_preserves_alive` | `rc > 1` の `drop` はセルを生存のまま保ち `freedCount` を増やさない | `atomic_rc_safety` | 859 |
| `drop_one_to_zero_unique_reclaim` | 非不死セルで `rc = 1` の `drop` だけが `rc = 0`、`alive = false`、`freedCount = 1` へ遷移する | `atomic_rc_safety` | 876 |
| `drop_reuse_rc_one_exclusive` | `rc = 1` での `dropReuse` は `activeReuseOwner` を排他取得し他スレッドの保持数が `0` である | `atomic_rc_safety` | 889 |
| `immortal_ignores_rc_ops` | `immortal = true` のセルに対する `dup` と `drop` は生存状態と解放回数を変えない | `atomic_rc_safety` | 901 |
| `no_double_free_step` | 任意の単一 `RcStep` が `ValidHeapState` と `NoDoubleFree` を保存する | `atomic_rc_safety` | 917 |
| `tail_resumptive_no_capture` | `TailResumptiveNoHeapCapture` を満たす `tailResumptive` ハンドラは単一ショット制約を満たす | `effect_continuation_one_shot_safety` | 928 |
| `single_shot_resume_consumes_once` | 同一トークンに連続した 2 回の `ResumeOnce` を適用すると矛盾する | `effect_continuation_one_shot_safety` | 936 |
| `continuation_unique_owner_transfer` | `TransferContOwner` 後の `ResumeOnce` は新所有者に限られ状態を `consumed` にする | `effect_continuation_one_shot_safety` | 946 |
| `pure_expr_excludes_mut_cells` | `IsShareableAcrossThreads v` は `mutRef` と `mutArray` を除外する | `immutable_sharing_type_safety` | 957 |
| `local_alloc_never_escapes_thread` | `isLocal = true`（`AllocCon` 局所割当）はスレッド間共有可能と判定されない | `immutable_sharing_type_safety` | 963 |
| `immutable_con_read_race_free` | 複数スレッドが共有する不変 `con` セルは生存しており `DropReuse` 排他対象にならない | `immutable_sharing_type_safety` | 972 |
| `thunk_single_eval_and_cycle_safe` | `ThunkStep` は `ThunkSafeInvariant` と `evalCount ≤ 1` を保存する | `immutable_sharing_type_safety` | 1002 |

#### 主要な定義

命題の読解に必要な主要な定義を以下に示す。

```lean
def ValidHeapState (h : HeapState) : Prop :=
  ∀ c : CellId,
    let st := h.cells c
    (st.immortal = true → st.alive = true ∧ st.freedCount = 0) ∧
    (st.immortal = false → st.alive = true → st.rc = h.sumHeld c ∧ st.freedCount = 0) ∧
    (st.alive = false → st.rc = 0 ∧ st.freedCount = 1 ∧ h.sumHeld c = 0) ∧
    (h.sumHeld c = 0 → ∀ t, h.held t c = 0) ∧
    (st.immortal = false → st.alive = true → st.rc = 1 →
      ∀ t, h.held t c ≥ 1 → (h.held t c = 1 ∧ ∀ other, other ≠ t → h.held other c = 0)) ∧
    (∀ tid, h.activeReuseOwner c = some tid →
      st.immortal = false ∧ st.alive = true ∧ st.rc = 1 ∧ h.held tid c = 1 ∧
      ∀ other, other ≠ tid → h.held other c = 0)
```

`ValidHeapState` は、非不死セルの参照カウントと論理保持数総和の一致、解放済みセルの所有数ゼロおよび `freedCount = 1`、ならびに `rc = 1` と `DropReuse` 排他所有者の唯一性を規定する。

```lean
def ResumeOnce (tok tok' : ContToken) (caller : ThreadId) : Prop :=
  ValidSingleShotHandler tok ∧
  tok.owner = caller ∧
  tok.phase = .unresumed ∧
  tok'.id = tok.id ∧
  tok'.phase = .consumed
```

`ResumeOnce` は、単一ショット制約を満たす未消費の継続トークンを所有スレッドのみが消費済み状態へ遷移できることを表す。

```lean
def IsShareableAcrossThreads (v : SharedValueDesc) : Prop :=
  v.isLocal = false ∧
  (v.tag = .con ∨ v.tag = .closure ∨ v.tag = .thunk) ∧
  (v.purity = .totalPure ∨ v.purity = .partialPure)
```

`IsShareableAcrossThreads` は、非局所であり、かつ純粋式に由来する不変構築子、クロージャ、またはサンクのみをスレッド間共有の対象として許可する述語である。

#### 定理の図

凡例:
- 点線 `-.->`: 公理依存（公理を最初に持ち込む定理のみへ引く）
- 実線 `-->`: 定理間の参照（依存先から使う側へ引く）

```mermaid
flowchart TB
  subgraph axioms["公理"]
    ax1["atomic_rmw_linearizable"]
    ax2["frontend_purity_sound"]
    ax3["thunk_cas_visibility"]
    ax4["work_stealing_chase_lev_sound"]
  end

  dup_inv["dup_preserves_rc_invariant"]
  drop_nz["drop_nonzero_preserves_alive"]
  drop_reclaim["drop_one_to_zero_unique_reclaim"]
  drop_reuse["drop_reuse_rc_one_exclusive"]
  imm_ops["immortal_ignores_rc_ops"]
  no_df["no_double_free_step"]

  tr_nocap["tail_resumptive_no_capture"]
  ss_once["single_shot_resume_consumes_once"]
  cont_tr["continuation_unique_owner_transfer"]

  pure_nomut["pure_expr_excludes_mut_cells"]
  local_noesc["local_alloc_never_escapes_thread"]
  con_racefree["immutable_con_read_race_free"]
  thunk_safe["thunk_single_eval_and_cycle_safe"]

  rc_safety["atomic_rc_safety"]
  eff_safety["effect_continuation_one_shot_safety"]
  share_safety["immutable_sharing_type_safety"]
  top_safety["adr0103_multithreaded_runtime_safety"]

  ax1 -.-> rc_safety
  dup_inv --> rc_safety
  drop_nz --> rc_safety
  drop_reclaim --> rc_safety
  drop_reuse --> rc_safety
  imm_ops --> rc_safety
  no_df --> rc_safety

  tr_nocap --> eff_safety
  ss_once --> eff_safety
  cont_tr --> eff_safety

  ax2 -.-> pure_nomut
  ax3 -.-> thunk_safe
  pure_nomut --> share_safety
  local_noesc --> share_safety
  con_racefree --> share_safety
  thunk_safe --> share_safety

  rc_safety --> top_safety
  eff_safety --> top_safety
  share_safety --> top_safety
  ax4 -.-> top_safety
```

## `sorry` の位置と感染

直接・経由ともに **0 件**。`formal/MultithreadedSafety.lean` の全 17 定理について、Lean 4.7.0 の `#print axioms` で `sorryAx` 依存が 0 件であり、設計上の 4 公理（`atomic_rmw_linearizable`、`frontend_purity_sound`、`thunk_cas_visibility`、`work_stealing_chase_lev_sound`）および Lean 標準公理（`propext`、`Classical.choice`、`Quot.sound`）のみに依存することを確認済みである。

## TLA+ モデル検査結果

- コマンド: `java -jar /private/tmp/tla2tools.jar -cleanup -workers 1 -config MultithreadedRcAndThunk.cfg MultithreadedRcAndThunk.tla`
- 結果: TLC2 Version 2.19、`Model checking completed. No error has been found.`（`169,905 states generated`, `22,680 distinct states found`, `0 states left on queue`, depth `16`, `1s`）。

## 未確認の範囲

Lean 4 モジュール `formal/MultithreadedSafety.lean` は `lean formal/MultithreadedSafety.lean` により構文と型検査の通過を確認済みであり、`.github/workflows/ci.yml` の `formal` ジョブおよび `.github/workflows/nightly.yml` の `formal-nightly` ジョブ（`scripts/ci/check-formal.sh`）へ組み込み済みである（[ADR 0151](adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)）。
`formal/MultithreadedRcAndThunk.tla` の TLC 2.19 モデル検査結果（上記「TLA+ モデル検査結果」節）はローカル実行で確認済みであり、夜間 CI での自動再検査は `nightly.yml` の `formal-nightly` ジョブに組み込み済みである（初回実行結果は未確認）。
