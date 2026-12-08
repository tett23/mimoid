# `mimoid` 最適化コンパイラバックエンド仕様案

本文書は、[LLVM の最適化手法と純粋性と可変性制限による高速化の調査](llvm-optimizations-and-purity.md)、[対象言語とバックエンド構成の調査](target-languages-and-backend-architecture.md)、および [最適化手法の考案と LLVM パスの取捨選択に関する調査](optimization-techniques-and-llvm-triage.md) の結果に基づき、`mimoid` の中間表現（IR）、最適化パイプライン、フロントエンド接続境界、およびターゲットコード生成の設計仕様案を定義する。
本文書は `docs/research/` に置く仕様案であり、実装に向けた規範的な決定は今後の ADR（`docs/adr/`）および `docs/specifications.md` にて個別に確定する。

## 設計目標と基本原則

`mimoid` は純粋関数型言語の特性を軸に分岐と投機的実行の負荷を削り、LLVM 非依存の純粋 Rust 実装として 7 つの第 1 級ターゲットへ同一の最適化基盤を提供する。
この目的のため、仕様案全体を通じて次の 5 つの原則を置く。

1. **純粋第一級と不変既定**: 値とヒープオブジェクトは既定で不変とし、可変状態と外部副作用は明示的なエフェクト境界の内側へ閉じ込める。
2. **純粋性と停止性の分離**: 副作用がないこと（`PartialPure`）と、トラップや非停止を起こさず投機実行や削除が安全であること（`TotalPure`）を IR の属性として厳密に区別する。
3. **2 段階 IR による責務分離**: 高レベル関数型最適化は型付き ANF と Join Point から成る `mCore` で完結させ、参照カウント、ループ化、ベクトル化、および低レベルスカラ最適化は SSA 形式の `mSSA` で行う。
4. **Perceus と再利用（FBIP）の主軸化**: トレーシング GC のライトバリア分岐を避けるため、借用推論とドロップ直後の破壊的再利用を伴う決定論的参照カウントを既定のメモリ管理とする。
5. **相互末尾呼び出しの第一級保証**: 末尾呼び出し最適化（TCO）を最適化の任意オプションではなく、バックエンドの呼び出し規約と IR 構造が保証する不変条件として扱う。

## パイプライン全体構成

`mimoid` のコンパイルパイプラインは、フロントエンド変換アダプタと 3 つのバックエンド層から構成する。

```mermaid
flowchart TD
    F1["Emet Core\n(型クラス / 依存型 / Algebraic Effect)"] --> L1
    F2["GHC Core / STG"] --> L1
    F3["Scala NIR"] --> L1

    L1["Layer 1: mCore\nTyped ANF + Join Points + Purity Lattice\n(Phase 1: 単相化 / 消去 / Effect低下 / SpecConstr / Aegraph)"]
    L1 -- "Phase 2: 表現低下, Borrow 推論, Perceus RC 挿入" --> L2

    L2["Layer 2: mSSA\nCFG-SSA (Block Args) + 隔離 MemorySSA\n(Phase 3: TailToLoop / GVN / If-Convert / Vectorize)"]
    L2 -- "Phase 4: 計量統合, ABI アダプタ生成" --> N1
    L2 -- "Phase 4: 計量統合, ABI アダプタ生成" --> W1

    N1["Layer 3a: Native\nx86_64 / aarch64\n(ELF / Mach-O, TailCC)"]
    W1["Layer 3b: WebAssembly\nunknown / wasip1 / wasip2\n(Stackifier, return_call, Linear RC)"]
```

コンパイラ本体は外部 C/C++ ライブラリ（LLVM を含む）に依存しない純粋 Rust ライブラリとして設計し、ホスト環境だけでなく WebAssembly ターゲット上でもコンパイル前段を実行可能な構成を目指す。

## Layer 1: 高レベル純粋 IR（`mCore`）仕様案

`mCore` はフロントエンドの型検査済み表現を受け取り、高レベルの関数型最適化を行うための型付き A-Normal Form（Typed ANF）ベースの IR である。

### 型体系

