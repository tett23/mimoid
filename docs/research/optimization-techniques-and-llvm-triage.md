# 最適化手法の考案と LLVM パスの取捨選択に関する調査

本調査は、既報の [LLVM の最適化手法と純粋性と可変性制限による高速化の調査](llvm-optimizations-and-purity.md) および [対象言語とバックエンド構成の調査](target-languages-and-backend-architecture.md) を土台として、`mimoid` に採り入れるべき最適化手法を具体的に考案し、LLVM の主要パスを網羅的に取捨選択した記録である。
前半では `tett23/golem` 内の Emet 実装から得た一次情報と既存 3 言語の特性を踏まえ、LLVM の標準最適化パイプライン（New Pass Manager）の各パス群を「採用」「純粋性前提で再設計」「関数型特化パスで置換」「原則不採用」の 4 区分へ仕分ける。
後半では LLVM が苦手とする純粋関数型領域の最適化手法と IR 表現形式を比較検討し、仕様案へ渡す設計上の要点を整理する。

## 前提となる言語実装の一次事実と最適化余地

最適化手法の選定にあたり、`tett23/golem` における Emet の実装と仕様書を直接確認した。
確認の結果、現行の Emet には中間表現へのコンパイルや最適化パスが存在せず、型検査済みの抽象構文木 `Core`（`CFun`、`CBind`、`CExpr`、`CPat`）を明示的継続スタック付きの抽象機械（CEK 機械相当）が直接解釈している（`tett23/golem` `docs/golem-emet/specifications.md:18,325`、`modules/golem-emet/src/Golem/Emet/Core.hs:28-100`、`Eval.hs:1-6,146-164`）。

そのため、現在の実行系では実行時に複数の固定的な負荷が発生している。
第一に、`List.map`、`List.foldl`、`List.foldr`、`List.select` などの高階関数は `Builtins.hs` 内で末尾再帰の `.emet` コードとして実装されており、1 要素ごとに継続フレーム生成、環境検索、クロージャ適用、ステップ加算が走る（`tett23/golem` `docs/golem-emet/specifications.md:130-165`、`modules/golem-emet/src/Golem/Emet/Builtins.hs:1-4`）。
第二に、`where` の 0 引数束縛は `Pending | Busy | Done` の状態セルを用いた call-by-need で毎回メモ化と自己参照循環（エラー `E04102`）を検査している（`Eval.hs:138-141,391-404`）。
第三に、数値は $2^{4096}$ 未満の任意精度有理数 `Value` を基盤とし、文字列やリストの生成では事前サイズ計量（`binopSize` / `sizeOf`）を行う（`Eval.hs:95-108,344-345`、`Prim.hs:29-99`）。
第四に、`golem-doc` の意味論 IR を扱うフィルタでは、入力ノードの属性を `$in` 添字の `Carried` に退避し、関数本体のパターンから隠して通過させた後に再合流させる（`IR.hs:5-13,67-78,352-359`）。

一方、Haskell（GHC Core と STG）と Scala（Scala Native NIR）は、それぞれ別の最適化課題を持つ。
Haskell は全域的な遅延評価に伴うサンク割り当て、部分適用クロージャ、型クラス辞書渡しが支配的な負荷となる。
Scala は JVM 互換由来の動的ディスパッチ、ボックス化、および言語全体に散在する `var` や可変配列のエイリアス保守化が負荷となる。
したがって、`mimoid` の最適化器は、Emet に対しては高階関数融合、正格化、小数値即値化、およびメタデータ無コピー通過で大幅な高速化を狙い、Haskell と Scala に対しては純粋コアへの正規化と可変状態の境界隔離で共通基盤へ載せる設計が求められる。

## LLVM 主要最適化パスの取捨選択

LLVM の標準最適化パイプライン（`PassBuilderPipelines.cpp` の `buildModuleSimplificationPipeline` および `buildFunctionSimplificationPipeline`）が備える主要パスを対象に、`mimoid` での扱いを以下の 4 区分へ仕分けた。

