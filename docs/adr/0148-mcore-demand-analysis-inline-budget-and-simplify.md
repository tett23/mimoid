# ADR 0148: `mCore` の需要解析、予算付きインライン展開、および `simplify_core` 拡張

Status: accepted-pending

## 文脈

`mCore` の最適化パイプラインは、本来コードを縮小し不要なサンクを減らす目的で動かしているにもかかわらず、実プログラムでコードサイズとサンク数および参照カウント命令を悪化させている。
`2026-12-19` の監査計測では、最適化有効化により `micro` で Wasm 出力が `2,818,612 B` から `3,273,288 B` へ `+16%`、AArch64 ネイティブ出力が `3,583,559 B` から `4,310,087 B` へ `+20%` に増え、`tail_calls_emitted` が `519` から `290` へ減少した。
同じ計測で `peghs_direct` では `inlined_calls` が `21,226` に達し、`mCore` の `LetRec` が `8,879` から `15,023` へ `+69%`、`Force` が `24,390` から `34,225` へ `+40%`、`mSSA` の `Drop` が `86,453` から `114,822` へ `+33%` へ増加した。

この逆効果の背景には、四つの構造的欠陥と一つの未実装スタブが存在する。
第一に、`inline_small_funcs` に呼び出し回数上限、呼び出し元サイズ上限、およびプログラム全体の膨張予算がなく、さらに 4 周の反復ごとに `func.body.clone()` で差分検査を行っている。
第二に、`simplify_core` が未使用の `LetThunk` と `LetRec` を削除せず、`Force(Force)`、`Force(Prim)`、および既知 WHNF 変数への `Force` を畳めない。
第三に、`strictify_thunks` が `CycleMode::Blackhole` を一切対象外としており、需要解析が不在であるうえ、補助関数 `unforce_var` に変数シャドーイングを壊す不具合がある。
第四に、`sink_conditional_thunks` がインライン展開前に一度しか動かず、展開後に露出した分岐へサンクを沈められない。
第五に、`specialize_typeclasses` が `dicts_eliminated = 0` の仮実装のまま全関数の本文を二重にクローンしている。

本 ADR は、`ADR 0124` と `ADR 0130` が定めた遅延意味論とボトム保存および非ボックス化構造の契約を守りながら、`mCore` の需要解析、予算付きインライン展開、`simplify_core`、サンク沈降、および `specialize_typeclasses` の処置を確定する。
なお、Haskell フロントエンドの `_hcon` `LetRec` 偽装と `let_strict` の `MutOrHostEffect` 汚染の除去は別 ADR（[ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md)）で扱い、代数的エフェクトの `HostCall` 分離は [ADR 0144](0144-separate-host-call-from-algebraic-effects.md) で扱う。

## 調査した事項

現行コードベース（`62d0330`）の `crates/mimoid-ir/src/mcore.rs` と `2026-12-19` の監査記録を照合し、以下の一次事実を確認した。

### `inline_small_funcs` と最適化ループの実装

`crates/mimoid-ir/src/mcore.rs:1094-1119` の `run_phase1_passes` 後半ループは、最大 4 周にわたり `inline_small_funcs` と `simplify_core` を交互に実行する。
同ループ内の `crates/mimoid-ir/src/mcore.rs:1100` は各関数について `let prev = func.body.clone();` を実行し、`crates/mimoid-ir/src/mcore.rs:1108` の `func.body != prev` で変更の有無を判定している。

展開本体の `crates/mimoid-ir/src/mcore.rs:7804-7953`（`inline_small_funcs`）は、展開候補のサイズ上限のみを `INLINE_DEFAULT_MAX_NODES = 32`、`INLINE_INLINABLE_MAX_NODES = 128`、`INLINE_ALWAYS_MAX_NODES = 256` として定義している（`crates/mimoid-ir/src/mcore.rs:7826-7828`）。
しかし、`crates/mimoid-ir/src/mcore.rs:7833-7859` と `7895-7951` には呼び出し箇所数（call-site 数）の集計、呼び出し元関数サイズの上限、およびプログラム全体のコード膨張予算がいずれも存在しない。
そのため、複数箇所から呼ばれる `LetThunk` や `LetRec` を含む関数が 4 周にわたり無制限に複製される。
なお、`micro` で `tail_calls_emitted` が `519` から `290` へ減った個別パスの寄与割合は、2026-12-19 監査時点の未確認事項である。

