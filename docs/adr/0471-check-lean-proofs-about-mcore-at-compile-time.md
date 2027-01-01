# ADR 0471: mCore の関数についての Lean の証明を、コンパイル時に検査する

Status: superseded-pending [{"part":"「証明と命題は、一覧のファイルで関数に結び付ける」の、`Goal` を「命題に `Prog` と関数の名前を渡したもの」とすること","by":["docs/adr/0474-prove-statements-for-every-program-containing-the-functions.md"],"kind":"replace"},{"part":"「検査は、変わった関数だけについてコンパイル時に行う」の控えの鍵に、関数の番号を足すこと。命題のファイルで、外を読む書きかたを禁じること。`A6` を、番号がずれない変更に限ること","by":["docs/adr/0474-prove-statements-for-every-program-containing-the-functions.md"],"kind":"supplement"}]

## 文脈

golem の改ページの探索は、並列化や前の周の結果の使い回しのように、正しさをテストだけでは保証しにくい高速化を進めている。
golem はその正しさを Lean で証明しているが、証明の対象は Haskell のコードを人が写したモデルである。
モデルとコードの対応は、手で書いた対応表と、同じ入力での比較で確かめている。
したがって、コードだけが変わると、証明は古いモデルについて成り立ったままになる。

指示者は、この隙間を mimoid で塞ぐと決めた。
決定は次の四つである。

- 証明は mCore の上で検査する。Haskell のソースや、Lean から作ったコードの上では検査しない。
- mimoid のフロントエンドに Lean と TLA+ を足す。証明の側は opaque な型とし、コンパイル時に検査し、出力のバイナリには残さない。
- golem は、Emet が Haskell の import を完全に動かし、GHC より速くなった後に、Emet でビルドする。この ADR はその準備である。
- 「GHC より速い」は、まず実行速度を指す。できればビルド時間でも勝つ。

この ADR は、検査の対象、mCore の意味の定め方、信頼する部分、検査の時期、TLA+ の役目を決める。
golem は最初の利用者だが、仕組みは mCore を作る全ての言語に同じく働く。

この文書では、次の語を使う。

- 命題: 証明する性質を書いた Lean の `Prop`。
- モデル: 命題の中で使う、Lean で書いた全域関数。
- 意味の定義: mCore の式がどの値になるかを定めた、Lean の帰納的な関係。
- 意味なし: 意味の定義に、その式の結果を導く規則が無いこと。
- 検査器: Lean の証明の項が命題の証明であることを、Lean のカーネルとは別に確かめるプログラム。Lean の配布物には `leanchecker`、`con-leche`、`con-ron` がある。`leanexport` は、検査器に渡す宣言を書き出す。
- 控え: 前に検査に合格した記録。同じ検査を繰り返さないために使う。
- CAF: 引数の無い最上位の定義で、プログラムの中で一度だけ評価するもの。
- Emet: mimoid を使ってコンパイルする別の言語。Haskell のモジュールを取り込める。

## 調査した事項

