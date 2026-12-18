# ADR 0130: 非ボックス和および非ボックスタプルのパターン照合におけるスクルティニ強制と非リフトフィールドのサンク化抑止

Status: accepted-pending

## 文脈

[ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md)（`e6ae7f7`）は、`peg-hs` パーサのコンパイル高速化を目的に、`State# s` 幽霊トークンの消去と非ボックスタプル（`_UTuple*`）および非ボックス和（`_USum*`）のローワリングを導入した。
しかし、`tett23/emet` の `.worktrees/impl-adr-0071-v2` において [ADR 0129](0129-reclaim-runst-and-closure-heap-in-mcor.md)（`9eecb7d89cf8123265b983f63cc13548e9079f64`）を取り込んだ `Emet.mcor` を実行したところ、`Peg__Runtime__Internal__lam5465` 内で `SIGSEGV (EXC_BAD_ACCESS at 0x5)` が発生した。

そのため、クラッシュの原因を特定し、非ボックスタプルと非ボックス和のパターン照合および構築における健全性を回復する必要がある。
本 ADR は、`Pat::Con` のスクルティニ（`case` 式の検査対象式）強制と、非リフト値（評価済みでサンクになり得ない値）のフィールドに対するサンク（`LetThunk` により遅延評価される未評価計算）生成抑止を定める。

## 調査した事項

`tett23/emet` の調査報告書 `docs/research/2026-12-18-mimoid-adr0125-unboxed-sum-thunk-bug.md` において、`mimoid` `9eecb7d89cf8123265b983f63cc13548e9079f64` および `ADR 0129` 直前の `c2967d2` を対象に原因を調査した。

その結果、クラッシュの直接原因は [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md)（`e6ae7f7`）で導入された `languages/haskell/src/lower.rs:2887-2889`（`Pat::Con`）におけるスクルティニ強制の省略であると確定した。
`Pat::Con` は、コンストラクタ名が `_UTuple` または `_USum` で始まる場合のみ `force(var(v))` を省略して `var(v)` をそのまま `case_expr` に渡す。
そのため、スクルティニが実行時タグ `TAG_THUNK`（`0x54484e4b`）を持つ未評価サンクのままパターン照合に到達すると、`LoadTag` が `TAG_THUNK` を読み出して期待タグと不一致になる。
不一致の分岐は `default: None` のフォールバック値である `BoxInt(0)`（`0x1`）を返し、後続の `lam3632`、`lam3664`、および `lam5465` へ `0x1` が伝播して `lam5465+1532` で `SIGSEGV (address=0x5)` に至る。

さらに、未評価サンクが生成される誘因として、`languages/haskell/src/lower.rs:1536-1551`（`build_unboxed_con`）と `languages/haskell/src/lower.rs:1308-1317`（`is_strict_scalar_or_unlifted`）の問題を確認した。
`build_unboxed_con` は非ボックスタプルと非ボックス和の構築時にすべてのフィールド式に対して `self.delay(f, &mut binds)` を呼び出す。
一方、`is_strict_scalar_or_unlifted` は `E::App`、`E::Prim`、および `E::Force` のみを厳格判定しており、`_UTuple*` や `_USum*` の `MakeCon` 式を厳格と判定しない。
したがって、ネストした非ボックス和や非ボックスタプル（たとえば `_USum3_0` の内側にある `_UTuple2`）が `LetThunk` に包まれ、未評価サンクとして親コンストラクタに格納されていた。

既存の回帰テスト `languages/haskell/tests/adr0125.rs:198-253`（`adr0125_i3_unboxed_tuple_and_sum_fusion`）は、インライン展開によって `_UTuple` と `_USum` 自体が消去される場合のみを検査しており、`NOINLINE` 関数やクロージャ経由でネストした非ボックス和や非ボックスタプルを受け渡す経路が未検査だった。