```mermaid
flowchart TD
    L["LLVM 主要最適化パス"] --> Q1{"不変データと純粋性が\n静的保証されるか"}
    Q1 -- "いいえ（隔離された可変状態と I/O）" --> D1["原則不採用または隔離領域限定\n(AliasAnalysis / MemorySSA)"]
    Q1 -- "はい" --> Q2{"関数型の高レベル変換で\nより簡潔に解けるか"}
    Q2 -- "はい" --> D2["関数型特化パスで置換\n(SpecConstr / 脱機能化 / Perceus FBIP / Aegraph)"]
    Q2 -- "いいえ" --> Q3{"エイリアス検査や\n保守的仮定を外せるか"}
    Q3 -- "はい" --> D3["純粋性前提で再設計して採用\n(EarlyCSE / GVN / LICM / SimplifyCFG)"]
    Q3 -- "いいえ（スカラ正規化等）" --> D4["そのまま採用\n(InstCombine / ConstraintElimination / Vectorize)"]
```

- **そのまま採用（簡略化を含む）**: C/C++ 特有の仮定に依存せず、SSA 形式や数値演算の正規化としてそのまま有効なパス。
- **純粋性前提で再設計して採用**: 不変ヒープと純粋関数の保証により、LLVM が実行時検査や大域エイリアス解析に費やしていたコストを取り除いて強化できるパス。
- **関数型特化パスで置換**: 命令型ループやポインタ操作を前提とする LLVM パスよりも、高レベルの関数型変換を先に行う方が構造的に簡潔かつ強力になる領域。
- **原則不採用（隔離領域に限定）**: 可変メモリと例外巻き戻しを前提としたパスであり、純粋コアでは不要または有害となるもの。

### SSA 構築、スカラ簡約、および値伝播パス群

スカラ値と制御フローに対するローカルおよび大域簡約パスは、関数型言語のバックエンドでも基盤となるため多くを採用する。

| LLVM パス | 判定 | `mimoid` での扱いと根拠 |
| --- | --- | --- |
| `Mem2Reg` / `SROA` | 純粋性前提で再設計 | 不変レコードやタプルの分解はスタック確保を経由せず、高レベル ANF の段階で非ボックス化と組にして行う。可変セルの局所変数に限り SSA 昇格を適用する |
| `InstCombine` / `AggressiveInstCombine` | 採用 | 算術、ビット演算、比較、定数畳み込みの覗き穴的正規化として採用する。ただし、任意精度数値の分岐付き演算は専用ランタイムプリミティブの簡約規則で補う |
| `Reassociate` | 採用 | 整数結合法則による定数集約に用いる。浮動小数点の非結合演算（Scala や Haskell 向け）では厳密性を保つため順序変更を禁止するフラグで制御する |
| `EarlyCSE` / `GVN` | 純粋性前提で再設計 | 純粋呼び出し（`TotalPure`）と不変ヒープロードを無条件に冗長排除対象へ含め、メモリの書き込み競合走査を省いて単純化する |
| `IPSCCP` | 純粋性前提で再設計 | 定数と到達可能性に加えて、ADT コンストラクタのタグ集合と値範囲を手続き間で伝播させる形へ拡張する |
| `CorrelatedValuePropagation` / `ConstraintElimination` | 採用 | パターンマッチ分岐やガード後の範囲制約（例えば配列境界や Small-Int 範囲）を後続分岐の消去に活かす |
| `BDCE` / `ADCE` | 採用（条件付き） | 未使用ビットと死滅コードを削除する。ただし、トラップやステップ上限に達し得る式は `TotalPure` に限って削除する |

### メモリ最適化とエイリアス解析パス群

LLVM の最適化コストの大きな割合を占めるメモリ関連パスは、不変データの前提によって役割が大きく変わる。

