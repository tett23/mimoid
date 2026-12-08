# 対象言語とバックエンド構成の調査

本調査は、関数型言語特化コンパイラバックエンド `mimoid` の初期ビルド対象である 3 言語（Emet、Haskell、Scala）と 7 つの第 1 級ターゲット（ネイティブ 4 環境と WebAssembly 3 環境）の要求を整理し、Rust 製バックエンドとして採り得る中間表現（IR）の構造とコード生成方針をまとめた記録である。
LLVM 側の最適化パスおよび可変性制限による高速化メカニズムの詳細は、[LLVM の最適化手法と純粋性と可変性制限による高速化の調査](llvm-optimizations-and-purity.md) にまとめた。

## 初期ビルド対象 3 言語の特性とバックエンド要件

初期対象となる Emet、Haskell、Scala は、同じ関数型志向の記述を含みながら、評価戦略、型、可変性、およびランタイム要件が大きく異なる。
そのため、単一の言語仕様に引きずられず、共通の純粋関数コアと差し替え可能なエフェクトおよびランタイム境界を持つ中間表現を設計する必要がある。

### Emet（`tett23/golem` 内の関数型言語）

Emet は `tett23/golem` 内で実装されている純粋関数型言語であり、同リポジトリの一次情報（`modules/golem-emet/`、`modules/golem-eval/`、`docs/`）からバックエンド要件を確認した。

- **構文と核言語 `Core`**: `Emet.hpeg` による構文解析と `Check.hs`、`Solve.hs`、`Exhaust.hs` による静的型検査（トップレベル型注釈必須、局所 `where` は Hindley-Milner 推論）を経て、脱糖済み AST `Core`（`CFun`、`CBind`、`CExpr`、`CPat`）へ変換される（`tett23/golem` `modules/golem-emet/src/Golem/Emet/Core.hs:1-95`）。
- **型と値表現**: プリミティブとして任意精度で分子および分母が $2^{4096}$ 未満の `Nat <: Int <: Rat` 階層（浮動小数点数なし、`tett23/golem` `modules/golem-eval/src/Golem/Eval/Expr.hs:94-99`）、`Bool`、`Char`（Unicode スカラー値）、`String`、`Symbol` を持つ。複合型は `List a`、`Maybe a`、タプル、多相の代数的データ型（ADT、レコードは位置表現のコンストラクタへ脱糖）、および Koka 風行多相エフェクト列付き関数型 `TF Ty Row Ty` である（`tett23/golem` `modules/golem-emet/src/Golem/Emet/Types.hs:65-86,127-197`）。
- **評価モデル**: 関数引数は左から右へ正格評価（`&&` と `||` のみ短絡評価）する一方、`where` 内の引数 0 束縛は初回参照時に一度だけ評価してメモ化する call-by-need（遅延サンク）を採用し、評価中の自己参照循環を即座にエラー `E04102` として検出する（`tett23/golem` `modules/golem-emet/src/Golem/Emet/Eval.hs:331-343,361-374,497-505`）。
- **純粋性と副作用**: 代入、可変変数、および言語レベルの例外は存在しない（`tett23/golem` `docs/adr/0160-emet-function-language-core.md:220`）。外部アクセスは型付き要求（`File.read` や `Host.*`）のみで、例外的に一部組込関数が診断ログへ追記する（`Eval.hs:444-469`）。
- **仕様上の必須要件**: 末尾呼び出し最適化（TCO）は言語仕様上の約束であり、相互再帰を含む末尾呼び出しはフレームを消費しない（`tett23/golem` `docs/adr/0160-emet-function-language-core.md:276,411`）。また、実行ステップ上限（通常 100,000,000）と非末尾呼び出し深さ上限（10,000）をランタイム非依存で正確に計量する必要がある（`Eval.hs:78-83,270-285`）。
- **既定の実装方針**: `tett23/golem` のロードマップには「LLVM を使わず、関数型の言語に特化した LLVM のようなコンパイラの基盤を自作する。Emet の関数が純粋関数であることを前提にした最適化をする」と明記されている（`tett23/golem` `docs/roadmap.md:36-37`）。

