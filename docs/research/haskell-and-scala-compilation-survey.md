# Haskell と Scala のコンパイル実現要件と公式コンパイラ調査

本調査は、`mimoid` で **Haskell** および **Scala** の実プログラムをコンパイルから実行まで導くために必要な言語・中間表現（IR）・ランタイム・標準ライブラリ要件を洗い出し、両言語の公式コンパイラおよび関連ツールチェインの内部構造を一次ソースに基づいて整理した記録である。
既存の [対象言語とバックエンド構成の調査](target-languages-and-backend-architecture.md) および [mimoid 最適化コンパイラバックエンド仕様案](backend-specification-draft.md) では両言語を主にフロントエンド接続候補として位置づけたが、本文書では実働バイナリ生成までの障壁、接続境界のトレードオフ、および段階的立ち上げ手順を具体化する。

調査は、`ghc/ghc`（ローカル確認ツールチェイン `ghc 9.14.1`）、`haskell-wasm/ghc-wasm-meta`、`scala/scala3`（`scalac 3.5.1`）、および `scala-native/scala-native` のソースコードと実機ダンプ出力を一次情報として行った。

---

## 1. 全体像と接続境界の設計問題

Emet、Haskell、Scala の 3 言語を共通バックエンド `mimoid` へ接続する際、最も大きな設計分岐は「公式コンパイラのどのフェーズ出力を受け取り、公式ランタイム（RTS / `nativelib`）のどの責務を `mimoid` 側へ引き取るか」である。
Haskell と Scala はどちらも、構文解析と型検査だけでなく大規模な脱糖（desugaring）・暗黙引数解決・最適化・クロージャ表現変換をフロントエンドに内包しているため、ソースコードからの独自パーサ実装は現実的ではない。

```mermaid
flowchart LR
    subgraph Haskell["Haskell (GHC 9.14.1)"]
        direction TB
        H_SRC["Haskell Source"] --> H_FC["Typecheck + Desugar"]
        H_FC --> H_CORE["GHC Core (System FC)"]
        H_CORE --> H_OPT["core2core (-O, Strictness/CPR)"]
        H_OPT --> H_PREP["CorePrep -> CoreToStg -> StgUnarise"]
        H_PREP --> H_STG["Post-Unarise STG"]
    end

    subgraph Scala["Scala 3 (scalac 3.5.1 + Scala Native)"]
        direction TB
        S_SRC["Scala 3 Source"] --> S_TYPER["Parser -> Typer -> PostTyper"]
        S_TYPER --> S_TASTY["Pickler (.tasty)"]
        S_TASTY --> S_TRANS["~70 Lowering Phases (Inlining, PatternMatcher, Erasure, Mixin, LambdaLift, Flatten)"]
        S_TRANS --> S_NIR["GenNIR (.nir)"]
    end

    H_OPT -. "選択 A: LatePlugin / .hi extra_decls" .-> M_CORE["mimoid mCore"]
    H_STG -. "選択 B: STG 接続" .-> M_CORE
    S_TRANS -. "選択 C: scalac Plugin" .-> M_CORE
    S_NIR -. "選択 D: .nir 直接読込" .-> M_CORE

    M_CORE --> M_SSA["mimoid mSSA"]
    M_SSA --> M_RT["mimoid Runtime (GC/RC, Thunk, EH, Green Thread, Primops)"]
```

上の構成が示すとおり、Haskell では Core と STG のどちらで接続するか、Scala では `.tasty`・`scalac` プラグイン・`.nir` のどれを入力とするかによって、`mimoid` 側が再実装すべき変換量と最適化の余地が大きく変わる。

---

## 2. 公式 Haskell コンパイラ（GHC）と RTS の調査

GHC のコンパイルパイプラインとランタイム契約を `ghc/ghc` および実機 `ghc 9.14.1` から調査した結果、フロントエンド側の中間表現は簡潔である一方、ランタイム（RTS）とプリミティブ演算（primop）が極めて広範な責務を担っていることが分かった。

### 2.1 GHC のコンパイルパイプラインと中間表現