`mCore` の型は、値表現の大きさと可変性の有無を明確に分離する。

| 分類 | 型表現 | 説明 |
| --- | --- | --- |
| 固定幅スカラ | `Bool`, `Char`, `I8..I64`, `U8..U64`, `F32`, `F64`, `Unit` | レジスタまたは Wasm スタック上の非ボックス化スカラ値 |
| 任意精度数値 | `ExactInt`, `ExactRat` | Emet の $2^{4096}$ 未満数値など。低下時にタグ付き Small-Int とヒープ表現のハイブリッドへ展開する |
| 直積と直和 | `Tuple(T...)`, `Adt(Id, Variants)` | 不変のタプルおよび代数的データ型。非ボックス化候補として表現サイズを保持する |
| 不変列 | `Slice<T>`, `ImmBytes` | 文字列や不変配列のスライスおよび参照共有ビュー |
| 関数と遅延 | `Fn(Args -> Ret, Purity, Effects)`, `Thunk<T, CycleMode>` | 直接呼び出し可能関数、クロージャ、および明示的遅延計算 |
| 隔離可変と効果 | `MutCell<T>`, `EffectToken<Row>` | `MutOrHostEffect` の内側だけで操作を許す可変参照と線形効果トークン |
| 消去項と証明 | `Erased`, `Assume(Constraint)` | 依存型から引き継ぐ実行時ゼロサイズ項および不変条件制約 |
| 継続と証拠 | `Evidence<Eff>`, `Cont<A, B>` | Algebraic Effect のハンドラ証拠と限定継続クロージャ |

### 構文要素と Join Point

`mCore` の式はすべての部分式が変数に束縛される ANF 形式を採り、評価順序を構文上固定する。

- **`Let(x, e1, e2)`**: `e1` を正格評価して `x` に束縛し、`e2` を評価する。
- **`LetThunk(x, cycle_mode, e1, e2)`**: `e1` を遅延サンクとして割り当て、初回 `Force(x)` 時に評価してメモ化する。`cycle_mode` が `StrictCycleError`（Emet `where` 向け）のとき自己参照をエラーとして扱い、`Blackhole`（Haskell 向け）のときは停止しない計算として扱う。
- **`Join(j, params, body, cont)` と `Jump(j, args)`**: 末尾位置にある制御合流点（Join Point）を関数束縛と同等の語彙で表す。`Jump` はスタックフレームを積まない局所分岐であり、`Case` 内の重複コードを合流させつつ末尾呼び出し性を保つ。
- **`Case(scrutinee, alts, default)`**: コンストラクタタグ、リテラル、または Small-Int タグによる網羅的分岐を行う。
- **`App(callee, args)` と `TailApp(callee, args)`**: 関数適用と明示的な末尾呼び出し。相互再帰を含む末尾位置は必ず `TailApp` として表現する。
- **`Prim(op, args)` と `EffectOp(token, op, args)`**: 純粋プリミティブ演算およびホストエフェクト境界を伴う操作。
- **`Perform(eff, op, args)` と `Handle(body, eff, handlers, ret_clause)`**: ユーザー定義 Algebraic Effect の発生とハンドラ境界。`handlers` は `resume` の利用形態により `TailResumptive`、`Abortive`、または `GeneralCont` へ分類し、最適化パスで対応する計算表現へ低下させる。
- **`Assume(pred, body)`**: 依存型の添字制約や証明型から抽出した不変条件（例：`n > 0`、`i < len`）。実行命令は生成せず、`mSSA` の `ConstraintElimination` へ引き渡す。

### 純粋性、停止性、およびエフェクトの 4 段階階層

`mCore` のすべての関数とプリミティブ演算には、次の 4 段階の純粋性属性（Purity Lattice）のどれか一つを付与する。