| LLVM パス | 判定 | `mimoid` での扱いと根拠 |
| --- | --- | --- |
| `AliasAnalysis`（BasicAA / TBAA / ScopedNoAlias） | 原則不採用（隔離領域限定） | 不変領域には書き込みが存在しないため、ロード間の別名判定が不要になる。Scala の `var` や `ST` の可変配列を含む隔離領域のみに局所的な型および範囲ベースの非別名判定を残す |
| `MemorySSA` | 原則不採用（隔離領域限定） | 純粋関数のみで構成される関数では生成しない。エフェクトや可変状態トークンを持つ関数内だけで、その可変セルに対する依存鎖を追跡する |
| `DSE`（Dead Store Elimination） | 置換（Perceus Reuse） | 不変データに対する初期化後ストアの上書きが存在しないため不要である。可変更新の削減は Perceus の `drop` と `alloc` の対消滅による再利用（FBIP）で代替する |
| `MemCpyOpt` | 純粋性前提で再設計 | 不変データのコピー自体を避け、借用参照または Emet の `Carried` 退避のようにポインタ共有で済ませる。構造体戻りのコピー省略（NRVO 相当）は引数渡し規約と非ボックス化で吸収する |
| `MergedLoadStoreMotion` / `Sink` | 採用 | 共通の不変ロードのマージや、特定分岐でしか使わない純粋計算の分岐内への沈め込み（Float-In 相当）として採用する |
| `ArgumentPromotion` | 置換（Worker-Wrapper） | ポインタ経由の構造体引数をスカラ引数へ展開する役目は、高レベル IR の需要解析と Worker-Wrapper 変換および非ボックス化が全面的に担う |

### 制御フロー、投機実行、および例外パス群

分岐の削減と末尾呼び出しは `mimoid` の主目的であり、LLVM より強い契約を持たせる。

| LLVM パス | 判定 | `mimoid` での扱いと根拠 |
| --- | --- | --- |
| `SimplifyCFG` | 純粋性前提で再設計 | 到達不能ブロック削除と `select` / `cmov` への分岐なし化（if-conversion）を積極採用する。`TotalPure` な式であれば多段の算術も安全に投機評価できる |
| `SpeculativeExecution` | 純粋性前提で再設計 | 任意メモリのロードではなく、`TotalPure` 属性を持つ式と非トラップな不変ロードだけを分岐前に移動する |
| `JumpThreading` / `DFAJumpThreading` | 採用 | 状態機械やパターンマッチ後の連続条件分岐を直線化する。ただし、`SpecConstr` により高レベル側で先にコンストラクタ特化を行った後に適用してコード肥大を防ぐ |
| `TailCallElim` | 再設計して必須化 | LLVM の `TailCallElim` は自己末尾再帰のループ化に強く、相互再帰や一般末尾呼び出しはターゲットの `tailcc` と `musttail` 制約に委ねる。`mimoid` では相互末尾呼び出しを第一級契約とし、自己再帰ループ化とカスタム呼出規約でのジャンプ保証を両輪とする |
| `CoroSplit` | 不採用（限定継続で置換） | LLVM のヒープ確保型コルーチンフレーム分割は使わない。非正格サンクは明示的サンククロージャとして、ユーザー定義 Algebraic Effect のうち一般継続捕捉が必要なものだけを限定継続表現（Tail-Resumptive は直接呼び出しへ最適化）へ下げる |
| 例外処理低下（`Invoke` / `PruneEH`） | 原則不採用 | Emet には言語例外が存在しないため生成しない。Haskell の非同期例外や Scala の例外は、戻り値直和型（`Result`）または明示的ハンドラ境界へ下げ、ゼロコスト例外テーブル依存を避ける |

### ループ最適化と自動ベクトル化パス群

関数型言語の反復は再帰関数で書かれるため、LLVM のループ最適化群はそのままでは発火しないことが多い。