GHC は型検査・型クラス辞書渡し・パターンマッチ脱糖を終えた後、全プログラムを明示的型付き中間言語 **GHC Core** へ落とす。
`compiler/GHC/Core.hs` における `Expr b` は `Var`、`Lit`、`App`、`Lam`、`Let`（`NonRec` / `Rec`）、`Case`、`Cast`（`newtype` や GADT 変換を担う `CoercionR`）、`Tick`、`Type`、`Coercion` の 10 コンストラクタのみで構成される。

`compiler/GHC/Core/Opt/Pipeline.hs` の `core2core` は一連の単純化・特殊化・正格性解析（`DmdAnal` / Worker-Wrapper 変換）を反復適用し、最終簡約済み Core（Tidy Core）を生成する。
実機 `ghc 9.14.1` に `-O -fwrite-if-simplified-core -ddump-simpl` を与えて確認すると、単純な加算関数でさえワーカー引数のアンボックス化（`Int#` と `+#`）、ボックス化解除済みリテラル（`42#`）、および `newtype` の `cast <Co:...>` を伴う Tidy Core へ整理され、その簡約済み Core がインターフェースファイル `.hi`（`mi_extra_decls`）へ書き出される。

コード生成直前では `compiler/GHC/Driver/Main.hs` の `corePrepPgm`、`coreToStg`、`stg2stg`（`compiler/GHC/Stg/Pipeline.hs`）が次の 3 段階の重要な低水準化を完了する。

| パス | 場所 | 変換内容 |
| --- | --- | --- |
| `corePrepPgm` | `GHC/Driver/Main.hs` | 関数・コンストラクタ・primop の飽和適用化、ANF（A-Normal Form、ネスト式の平坦化）変換、CAF（Constant Applicative Form、トップレベル定数サンク）整理 |
| `coreToStg` | `GHC/Driver/Main.hs` | Core 式から自由変数を明示した STG クロージャ・Join Point（`StgLetNoEscape`）への変換 |
| `stg2stg` (`StgUnarise` 等) | `GHC/Stg/Pipeline.hs` | `Void#` 引数の除去、unboxed tuple / sum の平坦化、依存順ソート、タグ推論（`inferTags`） |

STG（`compiler/GHC/Stg/Syntax.hs`）の右辺 `StgRhsClosure` は `UpdateFlag`（`ReEntrant`、`Updatable`、`SingleEntry`）を持ち、どの束縛がサンク（遅延評価クロージャ）として更新を必要とし、どれが単一評価または再入可能関数であるかをすでに区別している。
さらに `GHC/Driver/Backend.hs` が抽象化するバックエンド群には `ncgBackend`（ネイティブコードおよび WebAssembly NCG）、`llvmBackend`、`jsBackend`（STG を直接消費する `stgToJS`）、`viaCBackend`、`interpreterBackend`（GHCi 用バイトコードオブジェクトである `BCOs`）が存在する。

### 2.2 GHC プラグインと Core 抽出境界

GHC を外部バックエンドのフロントエンドとして使うための公開接点は `compiler/GHC/Driver/Plugins.hs` の `Plugin` レコードに集約されている。
主要な接続点は 3 系統に分かれる。

- **`installCoreToDos :: CorePlugin`**: `core2core` の最適化パス列へプラグインを挿入でき、最適化済み Core の読み取りや独自 Core 変換の実験に適する。
- **`latePlugin :: LatePlugin`（GHC 9.10 以降）**: インターフェースファイル生成およびレイトコストセンタ挿入の完了後に呼ばれ、`CgGuts`（モジュール名・Tidy Core 束縛・`TyCon`・FFI スタブ情報）を受け取るため、`.hi` 出力や通常の Core 最適化へ副作用を与えない。
- **`-fwrite-if-simplified-core`（`.hi` 経由抽出）**: `GHC/Driver/Main.hs` の `loadByteCode` が `mi_extra_decls` から `WholeCoreBindings` を復元する仕組みを利用し、GHC プラグイン ABI へ深く結合せずにバイナリ `.hi` から Core 群を回収できる。