| 属性 | 書き込みと I/O | トラップ、非停止、循環エラー | DCE（未使用削除） | CSE（重複統合） | 投機移動（未到達分岐前） | 分岐なし化（`select` 化） |
| --- | --- | --- | --- | --- | --- | --- |
| `TotalPure` | なし | 起こさない（有限時間停止を保証） | 可 | 可 | 可 | 可 |
| `PartialPure` | なし | 起こし得る（ゼロ除算、範囲外、循環、上限超過） | 不可（または厳密互換外のみ要証明） | 支配領域内で可 | 不可（必ず到達する位置のみ可） | 条件付き不可 |
| `ReadOnlyEffect` | 読取のみ | 起こし得る | 不可 | 不変区間内で可 | 不可 | 不可 |
| `MutOrHostEffect` | あり | 起こし得る | 不可 | 不可 | 不可 | 不可 |

手続き間解析はこの属性をボトムアップの不動点計算で伝播し、ある関数内のすべての式が `TotalPure` かつ再帰の減少尺度が静的に確認された場合、その関数自体を `TotalPure` へ昇格させる。
また、ユーザー定義 Algebraic Effect を処理する `Handle` 式は、その内部のハンドラ実装が外部 I/O や `MutOrHostEffect` を含まず当該エフェクト行を閉じた場合、外側から見て `TotalPure` または `PartialPure` へ純粋性を回復（Effect Masking）する。

## Layer 2: 中レベル SSA IR（`mSSA`）仕様案

`mSSA` はターゲット非依存の低レベル最適化とメモリ管理の明示化を行う制御フローグラフ型 SSA（CFG-SSA）である。

### ブロック引数形式とメモリ分離

制御フローは基本ブロックのグラフで表し、LLVM の `phi` 命令の代わりにブロック引数（Block Arguments）を採用する。
ブロック終端命令は `Br`、`CondBr`、`Switch`、`TailCall`、`Return`、`Trap` の 6 種とする。

ヒープ参照は型レベルで 2 系統に分離する。
第一は **不変参照（`ImmRef<T>`）** であり、初期化後に内容が書き換わらないため、ロード命令は不変ロードとして扱われ、`AliasAnalysis` および `MemorySSA` の追跡対象から除外される。
第二は **隔離可変参照（`MutRef<T>`）** であり、`EffectToken` を受け取る関数内にのみ出現を許し、この参照に対する読み書きだけに局所的な `MemorySSA` を構築する。

### Perceus 参照カウントと借用命令

`mSSA` では自動 GC の暗黙ルート追跡を置かず、すべてのヒープオブジェクト寿命を次の明示命令で表現する。

- **引数所有権モード（`Owned` / `Borrowed`）**: 関数引数が所有権を受け取るか（呼び出し先が `drop` 責務を負う）、読み取り専用の借用か（呼び出し元が寿命を保証し `dup`/`drop` を省く）をシグネチャに持たせる。
- **`dup(r)`**: 参照 `r` の参照カウントを 1 増やす。`Small-Int` 即値タグの場合は何もしない分岐をインライン展開する（または型情報で完全省略する）。
- **`drop(r)`**: 参照 `r` の参照カウントを 1 減らし、`0` になったときフィールドを再帰的に `drop` して領域を解放する。
- **`drop_reuse(r) -> ReuseToken?`**: `r` の参照カウントが `1` であればフィールドを `drop` した上で領域を解放せず再利用トークンとして返し、`1` より大きければ通常 `drop` して無効トークンを返す。
- **`alloc_reuse(token, size, ctor)`**: `token` が有効ならメモリを割り当て直さずその場へ `ctor` とフィールドを書き込み（FBIP）、無効なら新規確保する。

### Small-Int ハイブリッドと不変メタデータ通過

任意精度数（`ExactInt` / `ExactRat`）の `mSSA` 表現は、既定で 64 ビットワードのタグ付き表現（ポインタ下位ビットまたは最下位ビットを利用）とする。

- **最下位ビット `0`**: 上位 63 ビットを符号付き整数即値（範囲 $-2^{62} \dots 2^{62}-1$）として扱う。
- **最下位ビット `1`**: 上位ビットをタグ付きヒープヘッダへの `ImmRef` ポインタ（多倍長整数または有理数分子分母ペア）として扱う。

