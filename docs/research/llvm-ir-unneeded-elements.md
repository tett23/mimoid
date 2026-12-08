# `mimoid` において不要な LLVM IR 要素と除外理由の整理

既報の [LLVM の最適化手法と純粋性と可変性制限による高速化の調査](llvm-optimizations-and-purity.md) および [最適化手法の考案と LLVM パスの取捨選択に関する調査](optimization-techniques-and-llvm-triage.md) では、LLVM の最適化パス（Pass）と解析属性を取捨選択した。
しかし、LLVM は C および C++ を含む多様な命令型言語と歴史的アーキテクチャをすべて表現するため、中間表現（LLVM IR）そのものにも極めて多くの構文要素、命令、型、属性、および組み込み関数を抱えている。
本文書では、LLVM Language Reference Manual（LangRef）が定める IR 要素群を対象に、関数型言語特化バックエンド `mimoid`（`mCore` と `mSSA`）へ持ち込まない要素を体系的に列挙し、除外できる理由と代替機構を整理する。

## 不要要素を削ぎ落とせる 3 つの設計前提

`mimoid` が LLVM IR と比べて命令体系を小さく保てる理由は、次の 3 つの前提を言語および IR 境界の時点で置いているためである。

1. **純粋第一級と不変ヒープの既定**: 現行の `mCore`（[src/mcore.rs](../../src/mcore.rs)）および `mSSA`（[src/mssa.rs](../../src/mssa.rs)）は値を不変として扱い、可変参照や外部副作用をエフェクト境界へ閉じ込める方針を採る（[仕様案](backend-specification-draft.md)）。
2. **C ABI および未定義動作モデルの非依存化**: `mimoid` は C 言語のポインタ別名仮定、符号付き整数オーバーフローの未定義動作（UB）、およびゼロコスト例外巻き戻し（Itanium EH や Windows SEH）を内部関数境界へ持ち込まない。
3. **高レベル IR と Perceus による責務の前倒し**: サンク遅延、Algebraic Effect、型クラス辞書消去、および参照カウント解放（`Drop` / `DropReuse` / `AllocReuse`）を `mCore` と `mSSA` の専用語彙で直接表す。

## 制御フロー、SSA、および例外に関する不要 IR

LLVM IR の制御フロー命令には、C コンパイラの拡張機能や例外巻き戻しに由来する複雑な命令が含まれる。
`mimoid` はブロック引数型 CFG-SSA と直和型エラー表現を採るため、以下の命令群を必要としない。

| 不要な LLVM IR 要素 | LLVM での用途 | `mimoid` で不要な理由と代替機構 |
| --- | --- | --- |
| `phi` 命令 | 基本ブロック先頭で先行ブロックごとに値を選択する | `mSSA` は `SsaBlock.params` と `Br`/`CondBr` 引数によるブロック引数形式を採るため、ブロック先頭配置規則と支配木検証の煩雑さを避けられる |
| `indirectbr` と `blockaddress` | C の計算済み `goto`（ラベルアドレスの第一級値と間接跳躍） | 関数型言語は基本ブロックアドレスを値として扱わない。さらに非構造化跳躍は WebAssembly の構造化制御フロー変換を破壊する |
| `invoke`、`landingpad`、`resume`（EH） | Itanium 例外処理の呼び出しとスタック巻き戻し | Emet には例外が存在しない。Haskell と Scala の例外も戻り値直和型やハンドラ境界へ低下させ、例外テーブルを持たない |
| `catchswitch`、`catchpad`、`cleanuppad`、`catchret`、`cleanupret` | Windows SEH と MSVC C++ 例外用の構造化パッド命令 | 同上。OS 固有の巻き戻しランタイム規約を IR へ持ち込まない |
| `callbr` | インラインアセンブリからの複数分岐先戻り終端 | インラインアセンブリを IR に持たないため不要である |
| 任意フォールスルー対象付き汎用 `switch` | C の密な整数分岐と任意ジャンプ先表 | `LoadTag` 後の等値判定と `CondBr`（将来的には ADT タグ専用ディスパッチと Wasm `br_table` 対応）で足りる |

## メモリモデル、ポインタ演算、および可変引数の不要 IR

C 系 IR では、ローカル変数のアドレス取得、構造体内の任意バイトオフセット計算、および Strict Aliasing の補正のために多層なメモリ命令とメタデータを要する。
不変ヒープと明示的コンストラクタ構造を持つ `mimoid` では、これらをすべて排除できる。