ただし、`mi_extra_decls` や STG 変換後の構造を取り出す場合でも、GHC 本体のパッケージ単位解決・Template Haskell 展開・FFI C スタブ生成は GHC ドライバ側が担当し、各コンパイル対象のライブラリを特定の GHC バージョン（たとえば 9.14 系）に揃える運用前提が必要になる。

### 2.3 Primop 群と GHC RTS のランタイム契約

Haskell の言語プリミティブと標準ライブラリ（`ghc-prim`、`ghc-bignum`、`ghc-internal`、`base`）は、`compiler/GHC/Builtin/primops.txt.pp` に定義された **37 種のプリミティブ型（`primtype`）** と **574 種のプリミティブ演算（`primop`）** の上で動作する。
`primops.txt.pp` には整数・浮動小数点のアンボックス演算だけでなく、可変配列（`Array#` / `MutableByteArray#`）、可変参照（`MutVar#`）、同期変数（`MVar#`）、Software Transactional Memory（STM）トランザクション変数（`TVar#`）、同期・非同期例外、限定継続（`Continuations`）、弱参照（`Weak#`）、コンパクション領域（`Compact#`）、SIMD ベクタまでが含まれる。

`rts/` 配下のランタイム契約を精査すると、単なる「遅延評価クロージャ」に留まらない以下の機構が RTS と密結合していることが確認できる。

1. **65 種のクロージャレイアウトとポインタタギング**: `rts/include/rts/storage/ClosureTypes.h` は `CONSTR*`、`FUN*`、`THUNK*`、`PAP`、`AP`、`IND`、`BLACKHOLE`、`WHITEHOLE`、スレッド状態オブジェクト（`TSO`）、`STACK`、`MVAR_*`、`TVAR`、`CONTINUATION` など 65 種を定義し、64 ビット環境で下位 3 ビット（32 ビットで 2 ビット）にコンストラクタタグを埋め込んで無用なサンク進入を回避する。
2. **サンク評価・ブラックホーリング・更新プロトコル**: `rts/Updates.h` が規定するとおり、更新可能サンク（`THUNK`）はエントリ時に更新フレーム（`stg_upd_frame` / `stg_bh_upd_frame`）をスタックへ積み、評価中は `BLACKHOLE`（`indirectee` に評価中 `TSO`）へ遷移し、評価完了時に `indirectee` を結果クロージャへ書き換えてインダイレクション（`IND` 相当）化する。既定の遅延ブラックホーリングではマルチスレッド間で同一サンク評価の競合を許容し、`noDuplicate#` が必要時のみ重複を抑止する。
3. **同期・非同期例外とスタック巻戻し**: `rts/Exception.cmm` では `catch#` が `CATCH_FRAME` を積み、`raise#` が `raiseExceptionHelper` でフレームを巻き戻す。途中に `ATOMICALLY_FRAME`（STM）があればトランザクション整合性を検証し、不整合ならアボートして再実行する。さらに `throwTo` による非同期例外配信と `mask#` / `unmask#` が `TSO` の状態フラグとして実装されている。
4. **M:N グリーンスレッド、`Capability`、および STM**: `rts/Capability.h` の `Capability` が仮想マシンレジスタ（`StgRegTable`）、ランキュー、`suspended_ccalls`、世代別 GC の `mut_lists` を保持する。`rts/STM.c` は各 `atomically` ブロックに `TRec` ログを持たせ、楽観的並行制御（`STM_UNIPROC` / `STM_CG_LOCK` / `STM_FG_LOCKS`）を行う。
5. **FFI（`safe` / `unsafe`）と `State# RealWorld`**: `IO a` と `STM a` はいずれも Core/STG 上ではゼロサイズトークン `State# RealWorld`（`VoidRep`）を通す関数として表現される。`safe` FFI 呼出しは `Capability` を解放して他スレッドへ実行権を譲る一方、`unsafe` FFI 呼出しは `Capability` を保持したまま高速実行する代わりに Haskell への再入を禁止する。

### 2.4 WebAssembly バックエンド（`ghc-wasm-meta` と JSFFI）からの知見