| LLVM パス | 判定 | `mimoid` での扱いと根拠 |
| --- | --- | --- |
| 末尾再帰からループへの正規化 | 新規補完して採用 | 末尾再帰および融合済みストリームを明示的な CFG ループへ正規化し、後続のループ最適化とベクトル化を確実に発火させる |
| `LICM`（Loop Invariant Code Motion） | 純粋性前提で再設計 | ループ不変の `TotalPure` 計算と不変フィールドロードを無条件でループ外へ移動する。`PartialPure` は必ず 1 回以上実行される場合（またはトラップしない証明がある場合）のみ移動する |
| `LoopVersioning` | 原則不採用 | 実行時エイリアス検査分岐を挿入してループを 2 系統に複製する手法は、不変データ中心の `mimoid` では不要であり分岐増加の原因になるため不採用とする |
| `LoopRotate` / `IndVarSimplify` / `LoopDeletion` | 採用 | 正規化ループの回転、帰納変数簡約、純粋ループの死滅削除として採用する |
| `SimpleLoopUnswitch` | 採用（制限付き） | ループ不変条件のループ外分岐移動はコードサイズ増加の上限を設けて採用する。不変な場合分けの多くは高レベルの `SpecConstr` や `FloatOut` で先に解消される |
| `LoopIdiomRecognize` | 採用（関数型向け拡張） | メモリ複製や零埋めだけでなく、リストや配列の畳み込みパターンを SIMD 還元やランタイム一括コピーへ置換する |
| `LoopVectorize` / `SLPVectorizer` / `VectorCombine` | 採用 | 不変配列や固定幅数値ストリームに対する SIMD 化として採用する。エイリアス検査分岐なしでベクトル化できる点が LLVM に対する優位点となる |

### 手続き間最適化および属性推論パス群

フロントエンドが純粋性とエフェクトを持つため、手続き間解析の重心を大きく移せる。

| LLVM パス | 判定 | `mimoid` での扱いと根拠 |
| --- | --- | --- |
| `FunctionAttrs` / `Attributor` | 再設計して軽量化 | C/C++ のようにポインタの読み書き可否を一から推論する必要がない。代わりに、入力された純粋関数が「トラップしないか」「有限時間で停止するか（`TotalPure`）」「引数を借用だけで済ませられるか（Borrow 推論）」をコールグラフ上で不動点計算する |
| `Inliner` | 採用（高レベルと中レベルの 2 段階） | 高レベル ANF 段階で融合と `Case-of-Known-Constructor` を引き出すためのインライン展開と、中レベル SSA 段階で命令数を詰めるインライン展開の 2 段階で運用する |
| `FunctionSpecialization` | 置換（`SpecConstr` + 単相化） | 定数や関数ポインタによる汎用特化ではなく、高階引数（脱機能化）とコンストラクタ形（`SpecConstr`）に対する特化を主軸にする |
| `DeadArgElim` / `GlobalOpt` / `GlobalDCE` / `MergeFunctions` | 採用 | 未使用引数（エフェクト消去後の不要トークン含む）の削除、不変定数の畳み込み、同一コードの関数統合（Wasm とネイティブ双方のサイズ削減に有効）を採用する |

## `mimoid` に特化して考案する最適化手法

LLVM の取捨選択で「置換」または「再設計」とした領域には、関数型言語の特性を直接突く次の 5 つの最適化手法を組み込む。

### 1. 効果と全域性および停止性の 4 段階階層化（Effect & Totality Lattice）

既報の [LLVM の最適化手法と純粋性と可変性制限による高速化の調査](llvm-optimizations-and-purity.md) で指摘した通り、「副作用がないこと」と「投機実行や削除が安全であること」は一致しない。
例えば Emet では、`div` によるゼロ除算、$2^{4096}$ 以上の数値超過、非停止再帰、`where` の自己参照循環 `E04102`、およびステップ上限到達は、副作用がなくとも観察可能なエラーまたは打ち切りを生む。
そのため、`mimoid` のすべての関数と式ノードには次の 4 段階の純粋性および停止性属性を付与する設計を考案する。

