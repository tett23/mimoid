# ADR 0372: 固定した Dune ライブラリのモジュール所有元と別名を解決する

Status: accepted-pending {"depends":["docs/adr/0056-nested-modules-and-namespaces-in-language-frontends.md","docs/adr/0314-match-ocaml-arguments-by-label.md"]}

## 文脈

Dune のライブラリは、所属するコンパイル単位をライブラリの名前の下に公開できる。
たとえば、Dream のクライアントが使う `Dream_pure.Message` の本体は `src/pure/message.ml` にある。
[ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md) は、この対応をソースファイルの外から与える方法を別の決定に残した。

## 調査した事項

固定版 Dream の `src/pure/dune` は公開ライブラリ `dream-pure` の内部名を `dream_pure` とし、`wrapped` の既定値を使う。[^dream]
`src/server/dune` は `dream-pure` に依存し、`src/server/site_prefix.ml` は `Dream_pure.Message` を別名で参照する。
同じ固定版の `src/dune` には `(wrapped false)` もあるため、ライブラリごとの設定を区別する必要がある。

別の観測として、Dune 3.21.1 と固定した `ppx_expect` v0.17.3、`ppx_inline_test` v0.17.1 で `dune describe pp expect_fixture.ml` は成功した。
生成物だけを `mimoid-ocaml --emit mcor expanded.ml -o expanded.mcor` に渡すと、21 行目で `Ppx_expect_runtime.Current_file.set` のラベルが不明として終了コード 1 になった。
この観測はランタイム入力を伴わない試行であり、Dune のモジュールの包みが診断の原因かは未確認である。

## 実装すること

本 ADR は、[ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md) の「dune のライブラリの名前でモジュールを包むこと」を固定 Dune ライブラリについて実装対象に加える。

[ADR 0358](0358-build-upstream-test-dependency-graphs.md) の OCaml 準備工程は、選んだコンポーネントごとに、ソースの所属先、正規のコンパイル単位、依存側に公開するモジュールパス、所属コンポーネント内で使える別名を固定する。
この対応を依存グラフの入力として OCaml フロントエンドへ渡す。
Dune の有効設定と生成されるラッパーを根拠にし、ユーザーが定義したラッパーがある場合はその公開モジュールを使う。
所属先や別名を確定できない設定は、ライブラリの定義位置と参照先を付けて依存解決で止める。

フロントエンドは、複数の別名が指す単位を一度だけコンパイルし、値と型の記号を同じ正規の定義に解決する。
ライブラリ内部の別名は所属ライブラリの内側だけで使い、依存側には公開されたパスだけを渡す。
`wrapped false` では選択された公開単位をトップレベルで解決する。
公開パスの衝突や参照できない非公開単位は、ファイル順に依存せず診断する。

関数のラベルは [ADR 0314](https://github.com/tett23/mimoid/blob/8133d8a3e6f27074dc9f6cf55e86aae97a048322/docs/adr/0314-match-ocaml-arguments-by-label.md) の公開の名前の表を、別名の解決後に参照する。
[ADR 0367](0367-expand-pinned-ocaml-ppx-for-inline-tests.md) の生成ソースとランタイムの依存も同じ対応を通す。
[ADR 0369](0369-bridge-ocaml-expect-test-output-capture.md) の ABI と捕捉の契約は引き続きランタイム境界で検査する。

## 実装しないこと

Dune の全方言を独自に解釈すること、`wrapped (transition ...)` の互換別名、OCaml シグネチャの一般的な可視性検査は対象外とする。
対応は固定ソースと生成ソースの名前解決に限り、参照処理系のオブジェクトを対象ビルドへの入力にする方法は扱わない。

## 不変条件

- I1: 公開パスと内部別名が同じ単位を指すとき、値、型、トップレベル初期化の実体は一つである。
- I2: 非公開単位と内部別名は、依存する別コンポーネントから解決できない。
- I3: 別ライブラリの同じソース名はライブラリごとに分かれ、ラベルは解決した定義のものを使う。
- I4: 対応の不足または矛盾を持つグラフからは対象実行物を生成しない。
- I5: `wrapped false` の公開単位はトップレベル名で解決される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 包んだライブラリ二つにそれぞれ `message.ml` がある | 修飾した二つのパスで別の値を得る | I3 |
| 内部別名と公開パスで同じ関数を呼ぶ | ラベル付きの適用結果が同じで、初期化は一度だけ | I1, I3 |
| 外部から包んだ単位の非公開パスを使う | 出典付きの名前解決エラー | I2 |
| `wrapped false` のライブラリを依存させる | 公開単位をトップレベル名で解決する | I5 |
| 同じ公開パスを別の二単位が主張する | 入力順を変えても同じ依存解決エラー | I4 |

## 受けいれ条件

- A1: 同じ固定 Dune fixture を参照処理系と Mimoid でビルドし、共通の入力の名前解決、出力、初期化回数が一致する。固定グラフの欠落と衝突は Mimoid の準備工程で別途検査する。
- A2: 固定版 Dream の Dune 定義から、`dream.server` からの `Dream_pure.Message` が `dream-pure` に属する `src/pure/message.ml` と対応することを確かめる。

## テスト設計

`root_adr0372_a1_matches_dune_module_resolution` は、同名ファイルのある二つのライブラリ、`wrapped false` のライブラリ、両者を使う実行ファイルを固定する。
ソース内のラベル付き関数を内部別名と公開パスで呼び、入力順の変更、非公開パスの参照、グラフの公開パス衝突も検査する。
`root_adr0372_a2_resolves_pinned_dream_message` は、ライブラリの定義位置、所有元、公開パス、元ソースの対応を、プロジェクト全体のコンパイルと独立に確かめる。

## トレードオフ

Dune が決めた対応を入力にすると、同名のソースファイルを別のライブラリに置ける。
固定グラフを作る工程は、各ライブラリの有効設定と生成された名前を記録する必要がある。

## 参考文献

[^dream]: camlworks/dream `e701552727dfb7952cbfffae891ea1ad94726afc` の [純粋ライブラリ定義](https://github.com/camlworks/dream/blob/e701552727dfb7952cbfffae891ea1ad94726afc/src/pure/dune#L1-L8)、[サーバーの依存定義](https://github.com/camlworks/dream/blob/e701552727dfb7952cbfffae891ea1ad94726afc/src/server/dune#L1-L8)、[参照元](https://github.com/camlworks/dream/blob/e701552727dfb7952cbfffae891ea1ad94726afc/src/server/site_prefix.ml#L6-L8)、[包みを無効にした定義](https://github.com/camlworks/dream/blob/e701552727dfb7952cbfffae891ea1ad94726afc/src/dune#L1-L4)。