| 不要な LLVM IR 要素 | LLVM での用途 | `mimoid` で不要な理由と代替機構 |
| --- | --- | --- |
| `alloca`（汎用スタック領域割り当て） | アドレス取得対象ローカル変数の確保（後に `Mem2Reg` が昇格する） | ANF ベースの `mCore` にはローカル変数のアドレス取得が存在しない。局所値は最初から SSA 仮想レジスタ `VReg` として生成する |
| `getelementptr`（`inbounds` 等を含む任意オフセット計算） | 配列や構造体のポインタ算術とオフセット解決 | フィールド読み出しは固定コンストラクタヘッダに基づく `LoadField { src, index }` と `LoadTag` で直接表し、任意ポインタ算術を許さない |
| `ptrtoint` と `inttoptr` の任意キャスト | ポインタと整数の自由な相互変換（ポインタ出自追跡を難化させる） | ポインタ出自不明の `inttoptr` はエイリアス解析を破壊する。タグ付き表現（`SmallInt`）はバックエンド内部表現に閉じ、汎用キャストを持たない |
| `addrspace(N)` 空間区分と `addrspacecast` | GPU やセグメント記憶域を区別するポインタ空間 | ホストや Wasm の単一フラットアドレス空間を対象としており、任意空間ポインタ変換を扱わない |
| `load`/`store` の `volatile` と非アライン任意幅指定 | ハードウェアレジスタ（MMIO）やパック済み C 構造体操作 | 組み込みハードウェアアクセスや任意の非アラインメモリ走査を言語仕様に含めない。ホスト連携はエフェクト境界や ABI アダプタに閉じる |
| `!tbaa`、`!alias.scope`、`!noalias` メタデータ | C の型別名規則や制限付きポインタによる別名解消補助 | 不変ヒープでは同一箇所への後から書き換えが起きないため、別名メタデータによる依存解消自体が不要である |
| `va_arg` と `@llvm.va_start` / `va_end` / `va_copy` | C ABI の可変長引数走査 | 関数型コードでは固定アリティ、クロージャパック（`AllocCon`）、またはリストとタプルを使うため可変長スタック走査が要らない |

## 型体系および集約値操作の不要 IR

LLVM はビットフィールド、レガシー浮動小数点形式、および C の構造体値渡し ABI を表現するため、型文法自体が肥大化している。

| 不要な LLVM IR 要素 | LLVM での用途 | `mimoid` で不要な理由と代替機構 |
| --- | --- | --- |
| 任意幅整数型（`i1` から `i8388608` まで） | ビットフィールドや任意サイズレジスタの表現 | `mSSA` は 64 ビットワードと [ADR 0006](../adr/0006-benchmark-harness-and-mssa-valtype.md) が定める `ValType`（`Scalar`、`HeapPtr`、`SmallInt`、`Unknown`）で表現し、任意精度数値は多倍長セル表現へ落とす |
| 歴史的および特殊浮動小数点（`x86_fp80`、`fp128`、`ppc_fp128`、`half`、`bfloat`） | 古い x87 や IBM 128 ビットおよび機械学習専用形式 | 言語仕様が求めるのは将来追加予定の IEEE 754 `F64`（および必要なら `F32`）までであり、ターゲット固有小数型を持たない |
| 第一級構造体および固定配列リテラル型（`{ T1, T2 }`、`[N x T]`）と `extractvalue` / `insertvalue` | レジスタ上の非均一集約値渡し（主に C ABI 変換用） | `mCore` の非ボックス化は複数引数または複数レジスタへの展開で処理し、ヒープ構造体は `AllocCon` と `LoadField` に統一する |
| `token`、`metadata`、`label` 第一級擬似型 | 例外パッド、コルーチン、デバッグ情報の結合子 | これらの機能自体（SEH、`coro.*`、IR 内蔵 `llvm.dbg.*`）を採用しないため擬似型群が丸ごと消える |
| スケーラブルベクタ型（`<vscale x N x T>`） | ARM SVE や RISC-V RVV の可変長ベクタ | 7 つの第 1 級ターゲット（x86-64、AArch64 NEON、Wasm128）は固定幅 SIMD で足りる（自動ベクトル化導入時も固定幅を優先できる） |

## 並行性、原子操作、および未定義動作モデルの不要 IR

