# ADR 0147: コールグラフ上の may_throw 不動点解析と TryCatch 到達範囲に基づく例外チェック削減

Status: superseded-pending [{"part":"解析の初めの値を、`safepoints` で変えること","by":["docs/adr/0250-stop-haskell-computation-at-safepoints.md"],"kind":"supplement"}]

## 文脈

現在の `crates/mimoid-ir/src/mssa.rs:528` は、プログラム全体で例外が使われているかを単一の真偽値 `has_exceptions` で判定している。
そのため、プログラムのどこかに 1 箇所でも `Throw` または `TryCatch` が存在すると、すべての関数内で非 `TotalPure` な関数呼び出し、クロージャ適用、およびサンク強制の直後に例外アンワインド検査が挿入される。

`docs/research/2026-12-19-ir-architecture-and-hotspot-audit.md` が計測した `peghs_direct`（最適化あり、基準コミット `1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`）では、`Throw` が `649` 件、`TryCatch` が `1` 件であるにもかかわらず、`ExcCheck` が `45,060` 件発行されている。
これは全 `CondBr`（`54,019` 件）の `83.4%` に達し、基本ブロック数（`136,686` 個）と分岐圧を大幅に膨張させ、生存解析および CFG 簡約を阻害している。

さらに、現行判定は `Purity::PartialPure`（停止しない可能性やゼロ除算を表す）や `let_strict` 由来の `Purity::MutOrHostEffect`（[ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md) で解消予定）を「例外を投げ得る呼び出し」と同一視している。
本 ADR は、プログラム全体の `has_exceptions` フラグを廃止し、コールグラフ上の `may_throw` 不動点解析と `TryCatch` 到達範囲（およびトップレベル脱出経路）の解析によって、例外が実際に発生して捕捉または終了へ伝播し得る経路にのみ `ExcCheck` を発行する設計を定める。

## 調査した事項

### 1. グローバル `has_exceptions` と `emit_exc_unwind_check` の構造

`crates/mimoid-ir/src/mssa.rs:528` は `let has_exceptions = core.funcs.iter().any(|f| core_expr_has_exceptions(&f.body));` を計算する。
`core_expr_has_exceptions`（`mssa.rs:890-950`）は、任意の関数本体内に `CoreExpr::Throw(_)` または `CoreExpr::TryCatch { .. }` が 1 つでも含まれていれば `true` を返す。

この `has_exceptions` が `true` のとき、`emit_exc_unwind_check`（`mssa.rs:3062-3090`）は次の 3 箇所から呼ばれる。

- `CoreExpr::Force`（`mssa.rs:2515-2523`、`2521` 行目で無条件呼び出し）
- `CoreExpr::App`（`mssa.rs:2691-2708`、`2704` 行目で `b.fn_env.purity(func) != Some(Purity::TotalPure)` のとき呼び出し）
- `CoreExpr::CallClosure`（`mssa.rs:2735-2751`、`2749` 行目で無条件呼び出し）

`emit_exc_unwind_check` は 1 回の呼び出しごとに `SsaInst::ExcCheck`、`SsaTerm::CondBr`、例外時ブロック `exc_bb`、および正常継続ブロック `ok_bb` の 2 ブロックを生成する（`mssa.rs:3066-3090`）。
`exc_bb` は `b.catch_stack.last()` が存在すれば `catch_bb` へ分岐し、存在しなければ定数 `0` を返す `SsaTerm::Return` を発行する（`3079-3088` 行目）。

### 2. 例外発行の非対称性と保守性ギャップ

現行のローワリングには、過剰発行と同時に呼び出し種別間の非対称性が存在する。
`CoreExpr::Var` が 0 引数関数呼び出し（CAF やトップレベル定数評価）へ降格される `mssa.rs:2440-2447` には `emit_exc_unwind_check` が存在せず、0 引数関数が直接 `Throw` する経路は検査が抜ける構造になっている。
また、`CoreExpr::BuiltinCall`（`2709-2721` 行目）および `CoreExpr::Perform`（`HostCall` 降格、`2939-2972` 行目）も例外検査を行わない。

