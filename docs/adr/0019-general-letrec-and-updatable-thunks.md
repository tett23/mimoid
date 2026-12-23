# ADR 0019: 一般相互再帰（LetRec）と更新可能遅延サンク（Blackhole / TAG_THUNK）

Status: superseded [{"part":"ネイティブおよび Wasm でのポインタ範囲安全とブラックホール停止のうち、範囲の検査で整数の誤読みを防ぐ決定","by":["docs/adr/0053-uniform-representation-for-values-in-untyped-positions.md"],"kind":"replace"},{"part":"TAG_THUNK レイアウトのうち、評価後の ptr_mask を結果の型で決める決定","by":["docs/adr/0053-uniform-representation-for-values-in-untyped-positions.md"],"kind":"replace"},{"part":"不変条件 I6 のうち、整数を Unknown 経由で Force してもクラッシュしないという部分と、境界の表の即値整数の場合","by":["docs/adr/0053-uniform-representation-for-values-in-untyped-positions.md"],"kind":"replace"},{"part":"循環する束縛のセルを `MakeImmortal` で不死にすること","by":["docs/adr/0209-reclaim-cyclic-lazy-values.md"],"kind":"replace"}]

## 文脈

`mimoid` へ Emet に加えて Haskell（GHC）、Scala 3、OCaml 5、F# 8、Koka 3、および Idris 2 の 6 言語の公式テストと代表的な OSS ライブラリを接続し、コンパイルから実行までを一貫して動かす基盤が求められている。これまでの試作と調査では、単発の再帰データや単一クロージャを超える一般の再帰束縛と遅延計算をコンパイラ中核が表現できないことが最大の共通障壁となっていた。

具体的には、Haskell OSS 17 パッケージの試行で失敗した 32 モジュールすべてが相互再帰または非コンストラクタ・非ラムダ右辺の循環 `letrec` に起因しており、OCaml 5 の循環 `let rec` 値、Scala 3 の `lazy val`、および Idris 2 の `Lazy a`（`Delay` / `Force`）も同様の実行時機構を必要とする。さらに、[ADR 0018](0018-host-effects-metering-and-embed-abi.md) で定義したエラーコード表の番号 `3`（`CyclicThunk`）は未接続のまま予約されており、自己参照サンクのブラックホール検出も未実装である。

本 ADR は、`Cargo.toml` の `[dependencies]` を空のまま保ち、既存の [ADR 0008](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md)、および [ADR 0018](0018-host-effects-metering-and-embed-abi.md) の契約を壊さずに、`mcore-ir`、`mCore`、`mSSA`、ならびに Wasm およびネイティブ（AArch64 / x86_64）の各バックエンドへ一般相互再帰 `LetRec` と更新可能遅延サンク `TAG_THUNK` を導入する仕様を定める。

## 調査した事項

現行 `main`（`55a52b6`）のコードベースと先行言語調査文書を確認し、次の一次事実を確かめた。

### コンパイラ中核とバックエンドの現行境界