最小再現テスト（`newtype P a = P (Int -> (# (# Int, a #) | () | () #))` の `fmap` 結果を `{-# NOINLINE #-}` 関数越しに照合し期待値 `"16\n"` を得るプログラム）では、未修正の `9eecb7d` が Wasm32 と Native の双方で `"0\n"` を返して失敗した。
これに対し、`languages/haskell/src/lower.rs:2887` を `let scrut = force(var(v));` へ変更した最小再現テストは Wasm32 と AArch64 Native の双方で `"16\n"`（終了コード 0）を通過し、さらに `Force` 補完パッチを適用した `Emet.mcor` は全 1,337 入力をエラーなしで完走した（終了コード 0）。

## 実装すること

1. **`Pat::Con` における `_UTuple*` と `_USum*` の特例廃止**:
   - `languages/haskell/src/lower.rs:2887-2889` の `name.starts_with("_UTuple") || name.starts_with("_USum")` による分岐を削除し、すべての `Pat::Con` で `let scrut = force(var(v));` を使用する。
   - スクルティニが既知のコンストラクタ変数であることが最適化段階で判明する場合、その `Force` は `crates/mimoid-ir/src/mcore.rs:9681-9705` の `simplify_core` が除去するため、既知コンストラクタのパターン照合に実行時オーバーヘッドは残らない。
2. **非リフト値の `_UTuple*` と `_USum*` フィールド式に対するサンク化抑止**:
   - `languages/haskell/src/lower.rs:1536-1551`（`build_unboxed_con`）および `languages/haskell/src/lower.rs:1308-1317`（`is_strict_scalar_or_unlifted`）において、フィールド式自体が非リフト値の `_UTuple*` または `_USum*` を表す場合は `delay_strict` を適用して不要な `LetThunk` 生成を防ぐ。
   - 一方、`_UTuple*` や `_USum*` の内部に格納される持ち上げられた型（lifted type: 遅延評価されサンクになり得る型）のフィールド式に対しては、引き続き `delay` を用いて遅延評価を維持する。

## 実装しないこと

- `crates/mimoid-ir/src/mssa.rs` の `Case` 命令における `default: None` フォールバック生成規則の変更。
- `_UTuple*` や `_USum*` の内部にある持ち上げられた型のフィールド全体の正格化。
- 非ボックスタプルと非ボックス和の表現をヒープ上のコンストラクタからレジスタ多値呼び出し規約へ全面移行すること。

## 不変条件

- I1: 任意の非ボックスタプル（`_UTuple*`）または非ボックス和（`_USum*`）に対する `Pat::Con` パターン照合は、`TAG_THUNK` に包まれた値を受け取った場合でも `Force` により実体へ強制してからタグ判定を行い、期待される分岐の値を返す。
- I2: ネストした非ボックス和や非ボックスタプル（たとえば `_USum3_0` 内の `_UTuple2`）を `build_unboxed_con` で構築するとき、非リフト値である内側コンストラクタ式自体には `LetThunk` を生成せず正格束縛する。
- I3: 非ボックスタプルまたは非ボックス和が持ち上げられた型のフィールドを保持するとき、使用されない遅延フィールド（`undefined` を含む）は構築時および別のフィールドのみを使うパターン照合時に評価されない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空の非ボックスタプル `(# #)` を `NOINLINE` 関数経由で受け取り `case` 照合する | パターン照合が成功し後続の定数値を返す | I1 |
| 2 分岐の非ボックス和 `(# 16 \| () #)` をクロージャ越しに受け取り `case` 照合する | タグ判定が成功し `16` を返す | I1 |
| ネストした非ボックス和とタプル `(# (# a, b #) \| \| #)` を `NOINLINE` 関数とクロージャ経由で受け渡し `case` 照合する | 内側の `_UTuple2` が `TAG_THUNK` のまま誤分岐せず期待値 `"16\n"` を返す | I1, I2 |
| `(# undefined, 42 #)` を構築し第 2 要素のみを参照する | `undefined` を評価せず `42` を返す | I3 |
| `(# (# undefined, 42 #) \| \| #)` の第 2 要素のみを参照する | 外側と内側の非リフト構造は正格に構築されつつ遅延フィールド `undefined` は評価されず `42` を返す | I1, I2, I3 |