一方、バックエンドとランタイムでは `ExcThrow`（`aarch64.rs:6267-6273`、`x86_64.rs:6625-6630`、`wasm.rs:7326-7341`）が例外フラグ（`DATA_OFF_EXC_ACTIVE` または `exc_active_gl`）を `1` に設定し、`ExcTake` が `0` に戻す。
さらに、Wasm バックエンドの `crates/mimoid-wasm/src/wasm.rs:349-355` は `program_has_exceptions`（`mssa.rs:10852-10863`）で `ExcThrow`、`ExcCheck`、`ExcTake` の残存有無を検査し、例外用グローバル変数 `exc_active_gl` と `exc_val_gl` の生成を決めている。
ネイティブランタイムのサンク強制およびクロージャ適用補助関数（`aarch64.rs:2185,2234,2367,4296`、`x86_64.rs:2272,2318,2418,4521,4639`）も例外フラグを参照するため、不要な `ExcCheck` を根絶すると分岐数だけでなくプログラム全体の例外関連コードも削減できる。

### 3. `peghs_direct` における定量実測

`docs/research/2026-12-19-ir-architecture-and-hotspot-audit.md` の計測結果では、`peghs_direct` 最適化時において全 `CondBr` `54,019` 件のうち `ExcCheck` が `45,060` 件（`83.4%`）を占めた。
同プログラム内の静的 `Throw` は `649` 件、`TryCatch` は `1` 件のみであり、大半の関数と `PartialPure` 呼び出しが実際には例外経路へ到達しないにもかかわらず分岐が挿入されている（削減後の具体的な数値は未実装のため受けいれ条件で実測する）。

## 実装すること

### 1. コールグラフ上の `may_throw` 不動点解析

プログラム全体の `has_exceptions`（`mssa.rs:528`）を廃止し、`CoreProgram`（およびサンク昇格後の SSA コールグラフ）に対する関数単位の `may_throw` 不動点解析を導入する。

1. 式レベルの `may_throw` 判定規則:
   - `CoreExpr::Throw(_)` は即座に `may_throw = true` とする。
   - `CoreExpr::TryCatch { body, catch_var: _, handler }` は `body` 内の例外を捕捉するため、`TryCatch` 式自体が外へ投げるかは `may_throw(handler)`（および実行順で先に評価される非捕捉部分がある場合はその和）で決める。
   - `CoreExpr::App { func, args, .. }` および 0 引数 `CoreExpr::Var(func)` は、実引数の `may_throw` と `func_may_throw[func]` の論理和とする（未知関数または他モジュール公開記号は保守的に `true` とする）。
   - `CoreExpr::CallClosure { closure, args, .. }`（間接呼び出し）および `CoreExpr::Force(inner)`（サンク強制）は、クロージャ標的集合やサンク本体集合が解析で完全に特定でき、かつ全候補が `may_throw == false` であると証明できない限り、保守的に `may_throw = true` とする（ただし、サンクの既知 WHNF 式である構築子、リテラル、およびクロージャ生成や、非例外関数のみを指す閉包は `false` と判定できる）。
   - `CoreExpr::Perform`（`HostCall`）および `CoreExpr::BuiltinCall`（外部ホスト効果）は、ホスト効果メタデータまたは組み込み宣言で `may_throw = false` と明示証明されたものを除き、保守的に `may_throw = true` とする。
2. コールグラフ上の反復収束:
   - 関数間の直接呼び出しおよびサンク生成（`LetThunk` による `__mimoid_thunk_N` への昇格）の依存辺上で、逆後順（または強連結成分単位のワークリスト）により `func_may_throw` の最小不動点を計算する。
   - `Purity::PartialPure` や `Purity::MutOrHostEffect` のみでは `may_throw = true` とせず、`Throw` または保守的 `may_throw = true` 操作への到達可能性のみで判定する。

### 2. `TryCatch` 到達範囲と脱出経路に基づく `ExcCheck` 発行判定

ある呼び出しまたは強制地点 `site` に `emit_exc_unwind_check`（`ExcCheck` + `CondBr` + 2 ブロック）を発行するのは、次の二条件がともに成り立つときだけに限定する。