範囲解析で演算結果が 63 ビットに収まることが静的に確定した式は、タグ付けとオーバーフロー分岐を持たない生の `I64` 演算へ低下させる。
また、Emet の `Carried` 退避データのように関数本体が内部を読まない不透明パラメータは、コピーや再構築を行わず `Borrowed` の `ImmRef` としてそのまま通過させる。

## 最適化パイプライン仕様案

最適化パイプラインは 4 つのフェーズを順に実行する。

| フェーズ | IR 層 | 主な最適化パス | 目的と LLVM 取捨選択の位置づけ |
| --- | --- | --- | --- |
| Phase 1 | `mCore` | 1. 事前正規化、依存型消去（`Erased` 除去と `Assume` 抽出）、およびローカル簡約<br>2. 型クラス辞書展開、選択的単相化、脱機能化、および Call Arity<br>3. Algebraic Effect 分類と低下（Tail-Resumptive 直接化、Abortive 直和化、GeneralCont CPS 化）と Effect Masking<br>4. 需要解析と正格化（不要 `LetThunk` 削除）<br>5. Worker-Wrapper 変換と非ボックス化<br>6. `SpecConstr` と `Case-of-Known-Constructor`<br>7. 限定スコープ Aegraph（融合変換と代数簡約）<br>8. `FloatOut` / `FloatIn` と純粋性再推論 | 関数型特有の分岐、辞書ルックアップ、および間接ジャンプを消滅させる中核段階。LLVM の `ArgumentPromotion`、`CoroSplit`、および汎用 `FunctionSpecialization` を置換し、相順序問題を Aegraph で吸収する |
| Phase 2 | `mCore` → `mSSA` | 1. ANF と Join Point の CFG-SSA 化<br>2. Small-Int 範囲特化低下と非ボックス化展開<br>3. Borrow 推論（関数境界の `dup`/`drop` 省略）<br>4. Perceus `dup`/`drop` 挿入と Drop-Guided Reuse（FBIP）<br>5. `MutOrHostEffect` 境界のみへの局所 `MemorySSA` 構築 | 高レベル意味論を破壊せず、GC ライトバリアや大域エイリアス解析に依存しない決定論的メモリ管理へ落とす |
| Phase 3 | `mSSA` | 1. 自己末尾再帰のループ変換（TailToLoop）<br>2. 不変前提 `EarlyCSE` / `GVN` と `IPSCCP`<br>3. `InstCombine` / `Reassociate` / `ConstraintElimination`<br>4. `SimplifyCFG`（`TotalPure` 式の `select` 化）と `SpeculativeExecution`<br>5. `JumpThreading` / `DFAJumpThreading`<br>6. `LICM` / `LoopRotate` / `IndVarSimplify` / `SimpleLoopUnswitch` / `LoopIdiomRecognize`<br>7. `LoopVectorize` / `SLPVectorizer` / `VectorCombine`<br>8. `DeadArgElim` / `MergeFunctions` / `ADCE` | LLVM から採用および再設計したスカラとループ最適化を実行する。`LoopVersioning` と全プログラム `AliasAnalysis` は不採用とし、実行時エイリアス検査分岐なしでベクトル化とコード移動を行う |
| Phase 4 | `mSSA` → Target | 1. 計量コードの挿入またはループ集約（有効時）<br>2. スタック深度検査と非末尾呼び出し深度計量<br>3. ターゲット固有表現（`TailCC`、分岐なし命令、Wasm 構造化制御）への低下 | ターゲット制約と決定論的資源計量を満たす最終出力へ変換する |

Phase 1 と Phase 3 の一部（インライン後の `SpecConstr` 再適用や、ループ化後の `SimplifyCFG`）は、変更が収束するか設定反復上限に達するまで軽量に反復できる構成とする。

## 初期 3 言語のフロントエンド接続仕様案

### Emet（`tett23/golem`）

Emet フロントエンドは `tett23/golem` の `Core`（`CFun`、`CBind`、`CExpr`、`CPat`）と、今後追加される型クラス、依存型、およびユーザー定義の任意の Algebraic Effect を含む拡張構文を入力として受け取る。