GHC 公式の WebAssembly ターゲット（`wasm32-wasi`）および `haskell-wasm/ghc-wasm-meta` は、クロスコンパイルや Wasm 上で Haskell を動かす際の現実的な境界条件を示している。
`ghc-wasm-meta/README.md` によれば、`wasm32-wasi` は WASI preview 1 の **command モジュール** と **reactor モジュール**（コンストラクタ優先度付き初期化と状態保持）を区別し、WebAssembly MVP に加えて non-trapping float-to-int、sign-extension、mutable-global、reference-types の 4 拡張を必須とする一方、tail-call 拡張は iOS WebKit の不具合回避のため既定のバイナリ配布では無効化されている。

さらに多倍長整数ライブラリ `ghc-bignum` は LGPL の `gmp` フレーバだけでなく純粋実装の `native` フレーバを提供しており、静的リンク中心のクロスビルドや商用要件では `native` フレーバの選択が実務上重要になる。
`rts/wasm/JSFFI.c` の JSFFI 実装では、ホスト側オブジェクト参照 `__externref_t` を整数キー `JSValKey` へ写像し、GHC の `StgWeak` と `StgCFinalizerList`（`__imported_freeJSVal`）へ結びつけることで、Haskell の GC 回収に連動してホスト側参照を解放している。

---

## 3. 公式 Scala コンパイラ（Scala 3）と Scala Native（NIR）の調査

Scala については、公式 Scala 3 コンパイラ `scala/scala3`（`scalac 3.5.1`）のフェーズ構成と TASTy の位置づけ、ならびに LLVM 向けネイティブバックエンドである `scala-native/scala-native`（NIR とランタイムライブラリ群）を調査した。

### 3.1 Scala 3（`scalac`）のコンパイルパイプラインと TASTy の位置

`compiler/src/dotty/tools/dotc/Compiler.scala` および実機 `scalac -Xshow-phases` の出力から、Scala 3 コンパイラは大きく 4 群・約 90 のフェーズで構成されることが確認できる。

1. **`frontendPhases`**: `parser`、`typer`（型推論と暗黙解決 / `given`）、`posttyper`、インライン特性展開を行う。
2. **`picklerPhases`**: `pickler` が **TASTy（`.tasty`）** を書き出し、続いて `inlining`（`inline` / マクロ展開）、`staging`、`splicing` が走る。
3. **`transformPhases`**: `firstTransform`、単一抽象メソッド（SAM）クロージャ展開（`expandSAMs`）、パターンマッチ決定木展開（`patternMatcher`）、`tryCatchPatterns`、捕捉解析（`cc`）、不透明型エイリアス消去（`elimOpaque`）、外側クラスアクセス子付与（`explicitOuter`）、型消去（`erasure`）、末尾再帰のループ変換（`tailrec`）、トレイト合成（`mixin`）、`lazyVals`、クロージャ捕捉可変変数のヒープボックス化（`capturedVars`）、ラムダリフティング（`lambdaLift`）、内部クラスのパッケージスコープ平坦化（`flatten`）、コンパニオン静的メソッド移動（`moveStatic`）など約 70 の変換が連続実行される。
4. **`backendPhases`**: Scala.js 用 `genSJSIR`（有効時）および JVM バイトコード出力 `genBCode`。

ここで極めて重要なのは、**TASTy（`tasty/src/dotty/tools/tasty/TastyFormat.scala`、マジック `0x5CA1AB1F`）が `pickler` フェーズで生成される高水準 AST である** という事実である。
`.tasty` ファイルは型消去・`inlining`・パターンマッチ展開・`mixin`・`lambdaLift`・`flatten` の**すべてより前**の木構造を保存している。
実際、`compiler/src/dotty/tools/dotc/fromtasty/TASTYCompiler.scala` も `.tasty` を読み込んだ後、`picklerPhases` 以降（`inlining` から `transformPhases` 全約 70 フェーズ）をそのまま再実行する設計になっている。
したがって、外部コンパイラが `.tasty` バイナリを独自デコードして直接コード生成しようとすると、Scala 3 の言語意味論の中核である上記約 70 フェーズをすべて自前実装する羽目になる。