1. **例外発生可能性**: `site` における演算自体（直接 `Call`、0 引数 `Var` 呼び出し、`ApplyClosure`、`Force`、または `may_throw` な `HostCall` / `Builtin`）の `may_throw` が `true` である。
2. **捕捉または終了到達可能性**: `site` を含む関数が、動的に `TryCatch` の `body` の内側から到達可能である（`reaches_catch`）、またはプログラムのエントリーポイント（`main` および `is_pub` 関数）から到達可能であって、例外発生時に正常実行を継続せず即座にアンワインドして呼び出し元または終了処理へ例外状態を伝える必要がある（`reaches_exit`）。

この二条件を正確に適用するため、以下の規則を併せて実装する。

- **到達しない `Throw` および空振り `TryCatch` の除外**: `main` と公開 `is_pub` エントリーポイントのいずれからも呼び出されない死んだ関数や、定数畳み込みと DCE で消えた `Throw` は `may_throw` および捕捉到達集合に含めない。
  また、`TryCatch` の `body` が `may_throw == false` と証明された場合、その `TryCatch` の `catch_bb` と `ExcTake` を生成せず `body` のみを降格する。
- **関数本体の二重判定禁止**: `mssa.rs:2704` の `b.fn_env.purity(func) != Some(Purity::TotalPure)` を削除し、`exc_analysis.site_may_throw(...)` のみを参照する。
- **0 引数 `Var` 呼び出しとテール呼び出しの整合**: `mssa.rs:2440-2447` の 0 引数 `Call` が `may_throw == true` の場合は `emit_exc_unwind_check` を発行し、逆に `may_throw == false` の通常 `Call`、`Force`、および非例外証明済み `ApplyClosure` には一切発行しない。
  `TailCall` と `TailApplyClosure`（`b.catch_stack.is_empty()` 時のみ生成、`mssa.rs:998,1025`）は呼び出し元へそのまま末尾復帰して呼び出し元に例外検査を委ねるため、末尾位置自体には `ExcCheck` を増やさない。
- **到達不可 `ExcCheck` の後段清掃**: SSA 最適化（インライン展開や閉包簡約）後に不要になった `ExcCheck` や死んだ `catch_bb` を取り除く小規模クリーンアップを置き、`program_has_exceptions`（`mssa.rs:10852`）が実態と一致するようにする。

## 実装しないこと

- 現行の例外フラグ方式（`DATA_OFF_EXC_ACTIVE` / `exc_active_gl`）から DWARF ゼロコスト例外テーブルまたは `setjmp` / `longjmp` へのランタイム ABI 変更は行わない。
- ホスト側の FFI 関数個別の `may_throw` 契約の全面棚卸しは本 ADR では行わず、既存の非例外組み込み以外は保守的に `may_throw = true` として扱う（`CoreHostEffect` への属性追加は互換の既定値 `true` を用いる）。
- [ADR 0144](0144-separate-host-call-from-algebraic-effects.md) で扱う `HostCall` と代数的エフェクト `Perform` の構文分離自体は本 ADR に含めない（本 ADR は現行 `Perform` / `HostCall` の双方に同じ保守的 `may_throw` 規則を適用する）。

## 型とデータ構造

`crates/mimoid-ir/src/mssa.rs` にコールグラフ例外解析の結果を表す構造体を追加し、`CoreHostEffect`（`crates/mimoid-ir/src/mcore.rs:294`）へ例外有無メタデータを追加する。

```rust
/// プログラム全体の関数および捕捉範囲に対する例外解析結果
pub struct ExceptionAnalysis {
    /// 関数名 (または SymId) -> 未捕捉の例外を投げ得るか
    pub func_may_throw: BTreeMap<String, bool>,
    /// 関数名 -> TryCatch の body から推移的に呼び出され得るか
    pub reachable_from_try_catch: BTreeSet<String>,
    /// 関数名 -> プログラム入口 (main / is_pub) から到達可能か
    pub reachable_from_entry: BTreeSet<String>,
    /// プログラム内に到達可能な Throw または投げ得る外部効果が存在するか
    pub any_reachable_throw: bool,
}
```

`CoreHostEffect` には `#[serde(default = "default_true")] pub may_throw: bool` を追加し、既存 `.mcor` バイナリおよび未指定宣言に対して保守的な既定値 `true` を維持する。

## 不変条件