1. **`TotalPure`**: メモリ書き込み、外部 I/O、トラップ、例外、無限ループ、および予算超過のいずれも起こさない。無条件に DCE、CSE、LICM、投機移動、if-conversion の対象になる。
2. **`PartialPure`**: メモリ書き込みと外部 I/O は行わないが、トラップ（ゼロ除算や範囲外など）、非停止、`E04102` の循環エラー、または予算超過を起こし得る。支配木上で必ず実行される位置への移動や CSE は許されるが、到達しない可能性がある分岐の先へ投機移動することと、結果未使用を理由とした DCE 削除は禁止する。
3. **`ReadOnlyEffect`**: `File.read` やホスト不変状態の参照のように環境を読むが変更しない。読み取り元が変わらない区間では CSE 可能だが、外部境界を跨ぐ並べ替えを禁止する。
4. **`MutOrHostEffect`**: Scala の `var` や可変配列、`ST`/`IO` の状態変更、あるいは Emet 同梱コマンドの診断追記（`Host.diagnostics`）のように状態を変更する。効果トークンで順序を直列化し、この境界内に限って局所的な `MemorySSA` を適用する。

この 4 段階の区分により、純粋式を無条件に投機実行して未到達エラーを顕在化させるバグを防ぎつつ、`TotalPure` 領域では LLVM のどのパスよりも大胆な分岐なし化と先行評価を実施できる。

### 2. 限定スコープ Aegraph（Acyclic E-Graph）による相順序問題の解消

高階関数の融合変換（Stream Fusion や Shortcut Fusion）、代数的簡約、およびコンストラクタの再構築削減は、変換を適用する順番によって最適化結果が大きく変わる相順序問題（phase-ordering problem）を抱える。
たとえば `List.map f (List.map g xs)` は、先に `List.map` を個別ループへ展開してしまうと中間リストの割り当てを消せなくなる一方、全プログラムに対して無制限の E-graph 飽和（Equality Saturation）を走らせるとコンパイル時間が肥大化する。

そこで、Cranelift の aegraph（非循環 E-graph）に着想を得て、高レベル IR の純粋式部分（`TotalPure` および純粋な融合候補式）に限定して**関数内または融合ウィンドウ単位の非循環 E-graph（Aegraph）**を適用する手法を考案する。
Aegraph では書き換え規則（`map f (map g xs) -> map (f . g) xs`、`foldl` と `range` の結合、不変演算の結合則と分配則、コンストラクタ投影の簡約 `fst (a, b) -> a` など）を破壊的に上書きせず同値クラス（e-class）へ併存させ、コストモデル（割り当て回数、分岐数、命令数）で最安の表現を抽出する。
これにより、LLVM の `InstCombine` と GHC のルール書き換えで問題になりがちな適用順の依存を、爆発的なメモリ消費なしに緩和できる。

### 3. `SpecConstr`、脱機能化、および末尾再帰ループ化の統合パイプライン

純粋関数型プログラムにおける分岐と間接ジャンプの最大の発生源は、高階関数引数、カリー化クロージャ、および再帰ループ内のパターンマッチである。
これに対して、`mimoid` では次の 3 変換を連続パイプラインとして一体化する。

第一に、**呼出アリティ解析（Call Arity）と選択的脱機能化（Defunctionalization）**により、プログラム内またはモジュール内の閉じられた高階関数（Emet の `List.map` や Haskell の局所関数など）の関数引数を静的なタグ付き表現または直接呼び出しへ特化する。
第二に、**`SpecConstr` と `Case-of-Known-Constructor`** により、コンストラクタを受け取って即座にパターンマッチする再帰関数をコンストラクタ形ごとに複製し、タグ検査分岐とボックス化割り当てを消滅させる。
第三に、**末尾再帰から CFG ループへの変換（Tail-Recursion-to-Loop）**を行い、自己末尾再帰を分岐先へジャンプする SSA ループ（`loop` ヘッダ + `phi`）へ落とす。
相互末尾再帰については無理に単一関数へインライン合体させるとコード膨張を招く場合のみカスタム末尾呼出規約（`musttail` / `return_call`）に委ね、小規模な相互再帰はインライン化で単一ループへ合流させる。

