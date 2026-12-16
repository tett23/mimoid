# ADR 0078: Koka のデータ構築子判定関数（`is-<ctor>`）の自動生成

Status: accepted

## 文脈

Koka では、複数の構築子を持つ `type` を定義すると、それぞれの構築子 `Con` に対して値がその構築子で作られたかを判定する述語関数 `is-<小文字化名>`（`list` の `Nil` と `Cons` に対する `is-nil` と `is-cons`、`maybe` の `Nothing` と `Just` に対する `is-nothing` と `is-just` など）がコンパイラによって自動生成される。
この判定関数は標準ライブラリ `std/os/path.kk`（99 行の `p.parts.is-nil`）や `std/os/flags.kk`（44 行と 108 行と 252 行の `errs.is-nil`）でも使われており、`HeikoRibberink/koka-ui`（`hlib/ds/matrix.kk` 150 行の `.remove(is-nil)`）や `koka-community/reactives`（`reactives/reactives.kk` 426 行と 464 行の `is-just`）もソース内で明示定義せずに呼び出している。

しかし現在の mimoid の Koka フロントエンド（[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)）では、構築子が 1 つだけの型の名前付きフィールドに対する取り出し関数（`<型>/<フィールド>`）だけを生成し、複数構築子型の判定関数 `is-<ctor>` を生成しない。
そのため `matrix.kk`（150 行）では `is-nil` が ``unresolved name `is-nil` `` になり、標準ライブラリの `std/os/path` や `std/os/flags` を使うプログラムでも同様の未解決エラーになる。

この ADR では、アクセサ生成と同じ枠組みを使って複数構築子型の各構築子に判定関数 `is-<ctor>` を自動生成し、型検査と下ろしの両方へ組み込むことを定める。

## 調査した事項

`tett23/mimoid`（`e5d6d4e`）の Koka フロントエンドを調べた。
`languages/koka/src/lower.rs` の `declared_names`（202-208 行）と `top_defs`（3354-3370 行）は、`ctor_decls` から `single` が真（構築子が 1 つ）の構築子だけを選んで `DefKind::Accessor` を登録し、`lower_def`（1008-1028 行）で `case` 分岐による取り出し関数を生成している。
同様に `languages/koka/src/typeck.rs` の `accessors`（270-286 行）は `single` が真の構築子から `TopFn` を作り、`owner -> field` の型を付けている。
`languages/koka/lib/std/` 配下には手で定義された `fun is-nil` や `fun is-just` は存在せず、すべて自動生成に頼っていることを確かめた。

本家 koka-lang/koka（`6ae3355`）の `src/Kind/Infer.hs`（294-306 行）と `src/Common/Name.hs`（584-594 行）を調べた。
`synTester` は各構築子に対して `prependRaw "is-" (toVarName (unqualify conName))` という名前で 1 引数の関数を生成し、対象構築子に一致すれば `True`、ワイルドカード `_` なら `False` を返す `case` 式を作る。
`toVarName` は識別子の先頭にある大文字の連続を小文字に変換するため、`Nil` は `is-nil`、`Cons` は `is-cons`、`Nothing` は `is-nothing`、`Just` は `is-just`、`YieldContext` は `is-yieldContext` となる。

## 実装すること

### 対象構築子と名前の決定

`ctor_decls(root)` のうち複数構築子を持つ型に属する各構築子（`!c.single`）を対象とし、関数名 `is-<to_var_name(c.name)>` を生成する。
`to_var_name` は本家 `Common/Name.hs`（591-594 行）と同じく先頭から連続する英大文字を小文字化する。
同じモジュール内に同名の明示的な `fun`、`val`、`extern` がすでに定義されている場合は上書きを避けて生成を省く。
可視性は構築子と囲む型の公開性（`c.public && c.type_pub`）に一致させる。

### `declared_names`、`top_defs`、`typeck`、`lower` への組み込み