- `I1`: プログラム内に `Throw` が存在せず、かつ `may_throw == true` の外部ホスト呼び出しも存在しないとき、`SsaProgram` 全体に `ExcCheck` が 1 つも生成されず、`program_has_exceptions` が `false` を返す。
- `I2`: `Throw` を含む関数が存在しても、その関数および `may_throw == true` な間接呼出、サンク強制、または外部ホスト効果に推移的に到達しない純粋関数および `PartialPure` 関数の内部には `ExcCheck` が生成されない。
- `I3`: 直接または間接的に `Throw` を実行し `TryCatch` で捕捉される場合、途中の全フレームで後続命令を実行せずにアンワインドし、`TryCatch` の `handler` が例外値を受け取って正しい結果を返す。
- `I4`: `TryCatch` の外で未捕捉の `Throw` が実行された場合、途中の副作用命令や後続の通常処理を実行せずにエントリーポイントまでアンワインドし、既存の例外終了仕様どおりに異常終了する。
- `I5`: 標的が静的に不明な `ApplyClosure`、`Force`（未確定サンク）、および `may_throw == true` の外部 `HostCall` / `BuiltinCall` は、`may_throw = true` として扱われ、`TryCatch` 内または脱出経路上で例外を見落とさない。
- `I6`: `TryCatch` の `body` 全体が `may_throw == false` と証明されたとき、その `TryCatch` の例外ハンドラブロックは到達不能として除去され、通常の値評価と同一の結果を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 例外を使わない純粋再帰関数と `Throw` を持つ別関数が同居し、純粋関数側のみを呼ぶ `main` | 純粋関数側に `ExcCheck` が生成されず正常値を返す | I1, I2 |
| `PartialPure`（除算など）だが `Throw` に到達しない関数を呼ぶ式 | 呼び出し直後に `ExcCheck` が生成されない | I2 |
| `TryCatch` 内で深さ 3 の関数呼び出し（うち 1 つは 0 引数関数）を経由して `Throw` | 全フレームをアンワインドして `handler` が例外値を捕捉する | I3 |
| `TryCatch` なしで `f() ; print("after")` の `f` が `Throw` | `"after"` を出力せず異常終了する | I4 |
| `TryCatch` 内で未知の引数クロージャまたはサンクを評価し、実行時に `Throw` するクロージャを渡す | `ApplyClosure` / `Force` 後の `ExcCheck` で捕捉される | I3, I5 |
| `TryCatch { body: pure_add(1, 2), handler: ... }` | `catch_bb` と `ExcCheck` を生成せず `3` を返す | I1, I6 |
| 空のプログラム（`Throw` も `TryCatch` もなし） | `func_may_throw` がすべて `false` となり `ExcCheck = 0` になる | I1 |

## 受けいれ条件

- `A1`: `crates/mimoid-ir/src/mssa.rs:528` のグローバル `has_exceptions` 判定および `2704` 行目の `purity != TotalPure` による `ExcCheck` 発行が廃止され、コールグラフ上の `may_throw` 不動点解析と捕捉および出口到達解析に置き換わっている。
- `A2`: `ApplyClosure`、`Force`（未証明サンク）、および `may_throw` 属性未設定の外部 `HostCall` / `BuiltinCall` が保守的に `may_throw = true` として扱われ、0 引数 `Var` 呼び出しでも `may_throw == true` なら `ExcCheck` が欠落しない。
- `A3`: `I1` から `I6` を検証する自動テスト（`adr0147_i*`）および既存の例外、代数的エフェクト、および Haskell テストがすべて通過する。
- `A4`: `peghs_direct`（`PegHsEntryDirect.hs`）の `mSSA` において、`ExcCheck` 発行数（現行 `45,060` 件、全 `CondBr` の `83.4%`）および基本ブロック数（現行 `136,686` 個）の減少を計測し、`docs/benchmarks/` に記録する（具体的な削減幅は実装後に実測する）。

## テスト設計

テスト名は `dotfiles ADR 0124` に従って `adr0147_i<番号>_...` を付与し、`crates/mimoid-ir/tests/adr0147.rs` に配置する。