C/C++11 の全メモリオーダリング体系と、`undef` / `poison` による最適化モデルも、`mimoid` の純粋中心設計とは大きく異なる。

| 不要な LLVM IR 要素 | LLVM での用途 | `mimoid` で不要な理由と代替機構 |
| --- | --- | --- |
| 6 段階メモリ順序付き汎用 `load atomic`/`store atomic`、`cmpxchg`、`atomicrmw` 全種 | Lock-free データ構造をユーザーコードで書くための全命令群 | 純粋コアでは共有可変メモリを持たない。将来のマルチスレッド並行実行（[ロードマップ](../roadmap.md)）でも、必要な操作は不変参照カウントの原子増減と隔離チャネルのランタイム境界に絞られる |
| `fence` と `syncscope` | スレッド間およびシグナルハンドラ間のメモリバリア制御 | 同上。ランタイム側の限定プリミティブまたはコンパイラ組み込み生成で表現でき、汎用 IR 語彙へ露出させない |
| `undef` と `poison` の伝播規則、`nsw` / `nuw` / `exact` / `disjoint` フラグ | C の未定義動作（符号付きオーバーフロー等）を前提にした積極的最適化 | 関数型言語では符号付きオーバーフローで未定義動作を起こさずラップアラウンドや任意精度昇格を保つため、`poison` 伝播網と UB 依存最適化が不要である。安全性は `TotalPure` と `PartialPure` の階層で表現する |
| `fast` 等多数の浮動小数点 relaxed フラグ（`nnan`、`ninf`、`nsz`、`arcp`、`contract`、`afn`、`reassoc`） | 厳密 IEEE 演算を緩める C `-ffast-math` 系フラグ | 厳密性を前提とする Haskell や Scala で再現性を崩すため既定 IR 属性に持たない |

## 関数属性、呼び出し規約、およびモジュール表現の不要 IR

LLVM モジュールと関数署名には、C++ の翻訳単位分割コンパイルモデルとプラットフォーム ABI の多様性を埋めるための属性が多数存在する。

| 不要な LLVM IR 要素 | LLVM での用途 | `mimoid` で不要な理由と代替機構 |
| --- | --- | --- |
| C ABI 補正パラメータ属性（`sret`、`byval`、`inalloca`、`preallocated`、`nest`、`swiftasync`） | C 構造体値渡しやネスト関数スタティックリンクの規約合わせ | モジュール内部呼出しには単一の `TailCC` 方針を採り、外部 FFI 境界だけターゲット固有アダプタを生成する |
| C ポインタ最適化用属性（`nocapture`、`readonly`、`writeonly`、`memory(...)` の細分、`dereferenceable(N)`、`returned`） | 変更可能な生の C ポインタに対して事後解析（`Attributor`）が推論する制約 | `mSSA` には不変ヒープ前提、借用集合 `borrowed_params`、4 段階 `Purity` 階層、および `ValType` があるため、同じ情報をはるかに少ない語彙で表せる |
| 数十種の外部言語専用呼出規約（`webkit_jscc`、`hhvmcc`、`preserve_allcc`、`cxx_fast_tlscc`、`swifttailcc` 等） | 外部仮想マシンや他言語ランタイムとの直接接続 | 内部用 `TailCC` と標準プラットフォーム C/WASI エントリー規約の 2 系統だけで足りる |
| 複雑なリンケージと ODR 統合指定（`available_externally`、`linkonce_odr`、`weak_odr`、`common`、`appending`、`comdat`、`ifunc`、`dllexport`/`dllimport`） | C++ テンプレートやインライン関数の複数 TU 重複排除と Windows DLL 調整 | モジュール単位コンパイルと名前空間修飾（[仕様書](../specifications.md)）で解決するため、結合時の ODR 統合指定や `comdat` が要らない（`is_pub` の公開可否で足りる） |
| `@llvm.global_ctors` と `@llvm.global_dtors`、`@llvm.used` | `main` 前後の C++ グローバル静的コンストラクタ実行順制御 | 純粋モジュールに可変グローバル初期化順序が存在しないため不要である |
| `personality` 関数指定と `uwtable` 強制 | 例外巻き戻し時のフレームテーブル生成と言語別人格関数 | 例外巻き戻し自体を行わないため不要である |

## コルーチン、GC 支援、およびその他 Intrinsic の不要 IR