### `simplify_core` の未整理箇所

`crates/mimoid-ir/src/mcore.rs:9463-9481` の `CoreExpr::LetThunk` 分岐は、`scope.without_linear()` を使って値と本体を再帰簡約するだけであり、本体に現れない純粋な `LetThunk` を削除しない。
同様に `crates/mimoid-ir/src/mcore.rs:9482-9502` の `CoreExpr::LetRec` 分岐も `scope.without_linear()` で各束縛と本体を簡約するのみで、到達不能な束縛の削除や非循環単一束縛の展開を行わない。
同じ `CoreExpr::Let` 分岐（`crates/mimoid-ir/src/mcore.rs:9450-9452`）は `eff_purity == Purity::TotalPure && !occurs_in_expr(&name, &body)` のときのみ削除する。

さらに、`crates/mimoid-ir/src/mcore.rs:9681-9706` の `CoreExpr::Force` 分岐は、直下式が `MakeCon`、`IntLit`、`BoolLit`、`FloatLit`、`StrLit`、`UnitLit`、`Closure` のときだけ `Force` を外す。
同分岐の `crates/mimoid-ir/src/mcore.rs:9692-9703` は `CoreExpr::Var(v)` を `scope.ctors` と `scope.closures` に登録された変数だけで既知 WHNF と判定する。
そのため、`Force(Force(e))`、`Force(Prim { .. })`、`Force(BigIntLit { .. })`、`Force(HostOpaqueLit { .. })`、`Force(Erased)`、および直前に `Force` または純粋計算を束縛した `Let` 変数の `Force(Var(v))` が畳まれず、`peghs_direct` では `Force` が `34,225` 件残存した。

### `strictify_thunks`、`unforce_var`、および `sink_conditional_thunks`

`crates/mimoid-ir/src/mcore.rs:8287-8321` の `strictify_thunks` は、`crates/mimoid-ir/src/mcore.rs:8298` で `cycle_mode == CycleMode::StrictCycleError` を条件としており、`CycleMode::Blackhole`（`crates/mimoid-ir/src/mcore.rs:18-21`）をすべて素通りさせる。
Haskell フロントエンドが発行するサンクは `CycleMode::Blackhole` を用いるため、`micro` でも `peghs_direct` でも `thunks_strictified` は `0` であった。

加えて、同パスが呼び出す `crates/mimoid-ir/src/mcore.rs:8323-8331` の `unforce_var` は、`rewrite_bottom_up` で `Force(Var(n))` を無条件に `Var(n)` へ書き換えている。
`Let`、`LetThunk`、`LetRec`、`Join`、`Case` の分岐束縛、`Handle`、および `TryCatch` が同じ変数名 `target` を再束縛（シャドーイング）しても下降を止めないため、内側の別サンクに対する `Force` を誤って剥がす危険がある。

また、`crates/mimoid-ir/src/mcore.rs:995-1007` は `sink_conditional_thunks` を `inline_small_funcs` より前に一度だけ実行する。
`crates/mimoid-ir/src/mcore.rs:8054-8285` の `sink_single_thunk` は、`Let` を越えて沈降を試みる `crates/mimoid-ir/src/mcore.rs:8229` で毎回 `value.clone()` を実行し、`LetThunk`、`LetRec`、および `Join` を越える沈降に未対応である。
この結果、`thunks_sunk` は `micro` で `0`、`peghs_direct` で `3` にとどまった。

### `specialize_typeclasses` スタブ

`crates/mimoid-ir/src/mcore.rs:982-987` が最適化の先頭で呼ぶ `crates/mimoid-ir/src/mcore.rs:1227-1273`（`specialize_typeclasses`）は、関数名を `split('$')` で 3 分割して型クラスインスタンスを捜し（`:1232`）、`format!("{cname}__spec_Int")` を生成する仮実装（`:1256`）である。
また、変更対象がない関数も含めて `crates/mimoid-ir/src/mcore.rs:1265-1266` で `func.body.clone()` を 2 回実行する。
実測では `micro` と `peghs_direct` の双方で `dicts_eliminated = 0` であった。