### 4. Perceus 参照カウント、借用推論、再利用（FBIP）、および非ボックス化の結合

不変データを前提とする際、素朴に毎回ヒープ確保と複製を行うと割り当て回数とメモリ帯域がボトルネックになり、反対にトレーシング GC を全面採用するとライトバリアの世代判定分岐やセーフポイント検査が残る。
そこで Koka、Lean 4、Roc が採用する **Perceus と Functional But In-Place（FBIP）** を中核とし、さらに非ボックス化を組み合わせる方式を採用する。

まず高レベル側で **正格性と需要解析（Demand Analysis）および Worker-Wrapper 変換** を走らせ、ヒープに載せる必要のない直積型や小サイズ ADT をレジスタ上の複数値（unboxed tuple）へ平坦化する。
Emet の `where` 0 引数束縛についても、使用箇所が必ず到達しかつ自己循環し得ないものは正格評価へ昇格させて `Pending | Busy | Done` の状態分岐を完全に削除する。
ヒープに残った不変オブジェクトには **借用推論（Borrow Inference）** を適用し、関数境界を越えて読み取るだけの引数では参照カウントの増減（`dup` / `drop`）を省略する。
そして、`drop` 直後に同サイズの別コンストラクタを `alloc` するパターン（例：二分木やリストノードの更新、あるいは Emet `IR.hs` のノード変換）では **Drop-Guided Reuse** によりメモリ領域をその場で破壊的に書き換える。
この再利用は参照カウントが 1 のときだけ実行されるため、純粋性の意味論を一切壊さずにインプレース更新と分岐削減（再利用時はアロケータ呼び出し自体をスキップし、GC ライトバリアも不要）を実現できる。
なお、循環参照を作り得る Haskell の一部データ型（`knot-tying`）や Scala の可変参照については、循環可能性ありと静的判定された型だけ弱参照またはバックアップの循環回収器（あるいは隔離ヒープ）へ逃がす境界設計が必要になる（詳細は仕様案と今後の ADR で詰める）。

### 5. ドメイン特化最適化（Small-Int ハイブリッド、メタデータ零コピー、および計量共存）

初期ターゲット 3 言語、特に Emet の一次調査から見えた固有の要件に対し、次の 3 つの特化手法を考案する。

第一に、**Small-Int / Inline-Rational ハイブリッド表現**である。
Emet の数値は理論上 $2^{4096}$ 未満の任意精度有理数だが、実プログラムの大半の算術（インデックス、長さ、カウンタ、小整数計算）は 64 ビット符号付き整数（あるいは 1 ビットタグ付き 63 ビット整数）の範囲に収まる。
値表現の下位 1 ビットをタグ（`0` なら 63 ビット即値整数、`1` ならヒープ上の多倍長整数または有理数構造体へのポインタ）とし、`ConstraintElimination` による値範囲解析で 63 ビットに収まることが静的に証明された加算や比較からはタグ判定とオーバーフロー検査の分岐を丸ごと除去する。
証明できない箇所でも、即値経路を分岐予測しやすい高速経路とし、オーバーフローまたは分数化時のみコールドパスへ逃がすことで、正確性と高速性を両立する。

第二に、**不変メタデータ通過（Carried Data Passthrough）の最適化**である。
Emet の `IR.hs` が運ぶ `$in` 退避ノードは、ユーザーコードから参照も変更もされない不変ペイロードである。
これを値の中身へ毎回梱包し直すのではなく、単相化および不変参照解析を通じて「不変スライスまたは借用ポインタのまま無コピーで通過させる引数」として扱い、生成と検証の負荷を抑える。