### Haskell（GHC Core / STG 相当）

Haskell は純粋かつ非正格（遅延評価）を既定とし、型クラス、高階関数、GADT、`ST` や `IO` モナドによる制御された可変性、例外、および軽量並行処理（M:N スレッド）を備える。
GHC の最適化パイプラインでは、`Core`（System FC）上で正格性解析、ワーカー・ラッパー変換、`Case-of-Known-Constructor`、`SpecConstr` を実施して不要なサンクを削り、`STG` を経て `Cmm` へ落としている。
`mimoid` が初期段階で Haskell を扱う場合、GHC ソース全体を直接置換するよりも、まず GHC Core あるいは STG 相当の入力を受けるフロントエンド接続（純粋サブセット、サンク表現、クロージャ適用、および `IO` や `MutVar` を状態トークンとして扱う境界）から段階的に広げる構成が現実的である（詳細は未確定）。

### Scala（Scala 3 TASTy / Scala Native NIR 相当）

Scala は関数型スタイル（不変 `val`、`case class`、パターンマッチ、高階関数）を広く支援する一方、JVM 由来のオブジェクト指向継承、`var` による可変フィールド、可変配列、例外、動的ディスパッチ、および JVM 標準ライブラリ互換性を持つ。
既存の AOT コンパイラである Scala Native は、Scala コンパイラプラグインから高レベル SSA 中間表現である NIR（Native Intermediate Representation）を生成し、型情報、仮想ディスパッチ解決、およびガベージコレクション（GC）ルート情報を保ったまま早期最適化を行った上で LLVM IR へ下げている。
`mimoid` では Scala の可変性サポートを最小限（エフェクト境界や明示的可変セルへの隔離、および非エスケープ不変オブジェクトのスカラ置換優先）に抑え、不変データと純粋メソッドを主経路として高速化する方針となる。

### 3 言語の比較と共通基盤の境界

| 観点 | Emet | Haskell | Scala | `mimoid` での扱い案 |
| --- | --- | --- | --- | --- |
| 正格と非正格 | 正格と `where` のみ call-by-need | 非正格（サンク主体） | 正格（`lazy val` と名前渡しあり） | コア IR は正格値と明示的サンク/遅延ノードの両方を表現する |
| 可変性 | なし（ホスト診断の内部状態のみ） | `IO` / `ST` 内に限定 | 言語全体に `var` と可変配列あり | 純粋コアは不変前提とし、可変操作は状態トークン付き命令へ隔離する |
| 数値演算 | $< 2^{4096}$ の厳密整数と有理数 | `Int` / `Integer` / `Double` など | 固定幅数値（`Int`、`Long`、`Double` など） | 固定幅演算と多倍長/有理数ランタイムヘルパの双方を備える |
| 末尾呼び出し | 仕様上必須（相互再帰含む） | 言語仕様上の必須要件（CPS/ジャンプ） | 自己末尾再帰保証（相互再帰は拡張） | バックエンドの第一級機能として `musttail` / `return_call` 相当を保証する |
| 多相とディスパッチ | 閉じた述語（`IsNum` など）と部分適用 | 型クラス辞書と高階関数 | 仮想メソッド、トレイト、ラムダ | 静的単相化と辞書渡しおよび脱機能化を共通パスで提供する |
| 決定論的計量 | ステップ上限と深さ上限が必須 | 通常不要 | 通常不要 | コンパイル時オプションとして計量コード挿入パスを用意する |

## 第 1 級ターゲット 7 環境の設計上の制約

`mimoid` は以下の 7 ターゲットを第 1 級として扱う。

- **Linux（glibc / musl）**: `x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-gnu`
- **macOS（Apple Silicon）**: `aarch64-apple-darwin`
- **WebAssembly**: `wasm32-unknown-unknown`、`wasm32-wasip1`、`wasm32-wasip2`