1. `languages/koka/src/lower.rs` に `DefKind::Tester { ctor: String }` を追加し、`declared_names` と `top_defs` にアリティ 1 の関数として登録する。
2. `languages/koka/src/typeck.rs` の `top_fns` は `DefKind::Tester` に対して `fun_ty(vec![ctor_result(&c)], Ty::con("bool"))` の宣言型を与える。
3. `lower_def` は `DefKind::Tester { ctor }` を受け取ると、`known_ctors` から `(csym, tag, arity)` を引き、引数がその構築子タグに一致すれば `BoolLit(true)`、それ以外では `BoolLit(false)` を返す 1 引数関数を生成する。
4. `lower_program` は `DefKind::Accessor` と同じく入力ファイル内のすべての `DefKind::Tester` を下ろし、標準ライブラリ側は既存の `compile_library` の要求駆動機構を通じて呼ばれた判定関数だけを下ろす。

## 実装しないこと

- 構築子が 1 つだけの `struct` または単一構築子 `type` への `is-<ctor>` 生成（単一構築子の判定は常に真であり、不要な関数生成を避ける）。
- `is-nil` 等を修飾名（`<型>/is-nil`）としても別名登録する拡張（Koka 本家の `synTester` も修飾しない `is-<ctor>` として生成している）。

## 不変条件

- `I1`: 組み込みと標準ライブラリ（`list` の `is-nil` と `is-cons`、`maybe` の `is-nothing` と `is-just`）およびユーザー定義の複数構築子 `type` の各構築子に対する `is-<ctor>` 判定関数が直接呼び出しとドット記法 `x.is-nil` の両方で正しい真偽値を返す。
- `I2`: `is-nil` のような判定関数を高階関数へ関数値（`.remove(is-nil)` や `.filter(is-just)`）として渡しても型検査と下ろしが正しく通る。
- `I3`: 非公開の `type` または非公開構築子から生成された `is-<ctor>` は他のモジュールから参照できない。
- `I4`: 同名の関数が同じモジュールに明示定義されている場合は既存の定義が優先される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `[].is-nil`、`[1].is-nil`、`is-just(Just(1))`、`is-nothing(Just(1))` を出力 | `True`、`False`、`True`、`False` が出力される | `I1` |
| `[[1], [], [2]].remove(is-nil).length` を出力 | `2` が出力される | `I2` |
| モジュール `a` の非公開 `type priv { A; B }` に対し別モジュール `main` から `is-a(v)` を呼ぶ | ``unresolved name `is-a` `` のコンパイルエラーになる | `I3` |
| モジュール内で `fun is-left(x : either<int, int>) : bool { False }` を定義し `is-left(Left(1))` を呼ぶ | 明示定義が優先され `False` が出力される | `I4` |

## 受けいれ条件

- `A1`: `languages/koka/tests/adr0078.rs` の各テスト（`I1` から `I4`）がネイティブと Wasm の両方を含め通る。
- `A2`: `languages/koka` の全テストと Clippy（`-D warnings`）がエラーなく通る。
- `A3`: `HeikoRibberink/koka-ui` を再実行し、`matrix.kk`（150 行）の `is-nil` 未解決エラーが解消されていることを確かめる。

## テスト設計

`languages/koka/tests/adr0078.rs` に、境界の表の各行に対応するテスト `adr0078_i1_...` から `adr0078_i4_...` を先に書き、失敗することを確かめてから実装する。
値を出力するテストは `assert_e2e_wasm_and_native` を使ってネイティブと Wasm の両方で検証する。

## トレードオフ

`std/core/types.kk` などの組み込みソースを書き換えて `is-nil` 等を手書きで足す案も考えられる。
しかし本家 Koka のソース（Apache License 2.0）を無用に変更するうえ、ユーザー定義の `type` や `std/core/order` や `std/core/either` には効かない。
既存の `DefKind::Accessor` と同じ仕組みに `DefKind::Tester` を並べる実装は 50 行程度で済み、標準ライブラリとユーザーコードの両方を一律に扱える。

## 参考文献

- [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)
- koka-lang/koka `6ae3355` の `src/Kind/Infer.hs`（294-306 行）と `src/Common/Name.hs`（584-594 行）
- 調べた版: tett23/mimoid `e5d6d4e` の `languages/koka/src/lower.rs`（202-208 行、1008-1028 行、3086-3135 行、3354-3370 行）と `languages/koka/src/typeck.rs`（270-286 行）
- 調べたライブラリ: `std/os/path.kk`（99 行）、`std/os/flags.kk`（44, 108, 252 行）、`HeikoRibberink/koka-ui`（`hlib/ds/matrix.kk:150`）、`koka-community/reactives`（`reactives/reactives.kk:426,464`）
