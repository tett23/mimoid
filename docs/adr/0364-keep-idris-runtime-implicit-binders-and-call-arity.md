# ADR 0364: Idris 2 の関数値と直接呼び出しのアリティをそろえる

Status: accepted-pending {"depends":["docs/adr/0357-run-pinned-popular-library-test-suites.md","docs/adr/0358-build-upstream-test-dependency-graphs.md"]}

## 文脈

Idris 2 では、ほかの関数に引数の一部を渡した関数値を返せる。
関数値へ残す引数の数は、ソースに書かれた数と、実行時に渡すと決まった数の両方に依存する。
本 ADR は、部分適用から直接呼び出しへ変換する段の契約を定める。

## 調査した事項

`docs/research/2026-12-26-popular-library-build-failures.md` の調査では、Idris 2 のオブジェクト生成が拒否された 18 件のうち、12 件の診断は引数の個数の不一致だった。
残りは未解決の関数 4 件と束縛されていない変数 2 件だった。
これらが同じ実装箇所で起きたかは未確定である。

`stefan-hoeck/idris2-sop` の固定版の `src` から `mimoid-idris2 Data/SOP.idr --emit mcor -o <出力>` を実行すると、公開インポートだけのファイルから 1,584 バイトの MCOR が生成された。
`Data/Lazy.idr Data/SOP/{Interfaces,NP,NS,POP,SOP,Utils}.idr` を先頭に加えると、`Data/SOP/Interfaces.idr:196:38` で `cs` の値を決定できず、終了コード 1 だった。
その節では、型で `{auto cs : p c ks}` と宣言した名前を左辺の `{cs}` で束縛し、`hmap` の実引数として読む。 [固定版の `hcpure`](https://github.com/stefan-hoeck/idris2-sop/blob/1e01b67a11857e9c9a0ea5fb2870bd915b5a223d/src/Data/SOP/Interfaces.idr#L189-L196)。

`frex-project/idris-frex` の `src/Data/Relation/Closure/Symmetric.idr` は、単体で `--emit mcor` に成功した。
同じファイルの `--emit obj --no-opt` は、`map = gmap id` から得た呼び出しで `gmap` の実引数が 2 個、仮引数が 3 個と報告した。
診断だけでは、暗黙引数の消去と戻り値の関数化のどちらに食い違いがあるかは分からない。 [`gmap` と `map` の定義](https://github.com/frex-project/idris-frex/blob/eca5f3d7391071c10deb34a236699cef529fb5f9/src/Data/Relation/Closure/Symmetric.idr#L19-L26)。

## 実装すること

関数の定義、直接呼び出しと関数値は、それぞれの lowering 経路で同じ実行時引数の並びを参照する。
実行時に渡す暗黙引数の判定、束縛、探索は `.wip/0336-pass-idris-implicit-arguments-at-run-time.md` の「値を渡す引数」と「節の左辺」で提案されている。
この提案が採択され実装された後は、その結果を使って引数の並びを得る。
本 ADR は、暗黙引数を渡す規則を新たに決めず、決まった引数の並びに従って部分適用を lower する。

関数の右辺が部分適用を返す場合は、残りの実行時引数をクロージャで受け取るか、そのクロージャと同じ振る舞いになるようにイータ展開する。
既に埋まった引数と評価順を保存し、実行時引数がすべてそろった箇所で直接呼び出しを作る。
ソース上は明示されていても、消去された引数はクロージャに残す数に含めない。
生成した定義と直接呼び出しの実引数の数が一致することを、MCOR の読み戻しまで検証する。

## 実装しないこと

実行時暗黙引数の探索と束縛の追加は、前述の未採択の提案で扱う。
[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) と [ADR 0062](0062-idris2-parameters-blocks-and-determining-parameters.md) の型解決規則、[ADR 0084](0084-idris2-implicit-records-and-infix-clause-definitions.md) のレコードの暗黙フィールド、[ADR 0323](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0323-lower-remaining-idris-forms.md) の構文ごとの範囲は、それぞれの ADR に従う。
SOP と Frex のパッケージ全体および他のオブジェクト生成失敗は、[依存グラフの ADR](0358-build-upstream-test-dependency-graphs.md) で取得した入力ごとに確認する。

## 不変条件

- I1: 部分適用で埋めた引数の値と順序は、得られた関数値を呼んだときにも保たれる。
- I2: 部分適用が残すのは実行時の仮引数だけで、生成した直接呼び出しには対応する仮引数の数だけの実引数がある。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 引数を一つも残さない呼び出し | 定義と同じ数の引数を直接渡す | I2 |
| `map = gmap id` 相当の、引数を一つ残す右辺 | 受け取った引数を既に束縛した引数に加え、元の関数へ渡す | I1, I2 |
| 残る実行時引数を二つにした右辺 | 元の順序で二つを渡す | I1, I2 |
| ソース上の途中の引数が多重度 `0` の部分適用 | 消去した引数の実行時スロットを作らない | I2 |

## 受けいれ条件

- A1: 部分適用の標本と飽和させた対照は、Idris 2 0.8.0 と同じ出力をネイティブと Wasm で返す。
- A2: 固定版 Frex の `Symmetric.idr` の直接入力と MCOR の読み戻しから、空でないオブジェクトを生成できる。

## テスト設計

`languages/idris2/tests/adr0364.rs` に `root_adr0364_i1_i2_a1_partial_application_arity` を置く。
固定版の `map = gmap id` の形に加え、引数が残らない場合と二つ残る場合を用意する。
引数の使用順と消去の有無を観測できる出力を参照処理系から採る。

[固定版テストの ADR](0357-run-pinned-popular-library-test-suites.md) の入力から `root_adr0364_a2_frex_symmetric_object` を実行する。
MCOR の読み戻しには共通 CLI の `mimoid compile <入力.mcor> --emit obj --no-opt -o <出力.o>` を使う。
SOP の `hcpure` は、前述の暗黙引数の提案の実装と本 ADR を合わせた後の統合標本とする。
その標本では `cs` に対する次の診断と、実行時引数の数を記録する。

## トレードオフ

実行時引数を確定した後に部分適用を組み立てると、暗黙引数の探索を繰り返さずに済む。
関数値の結果と直接呼び出しのアリティを確かめるため、MCOR の生成終了に加えて、読み戻しと実際の呼び出しも試験する。

## 参考文献

- [固定版 SOP の公開インポート](https://github.com/stefan-hoeck/idris2-sop/blob/1e01b67a11857e9c9a0ea5fb2870bd915b5a223d/src/Data/SOP.idr)。
- [固定版 Frex の `Symmetric.idr`](https://github.com/frex-project/idris-frex/blob/eca5f3d7391071c10deb34a236699cef529fb5f9/src/Data/Relation/Closure/Symmetric.idr)。