### 3.2 Scala Native における `scalac` 接続と NIR 形式

公式の非 JVM ネイティブバックエンドである Scala Native は、独自フロントエンドを書かず、`compiler/src/dotty/tools/dotc/plugins/Plugin.scala` の `StandardPlugin` 機構を使って `scalac` のパイプライン上の 3 地点へ `PluginPhase` を差し込んでいる。

| プラグインフェーズ | 挿入位置（Scala 3） | 役割 |
| --- | --- | --- |
| `PrepNativeInterop` | `PostTyper` 後 ～ `Pickler` 前 | Native 相互運用向け AST 前処理（`Enumeration`、export 依存収集等） |
| `PostInlineNativeInterop` | `Inlining` 後 ～ `FirstTransform` 前 | `inline` 展開後の組み込み（intrinsic）呼出しの変換（`TypeApply` -> `Apply`）および `VarHandle` 相互運用前処理 |
| `GenNIR` | `MoveStatics` 後 ～ `GenBCode` 前 | `erasure`・`mixin`・`lazyVals`・`capturedVars`・`lambdaLift`・`flatten` 完了後のクラス毎に `.nir` 出力 |

出力される中間表現 **NIR**（`nir/src/main/scala/scala/scalanative/nir/`）は、45 バイトヘッダと 9 セクションからなるバイナリ（`.nir`、マジック `0x2e4e4952`、`compat = 6`、`revision = 11`）で保存される。
トップレベル定義 `Defn`（`Defns.scala`）は `Var`、`Const`、`Declare`、`Define`、`Trait`、`Class`、`Module` を表現し、SSA 形式の命令 `Inst`（`Insts.scala`）は `Label`、例外送出時の巻戻し先 `unwind: Next` を明示的に持つ `Let(id, op, unwind)`、および制御終端（`Ret`、`Jump`、`If`、`Switch`、`Throw`、`Unreachable`、`LinktimeIf`）からなる。

`Op`（`Ops.scala`）は、低レベル演算（`Call`、`Load`、`Store`、`Elem`、`Stackalloc`、`Bin`、`Comp`、`Conv`、`Fence`）と高レベル JVM/OO 抽象（`Classalloc`、`Fieldload`、`Fieldstore`、`Method`、`Dynmethod`、`Module`、`As`、`Is`、`Box`、`Unbox`、`Var*`、`Array*`）の両方を併せ持つ二層 IR である。

### 3.3 Scala Native リンカ・オブジェクトモデル・標準ライブラリの規模

Scala コンパイルの残りの壁は言語仕様そのもの以上に、**JVM/Java 標準ライブラリに依存する実行基盤と閉世界リンクパイプライン** にある。

1. **閉世界到達解析と部分評価（`tools/.../build/Build.scala`）**: Scala Native は `@extern` と `<clinit>` をエントリポイント（`Defn.isEntryPoint`）として全モジュール `.nir` から到達可能シンボルを収集し、`Link` -> `Interflow`（手続き間部分評価・インライン化・脱仮想化）-> `Lower`（LLVM IR 向け低水準化）を経てコンパイルする。
2. **実行時型情報（RTTI）・ディスパッチ・$O(1)$ 型判定（`tools/.../codegen/RuntimeTypeInformation.scala`）**: 全ヒープオブジェクト先頭は RTTI ポインタ（およびモニタ用ロックワード）を持ち、各クラスは `ClassRtti` 構造体としてフラグ、インターフェース配列、インスタンスサイズ、スーパークラス数、GC 用参照オフセット表 `referenceMapOrComponentType`、オープンアドレス方式の `itables`（`mask` / `shift`）、8 要素チャンク連結の継承木配列 `lineage`（$O(1)$ の `Is` / `As` 判定用）、および `vtable` を静的に生成する。
3. **例外・並行性・GC ランタイム（`Lower.scala` / `gc/immix/ImmixGC.c`）**: `Let` / `Throw` の `unwind` エッジは同一関数内の `Next.Unwind` 先への直接ジャンプまたはランタイム例外送出（`scalanative_throw`）へ変換される。さらに `nativelib` は軽量ロックからのインフレートによるモニタ、`lazy val` 用アトミック状態操作、およびオブジェクト先頭 `rtti` と参照オフセットを用いる `ImmixGC`（マルチスレッド時は `Synchronizer_init` / `MutatorThreads_init` を併用）を C/C++ と Scala ランタイムで提供している。
4. **標準ライブラリの膨大な実装量**: `scala-native` リポジトリ内のソースファイル数を実測すると、`javalib` が **693 ファイル**、`nativelib` が **331 ファイル**、`posixlib` が **117 ファイル**、`scalalib` が **108 ファイル**、`windowslib` が **53 ファイル**、`clib` が **37 ファイル**、`auxlib` が **15 ファイル** に達する。Scala プログラムは `String`、`Array`、例外階層、数値ボックス、`scala.collection` だけでなく、背後の JDK 基本クラス群（`java.lang.*`、`java.io.*`、`java.util.*`）の実装なしにはリンクできない。