## 実装すること

### 1. 予算付き `inline_small_funcs` と差分クローン廃止

`inline_small_funcs`（`crates/mimoid-ir/src/mcore.rs:7804-7953`）に次の 3 種類の予算を導入し、無制限展開を止める。
同時に `crates/mimoid-ir/src/mcore.rs:1100` の `let prev = func.body.clone();` と `:1108` の構造比較を廃止し、`SimplifyCtx` に `changed: bool` フラグを持たせて書き換え発生時のみ立てる。

1. **呼び出し回数上限**: プログラム全体で各候補関数の静的出現回数（`App` と直接的な `Closure` 参照の合算）を数え、出現回数 `1` 回の関数（単一使用）および `InlineHint::Always`（`ADR 0124 I1`）の関数はノード上限内であれば展開を許可し、出現回数 `2` 回以上の通常関数（`InlineHint::None` または `Inlinable`）は呼び出し回数上限（既定 `INLINE_MULTI_USE_MAX_CALLS = 8`）かつノード数に応じた重み上限（ノード数 `<= 16` は緩和、それ以上は `call_count * node_count <= INLINE_CALLSITE_COST_BUDGET`）を満たすものだけを候補とする。
2. **呼び出し元サイズ上限**: 呼び出し元の関数 `f` のノード数 `expr_node_count(&f.body)` が `INLINE_CALLER_MAX_NODES`（既定 `2048`）を超える場合、`InlineHint::Always` と単一使用関数を除き新規展開を抑止する。
3. **プログラム全体の膨張予算**: パス開始時の総 AST ノード数 `initial_total_nodes` から最大増加予算 `max_growth = (initial_total_nodes / 2).max(4096)` を算出し、各展開で加算する推定増分 `callee_nodes.saturating_sub(1)` が残余予算を超える時点で通常展開を打ち切る。

なお、展開時には既存の `propagate_tail_flag` を維持し、末尾呼び出し位置へ展開された本体の末尾フラグが失われないようにする。
また、`InlineHint::Never` を除外する契約（`ADR 0124 I2`）と、`InlineHint::Always`（256 ノード以下、非再帰）を優先展開する契約（`ADR 0124 I1`）は維持する。

### 2. `simplify_core` の死滅束縛除去と `Force` 畳み込み拡張

`simplify_core`（`crates/mimoid-ir/src/mcore.rs:9463-9502, 9681-9706`）を次のとおり拡張し、変更時は `ctx.changed = true` を記録する。

- **未使用 `LetThunk` の除去**: `CoreExpr::LetThunk` の値 `val` と本体 `body` を簡約した後、`infer_expr_purity(&val) <= Purity::PartialPure` かつ `!occurs_in_expr(&name, &body)` であれば `LetThunk` を削除して `body` を返し、`ctx.changed = true` とする。
  `LetThunk` は強制されるまで計算されないため、本体で参照されない純粋または `PartialPure` な遅延束縛の除去は停止性と例外意味論を変えない。
- **`LetRec` の死滅束縛除去と単一非再帰展開**: `CoreExpr::LetRec` の各束縛と本体を簡約した後、`body` から参照グラフ上で到達可能な束縛だけを残す（到達不能かつ `infer_expr_purity(&b.value) <= Purity::PartialPure` の束縛を削除する）。
  残余束縛が空なら `body` のみを返し、残余が 1 件かつ自己参照しない（`!occurs_in_expr(&b.name, &b.value)`）場合は `CoreExpr::LetThunk`（既に WHNF かつ純粋なら `CoreExpr::Let`）へ降格する。
