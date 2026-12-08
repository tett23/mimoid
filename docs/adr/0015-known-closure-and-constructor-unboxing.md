# ADR 0015: 非エスケープクロージャ直接化と既知コンストラクタ消去

Status: accepted-pending

## 文脈

[OCaml 5・F#・Koka の PoC 実装による接続方式と実行性能の実測評価](../research/fsharp-and-koka-poc-evaluation.md) において、F# のコンピュテーション式 `maybe { let! x = safeDiv a b; ... }`（`Option` 直和型と高階 `Bind` 継続クロージャの組み合わせ）を 10万回実行したところ、.NET 8.0 JIT（`7.093 ms`）に対して `mimoid` ARM64 が `46.161 ms`、Wasm が `2815.649 ms` を要した。

これは、高階関数 `Bind` の呼び出しと小規模コンストラクタ `Some` / `None` が `mCore` の最適化フェーズで解消されず、`Closure` のヒープ確保・`__mimoid_apply1` 間接呼び出し・`MakeCon` の `calloc`/`free` がランタイムに残存するためである。
汎用言語フロントエンド（F# のコンピュテーション式、OCaml/Koka の高階コンビネータや `Option`/`Result` 多用コード）を高効率にコンパイルするため、`mCore` の簡約パスに非エスケープクロージャの直接化と既知コンストラクタの非ボックス化（消去）を追加する。

## 調査した事項

現行 `main`（`1d4e80a` 時点）の [src/mcore.rs](../../src/mcore.rs) を調査し、次の 4 点を確かめた。

- `run_phase1_passes`（522–584 行）は、`simplify_core`（5308–5439 行）と `inline_small_funcs`（4944–5017 行）を 2 周反復実行している。
- `simplify_core`（5308–5439 行）は現在 `Assume` 伝播、整数定数畳み込み、および `If(BoolLit)` 枝消去のみを行っており、以下を持たない：
  1. `Case { scrutinee: MakeCon { ... }, .. }` や `Let` 束縛経由で既知の `MakeCon` に適用された `Case` の静的枝選択・フィールド展開。
  2. `CallClosure { closure: Closure { func, captures }, args, is_tail }` や `Let` 束縛経由の既知 `Closure` に対する直接 `App`（既知クロージャ呼び出し）変換。
  3. 参照がゼロになった純粋な `Let(_, Closure | MakeCon | pure_expr, body)` の不要束縛除去（DCE）。
- [src/mcore.rs](../../src/mcore.rs) の `inline_small_funcs` 自体は `App` のみをインライン展開し、`CallClosure` を展開しないため、F# の `Bind(m, fun x -> ...)` をインライン化できても内部の `CallClosure(f, [x])` が残ったままになる。

## 実装すること

[src/mcore.rs](../../src/mcore.rs) の `run_phase1_passes` / `simplify_core` に、外部依存ゼロかつ `CoreExpr` のみで完結する次の 3 つの簡約を追加し、インライン化ループと組み合わせて機能させる。

### 1. 既知クロージャの直接化（Known-Closure Direct Call & Partial Fusion）

- `simplify_core` の環境マップに、束縛された既知クロージャ `var -> (func, captures)` を記録する（`Closure` が他の関数引数やコンストラクタに逃げるか否かにかかわらず、`Var` 参照による `CallClosure` の置き換え自体は純粋で常に安全である）。
- `CallClosure { closure, args, is_tail }` の `closure` がリテラル `Closure { func, captures }` または既知クロージャ変数である場合：
  - `captures.len() + args.len() == target_func.params.len()` のとき、`App { func, args: captures ++ args, is_tail }` へ直接書き換える（`captures` や変数が複数回利用され得る場合は二重評価を避けるため `Let` 導入済みの純粋変数のみ複製し、非自明式は一度 `Let` で束縛する）。
  - `captures.len() + args.len() < target_func.params.len()` のときは、キャプチャを追加した新しい `Closure { func, captures: captures ++ args }` へ正規化する。
- 直接化された `App` は次周の `inline_small_funcs` により自動的に展開可能となり、高階継続クロージャの連鎖がインライン化される。

### 2. 既知コンストラクタによる `Case` 消去（Case-of-MakeCon & 制限付き Case-of-Case）

- **Case-of-MakeCon 簡約**: `simplify_core` の環境に既知コンストラクタ `var -> (tag, ctor_name, fields)`（`fields` が変数または定数等、純粋に参照可能な式のみ、あるいは対象が単一参照）を追跡し、`Case` の `scrutinee` がリテラル `MakeCon` または既知コンストラクタ変数であるとき：
  - 一致する `CoreAlt`（一致するタグが無い場合は `default` 枝）を静的に選択する。
  - 選択した枝の `bindings` に `fields` を左から右へ `Let` 束縛（ただし純粋変数やリテラルなら変数置換も可、評価順・純度を保つため正格な非自明式は先行 `Let` で評価済み）した式へ畳み込み、`MakeCon` の動的確保自体を後段の DCE で消去できるようにする。
- **制限付き Case-of-Case 分配**: 外側の `Case` の対象が `If { cond, then_br, else_br }`、`Let`、または小規模 `Case` であり、各枝の先頭結果が `MakeCon` かつ継続枝のASTノード数が増大閾値以下である場合に限り、外側の `Case` を各枝へ押し下げる（または各枝の先頭 `MakeCon` と融合する）。これにより、`safeDiv` が返す `if b == 0 then None else Some(a / b)` の後に続く `match res with Some x -> ... | None -> ...` が中間 `Option` 確保なしに直接結合する。

### 3. 到達不能束縛の削除（Pure Dead Let Elimination）と反復上限

- `simplify_core` 完了後（または簡約中のボトムアップ処理で）、純粋式（`Purity::TotalPure`、例えば未使用となった `Closure` や `MakeCon`、`IntLit`）を値に持つ `Let { name, value, body, purity }` について、`body` 内に `name` が出現しなければ `body` のみを残して削除する（[benchmarks/workloads.json](../../benchmarks/workloads.json) の `run_lazy_unused` や既存の `ADR 0008` DCE 要件と整合させる）。
- `run_phase1_passes` の反復上限（例：最大 4 回、変化なし即終了）により、`inline_small_funcs` → `Known-Closure` 直接化 → `Case-of-MakeCon` → さらなる `inline_small_funcs` の連鎖を安定収束させる。

## 実装しないこと

- プログラム全体の型ベース脱クロージャ化（ディスパッチタグ・全プログラム一括変換によるディスパッチテーブル生成）や再帰的エスケープ解析。
- 副作用（`MutOrHostEffect` や未展開 `Perform`）を伴う式の推測削除。
- `CoreExpr` の 23 変種を増やすこと。

## 不変条件

- I1: リテラルまたは同一関数内で束縛された非エスケープ `Closure` に対する `CallClosure` は、アリティ一致時に `App` へ直接化され、対象が小関数であればインライン化されて `CallClosure` と `Closure` 確保が残らない。
- I2: 直接の `MakeCon` および分岐直下の `MakeCon`（`safeDiv` + `Option` コンピュテーション式相当）に続く `Case` は、`MakeCon` の動的確保ゼロ（`AllocCon` 0 回）の算術・分岐コードへ簡約される。
- I3: 非純粋な副作用を持つ `Let` 式や、エスケープする `Closure`（関数戻り値やデータ型フィールドに格納されるクロージャ）の意味論および評価順序は一切変わらない。
- I4: [ADR 0006](0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0007](0007-native-linear-scan-regalloc.md)（`workloads.json` AArch64 メモリ命令数 `<= 1160`）、[ADR 0008](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md)、および [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) の既存全テストが回帰しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空または未使用の純粋 `Let(_, Closure/MakeCon, body)` | 動的確保と束縛が DCE で消去され `body` のみが残る | I1, I2, I3 |
| 1 回の非エスケープ `Closure` を生成して即 `CallClosure` | `App` へ直接化され、小関数なら展開後 `Closure` ゼロになる | I1 |
| `MakeCon(Some, [v])` に対する即時 `Case` および分岐経由 `Case-of-Case`（`compExpr(100,2,5)` / `(100,0,5)`） | `AllocCon` なしで `60` と `-1` を返す（`safeDiv` と `Bind` の完全融合） | I1, I2 |
| クロージャが `MakeCon` や関数戻り値へエスケープする高階ケース（`adr0004_i5` 等） | クロージャ確保が保持され、`CallClosure` が正しく実行される | I3 |
| 副作用付き未参照式 `Let(_, Perform/Mut, body)` | `Purity::TotalPure` でないため削除されず評価順が保たれる | I3 |

## 受けいれ条件

- A1: [src/mcore.rs](../../src/mcore.rs) に Known-Closure 直接化、`Case-of-MakeCon` / 制限付き Case-of-Case 簡約、および純粋 DCE を実装し、全 7 ターゲットでコンパイルできる。
- A2: 新規テストファイル（`tests/closure_and_ctor_unboxing_adr0015.rs` 予定）に `adr0015_i1_...` から `adr0015_i4_...` の自動テストを実装し、F# `MaybeBuilder`（`compExpr`）相当の `mcore-ir v1` JSON で最適化後 `mCore`/`mSSA` に `Closure`/`AllocCon` が残らないこと、および Wasm / ネイティブ実行が `60` と `-1` を返すことを確認する。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、`cargo test --locked --no-default-features --lib --bins --tests`（または分離対象全テスト）、文書更新（[仕様書](../specifications.md)）、および `adr-guard` が通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/closure_and_ctor_unboxing_adr0015.rs` へ `adr0015_i1_...` から `adr0015_i4_...`（`compExpr` 相当モジュールを `--dump-mssa` 相当 API で検査し `AllocCon` / `MakeClosure` / `ApplyClosure` がゼロであること、および実行値の一致を検証）を作成し、現状で `MakeClosure`/`AllocCon` が残存して失敗することを先に確かめる。
- **エスケープ境界テスト**: 非純粋式の `Let` が DCE で消えないこと、および `adr0004_i5` やクロージャ戻り値ケースが壊れないことを合わせて検証する。

## トレードオフ

- **Case-of-Case によるコードサイズ増の抑制**: 分岐の外側にある `Case` を無制限に両枝へ複製するとコードサイズが指数増大する危険があるため、複製対象のサイズ上限と単一レベル制限を設けてコンピュテーション式・`Option`/`Result` パターンなど小規模な直和型に絞る。
- **汎用脱クロージャ化との分離**: 全プログラム規模のクロージャ表現変更（関数ポインタ集合を値表現へ変える変換）は影響範囲が広いため採用せず、`mCore` 内の局所直接化＋既存インライナ連携という単純（simple）な仕組みで最大効果を狙う。

## 参考文献

- [OCaml 5・F#・Koka の PoC 実装による接続方式と実行性能の実測評価](../research/fsharp-and-koka-poc-evaluation.md)
- [ADR 0006: ベンチマーク基盤と mSSA ValType 導入](0006-benchmark-harness-and-mssa-valtype.md)
- [ADR 0008: インライン展開・条件分岐サンク沈降・SSA LICM/CSE](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)
- Peyton Jones, S., & Santos, A. L. M. (1998). A transformation-based optimiser for Haskell. *Science of Computer Programming*, 32(1–3), 3–47.
