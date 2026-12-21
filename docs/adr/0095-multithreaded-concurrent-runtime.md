# ADR 0095: Wasm 共有メモリおよびネイティブ向けの原子参照カウントとマルチスレッド並行ランタイム

Status: accepted-pending

## 文脈

`mimoid` の現行ランタイムは単一スレッド実行のみを前提としており、WebAssembly の非共有線形メモリとネイティブの静的アリーナおよび `calloc` を用いて Perceus 参照カウントと遅延評価サンクを更新している。
そのため、複数スレッドが同一の不変データ構造や遅延サンクを共有して並列実行するワークロードを安全に処理できない。

一方、[ロードマップ](../roadmap.md)（27–28 行）は、Wasm 共有メモリおよびネイティブターゲット向けの「マルチスレッド並行ランタイムの実装」を未実装課題として掲げている。
同ロードマップ（21–23 行）は、先行課題である「マルチスレッドでの動作保障の証明」で検証された原子参照カウントおよびワークスティーリングの安全不変条件に沿って実装する順序を定めている。

本 ADR は、動作保障証明から受け取る安全契約との境界を明確にしつつ、`Cargo.toml` の外部クレート依存ゼロ制約のもとで原子参照カウント、スレッド安全なサンク評価、Wasm 共有メモリ出力、およびワークスティーリング実行基盤を実装するための設計と受けいれ条件を定める。

## 調査した事項