---

## 4. `mimoid` で両言語をコンパイル可能にするための必須要件

ここまでの調査を踏まえ、`mimoid` で Haskell および Scala のプログラムを実際にコンパイル・リンク・実行するために解決すべき技術要件を、接続境界、IR/意味論、ランタイム/メモリ管理、および標準ライブラリの 4 層で整理する。

### 4.1 フロントエンド接続方式の選定とトレードオフ

| 言語 | 候補方式 | 利点 | 欠点・リスク | `mimoid` 推奨 |
| --- | --- | --- | --- | --- |
| **Haskell** | **方式 H1**: `LatePlugin` で最適化済み GHC Core（`CgGuts`）取得 | 高水準型・正格性情報・`Core` の純粋性が残り、`mCore` 最適化（特殊化・Unboxing・Perceus）と親和性が高い | `CorePrep` / `Unarise` 相当（飽和適用、unboxed tuple 平坦化、`Void#` 除去）を `mimoid` 側で一部担う必要 | **中長期推奨**（`mCore` 主導の最適化を効かせる場合） |
| **Haskell** | **方式 H2**: `stg2stg`（`StgUnarise` 後）の STG 取得（または `.hi` `mi_extra_decls` + GHC API） | `UpdateFlag`、自由変数、`StgLetNoEscape`、`Unarise` が確定済みで最も早く動く | 高水準型情報が薄れ、`mCore` の一部最適化が適用しにくい。GHC API バージョン依存が強い | **初期立ち上げ推奨**（最小工数での動作確認） |
| **Scala** | **方式 S1**: `.tasty` を Rust で直接読込・変換 | `scalac` プラグイン不要で 1 バイナリ化しやすい | `inlining`・`patternMatcher`・`erasure`・`mixin`・`lazyVals`・`capturedVars`・`lambdaLift` 等 ~70 フェーズの再実装が必要 | **非推奨** |
| **Scala** | **方式 S2**: `scalac` プラグインで `MoveStatics` 後（または `.nir` 読込）を接続 | `dotc` の ~70 変換と既存 `javalib` / `scalalib` `.nir` 資産をそのまま利用できる | JVM 消去済み（`erasure` 後）モデルを前提とするため、総称型特殊化には追加メタデータ（`PostInline` 等）が別途必要 | **推奨**（第 1 段階は `.nir` 互換入力または薄型プラグイン） |

Haskell では初期検証を「GHC 9.14 の `CorePrep` + `stg2stg`（Unarise 済み STG）ダンプ／プラグイン出力 -> `mCore`/`mSSA` 変換」または「`-fwrite-if-simplified-core` の `.hi` 読込」で進め、最適化の余地を広げる段階で `LatePlugin` の Core 直結へ移行できる。
Scala では、`.tasty` 直接実装を避け、**Scala Native が吐く `.nir` バイナリ（`0x2e4e4952`）または同位置（`MoveStatics` 後）の `scalac` プラグイン出力を入力境界にする** ことで、`javalib` 693 ファイル・`scalalib` 108 ファイルの標準ライブラリ資産を丸ごと取り込める。