```mermaid
flowchart LR
    H["Handle / Perform\n(ユーザー定義 Effect)"] --> C{"resume の位置と回数"}
    C -- "末尾で 1 回のみ" --> TR["Tail-Resumptive\n直接呼び出し / 状態引数化\n(継続捕捉なし)"]
    C -- "呼ばない" --> AB["Abortive\n直和型 Result 早期脱出"]
    C -- "非末尾または複数回" --> GC["General / Multi-Shot\nCPS 限定継続 + Perceus dup"]
    TR --> M["Effect Masking\n閉じた pure ハンドラなら TotalPure / PartialPure へ回復"]
    AB --> M
    GC --> M
```

- **評価戦略の写像**: 関数引数は左から右へ `Let` で正格束縛し、`&&` と `||` のみ `Case` に展開して短絡評価を保つ。`where` 内の 0 引数 `CBind` は初期状態で `LetThunk(StrictCycleError)` に変換し、Phase 1 の需要解析で必ず到達かつ自己循環しないことが証明されたものだけ正格 `Let` へ昇格させる。自己循環の可能性がある束縛には `Pending | Busy | Done` 相当の状態検査を残し、循環時のエラー `E04102` を保存する。
- **型クラスの扱い**: `class` と `instance` による制約付き多相関数は、フロントエンドの型推論および整合性検査後に辞書構造体引数渡しへ脱糖して `mCore` へ渡す。静的型が確定した呼び出しでは Phase 1 の単相化と `SpecConstr` により辞書構造体を解体し、実行時コストゼロの直接呼び出しへ展開する。
- **依存型の扱い**: 値添字付きデータ型、依存関数型、および証明項は型検査と全域性検査を終えた時点で `Erased` として消去し、添字や精製条件から導かれる等式および不等式（例：`n > 0`、`xs` の長さ一致）だけを `Assume` ノードとして `mCore` へ残す。`mSSA` の `ConstraintElimination` はこの `Assume` を使って配列境界検査やゼロ除算検査の分岐を削除する。
- **ユーザー定義 Algebraic Effect の扱い**: Emet 既存の開いた行多相 `< ... | r >` 上でユーザーが定義した任意の `effect` と `handle` を `Perform` / `Handle` として受理する。Tail-Resumptive ハンドラ（`State` や `Reader` 等）は継続オブジェクトを作らず状態引数の直接受け渡しへ変換し、一般ハンドラ（`Choice` 等）は CPS 継続クロージャへ低下させて Perceus RC で複数回 `resume` 時の共有を管理する。なお、外部 I/O（`File.read` や `Host.*`）はユーザー定義ハンドラで偽装できない組み込みホスト効果行（`ReadOnlyEffect` / `MutOrHostEffect`）として別枠で保護する。
- **任意精度数とサイズ上限**: `Nat <: Int <: Rat`（$2^{4096}$ 未満）は `ExactInt` / `ExactRat` に写像し、Small-Int 範囲外ではランタイム多倍長ヘルパへ切り替える。オーバーフロー時は $2^{4096}$ 制約に基づくエラーを返す。リストと文字列の生成プリミティブは ADR 0223 に従い、構築前に生成サイズを計算して残余ステップ上限と照合する。
- **エフェクト境界**: `File.read`（引数リテラル限定、最大 64 MiB）と `Inline.spanOf` / `Block.spanOf` 等の環境参照は `ReadOnlyEffect` として扱い、診断追記（`unknownEmojiShortcode` 等）と `Host.*` 同梱コマンドエフェクトは `MutOrHostEffect` として直列化する。
- **決定論的計量モード**: コンパイルオプションで次の 2 モードを切り替えられるようにする。
  - `ExactMetered`: 既存の CEK 抽象機械（`Eval.hs`）と同一のステップ消費単位、`stepLimit`（通常 `100,000,000` `Int64`、フィルタ `min(Int64::MAX, 100,000,000 + 10,000 * bytes)`）、および非末尾呼び出し深さ上限 `10,000`（`E04101`）を厳密に保持する。このモードではステップ消費位置をまたぐコード移動やステップ消滅を伴う融合を無効化し、高速化を非ボックス化、Small-Int 即値化、Perceus 再利用、ディスパッチ解消、および分岐なし命令選択で達成する。
  - `AggregatedMetered`: 純粋式の融合や DCE を全面許可した上で、ループ先頭、関数入口、および再帰呼び出し境界に重み付きステップ加算を集約する。無限計算の停止保証を維持しつつ、計量分岐そのものの回数を大幅に削減する。