第三に、**決定論的計量（Step / Depth / Size Budget）と最適化の共存モデル**である。
Emet の言語仕様は `stepLimit`（通常 100,000,000、フィルタは `100,000,000 + 10,000 * bytes`）、`depthLimit`（10,000）、および事前生成サイズ検査（[golem ADR 0223](https://github.com/tett23/golem/blob/main/docs/adr/0223-emet-sizes-before-building-values.md)）を要求する。
しかし、融合変換や DCE を行うと抽象機械が消費するステップ数そのものは変化し得る。
この矛盾を解くため、バックエンドの動作モードを 2 つに分けて規定する案を考案する。
一つは **厳密計量互換モード（`ExactMetered`）** であり、抽象機械と同一のステップ消費ポイント、スタック深さ検査、および `E04102` 循環検査を維持したまま、コンパイル済みネイティブ命令、レジスタ渡し、非ボックス化、Perceus 再利用、および Small-Int 即値化によって 1 ステップあたりの実時間の大幅な短縮を狙う（具体的な倍率は未計測であり、今後のベンチマークで測る）。
もう一つは **コスト保存最適化モード（`AggregatedMetered` / `Unmetered`）** であり、ループ反復や基本ブロック単位で重み付き計量をまとめて加算（Coalesced Metering）することで計量分岐の頻度を 10 分の 1 以下に減らしつつ、無限ループや暴走を防ぐ予算上限制御を維持する。
どのモードを既定または公開仕様とするかは Emet 側の仕様との整合で決める必要がある。

### 6. 型クラス、依存型、およびユーザー定義 Algebraic Effect に対する最適化

Emet に今後導入される型クラス、依存型、およびユーザー定義の任意の Algebraic Effect に対しても、LLVM 由来の動的ディスパッチや状態機械分割に頼らない特化最適化を適用する。

- **型クラスの辞書消滅**: 型クラス制約（`class` / `instance`）はフロントエンドで辞書レコード渡しへ脱糖した後、高レベル IR の単相化、インライン展開、および `SpecConstr` によって静的な直接呼び出しへ展開し、実行時の辞書ルックアップ分岐を消滅させる。
- **依存型の証明消去と境界検査削除**: 依存型が持つ型レベル添字（例：ベクトル長 `n`）や証明項のうち計算に不要な項はコンパイル時に消去（Erasure）して実行時負荷をゼロにする一方、値範囲や非ゼロ性などの不変条件は `ConstraintElimination` へ引き渡して境界検査分岐、ゼロ除算検査、および `TotalPure` 判定の根拠として利用する。
- **ユーザー定義 Algebraic Effect の分類的低下**: Koka の Evidence Passing にならい、ハンドラ内の `resume` の使われ方を静的に 3 分類する。末尾位置で 1 回だけ `resume` する Tail-Resumptive ハンドラ（`State`、`Reader`、`Writer` 等）は継続捕捉を一切行わず通常の末尾関数や状態渡しループへ展開し、`resume` を呼ばない中断ハンドラは直和型戻り値へ、非末尾または複数回 `resume` する一般ハンドラだけを限定継続クロージャ（Perceus RC で複数回再開時の `dup` を安全に管理）へ落とす。さらに、閉じた純粋ハンドラで処理された計算は外側に対して `TotalPure` または `PartialPure` を回復する。

## 中間表現（IR）の表現形式の選定調査

上記の最適化手法を破綻なく実装するため、高レベル層と中レベル層の IR 表現形式を比較検討した。

| IR 層 | 候補表現 | 長所 | 短所 | 選定判断 |
| --- | --- | --- | --- | --- |
| 高レベル純粋 IR | GHC Core / System FC 風 | 多相と型クラスを保ちやすい | 評価順と継続が暗黙になり融合や RC 挿入が複雑 | 不採用（フロントエンド入力形式としては受理） |
| 高レベル純粋 IR | Thorin 風 CPS グラフ | 制御とデータが統一され部分評価が自然 | グラフ書き換えと人間によるデバッグや検証の難度が高い | 部分参照（考え方のみ借用） |
| 高レベル純粋 IR | **Typed ANF + Join Points + Explicit Thunk/Effect** | 正格評価（評価順明確）、局所継続（Join Point）による TCO と制御表現、Aegraph と Perceus 挿入のすべてと相性が良い | 非正格（Haskell）は明示的 `Thunk`/`Force` ノードへの脱糖が要る | **採用** |
| 中レベル低レベル IR | Sea-of-Nodes | GVN とコード移動が構造的に自動 | Wasm の構造化制御フロー変換や命令スケジューリング、RC の厳密な位置制御が難しい | 不採用 |
| 中レベル低レベル IR | **CFG-SSA + 局所 Aegraph + 隔離 MemorySSA** | 7 ターゲット（特に Wasm の Relooper/Stackifier とネイティブのレジスタ割付および TailCC）への低下が素直。Perceus の `dup`/`drop` 挿入点が明瞭 | 全体に対する相順序の工夫が必要 | **採用** |

この 2 層（フロントエンド入力およびターゲット生成を含めれば 3 層）の分担により、高レベル純粋最適化（融合、単相化、`SpecConstr`、正格性解析、Aegraph）は **Typed ANF + Join Points** 上で完結させ、メモリ管理と命令レベルの正規化（Perceus RC、Borrow、Tail-Recursion-to-Loop、GVN、Vectorize、計量統合）は **CFG-SSA** 上で実行する構成が最も無理がないと判断した。

## 調査から得た仕様案への引き継ぎ事項

以上の調査と取捨選択の結果、次段でまとめる仕様案（`docs/research/` に配置）では、次の 5 点を中核仕様として定義する必要がある。

1. 3 層パイプライン（`mCore` → `mSSA` → Target Lowering）の構文、型、および属性の定義。
2. 4 段階の純粋性、停止性、およびエフェクト階層（`TotalPure`, `PartialPure`, `ReadOnlyEffect`, `MutOrHostEffect`）と、各最適化パスが参照する変換不変条件。
3. LLVM から採用、再設計、置換、および不採用としたパス群を並べた具体的なパスパイプライン順序とデータ構造（Aegraph、Perceus/FBIP、Small-Int タグ表現）。
4. Emet（計量 2 モード、`< 2^4096` 数値、`where` 循環検出）、Haskell（サンクと `ST`/`IO`）、Scala（不変オブジェクト優先と可変隔離）の各フロントエンド契約。
5. 7 つの第 1 級ターゲット（ネイティブ TailCC と分岐なし命令、Wasm 構造化制御フロー、`return_call`、線形メモリ RC と `wasip2` Canonical ABI 境界）への低下規則と検証基準。

## 参考文献

- `tett23/golem` 一次ソース: `docs/golem-emet/specifications.md`, `docs/adr/0160-emet-function-language-core.md`, `docs/adr/0161-emet-requirements-and-driver-handlers.md`, `docs/adr/0570-use-typed-driver-effects-for-emet-commands.md`, `modules/golem-emet/src/Golem/Emet/{Core,Eval,Prim,Builtins,IR,Gm,Host}.hs`
- LLVM Project, `PassBuilderPipelines.cpp` / LLVM Language Reference Manual / Passes Reference: <https://llvm.org/docs/Passes.html>
- Cranelift `aegraph` (Acyclic E-Graphs): Chris Fallin, *Acyclic E-Graphs for Efficient Optimization in a Production Compiler* (EGRAPHS / PLDI)
- Thorin: Roland Leißa, Marcel Köster, Sebastian Hack, *A Graph-Based Higher-Order Intermediate Representation* (CGO 2015)
- GHC Core & Join Points: Luke Maurer, Paul Downen, Zena M. Ariola, Simon Peyton Jones, *Compiling without Continuations* (PLDI 2017)
- Perceus & Counting Immutable Beans: Alex Reinking, Ningning Xie, Leonardo de Moura, Daan Leijen, *Perceus: Garbage Free Reference Counting with Reuse* (PLDI 2021) / Sebastian Ullrich, Leonardo de Moura, *Counting Immutable Beans*
- Scala Native NIR & Interflow: <https://scala-native.org/>