### 4.2 IR・意味論・プリミティブ要件

現在の [バックエンド仕様案](backend-specification-draft.md) の `mCore` / `mSSA` に対して、両言語を完全に通すには次の拡張契約が必要になる。

- **Haskell 向け必須拡張**:
  - **遅延評価とサンク表現**: 正格評価を基本とする Emet / Scala に対し、Haskell 経路にはヒープ上のサンク生成・進入・ブラックホール化・結果による上書き（indirection）が必要である。ただし、GHC の `DmdAnal` による正格引数化および STG の `ReEntrant` / `SingleEntry` / `Updatable` 区別を利用することで、正格パスにはサンク生成を持ち込まずに済む。
  - **限定継続（Delimit/Prompt）と非同期例外**: `primops.txt.pp` の `Continuations` および `State# RealWorld` 系 `IO` / `STM` / `Exceptions` を、`mimoid` の代数的エフェクト／継続・`unwind` 機構へ橋渡しする契約が必要である。
  - **段階的 Primop 対応表の整備**: 574 種の primop 全量から最初から実装するのではなく、算術・文字列・配列・`MutVar#`・`Exception`・`FFI` の最小コア（約 40～60 種）を第 1 群、マルチスレッド（`fork#`、`MVar#`、`TVar#` / STM）を第 2 群、SIMD・`Compact#`・`Weak#` を第 3 群として切り分ける。
- **Scala 向け必須拡張**:
  - **オブジェクトレイアウトと RTTI 生成**: `Class` / `Trait` / `Module` 定義から vtable、`itables`、継承配列 `lineage`、フィールドオフセット、ボックス化ルールを自動生成する lowering パスを `mCore` -> `mSSA` 間に置く。
  - **構造的 `unwind` エッジと例外送出**: NIR の `Let(..., unwind)` および `Throw` を受け止め、ネイティブターゲットの例外処理機構（EH: Exception Handling、例として Itanium EH や Windows SEH）と Wasm ターゲット（Wasm EH 拡張またはリターンタグ方式）の双方へ落とせる統一アンワインド表現が必要である。
  - **可変性と並行プリミティブ**: `Fieldstore`、`Varstore`（捕捉変数ボックス）、`Op.Fence`、アトミック CAS（Compare-And-Swap、`lazy val` と `synchronized` 軽量ロック用）を `mSSA` のメモリモデル上で正しく扱い、純粋関数向け最適化パス（CSE や再順序化）が可変ヒープや例外境界を越えて誤適用されないよう効果・エイリアス境界を保つ。

### 4.3 メモリ管理（Perceus RC vs トレーシング GC と循環参照）

[バックエンド仕様案](backend-specification-draft.md) は純粋・不変値を中心に Perceus 型のコンパイル時参照カウント（RC）を主軸としているが、Haskell と Scala はどちらも **循環参照（cycles）を言語レベルで普通に生成する** 点に注意が要る。

- **Haskell の循環参照**: 無限リストや再帰的 `let`（"tying the knot"）および自己参照サンク・クロージャ環境は、不変プログラムであってもヒープ上に参照サイクルを作る。単純な非循環 RC ではこれらがリークする。
- **Scala の循環参照**: 可変フィールド（`var`）や双方向参照・クロージャの `capturedVars` によって実行時に任意のオブジェクトサイクルが構築される。

したがって、`mimoid` のランタイムは「完全に非循環かつ非エスケープなデータ（Emet の大部分や Haskell/Scala の純粋・局所領域）は Perceus RC / スタック割り当てで解放し、循環し得るオブジェクトグラフやヒープサンクには **サイクル検出付き RC または Immix 型トレーシング GC（あるいは両者の領域分離ハイブリッド）** を適用する」設計を採るべきである。
さらに、クロスコンパイルが Go 並みに容易であるという原則（7 つの第 1 級ターゲットへの C/C++ 非依存・単一ビルド）を守るため、Scala Native の `nativelib` や GHC RTS の C/C++・`libunwind`・`clang` 依存部はそのまま持ち込まず、同等の ABI・ランタイム関数群を Rust 製 `mimoid-rt` クレートと各ターゲット向け生成コードで置き換える必要がある。