- **`Force` 畳み込みの拡張**: `CoreExpr::Force(e)` において、簡約後の内側式 `inner` が `Force(x)` であれば外側の `Force` を外して `inner` を返し、`Prim { .. }`、`BigIntLit { .. }`、`HostOpaqueLit { .. }`、または `Erased` であれば `Force` を外して `inner` を返す。
  さらに `SimplifyScope` に `whnf_vars: Option<Rc<BitSet>>` を追加し、`Let` で束縛された既知 WHNF 式（`MakeCon`、リテラル類、`Closure`、`Prim`、`Force`、および `whnf_vars` からの別名コピー）を登録し（束縛名と再束縛時は `invalidate_var` で無効化）、`Force(Var(v))` が `whnf_vars` を指す場合は `Var(resolved)` へ簡約する。

### 3. `unforce_var` のシャドーイング修正

`unforce_var`（`crates/mimoid-ir/src/mcore.rs:8323-8331`）の `rewrite_bottom_up` による無条件書き換えを廃止し、レキシカルスコープを追跡する再帰関数へ置き換える。
具体的には、`Let` と `LetThunk` では `value` を先に書き換えたうえで `name == target` なら `body` への下降を打ち切り、`LetRec` ではいずれかの `b.name == target` なら束縛群と `body` の双方への下降を打ち切る。
同様に、`Join` の `body` で `params.contains(target)` の場合、`Case` の各 `alt.body` で `alt.bindings.contains(target)` の場合、`Handle` の `handler.body`（`params.contains(target)`）および `ret`（`ret_var == target`）の場合、さらに `TryCatch` の `handler`（`catch_var == target`）の場合に下降を打ち切る。
一方、`Closure { func, captures }` の `captures` は外側スコープの参照であるため変換を続ける。

### 4. `Blackhole` を含む需要解析とインライン後サンク沈降

`CycleMode::Blackhole` のサンクを安全に正格化するため、3 値の需要ドメイン `Demand` を持つ後ろ向き需要解析を導入し、`strictify_thunks` と `sink_conditional_thunks` をインライン展開後にも再実行する。

```mermaid
flowchart LR
    D["Demand::Strict (全経路で効果前に必ず Force)"] --> S["strictify_thunks\n!fv.contains(&name) かつ purity <= PartialPure\nLetThunk -> Let + スコープ安全 unforce_var"]
    L["Demand::Lazy (片分岐またはクロージャ内捕捉)"] --> K["sink_conditional_thunks\nIf / Case / 純粋 Let や LetThunk や Join 越しの沈降"]
    A["Demand::Absent (未使用)"] --> E["simplify_core\n純粋 LetThunk 除去"]
```

需要解析は `Demand::Absent < Demand::Lazy < Demand::Strict` の格子（join は最大値ではなく安全側合流 `join(Strict, Strict) = Strict`、片側のみ `Strict` の分岐合流は `Lazy`、`Absent` と `Strict` の分岐合流は `Lazy`）として定義する。
ある変数 `x` が式 `e` で `Demand::Strict` と判定されるのは、`e` が通常の実行を完了して値を返すあらゆる制御経路上で、いかなる観測可能副作用（`ReadOnlyEffect`、`MutOrHostEffect`、`Throw`、`Perform`）よりも前に必ず `x` が `Force` または厳格演算の引数として要求される場合だけである。
具体的には、`Force(Var(x))`、`Prim` 引数、`If` 条件式、および `Case` のスクルティニは `Strict` を要求し、`If` と `Case` の全分岐の共通積（`Strict` 同士のみ `Strict`、片方しか使わない場合は `Lazy`）で合流する。
`Closure` 捕捉、`LetThunk` の値式、および `Handle` 本体の内部は遅延または捕捉境界であるため、そこでの出現は最大でも `Lazy` にとどめる。
さらにプログラム全体で非再帰関数または純粋関数の厳格引数ビット集合 `strict_params` を後ろ向き不動点で求め、`App { func, args }` のうち `strict_params` に含まれ、かつ対象引数の評価前に副作用が挟まらない位置へ `Strict` を伝播する。