### Haskell（GHC Core / STG 相当）

Haskell フロントエンドは GHC Core（System FC）または STG 相当の入力を受け、次の境界で `mCore` へ写像する。

- すべての遅延式は初期状態で `LetThunk(Blackhole)` に写像し、GHC 側の需要解析情報がある場合はそれを取り込んで `mCore` の `TotalPure` / `PartialPure` および正格 `Let` へ直接変換する。
- 型クラス辞書は通常レコード引数として受け取り、Phase 1 の単相化と脱機能化および `SpecConstr` によって静的ディスパッチへ解決する。
- `IO` および `ST` モナドの実世界トークン（`State# s`）は `EffectToken` と `MutOrHostEffect` へ変換し、`MutVar#` や可変配列操作だけを隔離領域内の `MutRef` として扱う。

### Scala（Scala Native NIR 相当）

Scala フロントエンドは Scala Native の NIR 相当の高レベル SSA 入力から構築する。

- `case class`、不変コレクション、および副作用を持たない純粋メソッドは `ImmRef` と `TotalPure` / `PartialPure` へ分類し、非エスケープ領域にある一時オブジェクトは `mCore` の非ボックス化と `SROA` 相当変換で消滅させる。
- `var` フィールド、可変配列、および動的例外送出は `MutOrHostEffect` 境界に閉じ込め、局所 `MemorySSA` の対象に限定する。
- 例外処理はゼロコスト巻き戻しテーブルに頼らず、境界内の直和型戻り値（成功値または例外オブジェクト）へ変換し、呼び出し元のハンドラが存在しない関数では `TotalPure` / `PartialPure` の高速経路を保つ。

## 第 1 級ターゲット 7 環境のコード生成仕様案

### 共通の呼出規約方針

`mimoid` が生成するモジュール内部の関数呼び出しには、プラットフォーム標準の C ABI とは別の **内部末尾呼び出し規約（`TailCC`）** を用いる。
`TailCC` は引数渡しに十分なレジスタを割り当て、呼び出し先がスタックフレームを安全に再利用（引数領域のサイズ調整または末尾ジャンプ時のリターンアドレス保持）できる規約とする。
外部ホストや標準ライブラリ、および WASI 境界と接するエクスポート関数およびインポートラッパのみ、プラットフォーム標準 ABI（System V AMD64、AAPCS64、Darwin ARM64、または Wasm C/Component ABI）との変換アダプタを生成する。

### ネイティブ 4 ターゲット

対象は `x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-gnu`、`aarch64-apple-darwin` の 4 環境である。

- **分岐なし命令選択**: `mSSA` の `select` 命令は `x86_64` では `cmov` へ、`aarch64` では `csel` へ優先して割り当て、分岐予測ミスの発生源を削減する。
- **相互末尾呼び出し**: `TailCall` 命令はスタックフレームを破棄して無条件ジャンプ命令（`jmp` / `b`、または間接ジャンプ）へ低下させ、非末尾呼び出し（`Call`）だけがフレーム深度を増やす。
- **バイナリ出力形式**: Linux 向けには ELF64 オブジェクト、macOS 向けには Mach-O オブジェクトを出力する。`x86_64-unknown-linux-musl` ではスレッドローカル記憶域（TLS）モデルと完全静的リンク互換のシンボル配置を満たす。

### WebAssembly 3 ターゲット

対象は `wasm32-unknown-unknown`、`wasm32-wasip1`、`wasm32-wasip2` の 3 環境である。