### 4.4 標準ライブラリ戦略

実プログラムを動かす最大の障壁はコンパイラ本体より標準ライブラリである。

- **Haskell（`ghc-prim` -> `ghc-bignum` -> `ghc-internal` -> `base`）**: GHC 9.10 以降、本体実装は `ghc-internal` に集約され `base` が再エクスポートする構造へ整理された。最小実行段階では独自ミニ `Prelude` でバイパスしつつ、実用段階では `ghc-bignum` の `native` フレーバ（非 GMP）と `ghc-internal` を `mimoid` 経由でコンパイルし、`rts` 側の Cmm/C 外呼び出し（`PrimOps.cmm` 相当）だけを `mimoid-rt` の外部シンボルへ接続する構成が最も現実的である。
- **Scala（`nativelib` + `javalib` + `scalalib`）**: Scala Native 側がすでに非 JVM 向けの `javalib`（693 ファイル）と `scalalib`（108 ファイル）を `.nir` 化して保守しているため、`mimoid` は **`.nir` をそのまま入力として受け取れるフロントエンドを実装する** ことで、独自に JDK 互換ライブラリを書き直す工数を事実上ゼロにできる。`nativelib`（331 ファイル）のうち `@extern` で C ランタイムや GC/EH/Monitor を要求する最小セット（`scalanative_alloc`、クラス初期化、スロー/キャッチ、配列、文字コード基本機能）だけを `mimoid-rt` に実装すればよい。

---

## 5. 段階的立ち上げロードマップ案

両言語を同時に全機能完成させるのではなく、各段階で観測可能な実行マイルストーンを区切ることで、`mimoid` のパイプラインとランタイムを破綻なく拡張できる。

| 段階 | Haskell マイルストーン | Scala マイルストーン | 検証対象となる `mimoid` 基盤 |
| --- | --- | --- | --- |
| **Phase 1: 最小純粋カーネル** | 独自小プリリュード付き STG/Core（`Int#` 算術・再帰関数・`data` 構築/パターンマッチ）をネイティブ & Wasm 実行 | `.nir` ローダ最小版（トップレベル `Module`・静的メソッド・プリミティブ演算・`println` 用最小外部関数）を実行 | フロントエンド接続形式の確定、単純クロージャと直接呼出しのコード生成 |
| **Phase 2: 言語中核機構** | 更新可能サンク（`THUNK` + `IND`）、単一スレッドブラックホール、末尾再帰、`ghc-bignum`（`native`） | `Class` / `Trait` / `vtable` / `itable` / `lineage`、ボックス化、`try-catch` (`unwind`)、`capturedVars`、`lazy val` | `mimoid-rt` オブジェクトレイアウト、EH、循環データを含むメモリ回収 |
| **Phase 3: 標準ライブラリ接続** | `ghc-prim`・`ghc-internal`・`base` の対象モジュールを `.hi` / プラグイン経由で一括コンパイル・不要コード削除（DCE） | `scala-native` の `javalib`・`scalalib` `.nir` 群を閉世界リンク（到達解析＋DCE）し、Scala コレクションが動作 | 閉世界到達解析、大規模 IR リンク性能、リンク時最適化（LTO）とインライン化 |
| **Phase 4: 並行性と完全自己完結** | M:N グリーンスレッド（`forkIO` / `MVar`）、非同期例外、`STM`、Wasm JSFFI / reactor 対応 | `Thread`、`synchronized` モニタ、`atomic` / `Fence`、マルチスレッド GC セーフポイント | 並行ランタイム、メモリモデル（`Fence`）、ターゲット横断 7 構成テスト |

以上の構成により、Haskell は GHC のフロントエンド（Core/STG と `ghc-internal`）を、Scala は Scala 3 コンパイラと Scala Native の `.nir`・`javalib`/`scalalib` 資産を最大限活用しつつ、コード生成・最適化・クロスコンパイル・ランタイムを純 Rust 製の `mimoid` バックエンドへ統合する現実的な道筋が描ける。
