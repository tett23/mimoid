# ADR 0124: Haskell の INLINE プラグマ対応と正格 let による過剰サンク化の解消

Status: accepted-pending

## 文脈

[peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md) に基づき `mimoid` でコンパイルした `Emet` パーサーは、GHC `-O2` 比で 38 倍から 53 倍の実行時間を要する。プロファイル調査では、ワーカー CPU サンプルの 70.2%（7,201 サンプル中 5,055 サンプル）が `__mimoid_drop`、`__mimoid_alloc`、`__mimoid_force`、`__mimoid_free_cell`、`__mimoid_dup`、`_mimoid_dispatch`、`_mimoid_apply1` などのランタイム関数に集中していることが確認された。

この負荷の主因は、`mimoid` の Haskell フロントエンドと中間表現最適化が `INLINE` プラグマを無視し、非アトミックな引数や式をすべて `LetThunk` で遅延評価する設計にある。そのため、パーサーの中核関数（`evalBody#`、`chunkLookupRes#`、`memo`）がインライン展開されず、スカラー演算や `ST` モナド境界のたびにサンク確保、サンク強制、参照カウント（RC）更新が発生する。

本 ADR は、`INLINE` プラグマの解析と MCOR インライン展開の緩和、およびプリミティブ演算・非ボックス化型・正格注釈に対する `LetThunk` 回避の導入を定める。

## 調査した事項

現在の `mimoid` における `INLINE` プラグマ、`inline_small_funcs`、およびサンク化の実装は以下のとおりである。

`languages/haskell/src/program.rs:280-299` の `validate_strict_haskell2010` は、`{-# ... #-}` 形式のプラグマを走査して `LANGUAGE` プラグマのみを検査し、それ以外の `INLINE` や `INLINABLE` プラグマを読み飛ばす。また、`languages/haskell/lib/GHC/Exts.hs:226-227` の `inline` 関数は `inline x = x` という恒等関数として定義されている。

MCOR 側のインライン展開である `crates/mimoid-ir/src/mcore.rs:7759-7840` の `inline_small_funcs` は、展開候補を非再帰、引数が 1 つ以上、`f.purity <= Purity::PartialPure`、`expr_node_count(&f.body) <= 32`、かつ `!has_control_ops(&f.body)` を満たす関数に限定している。さらに、呼び出し側では `ps.len() == args.len()` の完全適用のみを展開対象とするため、パーサーの中核関数や部分適用を含むモナド合成は展開されない。

Haskell ローワリングの `languages/haskell/src/lower.rs:511-520` では、`is_atomic` が変数、リテラル、全フィールドがアトミックな `Closure` と `MakeCon` のみを真と判定する。その結果、`lower.rs:1025-1033` の `delay` と `lower.rs:1061-1079` の `call_known` は、`+#` や `and#` のような軽量なプリミティブ演算や非ボックス化型（`Int#`、`Word#`、`Word32#`）の引数まで `LetThunk`（`lower.rs:523-533` の `wrap`）で包む。なお、`lower.rs:2575-2617` は `let !x = e` の単一バンパターンに対して `let_strict`（`lower.rs:2621-2628`）を使うが、関数引数の位置にある正格式やプリミティブ演算には適用されない。

## 実装すること

1. **`INLINE` / `INLINABLE` プラグマおよび `GHC.Exts.inline` の伝達**:
   - `languages/haskell/src/program.rs` とパース・型推論段階（`infer.rs`）で `{-# INLINE <name> #-}`、`{-# INLINE [n] <name> #-}`、`{-# INLINABLE <name> #-}` を収集し、関数属性（`InlineHint::Always` / `InlineHint::Inlinable`）として保持する。
   - `FrontendFunc` および `CoreFunc` にインラインヒントを持たせ、`GHC.Exts.inline f` の呼び出し箇所にも強制展開ヒントを付与する。
2. **`inline_small_funcs` の展開条件の緩和**:
   - `crates/mimoid-ir/src/mcore.rs` の `inline_small_funcs` で、`InlineHint::Always` が付いた非再帰関数についてはノード数上限を 32 から拡大（既定 256 ノード程度、または展開予算内）し、`GHC.Exts.inline` が指定された呼び出しを優先展開する。
   - 部分適用や `Closure` 経由の呼び出しであっても、既知関数への適用が `inline` 後に飽和する場合は展開対象に含める。
3. **プリミティブ演算・非ボックス化型・正格注釈に対する `LetThunk` 回避**:
   - `languages/haskell/src/lower.rs` の `delay` および `call_known` / `call_value` で、式の型が非ボックス化プリミティブ型（`Int#`、`Word#`、`Word32#`、`State#`）である場合、または式が純粋なスカラー `PrimOp`（算術・ビット・比較演算）の適用である場合は、`LetThunk` ではなく `let_strict`（`CoreExpr::Let`）で束縛する。
   - 関数引数のパターンやデータ型フィールドに正格注釈（`!` / `BangPat`）がある場合も、`LetThunk` を生成せず呼び出し側または構築側で正格評価する。

## 実装しないこと