### ネイティブ 4 ターゲットの要件

ネイティブターゲットでは、命令セットアーキテクチャ（ISA）ごとの ABI（System V AMD64 ABI、AAPCS64、および Darwin ARM64 の呼び出し規約）、オブジェクトファイル形式（ELF と Mach-O）、および動的リンクと静的リンク（特に `musl` での完全静的リンクとスレッドローカル記憶域やスタック拡張）の差異を吸収する必要がある。
さらに、純粋関数や相互再帰での TCO を満たすには、C ABI の単純な呼び出しだけでなく、末尾呼び出し用の独自呼出規約（レジスタ保存規約の軽量化とスタックフレーム再利用）を持てる自社コード生成器または専用アセンブラと `object` クレート相当の ELF/Mach-O 出力が有効になる。

### WebAssembly 3 ターゲットの要件と摩擦点

WebAssembly ターゲットでは、レジスタマシン向けのネイティブ生成とは根本的に異なる制約が生じる。

- **構造化制御フローとスタックマシン**: Wasm は任意 GOTO を持たず、`block`、`loop`、`if`、`br_table` による構造化制御フロー（Relooper や Stackifier 変換）を要求する。
- **TCO の実現方式**: Wasm の Tail Call 拡張（`return_call` と `return_call_indirect`）を使えるランタイムを前提にするか、非対応環境向けにトランポリンや明示的継続スタックへ落とす選択が必要になる（`tett23/golem` の `golem.wasm` は標準化された例外処理などの新しい Wasm 拡張対応ランタイムを前提としている：`tett23/golem` `README.md:124-126`）。
- **メモリモデル（線形メモリ vs WasmGC）**: WasmGC を使えば ADT、クロージャ、およびリストをホスト GC へ委譲できバイナリを小さく保てる一方、`wasm32-wasip2`（Component Model と WebAssembly Interface Types である WIT）の Canonical ABI は現時点で線形メモリ上のポインタと長さによる受け渡しを基本としている。そのため、WasmGC ヒープと線形メモリ間の変換コスト、あるいは線形メモリ上の独自参照カウント（RC）または GC ヒープ（Perceus 風再利用や軽量トレーシング GC）のどちらを主軸にするかの設計判断が要る。
- **`wasm32-unknown-unknown` と `wasip1` と `wasip2` の違い**: `wasm32-unknown-unknown` は OS 依存 I/O を持たない埋め込みおよびブラウザ向けコアモジュールであり、WASI Preview 1（`wasip1`）は POSIX 風インポート関数群、WASI Preview 2（`wasip2`）は Component Model バイナリと WIT インターフェース（`wasi:cli` や `wasi:filesystem` など）を要求する。

## `mimoid` で採り得るアーキテクチャと実装方針

### 段階的な IR パイプライン案

LLVM を使わずに純粋関数特化と 7 ターゲット対応を両立させるには、責務を 3 層の IR に分ける構成が考えられる（推測を含む設計案）。

1. **高レベル純粋関数 IR（型付き A-Normal Form である Typed ANF、または明示的エフェクト付き Core IR）**:
   - カリー化、ADT、クロージャ、遅延サンク、およびエフェクト行（または可変状態トークン）を保持する。
   - この層で単相化、脱機能化、正格性解析、ワーカー・ラッパー変換、`Case-of-Known-Constructor`、`SpecConstr`、融合変換、および純粋性と停止性属性（`pure`、`total`、`speculatable`）の推論を行う。
2. **中レベルメモリと制御の IR（SSA + MemorySSA + 明示的 RC/GC と計量挿入）**:
   - 値表現を固定幅スカラとヒープ参照へ下げ、Perceus 風の参照カウント再利用解析（またはトレーシング GC 向けセーフポイントとライトバリア省略解析）を適用する。
   - LLVM 由来のパス（SROA、GVN、LICM、IPSCCP、SimplifyCFG による分岐なし化、TailCallElim、DCE）を「不変ヒープは別名衝突で無効化されない」という強い前提で実行する。
   - 必要に応じて Emet 向けステップ計量とスタック深さ検査をこの層で挿入する。