この需要解析に基づき、`strictify_thunks` は `CycleMode::StrictCycleError` と `CycleMode::Blackhole` の双方に対して、`!fv.contains(&name)` かつ `val_purity <= Purity::PartialPure` であり、`demand(name, body) == Demand::Strict` の場合（または `val_purity == Purity::TotalPure` で確実に停止する即値や小規模計算の場合）に限って `Let` へ正格化し、スコープ安全な `unforce_var` を適用して `stats.thunks_strictified += 1` を記録する。
自己参照する `Blackhole` サンク（`fv.contains(&name)`）、および `const 42 (error "boom")` や `take 5 [1..]` のように `demand == Lazy` または `Absent` の `PartialPure` 式は一切正格化せず、`ADR 0124 I4` と `ADR 0130 I3` のボトム保存意味論を守る。

次に、`sink_conditional_thunks` を `run_phase1_passes` 内のインライン展開ループ後（および最終 `simplify_core` 前）にも再実行する。
同時に `sink_single_thunk`（`crates/mimoid-ir/src/mcore.rs:8066-8285`）の `value.clone()`（`:8229`）を廃止し、`Result<CoreExpr, (CoreExpr, CoreExpr)>` のムーブ返却によって失敗時に元の `value` と `body` を無コピーで取り戻せるようにする。
さらに沈降可能な境界として、`Let` に加えて自由変数衝突がなく純粋（`<= Purity::PartialPure`）な `LetThunk`、`LetRec`、および `Join` の本体側（ただし `Join` 本体ではなく継続 `cont` 側へのみ 1 回出現し、`Join` 本体が束縛を参照しない場合）への沈降を追加する。

### 5. `specialize_typeclasses` スタブの廃止

`crates/mimoid-ir/src/mcore.rs:1227-1273` の `specialize_typeclasses` ならびにその専用補助関数群（`rewrite_method_calls`、`rewrite_constrained_calls`）および `crates/mimoid-ir/src/mcore.rs:982-987` の呼び出しを削除する。
型クラス辞書の特殊化は `$` 分割の文字列ヒューリスティクスではなく型情報付きの中間表現で行うべきであり、本 ADR 以降に専用の ADR を起案するまでは `OptimizationStats::dicts_eliminated` フィールド（`0` 固定）のみ互換性のため残す。

## 実装しないこと

- `CoreExpr` の `String` 変数表現の `SymId` 化および `mcore.rs` のモジュール分割（`ADR 0150` の範囲とする）。
- `languages/haskell/src/lower.rs` の `_hcon` `LetRec` 偽装と `let_strict` の `MutOrHostEffect` 刻印の除去（[ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md) の範囲とする）。
- `HostCall` と代数的エフェクト `Perform` の分離（[ADR 0144](0144-separate-host-call-from-algebraic-effects.md) の範囲とする）。
- 型情報に基づく本格的な型クラス辞書特殊化およびモノモーフィゼーションの新設。
- `CycleMode::Blackhole` の自己循環サンク（`fv.contains(&name)`）の正格化。

## 型とデータ構造