- 相互再帰関数の無条件展開や、展開後のコードサイズが無限に膨張する再帰展開。
- 一般の遅延評価セマンティクス（例外や無限データ構造を保持する通常のボックス化 `let` や関数引数）を破壊する無条件正格化。
- `NOINLINE` 指定関数の展開。

## 型とデータ構造

`crates/mimoid-ir/src/frontend_ir.rs` および `crates/mimoid-ir/src/mcore.rs` の関数定義にインラインヒントを追加する。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlineHint {
    #[default]
    None,
    Inlinable,
    Always,
    Never,
}
```

`FrontendFunc` および `CoreFunc` に `pub inline_hint: InlineHint` フィールドを追加し、フロントエンドの `INLINE` / `NOINLINE` プラグマおよび `GHC.Exts.inline` から伝播させる。

## 不変条件

- I1: `{-# INLINE f #-}` が指定された非再帰関数 `f`（ノード数が展開上限以下で `NOINLINE` でないもの）を呼び出す式を MCOR へコンパイルしたとき、最適化後の MCOR に `f` への `App` が残らない。
- I2: `{-# NOINLINE g #-}` が指定された関数 `g` は、ノード数が 32 以下であっても `inline_small_funcs` によって展開されない。
- I3: 非ボックス化型（`Int#`、`Word#`、`Word32#`）の式および純粋スカラー `PrimOp` 式を関数引数または `let` に渡したとき、ローワリング後の `FrontendExpr` にその式を包む `LetThunk` が生成されない。
- I4: 通常の遅延評価に依存する式（例: `const 42 (error "boom")` や無限リストの `take 5 [1..]`）は、正格化後も `error` を評価せず正常に終了する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `{-# INLINE add1 #-}` 付き関数（ノード数 40）の呼び出し | MCOR 最適化後に呼び出し元へ展開され `App` が消える | I1 |
| `{-# NOINLINE idSmall #-}` 付き 3 ノード関数の呼び出し | 最適化後も `App` が残る | I2 |
| `f (x +# 1#)` のローワリング結果 | 引数束縛に `LetThunk` が生成されず `Let` になる | I3 |
| `const 42 (error "boom")` の実行 | 例外を起こさず `42` を返す | I4 |
| 空モジュール（プラグマなし・引数なし） | 既存どおり正常にコンパイルされる | I1, I2, I3 |

## 受けいれ条件

- A1: `mimoid-hs` の全既存テストおよび Haskell 標準ライブラリテストがパスする。
- A2: `peg-hs` の `Emet` パーサーを `mimoid-hs --emit staticlib` でコンパイルし、4 KB 入力（`a275c32349f9fcf0.emet`）における `__mimoid_force` と `__mimoid_alloc` の合計サンプル比率または壁時計時間が変更前より有意に減少する。
- A3: `I1` から `I4` を検証する単体テストおよび結合テストが追加され、すべてパスする。

## テスト設計

各不変条件および受けいれ条件に対応するテストを `languages/haskell/tests/` と `crates/mimoid-ir/tests/` に追加する。

- `adr0124_i1_inline_pragma_expands_beyond_32_nodes`: ノード数 33 以上 256 以下の `{-# INLINE f #-}` 関数をコンパイルし、最適化後の `CoreProgram` に `f` の `App` が残らないことを検証する。
- `adr0124_i2_noinline_pragma_prevents_inlining`: `{-# NOINLINE g #-}` 付きの小さい関数が `inline_small_funcs` 後も呼び出しとして残ることを検証する。
- `adr0124_i3_unboxed_and_primop_avoid_let_thunk`: `Int#` 演算（`+#`、`and#`）とバンパターン引数のローワリング結果に `FrontendExpr::LetThunk` が含まれないことを検証する。
- `adr0124_i4_lazy_error_and_infinite_list_preserved`: `const 42 (error "boom")` と `take 5 [1..]` を実行し、既存の遅延意味論が壊れないことを検証する。
- `adr0124_a2_emet_parser_benchmark`: `Emet` パーサーの 4 KB 入力で、`parse` 段の経過時間と `__mimoid_force` / `__mimoid_alloc` 回数の減少を計測記録として確認する。

## トレードオフ

`INLINE` 展開上限の拡大は、展開先のコードサイズ増加とコンパイル時間増加を招く。そのため、上限値を無制限にせず設定可能なノード上限（既定 256）を設け、再帰関数と `NOINLINE` 関数を除外することでコード爆発を防ぐ。

また、非ボックス化型や純粋スカラー `PrimOp` の正格評価化は、Haskell の正格性規則（`Int#` などの unboxed 型は本質的に正格であり、ボトムを保持しない）と整合する。一方、通常のボックス化型への自動正格化は本 ADR の範囲外とし、誤った早期例外を防ぐ。

## 参考文献

- `languages/haskell/src/program.rs`（260-310 行）
- `languages/haskell/src/lower.rs`（511-533, 1025-1079, 2575-2637 行）
- `languages/haskell/lib/GHC/Exts.hs`（226-227 行）
- `crates/mimoid-ir/src/mcore.rs`（7759-7840 行）
- `peg-hs` `docs/research/2026-12-18-mimoid-parser-bottleneck.md`（優先度 1・2）