LLVM がランタイム機能との橋渡しに持つ高度な Intrinsic 群の多くは、`mimoid` の高レベル変換と Perceus モデルによって置き換わる。

| 不要な LLVM IR 要素 | LLVM での用途 | `mimoid` で不要な理由と代替機構 |
| --- | --- | --- |
| コルーチン Intrinsic（`@llvm.coro.id`、`coro.begin`、`coro.suspend`、`coro.save`、`coro.end` 等） | C++20 コルーチンの状態機械分割とフレームヒープ化 | 非正格サンクは `LetThunk`、Algebraic Effect は `mCore` での 3 分類変換（`TailResumptive` 直接化、`Abortive`、および `GeneralCont` 限定継続クロージャ化）で直接表現するため、低レベルでのフレーム分割が要らない |
| トレーシング GC Intrinsic（`@llvm.gcroot`、`@llvm.experimental.gc.statepoint`、`gc.relocate`、`gc.result`） | スタックマップ生成、セーフポイントポーリング、およびポインタ再配置 | メモリ管理に Perceus 参照カウント（`Dup`、`Drop`、`DropReuse`、`AllocReuse`）を採用するため、ルート列挙や全停止型 GC 用の IR 命令は不要である |
| インラインアセンブリ（`module asm`、文字列 `call asm`） | アーキテクチャ命令の直接埋め込み | 停止性検査（`TotalPure`）および 7 ターゲット横断生成と矛盾する。最小のシステムコールやスタートアップは `src/native/` で直接エンコードする |
| `@llvm.stacksave` / `@llvm.stackrestore` | C の可変長配列（VLA）向けの動的スタックポインタ巻き戻し | VLA を言語仕様に持たないため不要である |
| `@llvm.expect` や `!prof` の大量分岐重みメタデータ依存 | 実行プロファイル無しで推測しにくい C 分岐の補完 | `Assume` による確定分岐消去、`If` の `Select`（`csel` / `cmovne`）化、および `SpecConstr` により分岐そのものを削減することを優先する |
| `@llvm.dbg.*`（`dbg.declare`、`dbg.value`）および膨大な `!DILocation` / `!DISubprogram` 階層 | 最適化で壊れやすい命令単位の DWARF デバッグ値追跡 | 当面の要件に DWARF 最適化追跡を含まない。将来ソース位置追跡を導入する場合も、`mCore` と `mSSA` のスパンテーブルで表現する方が軽量である |

## 今後の `mimoid` 実装における位置づけ

以上の仕分けにより、`mimoid` は LLVM IR の巨大な命令群のうち、本当に必要な要素だけを中核として維持できる見通しが立った。

- **維持および強化する中核語彙**: ブロック引数付き CFG-SSA、4 段階 `Purity`（`TotalPure` から `MutOrHostEffect`）、依存型由来の `Assume` と `Select`、型種別 `ValType`、明示的 `AllocCon` / `LoadTag` / `LoadField`、Perceus 参照カウント命令、`TailCall` / `TailApplyClosure`、および将来の隔離可変参照（`MutRef`）と固定幅 SIMD 演算。
- **持ち込まない領域の明確化**: 今後 [ロードマップ](../roadmap.md) の循環データ、任意精度有理数、並列ランタイム、または外部 C リンク境界（`mold` 連携）を設計する際も、`phi`、`alloca`、`getelementptr`、`poison`/`undef` ベースの最適化、例外パッド、コルーチン分割、およびトレーシング GC ルート命令を安易に再発明せず、高レベル IR とランタイム境界に閉じた最小構成を保つ。

## 参考文献

- LLVM Language Reference Manual（Types, Instructions, Terminator Instructions, Intrinsics, Parameter Attributes, Atomic Memory Ordering Constraints）: <https://llvm.org/docs/LangRef.html>
- [LLVM の最適化手法と純粋性と可変性制限による高速化の調査](llvm-optimizations-and-purity.md)
- [最適化手法の考案と LLVM パスの取捨選択に関する調査](optimization-techniques-and-llvm-triage.md)
- [`mimoid` 最適化コンパイラバックエンド仕様案](backend-specification-draft.md)
- [ADR 0004: 末尾再帰最適化不可時の自動トランポリン変換](../adr/0004-auto-trampoline-fallback.md)
- [ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入](../adr/0006-benchmark-harness-and-mssa-valtype.md)