## 受けいれ条件

- A1: 最小再現テストを含む `I1` から `I3` のテストが、Wasm32 ターゲットと Native ターゲットの双方で通過する。
- A2: `tett23/emet` の `Emet.mcor` パリティ検証において、全 1,337 入力が `SIGSEGV` や異常終了なしに完走する。

## テスト設計

`languages/haskell/tests/` に `adr0130.rs` を追加し、以下の識別子名でテストを実装する。

- `adr0130_i1_force_unboxed_tuple_and_sum_scrutinee_via_noinline_and_closure`: `newtype P a = P (Int -> (# (# Int, a #) | () | () #))` の `fmap` 結果を `{-# NOINLINE #-}` 関数とクロージャ越しに照合する最小再現テスト、空タプル `(# #)` のテスト、および 2 分岐の非ボックス和 `(# 16 | () #)` のテストをコンパイルし、Wasm32 と Native の双方で期待値（`"16\n"` 等）を返すことを検証する。
- `adr0130_i2_build_unboxed_con_avoids_thunk_for_unlifted_nested_con`: ネストした `(# (# a, b #) | | #)` を構築する関数をローワリングした中間表現において、外側の `_USum3_0` のフィールドとして渡される内側の `_UTuple2` 式が `LetThunk`（`strict: false`）に包まれず正格束縛されることを検査する。
- `adr0130_i3_unboxed_tuple_preserves_laziness_of_lifted_fields`: `(# undefined, 42 #)` および `(# (# undefined, 42 #) | | #)` の第 2 要素のみを取り出すプログラムを実行し、Wasm32 と Native の双方で `42` を返すことを検証する。
- `adr0130_a2_emet_mcor_parity_all_inputs`: `tett23/emet` 側でパッチ適用後のコンパイラにより `Emet.mcor` を検証し、全 1,337 入力がエラーなしで完走することを確認する（結合検証）。

## トレードオフ

`Pat::Con` で常に `force(var(v))` を発行する方式は、未知関数やクロージャ越しに渡された値に対して実行時 `Force` 命令が 1 回入る可能性がある。
しかし、既知コンストラクタ変数の `Force` は `crates/mimoid-ir/src/mcore.rs:9681-9705` の `simplify_core` が除去するため、インライン化されたホットパスでは実行時コストが増えない。
一方、`_UTuple*` と `_USum*` の特例を残したまま構築側だけでサンク化を防ぐ案は、高階関数や部分適用など経由経路が増えたときに再び `TAG_THUNK` が到達する危険を残すため採用しない。

`build_unboxed_con` において非リフト値の `_UTuple*` と `_USum*` フィールド式のみを `delay_strict` 対象とし、持ち上げられた型のフィールドは `delay` のまま残す設計は、Haskell の非正格意味論を壊さずに不要なサンク確保だけを削減できる。
全フィールドを一律に `delay_strict` にする案は、`(# undefined, 42 #)` のような遅延フィールドを正格化して意味論を壊すため採用しない。

## 参考文献

- `tett23/emet` 調査報告書: `docs/research/2026-12-18-mimoid-adr0125-unboxed-sum-thunk-bug.md`
- [ADR 0125: State# 幽霊トークン消去と UnboxedTuples / UnboxedSums の非ボックス化](0125-unboxed-tuples-sums-and-state-token-elimination.md)
- [ADR 0129: MCOR の Perceus RC 漏れ、循環 MakeImmortal、および大アリティマスクによるヒープ残留の解消](0129-reclaim-runst-and-closure-heap-in-mcor.md)
- `languages/haskell/src/lower.rs:1308-1358, 1536-1551, 2881-2893`
- `crates/mimoid-ir/src/mcore.rs:9681-9705`
- `languages/haskell/tests/adr0125.rs:198-253`