`crates/mimoid-ir/src/mcore.rs` の最適化コンテキスト、需要解析型、およびインライン予算設定を次のように定義する。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Demand {
    Absent,
    Lazy,
    Strict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineBudget {
    pub default_max_nodes: usize,     // 32
    pub inlinable_max_nodes: usize,   // 128
    pub always_max_nodes: usize,      // 256
    pub multi_use_max_calls: usize,   // 8
    pub callsite_cost_budget: usize,  // 128
    pub caller_max_nodes: usize,      // 2048
    pub max_program_growth_nodes: usize,
}
```

`SimplifyCtx` には `changed: bool` フィールドを追加し、`SimplifyScope` には `whnf_vars: Option<Rc<BitSet>>` フィールドを追加する。
`OptimizationStats`（`crates/mimoid-ir/src/mcore.rs:267-291`）の既存フィールド構成は維持する。

## 不変条件

- I1: `inline_small_funcs` 完了後の `CoreProgram` の総ノード数は、開始時の総ノード数に `max_program_growth_nodes` を加えた値を上回らず、`InlineHint::Never` の関数は一度も展開されない。
- I2: `simplify_core` が `CoreExpr` に構文変化を生じたとき必ず `ctx.changed` が `true` になり、変化がなければ `false` を保つ。
- I3: `simplify_core` が除去した `LetThunk` と `LetRec` 束縛はいずれも本体から到達不能かつ `Purity::PartialPure` 以下であり、`Force` を除去した対象は必ず WHNF 式（`Force` 結果、`Prim`、リテラル、`MakeCon`、`Closure`、または既知 WHNF 変数）である。
- I4: `unforce_var(target, expr)` は、内側の `Let`、`LetThunk`、`LetRec`、`Join`、`Case`、`Handle`、または `TryCatch` によって `target` が再束縛されたスコープ内の `Force(Var(target))` を書き換えない。
- I5: `Demand::Strict` に基づく `CycleMode::Blackhole` の `LetThunk` 正格化は、元の遅延プログラムで評価されない分岐や無視される引数に含まれる発散または例外（ボトム）を新たに発生させず、自己参照サンクを正格化しない。
- I6: `sink_conditional_thunks` は、`If` または `Case` の片方のみの分岐に出現し、かつ越える束縛と自由変数が衝突しない純粋 `LetThunk` を分岐の内側へ移動しても、評価される環境と自由変数の参照先を変えない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| ノード数 `30` で 20 箇所から呼ばれる `InlineHint::None` 関数と、`InlineHint::Never` 関数 | 予算上限または呼び出し回数上限により過剰展開されず、`Never` 関数は展開されない | I1 |
| 変更なし関数と未使用純粋 `LetThunk` だけを含む関数を `simplify_core` へ渡す | 変更なし関数は `ctx.changed == false`、未使用 `LetThunk` は除去され `ctx.changed == true` になる | I2, I3 |
| `Force(Force(Var("x")))` と `Force(Prim(Add, [Var("a"), IntLit(1)]))` と既知 WHNF 変数の `Force` | それぞれ `Force(Var("x"))`、`Prim(...)`、および `Var(...)` へ畳まれる | I3 |
| 外側の正格化対象 `x` の本体内に `letthunk x = undefined in force x` がある式 | 内側の `Force(Var("x"))` は保持される | I4 |
| `const 42 (error "boom")`、`take 5 [1..]`、自己参照 `Blackhole`、および全経路で `Force` される `Blackhole` | 前三者は正格化されず正常実行し、最後の例だけが `Let` へ変換される | I5 |
| `letthunk t = e in let x = 1 in if cond then force t else 0`（`t` は片分岐のみ使用） | `t` が `then_br` の内側へ移動し、`thunks_sunk` が増える | I6 |

## 受けいれ条件

- A1: `crates/mimoid-ir/src/mcore.rs` に予算付き `inline_small_funcs`、`ctx.changed` 追跡、死滅 `LetThunk`/`LetRec` 除去と拡張 `Force` 畳み込み、スコープ安全な `unforce_var`、需要解析付き `strictify_thunks`、インライン後 `sink_conditional_thunks` 再実行、および `specialize_typeclasses` 削除を実装する。
- A2: `I1` から `I6` を検証する単体および結合テスト（`adr0148_i1_*` から `adr0148_i6_*`）を追加し、既存の `ADR 0124` と `ADR 0130` テストを含む `cargo test --workspace` が全件通過する。
- A3: `micro.hs` と `PegHsEntryDirect.hs` を再計測し、最適化有効時の Wasm およびネイティブ出力サイズが `--no-opt` 比で増大せず、`thunks_strictified > 0`、`thunks_sunk` 増加、および `tail_calls_emitted` の非回帰をベンチマーク記録（`docs/benchmarks/`）へ残す。
- A4: 実装完了と同時に `docs/specifications.md` の `mCore` 最適化パス仕様を最新化する。

## テスト設計

`crates/mimoid-ir/tests/adr0148.rs`（または `mcore` 単体テストモジュール）を追加し、以下の識別子名で各不変条件と受けいれ条件を検証する。

- `adr0148_i1_inline_budget_caps_growth_and_preserves_never`: 多重呼び出し関数と大規模呼び出し元に対して `inline_small_funcs` が予算内で展開を停止し、`InlineHint::Always` の小関数と `InlineHint::Never` に対する `ADR 0124` 契約を維持することを検証する。
- `adr0148_i2_simplify_ctx_changed_matches_structural_diff`: 変更のない `CoreExpr` と変化する `CoreExpr` の双方で `ctx.changed` が構造変更の有無と完全一致することを検証する。
- `adr0148_i3_simplify_core_eliminates_dead_thunks_letrecs_and_folds_force`: 未使用の純粋 `LetThunk` と到達不能 `LetRec` 束縛が除去され、`Force(Force)`、`Force(Prim)`、`Force(BigIntLit)`、および既知 WHNF 変数への `Force` が畳まれることを検証する。
- `adr0148_i4_unforce_var_respects_lexical_shadowing`: `Let`、`LetThunk`、`LetRec`、`Join`、`Case`、`Handle`、および `TryCatch` で同名変数が再束縛された内側スコープの `Force(Var(target))` が除去されないことを検証する。
- `adr0148_i5_demand_strictify_handles_blackhole_without_breaking_bottom`: 全経路で強制される `Blackhole` サンクは `Let` へ変換されて `thunks_strictified > 0` となる一方、`const 42 (error "boom")`、無限リスト、`If` の片側強制、および自己循環 `Blackhole` は正格化されないことを Wasm とネイティブ実行で確認する。
- `adr0148_i6_sink_conditional_thunks_after_inline_and_across_bindings`: インライン展開後に露出した `If` / `Case` 分岐と純粋 `Let` / `LetThunk` / `Join` 越しにサンクが沈降し、`thunks_sunk` が増加することを検証する。
- `adr0148_a3_micro_and_peghs_no_bloat_and_tail_call_preserved`: `micro` と `peghs_direct` の最適化ビルドでコード膨張が解消され、`tail_calls_emitted` が低下しないことを確認する（結合ベンチマーク）。

## トレードオフ

インライン予算（呼び出し回数、呼び出し元サイズ、総増加上限）の導入は、大規模関数内で `InlineHint::None` の小関数が一部非展開のまま残る可能性を持つ。
しかし、現行の無制限展開では `micro` で `+16%` から `+20%`、`peghs_direct` で `LetRec +69%` と `Drop +33%` の膨張を招いて命令キャッシュと参照カウント負荷を悪化させているため、単一使用と `InlineHint::Always` を優先しつつ全体膨張を抑える方が実行性能とコンパイル時間の双方に有利である。

`CycleMode::Blackhole` に対する正格化では、投機的正格化（単一分岐のみ強制される `PartialPure` 式の先読み評価）を禁止して厳格な `Demand::Strict` のみを許可した。
もし投機的正格化を許すと `const 42 (error "boom")` のような遅延意味論（`ADR 0124 I4`）が壊れるため、保守的な需要格子を採り、片側分岐のみで使われるサンクは後段の `sink_conditional_thunks` で分岐内へ移動して実質的に正格化可能にする設計を選んだ。

`specialize_typeclasses` は不完全なまま残して `func.body.clone()` を二重実行するより、いったん削除して型付き IR 整備後の正式設計へ委ねる方が保守性とコンパイル時間の双方で合理的である。

## 参考文献

- [2026-12-19 IR監査報告](../research/2026-12-19-ir-architecture-and-hotspot-audit.md)
- [ADR 0124: Haskell の INLINE プラグマ対応と正格 let による過剰サンク化の解消](0124-haskell-inline-pragma-and-strict-let.md)
- [ADR 0130: 非ボックス和および非ボックスタプルのパターン照合におけるスクルティニ強制と非リフトフィールドのサンク化抑止](0130-force-unboxed-tuple-sum-scrutinees.md)
- [ADR 0144: HostCall の代数的エフェクトからの分離](0144-separate-host-call-from-algebraic-effects.md)
- [ADR 0146: Perceus 所有権の統合、再利用制約の解除、および _hcon 偽装の撤廃](0146-perceus-ownership-unification-reuse-and-remove-hcon.md)
- [ADR 0150: IR モジュール分割、共通解析マネージャ、およびフロントエンド AST 整理](0150-ir-module-decomposition-shared-analysis-and-frontend-ast.md)
- `crates/mimoid-ir/src/mcore.rs:18-21, 108-225, 267-291, 982-1007, 1094-1119, 1227-1273, 7804-7953, 8054-8331, 9440-9706`