現行コードベース（[Cargo.toml](../../Cargo.toml)、[docs/roadmap.md](../roadmap.md)、[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）を調査し、次の 5 点を一次事実として確かめた。

- [Cargo.toml](../../Cargo.toml)（14 行）の `[dependencies]` セクションは空であり、外部クレートへ依存しない構成をとっている。
- [docs/roadmap.md](../roadmap.md)（21–23 行および 27–28 行）は、「マルチスレッド並行ランタイムの実装」を「マルチスレッドでの動作保障の証明」の後に位置づけ、原子参照カウントとワークスティーリング相当のランタイムを Wasm 共有メモリおよびネイティブターゲットへ実装する方針を示している。
- [src/mssa.rs](../../src/mssa.rs)（117–166 行）の `SsaInst` は `AllocCon { is_local, .. }`、`DropReuse`、`AllocReuse { guaranteed_unique, .. }`、`Dup`、`Drop`、`MakeImmortal`、`AllocThunk`、および `Force` を定義しているが、スレッド共有の有無や原子的実行を区別する属性を持たない。
- [src/wasm.rs](../../src/wasm.rs) のメモリセクションおよびインポート定義（802–804 行および 831–833 行）はフラグ `0x00`（最小ページ数のみ）であり、共有メモリフラグを持たない。また、`build_rt_drop_reuse`（1292–1368 行）と `build_rt_rc_adjust`（1370–1475 行）は通常の `i32.load`（`0x28`）と `i32.store`（`0x36`）で `rc` を読み書きしており、`MakeImmortal`（5825–5834 行）も非原子的な `i32.store` で `i32::MAX` を書き込む。さらに `build_rt_force`（1905–2077 行）は `THUNK_STATE_UNFORCED`（`0`）を非原子的に `THUNK_STATE_BLACKHOLE`（`1`）へ書き換えている。
- [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) の `__mimoid_alloc`（AArch64 775–900 行、x86_64 741–820 行）、`__mimoid_drop_reuse` と `__mimoid_dup` と `__mimoid_drop`（AArch64 980–1060 行、x86_64 941–1030 行）、および `__mimoid_force`（AArch64 1380–1455 行、x86_64 1355–1430 行）と `MakeImmortal`（AArch64 4353–4357 行、x86_64 4259–4263 行）は、すべて非原子的なロードとストアおよび非同期のアリーナ更新のみを用いており、原子命令エンコーダを持たない。

## 実装すること

### 1. 「マルチスレッドでの動作保障の証明」との境界整理

本 ADR の実装は、先行する形式検証課題「マルチスレッドでの動作保障の証明」で TLA+ モデル検査および Lean 4 により検証される 3 つの契約を前提として受け取る。
第一に原子参照カウントの線形性であり、任意のスレッド間インターリーブのもとで `rc == 0` を観測して解放を実行できるのは最後の `Drop` を行った単一スレッドのみである。
第二に遅延サンクの単一評価性であり、`UNFORCED` から評価中状態への遷移を CAS で獲得した単一スレッドだけが評価し、他スレッドは完了後に Acquire ロードで同一結果を読む。
第三にワークスティーリング deque の所有権移動安全性であり、各タスクが欠落も重複もなく 1 回だけ実行される。

本 ADR はこれらの仕様を新たに証明するのではなく、証明済みプロトコルを `mSSA` と各ターゲットの機械語および Wasm バイトコードへ忠実に降下する責務を持つ。

### 2. `Cargo.toml` の `[dependencies]` ゼロ制約の維持

外部の並行処理クレート（`rayon`、`crossbeam`、`tokio` 等）は一切追加せず、`Cargo.toml` の `[dependencies]` を空のまま維持する。
ネイティブターゲットのランタイム同期およびスレッド管理は、OS 標準の `pthread`（POSIX 環境）または生成機械語内の原子命令（AArch64 の `ldaddal` あるいは `ldaxr` と `stlxr`、x86_64 の `lock xadd` と `lock cmpxchg`）で直接実装する。
Wasm ターゲットは Wasm Threads 仕様の `atomic.rmw.*`、`memory.atomic.wait32`、および `memory.atomic.notify` を `src/wasm.rs` の純粋 Rust バイトコード生成器から直接出力する。

### 3. 原子 Perceus 参照カウントと単一スレッド高速経路の維持

コンパイルオプションに並行実行モード（`ConcurrencyMode::SingleThread` と `ConcurrencyMode::MultiThread`）を設ける。
`SingleThread` 既定モードでは既存の非原子参照カウントをそのまま維持し、単一スレッド性能を一切劣化させない。

`MultiThread` モードにおいて、[ADR 0092](0092-mssa-perceus-uniqueness-and-local-alloc.md) の解析で `guaranteed_unique == true` または `is_local == true` と確定したセルは他スレッドと共有されないため、引き続き非原子または参照カウント省略経路を使う。
一方、スレッド境界を越えて共有されうる一般のセルに対する `Dup`、`Drop`、および `DropReuse` は、原子的な RMW（Read-Modify-Write）命令で `rc` を増減する。
`Drop` において減算前の値が `1`（減算後 `0`）であった場合のみ解放経路へ進み、直前の解放スレッドとの可視性を保つため Acquire-Release 順序を用いる。
`MakeImmortal` は `i32::MAX` の不死定数を Release ストアで書き込み、原子 `Dup` と `Drop` は `rc == i32::MAX` または `rc <= 0` を観測したときに CAS ループを抜けて何も変更しない。

### 4. スレッド安全な遅延サンク評価（`THUNK_STATE_EVALUATING` の導入）

現行の `THUNK_STATE_BLACKHOLE`（`1`）は、単一スレッドの自己再入による循環サンクと、別スレッドが現在評価中である状態を区別できない。
`MultiThread` モードのサンクは状態を `UNFORCED`（`0`）、`EVALUATING`（`1`）、`EVALUATED`（`2`）として管理し、サンクヘッダ内の評価者スレッド識別子フィールドに所有スレッド ID を記録する。

`__mimoid_force` はまず Acquire ロードで状態を確認し、`EVALUATED` であれば結果を返して必要に応じて原子 `Dup` を行う。
状態が `UNFORCED` であれば `CAS(UNFORCED -> EVALUATING)` を試行し、勝者となった 1 スレッドだけが評価者スレッド識別子を書き込んでクロージャを実行し、結果を書き込んだ後に Release ストアで状態を `EVALUATED` へ更新して待機スレッドへ通知する。
CAS に敗れた後続スレッドは、評価者スレッド識別子が自身のスレッド ID と一致する場合のみ循環サンク（`ERR_CYCLIC_THUNK`）を報告し、別スレッドが評価中の場合は `EVALUATED` になるまで待機（Wasm では `memory.atomic.wait32`、ネイティブでは一時スピン後の `sched_yield` または条件待機）する。

### 5. Wasm 共有メモリ、スレッドローカル確保、およびワークスティーリング

Wasm の `MultiThread` モードでは、メモリ定義およびインポートのフラグを共有メモリ形式（`0x03` の `shared` と最大ページ数 `max_pages` 指定）へ切り替え、各スレッドが独立してバンプ確保できるようスレッドローカルチャンクまたは原子バンプポインタを用いる。
また、グローバル単一フリーリストへのロック競合を避けるため、解放されたセルはまずスレッドローカルのフリーリストへ回収し、スレッド間で共有されたオブジェクトや上限超過分のみを原子フリーリストへ戻す。

並列タスク実行基盤として、固定容量または再確保可能な Chase-Lev 型ワークスティーリング deque を持つワーカープールをランタイムへ組み込む。
親スレッドが並列タスクを投入し、アイドル状態のワーカースレッドが他スレッドの deque 末尾からタスクを盗んで実行することで、負荷を動的に分散する。

## 実装しないこと

- `Cargo.toml` への外部クレート（`rayon`、`crossbeam`、`parking_lot` 等）の追加。
- 単一スレッド既定モード（`ConcurrencyMode::SingleThread`）での原子命令の無条件発行。
- [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) および [ADR 0017](0017-tail-resumptive-unit-args-and-showcase-alignment.md) で対象外としているマルチショット継続の並列複製。
- [ADR 0021](0021-mutable-arrays-loops-and-exceptions.md) の可変セルおよび可変配列に対する暗黙の自動ロック付与（並列タスク間で共有するデータは不変値または明示的な同期プリミティブに限定する）。

## 型とデータ構造

`src/mssa.rs` およびコンパイル設定に並行実行モードとサンク状態定義を追加し、ランタイムのワークスティーリング deque の構造を定める。

```rust
/// コンパイル時およびランタイムの並行実行モード
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConcurrencyMode {
    #[default]
    SingleThread,
    MultiThread,
}

/// マルチスレッド時のサンク評価状態
pub const THUNK_STATE_UNFORCED: u32 = 0;
pub const THUNK_STATE_EVALUATING: u32 = 1; // 単一スレッド時の BLACKHOLE と同値
pub const THUNK_STATE_EVALUATED: u32 = 2;

/// ワークスティーリング deque の基本レイアウト（外部依存なしの固定長リング版）
#[repr(C)]
pub struct WorkStealingDeque {
    pub top: core::sync::atomic::AtomicIsize,
    pub bottom: core::sync::atomic::AtomicIsize,
    pub mask: usize,
    pub tasks: *mut u64,
}
```

## 不変条件

- I1: 複数スレッドが同一の非不死ヒープセルへ同時に `Dup` と `Drop` を実行しても、参照カウント更新は原子的であり、減算前に `rc == 1` を観測した唯一のスレッドのみが子要素の再帰的 `Drop` とセル回収を行う。
- I2: 未評価サンクに対する複数スレッドからの同時 `Force` は、CAS で評価権を得た単一スレッドだけがクロージャを 1 回だけ評価し、他スレッドは `EVALUATED` 公開後に同一結果を観測し、同一スレッドの再入のみ `ERR_CYCLIC_THUNK` となる。
- I3: `ConcurrencyMode::SingleThread` のモジュール、および `MultiThread` モードで `guaranteed_unique == true` または `is_local == true` と確定したセルに対しては、原子 RMW 命令を生成しない。
- I4: ワークスティーリングランタイムへ投入された任意の個数の並列タスクは、欠落も重複もなく 1 回ずつ完了し、親タスクの合流点ではすべての戻り値とメモリ更新が Acquire-Release 同期により可視になる。
- I5: `Cargo.toml` の `[dependencies]` は空のままであり、外部クレート依存を持たない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `rc == 1` の共有セルに対する複数スレッド同時 `Dup` と同数の `Drop` | 途中で早すぎる解放が起きず、最後の 1 スレッドの `Drop` でのみ回収される | I1 |
| 同一未評価サンクへの 2 スレッド同時 `Force` と、単一スレッド内での自己参照サンクの `Force` | 前者は 1 回のみ評価され両スレッドが同値を受け取り、後者は `ERR_CYCLIC_THUNK` となる | I2 |
| `SingleThread` 既定設定の関数、および `MultiThread` で `is_local == true` の `AllocCon` | 生成された Wasm およびネイティブ命令列に原子 RMW 命令が含まれない | I3 |
| 0 個、1 個、およびワーカー数を超える多数タスクのワークスティーリング並列実行 | 全タスクが過不足なく 1 回ずつ実行され、合流後の結果が逐次実行と一致する | I4 |
| `Cargo.toml` の `[dependencies]` セクション検査 | 依存クレートの記述数が `0` である | I5 |

## 受けいれ条件

- A1: 先行課題「マルチスレッドでの動作保障の証明」で確立された TLA+ および Lean 4 の不変条件と、本 ADR の I1 から I4 の対応関係に矛盾や抜けがないことを確認する。
- A2: [src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)、およびワークスティーリングランタイムへ原子参照カウント、スレッド安全サンク、Wasm 共有メモリ出力、およびワークスティーリング実行を実装し、`Cargo.toml` の `[dependencies]` を空のまま維持する。
- A3: 新規統合テスト `tests/multithreaded_runtime_adr0095.rs` に `adr0095_i1_` から `adr0095_i5_` を実装し、共有メモリ対応 Wasm ランタイムおよびホストネイティブの複数スレッド実行で全件通過する。
- A4: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、[docs/specifications.md](../specifications.md) と [docs/roadmap.md](../roadmap.md) の更新、および `adr-guard` が通過する。

## テスト設計

実装前に `tests/multithreaded_runtime_adr0095.rs` へ以下のテストを追加し、現状の非原子実装では競合または未実装により失敗することを先に確かめてから実装へ進む。

- `adr0095_i1_atomic_rc_concurrent_dup_drop_no_double_free`: 共有セルに対する多数スレッドからの同時 `Dup` と `Drop` 反復を Wasm 共有メモリとホストネイティブの双方で実行し、二重解放、Use-After-Free、およびリークがないことを検証する。
- `adr0095_i2_concurrent_force_evaluates_once_and_detects_self_cycle`: 評価カウンタ付きサンクへの複数スレッド同時 `Force` で評価回数が `1` であること、および同一スレッド内の循環サンクが `ERR_CYCLIC_THUNK` となることを検証する。
- `adr0095_i3_single_thread_and_unique_local_omit_atomic_rmw`: 生成された Wasm バイトコードおよびネイティブ命令列を検査し、`SingleThread` モードや `guaranteed_unique == true` と `is_local == true` の経路に原子 RMW 命令が出力されないことを検証する。
- `adr0095_i4_work_stealing_executes_all_tasks_once_with_visibility`: `0` 個、`1` 個、およびワーカー数を大きく超える並列タスクをワークスティーリングで実行し、全タスクの結果が逐次実行と一致することを検証する。
- `adr0095_i5_cargo_dependencies_remain_empty`: `Cargo.toml` の `[dependencies]` 配下に依存パッケージが存在しないことを検証する。

## トレードオフ

- 原子 RMW 命令は単一スレッド用の通常ロードとストアに比べてレイテンシが高いため、既定の `SingleThread` モードおよび [ADR 0092](0092-mssa-perceus-uniqueness-and-local-alloc.md) で静的に非共有と確定したセルには原子命令を出さない設計とし、単一スレッドや局所データの性能を維持する。
- 外部クレートを使わずにワークスティーリング deque と原子命令エンコーダを自前実装することでビルド時間増加やライセンスリスクを防げる一方、メモリ順序（Acquire-Release）と ABA 問題の回帰テストを十分に厚く維持する必要がある。

## 参考文献

- [ロードマップ](../roadmap.md)
- [ADR 0013: ネイティブ `--emit obj` 出力における CPS トランポリンと Perceus の実行時整合性修正](0013-aarch64-obj-trampoline-perceus-crash-fix.md)
- [ADR 0027: 実行時ディスパッチ・分岐コード生成・Wasm アロケータ・CLI ダンプ抑止による高速化](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)
- [ADR 0092: `mSSA` における Perceus 一意性インプレース更新、非脱出局所割当、および Wasm フリーリスト回収](0092-mssa-perceus-uniqueness-and-local-alloc.md)
- Chase, D., & Lev, Y. (2005). Dynamic Circular Work-Stealing Deque. *SPAA 2005*.
- WebAssembly Threads Proposal. https://github.com/WebAssembly/threads
