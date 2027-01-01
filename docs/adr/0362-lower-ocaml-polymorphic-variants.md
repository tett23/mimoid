# ADR 0362: OCaml の多相バリアントを構築し、ラベルで分岐する

Status: accepted-pending {"depends":["docs/adr/0357-run-pinned-popular-library-test-suites.md","docs/adr/0358-build-upstream-test-dependency-graphs.md"]}

## 文脈

多相バリアントは、通常のバリアントのように型宣言から構築子を取得せず、バッククォートに続くラベルを使う。
OCaml の人気ライブラリには、既定引数の値やパターンにこの形を使うものがある。
本 ADR は、ライブラリの定義と呼び出し元を別ファイルに置いた場合にも、値の構築と照合ができるようにする。

## 調査した事項

`docs/research/2026-12-26-popular-library-build-failures.md` の調査では、対象 1,966 ファイルのうち 357 ファイルの最初の MCOR 診断が、多相バリアントの非対応だった。
`c-cube/ocaml-containers` の固定版で `CCStringLabels.ml` を単独で渡すと `CCString` が未解決になった。
`src/core` から `mimoid-ocaml CCString.ml CCChar.ml CCFormat.ml CCStringLabels.ml --emit mcor -o <出力>` とすると、`CCString.ml:315:23` の `` ?(which = `All) `` が最初の診断になり、終了コード 1 だった。 [Containers の固定版](https://github.com/c-cube/ocaml-containers/blob/89c581be0fbc719d33f65cedf3f6c5794e098093/src/core/CCString.ml#L315)。

現行の `languages/ocaml/src/gate.rs` は、多相バリアントの式とパターンを非対応とする。
[ADR 0307](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0307-reject-unsupported-expressions-and-patterns.md) はこの形の lowering を範囲外にした。
[ADR 0311](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0311-share-ocaml-constructors-by-name.md) は型宣言に属する通常の構築子を扱う。
[ADR 0330](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0330-hold-ocaml-constructor-arguments-in-one-tuple.md) は通常の構築子と組の引数を扱う。
357 件で次に現れる診断と、拡張構文の対応範囲は未確定である。

## 実装すること

ラベルだけの式と、ラベルに一つのペイロードを渡す式を lower する。
ペイロードが組なら組を一つの値として保持する。
同じ形のパターンは、ラベルを照合した上でペイロードのパターンを適用する。
未知のラベルは通常の分岐順で後続のパターンへ渡す。

ラベルとペイロードの有無を、通常の構築子と衝突しない専用の識別子にする。
宣言元のモジュールで識別子を変えない。
別々の MCOR を結合する場合は、リンク時にも同じ識別子を同じラベルとして扱う。
通常の構築子の同一性と比較順は、既存の規則に従う。

既定引数の式にも同じ lowering を使う。
省略時には既定のラベルを呼び出し先へ渡し、明示時には指定された値を渡す。
受理範囲を式とパターンに限定し、型や比較を支えられない箇所では、位置付き診断で停止する。

## 実装しないこと

行多相の完全な型推論、ラベルの集合を制約する型宣言、コンパイラ間のバイナリ互換性は別の課題とする。
多相バリアントの汎用比較・ハッシュを最初の受けいれ条件に含めない。
他の構文拡張と Containers のテストスイート全体は、[依存グラフの ADR](0358-build-upstream-test-dependency-graphs.md) の結果から扱う範囲を決める。

## 不変条件

- I1: 別のモジュールで構築した値も、ラベル、ペイロードの有無とペイロード内のパターンが一致すれば、その分岐へ進む。
- I2: ラベルが異なる値と同名の通常の構築子は、その多相バリアントのパターンに一致しない。
- I3: ペイロード付きパターンは格納した値を一つ取り出し、組パターンならその値を分解する。
- I4: 多相バリアントを使う既定引数は、省略時と明示時のそれぞれで選ばれた値を関数へ渡す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `A.all` が返すラベル `All` を `B` の同名パターンで照合 | 一致する | I1 |
| 別ラベル、同名の通常の構築子を含むタグのテスト | 多相バリアントの分岐へ入らない | I2 |
| ラベル `Span` のペイロードが組 `(1, 2)` | 同じラベルのペイロードから `1` と `2` を取り出す | I1, I3 |
| 既定値がラベル `All` の関数を省略とラベル `Left` の明示で呼ぶ | `All` と `Left` の分岐をそれぞれ通る | I4 |

## 受けいれ条件

- A1: 境界表の OCaml ソースの標本が、参照処理系と同じ出力をネイティブと Wasm で返し、内部識別子の試験で通常の構築子との衝突がない。
- A2: 固定版 Containers の上記コマンドと入力順で、`CCString.ml:315:23` の多相バリアントが非対応の構文検査および lowering の診断を通過する。

## テスト設計

`languages/ocaml/tests/adr0362.rs` に `root_adr0362_i1_i2_i3_a1_variant_identity_and_payload` と `root_adr0362_i4_a1_default_variant_argument` を置く。
前者は別ファイルを直接コンパイルする試験と、出力した MCOR を共通 CLI の `mimoid link` でリンクする試験を持つ。
通常の構築子との衝突は、型が異なる OCaml ソースを無理に混ぜず、構築子の内部識別子のテストで確かめる。
後者は `` let choose ?(which = `All) () = match which with `All -> 1 | `Left -> 2 `` を標本にして、両方の呼び方の出力を記録する。
[固定版テストの ADR](0357-run-pinned-popular-library-test-suites.md) の入力から `root_adr0362_a2_containers_variant_gate` を実行し、次の診断が出た場合は別欄に記録する。

## トレードオフ

ラベルをプログラム内の識別子で管理すると、同一性を保証しながら既存の構築子表を使える。
OCaml のランタイム表現をそのまま持つ案は外部 ABI 接続には使えるが、この試験に必要なパターン照合を越える。

## 参考文献

- [固定版 Containers の `CCString.replace`](https://github.com/c-cube/ocaml-containers/blob/89c581be0fbc719d33f65cedf3f6c5794e098093/src/core/CCString.ml#L315-L323)。
- [調査時の OCaml の gate](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/languages/ocaml/src/gate.rs#L41-L67)。
