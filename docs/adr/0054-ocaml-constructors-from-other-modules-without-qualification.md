# ADR 0054: OCaml のフロントエンドで、修飾も `open` も無い別のモジュールの構築子を、名前が一つに決まるときに解決する

Status: accepted-pending

## 文脈

[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) は、記号をモジュールで修飾し、修飾しない参照を、局所、同じモジュール、`import` と `open` で持ち込んだ名前、組み込みの名前の順に探す。
どこにも見つからない参照は、推測した記号を出さずにエラーにする。

OCaml では、修飾も `open` も無い別のモジュールの構築子を、期待する型から選べる（型による曖昧さの解消、type-directed disambiguation）。
たとえば、`Lib_ml.sum_tree (Node (Leaf 10, Leaf n))` の `Node` と `Leaf` は、`sum_tree` の引数の型が `Lib_ml.tree` なので、`Lib_ml` の構築子に決まる。
[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の解決の順にはこの段が無いので、この参照はエラーになる。

既存の OCaml の E2E のテスト（`languages/ocaml/tests/e2e.rs` の `MAIN_ML`、34 行）が、この書き方を使っている。
[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の不変条件 I8 は、既存の E2E のテストのプログラムが同じ出力を出すことを求める。
したがって、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) のとおりに OCaml を実装すると、I8 が成り立たない。

この ADR は、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の解決の順に、OCaml の構築子だけの段を足す。

## 調査した事項

[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の OCaml の実装の途中の版（ブランチ `impl/adr-0052-common` の `930e911`）で調べた。

- `MAIN_ML` と `LIB_ML` をまとめてコンパイルすると、`main_ml.ml:9:51: unresolved name `Leaf`` で止まる。
- `MAIN_ML` の `Node (Leaf 10, Leaf n)` を `Lib_ml.Node (Lib_ml.Leaf 10, Lib_ml.Leaf n)` に書き換えると、期待する出力 `15 22 83 57 199` を出す。
- この版の OCaml の下ろしは型を推論しない。構築子の参照からは、期待する型が分からない。

OCaml のコンパイラは、スコープに無い構築子の名前を使ったときに警告 40（`name-out-of-scope`）を出す（OCaml manual の警告の一覧）。

## 実装すること

[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の解決の順で、修飾しない構築子の参照が、組み込みの名前の段まで見つからなかったときに、次の段を足す。

- 全ての入力のモジュールの構築子のうち、同じ名前の構築子が一つだけあれば、その構築子に解決する。
- 二つ以上あれば、`<行>:<列>: ambiguous constructor `<名前>`` のエラーにし、候補のモジュールの完全な名前を、ソースの順ではなく名前の順に並べて添える。
- 一つも無ければ、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) のとおり `unresolved name` のエラーにする。

この段は、構築子を作る式と、パターンの構築子の両方に使う。
修飾しない関数や値の参照には使わない。

## 実装しないこと

- 型の推論による本当の曖昧さの解消はしない。型を推論するようになったら、新しい ADR でこの段を置き換える。
- 警告 40 に当たる警告は出さない。
- OCaml のほかの言語（Scala 3、F#、Idris 2、Koka）には足さない。
- レコードのフィールドの名前には使わない。

## 型とデータ構造

新しい型は足さない。
[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の `NameEnv` から、名前で構築子を引く関数を `languages/common` に足す。

```rust
impl NameEnv {
    /// 全てのモジュールから、名前が `name` の構築子の記号を、モジュールの名前の順に返す。
    pub fn constructors_named(&self, name: &str) -> Vec<(&ModulePath, &ExportedName)>;
}
```

## 不変条件

- `I1`: 修飾も `open` も無い構築子の参照で、全ての入力に同じ名前の構築子が一つだけあるときは、その構築子に解決する。
- `I2`: 同じ名前の構築子が二つ以上のモジュールにあるときは、`ambiguous constructor` と参照の行と列を含むエラーになる。
- `I3`: 局所、同じモジュール、`open` で持ち込んだ名前、組み込みの名前の段で見つかる構築子は、この段の前に解決され、結果は [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) と同じである。
- `I4`: 関数と値の参照の解決は、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) と同じである。
- `I5`: 解決の結果は、入口でない入力のファイルの順に依らない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `MAIN_ML` と `LIB_ML` | `15 22 83 57 199` | `I1` |
| 二つのモジュールが `Leaf` を定義し、三つ目が修飾せずに `Leaf` を使う | `ambiguous constructor` | `I2` |
| 二つのモジュールが `Leaf` を定義し、使う側が一方を `open` する | `open` した方の `Leaf` | `I3` |
| どのモジュールにも無い `Leaf` | `unresolved name` | `I1` |
| 修飾しない別のモジュールの関数 `sum_tree` | `unresolved name` | `I4` |
| 入口でない二つのファイルの順を入れ替える | 同じ結果 | `I5` |

## 受けいれ条件

- `A1`: OCaml の既存のテストが、テストのプログラムを変えずに全て通る（[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の I8）。
- `A2`: 境界の表の各行のテストが通る。

## テスト設計

`languages/ocaml/tests/` に、不変条件ごとのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0054_i1_unique_constructor_resolves_without_qualification` のように、ADR の番号と不変条件の番号で始める。
境界の表の行ごとに一つのテストを書く。
`A1` は既存の `ocaml_multi1_e2e` と `adr0051_i2_existing_e2e_sources_are_unchanged` で確かめる。

## トレードオフ

テストのプログラムの構築子を修飾する選択肢も考えた。
変更は小さいが、既存のテストのプログラムを変えるので [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の I8 に反し、OCaml の正しいプログラムを受け付けない作りが残る。
選んだライブラリにも同じ書き方があれば、そこでも止まる。

名前が一つに決まるときだけ解決する作りは、型を推論しなくても、OCaml の型による曖昧さの解消のうち、名前がぶつからない場合を受け付けられる。
名前がぶつかる場合は、推測せずにエラーにするので、誤った構築子を選ぶことはない。
代わりに、OCaml が型で選べる、ぶつかる名前のプログラムは、型の推論が入るまでエラーになる。

## 参考文献

- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- OCaml manual、「Batch compilation (ocamlc)」の警告の一覧の 40 `name-out-of-scope`（Constructor or label name used out of scope、4.01 から）。https://ocaml.org/manual/latest/comp.html（2026-12-14 に取得）
- tett23/mimoid のブランチ `impl/adr-0052-common` の `930e911`、`languages/ocaml/tests/e2e.rs`