1. `adr0147_i1_dead_throw_or_no_throw_elides_all_exccheck`: 到達不能な関数にのみ `Throw` があるプログラムおよび `Throw` なしのプログラムを降格し、`SsaProgram` 全体の `ExcCheck` 数が `0` かつ `program_has_exceptions == false` であることを検証する。
2. `adr0147_i2_non_throwing_partial_pure_calls_omit_exccheck`: 別の到達可能関数に `Throw` がある状態で、独立した `PartialPure` 関数呼び出し連鎖の mSSA に `ExcCheck` が生成されないことを検証する。
3. `adr0147_i3_caught_throw_across_direct_and_zero_arity_calls`: `TryCatch` 内の通常 `Call` および 0 引数 `Var` 呼び出しから `Throw` した場合に、後続命令をスキップして `handler` が捕捉することを実行結果で検証する。
4. `adr0147_i4_uncaught_throw_aborts_before_trailing_side_effects`: `TryCatch` 外の関数呼び出し内で `Throw` したとき、呼び出し元の後続ホスト呼び出しや返却処理が実行されず例外終了することを検証する。
5. `adr0147_i5_conservative_indirect_force_and_hostcall`: 未知クロージャへの `ApplyClosure`、黒箱サンクへの `Force`、および `may_throw = true` の `HostCall` が `TryCatch` 内で実際に例外を投げた場合に正しく捕捉されることを検証する。
6. `adr0147_i6_non_throwing_trycatch_prunes_catch_block`: `body` が `may_throw == false` と証明される `TryCatch` において、`ExcTake` および `catch_bb` が除去され正常値が得られることを IR と実行結果で検証する。
7. 手動およびベンチマーク確認（`A4`）: `PegHsEntryDirect.hs` をコンパイルして `ExcCheck` 数、`CondBr` 数、総ブロック数、およびコンパイル時間と実行時間を計測前（`45,060 / 54,019`、`136,686` ブロック）と比較記録する。

## トレードオフ

### 利点

- `peghs_direct` のように `Throw` が極少数に限られる実アプリでは、非例外関数の `ExcCheck` と付随する 2 ブロック分岐が一掃され、CFG の縮小、レジスタ割り当てと生存解析の高速化、および命令キャッシュ効率の改善が見込める（削減幅は未実装のため `A4` で実測する）。
- 例外解析を `Purity` から切り離すことで、停止性だけが異なる `PartialPure` 関数や [ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md) の正格束縛が不当な分岐ペナルティを受けなくなる。

### リスクと緩和策

- 0 引数 `Var` 呼び出し、クロージャ、サンク強制、または外部ホスト呼び出しに対して誤って `may_throw = false` と判定すると、例外発生時にアンワインドせず正常処理へ突き抜ける重大な意味論バグになる。
  そのため、直接コードで全経路が非例外と証明できた場合を除き、間接呼び出し、サンク、および外部効果の既定値をすべて保守的に `may_throw = true` とし、境界テスト `I3` から `I5` で網羅検証する。
- 保守的 `may_throw = true` により、高階関数や未証明サンクを多用する関数では依然として一部の `ExcCheck` が残る可能性がある。
  これは、クロージャ標的解析やサンク本体伝播（[ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md) および [ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)）と組み合わせて段階的に精度を高めることで緩和する。

## 参考文献

- `docs/research/2026-12-19-ir-architecture-and-hotspot-audit.md`（2026-12-19 監査報告）
- `crates/mimoid-ir/src/mssa.rs`（`528`, `890-950`, `998-1035`, `2440-2447`, `2515-2523`, `2691-2751`, `2939-2972`, `3007-3090`, `10852-10863` 行）
- `crates/mimoid-ir/src/mcore.rs`（`10-15`, `294` 行）
- `crates/mimoid-wasm/src/wasm.rs`（`349-355` 行）
- `crates/mimoid-native/src/aarch64.rs`（`2185`, `2234`, `2367`, `4296`, `6267-6290` 行）
- `crates/mimoid-native/src/x86_64.rs`（`2272`, `2318`, `2418`, `4521`, `4639`, `6625-6645` 行）
- [ADR 0144](0144-separate-host-call-from-algebraic-effects.md)
- [ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md)
- [ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md)
- [ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)
- `dotfiles ADR 0124`（不変条件、受けいれ条件、およびテスト名の規則）