- **構造化制御フロー変換**: `mSSA` の CFG を Stackifier 系アルゴリズムによって Wasm の構造化制御構文（`block`、`loop`、`if`、`br`、`br_if`、`br_table`）へ変換する。
- **末尾呼び出しの実現**: Wasm Tail Call 拡張（`return_call` および `return_call_indirect`）を既定の出力とし、Tail Call 拡張を持たない環境向けには同一モジュール内ループトランポリンへフォールバックできる生成フラグを備える。
- **メモリ管理と WASI 境界**: ヒープ管理は線形メモリ（Linear Memory）上の Perceus 参照カウントを主軸とする。これにより `wasm32-unknown-unknown`、`wasip1`、`wasip2` の 3 ターゲットで単一のヒープ表現とコード生成ロジックを共有でき、`wasip2`（Component Model）の Canonical ABI 境界で必要になる線形メモリと WIT 値（`string`、`list`、`record`、`variant`）の受け渡しも変換コスト最小で接続できる。なお、将来 WasmGC を別途ターゲットとする場合は別の出力バックエンドとして追加する。

## 検証仕様案と性能評価基準

本仕様案を段階的に実装する際は、以下の正しさ検証と性能計測を必須のゲートとして組み込む。

### 正確性検証

1. **IR 不変条件検証器**: `mCore` および `mSSA` の各最適化パスの前後で、型整合性、SSA 支配木規則、純粋性階層違反の移動禁止（例えば `PartialPure` が未到達分岐前へ移動されていないか）、および Perceus の所有権収支を自動検証する。
2. **Differential Testing（Emet 基準）**: 同一の Emet プログラムを `tett23/golem` の `Eval.hs`（参照系）と `mimoid`（`ExactMetered` モード）で実行し、戻り値、発生エラーコード（`E04100`, `E04101`, `E04102` 等）、および消費ステップ数の一致をランダム生成ケースを含めて比較する。
3. **メモリ安全性と TCO 検証**: デバッグビルドのランタイムで参照カウントのアンダーフロー、解放後参照、およびプロセス終了時のヒープリークゼロを検査し、100,000 回以上の相互再帰テストでスタック消費量が増えないことを確かめる。

### 性能評価の主要指標

可変性制限による高速化仮説を定量的に実証するため、ベンチマーク群（木構造操作、リストおよび文字列パイプライン処理、Emet ドキュメントフィルタ、遅延サンク多用処理、および混合可変ワークロード）に対し次の指標を計測する。

- **実行時指標**: 実行時間、実行された総機械語命令数、実行された条件分岐数および間接分岐数、分岐予測ミス数（ハードウェアパフォーマンスカウンタによる計測）、ヒープ割り当て回数と総割り当てバイト数。
- **コンパイル時指標**: 各最適化フェーズのコンパイル時間とメモリ使用量（将来 `docs/budgets.md` への予算登録を検討する対象）。

## 未決事項（今後の ADR で確定すべき論点）

本仕様案を実装へ移す前に、次の項目を個別の ADR として決定する必要がある。

1. **ターゲットコード生成の実装境界**: ネイティブ（`x86_64` / `aarch64`）の命令選択、レジスタ割り付け、ELF/Mach-O 出力、および Wasm エンコードについて、純粋 Rust の既存クレート（例：`object`、`regalloc2`、`wasm-encoder` など）をどこまで利用し、どこからを完全自前実装とするか。
2. **Emet 既定計量モードの位置づけ**: `ExactMetered` と `AggregatedMetered` のどちらを `mimoid` の Emet 向け既定モードとするか、および `tett23/golem` 側の ADR で許容される計量誤差の契約。
3. **循環データ構造への対処**: Haskell の自己参照遅延データや Scala の可変循環参照に対し、Perceus 参照カウントの補助としてバックアップ循環回収器を持つか、あるいは対象型の使用境界で隔離するか。
4. **Small-Int タグ配置の細部**: ポインタ最下位ビット `0` を即値整数、`1` をヒープ参照とする方式（または逆配置や NaN-boxing との比較）と、Wasm32（32 ビットポインタ）における即値幅（31 ビット整数か 64 ビット値表現か）の選定。
5. **ベンチマークスイートと性能予算値**: 比較対象（Emet CEK インタプリタ、GHC `-O2`、Scala Native、あるいは同一アルゴリズムの LLVM `-O2` 出力）と目標改善率の数値化。