3. **ターゲット別コード生成層（Target Lowering）**:
   - **ネイティブ 4 ターゲット**: `x86_64` と `aarch64` の命令選択とレジスタ割り付けを行い、TCO 対応の呼び出し規約で機械語および ELF または Mach-O オブジェクトファイルを生成する。
   - **WebAssembly 3 ターゲット**: 同じ中レベル IR から Wasm 用の構造化制御フローへ変換し、コア Wasm モジュール（`unknown-unknown` および `wasip1`）および Component Model（`wasip2`）へ出力する。補助クレートをネイティブ側だけに使うか、すべて Rust で自前実装するかは、依存関係と TCO および GC 制御の自由度を踏まえて ADR で決定する。

### Rust での自前実装と最小依存の観点

`mimoid` 自身を Rust で実装し、7 ターゲットすべてでコンパイラライブラリ本体がビルドできるようにする場合、外部 C/C++ ライブラリ（LLVM 本体など）へ依存しない純粋 Rust 構成が大きな強みとなる。
純粋 Rust であれば `wasm32-unknown-unknown` や `wasm32-wasip2` ターゲット上でも `mimoid` コンパイラ自身（あるいはブラウザやプラグイン内での JIT/AOT 前段）を動かせる可能性が開ける。

一方で、ネイティブ命令選択、レジスタ割り付け、ELF と Mach-O のリンカ連携、DWARF デバッグ情報、および Wasm Component エンコードをすべて一から組むと工数が膨大になる。
そのため、開発初期は「中レベル SSA までの純粋特化最適化器と、ターゲット別バックエンドの最小垂直スライス（例：`aarch64-apple-darwin`、`x86_64-unknown-linux-gnu`、`wasm32-wasip1`、`wasm32-wasip2` で Emet サブセットを実行）」から始め、各ターゲットの命令選択、オブジェクト出力、および Wasm エンコードを必要な機能単位で段階的に実装および検証する進め方が現実的である。

### 今後 ADR として起票すべき主要論点

設計に着手する際は、以下の項目を個別の ADR として順次決定する。

1. **コア IR と中レベル SSA IR の表現形式**（ANF や CFG-SSA や Sea-of-Nodes、および純粋性と停止性とトラップ有無の型や属性体系）。
2. **メモリ管理戦略**（Perceus 風の循環対応参照カウントとトレーシング GC の比較、および WasmGC と線形メモリの選択）。
3. **ネイティブおよび Wasm コード生成基盤**（完全自前コード生成と補助クレート利用の境界、TCO とカスタム呼出規約）。
4. **Emet、Haskell、Scala のフロントエンド接続境界**（Emet `Core` の直接取り込み形式、任意精度整数と有理数のランタイム、決定論的ステップ計量の ABI、および Scala 可変状態の隔離方法）。
5. **効果測定とベンチマーク基準**（分岐数、分岐予測ミス、命令数、割り当て量、およびコンパイル時間の計測対象と予算）。

## 参考文献

- `tett23/golem` 一次情報: `docs/roadmap.md`, `docs/adr/0160-emet-function-language-core.md`, `docs/adr/0161-emet-requirements-and-driver-handlers.md`, `docs/golem-emet/specifications.md`, `modules/golem-emet/src/Golem/Emet/{Core,Types,Check,Eval,Prim,Host,IR,Gm}.hs`, `modules/golem-eval/src/Golem/Eval/{Expr,Value}.hs`
- GHC WebAssembly Backend / STG / Cmm: <https://www.haskell.org/ghc/>
- WebAssembly Tail Call Proposal / WasmGC / WASI 0.2（Component Model / Canonical ABI）: <https://github.com/WebAssembly/proposals> / <https://component-model.bytecodealliance.org/>
- Scala Native NIR: <https://scala-native.org/>