- **`mcore-ir` エンコーディング（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)）**：`MCORE_IR_SCHEMA_VERSION` は `1`、`MCORE_IR_SCHEMA_VERSION_V2` は `2`、`MCORE_BIN_KNOWN_FLAGS_V2` は `MCORE_BIN_FLAG_HOST_EFFECTS | MCORE_BIN_FLAG_BIGINT_LITS`（`0x0003`）である（10–16 行）。`FrontendExpr` は `LetThunk`（タグ `7`）と `Force`（タグ `8`）のみを持ち（111–115、2154–2169 行）、複数束縛を同時スコープに入れる `LetRec` を持たない。
- **`mCore` のサンク最適化（[src/mcore.rs](../../src/mcore.rs)）**：`CycleMode` は `StrictCycleError` と `Blackhole` を持つ（16–20 行）。しかし、`strictify_thunks`（5440–5471 行）は `!fv.contains(&name) && val_purity <= Purity::PartialPure` の条件だけで `LetThunk` を先行評価 `Let` へ変換し、`cycle_mode == CycleMode::Blackhole` であっても非再帰の遅延計算を先行評価してしまう。
- **`mSSA` 降下と循環束縛（[src/mssa.rs](../../src/mssa.rs)）**：`lower_tail_expr`（546–559 行）および `lower_val_expr`（926–953 行）では `CoreExpr::Force(inner)` が素通りであり、`try_lower_cyclic_thunk`（762–807 行）は単一束縛のトップレベル `MakeCon` または `Closure` のみを事前確保して `MakeImmortal` と `StoreField` でパッチする。そのため、複数束縛の相互参照や、関数適用・分岐・`Let` 等を含む計算式が循環する場合は `"unbound variable"` の `LowerError` になる。
- **ランタイムエラーコードと Perceus RC（[src/wasm.rs](../../src/wasm.rs)、[src/wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs)、[src/native/mod.rs](../../src/native/mod.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）**：[src/wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs)（30–34 行）および [src/native/mod.rs](../../src/native/mod.rs)（584–588 行）は `1`（`StepLimit`）、`2`（`DepthLimit`）、`4`（`HeapLimit`）、`5`（`HostEffect`）、`6`（`NumericOverflow`）を定義し、`3` を空けている。また、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（823–880 行）の `__mimoid_drop` は `rc == i32::MAX`（`MakeImmortal`）および `TAG_CLOSURE` 以外でオフセット `12` の `ptr_mask` を走査して `16 + idx * 8` の子ポインタを解放する。一方、[src/builtins.rs](../../src/builtins.rs)（24–26 行）の `ValType::trace_in_ptr_mask` は `Unknown` と `Scalar` を `false` とし、整数即値との誤認を防いでいる。

### 先行 6 言語の要件との対応

- **相互再帰と非データ循環の網羅**：[Haskell OSS 試行報告](../research/oss-libraries-compilation-trial.md)（81–84、145 行）、[Haskell/Scala 評価報告](../research/haskell-and-scala-poc-evaluation.md)（47、59 行）、および [OCaml 5 評価報告](../research/ocaml5-poc-evaluation.md)（72–73 行）より、GHC Core の `Rec` 束縛群（相互関数、`many_v` / `some_v` 型サンク、イータ簡約束縛、無限リスト）、OCaml 5 の値相互再帰、Scala 3 の局所相互 `def` と `lazy val`、および Idris 2 の `Delay` / `Force` はいずれも `LetRec` と更新可能サンクの組で表現できることを確認した。

## 実装すること

### 1. `MCOR` v2 の `LetRec` 拡張（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)）

既存の `MCOR` v1（`schema_version = 1`、`flags = 0`）および `LetRec` を使わない v2 バイナリとの完全な後方互換を保ったまま、`FrontendExpr::LetRec` を追加する。

- **IR 型と検証規則**：[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) へ `FrontendRecBinding { name: String, cycle_mode: CycleMode, value: FrontendExpr }` と `FrontendExpr::LetRec { bindings: Vec<FrontendRecBinding>, body: Box<FrontendExpr> }` を定義する。`validate` は同一 `LetRec` 内の重複束縛名を拒否し、空の束縛名および深さ上限 `MCORE_MAX_EXPR_DEPTH` 超過を拒否する。
- **バイナリ形式とフラグ**：`MCORE_BIN_FLAG_LETREC = 0x0004` を追加して `MCORE_BIN_KNOWN_FLAGS_V2` へ含める。式タグ `25` を `LetRec`（`bindings.len(): uleb128`、各要素の `(name_id: uleb128, cycle_mode: u8, value: expr)`、`body: expr`）として定義し、`schema_version >= 2` でのみ許可する。`LetRec` を含むモジュールは `to_binary_bytes` で自動的に `schema_version = 2` と `MCORE_BIN_FLAG_LETREC` を設定する。

### 2. `mCore` の `CoreExpr::LetRec` と `CycleMode` 意味論（[src/mcore.rs](../../src/mcore.rs)）

`strict` 系言語および Emet 向けのゼロコスト最適化を維持しつつ、`Blackhole` モードで正しい遅延評価（call-by-need）を保存する。

- **`CoreExpr::LetRec` の追加**：`CoreRecBinding { name: String, cycle_mode: CycleMode, value: CoreExpr }` と `CoreExpr::LetRec { bindings: Vec<CoreRecBinding>, body: Box<CoreExpr> }` を追加し、自由変数解析、純度推論、型クラス特殊化、代数エフェクト降下、および簡約化の全走査へ組み込む。
- **`CycleMode` ごとの最適化境界**：
  - `CycleMode::StrictCycleError`：従来どおり [ADR 0008](0008-inlining-thunk-sinking-and-ssa-licm-cse.md) の `sink_conditional_thunks` および `strictify_thunks` の対象とし、`StrictCycleError` を含む強連結成分に `MakeCon` および `Closure` 以外の循環右辺が含まれる場合は [ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md) と互換の `LowerError`（`"unbound variable"` を含むメッセージ）で拒否する。
  - `CycleMode::Blackhole`：`strictify_thunks` による無条件先行評価を行わず、遅延計算の意味論を保持する。非再帰かつ未使用の純粋サンク削除および単一分岐への沈降は `sink_conditional_thunks` で継続して許可する。ただし、`Handle` 内で未捕捉の `Perform` を含む `Blackhole` サンク本体は、`lower_algebraic_effects` より前に 0 引数相当のトップレベル `CoreFunc` へ抽出し、トランポリン経由の継続捕捉と整合させる。

### 3. Tarjan SCC 分解と `TAG_THUNK` 実行時状態機械（[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs)、[src/native/mod.rs](../../src/native/mod.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）

```mermaid
stateDiagram-v2
    [*] --> Unforced : "AllocThunk (state=0, ptr_mask=1, [16]=closure)"
    Unforced --> Blackhole : "Force (set state=1, ptr_mask=0)"
    Blackhole --> Blackhole : "再入 Force → ERR_CYCLIC_THUNK (3) 停止"
    Blackhole --> Evaluated : "closure(unit) 完了 → [24]=res, state=2, ptr_mask=0/2"
    Evaluated --> Evaluated : "後続 Force → [24] を返し必要時 dup"
```

- **強連結成分ごとの `LetRec` 降下**：[src/mssa.rs](../../src/mssa.rs) の `lower_to_ssa` は `LetRec` の束縛間依存グラフに Tarjan の SCC 分解を適用し、依存先からトポロジカル順に処理する。
  - 自己参照を持たない単一 SCC は、`StrictCycleError` なら通常の `Let` として、また `Blackhole` の計算右辺なら単一 `LetThunk` として降下し、循環がない場合に不要な `MakeImmortal` を打たない。
  - 循環を含む SCC は、まずグループ内の全束縛について骨格セルを事前確保して環境に登録し、循環参照の安全のため `MakeImmortal` を適用したうえで全右辺を降下・パッチする。右辺が直接の `Closure`、またはフィールドがグループ内変数参照のみ等でパッチ前に他要素を強制しない `MakeCon` である場合は既存の `MakeClosure` / `AllocCon` と `StoreField` で直接表現し、サンク化オーバーヘッドをゼロに保つ。それ以外の `Blackhole` 右辺（`App`、`Prim`、`Case`、`If`、`Let`、`Force`、`Var` 等）は右辺の自由変数を捕捉する遅延関数 `__mimoid_thunk_<id>(caps..., _unit)` を生成し、`SsaInst::AllocThunk` と `StoreField`（オフセット `16`）で初期化された `TAG_THUNK` セルを束縛する。
- **`TAG_THUNK` レイアウトと `SsaInst::Force`**：
  - 32 バイトオブジェクト `TAG_THUNK = 0x5448_4E4B`（`"THNK"`）を採用する。先頭より `[0: rc (i32), 4: TAG_THUNK (u32), 8: state (u32), 12: ptr_mask (u32), 16: closure_ptr (u64), 24: cached_val (u64)]` とする。
  - `state` は `0`（`THUNK_UNFORCED`）、`1`（`THUNK_BLACKHOLE`）、`2`（`THUNK_EVALUATED`）をとる。`UNFORCED` 時の `ptr_mask` は `1`（オフセット `16` のクロージャを追跡）、`BLACKHOLE` 時は `0`、`EVALUATED` 時は結果型の `trace_in_ptr_mask()` に応じて `2`（オフセット `24` の結果ポインタを追跡）または `0` とする。これにより既存のネイティブ `__mimoid_drop` の `ptr_mask` 走査がそのまま動作する。
  - `SsaInst::Force { dst, src }` は、`src` が静的に `ValType::Scalar` と推論される場合は `Copy` に縮約する。それ以外の場合はランタイムヘルパ `__mimoid_force(val)` を呼び出す。`__mimoid_force` は `val` が有効なヒープポインタかつ `tag == TAG_THUNK` のときのみ状態機械を実行し、非サンク値であれば `val` を無変更で返す。さらに `rt_apply1` 系ヘルパも対象クロージャのタグが `TAG_THUNK` の場合に自動強制してからディスパッチする。
- **ネイティブおよび Wasm でのポインタ範囲安全とブラックホール停止**：
  - Wasm では既存の線形メモリ範囲（`DATA_BASE <= ptr < memory.size * 65536`）と 8 バイト境界検査により整数値での誤読み出しを防ぐ。ネイティブ（AArch64 / x86_64）では `__mimoid_alloc` が確保済み最小・最大アドレス境界をデータ領域に記録し、`__mimoid_force` がその範囲外または非 8 バイト整合の値を即値としてスキップする。
  - `state == THUNK_BLACKHOLE` を検出したときは、[ADR 0018](0018-host-effects-metering-and-embed-abi.md) で予約済みのエラーコード `ERR_CYCLIC_THUNK = 3` をエラー状態領域へ設定する。`TrapMode::WasmTrap`（および計量無効時の既定実行）では `unreachable`（Wasm）、`brk`（AArch64）、`ud2`（x86_64）で即座に異常停止し、`TrapMode::StructuredError` では `bail_label` 経由で呼び出し元へ巻き戻して `__mimoid_last_error() == 3` を返す。

## テスト設計

1. `MCOR` v2 ラウンドトリップとバリデータ試験（`tests/general_letrec_and_thunks_adr0019.rs`）：`LetRec`（タグ `25`）のシリアライズとデシリアライズ、v1 互換維持、空名・重複名の拒否を検証する。
2. 相互再帰データ・クロージャ・遅延サンク実行試験（Wasm、macOS AArch64、および構造試験を含む x86_64 コード生成）：
   - 相互再帰クロージャ（`even` / `odd` および非自己直接呼び出しのクロージャ束縛群）。
   - 相互循環データ（`a = 1 : b; b = 2 : a` の要素和走査）。
   - 計算式を含む相互サンクと評価回数（カウンタ効果を伴うサンクへの複数回 `Force` が 1 回のみ評価され結果をキャッシュすること）。
   - `Blackhole` 非循環および循環サンク（`x = Force(x) + 1`、および相互 `x = Force(y) + 1; y = Force(x) + 1`）について、`TrapMode::WasmTrap` のトラップおよび `TrapMode::StructuredError` の `__mimoid_last_error() == 3`（Wasm / ネイティブ双方）を検証する。
3. 既存契約維持と境界試験：`StrictCycleError` の計算循環が引き続きコンパイルエラーになること、`Blackhole` 非強制分岐が先行評価でハングまたは零除算しないこと、`make` / `adr-guard` / `--no-default-features` / `--features c-abi` が通ることを検証する。

## 不変条件と境界

| ID | 不変条件 | 確認観点 |
| --- | --- | --- |
| I1 | `MCOR` v1 および `LetRec` 未使用 v2 とのバイナリ互換性を保つ | v1 入力・既存 v2 テストが変更なしで通過し、`LetRec` は `version >= 2` かつ `FLAG_LETREC` 付きでのみ許可されること |
| I2 | `LetRec` は同一グループ内の全束縛を全右辺と本体から参照でき、重複名を許さない | 相互参照 `even`/`odd` や相互リストがコンパイル・実行でき、重複束縛は検証エラーになること |
| I3 | `CycleMode::StrictCycleError` の非コンストラクタ・非クロージャ循環はコンパイル時に拒否される | [ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md) 既存試験が未変更で通過すること |
| I4 | `CycleMode::Blackhole` の遅延サンクは `Force` まで評価されず、一度の評価結果をキャッシュして高々 1 回しか評価しない | 副作用計数サンクの 2 回 `Force` が 1 回評価になること、および未強制発散・零除算サンクが実行されないこと |
| I5 | 評価中の `TAG_THUNK` への再入 `Force` は自己参照・相互参照ともに `ERR_CYCLIC_THUNK = 3` で停止する | `WasmTrap` で異常終了し、`StructuredError` で構造化エラーコード `3` を返すこと（Wasm / ネイティブ双方） |
| I6 | `TAG_THUNK` と循環パッチセルが Perceus 解放および任意整数値と衝突しない | 整数 `4096` 等を `ValType::Unknown` 経由で `Force` してもクラッシュせず、非循環 `TAG_THUNK` 解放でダブルフリーやリークが起きないこと |
| I7 | `Cargo.toml` の `[dependencies]` は空のまま維持し、`--no-default-features` と `--features c-abi` がビルドできる | 全クレート構成テストと CLI / 埋め込みビルドが成功すること |

### 境界と既知条件の整理

| 境界条件 | 期待される振る舞い | 対応不変条件 |
| --- | --- | --- |
| `LetRec` の `bindings` が空ベクタ | 本体 `body` のみを降下してそのまま評価する | I2 |
| `LetRec` 内で非循環要素と循環要素が混在 | Tarjan SCC 分解により非循環要素を先に通常の `Let` / `LetThunk` として降下し、循環 SCC のみ `MakeImmortal` 付き事前確保を行う | I2, I4 |
| `StrictCycleError` の循環に `MakeCon` / `Closure` 以外が含まれる | `"unbound variable"` を含む `LowerError` を返す | I3 |
| `Blackhole` 非循環サンクが未到達分岐に置かれる | `strictify_thunks` で先行評価されず、到達時のみ評価される | I4 |
| 同一 `TAG_THUNK` へ複数回の `Force`、または評価中の再入 `Force` | 前者はキャッシュ済み `[ptr + 24]` を返し（必要時 `dup`）、後者は `ERR_CYCLIC_THUNK = 3` で停止する | I4, I5 |
| `Force` の引数に即値整数（例 `0`、`4096`、`1 << 50`）または非サンク `MakeCon` / `TAG_CLOSURE` が渡される | 範囲・タグ検査を通り、`val` をそのまま無変更で返す | I6 |

## 受け入れ基準

- A1：`docs/adr/0019-general-letrec-and-updatable-thunks.md` の不変条件 `I1`–`I7` を満たす単体・結合テスト（Wasm32 実行およびネイティブ実行を含む）がすべて成功する。
- A2：既存のテストスイート全体（[ADR 0008](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0018](0018-host-effects-metering-and-embed-abi.md) を含む）が回帰なく成功する。
- A3：`cargo test --no-default-features` および `cargo check --no-default-features --features c-abi` がエラーと警告なしで通過する。