調査は 2027-01-01 に、mimoid の main の [4df3f8e](https://github.com/tett23/mimoid/commit/4df3f8ee7fb61cd5ff4e1cd4473554c14ac92320) で行った。
対象は aarch64 の macOS である。
Lean は v4.36.0、TLC は 2.19 を使った。
計測のときの CPU の idle は 0% で、経過時間は空いた機械より長い。

### 今の mimoid

mCore の入力は `FrontendCoreModule` で、`mimoid-hs --emit mcor` が最適化の前の形を書き出す。
モジュールは静的にリンクした後で mCore の最適化に入り、mSSA を経て Wasm かネイティブになる。
Emet は `mimoid-hs` をライブラリとして使い、Haskell のモジュールを取り込む。

mCore の変数は型を持たない。
`Add`、`Sub`、`Mul` が 64 ビットで折り返すか、正確な整数として計算するかは、mCore の最適化の後に、mSSA の型推論と [`mssa/exact.rs`](https://github.com/tett23/mimoid/blob/4df3f8ee7fb61cd5ff4e1cd4473554c14ac92320/crates/mimoid-ir/src/mssa/exact.rs) が決める。
フロントエンドは、正確な演算の印として `x + 0`（`0` は `BigIntLit`）を書く。
[`raw_ints.rs`](https://github.com/tett23/mimoid/blob/4df3f8ee7fb61cd5ff4e1cd4473554c14ac92320/crates/mimoid-ir/src/mcore/raw_ints.rs) も二つを区別するが、最適化のための安全側の近似で、生成する計算は決めない。

mCore には、コンパイラが確かめずに使う注釈がある。
関数の引数と結果の型、`let` の純粋さ、`unique_params`、循環の扱いなどである。

今の `formal/` の検査は、証明の抜け道を調べない。
`scripts/ci/check-formal.sh` は `sorry`、`admit`、`sorryAx` の文字を探し、`lean` でファイルを読むだけである。
独自の公理は調べない。

### 試作: Haskell の関数と Lean のモデルの一致

次の関数について、Haskell から mCore、mCore から Lean のモデルとの一致まで、一通り証明できた。

```haskell
solve :: Int -> [Int] -> [Int]
solve _ [] = []
solve s (x : xs) = let t = s + x in t : solve t xs

movedBy :: Int -> [Int] -> [Int]
movedBy d ys = map (+ d) ys
```

証明した定理は四つである。

| 定理 | 内容 |
| --- | --- |
| `solve_ok` | mCore の `solve` は、有限のリストについて必ず終わり、モデルの `solve` と同じ列を返す |
| `map_ok` | mCore の `map` は、要素の関数の性質を引き継ぐ。ほかの証明で再利用できる |
| `movedBy_ok` | mCore の `movedBy` は、モデルの `map (· + d)` と同じ列を返す |
| `reuse_ok` | mCore の上で、`movedBy d (solve s xs)` と `solve (s + d) xs` は同じ列を表す |

使った公理は `propext`、`Classical.choice`、`Quot.sound` だけである。
`reuse_ok` は、前の計算の結果をずらして使い回してよいことを示すので、golem の高速化と同じ種類の命題である。

解釈器が実際の動作と合うことは、六組の入力で確かめた。
GHC、mimoid のネイティブ、Lean のモデル、Lean で書いた mCore の解釈器は、あふれ、空のリスト、`minBound` を含む六組の入力で、同じ 12 行を出力した。
定理が使う意味の定義と解釈器の一致は、まだ証明していない。

### 試作: コードの変更に対する証明の強さ

証明は、mCore が変わらない変更には強く、mCore の形が変わる変更には弱い。

| 変更 | 証明 |
| --- | --- |
| 無関係な関数を前に足す | そのまま通る |
| 変数の名前を変える | そのまま通る |
| `let` を使わない同じ意味の式に書き換える | 壊れる |
| 型を `Num a =>` に多相化する | 壊れる |
| `+` を `-` に変える（誤り） | 通らない。誤りを検出できる |

12 月 26 日の版と 1 月 1 日の版の `mimoid-hs` は、`solve` について同じ mCore を作った。

### 試作: 実際のモジュールの大きさ

golem の二つのモジュールを mCore に下ろした。

| モジュール | 下ろす時間 | 全体の関数 | 公開した関数から届く関数 | Lean の読み込み |
| --- | --- | --- | --- | --- |
| `NestedKagi.hs` | 8.3 秒 | 8,454 | 204 | 8.4 秒（CPU 2.1 秒） |
| `Hyphenation.hs` | 23.3 秒 | 18,549 | 343 | 試作の意味の定義に演算が足りず、失敗 |

改ページの本体の `golem-layout` は下ろしていない。
`Golem.Length` を含む組は、文字列の型の不一致で下ろせなかった。
拡張の指定の誤りか、フロントエンドの不具合かは未確認である。

### 試作: Lean の抜け道

Lean のファイルがエラーなく読めることは、証明が正しいことを意味しない。

| 抜け道 | `#print axioms` の表示 | 独立した検査器 |
| --- | --- | --- |
| `sorry` | `sorryAx` が出る | 調べていない |
| 独自の公理 | 公理の名前が出る | 調べていない |
| `native_decide` と `implemented_by` で `False` を証明する | 専用の公理が出る | 標準でない公理なので受理しない |
| `debug.skipKernelTC` で `False` を証明する | 公理なしと出る | `leanchecker`、`con-leche`、`con-ron` が拒否する |
| 証明のファイルのマクロで、命題の名前を `True` に読み替える | 調べていない | `con-leche` が受理する |
| `implemented_by`、`extern` で実行する関数だけを差し替える | 公理なしと出る | 対象外。証明の中身は正しい |

最後から二つ目は、検査器でも見つからない。
証明のファイルに `Goal.g0` を `True` に読み替えるマクロを書くと、`theorem Check.c0 : Goal.g0` は `True` の定理になる。
書き出した項を見ると、`Check.c0` の型は `Goal.g0` ではなく `True` だったので、型を比べれば見つかる。
マクロを使わず弱い命題を証明した場合は、型の不一致で Lean が止まった。

`con-leche` は、矛盾を受理しないことが Lean で証明されている検査器で、Lean の配布物に入っている [1][2]。
Lean のマニュアルも、`#print axioms` だけでは足りない場合に、別の検査器を使うことを勧めている [1]。

### 試作: 検査の時間

証明の検査は、小さなプログラムのビルドより長い。

| 処理 | 経過時間 | CPU 時間 |
| --- | --- | --- |
| `mimoid-hs` で小さなプログラムをビルド | 1.5 秒 | 測っていない |
| 意味の定義を読む（一度だけ） | 7.4 秒 | 測っていない |
| 補題と `solve` などの証明を読む | 2.1 秒 | 測っていない |
| `leanexport` で証明の項を書き出す | 2.1 秒 | 測っていない |
| `con-leche` で検査する | 13.8 秒 | 4.0 秒 |
| `con-ron` で検査する | 10.9 秒 | 3.2 秒 |

`con-leche` が調べた約 1,250 個の宣言の多くは、Lean の標準ライブラリと意味の定義である。

### 試作: TLA+

TLC の合格は、調べた大きさについてだけ成り立つ。
2 スレッドで合格し、3 スレッドで違反する仕様を作ると、TLC は 2 スレッドの設定では合格と報告した。

実行の記録を仕様と照らすと、誤った同期を見つけた。
Haskell のスレッドのプログラムに出入りを記録させ、その列が仕様の動作かを TLC に調べさせた。
`MVar` のロックがあるプログラムの記録は仕様に合い、ロックを外した記録は合わなかった。
記録を TLC で照らす方法は、分散プログラムでの先行研究がある [3]。

### 試作: 出力に残る名前

mCore に証明の項は現れないが、関数の名前は出力に残る場合がある。
実行ファイルの記号は 6 個で、`solve` の名前は無かった。
静的ライブラリには、局所の記号が 482 個残った。
Wasm には `Main__solve` という文字列が残った。

### 先行研究

Haskell のライブラリの証明には、hs-to-coq の先例がある [4]。
hs-to-coq は Haskell のソースを Coq の全域関数に訳し、`Int` は上限の無い整数に訳す。
この方法では、訳した関数と実行するコードの一致は、信頼する前提として残る。
mCore を検査する方法は、コンパイルする式そのものについて証明するので、この前提を要しない。

## 実装すること

### 検査の対象は、リンクの後、最適化の前の mCore とする

検査の対象は、リンクを終え、出力の種類に応じた書き換えも済ませ、mCore の最適化に入る直前の `FrontendCoreModule` とする。
今のコンパイラは、リンクの後に、出力の種類によって一部のエフェクトを取り除く。
そのため、`.mcor` のファイルを検査した結果は、そのファイルと同じ mCore をコンパイルする出力だけに当てはまる。
最適化の前と後には、次の違いがある。

| 対象 | 証明が保証する範囲 | 証明の保守 |
| --- | --- | --- |
| 最適化の前（採る） | 最適化、mSSA、コード生成は信頼する | フロントエンドの出力が変わったときだけ直す |
| mCore の最適化の後 | mSSA とコード生成は信頼する | 最適化を直すたびに、関係の無い証明も壊れうる |
| mSSA の後 | コード生成だけを信頼する | 証明が機械に近い形になり、人も AI も書きにくい |

最適化の前を採るのは、証明の保守を最適化の開発から切り離すためである。
mSSA の後まで下げても、自動 SIMD の誤りのようなコード生成の誤りは残る。

そのため、最適化から後の誤りは、この仕組みでは検出できない。
補いとして、Lean の解釈器が計算した結果と、最適化ありとなしの生成物の結果を、同じ入力で比べるテストを置く。
最適化ごとに入力と出力の一致を証明する方法は、別の ADR で扱う。

フロントエンドが作る式は、信頼する部分に入らない。
命題は変換の後の mCore について述べるので、変換が誤って命題に反する式を作れば、証明が通らない。
ただし、フロントエンドが式に付ける注釈は信頼する。
誤った注釈は、意味の定義には現れないまま、最適化やコード生成を誤らせうる。

### 意味の定義は、値を導く関係とする

mCore の意味は、「式が停止して値になる」ことを表す帰納的な関係 `Eval` で定める。
Lean の関数は基本として全域でなければならないので、停止しない計算をそのまま関数には書けない。
関係なら、停止しない計算は「値を導けない」と表せる。

mCore の性質は、次のように表す。
表の「段階」は、下の「三つの段階で実装する」で定める。

| mCore の性質 | Lean での表しかた |
| --- | --- |
| 遅延評価 | まだ評価していない値（サンク）を、環境と式の組とする。評価を求める式 `Force` の規則だけが中身を評価する |
| 共有 | 表さない。純粋な式では、何度評価しても値は同じである |
| 停止しない計算 | `Eval` が導けない |
| `Throw` と失敗 | 段階 1 では意味なし。段階 3 で、値と例外を分けた結果にする |
| 固定幅の整数 | `BitVec 64`。加減乗は `2^64` で折り返す |
| 正確な整数 | `Int`。印のある演算と `BigIntLit` だけが作る |
| 条件を仮定する式 `Assume` | 条件が成り立つときだけ意味を持つ。証明は条件も示さなければならない |
| エフェクト、可変参照、ホスト呼び出し | 段階 1 では意味なし |
| 表に無い式 | 意味なし |

意味なしの式を含む計算については、「停止して、この値を返す」という命題を証明できない。
したがって、停止も述べる命題なら、対応していない式は、誤った合格ではなく、証明の失敗になる。

命題の形は、停止と値の両方を述べる `Computes` と、「停止するなら、この値である」と述べる `PartiallyComputes` の二つに限る。
後の形は、停止しない関数でも、対応していない式を使う関数でも成り立つ。
mimoid は `Goal` の項の頭を見て形を決め、二つのどちらでもない命題は拒否する。
`PartiallyComputes` の報告には、「停止と、対応していない式が無いことは示していない」と書く。

`Eval` が導く値は一つに決まることを、Lean で証明する。
二つの値を導ける規則があると、実際の動作とは違うほうの値で `Computes` を証明できるからである。

テストのために、燃料（評価の段数の上限）を受け取る解釈器 `evalN` も置く。
解釈器が値を返せば `Eval` も同じ値を導くことを、Lean で証明する。
この二つの定理は、試作ではまだ証明していない。

### 整数の計算は、意味の定義とコンパイラで一致させる

折り返すか正確かの選択は、今は最適化の後に決まるので、最適化の前を検査する時点では分からない。
両者が食い違うと、証明は 64 ビットの折り返しについて成り立ち、プログラムは正確な整数を計算しうる。

そこで、選択をフロントエンドが決め、mCore の整数の演算に `IntKind` という印として持たせる。
意味の定義は、この印に従う。
印と、実際に来た値の種類が合わない計算は意味なしとする。
フロントエンドが印を付けていない演算は `Unresolved` とし、意味なしとする。

mCore の最適化は、演算を動かしても複製しても印を保つ。
最適化が新しく作る演算で種類が分からないものは `Unresolved` とする。
mSSA は今の方法で計算を選び、印のある演算で選択が印と違えば、mimoid の内部の誤りとしてビルドを止める。
印は生成するコードを変えない。
mcore-ir のバイナリ形式には、印があることを示すフラグを足す。

### 証明は、モジュールの外の opaque な表に置く

証明は、mCore の式ではなく、`FrontendCoreModule` とは別の表 `ProofTable` に置く。
表の一行は `Proof` という opaque な型で、外からは命題の名前と検査の結果だけを読める。
`Proof` は証明の項を持たず、作れるのは検査の処理だけである。
`FrontendExpr` には `Proof` を入れる変種を作らない。
このため、プログラムが証明を値として読むことは、型の上で書けない。

証明をモジュールの外に置くので、消去の処理は要らない。
mCore の最適化に渡すのは `FrontendCoreModule` だけで、`ProofTable` は検査が終わった時点で捨てる。

消し忘れは、二つの検査で見つける。
一つ目は、証明を渡した場合と渡さない場合の出力が、バイト単位で同じことである。
二つ目は、出力の記号、文字列、デバッグ情報に、命題、証明、Lean のモジュールの名前が無いことである。
名前を消すだけの `strip` は、証明の計算が残っていても通るので、検査の代わりにしない。

### 証明と命題は、一覧のファイルで関数に結び付ける

証明は、一覧のファイル `proofs.tsv` で関数に結び付ける。
Haskell のソースに注釈を書かないので、GHC でのビルドは変わらない。
ほかの言語のフロントエンドと Emet も、同じ形の一覧を使う。

一覧の関数は、リンクした後の mCore の名前で書く。
たとえば Haskell の `Main` の `solve` は `Main__solve` である。
言語ごとの名前の変換を一覧に持ち込まないためである。
名前は `mimoid-proof names` で調べられる。

検査は、次の順で進める。

1. 一覧の全ての関数から届く mCore を、一つの Lean の項 `Prog` として書き出す。変数は関数の中の番号に直し、関数は名前で指す。
2. 命題のファイルと `Prog` だけを読み込み、行ごとに証明する命題 `Goal` を作る。`Goal` は、命題に `Prog` と、一覧に書いた順の関数の名前を渡したものである。
3. `Goal` から届く全ての宣言を書き出して保存する。証明のファイルはまだ読まない。
4. 別のプロセスで証明のファイルを読み込み、行ごとに `theorem Check : Goal := <証明>` を作る。
5. `Check` から届く宣言を書き出し、検査器に渡す。
6. 書き出した宣言で、次の三つを調べる。`Check` の型が `Goal` そのものであること、`Goal` から届く宣言が 3 で保存したものと全て同じであること、使った公理が許したものだけであること。

命題のファイルは人が読んで確かめる部分なので、証明のファイルと分ける。
命題のファイルが証明のファイルを読み込んでいれば、エラーにする。

一覧にある関数が無い場合も、エラーにする。
関数の名前を変えたときに、証明が黙って外れることを防ぐためである。

一覧の行を消したことは、コンパイラには分からない。
そこで、証明を必ず要する関数を `require` の行に書けるようにし、証明の行が無ければ失敗とする。
`require` の行も消した場合と、`--proofs` を付け忘れた場合は、この仕組みでは検出できない。
CI の呼び出しを固定し、一覧の変更を PR で読んで補う。

### 人か AI が書く部分と、自動で済む部分を分ける

一致の証明は、型だけからは作れない。
自動で作れる範囲と、書く必要がある範囲は次のとおりである。

| 部分 | 作る人 |
| --- | --- |
| mCore を表す Lean の項、`Goal`、`Check` | mimoid |
| 一本道の評価（変数、`let`、`Force`、分岐の選択） | 付属の tactic `mcore` |
| リスト、`Maybe`、組、`map` や `foldr` などの補題 | mimoid の付属ライブラリ。一度だけ書く |
| 再帰の帰納法の仮定、ループの不変条件、データ構造の不変条件 | 人か AI |
| モデルの性質（使い回しの正しさなど） | 人か AI |
| 命題とモデル | 人か AI が書き、メンテナーが読む |

AI が書いた証明の正しさは、検査器が調べるので信頼しなくてよい。
AI が書いた命題は、検査器では正しさを確かめられないので、メンテナーが読む。

### 検査は Lean の配布物に任せ、mimoid に検査器を作らない

証明の検査は、Lean のカーネルと、配布物の `con-leche` で行う。
mimoid に検査器を作る案は採らない。
Lean の型理論の検査器は、それ自体が誤りうる大きな部品であり、独立した検査器は既に複数ある。

許す公理は `propext`、`Classical.choice`、`Quot.sound` だけとする。
公理の一覧は、`#print axioms` ではなく、書き出した宣言から数える。
`sorry`、独自の公理、`native_decide` は、ここで全て止まる。

`implemented_by` と `extern` は、証明の正しさには影響しない。
この方針では Lean のコードを出力に入れないので、差し替えた関数がプログラムで動くこともない。
ただし、テストで動かすモデルと解釈器は差し替えの影響を受けるので、付属ライブラリと命題のファイルでは使用を禁じる。
`unsafe` と `partial` も、この二つでは禁じる。

Lean は、証明の検査だけに使う外部の道具とする。
mimoid は Lean の構文を解析せず、Lean のコードから実行コードも作らない。
証明を使わないビルドは、Lean を必要としない。

Lean のファイルを読むと、その中のマクロが任意のコードを実行する。
この中身は、ビルドスクリプトと同じく信頼する。
手順 6 の比較は、命題を読み替える誤りや細工を見つけるが、同じ利用者の権限でファイルを書き換える悪意のコードは防げない。
そのため、信頼しないリポジトリの `proofs.tsv` は渡さない。

### 信頼する部分を、報告と仕様書に書く

検査に合格しても、次の部分は正しいと仮定している。

- 命題とモデルが、望む性質を表していること。
- 意味の定義が、mimoid の実行と合っていること。
- mCore を Lean の項に書き出す部分。
- フロントエンドが付ける注釈（型、純粋さ、`unique_params`、循環の扱い）。
- mCore の最適化、mSSA、コード生成、ランタイム。
- `con-leche`、`leanexport`、OS、ハードウェア。

検査が検出できない誤りも、仕様書に書く。

| 検出できないもの | 補い |
| --- | --- |
| 命題に書いていない性質の誤り（余分な評価、メモリ、速さ） | 性能の予算と、従来のテスト |
| 命題の前提を満たさない入力での誤り | 呼ぶ側の命題で、前提を満たすことを示す |
| 証明の無い関数の誤り | 証明を必ず要する関数を `require` に書く |
| フロントエンドの注釈の誤り | `unique_params` は既存の検査（[ADR 0091](0091-mcore-ir-records-erasure-and-uniqueness.md)）。ほかは解釈器との比較テスト |
| 最適化から後の誤り | 解釈器との比較テスト |
| GHC と mimoid の意味の違い | GHC の出力との比較テスト |

### 検査は、変わった関数だけについてコンパイル時に行う

検査の時期には、三つの案がある。

| 案 | ふだんのビルド | 誤りに気付く時点 |
| --- | --- | --- |
| 毎回、全部を検査する | 証明の数に比例して遅くなる | ビルド時 |
| 変わった関数だけを検査する（採る） | 変わらなければ鍵の比較だけ | ビルド時 |
| CI とリリースのビルドだけで検査する | 増えない | push の後 |

既定は、変わった関数だけを検査する `changed` とする。
指示者の決めた「コンパイル時検査」を守り、証明に関わらない編集ではビルド時間をほとんど増やさないためである。
CI の main のビルドとリリースのビルドでは、控えを使わない `full` で全部を検査する。
急ぐビルドのために `off` も置くが、検査していない定理の数を必ず警告に出す。

合格の控えの鍵は、次の全てから作る SHA-256 の値とする。

- 一覧の行の全ての欄と、そこから作った `Goal`
- 対象の関数から届く全ての関数の、番号を付け直した mCore と、その注釈と、整数の計算の印
- 届く関数が使うコンストラクタ、組み込み関数、CAF の宣言
- 意味の定義、命題のファイル、証明のファイルと、それらが読み込む `.lean` のファイル
- Lean、`leanexport`、検査器、`mimoid-proof` の版と、許す公理の一覧

控えは、`proofs.tsv` と同じ場所の `.mimoid-proofs/` に置き、コミットしない。
鍵が同じときだけ、前の合格を使う。
失敗の結果は控えない。
mCore が変わらないコメントや変数名の変更では、鍵も変わらない。

鍵の計算と検査は、コード生成と並行に進める。
検査が失敗したら、出力のファイルを置かずに終わる。

### TLA+ は、仕様の検査と、実行の記録との照合に使う

TLA+ の使いかたには、三つの案がある。

| 案 | 得るもの | 判断 |
| --- | --- | --- |
| TLA+ をコンパイルする | 仕様は非決定的で、実行する順序もデータ構造も決まらない。実行コードにならない | 採らない |
| ビルドを止める検査にする | 仕様が、指定した大きさで性質を守ること | 採る |
| 実行の記録を仕様と照らす | 実際の実行が、仕様の動作の一つであること | テストで採る |

仕様の検査だけでは、コードが仕様に従うことは分からない。
記録の照合だけでは、記録しなかった順序の誤りは分からない。
そこで二つを組み合わせ、それでも証明ではないことを報告に書く。

仕様は `proofs.tsv` に `tla` の行で書き、`changed` と `full` の規則に従って TLC で検査する。
鍵は、仕様と、仕様が読み込む全ての `.tla`、設定、TLC の版から作る。
報告には「`T = {1, 2}` の範囲で合格」のように、設定の定数を必ず添える。

記録の照合は、`mimoid-proof trace` というコマンドで行う。
記録は、テスト用のプログラムが一行に一つの動作を書いたファイルとする。
仕様の側には、動作の名前ごとの定義を置く。
記録を最後まで進められれば合格、途中で進めなくなればその行を示して失敗とする。
空の記録は、記録の出し忘れと区別できないので失敗とする。

全ての大きさで成り立つ性質が要る場合は、Lean で証明する。
並行する操作は段階 1 の意味の定義に入らないので、Lean での証明も、今は [ADR 0103](0103-multithreaded-safety-proofs.md) と同じくモデルについてのものである。

### 三つの段階で実装する

実装は三つの段階に分け、段階ごとに PR を分ける。

1. 純粋な部分: 意味の定義、`mimoid-proof`、`proofs.tsv`、検査、控え、リストと整数の付属ライブラリ。
2. TLA+: `tla` の行と、記録の照合。
3. 広げる部分: 例外、文字列、配列、`containers` の構造の付属ライブラリ。エフェクトと可変参照は、別の ADR で扱う。

段階 1 の Lean のファイルは `formal/mcore/` に置き、そこだけで Lean v4.36.0 を使う。
今の `formal/` の v4.7.0 には独立した検査器が入っていない。
今の六つのファイルのうち三つは v4.36.0 で読めないので、版を上げる作業はこの ADR に含めない。

### golem が GHC でビルドされる間は、三者を比べる

この仕組みが golem の製品に効くのは、golem を Emet でビルドするようになった後である。
GHC が作る実行ファイルは mCore を通らないので、mCore の証明は何も保証しない。

それまでは、同じ入力について、GHC でビルドした関数、Lean のモデル、mCore の解釈器の結果を比べる。
比較は証明ではないが、証明した命題とモデルは、移行の後にそのまま使える。
対象の関数が `mimoid-hs` で下ろせるなら、移行の前から mCore の証明を書き、CI で検査できる。

## 実装しないこと

- Lean か TLA+ のソースから、mCore や実行コードを作ること。
- mimoid に Lean の検査器を作ること。
- mCore の最適化、mSSA、コード生成の正しさの証明。
- 全ての関数に証明を求めること。一覧に書いた関数だけを検査する。
- 証明に関係しない関数の名前を、静的ライブラリと Wasm から消すこと。証明は名前も項も残さないので、別の問題である。
- golem の改ページの証明そのもの。golem のリポジトリで決める。

## 型とデータ構造

意味の定義の中心は、次の関係である。
規則は試作で使ったものの抜粋である。

```lean
inductive Val where
  | raw (n : BitVec 64) | exact (n : Int) | str (s : String) | bool (b : Bool)
  | con (tag : Nat) (fields : List Val)
  | clo (f : FnName) (captured : List Val)
  | thunk (ρ : Env) (e : Expr)
  | recs (ρ : Env) (bindings : List (Var × Expr)) (e : Expr)

mutual
/-- `e` は停止して `v` になる。導けなければ、停止しないか、失敗するか、意味なし。 -/
inductive Eval (P : Program) : Env → Joins → Expr → Val → Prop
inductive Evals (P : Program) : Env → List Expr → List Val → Prop
inductive Calls (P : Program) : FnName → List Val → Val → Prop
inductive Forces (P : Program) : Val → Val → Prop
end

/-- `v` を評価すると、整数 `n` になる。 -/
def IsInt (P) (v : Val) (n : BitVec 64) : Prop := Forces P v (.raw n)

/-- `v` を評価すると有限のリストになり、要素は順に `R` で `xs` に対応する。 -/
inductive IsList (P) (R : Val → α → Prop) : Val → List α → Prop

/-- 前提 `pre args x` を満たす全ての引数で、`f` は停止し、`post x` を満たす値を返す。 -/
def Computes (P : Program) (f : FnName) (pre : List Val → ι → Prop) (post : ι → Val → Prop) : Prop :=
  ∀ args x, pre args x → ∃ r, Calls P f args r ∧ post x r

/-- `f` が値を返すなら、その値は `post x` を満たす。停止は述べない。 -/
def PartiallyComputes (P : Program) (f : FnName) (pre : List Val → ι → Prop) (post : ι → Val → Prop) : Prop :=
  ∀ args x r, pre args x → Calls P f args r → post x r
```

`Computes` は一つの関数の呼び出しを述べる。
`reuse_ok` のように二つの関数をつなぐ命題には、呼び出しの列を受け取る `ComputesSeq` を、同じ考え方で用意する。
前提 `pre` を満たす引数が無い命題は自明に成り立つので、前提もメンテナーが読む部分に含める。

`solve` の命題は、次のように書く。

```lean
/-- `f` は、全ての開始値と有限のリストについて停止し、モデルの `solve` を計算する。 -/
def Spec.Solve (P : Program) (f : FnName) : Prop :=
  Computes P f
    (fun args (n, xs) => ∃ s v, args = [s, v] ∧ IsInt P s n ∧ IsList P (IsInt P) v xs)
    (fun (n, xs) r => IsList P (IsInt P) r (solve n xs))
```

Rust の側の型は、次のとおりである。

```rust
/// 整数の演算が、折り返すか、正確か。
pub enum IntKind {
    Wrap64,
    Exact,
    Unresolved,
}

/// 検査を終えた一行。フィールドは公開せず、作れるのは `check_proofs` だけである。
pub struct Proof {
    entry: Entry,
    key: [u8; 32],
    outcome: Outcome,
}

impl Proof {
    pub fn statement(&self) -> &str;
    pub fn outcome(&self) -> &Outcome;
}

pub struct ProofTable {
    proofs: Vec<Proof>,
}

enum Entry {
    Lean { funcs: Vec<String>, statement: String, proof: String },
    Tla { spec: PathBuf, config: PathBuf },
}

pub enum Outcome {
    Checked { partial: bool },
    CheckedWithin { constants: String },
    Cached(Box<Outcome>),
    NotChecked,
}

pub fn check_proofs(
    module: &FrontendCoreModule,
    list: &ProofList,
    mode: ProofMode,
) -> Result<ProofTable, ProofError>;
```

`proofs.tsv` はタブで区切り、`#` で始まる行を読み飛ばす。

```text
# 種類	対象	命題か仕様	証明か設定
lean	Main__solve	Spec.Solve	SolveProof.solve_ok
lean	Main__solve,Main__movedBy	Spec.Reuse	SolveProof.reuse_ok
require	Main__solve	-	-
tla	-	Lock.tla	Lock.cfg
```

## CLI の呼び出しとヘルプ

各言語のコンパイラに、二つのオプションを足す。

```text
mimoid-hs Main.hs -o main --proofs proofs.tsv
mimoid-hs Main.hs -o main --proofs proofs.tsv --proof-check full
```

```text
  --proofs <file>                       check the Lean proofs and TLA+ specifications listed in
                                        this file against the program
  --proof-check <changed|full|off>      check what changed since the last success (default),
                                        check everything again, or check nothing and warn
```

`--proof-check` だけを渡した場合は、使いかたの誤りとして止める。

Lean のファイルを書く人のために、`mimoid-proof` も置く。

```text
usage: mimoid-proof <command>

commands:
  names <in.mcor>                                list the functions of the program
  export <in.mcor> --proofs <file> --out <dir>   write the Lean files of the program
  check <in.mcor> --proofs <file> [--proof-check <changed|full>]
                                                 check the proofs without building
  trace <spec.tla> --config <file> <log>         check that a recorded run follows the
                                                 specification
```

成功したときの報告は、標準エラーに次の形で出す。

```text
proofs: 2 theorems checked (1 from the cache), 1 specification checked within T = {1, 2}
```

## 不変条件

- `I1`: 検査に合格した `Check` の型は、証明のファイルを読まずに作った `Goal` そのもので、`Goal` から届く宣言も全て同じである。
- `I2`: 検査に合格した `Check` から届く公理は、`propext`、`Classical.choice`、`Quot.sound` の中にある。
- `I3`: ビルドが成功したとき、同じ入力の出力は、`--proofs` の有無と `--proof-check` の値によらず、バイト単位で同じである。
- `I4`: 出力には、命題、証明、Lean のモジュール、TLA+ の仕様の名前が現れない。
- `I5`: 控えを使うのは、鍵の全ての要素が、合格したときと同じ場合だけである。
- `I6`: 意味の定義に無い式を評価する計算は、どの値も導けない。
- `I7`: 解釈器 `evalN` が値を返すとき、`Eval` は同じ値を導く。
- `I8`: 印が `Wrap64` か `Exact` の演算について、印と、コンパイラが生成した計算は同じである。
- `I9`: 検査が失敗するか、検査に要る Lean か TLC が無い場合、`changed` と `full` は出力を置かずに 0 でない値で終わる。
- `I10`: TLC の合格の報告は、調べた定数を含み、「theorem」と数えない。
- `I11`: 一覧にある関数がプログラムに無いか、`require` の関数に証明の行が無ければ、検査は失敗する。
- `I12`: 合格した `Check` から届く全ての宣言を、`con-leche` が受理している。
- `I13`: `Eval P ρ J e v` と `Eval P ρ J e w` が成り立つなら、`v = w` である。
- `I14`: 合格した命題の頭は `Computes`、`ComputesSeq`、`PartiallyComputes` のどれかで、`PartiallyComputes` なら報告にそのことが出る。
- `I15`: 意味の定義にある式だけを使う計算で、`evalN` が返す値と、生成物が計算する値は同じである。
- `I16`: `off` は、検査していない定理と仕様の数を警告に出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空の `proofs.tsv` | 定理 0 個で成功し、出力は変わらない | I3 |
| 定理が一つ | 検査して成功する | I1, I2 |
| マクロで `Goal` を `True` に読み替える証明 | 失敗する | I1 |
| `sorry`、独自の公理、`native_decide` を使う証明 | それぞれ失敗する | I2 |
| `debug.skipKernelTC` を使う `False` の証明 | 失敗する | I12 |
| `Computes` を使わず `Calls … → …` と書いた命題 | 失敗する | I14 |
| エフェクトを起こす関数の `PartiallyComputes` | 合格し、停止を示していないと報告する | I14 |
| 一覧の命題の名前だけを変える | 検査し直す | I5 |
| 仕様が `EXTENDS` で読むファイルだけを変える | 検査し直す | I5 |
| Lean が無い機械での `changed`（控えに無い定理がある場合） | 失敗する | I9 |
| `off` | 成功し、検査していない数を警告する | I3, I16 |
| 対象の関数のコメントだけを変える | 控えを使う | I5 |
| 対象の関数が呼ぶ関数の定数を一つ変える | 検査し直す | I5 |
| 意味の定義だけを変える | 全ての定理を検査し直す | I5 |
| `2^63 - 1` に 1 を足す固定幅の演算 | `-2^63` を導く | I7, I8 |
| `2^63 - 1` に 1 を足す正確な演算 | `2^63` を導く | I7, I8 |
| エフェクトを起こす関数の `Computes` | 証明できない | I6 |
| 空のリスト、要素が一つのリスト | 解釈器と生成物が同じ値を返す | I15 |
| `require` の関数の証明の行を消す | 名前を示して失敗する | I11 |
| 一覧の関数の名前を変える | 名前を示して失敗する | I11 |
| TLC の設定が 2 スレッド | 「within」の後に定数を出す | I10 |

## 受けいれ条件

- `A1`: 「調査した事項」の `solve_ok` と `reuse_ok` を `proofs.tsv` に書き、検査に合格する。
- `A2`: `solve` の `+` を `-` に変えると、`--proof-check changed` のビルドが失敗する。
- `A3`: 「調査した事項」の抜け道の表のうち、`False` を証明するものと命題を読み替えるものを、全て拒否する。
- `A4`: 同じ一覧が、Haskell ともう一つの言語のプログラムで働く。
- `A5`: 鍵が全て一致するとき、`--proofs` によるビルド時間の増加は、届く関数が合わせて 1,000 個、定理が 100 個の入力で、CI の Linux の機械で 0.2 秒以下である。
- `A6`: 定理が 100 個ある入力で、一つの関数を変えたとき、検査し直すのは、その関数に届く定理だけである。
- `A7`: golem の `NestedKagi.hs` の関数一つについて、命題と証明を書き、検査に合格する。
- `A8`: `MVar` のロックがあるプログラムの記録は `mimoid-proof trace` に合格し、ロックを外した記録と空の記録は失敗する。
- `A9`: 解釈器と、最適化ありとなしの生成物の結果が、純粋な e2e の入力で一致する。意味なしで比べられない入力の数を報告する。

`A5` の値は仮のもので、鍵の計算の時間はまだ測っていない。
この ADR を採択するコミットで [予算の一覧](../budgets.md) に同じ値を書く。
段階 1 で測り、合わなければ後の ADR で値を変える。

## テスト設計

- `adr0471_i1_hijacked_statement_is_rejected` のように、境界の表の行ごとにテストを置く。
- I3 と I4 は、実行ファイル、静的ライブラリ、共有ライブラリ、Wasm の四つの出力で確かめる。
- I5 は、鍵の要素を一つずつ変え、毎回、検査し直すことを確かめる。
- I6、I7、I13 は Lean の定理として書き、`formal/mcore/` の検査に含める。
- I8 と I15 は、固定幅と正確な整数を混ぜた関数を自動で作り、解釈器と生成物の結果を比べる。
- `adr0471_a3_…` は、試作で使った抜け道のファイルを試験の入力として置く。
- Lean を使うテストは、CI の `formal` ジョブに置く。`formal/mcore/`、mCore の定義、書き出しの部分が変わったときに動かす。

## トレードオフ

- 同じ意味の書き換えでも、mCore の形が変われば証明は壊れる。速くするための書き換えのたびに、証明も直すことになる。命題とモデルは変えなくてよい。
- フロントエンドの出力を変えると、多くの証明が同時に壊れうる。付属の tactic と補題で、形への依存を減らす。
- 変えた関数の証明を検査するビルドは、数秒から十数秒長くなる。ビルド時間で GHC に勝つ目標とは、この場面でぶつかる。`off` と CI の `full` を組み合わせれば避けられるが、誤りに気付くのは push の後になる。
- 最適化から後を信頼するので、「証明したプログラムが正しく動く」とまでは言えない。言えるのは「最適化の前の mCore が、命題のとおりの値を計算する」ことである。
- 意味の定義を変えると、全ての証明を検査し直す。
- 六つの言語のフロントエンドは、整数の演算に印を付けるまで、整数を使う関数を証明できない。段階 1 では Haskell ともう一つの言語だけに付ける。
- 証明を検査する機械には、Lean v4.36.0 の配布物と、TLA+ を使うなら Java が要る。

## 参考文献

1. Lean Language Reference, "Validating a Lean Proof". <https://lean-lang.org/doc/reference/latest/ValidatingProofs/>（2027-01-01 に確認）
2. leanprover, "con-leche: An external lean checker with a proof of consistency". <https://github.com/leanprover/con-leche>（2027-01-01 に確認）
3. H. Cirstea, M. A. Kuppe, B. Loillier, S. Merz, "Validating Traces of Distributed Programs Against TLA+ Specifications", 2024. <https://arxiv.org/abs/2404.16075>（要旨だけを確認）
4. J. Breitner, A. Spector-Zabusky, Y. Li, C. Rizkallah, J. Wiegley, S. Weirich, "Ready, Set, Verify! Applying hs-to-coq to real-world Haskell code", 2018. <https://arxiv.org/abs/1803.06960>（ソースからの変換と `Int` の扱いは 3 章と 4.3 節で確認。信頼する前提は 7.1 節の要約で確認）
5. [ADR 0091](0091-mcore-ir-records-erasure-and-uniqueness.md)、[ADR 0102](0102-lean-compiler-termination-proofs.md)、[ADR 0103](0103-multithreaded-safety-proofs.md)、[ADR 0151](0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)、[ADR 0170](0170-report-numeric-failures.md)、[ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md)
