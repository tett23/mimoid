# mimoid 仕様書

本文書は、`mimoid` の現在実装されている振る舞いを定める仕様書である。
未実装および今後の課題は [ロードマップ](roadmap.md) に記載し、設計判断の根拠と不変条件は各 ADR に記載する。
本文書の記述と ADR が食い違う場合は ADR を正とする。

## 全体構成

`mimoid` は外部クレート依存を持たない純粋 Rust（ルートおよび全メンバークレートの `[dependencies]` に外部クレートを持たない 5 クレートワークスペース: `crates/mimoid-ir`、`crates/mimoid-wasm`、`crates/mimoid-native`、`crates/mimoid-proof`、`.`）のコンパイラ基盤であり、安定入力 IR 契約（バイナリ `mcore-ir v1` および `v2`）、静的リンク、最適化、およびコード生成バックエンドを提供する（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)、[ADR 0105](adr/0105-compile-speed-and-crate-splitting.md)）。
フロントエンド側は、`peg-hs`（`grammar/Emet.hpeg`）と任意機能 `emet-frontend`（`src/emet/` と `src/json.rs`）による Emet フロントエンド分離構成に加え、`languages/` 配下に `libpeghs b4d5179` を組み込んだ Emet 外 6 言語の独立コンパイラプロジェクト群を備える（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0023](adr/0023-peghs-libpeghs-language-frontends.md)、[ADR 0024](adr/0024-native-callee-guard-and-six-language-sample-parity.md)、[ADR 0086](adr/0086-integrate-peg-hs-head.md)、[ADR 0094](adr/0094-update-peg-hs-head-5c9e704.md)、[ADR 0123](adr/0123-update-peg-hs-head-7b924e0.md)、[ADR 0141](adr/0141-update-peg-hs-head-4ced2f0.md)、[ADR 0154](adr/0154-update-peg-hs-head-758ba17.md)、[ADR 0254](adr/0254-update-peg-hs-head-b4d5179.md)）。
Rust 側コアと同一コードから 7 つの第 1 級ターゲットすべてへビルドでき、ネイティブバイナリ版（`target/compiler/mimoid`）と WASI 版コンパイラ（`target/compiler/mimoid.wasm`）の両方が同一の入力とオプションを受理する。

既定では `emet-frontend` 機能が有効であり、任意機能 `c-abi`（既定無効）を有効にすると [src/c_abi.rs](../src/c_abi.rs) と [include/mimoid.h](../include/mimoid.h) の `mimoid_version`、`mimoid_compile_mcore`、および `mimoid_free_result` を公開する（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
`--no-default-features` でビルドすると Emet 関連コードと `src/json.rs` を含めず、言語非依存バックエンドの公開 API（[src/lib.rs](../src/lib.rs) の `compile_mcore_binary`、`compile_mcore_binaries`、`link_mcore_binaries`、`link_frontend_modules`、`compile_frontend_core`、`compile_frontend_cores`、`CompileOptions::for_embedding`、`AbiManifest`、`CompileProfile`、`CompileErrorKind`、[src/profiler.rs](../src/profiler.rs) の計測型群、および [src/frontend_ir.rs](../src/frontend_ir.rs) の公開型）だけで動作する（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)、[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)）。
非 `wasm32` ホスト環境では、`compile_mcore_binary` および `compile_frontend_core` の本体を `run_with_compile_stack` 経由で `64 MiB`（`DEFAULT_COMPILE_STACK_BYTES`）のスコープ付きワーカースレッド（名前 `mimoid-compile`）上で実行し、パニックは `std::panic::resume_unwind` で呼び出し元へ再送出し、スレッド起動に失敗した場合は呼び出し元スレッドで直接実行する（[ADR 0155](adr/0155-macho-data-segment-align-and-large-module-stack.md)）。

外部の静的リンカを利用したいネイティブ環境向けには、`rui314/mold` ライブラリ群で複数オブジェクトや外部ライブラリをリンクする独立クレート `linker/`（`mimoid-link`）をルートワークスペースから分離して備える（[ADR 0010](adr/0010-mold-native-link-boundary.md)）。

## Emet フロントエンド境界（`grammar/Emet.hpeg`、`src/json.rs`、`src/emet/`）

構文解析は [grammar/Emet.hpeg](../grammar/Emet.hpeg) を `peg-hs` で処理し、モジュール AST を純粋 JSON として標準出力へ出力する（[ADR 0002](adr/0002-emet-wasm-poc.md)）。
Emet AST の表現と標準組込定義、および `mcore-ir v1`（`FrontendCoreModule`）への降下は `emet-frontend` 機能配下の `src/emet/`（`ast.rs`、`builtins.rs`、`lower.rs`）と [src/json.rs](../src/json.rs) へ隔離し、既存の `compile_ast_json` および `compile_modules` も `FrontendCoreModule` を経由してバックエンドへ渡す（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)）。
また [src/json.rs](../src/json.rs) の `parse_json` は `JSON_MAX_DEPTH = 512`（トップレベルを `depth = 0` とし、`[` および `{` の開始ごとに `next_depth = depth + 1` を検証）を強制し、ネスト深さ超過時にスタックオーバーフローせず `Err(JsonError)` を返す（[ADR 0026](adr/0026-independent-coverage-fuzzing-and-input-hardening.md)）。
`tett23/golem` 既存の Emet 構文（`import`、`data`、`type`、型署名、等式、`where`、`case ... of`、ガード、三項演算子、`++`、レコード、文字列、文字、リスト、および数値リテラル、組み込みデータ型、組み込み関数名）に加え、`class` と `instance`（型クラス）、`(n :: Int) -> ...` と `{n :: Int | n > 0}`（依存型と精製制約）、および `effect`、`perform`、`handle ... with`、`resume`（ユーザー定義 Algebraic Effect）を受理する。

Emet の仕様として、`IO` および `unsafePerformIO` は持たず、すべての外部副作用およびユーザー定義効果は関数シグネチャの効果行（`<Eff | r>`）と Algebraic Effect 境界で表す。
また、再帰的な `import` 宣言は `mimoid` 側の `--source` と `--parser` オプション、またはドライバ `emetc` によりトポロジカル順に解決され、非 `pub` のトップレベル宣言は取り込みモジュール単位で名前を修飾して衝突を防ぐ。

## 中間表現と最適化パイプライン（`crates/mimoid-ir/src/expr.rs`、`frontend_ir.rs`、`mcore/`、`mssa/`）

[src/frontend_ir.rs](../src/frontend_ir.rs) は、言語非依存の入力契約 `mcore-ir`（`FrontendCoreModule`）を決定論的バイナリ形式（マジック `b"MCOR"`、`version = 1` または `2`、`v1` は `flags = 0`、`v2` は `MCORE_BIN_FLAG_HOST_EFFECTS`、`MCORE_BIN_FLAG_BIGINT_LITS`、`MCORE_BIN_FLAG_LETREC`、`MCORE_BIN_FLAG_EXT_V2`、`MCORE_BIN_FLAG_MUT_EXC_V2`、および `MCORE_BIN_FLAG_UNIQUE_V2` の論理和、LEB128、ZigZag `i64`、重複排除 UTF-8 文字列テーブル、式ネスト深度上限 `4096`）または Rust クレート直接構築（`FrontendHostEffect`、`FrontendValType`、`FrontendRecBinding`、`BuiltinKind`、`Purity`、`CycleMode`、`HandlerKind`、`PrimOp`、および `ConstraintPred` を再エクスポート）として受理し、`validate` による前段検証および `erased_params` 非参照検証のうえ内部表現 `CoreProgram` へ変換する（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0019](adr/0019-general-letrec-and-updatable-thunks.md)、[ADR 0020](adr/0020-float64-bitwise-and-string-primops.md)、[ADR 0021](adr/0021-mutable-arrays-loops-and-exceptions.md)、[ADR 0091](adr/0091-mcore-ir-records-erasure-and-uniqueness.md)）。
`v2` では `FrontendValType::HostOpaque`（タグ `4`）、`FrontendValType::Float64`（タグ `5`）、および `FrontendValType::Bytes`（タグ `6`）、`FrontendExpr::HostOpaqueLit`（タグ `23`）、65536 ワード上限（`MAX_EXACT_INT_WORDS = 65_536`、絶対値 `2^4194304` 未満）の `FrontendExpr::BigIntLit`（タグ `24`）、`FrontendExpr::LetRec`（タグ `25`）、`FrontendExpr::FloatLit`（タグ `26`）、`FrontendExpr::While`（タグ `27`）、`FrontendExpr::Throw`（タグ `28`）、`FrontendExpr::TryCatch`（タグ `29`）、行多相レコード式 `FrontendExpr::RecordMake`（タグ `30`）、`RecordGet`（タグ `31`）、`RecordSet`（タグ `32`）、ホスト呼び出し式 `FrontendExpr::HostCall`（タグ `33`、`MCORE_BIN_FLAG_HOST_CALL_V2 = 0x0080`）、`FrontendFunc::unique_params`（`MCORE_BIN_FLAG_UNIQUE_V2 = 0x0020`）、ビット演算とシフトと符号なし整数と IEEE-754 倍精度浮動小数点と拡張文字列および文字演算（タグ `14..=47`）、可変セルと可変配列とバイト配列（`RefNew`、`RefGet`、`RefSet`、`ArrayNew`、`ArrayLen`、`ArrayGet`、`ArraySet`、`BytesNew`、`BytesLen`、`BytesGet`、`BytesSet`、タグ `48..=58`）、ならびに `SmallInt` 表現プリミティブ（`ExactIsSmall`、`ExactSmallVal`、`ExactFromSmall`、タグ `59..=61`、`MCORE_BIN_FLAG_BIGINT_LITS` を設定）を受理し、`to_binary_bytes` は `v2` 要素と `host_effects` と `unique_params` と `HostCall` を使わないモジュールを自動で `v1` として書き出す（[ADR 0050](adr/0050-call-haskell-functions-from-a-host-with-byte-strings.md)、[ADR 0067](adr/0067-uniform-value-comparisons-and-exactint-ops.md)、[ADR 0091](adr/0091-mcore-ir-records-erasure-and-uniqueness.md)、[ADR 0144](adr/0144-separate-host-call-from-algebraic-effects.md)）。

整数の演算 `Add`、`Sub`、`Mul`、`Neg`、`Eq`、`Ne`、`Lt`、`Le`、`Gt`、`Ge` は、64 ビットで折り返す計算か正確な計算かを `IntKind`（`Wrap64`、`Exact`、`Unresolved`）で持つ（[ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md)）。
型を知っているフロントエンドが印を付け、分からない演算と、ほかの `PrimOp` は `Unresolved` とする。
mCore と mSSA の最適化は、演算を動かしても複製しても印を保ち、印の違う演算を一つにまとめない。ただし、片方が `Unresolved` なら、もう片方の印を持つ一つの演算にまとめる。
mSSA の型推論の後に、`mssa/exact.rs` は選んだ計算と印を比べ、食い違えば `LowerError` でビルドを止める。`Unresolved` は調べない。
印は生成するコードを変えない。
MCOR v2 は、印が一つでもあるときだけ `MCORE_BIN_FLAG_INT_KINDS_V2`（`0x0800`）を立て、上の十の演算のタグの直後に印を 1 バイト（`Unresolved` は `0`、`Wrap64` は `1`、`Exact` は `2`）で書く。
Haskell と Koka のフロントエンドは、型の分かる整数の演算に印を付ける。

操作に型引数があるモジュールは、操作名とエフェクトのキーを独立して渡す（[ADR 0456](adr/0456-pass-effect-identity-separately-from-operation-names.md)）。
MCOR v2 は `MCORE_BIN_FLAG_EFFECT_KEYS_V2`（`0x0400`）が立っている場合にキー式を読み書きする。
多相関数は、呼び出し時に具体化した型の証拠を隠れた引数として受け取り、必要に応じてクロージャで保持する。
有効なハンドラのうち操作とキーが一致するものを、作用の発生箇所に近い順に選ぶ。
証拠ベクトルを使う呼び出しでは、操作ごとのスロットが内側の候補を調べ、キーが一致しなければ外側の候補へ渡す。

`validate` は、直接の呼び出しと閉包の数も調べる（[ADR 0294](adr/0294-check-argument-counts-of-direct-calls.md)）。

| 式 | 誤りになる条件 | 文面 |
| --- | --- | --- |
| `App` | 引数の数が、呼ぶ関数の引数の数と違う | `func '<呼ぶ側>' calls '<呼ぶ先>' with <数> argument(s), but it takes <数>` |
| `Closure` | 捕まえる値の数が、指す関数の引数の数より多い | `func '<呼ぶ側>' captures <数> value(s) for '<呼ぶ先>', but it takes <数>` |

消される引数（`erased_params`）も数に入れる。
モジュールに無い関数への `App` と、`CallClosure` は調べない。
`validate_structural` は、ほかのモジュールの関数の引数の数が分からないので、この二つを調べない。

範囲外の添字の扱いは、全てのバックエンドで同じである。負の添字と長さ以上の添字に対し、読みは `ArrayGet` と `BytesGetU32` が `0`、`BytesGet` と `StrByteAt` が `-1` を返し、書きの `ArraySet`、`BytesSet`、`BytesSetU32` は何もしない。`BytesCopy` と `BytesFill` は、範囲の一部でも配列の外に出れば何も書かない。`BytesGetU32` と `BytesSetU32` の添字は 4 バイトの語の番号で、語の全体が配列に収まらなければ範囲外とする。`StrSlice` は、範囲を文字列の長さに丸める（[ADR 0021](adr/0021-mutable-arrays-loops-and-exceptions.md)、[ADR 0128](adr/0128-native-word32-array-and-bulk-copy-primops.md)）。

新しい配列とバイト列の長さは、値の長さの欄と割り当ての引数で表せる範囲に限る（[ADR 0258](adr/0258-refuse-unrepresentable-array-lengths.md)）。

| 出力 | `ArrayNew` の長さ | `BytesNew` の長さ |
| --- | --- | --- |
| ネイティブ | `0` 以上 `2^32 - 1` 以下 | `0` 以上 `2^32 - 1` 以下 |
| wasm32 | `0` 以上 `2^28 - 3` 以下 | `0` 以上 `2^31 - 24` 以下 |

負の長さと、範囲を超える長さは、メモリが足りないときと同じ失敗 `4` になる。
値は作らず、ほかの値と使用量も変えない。
計量が無効な Wasm は、割り当てのほかの失敗と同じく、`$error` を書かずに `unreachable` で止まる。
ネイティブの文字列の連結 `Append` も、長さの和が `2^32 - 1` を超えるか、結果を割り当てられなければ、失敗 `4` になる。

負の長さと大きすぎる長さを各言語でどう扱うかは、次の表のとおりである。

| 言語 | 負の長さ | 大きすぎる長さ |
| --- | --- | --- |
| Haskell | 失敗 `4`。`listArray (0, -5) []` のように空の範囲から作る配列は、長さ `0` | 失敗 `4` |
| OCaml の `Array` と `Bytes` | `Invalid_argument`。文面は OCaml と同じ関数の名前 | `Sys.max_array_length` か `Sys.max_string_length` を超えれば `Invalid_argument`、超えなければ失敗 `4` |
| OCaml の `Bigarray` | `Invalid_argument "Bigarray.create"` | 要素の数の積が途中で一度でも `2^32 - 1` を超えれば失敗 `4` |
| Scala 3 の `new Array` | `NegativeArraySizeException`。文面は長さの十進数 | 失敗 `4` |
| F# の `Array.zeroCreate`、`Array.create`、`Array.init` | `System.ArgumentException` | 失敗 `4` |
| Koka の `vector` | 長さ `0` | 失敗 `4` |
| Idris 2 の `newArray` と `newBuffer` | 失敗 `4` | 失敗 `4` |

旧形式 `.mcor` の後方互換として、`lower_frontend_core` は `FrontendExpr::Perform` の `(eff, op)` が `host_effects` に一致し、かつ同モジュール内に `Handle` がないか当該 `op` を捕捉する `Handle` がない場合に `CoreExpr::HostCall` へ自動正規化する（[ADR 0144](adr/0144-separate-host-call-from-algebraic-effects.md)）。
関数の名前は、モジュールの中で一つずつである。`validate` は、同じ名前の関数が二つあれば、中身が同じでも `func '<名前>' is defined twice` の誤りにする。モジュールをつなぐ前の `validate_structural` は、この検査をしない（[ADR 0272](adr/0272-reject-duplicate-haskell-definitions.md)）。
`erased_params` に指定されたパラメータが関数本体で値として参照されている場合は `LowerError` を返し、参照されない場合は `run_phase1_passes` の `strip_erased_call_args` が `App` と `Closure`（未捕捉パラメータがある場合はラッパー関数を生成）の双方から消去位置を除去する（[ADR 0091](adr/0091-mcore-ir-records-erasure-and-uniqueness.md)）。
複数モジュール結合には `link_frontend_modules` と `link_mcore_binaries`（およびコンパイルまで一括で行う `compile_mcore_binaries`）を備え、完全一致する共有定義を冪等に重複除去しつつ、タグ、本体、またはシグネチャが衝突する別定義を `CompileErrorKind::Validation` で拒否する（[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)）。
`crates/mimoid-ir/src/mcore/` は `CoreProgram` を受け取って ANF と Join Point（`Join` と `Jump`）を核とする `mCore` 上で 4 段階純粋性階層（`TotalPure`、`PartialPure`、`ReadOnlyEffect`、`MutOrHostEffect`）を推論し、以下の変換と最適化を行う（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0150](adr/0150-ir-module-decomposition-shared-analysis-and-frontend-ast.md)）。
サンクを要求する `Force` は、対象が値の形の式ならその純粋さ、ほかの式なら `PartialPure` 以上とする。サンクの評価は止まりうるので、結果を使わない要求も消さない（[ADR 0473](adr/0473-treat-a-force-as-an-operation-that-may-stop.md)）。
`FrontendExpr` と `CoreExpr` は 33 バリアントの式本体を [crates/mimoid-ir/src/expr.rs](../crates/mimoid-ir/src/expr.rs) の `define_expr_node!` で共有しつつ、`.mcor` v1/v2 バイナリ互換を保つため論理的に別型として維持している。`FrontendExpr` は `(String, f64, Option<Purity>)` を保持する一方、`CoreExpr` は `(SymId, u64, Purity)` を保持し、`CoreProgram` は `syms: SymTable` と O(1) 添字サイドテーブル `func_by_sym: SymIdMap<usize>` および `ctors: SymIdMap<CtorInfo>` を持つ（[ADR 0150](adr/0150-ir-module-decomposition-shared-analysis-and-frontend-ast.md)）。`lower_frontend_core` が文字列を `SymId` へインターンし、`core_expr_to_frontend`、`core_func_to_frontend`、および `Display for CoreProgram` が `&SymTable` から元の識別子名を復元する。

- **型クラスの単相化展開**: 静的型が確定したクラスメソッド呼び出しを対応する `instance` 実装への直接呼び出しへ展開し、実行時の辞書引きを消去する（`$` 分割インスタンス不在時は早期終了し、`func.body.clone()` の二重実行は行わない。`ADR 0002` / `ADR 0011` の Emet 契約維持のため `specialize_typeclasses` を保持し、[ADR 0148](adr/0148-mcore-demand-analysis-inline-budget-and-simplify.md) 第 5 節の削除は見送り）。
- **依存型消去と制約抽出**: 値添字や証明引数を `Erased` として除去し、`Assume` へ抽出した条件を後段の分岐削除へ引き渡す。
- **Algebraic Effect の分類低下と静的越境降下**: ハンドラ本体を `TailResumptive`（本体が `Resume` だけの節）、`Abortive`（再開しない節）、`GeneralCont`（ほかの節）に分類し、`Handle` ごとに次の順で下げかたを一つ選ぶ（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)、[ADR 0017](adr/0017-tail-resumptive-unit-args-and-showcase-alignment.md)、[ADR 0232](adr/0232-run-nested-effect-handlers-correctly.md)）。
  1. 全ての節が `TailResumptive` で、本体が関数の中で閉じるなら、`Perform` を節の本体に置き換え、継続クロージャもバウンス表現も作らない。同じ `Handle` の操作を起こす節と、バウンス表現を返す関数を呼ぶ節は置き換えに使わない。内側の `Handle` が受ける操作も置き換えない。
  2. 本体、節、`ret` 節から、外側の `Handle` か関数の外へ操作が届くなら、バウンス表現に下げる。
  3. それ以外は、`Perform` の後の計算を関数 `_kcont_<番号>` に移し、節の `Resume` をその呼び出しに変える。`ret` 節を必要に応じて関数へリフティングしたうえで `If` と `Case` の各分岐へ `Handle` を押し下げ、`Let.body`、`Prim`、`MakeCon`、`App`、`BuiltinCall`、`Closure`、`CallClosure`、`Force` を左から右の評価順で走査して連続 `Perform` を反復展開する。引数が範囲の中の束縛を使う `Perform` は、束縛ごと取り出す。

  どの下げかたでも、`Perform` は、実行のときに最も内側にあってその操作を受ける `Handle` の節に届く。節と `ret` 節の中の `Perform` は、その `Handle` より外側に届く。
  `TailResumptive` ハンドラは同一関数内展開と越境証拠渡しの双方で `h.params.len() <= args.len()`（`h.params = []` かつ `args = [UnitLit]` の `perform Op ()` を含む）の `Perform` だけを整合して処理し、余剰実引数は左から右の評価順を保った未使用 `Let`（`Purity::TotalPure`）として保持する。
  一方、`h.params.len() > args.len()`（実引数不足）の `Perform` は展開せず未捕捉エラーとする（[ADR 0017](adr/0017-tail-resumptive-unit-args-and-showcase-alignment.md)）。
  関数境界を越える `Perform` に対しては静的コールグラフ解析で到達可能な操作だけを特定し、関数ごとに証拠渡しかバウンス表現を選ぶ。
  証拠渡しでは、関数は単一の証拠ベクトル引数 `__ev_vec: ValType::HeapPtr`（タグ `TAG_EVIDENCE_VEC = 0x4556_5643` のコンストラクタ `__EvidenceVec`）を受け取り、各 `Perform` で固定スロットの `LoadField` と `__ev_apply_<引数の数>` の呼び出しにより O(1) で節を呼び出す。`erased_params` と `unique_params` の位置は `+1` ずらす（[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)、[ADR 0093](adr/0093-mcore-generalized-evidence-passing.md)、[ADR 0232](adr/0232-run-nested-effect-handlers-correctly.md)）。
  バウンス表現では、関数は値の `__EffDone` か、起こした操作とその後の計算の `__EffYield` を返し、`Handle` がそれを見て節を選ぶ。純粋関数は変更しない（[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)）。
  バウンス表現の `TryCatch` は、本体が起こした操作から再開した残りの本体にも、同じ `TryCatch` を付ける。例外を受けた後の節には付けないので、節が操作の後に投げた例外は、外側の `TryCatch` へ届く。
  操作を起こす関数は、次のどれかに当たるならバウンス表現を、当たらないなら証拠渡しを使う。この判定は、変わらなくなるまで繰り返す（[ADR 0232](adr/0232-run-nested-effect-handlers-correctly.md)）。
  - どこかの `Handle` が `GeneralCont` か `Abortive` の節で受ける操作を起こす。
  - バウンス表現の関数を呼び、その操作を外へ出す。
  - バウンス表現の関数の中から呼ばれ、操作がその関数の外へ出る。
  - 起こした操作が届く節が、`GeneralCont` か `Abortive` の節で受ける操作を起こすか、バウンス表現の関数を呼んで操作を外へ出す。
  - クロージャにする式がプログラムにある。クロージャの `Perform` は呼んだ場所の `Handle` に届く必要があり、証拠ベクトルは作った場所のものしか渡せない。

  バウンス表現の関数の中で、一つのクロージャの呼び出しに来る関数のうち一つでもバウンス表現なら、来る関数の全てをバウンス表現にそろえる。名前で直接呼ばれる関数と `pub` の関数は元の形も残し、バウンス表現の包み `<名前>__1eff_clo` を作る。`Handle` の外でバウンス表現の関数を呼ぶ式は、`__eff_unwrap` で値を取り出す（[ADR 0232](adr/0232-run-nested-effect-handlers-correctly.md)）。
  クロージャの呼び出しに来る関数は、作った場所から次の道で運ばれるものを全て数える: 関数とクロージャの呼び出しの引数、戻り値、`Perform` の引数から節へ、`Resume` の値から `Perform` へ、`Throw` の値から `TryCatch` へ。
  バウンス表現に下げる関数の `Join` は、本体が再開するなら `Jump` の場所に展開し、再開しないなら関数に持ち上げる。
  一つの経路で 2 回以上 `Resume` するマルチショット継続は構造化エラーを返す。`Join` の本体の `Resume` は、そこへの `Jump` の所で数える。
  外部ホスト呼び出しは `FrontendExpr::HostCall` および `CoreExpr::HostCall` として代数的エフェクト `Perform` から分離し、`Handle` 降下後に `mssa.rs` が `host_effects` 表の宣言（`Purity` は `ReadOnlyEffect` または `MutOrHostEffect` のみ許可）と照合して `SsaInst::HostCall` へ変換する一方、`mssa.rs` へ到達した `CoreExpr::Perform` は未捕捉エフェクトエラー（`CompileErrorKind::UnhandledEffect`）として拒否する（[ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0144](adr/0144-separate-host-call-from-algebraic-effects.md)）。
  評価が操作を起こしうるサンク（作用サンク）は、下げかたを選ぶ前に、状態を持つセルと、評価する関数 `__et_eval_<番号>_<名前>` に変える。要求はその関数の呼び出しになるので、操作は、要求した場所で有効な節に届く。`CycleMode` が `StrictCycleError` の束縛は変えない（[ADR 0472](adr/0472-evaluate-effectful-thunks-where-they-are-requested.md)）。
  - 作用サンクは、`Perform`、操作を起こしうる関数の呼び出し、ほかの作用サンクの要求のどれかを値に含むサンクと、値が作用サンクになるサンクである。再帰の束縛の組に一つでもあれば、組のサンクを全て作用サンクとして扱う。
  - セルの状態は、未評価の `__EtTodo`、評価中の `__EtBusy`、評価済みの `__EtDone` である。`__EtBusy` は、評価の残りを持つ計算の数を持つ。結果は一つのセルに覚え、同じ計算を二度再開したときも共有する。
  - 別の関数やデータへ渡すサンクは、セルと外の変数を並べた `__EtThunk<番号>` にする。作用サンクが入りうる値の `Force` は、タグで評価する関数を選ぶ `__et_force_<番号>` の呼び出しになる。
  - 評価中のサンクを要求すると、束縛の出自を付けて `ERR_CYCLIC_THUNK` で止まる。評価の途中で操作が起きた後も、節がまだ再開しうるなら同じである。プログラムがもとから持つ `CaptureCont` の節が受けた評価は、節の初めで未評価に戻す。
  - 節の経路に `Resume` がもう残っていない所で、途中の評価を捨てる。残りを持つ計算が無くなったサンクは未評価に戻り、次の要求は最初から評価する。値の計算や、再開する前の節が例外で抜けたときも、同じく未評価に戻す。
  - 入りうる作用サンクは、変数、関数の結果、構築子の欄、`Ref` と配列の要素のような場所ごとに求める（[ADR 0477](adr/0477-stop-an-effectful-thunk-only-when-it-performs-outside-its-handlers.md)）。
  - ハンドラの節が再開の前に例外で抜けるときは、中断した評価を放してから投げ直す。放した評価は、次の要求で最初から始まる（[ADR 0477](adr/0477-stop-an-effectful-thunk-only-when-it-performs-outside-its-handlers.md)）。
  - タグで選ぶ要求は、操作を起こす節が無い所でも、作用サンクが実際に来なければ値を返す。公開関数、`main`、CAF から節を通らずに呼ばれる関数には、節の無い操作を `__unsupported`（コード 14）の停止に置き換えた写しを使う。クロージャを呼ぶ所は、停止する節で囲む。要求した場所に節が無いと変換時に分かる操作は、コンパイルエラーのままである（[ADR 0477](adr/0477-stop-an-effectful-thunk-only-when-it-performs-outside-its-handlers.md)）。
  - 中断しうる関数では、値が既にあるときに続きの関数を直接呼ぶ。末尾でない再帰は、ふつうの関数と同じくスタックを使わない形に変わる（[ADR 0477](adr/0477-stop-an-effectful-thunk-only-when-it-performs-outside-its-handlers.md)）。
  - 節のサンクの中の `Resume` は、サンクを要求した所で再開する。節のクロージャの中の `Resume` は、クロージャを呼ぶたびに再開する。このような節は `CaptureCont` に変え、継続を再開するクロージャ（再開の値）を持たせて、サンクとクロージャの中の `Resume` をその呼び出しに置き換える。本体に `Resume` を持つ関数は、再開の値を最初の引数で受ける写しを節ごとに作る（[ADR 0483](adr/0483-resume-from-a-thunk-or-a-closure-where-it-is-requested.md)）。
  - 再開の値か、それを捕まえたサンク、クロージャ、データをこの後で使う間は、節がまだ再開しうるとみなす。関数へ渡したものは、その呼び出しが終わるまで使うとみなす。整数の演算と比較の結果と、その被演算子に直接使う変数は、数か真偽値なので除く。呼ばれる関数が使わない引数に渡すサンクとクロージャは、渡す前に消す（[ADR 0483](adr/0483-resume-from-a-thunk-or-a-closure-where-it-is-requested.md)）。
  - `Resume` を含むクロージャの本体に `Resume` しない枝があっても、区別しない。その枝で途中の評価のサンクを要求すると、`ERR_CYCLIC_THUNK` で止まる（[ADR 0483](adr/0483-resume-from-a-thunk-or-a-closure-where-it-is-requested.md)）。
  - `CaptureCont` の節を持つ `Handle` が、中断しない関数の、どの `Handle` の中でもない所にあるときは、結果の `__EffDone` を外して返す（[ADR 0483](adr/0483-resume-from-a-thunk-or-a-closure-where-it-is-requested.md)）。
  - 作用サンクのあるプログラムでは、`__EffYield` の最後に、途中の評価の一覧 `busy` を足す。また、要求、呼び出し、操作、停止を含みうる被演算子を、最後の一つを除いて `Let` で束縛し、左から右の順を保つ。
  - 作用サンクの無いプログラムの出力は変わらない。
- **値評価、サンク制御、木刈り込み、および記号索引高速化**: `where` ブロック内の相互参照および後方参照の依存順整列、非再帰小関数の α 変換付き予算付きインライン展開（`InlineBudget`: 単一使用と `InlineHint::Always` を優先し、複数使用の通常関数は `multi_use_max_calls = 8` およびノード数 `> 16` 時の `call_count * node_count <= 128`、呼び出し元 `caller_max_nodes = 2048`、プログラム全体増加上限 `max(initial_total_nodes / 2, 4096)` を課し、`InlineHint::Never` を除外）と `SimplifyCtx::changed` による差分判定付き簡約の反復（最大 4 周、変化なし早期終了）、片側分岐や純粋な `Let`、`LetThunk`、`LetRec`、および `Join` の継続 `cont`（`Join` 本体が束縛を参照しない場合）内側への無コピー条件付きサンク沈降（インライン展開後にも再実行）、3 値後ろ向き需要解析（`Demand::{Absent, Lazy, Strict}` および関数間 `strict_params` 最小不動点）に基づく `StrictCycleError` と非自己循環 `CycleMode::Blackhole` の正格化（`Demand::Strict` または副作用と `Force` を含まない 8 ノード以下の `TotalPure` 式に限り、レキシカルシャドーイングを守る `unforce_var` を適用してボトム意味論を保存）、未使用の純粋・`PartialPure` な `LetThunk` と到達不能 `LetRec` 束縛の除去（単一非再帰残余は `Let` または `LetThunk` へ降格）、拡張 `Force` 畳み込み（`Force(Force)`、`RefGet`/`ArrayGet` を除く `Prim`、`BigIntLit`、`HostOpaqueLit`、`Erased`、および `SimplifyScope::whnf_vars` による既知 WHNF 変数）、定数畳み込み、死滅分岐除去、手続き間純粋性伝播、および `optimize == true` 時に公開関数（`is_pub`、`"main"`、`"mimoid_entry"`）から到達できない非公開関数を除去する `prune_unreachable_funcs`（起点がない単体モジュールでは除去しない）を行う（[ADR 0008](adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0015](adr/0015-known-closure-and-constructor-unboxing.md)、[ADR 0019](adr/0019-general-letrec-and-updatable-thunks.md)、[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)、[ADR 0148](adr/0148-mcore-demand-analysis-inline-budget-and-simplify.md)）。
  コンパイラ内部の文字列比較と動的確保を抑えるため、[src/sym.rs](../src/sym.rs) の依存なしデータ構造群（FNV-1a オープンアドレス表を用いる `SymTable` と `SymMap`、連番識別子 `SymId`、および密な `BitSet`）を最適化パスとコード生成バックエンド（`src/mcore.rs`、`src/mssa.rs`、`src/wasm.rs`、および `src/native/`）へ適用し、`program_has_effects` による `CoreExpr::Handle` のみの早期終了 AST 走査でハンドラ不在モジュールの効果解析を省略し、`analyze_program_effects` および `uncaught_ops_in_expr` では `EffectSetTable`（`SymTable` と `BitSet`）および AST 非クローン型の `ClosureCallEdge` 走査を用いて、`simplify_core` 系パスの変数置換および制約環境には内部構造体 `SimplifyScope` の環境共有を用いる（[ADR 0031](adr/0031-symbol-interning-and-dense-compiler-tables.md)、[ADR 0144](adr/0144-separate-host-call-from-algebraic-effects.md)）。
- **既知クロージャの直接化と既知コンストラクタ消去**: `Closure` リテラルおよび `Let` 束縛された既知クロージャへの `CallClosure` について、アリティ一致時は直接呼出し `App` へ書き換え、不足時はキャプチャ追記済み `Closure` へ正規化する（[ADR 0015](adr/0015-known-closure-and-constructor-unboxing.md)）。
  あわせて `MakeCon` およびその `Let` 束縛変数に対する `Case` を静的に解決してフィールドを束縛展開し、`If`、`Let`、`Assume`、または全枝が `MakeCon` を返す小規模 `Case`（継続 64 ノード以下かつ対象 128 ノード以下）への制限付き `Case` 押し下げによって中間確保を融合し、参照がゼロになった `Purity::TotalPure` の `Let` 束縛を除去する。
- **非末尾再帰の有界直接再帰と自動 CPS 変換**: 最適化後に残る再帰的な強連結成分（SCC）から非末尾の再帰呼出しおよび再帰内非末尾クロージャ適用を検出し、継続渡し形式 `f__1cps(..., k)` へ変換して全再帰呼出しを末尾位置（`App { is_tail: true }` および `CallClosure { is_tail: true }`）へ揃える（[ADR 0004](adr/0004-auto-trampoline-fallback.md)）。その際、捕捉変数が複数の継続クロージャでは仲介コンストラクタを作らず `CoreExpr::Closure` へ複数 `captures` を直接保持する（[ADR 0032](adr/0032-cps-trampoline-frame-consolidation.md)）。
  非末尾クロージャ適用を含まない対象関数については、残余深さ上限（`DIRECT_DEPTH_LIMIT = 64`、`ValType::Scalar`）を引数に取る直接再帰版 `f__1direct` を併せて生成し、公開入口 `f` から初期深さ `64` で呼び出して対象関数間の直接呼出しを `g__1direct(..., depth_rem - 1)` として維持し、残余深さが `0` 以下になった時点で共有の `__tramp_id_closure` を渡して `f__1cps` へ引き継ぐ（[ADR 0014](adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)、[ADR 0101](adr/0101-bound-native-stack-usage-for-generated-parsers.md)）。
  元の関数の返り値の型が `Scalar` か `Float64` のとき、`f__1cps` は継続と同じ統一した表現（`ValType::Unknown`）を返し、`f__1cps` と継続の間の末尾呼出しを末尾のまま保つ。`f` と `f__1direct` の返り値の型は変えず、`f__1cps` の呼出しを末尾に置かずに、例外の検査の後で生の値へ変換する。`f__1direct` は `f__1cps` の結果と直接の再帰の結果を枝ごとに返すので、浅い再帰は生の値のまま計算する（[ADR 0235](adr/0235-return-uniform-values-from-cps-functions.md)）。
  自己末尾再帰および相互末尾再帰の SCC は対象外とし、深さカウンタや CPS 変換を挿入しない（[ADR 0004](adr/0004-auto-trampoline-fallback.md)、[ADR 0014](adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。
  再帰の輪は直接の呼び出しだけで数え、`CoreExpr::Closure` を作る所は数えない。クロージャを通る末尾でない再帰は、スタックを使う（[ADR 0237](adr/0237-keep-tail-calls-through-closures.md)）。
  CPS 変換と、効果ハンドラを `__EffDone` と `__EffYield` へ降ろす変換は、対象の本体にある `CoreExpr::Join` を関数 `__tr_join_<番号>` へ持ち上げる（`lift_joins_for_cps`、[ADR 0229](adr/0229-lift-nested-join-points-in-cps-recursion.md)）。
  一つの `Join` を持ち上げるときは、`cont` の中のその `Join` への `Jump` をすべて関数の呼び出しに変えてから、`cont` の中の `Join` を持ち上げる。そのため、内側の `Join` の `body` から外側へ飛ぶ `Jump` も呼び出しに変わる。`Jump` は最も内側の同じ名前の `Join` へ飛ぶものとし、同じ名前の内側の `Join` の中は書き換えない。
  持ち上げた関数は、`body` が使う外側の変数を引数で受け取る。`cont` の中で同じ名前が束縛されている変数には `cont` の前で別名 `<名前>__jc<番号>` を付けて渡すので、`body` は常に `Join` の位置で見える値を読む。
  自分の `body` から自分へ飛ぶ `Join` と、同じ名前の内側の `Join` の `body` からの `Jump` は扱わない。
  `Handle`、`LetThunk`、`LetRec`、`TryCatch`、および呼び出しの引数の中の `Join` は、効果ハンドラを降ろす変換だけが持ち上げ、CPS 変換は持ち上げない（[ADR 0232](adr/0232-run-nested-effect-handlers-correctly.md)）。

`crates/mimoid-ir/src/mssa/` は `mCore` をブロック引数付き CFG-SSA（`mSSA`）へ低下させる。
CFG 構造と `BitSet` 生存区間解析は `mssa/analysis.rs` の `CfgAnalysis` および `compute_liveness_bitsets` へ集約され、`mimoid-native` のレジスタ割り付けも同じカーネルを共有し、循環クロージャ `LetRec` 分解（`break_cyclic_closure_letrecs`）は `mcore/thunk.rs` へ移設されて `CoreProgram` 上でインプレース実行され、`analyze_local_allocs` は `lower_trampolines` の後段に統一されている（[ADR 0150](adr/0150-ir-module-decomposition-shared-analysis-and-frontend-ast.md)）。
この段階では、Tarjan の強連結成分（SCC）分解による一般 `LetRec` のトポロジカル降下と単一セル更新可能サンク `TAG_THUNK`（`0x5448_4E4B`、`max(32, 24 + captures.len() * 8)` バイト、`[+12]` `meta = (result_traced << 31) | cap_count`、`[+16]` 直接関数ポインタ / Wasm テーブルインデックスまたは `MultiThread` `owner_tid`、`[+24..]` 捕捉スロットまたは評価済みキャッシュ、`Unforced` / `Blackhole` / `Evaluated` 状態機械、評価完了時の捕捉値解放、および再入 `ERR_CYCLIC_THUNK = 3` 停止）、循環データ構造や一般循環 `LetThunk` / `LetRec` の単一セルフィールド後埋め（`StoreField`）と、そのセルの扱い（循環を回収する構成では `MakeCyclic` で候補にし、ほかの構成では `MakeImmortal` で不死にする。[循環する値の回収](#循環する値の回収)、通常非循環サンクは `rc = 1`）、自己末尾再帰および `While` 式の CFG ループ変換、相互末尾再帰の `TailCall` 維持、借用推論（`LoadField` 由来の検査対象についても所有権移動と実行時 `rc == 1` 検査の前提で `DropReuse` を許可）、および同期例外 `Throw` と `TryCatch` の状態フラグ（`EXC_ACTIVE` と `EXC_VAL`）検査付き巻き戻しを行う（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0019](adr/0019-general-letrec-and-updatable-thunks.md)、[ADR 0021](adr/0021-mutable-arrays-loops-and-exceptions.md)、[ADR 0145](adr/0145-single-cell-thunk-direct-call-and-escape-adapters.md)、[ADR 0146](adr/0146-perceus-ownership-unification-reuse-and-remove-hcon.md)、[ADR 0147](adr/0147-interprocedural-may-throw-exception-analysis.md)）。
例外アンワインド検査（`ExcCheck`）の発行は、プログラム全体の `has_exceptions` や呼び出し先の `Purity` ではなく、コールグラフ上の `may_throw` 不動点解析と入口・`TryCatch` 到達解析（`ExceptionAnalysis`、`analyze_exceptions`）に基づいて決定する。
到達可能な `Throw`、外部ホスト呼び出し（`Perform`）、組み込み呼び出し（`BuiltinCall`）、および未登録関数呼び出しのいずれも存在しない場合、`ExcCheck` と `ExcTake` を一切発行しない。
到達可能な例外源が存在する場合でも、直接呼び出し（0 引数 `Var` 呼び出しを含む）は `func_may_throw == true` のときのみ、サンク強制（`Force`）と間接呼び出し（`CallClosure`）は対象が既知の非例外値・非例外サンク・非例外クロージャと証明できないときのみ、`ExcCheck` を発行する。
また、本体が `may_throw == false` と証明された `TryCatch` は `catch_bb` と `ExcTake` を生成せずに本体だけを降格し、到達不能な関数内の `Throw` は `SsaTerm::Trap` へ降格し、降格後の後処理で不要になった `ExcCheck`、`ExcTake`、および到達不能な例外ブロックを `cleanup_dead_exc_checks` で除去する（[ADR 0147](adr/0147-interprocedural-may-throw-exception-analysis.md)）。
例外を投げた関数は、値の代わりに 0 を返す。`Float64` と宣言した関数では `0.0`、ほかの型の関数では整数の 0 であり、統一した表現ではタグの付いた 0 になる（[ADR 0238](adr/0238-return-correctly-from-expanded-tail-calls.md)）。
例外の枝か、呼び出しと `ExcCheck` の間で、呼び出しの結果を解放するときは、宣言した型が `HeapPtr` でも値のタグを調べる（[ADR 0218](adr/0218-check-the-tag-of-unwound-results.md)）。
`Float64` を返す関数で、統一した表現を返す末尾の呼び出し（直接の呼び出しとクロージャの呼び出し）を開くときは、呼び出しの直後に結果を変換する。例外の命令を持つプログラムでは、変換の前に `ExcCheck` を入れ、例外のときは `0.0` を返す（[ADR 0238](adr/0238-return-correctly-from-expanded-tail-calls.md)）。
なお、`CoreHostEffect` への `may_throw` 属性追加は `mcore.rs` の競合回避のため未実装であり、すべての `Perform` および `BuiltinCall` は保守的に `may_throw = true` として扱う。
あわせて最適化パスとして、`Assume` に基づく恒真分岐畳み込み（`ConstraintElimination`）、純粋条件式の `Select` 化、`bb0 -> bb1` ループに対する非トラップかつ非確保の `TotalPure` 演算限定投機 LICM（正確な整数の `Add`、`Sub`、`Mul` と、生の整数だと分からないものは動かさない、[ADR 0170](adr/0170-report-numeric-failures.md)）、支配関係に基づく CSE と 64 ビット定数畳み込み、64 ビットラップ整数加減算（`Add` および `Sub`）のループ不変式を含む再結合、未参照純粋命令と不変ループブロック引数を除去する `dce_ssa` および `prune_loop_block_args`、`Case`、`App`、および `CallClosure` の末尾文脈へ伝播する FBIP の `AllocReuse` 最適化、前方データフロー一意性解析（`unique_params` および関数内単一所有定義から `DropReuse` を省いて `AllocReuse` の `guaranteed_unique: true` による分岐無しインプレース更新へ変換）、ならびに保守的関数内脱出解析（非脱出の `AllocCon` へ `is_local: true` を設定してフレーム上の固定領域または Wasm 線形メモリ上の局所スタック領域へ確保し、構築子そのものの `Dup` と `Drop` を省略）を行う（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0008](adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0030](adr/0030-mssa-dce-reassociation-and-valtype-propagation.md)、[ADR 0092](adr/0092-mssa-perceus-uniqueness-and-local-alloc.md)、[ADR 0174](adr/0174-keep-local-constructor-fields-alive.md)）。

最適化を有効にし、燃料計量を無効にしたコンパイルのデッド命令除去では、用途数が 0 になった除去可能命令を作業リストに入れる。
取り除いた命令のオペランドの用途数を更新し、最後に除去対象だけを取り除く。
残る命令の順序と削除判定は従来の反復方式と同じで、重複定義がある関数では反復方式を用いる（[ADR 0044](adr/0044-mssa-worklist-dead-instruction-elimination.md)）。

CSE は、同じブロックの中で、同じ引数を渡す純粋な関数の呼び出しを一つにまとめる。
まとめた結果の `Dup` と `Drop` は CSE では加えず、後の参照カウント挿入が使用と生存から決める。
空でない `unique_params` を持つ関数がプログラムに一つでもあるときは、戻り値の型がヒープを指さない生の型の呼び出しだけをまとめる。
一つにまとめた値を、その場で書き換える関数へ渡すと、もう一方の使用が書き換えた後の値を読むためである（[ADR 0177](adr/0177-remove-extra-dup-from-call-cse.md)）。

`mSSA` は高レベル型付き SSA（HLIR：`HlirProgram` / `HlirFunc` / `HlirBlock` / `HlirInst`）と低レベル表現 SSA（LLIR：`LlirProgram` / `LlirFunc` / `LlirBlock` / `LlirInst`、および境界検査 `is_hlir_inst` / `verify_hlir_boundary`）の 2 層境界を持つ（[ADR 0149](adr/0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)）。
`mSSA` での値種別管理と参照カウント挿入では、半束結合および関数間固定点伝播に基づく仮想レジスタ `VReg` ごとの `ValType` 推論（`Scalar`、`Float64`、`HeapPtr`、`SmallInt`、`TaggedImm63`、`HostOpaque`、`Bytes`、`Simd128`、`Simd256`、`Unknown`）を用いる（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0030](adr/0030-mssa-dce-reassociation-and-valtype-propagation.md)、[ADR 0050](adr/0050-call-haskell-functions-from-a-host-with-byte-strings.md)、[ADR 0149](adr/0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)）。
`infer_vreg_types_with_analysis` は、`analyze_closed_ctor_fields_per_fn_with_seeds` を 1 回だけ実行して `HlirTypeAnalysis` に保持し、`alloc_ctor_fields` シード、`ClosedCtorFieldKind::Exact(ValType)`、`Force` 発生元追跡、`ApplyClosure` 発生元追跡、および局所閉包クロージャへの引数型伝播を用いて `Unknown` を削減する（[ADR 0149](adr/0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)）。`Force` の結果を `HeapPtr` とするのは、サンクの関数が評価済みの値だけを返すと分かるときに限り、サンクを返しうるときは `Unknown` とする。
`insert_perceus_rc` は非 RC 型（`Scalar`、`Float64`、`TaggedImm63`、`Simd128`、`Simd256` 等）のスキップ件数を `rc_scalar_skipped` に集計し、`infer_vreg_types` の直接呼び出しでも既存の `Scalar` `Dup` / `Drop` を削除して計上する（[ADR 0030](adr/0030-mssa-dce-reassociation-and-valtype-propagation.md)、[ADR 0149](adr/0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)）。
`compute_escaped_vregs_into` は逆ポストオーダーと支配木（`compute_idom_rpo` / `dominates`）でループバックエッジのみを検出し、外部へ逃げない `AllocThunk` の捕捉値を不当に逃避扱いしない（[ADR 0149](adr/0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)）。
実際のコード生成では、Wasm 側とネイティブ 4 ターゲット側ともに `may_be_heap_ptr` により `Scalar`、`Float64`、および `TaggedImm63` で `Dup`、`Drop`、および `Force` を省略し、`ConcurrencyMode::SingleThread` の AArch64 では `Dup` / `Drop` にインライン高速パス（`tbnz`、`<= 0xFFF`、`cmn_w_imm1_overflow`、`rc > 1` インライン増減、`rc == 1` のみ `__mimoid_drop` 呼出）を展開し、Wasm32 の非既知 `HeapPtr` `Dup` / `Drop` では `(src & 1) == 0` ガードを呼出側に展開し（`SmallInt` では、関数のローカルの数（下記の使い回しの後の数）とガードの数の積が `2^20` を超えると展開せず、ランタイムの関数だけが即値を調べる）、x86_64 では型が `SmallInt`、`Unknown`、または不明の `Dup` / `Drop` で、最下位ビットが 1 ならランタイムの関数を呼ばない（[ADR 0053](adr/0053-uniform-representation-for-values-in-untyped-positions.md)、[ADR 0149](adr/0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)、[ADR 0174](adr/0174-keep-local-constructor-fields-alive.md)）。
そのほかの `VReg` に対しては、まず型推論（`infer_vreg_types`）と均一表現ボックス化（`insert_uniform_boxing`）を終えた後で、単一のプログラム全体所有権・借用不動点解析（`analyze_ownership_and_borrowing`、`OwnershipSummary`）、再利用安全性検証および前方一意性解析（`plan_reuse_and_uniqueness`、`ReuseSiteInfo`、DCE 済みフィールドの `LoadField` 補完（フィールドの種類は均一表現ボックス化と同じ `ctor_layouts` から取り、`RawScalar` と `Float64` は `Drop` しない。構築子が分からなければ再利用しない）、`rc > 1` フォールバック `dup_bb` での `Dup`、`rc == 1` 経路での未使用 RC フィールド `Drop`、および不健全な `DropReuse` の `AllocCon` への降格）、ならびに `BitSet` 生存集合に基づく単一 Perceus 参照カウント挿入パス `insert_perceus_rc`（完了後に `guaranteed_unique` の無分岐 `AllocReuse` を確定）を順に実行し（旧 `insert_shared_dups` と別個の `propagate_owned_params` は統合・廃止、`MakeImmortal`、局所割当 `is_local`、エスケープ解析に基づく借用パラメータ、および再利用消費後を除く）、`TailApplyClosure` の選択的展開、`TailCall` の `callee_borrowed` 整合、循環クロージャおよび `newtype` ラップ相互再帰サンクの非循環化、単一セルサンク評価完了時の捕捉要素解放、公開 FFI バイト列引数の所有権受け渡し、ならびに `arity > 32` コンストラクタの全フィールド解放を備える。ヘッダオフセット 12 のポインタビットマスク `ptr_mask`（`trace_in_ptr_mask` は `HeapPtr`、`SmallInt`、`HostOpaque`、`Unknown` で真、閉じた単型コンストラクタの `ClosedCtorFieldKind::RawScalar` フィールドは `0`、サンクは `meta` の bit 31 に `result_traced` を保持し `false` の場合は強制時の `__mimoid_dup` および解放時の `__mimoid_drop` を省略する）、フリーリスト未初期化確保パス（`__mimoid_alloc_uninit`）、および `__mimoid_dup` と `__mimoid_drop` による `TAG_CLOSURE`（ヘッダ 32 バイト、捕捉開始 `+32`）と `TAG_TRAMP_MORE`（捕捉開始 `+24`）の `cap_count` 分の捕捉要素、`TAG_THUNK`（未評価時は `cap_count` 分の捕捉要素、評価済み時は `result_traced == true` の場合のみ `[+24]`）、可変セル `TAG_MUTREF`、可変配列 `TAG_MUTARRAY`、およびバイト配列 `TAG_BYTEARRAY`（`ptr_mask = 0`）を含む再帰解放を挿入する（[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0020](adr/0020-float64-bitwise-and-string-primops.md)、[ADR 0021](adr/0021-mutable-arrays-loops-and-exceptions.md)、[ADR 0053](adr/0053-uniform-representation-for-values-in-untyped-positions.md)、[ADR 0092](adr/0092-mssa-perceus-uniqueness-and-local-alloc.md)、[ADR 0104](adr/0104-general-perceus-rc-and-closure-drop.md)、[ADR 0106](adr/0106-runtime-freelist-unboxing-and-simd-expansion.md)、[ADR 0127](adr/0127-perceus-rc-borrowing-and-freelist-optimization.md)、[ADR 0129](adr/0129-reclaim-runst-and-closure-heap-in-mcor.md)、[ADR 0145](adr/0145-single-cell-thunk-direct-call-and-escape-adapters.md)、[ADR 0146](adr/0146-perceus-ownership-unification-reuse-and-remove-hcon.md)）。ライブラリモードの Wasm とネイティブの `__mimoid_drop` は、この再帰解放をポインタ反転の反復で行い、最後でない子へ降りる前に回収中のセルの `rc` のワードへ `0x8000_0000 | i` を、スロット `i` へ親のセルを書くため、回収のコールスタック消費は値の形と深さによらない定数である。`DropReuse` は参照カウントが `1` ならセルをトークンとして返し、それ以外は不死でない参照カウントを `1` 減らすだけで回収しない（[ADR 0165](adr/0165-drop-thunk-results-with-pointer-reversal.md)）。リストの連結のランタイム（Wasm の `rt_append`、ネイティブの `__mimoid_append`）は、`PrimOp::Append` の両方のオペランドを借用とする参照カウントの挿入を変えずに、結果が指すことになるセルの参照カウントを自分で足す。左が `0` か `Nil` なら右を `Dup` して返し、左が `Cons` なら、新しいセルの `ptr_mask` を左のセルの `ptr_mask` と末尾の位置のビット `2` の論理和にし、左の `ptr_mask` が先頭の位置のビットを立てているときだけ写した先頭を `Dup` する。右は、末尾の再帰が左の終わりの `Nil` に着いたときに一度だけ `Dup` される。`x86_64` の `__mimoid_append` のフレームは、`rbp - 40` までの置き場が収まる 48 バイトである（[ADR 0195](adr/0195-keep-list-append-operands-alive.md)）。

Perceus が数える型は、ヒープの構築子が解放するフィールドの型（`trace_in_ptr_mask` が真の型）と同じで、`SmallInt` を含む。
`SmallInt` の値は、末尾呼び出しを普通の呼び出しに開く理由にしない。
公開でない関数への `TailCall` では、呼び出し先が `SmallInt` の引数の所有を受けとる。
公開の関数は `SmallInt` の引数を借用し、クロージャはすべての引数を借用する。
普通の呼び出しに開けない末尾呼び出しで値を渡される関数は、公開かどうかによらず、その引数を所有する。
その関数がクロージャのコードでもあれば、引数を借用して元の関数を呼ぶ入口 `…__entry` を作り、クロージャはそれを指す（[ADR 0146](adr/0146-perceus-ownership-unification-reuse-and-remove-hcon.md)）。
一つの呼び出しが、同じ値を借用の引数と所有の引数の両方に渡すときは、呼び出し元が `Dup` で参照を一つ残し、呼び出しの後に解放する（[ADR 0146](adr/0146-perceus-ownership-unification-reuse-and-remove-hcon.md)）。
これらを末尾で呼ぶときに渡した `SmallInt` は解放されず、63 ビットに収まらない値は、渡すたびに箱一つ分が漏れる（[ADR 0174](adr/0174-keep-local-constructor-fields-alive.md)）。

局所の構築子（`is_local: true`）は、フィールドの所有を次のように扱う。
所有するフィールドは、Perceus が数える型で、不死でないフィールドであり、借用した引数も含む。
所有するフィールドを持つ構築子は、`LoadTag`、`LoadField`、`Drop`、借用の引数のほかで使われるとき、別名があるとみなしてヒープに置く。
別名が無ければ局所に置き、構築子の `Drop` をフィールドの `Drop` に置き換える。
所有するフィールドを持たない局所の構築子は、構築子と、関数の外へ出ない `Copy` の `Dup` と `Drop` を消す。
構築子から読んだ値の `Dup` と `Drop` は、どちらの場合も残す。
ネイティブのバックエンドは、使う区間が重ならない局所の構築子に、スタックの同じ場所を使う。
区間は、その構築子を持つほかの構築子、クロージャ、遅延値を最後に使う所まで延ばす。持つ側がヒープにあっても同じである。
最適化が有効なときは、同じ関数で作った構築子への `Force` を、サンクの分割の前に構築子そのものへ置き換える（[ADR 0174](adr/0174-keep-local-constructor-fields-alive.md)）。

最適化が有効なときは、局所の構築子を決めた直後に、`elide_immediate_rc` が、即値だと分かる値の `Dup` と `Drop` を消す（[ADR 0224](adr/0224-skip-reference-counts-of-known-immediates.md)）。
即値だと分かる値は、63 ビットに収まる `BigIntLit` の結果、`ExactFromSmall` の結果、`ExactIsSmall` の検査で即値と分かった値である。
検査で分かるのは、検査が真のときに進む枝の先のブロックと、それが支配するブロックの中だけである。
検査の結果どうしの `BitAnd` は両方の値を、検査の結果とほかの真偽値の `BitAnd` は検査した値だけを、即値だと示す。
枝の先が、前のブロックを二つ以上持つとき、検査の真と偽で同じとき、関数の入口のときは、検査を使わない。
`Copy`、`Select`、ブロックの引数をまたいでは伝えない。

`check_rc_balance` は、関数の各経路で所有の数と解放の数を照合する試験用の検査で、コンパイルでは動かさない（[ADR 0174](adr/0174-keep-local-constructor-fields-alive.md)）。
`check_rc_balance_without_immediates` は、`elide_immediate_rc` の後に使う同じ検査で、経路の上で即値だと分かる値を数えない（[ADR 0224](adr/0224-skip-reference-counts-of-known-immediates.md)）。

`infer_vreg_types_with_analysis` の後、`insert_uniform_boxing_with_layouts` は `HlirTypeAnalysis::ctor_layouts` を再利用し、`Scalar` と `Float64` の生の位置とそれ以外の一様な位置（`Unknown`、`TaggedImm63`、クロージャ引数と捕捉値、サンク結果、可変セルと配列の要素、例外値など）の境界で `BoxInt`、`BoxF64`、`UnboxInt`、`UnboxF64`、`DecodeBits`、および 63 ビット即値向けの無分岐命令 `ConstTaggedInt`、`TagImm63`、`UntagImm63`（結果型 `ValType::TaggedImm63`、非 RC 対象、`trace_in_ptr_mask == false`）を挿入する（[ADR 0053](adr/0053-uniform-representation-for-values-in-untyped-positions.md)、[ADR 0067](adr/0067-uniform-value-comparisons-and-exactint-ops.md)、[ADR 0149](adr/0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)）。
一様な位置の整数は 63 ビットに収まれば `(n << 1) | 1` の即値に、収まらなければ 24 バイトの `TAG_BOXED_I64 = 0x4249_3634`（`ptr_mask = 0`、オフセット 16 に生 64 ビット値）に箱入れし、浮動小数点数は 24 バイトの `TAG_BOXED_F64 = 0x4246_3634` に箱入れする。
`SmallInt` 演算と `ExactIsSmall` と `ExactSmallVal` の引数には箱出しを挿入せず、`SmallInt` 演算ではない整数の比較演算（`Eq`、`Ne`、`Lt`、`Le`、`Gt`、`Ge`、`ULt`、`ULe`、`UGt`、`UGe`）の一様な引数には `DecodeBits` を挿入して即値と `TAG_BOXED_I64` と `TAG_BOXED_F64` のみ 64 ビット値へ復号する（[ADR 0067](adr/0067-uniform-value-comparisons-and-exactint-ops.md)）。
`Dup`、`Drop`、`DropReuse`、`Force`、および再帰解放のポインタ判定は、8 の倍数検査、下限検査（native は符号つき `0xFFF` 超、wasm は `rc_adjust` が `heap_init + 8` 以上かつ `force` が `DATA_BASE` 以上）、および wasm の `2^32` 未満検査のみで行い、`[HEAP_MIN, HEAP_MAX]` 範囲検査および `$heap_ptr` と `MIMO` 検査は用いない（[ADR 0053](adr/0053-uniform-representation-for-values-in-untyped-positions.md)）。

組み込み境界向けの特殊値表現として、`HostOpaque` は 24 バイトの不変オブジェクト `TAG_HOST_OPAQUE = 0x484F_5051`（`ptr_mask = 0`、オフセット 16 に生 `u64` ハンドル）として表し、ホスト境界で自動アンボックス化とボックス化を行う（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
また、外部公開関数および `AbiManifest`（`"mimoid.abi.v1"` の型タグ `6`）のバイト列引数・返却値・コンストラクタフィールド型 `ValType::Bytes` は、Wasm とネイティブ 4 ターゲットで共通の 16 バイトヘッダ `[rc: i32, tag: u32 = 0x4241_5252 ("BARR"), byte_len: u32, ptr_mask: u32 = 0]` に続けてオフセット 16 から `byte_len` バイトを配置（合計サイズは 8 バイト境界へ切り上げ）したヒープオブジェクトとして受け渡し、公開境界の `ValType::Bytes` 引数には外部所有権消費に合わせて借用時 `Drop` とエスケープ時 `Dup` を挿入する（[ADR 0050](adr/0050-call-haskell-functions-from-a-host-with-byte-strings.md)）。
一方、`ExactInt` 演算と `BigIntLit` は `SmallInt`（最下位ビット `1` の 63 ビット即値 `(n << 1) | 1` と最下位ビット `0` の `TAG_BIGINT = 0x4249_4E54` ヒープ表現）へ降下して、`crates/mimoid-ir/src/exact/` に mCore の関数として一度だけ書いた多倍長の計算で求め（「正確な整数の計算」の節）、有理数（`ExactRat`）は未実装のためホスト側境界として拒否する（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0185](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md)）。

`lower_trampolines` は、Wasm `PlainCall` 時の `TailCall`、ネイティブ ABI レジスタ上限（AArch64 は 8 引数、x86_64 は 6 引数）を超える `TailCall`、および末尾クロージャ適用 `TailApplyClosure` といった直接 TCO できない経路を統合トランポリンへ自動降格する（[ADR 0004](adr/0004-auto-trampoline-fallback.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0032](adr/0032-cps-trampoline-frame-consolidation.md)）。
この降格では、単一ヒープ確保のバウンスクロージャ生成命令 `SsaInst::MakeBounceClosure`（ヘッダタグ `TAG_TRAMP_MORE`）、末尾呼び出し側ステップ関数 `{callee}__1tramp_step`、末尾クロージャ適用側ステップ関数 `__tramp_apply_step_{arity}`、バウンス専用呼出 `SsaInst::ApplyBounce`、完了セル `TAG_TRAMP_DONE`、およびクロージャヘッダオフセット 20 のステップフラグ（`ClosureFlags` と `ApplyClosureStep`）を用いる（[ADR 0032](adr/0032-cps-trampoline-frame-consolidation.md)）。
トランポリンは、値を返す出口では、箱を生の値に変えた後に箱を解放する。例外の出口では、完了セルから値を取り出し、セルと値を別に解放する。値はタグの付いた 0 のことがあるので、タグを調べてから解放する（[ADR 0238](adr/0238-return-correctly-from-expanded-tail-calls.md)）。

単一スレッドの設定では、トランポリンの続きのセル（`TAG_TRAMP_MORE`）と完了セル（`TAG_TRAMP_DONE`）を、ヒープに確保せず、静的なデータの一つの場所に書く（[ADR 0264](adr/0264-stop-allocating-trampoline-cells.md)）。
場所の大きさは、プログラムの中で最も多い引数が入る大きさにし、トランポリンの無いプログラムには置かない。段の関数が返ってから、呼び出し側がセルを読み終えるまでの間に、ほかのコードは動かない。そのため、入れ子のループやホストからの呼び戻しが場所を上書きしても、値は変わらない。
セルが持つ参照は、呼ぶ関数に渡す。引数を借りる段の関数は、呼んだ後に引数の参照を減らす関数 `{callee}__tramp_step__own` を通して呼ぶ。`__tramp_apply_step_{arity}` は、クロージャを呼んだ後に、クロージャと引数の参照を減らす。
複数スレッドの設定では、セルを 1 回ごとにヒープに確保し、ループが解放する。
燃料を数える設定では、固定の場所に書くセルは燃料を使わない。ループの 1 回ごとの燃料は、ループの戻りの辺で数える。

クロージャを通る末尾呼び出しの輪（`maybe`、`>>=`、継続を渡すループなど）も、統合トランポリンに載せ、回数によらず決まったスタックで動かす（[ADR 0237](adr/0237-keep-tail-calls-through-closures.md)）。
`mssa/closure_flow.rs` は、値を箱に入れる前に、各クロージャがどの呼び出しに届くかを調べ、末尾呼び出しの輪に入る関数を見つける。一つの値に届くクロージャが 64 を超えたら、行き先の分からない値として扱う。
輪の関数は、元の関数を残し、直接呼ぶ写し `F__cyc`（引数を所有する）と、クロージャから呼ぶ写し `F__cycl`（引数を借りる）を作る。どちらも統一した表現を返す。写しと元の関数の対応は `SsaProgram.closure_cycles`（`ClosureCycles`）が持ち、関数の名前では見分けない。
輪の中では、直接の写しへの末尾呼び出しは段の関数どうしの末尾呼び出しになり、クロージャの末尾呼び出しはバウンスクロージャを返す。輪への入口は元の関数の中のクロージャの末尾呼び出しで、クロージャがステップフラグを持つときだけループを始める。輪に入らない呼び出しは、元の関数を直接呼ぶ。
輪に入るラムダの本体が、mSSA で 30 命令（ブロックの終わりの命令を含む）を超えるときは、本体を段の関数にだけ書く。ふつうに呼ぶ関数は、段の関数を呼び、共有のループの関数 `__tramp_run` に渡す（[ADR 0264](adr/0264-stop-allocating-trampoline-cells.md)）。

最適化を有効にし、燃料計量を無効にしたコンパイルでは、トランポリン降下後に mSSA の制御フローを圧縮する。
入口から到達不能なブロックを削除し、引数をそのまま転送する空ブロックを除く。
分岐先の番号が分岐元より大きい無条件分岐は、流入辺が 1 本で、各引数と対応するパラメータの値種別が一致するときに両方のブロックを連結する。
変換後の mSSA をコード生成、IR ダンプ、プロファイルに用いる。
公開 ABI と Wasm のホストインポート一覧は維持する（[ADR 0034](adr/0034-mssa-cfg-compaction.md)）。

CI の比較では、目的とした合成入力での削減と、既存入力での利得を照合した。
既存入力での効果が限定的だった最適化は、次の理由で破棄した。
各候補の数値と生ログは [CI 計測と採否](benchmarks/2026-12-13-llvm-optimization-ci.md) に記録した。

- [ADR 0038](adr/0038-mssa-dominator-scoped-cse.md) の支配木 CSE は合成入力の重複を除いたが、入口テーブルの複製を減らした版でも既存入力のコンパイル時間を短縮できなかった。
- [ADR 0039](adr/0039-mssa-fixed-width-integer-identities.md) の固定幅整数の局所簡約は既存入力の出力を変えず、`choose512` のコンパイル時間が増えた。
- [ADR 0040](adr/0040-mssa-compose-forwarding-edges.md) の中継辺の引数合成、[ADR 0041](adr/0041-mssa-sink-common-scalar-tails.md) の共通スカラー末尾、[ADR 0043](adr/0043-mssa-dead-control-elimination.md) のデッド制御除去は合成入力で適用できたが、既存入力での削減を確認できなかった。
- [ADR 0042](adr/0042-mssa-jump-threading-without-cloning.md) のジャンプスレッディングは合成入力の分岐を減らしたが、既存入力の生成物は等しく、`workloads` の Wasm コンパイル時間が増えた。
- [ADR 0045](adr/0045-native-fallthrough-block-placement.md) の AArch64 ブロック配置は `.text` を 36 B 縮小したが、実行時間の短縮を判別できなかった。
- [ADR 0047](adr/0047-mssa-sparse-conditional-constant-propagation.md) の SCCP は `showcase` の Wasm を 11 B 縮小したが、標準入力の出力は等しく、`workloads` の Wasm コンパイル時間が増えた。

トランポリン降格とは別に、`lower_to_ssa_profiled` は `collect_reachable_ctors` により `SsaProgram.reachable_ctors` を設定し、`AbiManifest::from_ssa` は `__` で始まる内部名を除外しつつ到達可能なデータコンストラクタのみを `AbiManifest.ctors` へ出力する（[ADR 0029](adr/0029-reachable-abi-manifest-ctors.md)）。

フロントエンドから引き継いだ `Decl::Data`、循環展開付き `Decl::TypeAlias`、および `Decl::Sig` の各情報はコンストラクタフィールドと関数引数の `ValType` および関数純粋性 `Purity` として `CoreFunc` と `CtorInfo` 経由で `mSSA` へ渡される（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)）。
これに加えて `--dump-mssa` 先頭行および `--stats` へ各値種別分布と最適化統計（`inlined_calls`、`thunks_sunk`、`licm_hoisted`、`cse_eliminated`、`rc_drops_emitted`、`rc_scalar_skipped`、`branchless_reuse_allocs`、`local_allocs`）を出力し、`CompileOptions::enable_profiling == true` 時は `CompileOutput::profile` へパス時間 `PassTimingUs`、IR サマリ `IrProfileSummary`（全体の `ssa_blocks`、`regular` と `direct_rec` と `cps_tramp` の各カテゴリの `funcs`、`insts`、および `terms`、ならびに命令種別と終端種別の集計）、およびサイズ内訳を返す（[ADR 0008](adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)）。

### 循環する値の回収

再帰の束縛が作る循環と、書き換えられるセルや配列を通る循環は、使われなくなった後に回収する（[ADR 0209](adr/0209-reclaim-cyclic-lazy-values.md)）。
回収するのは、1 スレッドの構成のうち、値を解放する次の出力である（`CompileOptions::reclaims_cycles()`）。

- Wasm の全ての出力。実行形式を含む。
- ネイティブのライブラリ。`EmitKind::StaticLib` と `EmitKind::Obj` は全ての OS で、`EmitKind::SharedLib` は macOS と Linux で回収する。

ネイティブの実行形式は値を解放するが、循環は回収しない（[ADR 0239](adr/0239-reclaim-values-in-native-executables.md)）。
ほかの構成では、再帰の束縛のセルを `MakeImmortal` で不死にし、循環は終わりまで残る。

次の表で、回収する循環と、残る循環を示す。

| 循環 | 扱い |
| --- | --- |
| 自分を引くリストや構築子の表、`let xs = 1 : xs`、相互再帰の値、`fix`、関数を欄に持つ値の相互再帰 | 回収する |
| `IORef` や `STRef`、書き換えられる配列を通る循環 | 回収する |
| 評価すると循環が解ける値、例外で評価が途中で終わった値 | 回収する |
| 一番上の束縛の循環 | 残る。最上位の値は、終わりまで持つ（[ADR 0220](adr/0220-evaluate-haskell-top-level-values-once.md)） |
| ホストが持つ値を通る循環 | 残る |

再帰の束縛のセルは、mSSA の `MakeCyclic` が、循環の候補として一覧に足す。
書き換えられるセルと配列は、作る処理（`RefNew` と `ArrayNew`）が一覧に足す。
候補の参照カウントは、最上位のビットを立てた数 `0x8000_0000 + n` で表す。
`Dup` は、候補も普通のセルと同じ命令で数え、参照カウントが `0` か不死の時だけ何もしない。
`Drop` は、参照カウントが負なら、普通のセルと分かれた経路で数を減らす。
再帰の束縛の候補は、数が 0 になっても一覧に残り、次の回収が解放する。
書き換えられるセルと配列は、数が 0 になると、一覧から外してすぐに解放する。
そのために、一覧の中の位置を自分のヘッダーに持つ。
書き換えられるセルは、この場所を取るため、長さ 1 の配列と同じ形にする。
どちらの候補も作らないプログラムには、回収のコードを出さない。

回収は、候補を作った直後に、次のどちらかが成り立つと始まる。

- 前の回収の後に作った候補の数が、`max(256, 前の回収で残った欄の数 / 4)` 以上である。
- 使用量が、`max(1 MiB, 前の回収の直後の使用量の 2 倍)` 以上である。

候補を作らなくなると、回収は始まらない。
ライブラリの利用者は、`__mimoid_collect_cycles()` を呼んで、すぐに回収できる。
この関数は、mimoid のコードの実行中には呼べない。
`__mimoid_reset_heap` は、候補の一覧も空にする。

一度の回収は、候補から届く全てのセルをたどり終えるまで、プログラムを止める。
候補から届くセルの間の参照を差し引き、それ以外の参照が残るセル、評価の途中のサンク、およびそれらから届くセルを残して、ほかを解放する。
解放する候補の代わりに循環を見つける役は、循環に届く生きたセルへ移す。
この処理は再帰を使わず、値の深さによってスタックは増えない。
一覧と記録の場所は、`__mimoid_heap_in_use` には数えない。
ネイティブでは OS から直接に取る。
Wasm では、ヒープの終わりから 2 の冪の大きさで取り、返した場所を大きさごとの一覧に残して使い回す。
Wasm のヒープの上限（`heap_limit_bytes`）は、この場所も含めて数えるので、循環を作るプログラムは、その分だけ早く上限に届く。
上限を超える場所は取れないものとして扱う。
場所を取れない時は、何も解放せずに元に戻す。

回収の処理は、`crates/mimoid-ir/src/cycle_rt.rs` が小さな命令の列として一度だけ持ち、ネイティブと Wasm の各バックエンドがそれを自分の命令に変える。

### 数の計算と失敗

数の計算は、どのターゲットでも同じ意味を持つ。
フロントエンドは、次の部品から、自分の言語の挙動になるものを選んで組み立てる。
IR とバックエンドは、言語を見分けて意味を変えることをしない（[ADR 0170](adr/0170-report-numeric-failures.md)）。

| 部品 | 意味 | 使う場面 |
| --- | --- | --- |
| 生の `Add`、`Sub`、`Mul`、`Neg` | 64 ビットの 2 の補数で折り返す | 折り返す言語。狭い幅は、符号つきなら `Shl` と `AShr`、符号なしなら `BitAnd` か、`Shl` と `LShr` で切る |
| 生の `Div`、`Mod`、`FloatToInt` | 止まらない。値は次の表のとおり | 値を返す言語と、除数や範囲を調べた後の計算。床とユークリッドの除算は、商と剰余を符号で直して作る |
| `UDiv`、`UMod` | `0` で割ると `0` | 同じ |
| `Shl`、`AShr`、`LShr` | 量を 64 で割った余りを使う | 量の扱いが違う言語は、先に量を調べる |
| `Throw`、`TryCatch` | 例外を投げ、捕まえる。正格に実行する計算の中では、値を使わなくても消えない | 失敗が、捕まえられる例外になる言語 |
| 数の失敗の四つの組み込み | 文面を書いて止まる。捕まえられない。値を使わない計算の中では消えてよい | 失敗が、プログラムの停止になる言語 |
| 正確な `Add`、`Sub`、`Mul` | 結果の絶対値が `2^32` ビット以下なら正確に計算し、超えるなら失敗 `6`、メモリーが足りなければ失敗 `4` で止まる（「正確な整数の計算」の節） | 上限の無い整数を持つ言語 |

生の `Div`、`Mod`、`FloatToInt` の値は次のとおりである。
定数の畳み込みも同じ値にする。

| 演算 | 値 |
| --- | --- |
| `Div` x, 0 | `0` |
| `Mod` x, 0 | `x` |
| `Div` 最小値, -1 | 最小値 |
| `Mod` 最小値, -1 | `0` |
| ほかの `Div` と `Mod` | `0` の方向へ丸めた商と、その剰余 |
| `FloatToInt` に 64 ビットの範囲より大きい値 | 最大値 |
| `FloatToInt` に範囲より小さい値 | 最小値 |
| `FloatToInt` に NaN | `0` |

`FloatToBits` は `Float64` のビットの並びを 64 ビットの整数として返し、`BitsToFloat` はその逆を返す（[ADR 0181](adr/0181-match-ghc-floating-point-functions.md)）。
どちらも止まらず、副作用を持たない。
計算で生じた NaN の並びは、ターゲットによって違うことがある。

`ArrayUnshare` は、配列の所有権を一つ受け取り、ほかから参照されていない配列を返す（[ADR 0316](adr/0316-assign-through-mutable-fields.md)）。
参照カウントが 1 の配列はそのまま返し、写さない。
ほかの場所からも参照されている配列は、要素を写した新しい配列を返し、受け取った参照を一つ減らす。
写した要素は、参照カウントを一つずつ増やす。
副作用を持つ演算として扱い、計算の順を変えたり、まとめたり、消したりしない。
この演算の関数は、使うプログラムにだけ置く。

`Float64` の四則は、書いた順に計算し、演算ごとに一度だけ丸める。
乗算と加算を、一度だけ丸める命令（FMA）にまとめることも、結合の順を変えることもしない。

数の失敗の四つの組み込みは、引数を取らず、値を返さずに実行を止める。

| 組み込み | 値 | 文面 |
| --- | --- | --- |
| `__numeric_overflow` | `6` | `mimoid: runtime error 6: numeric overflow\n` |
| `__division_by_zero` | `10` | `mimoid: runtime error 10: division by zero\n` |
| `__integer_out_of_range` | `11` | `mimoid: runtime error 11: integer out of 64-bit range\n` |
| `__fixed_width_overflow` | `12` | `mimoid: runtime error 12: fixed-width integer overflow\n` |

文字の失敗の組み込み `__invalid_char` も、引数を取らず、値を返さずに実行を止める（[ADR 0191](adr/0191-stop-on-invalid-characters.md)）。

| 組み込み | 値 | 文面 |
| --- | --- | --- |
| `__invalid_char` | `13` | `mimoid: runtime error 13: character is not a Unicode scalar value\n` |

スカラー値だけを文字とする言語のフロントエンドは、数が `0` より小さいか、`0x10FFFF` より大きいか、`0xD800` から `0xDFFF` のとき、この組み込みに分岐する。
mimoid は範囲を調べない。
範囲の外の数を例外にする言語は、`Throw` を使う。

mimoid に実装が無いことを知らせる組み込み `__unsupported` も、引数を取らず、値を返さずに実行を止める（[ADR 0259](adr/0259-stop-on-unsupported-externals.md)）。

| 組み込み | 値 | 文面 |
| --- | --- | --- |
| `__unsupported` | `14` | `mimoid: runtime error 14: unsupported operation\n` |

ほかの失敗の組み込みと違い、`__unsupported` は `Throw` と同じ副作用（`MutOrHostEffect`）とみなす。
値を使わなくても消えず、ほかの副作用との順も変わらない。

数と文字の失敗の組み込みと `__unsupported` の終わり方は、次のとおりである。
実行形式は、`TrapMode` と計量によらず終了コード `70` で終わり、macOS と Linux と wasm32-wasip1 では文面を標準エラー出力に一度書く。
ほかの出力での終わり方は、下の表の「四つの組み込み」の列と同じである。

エラーの値は、ネイティブと Wasm で同じである。

| 値 | 意味 |
| --- | --- |
| `1` | 命令数の上限 |
| `2` | 深さの上限 |
| `3` | 循環したサンク |
| `4` | ヒープの上限 |
| `5` | ホスト効果の失敗 |
| `6` | 正確な整数の、`2^32` ビットの限りの超過 |
| `7` | パターン照合の失敗（`__match_fail`）。Idris 2 のどの節にも合わない照合を含む |
| `8` | 仮定の失敗（`__assume_fail`） |
| `9` | 捕まえない例外 |
| `10` | 0 での除算 |
| `11` | 整数が 64 ビットの範囲の外 |
| `12` | 固定幅の整数のあふれ |
| `13` | Unicode のスカラー値でない文字（`InvalidChar`、`__invalid_char`） |
| `14` | mimoid に実装の無い操作（`Unsupported`、`__unsupported`） |

正確な計算の超過は、`__numeric_overflow` と同じ失敗 `6` である。
正確な計算の領域を確保できないときは失敗 `4` で、文面は `mimoid: runtime error 4: out of memory\n` である（[ADR 0185](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md)）。
macOS と Linux の実行形式と wasm32-wasip1 の実行形式は、`TrapMode` と計量によらず、文面を標準エラー出力に一度書いて終了コード `70` で終わる。
Windows の実行形式も終了コード `70` で終わるが、失敗 `6` では文面を書かない。
`CompileOptions::exit_on_runtime_failure` を `true` にした macOS と Linux の `Obj` と `StaticLib` も、捕まえない例外と計量の上限のほかの失敗を、同じ文面と `70` で終える（[ADR 0234](adr/0234-report-runtime-failures-from-language-executables.md)）。
既定は `false` で、`true` は、wasm、`SharedLib`、Windows の `Obj` と `StaticLib` では `Validation` の誤りになる。
言語のコマンドは、ホスト効果のある実行形式を作るときに `true` にするので、六つの言語の実行形式はどれも失敗を知らせる。`--emit staticlib` と `obj` では `false` のままである。
Linux では、ほかのスレッドが動いていても、失敗したプロセス全体が終わる。
ほかの出力は、文面を書かず、プロセスを終えない。

| 出力 | 計量 | `TrapMode` | 計算の失敗 `4` と `6` | 四つの組み込み |
| --- | --- | --- | --- | --- |
| ネイティブ | 有効 | `StructuredError` | エラーの値を書き、`0` を結果として続ける | エラーの値を書き、その関数から `0` を返す |
| ネイティブ | 無効 | `StructuredError` | エラーの値を書き、停止命令で止まる | 同じ |
| ネイティブ | 問わない | `WasmTrap`（既定） | エラーの値を書き、停止命令で止まる | 同じ |
| Wasm | 問わない | 問わない | `$error` に値を書き、`unreachable` で止まる | 同じ |

計量が有効な `StructuredError` では、失敗した後の戻り値は正しくない。
呼び出し元は、戻り値を使う前に `__mimoid_last_error()` を調べ、`0` でなければ戻り値を捨てる。

最適化は、実行しない分岐とループの中や、評価しないサンクの中の正確な計算を、先に実行しない。
両辺が生の整数だと分からない `Add`、`Sub`、`Mul` は、正確な計算とみなす。
使わない値の計算は消してよいので、その計算が超過してもプログラムは止まらないことがある。

### 正確な整数の計算

正確な整数の絶対値は `2^32` ビット以下である（[ADR 0185](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md)）。
結果がこの限りを超えると引数のビット数から分かる計算は、結果の領域を確保する前に失敗 `6` で止まる。
返せる大きさは、使えるメモリーと、ヒープの上限の設定でも決まる。
上限の無い整数を持つ言語では、これより大きい値を返すのが正しい挙動だが、mimoid は止まる。
自分の上限を持つ言語は、フロントエンドが結果のビット数を `__exact_bit_length` で調べ、`__numeric_overflow` を呼ぶ。

mSSA を作った後に、正確な `Add`、`Sub`、`Mul`、`Neg`、比較は、両辺が即値で結果も 63 ビットに入る速い経路と、計算の関数の呼び出しに置き換わる。
使う関数と、それが呼ぶ関数だけがプログラムに入る。
計算の関数は公開されず、どのターゲットでも同じ手順で計算する。

| 計算 | 手順 | `n` 語での手間（`M(n)` は積の手間） |
| --- | --- | --- |
| 加減算、比較、シフト | 語ごと | `O(n)` |
| 積 | 短いほうが 32 語未満なら筆算、ほかは Karatsuba 法 | `O(n^1.59)` |
| 商と剰余 | 除数が 64 語未満か、除数より 64 語以上長くない被除数なら Knuth の方法 D、ほかは Burnikel と Ziegler の方法 | `O(M(n))` |
| 10 進の表示と読み取り | 32 語未満なら `10^19` ずつ、ほかは `10` の冪で半分に分ける | `O(M(n) log^2 n)` |
| 冪 | 繰り返しの 2 乗 | 最後の 2 乗と同じ程度 |

フロントエンドは、次の組み込みも使える。
どれも `PartialPure` である。
シフトの量と指数が負でないことと、文字列が `0` から `9` だけの空でないものであることは、フロントエンドが守る。

| 組み込み | 引数 | 値 |
| --- | --- | --- |
| `__exact_quot`、`__exact_rem` | 正確な整数二つ | `0` の方向に丸めた商と、その剰余。`0` で割ると `0` と被除数 |
| `__exact_shl`、`__exact_shr` | 正確な整数と生の整数 | `2` の冪の積と、負の無限大の方向に丸めた商 |
| `__exact_pow` | 正確な整数二つ | 冪 |
| `__exact_bit_length` | 正確な整数 | 絶対値のビット数（生の整数）。`0` では `0` |
| `__exact_to_decimal` | 正確な整数 | 10 進の文字列 |
| `__exact_from_decimal` | 文字列 | 正確な整数 |

計算の途中の領域は、値と同じ割り当てから取り、計算の終わりに戻す。
Wasm は戻した領域を使い直し、ネイティブのライブラリは使い直すか、64 KiB を超える塊を OS に返す（[ADR 0222](adr/0222-allocate-large-blocks-from-spans.md)）。
ネイティブの実行形式は、ほかの値と同じ規則で使い直す（[ADR 0239](adr/0239-reclaim-values-in-native-executables.md)）。
Windows の実行形式は領域を使い直さないので、途中の領域も実行の終わりまで残る。

## 第 1 級ターゲット 9 環境とコード生成（`src/wasm.rs`、`src/component.rs`、`src/native/`）

`mimoid` は単体バイナリおよび `mimoid.wasm` から以下の 9 つの第 1 級ターゲットへ出力を生成する（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0122](adr/0122-windows-target-ci-release-and-nightly.md)）。UNIX 系および Wasm ターゲットは外部ツール無しで完結し、Windows 系ターゲットは COFF オブジェクト（`.obj`）および静的アーカイブ出力に加えてシステムリンカ連携で `.exe` と `.dll` を生成する。

| `--target` | 既定（`--emit auto` / `exe`）の出力形式 | `--emit obj` / `staticlib` / `sharedlib` の出力形式 | 実行時 ABI とランタイム境界 |
| --- | --- | --- | --- |
| `wasm32-unknown-unknown` | コア Wasm モジュール（`.wasm`） | `_start` 無しライブラリ `.wasm` と `"mimoid.abi.v1"` | 線形メモリ RC（`2^30` バイトまでの 30 サイズクラスフリーリスト＋8B 前置ヘッダ）、`return_call`、ホスト import、燃料計量 ABI（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0027](adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)） |
| `wasm32-wasip1` | WASI Preview 1 コア Wasm（`.wasm`） | `StaticLib` と `SharedLib` で WASI と `_start` 除外 `.wasm` | `wasi_snapshot_preview1`（`fd_write`, `proc_exit`。`RtHostEffects::Wasi` では、使うホスト効果に要る `fd_read`、`poll_oneoff`、`args_get`、`environ_get` なども）と `_start`（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0196](adr/0196-write-haskell-handles-to-their-own-files.md)） |
| `wasm32-wasip2` | WebAssembly Component Model（`.wasm`） | （`StaticLib` / `SharedLib` / `Obj` は未対応） | `\0asm\x0d\x00\x01\x00`、`wasi:cli/stdout@0.2.0` と `wasi:cli/run@0.2.0`（[ADR 0003](adr/0003-tier1-build-targets.md)） |
| `aarch64-apple-darwin` | アドホック署名付き Mach-O 64bit `MH_EXECUTE` | `MH_OBJECT`（`.o`）、`ar`（`.a`）、`MH_DYLIB`（`.dylib`） | ARM64（`csel`, `b`）、`LC_DYLD_CHAINED_FIXUPS`（動的 `__DATA_CONST`/`__DATA` セグメントサイズと複数ページ対応）、SHA-256 `LC_CODE_SIGNATURE`、ホストディスパッチ（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0155](adr/0155-macho-data-segment-align-and-large-module-stack.md)） |
| `aarch64-unknown-linux-gnu` | 静的 ELF64 `ET_EXEC`（`EM_AARCH64`） | `ET_REL`（`.o`）、`ar`（`.a`）、`ET_DYN`（`.so`） | ARM64（`csel`, `b`）、Linux `svc #0` システムコール、ホストディスパッチ（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `x86_64-unknown-linux-gnu` | 静的 ELF64 `ET_EXEC`（`EM_X86_64`） | `ET_REL`（`.o`）、`ar`（`.a`）、`ET_DYN`（`.so`） | System V AMD64（`cmovne`, `jmp rel32`）、Linux `syscall`、ホストディスパッチ（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `x86_64-unknown-linux-musl` | 静的 ELF64 `ET_EXEC`（`EM_X86_64`） | `ET_REL`（非 PLT `R_X86_64_PC32`, `.o`）、`ar`（`.a`）、`ET_DYN`（`.so`） | System V AMD64（`cmovne`, `jmp rel32`）、静的ターゲットノート付き（[ADR 0003](adr/0003-tier1-build-targets.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)） |
| `x86_64-pc-windows-gnu` | PE+ 実行ファイル（`.exe`、COFF + MinGW `gcc`/`lld` リンク） | COFF x86_64（`.obj`）、GNU `ar`（`.a`）、PE+ DLL（`.dll`） | Win64 ABI（`RCX/RDX/R8/R9`、32B shadow space）、`VirtualAlloc`/`VirtualFree`、Win32 API（[ADR 0122](adr/0122-windows-target-ci-release-and-nightly.md)） |
| `x86_64-pc-windows-msvc` | PE+ 実行ファイル（`.exe`、COFF + `link.exe`/`lld-link` リンク） | COFF x86_64（`.obj`）、GNU `ar`（`.lib`）、PE+ DLL（`.dll`） | Win64 ABI（`RCX/RDX/R8/R9`、32B shadow space）、`VirtualAlloc`/`VirtualFree`、Win32 API（[ADR 0122](adr/0122-windows-target-ci-release-and-nightly.md)） |

Wasm の割り当てと継続スタックのチャンクは、線形メモリが足りないとき、足りないページ数と 16 ページの大きいほうを `memory.grow` で足す。失敗したら足りないページ数だけで試し直し、それも失敗したらメモリの不足として止まる。2 GiB 以上の大きさと、端が 4 GiB を超える割り当ても、同じように止まる（[ADR 0222](adr/0222-allocate-large-blocks-from-spans.md)）。

Wasm の通常最適化では、燃料計量を無効にしている場合に、単純なダイヤ形と単一入口・単一ラッチの単純なループを直接構造化する。
ダイヤ形は `if`、ループは `block` と `loop` で出力し、分岐先のブロック引数は並列代入する。
直接構造化の条件を満たさない複数ブロック関数は、`pc` と `br_table` でディスパッチする。
ローカルを使い回す大きな関数では、後ろのブロックへの分岐はディスパッチを通らず、そのブロックへ直接に進む。V8 の最適化コンパイラは、ディスパッチへ戻る分岐の数だけ状態を合わせるので、分岐が 6000 個の関数で 3 GB を使うためである。
公開 ABI とホストインポートは維持する（[ADR 0046](adr/0046-wasm-structured-simple-control-flow.md)）。

Wasm のバックエンドは、mSSA のレジスターごとに一つのローカルを割り当て、大きな関数では、生存の範囲が重ならないレジスターにローカルを使い回す（[ADR 0228](adr/0228-share-wasm-locals-in-large-functions.md)）。
V8 のコンパイラは分岐ごとに全部のローカルの状態を持つので、ローカルを減らさないと、大きな関数のコンパイルで node のメモリーが大きく増える。
対象は、レジスターの数と、「ブロックの数とインラインの即値の検査を出しうる `Dup` と `Drop` の数の和」の積が `2^20` を超える関数である。検査を出しうるのは、`may_be_heap_ptr` が真で、型が `HeapPtr`、`Bytes`、`HostOpaque` でない値（型の分からない値を含む）の `Dup` と `Drop` で、`SmallInt` の検査を省くかどうかは数えかたに影響しない。
積が `2^20` 以下の関数の割り当ては変えない。
割り当ては `mimoid-ir` の `share_locals`（`mssa/locals.rs`）が行い、ブロックの並びの順の位置で表した範囲の、始まりの順にローカルを選ぶ。同じ命令の入力と結果は、ローカルを共有しない。関数の引数、SIMD の値、一時のローカルは対象にしない。
使い回しは、引数のほかのレジスターが、定義の前に読まれないことを前提とする。デバッグのビルドは、すべての関数でこの前提を検査し、破れていれば止まる。リリースのビルドは止まらず、定義の前に読まれうるレジスターに専用のローカルを与えるので、読む値は `0` のままである。

組み込み向け実行資源管理として `CompileOptions::limits: ResourceLimits`（既定 `MeteringMode::Disabled`、無追加命令）を備え、`Aggregated` または `Exact` 指定時には関数入口、ループバックエッジ、非末尾再帰（末尾呼び出しは深さ加算 `+0`）、および割り当て前検証を計量し、超過時は状態コード（`1 = StepLimitExceeded`、`2 = DepthLimitExceeded`、`3 = CyclicThunk`、`4 = HeapLimitExceeded`、`5 = HostEffectError`、`6 = NumericOverflow`、`7 = MatchFailure`、`8 = AssumeFailure`）を記録して `TrapMode::WasmTrap` ではトラップ、ネイティブ向けの `TrapMode::StructuredError` ではシグナルを出さず安全に戻る（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0019](adr/0019-general-letrec-and-updatable-thunks.md)）。
あわせて `HostDispatchMode::{ContextTable, DirectExtern}`、`CompileOptions::symbol_prefix`、`__mimoid_alloc`、`__mimoid_dup`、`__mimoid_drop`、`__mimoid_reset_heap`、`__mimoid_heap_in_use`、`__mimoid_collect_cycles`、`__mimoid_set_limits`、`__mimoid_remaining_fuel`、`__mimoid_last_error`、`__mimoid_set_host_ctx`、および単一外部所有権移転規則（呼び出し元が `rc = 1` を渡して返却値を `__mimoid_drop` で解放）を公開する（[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0050](adr/0050-call-haskell-functions-from-a-host-with-byte-strings.md)）。
`__mimoid_alloc` を呼ぶホストは、渡す大きさの計算があふれないことを、自分で確かめる。wasm32 の `__mimoid_alloc` の引数は 32 ビットで、JavaScript から `2^32` 以上の数を渡すと下位の 32 ビットだけが届き、mimoid からは区別できない（[ADR 0258](adr/0258-refuse-unrepresentable-array-lengths.md)）。

ネイティブ 4 ターゲットの機械語生成と Wasm コード生成では、最適化された共有ランタイムと静的データ配置を採用している。
ネイティブ 4 ターゲットでは [src/native/mod.rs](../src/native/mod.rs) の `BitSet` ベース共通 CFG 生存区間解析とリニアスキャン割り付け器（`allocate_linear_scan` および `allocate_linear_scan_excluding`）を用い（[ADR 0007](adr/0007-native-linear-scan-regalloc.md)、[ADR 0031](adr/0031-symbol-interning-and-dense-compiler-tables.md)）、エスケープするクロージャ対象（`MakeClosure` とその推移的 `step_func`）だけに `__mimoid_adapter_K` を生成して `[clo + 16]` の直接関数ポインタ（ステップ時は `[clo + 24]`）へレジスタ間接分岐し（`__mimoid_dispatch` を撤廃）、バウンス専用アダプタ `__mimoid_apply_bounce` を備える（[ADR 0027](adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)、[ADR 0032](adr/0032-cps-trampoline-frame-consolidation.md)、[ADR 0145](adr/0145-single-cell-thunk-direct-call-and-escape-adapters.md)）。
インライン `DropReuse` 高速経路と 0 捕捉 `MakeClosure` の静的データ配置（ネイティブでは `immortal_vregs` 対象外を `.data` の初回遅延初期化スロットに、Wasm では静的データ領域に配置）はネイティブ 4 ターゲットと Wasm の双方に備え、Wasm `table 0` にはエスケープクロージャ用アダプタ、バウンス用アダプタ、および単一セルサンク関数 `__mimoid_thunk_*` のみを登録する。また `profile_native_object` と `NativeSymbolCategories` は `__mimoid_thunk_*`（および Mach-O の `___mimoid_thunk_*`）を `runtime_or_entry` から分離した第 6 カテゴリ `thunk` へ計上する（[ADR 0145](adr/0145-single-cell-thunk-direct-call-and-escape-adapters.md)）。AArch64 バックエンドでは比較分岐融合、フォールスルー省略、12 ビット即値演算展開、および `allocate_linear_scan_excluding` による即値吸収済み `ConstInt` レジスタ非物質化を行う（[ADR 0027](adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)、[ADR 0030](adr/0030-mssa-dce-reassociation-and-valtype-propagation.md)）。
AArch64 は `x13` と `x14`（caller-saved）および `x19`–`x28`（callee-saved）へ、x86_64 は `R10` と `R11` および `RBX` と `R12`–`R15` へ仮想レジスタを割り当て、呼出しを跨ぐ区間や事後参照オペランドは callee-saved またはスピルスロットへ配置し、ブロック遷移および多引数転送は並列コピー解決で整合を保つ。
また、`aarch64-unknown-linux-gnu`、`x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、および `aarch64-apple-darwin` の `Obj`（`.o`）と `StaticLib`（`.a`）は `calloc` と `free` をインポートせず、Linux では `__NR_mmap` と `__NR_munmap`、Darwin では `libSystem` の `_mmap` と `_munmap` を用いた自己完結アロケータを使用する。確保の方法は、要求を 8 の倍数に切り上げた大きさで次の三つに分かれる（[ADR 0099](adr/0099-remove-calloc-free-libc-imports-from-native-libraries.md)、[ADR 0106](adr/0106-runtime-freelist-unboxing-and-simd-expansion.md)、[ADR 0222](adr/0222-allocate-large-blocks-from-spans.md)）。

| 要求の大きさ | 確保する場所 | 塊の大きさ |
| --- | --- | --- |
| 256 バイト以下 | 16 MiB のアリーナと、8 段階のフリーリスト | 16、24、32、48、64、96、128、256 バイト |
| 256 バイトを超え 64 KiB 以下 | 同じ大きさの塊を並べた区画。4096 バイトまでの塊は 64 KiB の区画、それより大きい塊は 1 MiB の区画に置く | 2 の冪の間を 4 等分した 32 区分（320、384、448、512、640 から 65536 バイト） |
| 64 KiB を超える | 1 個ごとの `mmap` | 32 バイトのヘッダを足してページの倍数に切り上げた大きさ |

塊の前には、塊の大きさと、確保の方法を表す目印（`NATIVE_ALLOC_COOKIE`、`NATIVE_ALLOC_COOKIE_SPAN`、`NATIVE_ALLOC_COOKIE_MMAP`）の 16 バイトがある。区画の塊を解放すると目印を消すため、次の割り当ての前の二度目の解放は何もしない。`__mimoid_alloc` は要求の範囲を `0` で埋めて返し、`__mimoid_heap_in_use` は塊の大きさで数える。

全ての塊が空いた区画は、区分によらず使い回せる置き場に、64 KiB の区画を 64 個、1 MiB の区画を 16 個まで残し、残りは `munmap` で返す。区分の中で空きのある区画が一つだけのときは、空でも置き場に移さない。このため、全ての値を解放した後に残る区画は、合計 37 MiB 以下である。`__mimoid_reset_heap` は、アリーナ、区画、1 個ごとに確保した塊、継続スタックのチャンクを全て返す。

マルチスレッドモードでは、使用量、リスト、置き場、新しい区画の確保をヒープのロックの中で行い、`0` で埋めること、区画の返却、64 KiB を超える塊の確保と返却はロックを放して行う。Windows のライブラリは `calloc` と `free` を使い、区画を持たない。大きさの切り上げが 2^64 を超える要求は、小さい塊を返さず、どの構成でも割り当ての失敗になる。

Linux の `SharedLib` は、同じ OS の `StaticLib` と同じ割り当てと解放を使う（[ADR 0239](adr/0239-reclaim-values-in-native-executables.md)）。

macOS と Linux の実行形式（`EmitKind::Exe` と `Auto`）は、プログラムごとに次のどれかの形で値を解放する。計量かマルチスレッドモードの行に当たれば、ほかの行によらずその形にする（[ADR 0239](adr/0239-reclaim-values-in-native-executables.md)）。

| プログラム | 割り当てと解放 |
| --- | --- |
| 計量が有効か、マルチスレッドモード | ライブラリと同じ |
| サンクか、書き換えられるセルや配列を使う | 最初から、下の「解放する形」を使う |
| そのほか | 最初の 16 MiB を使い切るまでは切り出すだけで、値を解放しない。使い切ると「解放する形」に切り替え、元には戻らない |

切り替える前は、`__mimoid_drop` は参照の数を `0` にして終わり、子の参照の数を減らさない。次の要求が最初の塊に入らないときに切り替える。最初の要求が塊に入らなければ、最初の塊を作らずに切り替える。切り替えた後は、死んだ値の子の参照の数を減らし、領域を戻す。最初の塊の中の値は、子の参照の数だけを減らし、領域を戻さない。

解放する形では、256 バイト以下の値の前に 8 バイトのヘッダを置いて大きさを書き、大きさ（8 バイト単位）ごとの free list に戻す。使用量は数えない。256 バイトを超える値は、ライブラリの区画と 1 個ごとの `mmap` を使う。値の 8 バイト前を読むと、256 以下なら大きさ、そうでなければ目印である。

確保できないときは、`mimoid: runtime error 4: out of memory\n` を標準エラー出力に書いて終了コード `70` で終わる。`main` の値が文字列かは、アリーナの切り出した範囲、区画の一度でも切り出した範囲にあって目印のある塊、1 個ごとに確保した塊の先頭のどれかに当たるかで調べる。Windows の実行形式は、今も値を解放しない。

また、`CompileOptions::enable_simd` 有効時は `mSSA` 上の純粋な単一ヘッダ配列・バイト配列ループおよび純粋スカラー数値還元ループ（`vectorize_loops_ssa`）を境界検証・非重複検査・余り要素スカラーエピローグ・燃料計量スケーリング付きで固定幅 SIMD IR（`Simd128` / `Simd256`、`SimdSplat` / `SimdIota` / `SimdLoad` / `SimdStore` / `SimdBinOp` / `SimdReduce` / `SimdExtractLane`）へ変換し、Wasm SIMD（`v128` / `0xFD`）、AArch64 NEON（`v0`–`v5`）、および x86_64 AVX2（`ymm0`–`ymm5`、`cpuid` 実行時分岐および `vzeroupper` 付き）として出力する（[ADR 0098](adr/0098-general-loop-auto-simd-vectorization.md)、[ADR 0106](adr/0106-runtime-freelist-unboxing-and-simd-expansion.md)）。
`enable_simd` の既定は、ループの計算結果を誤る不具合（[issue 123](https://github.com/tett23/mimoid/issues/123)）の修正を検証する間だけ `false` とし、修正が入ったら [ADR 0098](adr/0098-general-loop-auto-simd-vectorization.md) の `true` に戻す。

## マルチスレッド並行ランタイム（[src/runtime.rs](../src/runtime.rs)）

`CompileOptions::concurrency: ConcurrencyMode`（既定 `SingleThread`、`MultiThread` で有効化）により、単一スレッドの非原子高速経路とマルチスレッド向けの原子ランタイムを切り替える（[ADR 0095](adr/0095-multithreaded-concurrent-runtime.md)、`accepted-pending` として先行実装済み）。
シングルスレッドのライブラリ（`SingleThread` で作った `EmitKind::StaticLib` と `SharedLib`）は、どのスレッドから呼んでもよいが、同時に呼んではならない（[ADR 0194](adr/0194-stop-concurrent-calls-into-single-thread-libraries.md)）。
前の呼び出しが戻ってから次を呼ぶかぎり、呼ぶスレッドは変わってよく、ホストの関数から公開関数を呼び直す同じスレッドの入れ子も許す。並行して呼ぶホストは `MultiThread` で作る。
ネイティブのシングルスレッドのライブラリは、公開関数の包みの入口で、ほかのどの処理よりも先に、呼んだスレッドの識別子（macOS と Linux では `pthread_self`、Windows では `GetCurrentThreadId`）をデータ領域の `DATA_OFF_CALL_OWNER` に 0 から比較交換（aarch64 では `ldaxr` と `stlxr`、x86_64 では `lock cmpxchg`、どちらもランタイムの補助関数 `__mimoid_call_owner_enter` の中だけ）で書き、交換できた呼び出しのいちばん外側の出口で、ほかの出口の処理の後に 0 を Release で書く。
語がすでに自分の識別子なら入れ子として進み、別の識別子なら、そのスレッドはデータ領域に何も書かずに `mimoid: concurrent call into a single-threaded library` を標準エラー出力へ書いて `abort` を呼ぶ。Windows では文面を書かずに `abort` だけを呼ぶ。
このため、ネイティブのシングルスレッドのライブラリは、例外を使わないプログラムでも公開関数の包みを持ち、`pthread_self`（Windows では `GetCurrentThreadId`）と `abort` を取り込む。Darwin では文面を書く `write` も取り込む。
Linux の `ET_DYN`（`.so`）が取り込む関数は、動的シンボル表に未定義のシンボルとして並び、`R_X86_64_GLOB_DAT` か `R_AARCH64_GLOB_DAT` の再配置で読み込みのときに番地が決まる。呼び出しは、その番地へ飛ぶ短いコードを通る。`DT_NEEDED` は書かないので、読み込むプログラムが libc を読み込んでいることを前提にする。
Wasm の出力は線形メモリを共有せず同時に呼ばれないので、この守りを持たない。

`SingleThread` 既定設定、ならびに `MultiThread` モードにおいて [ADR 0092](adr/0092-mssa-perceus-uniqueness-and-local-alloc.md) の解析で `is_local == true` または `guaranteed_unique == true` と確定した経路では原子 RMW 命令を発行しない。

一方、`MultiThread` モードにおける一般ヒープセルの `Dup`、`Drop`、および `DropReuse` は、Wasm では `i32.atomic.rmw.cmpxchg`、AArch64 では `ldaxr` と `stlxr`、x86_64 では `lock cmpxchg` による CAS ループで参照カウントを更新し、減算前に `rc == 1` を観測した唯一のスレッドのみが解放を実行する。
`MakeImmortal` は Release ストア（Wasm `i32.atomic.store`、AArch64 `stlrw`）で `i32::MAX` を書き込み、CAS ループは `rc == i32::MAX` または `rc <= 0` を観測した時点で更新せず抜ける。
遅延サンクは状態 `THUNK_STATE_UNFORCED`（`0`）、`THUNK_STATE_EVALUATING`（`1`、`THUNK_STATE_BLACKHOLE` と同値）、および `THUNK_STATE_EVALUATED`（`2`）と評価者スレッド識別子で管理し、CAS で評価権を獲得した単一スレッドのみが評価して結果を公開し、別スレッドは完了を待機（Wasm は `memory.atomic.wait32` と `memory.atomic.notify`、ネイティブは `yield` または `pause`）、同一スレッドの自己再入のみ `ERR_CYCLIC_THUNK` とする。

また、Wasm の `MultiThread` モードではメモリ定義およびインポートを共有メモリ形式（フラグ `0x03` と `min_pages` および `max_pages`、インポート版は `emit_wasm_with_shared_memory_import`）へ切り替え、共有原子バンプポインタとスピンロック保護付きフリーリストを使用する。
ホスト側の並列タスク実行基盤としては、`Cargo.toml` の `[dependencies]` を空のまま維持した [src/runtime.rs](../src/runtime.rs) の固定長 Chase-Lev 型 `WorkStealingDeque` と `WorkStealingPool` を提供する（[ADR 0095](adr/0095-multithreaded-concurrent-runtime.md)、`accepted-pending`）。

## CLI とスタンドアロンコンパイラ生成（`scripts/build-compiler.sh`）

`mimoid` を引数なしで起動した場合および `mimoid --help` / `-h` は、ルートコマンドの人間向けヘルプ（コマンド一覧、オプション、`AI Help:` 案内 `mimoid help [<SUBCOMMAND>...] --ai`）を標準出力へ出力して終了コード `0` で終了し、`mimoid --version` / `-V` は `mimoid <version>` を標準出力へ出力する（[ADR 0138](adr/0138-cli-help-human-and-ai-json.md)）。
`mimoid help [<SUBCOMMAND>...] [--human | --ai]` は対象コマンドのヘルプを人間向けテキスト（既定および `--human`）または構造化 JSON（`--ai`、`schema_version: "1"`）として標準出力へ返し、`--human` と `--ai` の同時指定や存在しないサブコマンドパスの指定時は標準出力を空のまま標準エラーへエラーを出して終了コード `2` で終了する。
各サブコマンド（`compile`、`link`、`lower-emet`、`help`）の `--help` / `-h` もそれぞれの人間向けヘルプを標準出力へ返して終了コード `0` で終了する。

`mimoid compile <input|-> -o <out> [--input-format <auto|ast|ast-cbor|mcore-ir>] [--link-mcor <path>]... [--target <triple>] [--emit <auto|exe|obj|staticlib|sharedlib>] [--linker <internal|mold>] [--link-input <path>] [-L <dir>] [-l <name>] [--gc-sections|--no-gc-sections] [--icf <safe|none>] [--link-arg <arg>] [--mimoid-link <path>] [--source <file.emet>] [--parser <emet-parse>] [--dump-mcore] [--dump-mssa] [--stats] [--profile] [--profile-json] [--no-tail-call] [--no-opt]` は、`MCOR` バイナリ形式の `mcore-ir v1/v2` モジュール（`--link-mcor` による複数バイナリ静的リンクを含む）、単体 Emet モジュール、またはインポート付き Emet モジュールをコンパイルする（[ADR 0011](adr/0011-frontend-core-ir-boundary.md)、[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)、[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)、[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)、[ADR 0096](adr/0096-full-featured-native-linker.md)）。
`--dump-mcore` および `--dump-mssa` のいずれも指定されないとき、`mimoid compile` は `opts.emit_ir_dumps = false` で実行して不要な IR 文字列整形を省く（ライブラリ既定の `CompileOptions::default().emit_ir_dumps = true` は維持、[ADR 0027](adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)）。
`--profile` または `--profile-json` を指定した場合は、[src/profiler.rs](../src/profiler.rs) によってパス別所要マイクロ秒（非 WASI `wasm32` でも安全に `0` を返すガード付き）、IR サマリ `IrProfileSummary`、および Wasm セクションとネイティブシンボルカテゴリ別サイズ内訳を stderr へ出力する（[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)）。

`mimoid link <in1.mcor> [<in2.mcor> ...] -o <out.mcor|->` は、複数の `MCOR` バイナリを決定論的に連結した単一の `MCOR` バイナリを生成する（[ADR 0022](adr/0022-multi-module-linking-and-six-language-e2e.md)）。
`--input-format auto` では先頭 4 バイトが `b"MCOR"` であればバイナリ `mcore-ir` として処理し、`b"MCOR"` 以外の入力で `--no-default-features` ビルド時または廃止済み `mcore-ir` JSON（`schema_version` のみを持ち `decls` を持たない入力）が渡された場合、ならびに `--input-format mcore-ir` へ非 `MCOR` 入力や `--source` と `--parser` の併用が渡された場合は終了コード `2` で拒否する（[ADR 0016](adr/0016-binary-mcore-ir-and-crate-api.md)）。
`emet-frontend` 有効時は `mimoid lower-emet <input|-> -o <out.mcore|-> [--input-format <ast|ast-cbor>] [--source <file.emet>] [--parser <emet-parse>]` で Emet AST を `MCOR` バイナリ形式の `mcore-ir v1` へ変換でき、`--no-default-features` ビルド時に `ast` 入力や `lower-emet` が渡された場合は終了コード `2` で拒否する。

`--input-format ast-cbor` は Emet AST 1 モジュールを標準入力またはファイルから逐次復号する。
入力は `decls` に配列を持つマップで、確定長または不定長の配列、マップ、UTF-8 テキスト文字列を受け付ける。
CLI は復号した項目の後で EOF を確認してから出力する。
途中の EOF、不正な CBOR、末尾の余分なデータは終了コード 1 を返す。
`--link-mcor` との併用や `emet-frontend` の無効時は終了コード 2 を返す（[ADR 0035](adr/0035-streaming-cbor-ast-input.md)）。

既定の `--linker internal` では、外部リンカを使わずに [src/native/linker/](../src/native/linker/mod.rs) の純粋 Rust リンカまたは単一オブジェクト直接出力でコード出力を生成する（[ADR 0096](adr/0096-full-featured-native-linker.md)）。
`--linker internal` のまま `--link-input <path>`（`.o`、`.a`、`.so`、`.dylib`、`.tbd`）、`-L <dir>`、`-l <name>`、`--gc-sections`、`--no-gc-sections`、および `--icf <safe|none>` を指定でき、複数オブジェクト結合、静的アーカイブのオンデマンド解決、GOT/PLT/Chained Fixups/Code Signature の生成、到達不能セクション除去、およびセーフ ICF を行う。
ネイティブ 4 ターゲットかつ `--emit auto` または `--emit exe` の出力には Unix 上で実行権限（`0o755`）を付与し、`--emit obj`、`--emit staticlib`、`--emit sharedlib`、および `wasm32-*` ターゲットには実行権限を付けない（[ADR 0017](adr/0017-tail-resumptive-unit-args-and-showcase-alignment.md)、[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md)）。
`--linker mold` を指定した場合は、一時 `.o` ファイル（`EmitKind::Obj`）を生成したうえで独立バイナリ `mimoid-link`（`linker/Cargo.toml`、`rui314/mold` 固定リビジョン利用）をサブプロセス起動してリンクする（[ADR 0010](adr/0010-mold-native-link-boundary.md)）。
Wasm ホスト実行、`wasm32-*` ターゲット、`--emit obj`、`--emit staticlib`、および `--emit sharedlib` との併用、`--linker internal` と `--link-arg` の併用、ならびに `mimoid-link` 未検出時は無断フォールバックせず非ゼロ終了エラーを返す。

コード生成とフロントエンド実行時の安全保証として、`--no-tail-call` 指定時も Wasm の `return_call` 出力を抑止しつつ自動トランポリン変換を発動させることでスタック安全性を維持する（[ADR 0004](adr/0004-auto-trampoline-fallback.md)、[ADR 0014](adr/0014-bounded-direct-recursion-with-trampoline-fallback.md)）。
また [src/wasm.rs](../src/wasm.rs)、[src/native/aarch64.rs](../src/native/aarch64.rs)、および [src/native/x86_64.rs](../src/native/x86_64.rs) は未定義関数の直接呼び出しと末尾呼び出しをコンパイルエラー（`unknown function '...'` または `unknown tail callee '...'`）として拒否する（[ADR 0024](adr/0024-native-callee-guard-and-six-language-sample-parity.md)）。
`sh scripts/build-compiler.sh` を実行すると、`target/compiler/` にネイティブパーサ `emet-parse`、ネイティブバックエンド `mimoid`、WASI 版バックエンド `mimoid.wasm`、および統合ドライバ `emetc`（`--wasm-compiler` で `mimoid.wasm` 経由の実行に切り替え可能）が生成される（[ADR 0002](adr/0002-emet-wasm-poc.md)、[ADR 0003](adr/0003-tier1-build-targets.md)）。

## `libpeghs` 組み込み 6 言語フロントエンド（`languages/`、`scripts/fetch-libpeghs.sh`、`scripts/build-languages.sh`）

Emet 外の 6 言語（Haskell、Scala 3、OCaml 5、F# 8、Koka 3、Idris 2）については、ルートワークスペースから分離した `languages/common`（`mimoid-lang-common`）および言語別独立クレート `languages/{haskell,scala3,ocaml,fsharp,koka,idris2}` を置き、`libpeghs b4d5179`（`tett23/peg-hs` リビジョン `b4d51798e4fbe344ccf54e8e5231fa6a3d793d49`）と内蔵 `.hpeg` 文法（`grammar/*.hpeg`）を用いて外部公式コンパイラや `peg-hs` CLI なしに `FrontendCoreModule` へ低下してコンパイルする（[ADR 0023](adr/0023-peghs-libpeghs-language-frontends.md)、[ADR 0024](adr/0024-native-callee-guard-and-six-language-sample-parity.md)、[ADR 0086](adr/0086-integrate-peg-hs-head.md)、[ADR 0094](adr/0094-update-peg-hs-head-5c9e704.md)、[ADR 0123](adr/0123-update-peg-hs-head-7b924e0.md)、[ADR 0141](adr/0141-update-peg-hs-head-4ced2f0.md)、[ADR 0154](adr/0154-update-peg-hs-head-758ba17.md)、[ADR 0254](adr/0254-update-peg-hs-head-b4d5179.md)）。
`sh scripts/fetch-libpeghs.sh` はキャッシュ（既定 `languages/.libpeghs/b4d5179` または `$HOME/.local/share/libpeghs/b4d5179`）を再利用するか、`PEG_HS_SRC`、`ghq` ローカルクローン、または `git fetch --depth 1` で `b4d51798e4fbe344ccf54e8e5231fa6a3d793d49` を取得して `scripts/build-peghs.sh` でビルド・展開し、`sh scripts/build-languages.sh` が各言語ディレクトリ内の `target/release/` へ単体バイナリ `mimoid-{hs,scala3,ocaml,fsharp,koka,idris2}`（入力ソース複数指定時の `link_frontend_modules` 結合、標準出力ホストシムリンク、および `--emit auto|exe|obj|staticlib|sharedlib|mcor` 対応）を生成する。
`libpeghs` は GHC のランタイムシステムを既定でコピー GC で起動するので、使う側と CI は環境変数 `GHCRTS` を設定しない（[peg-hs ADR 0158](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/adr/0158-default-libpeghs-to-the-copying-gc.md)）。
前の固定の `758ba17` は非移動型 GC を既定とし、GHC 9.10.3 のランタイムの不具合で解析の途中に永久に止まることがあった。
peg-hs の[停止の確認の記録](https://github.com/tett23/peg-hs/blob/b4d51798e4fbe344ccf54e8e5231fa6a3d793d49/docs/benchmarks/2026-12-23-libpeghs-copying-gc-default.md)では、停止しやすくする遅延を入れても、`GHCRTS` なしの 281 回で停止がなかった。
同じ記録で `GHCRTS=--nonmoving-gc` を設定すると 13 回のうち 4 回が停止したので、`GHCRTS` に `--nonmoving-gc` と、同じ意味の `-xn` を設定してはならない。
`languages/common/src/peghs.rs` の `parse_cst` は `PEGHS_JSON_CST` を用いて AST 解析を省略しつつ CST と構文エラーを取得する（[ADR 0086](adr/0086-integrate-peg-hs-head.md)）。
`mimoid-lang-common` と `mimoid-hs` は `libpeghs` の静的・動的リンクと C FFI 呼び出しを既定有効の `peghs` feature として分離しており、`--no-default-features`（`default-features = false`）時は `libpeghs` なしで純粋 Rust の CBOR CST デコーダ（`read_cst_cbor`、`decode_cbor_cst`）、文法文字列 `HASKELL_GRAMMAR`、および外部パーサフック `compile_program_with_parser_and_options` を用いて `HaskellCompileOutput` を生成する（[ADR 0119](adr/0119-optional-peghs-link-and-cbor-parser-hook.md)）。
また Koka（`languages/koka/lib/std/`）および OCaml（`languages/ocaml/lib/stdlib/`）の外部標準ライブラリソースはリポジトリへ追跡せず `.gitignore` で除外し、`sh scripts/fetch-lang-libs.sh`（通常 CI では SHA 固定の `actions/cache` v6 でキャッシュ、[ADR 0481](adr/0481-add-rust-build-cache-and-unify-cache-actions.md)）によりピン留めされた上流コミットから取得して配置する（[ADR 0087](adr/0087-fetch-language-stdlibs-and-cache-in-ci.md)）。
さらに 6 言語の公式テストスイートについても同様にリポジトリへ追跡せず、`sh scripts/fetch-lang-tests.sh` でピン留めされた上流コミットから `languages/<lang>/.official-tests/`（`.gitignore` で除外、通常 CI では SHA 固定の `actions/cache` v6 でキャッシュ）へ部分木取得し、各言語の軽量分類マニフェスト `languages/<lang>/official-tests.tsv`（`path`、`status`、`tier`、`expect_mode`、`expect_value` の 5 列）と `scripts/run-official-tests.sh` によって PR 差分 CI の `smoke` サブセット実行（300 秒予算内）と定期・手動バッチ（`.github/workflows/official-tests.yml`）の `full` 全数実行を分離している（[ADR 0097](adr/0097-six-language-official-test-integration.md)）。

Haskell のフロントエンド（`mimoid-hs`）は、下ろしの前に、入力の全てのモジュールと、それらが取り込む標準のライブラリのモジュールを、取り込みの順にまとめて型検査する（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
推論は Haskell 98 の Hindley-Milner と型クラスで、型の不一致、インスタンスの欠落、シグネチャより一般でない定義、数のクラスの既定（`Int`、次に `Double`）で決まらない曖昧な型変数、無限の型をエラーにする。
型のエラーがあると、コンパイルはエラーで止まり、出力を書かない。
入力に無い利用者のモジュールを取り込むと、`unknown module '<名前>'` のエラーになる。
明示した `import Prelude` や `import qualified Prelude as P` があると、GHC と同じく暗黙の `Prelude` の取り込みは無くなる。
`deriving` の `Eq`、`Ord`、`Show`、`Enum`、`Bounded` は、インスタンスの宣言を生成して検査する。`Enum` と `Bounded` は、構築子が一つ以上あり、どの構築子にも引数が無い型で導出できる。`Bounded` は、構築子が一つで引数がある型でも導出でき、`minBound` と `maxBound` は、全ての引数がそれぞれ `minBound` と `maxBound` の値である（[ADR 0261](adr/0261-derive-bounded-for-single-constructor-haskell-types.md)）。`Data.Ix` の `Ix` は、どの構築子にも引数が無い型と、構築子が一つだけの型で導出できる（[ADR 0202](adr/0202-add-haskell-data-time-and-data-fixed.md)）。ほかの型ではエラーになる。`Functor`、`Foldable`、`Traversable`、`Generic`、`Data` も導出できる。`data` のほかのクラスの `deriving` はエラーになる。`deriving` に書いた名前もスコープから引き、`newtype` の方法を使わないときは、利用者が宣言した同じ名前のクラスを受けいれない。
`Read` は、GHC 9.10.3 の導くインスタンスと同じ形で、普通の構築子、レコード、中置の構築子を読む（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。
`#` の付く型の引数があるとエラーになる。
`Functor`、`Foldable`、`Traversable` は、型の最後の型引数についてのインスタンスを導出する（[ADR 0183](adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)）。
最後の型引数は、フィールドの型そのもの、組の成分、ほかの型の最後の引数、関数の結果に現れてよい。同じモジュールの型の別名は、展開してから調べる。
取り込んだ別名で引数のあるものに最後の型引数を渡したフィールドは、展開できないので、エラーになる。
関数の引数と、ほかの型の最後でない引数に現れるフィールドは、エラーになる。`Foldable` と `Traversable` では、最後の型引数が現れる関数の型もエラーになる。
`Foldable` は `foldr`、`foldMap`、`null` を、フィールドの並びの順に作る。
インスタンスの文脈は、フィールドの型から求める（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。
フィールドの型の全てに同じクラスの制約を求め、インスタンスで簡単にし、型変数とその適用だけの制約（`Show a`、`Show (f a)`）を文脈に残す。`Functor`、`Foldable`、`Traversable` では、最後の型引数を渡す型の全てに求める。互いに再帰する型では、文脈が変わらなくなるまで繰り返す。
フィールドに現れない型引数には、制約を付けない。ほかの制約の上位のクラスの制約は、文脈から省く。
型の構築子を含む制約（`Show (f Int)`）が残ると、`deriving` の所の `no instance` のエラーになる。
`deriving instance 文脈 => C T` は、書いた文脈をそのまま使う。`deriving stock instance` と `deriving newtype instance` も読む。型はほかのモジュールのものでもよく、`T Int` のように引数を決めてもよい。構築子が全てスコープに無ければエラーになる。
`newtype` の `deriving` は、`Read`、`Show`、`Functor`、`Foldable`、`Traversable`、`Generic` のほかのクラスで、中の型のインスタンスのメソッドをそのまま使う。`deriving newtype` と書けば、`Generic` のほかのどのクラスでもそうする。上位のクラスの辞書は、`newtype` のインスタンスから作る。
多引数のクラスは、`deriving (MonadState s)` のように、最後の引数を除いて書く。`Monad` のように型の構築子を取るクラスでは、フィールドの型の最後の型引数を外す。外せなければエラーになる。
メソッドの型の中で、クラスの最後の型変数が、型変数を頭に持つ型の適用、型族の適用、役割が `nominal` の引数に現れると、エラーになる（`Traversable` など）。役割は、GHC と同じ規則でフィールドの型から求め、`type role` の宣言に従う。関連型を持つクラスもエラーになる。
`deriving Generic` は、`GHC.Generics` の `Rep` を、和と積をそれぞれ半分に分け、余りを右に置いて作る。`packageName` は、いつも `main` を返す。`UNPACK` のプラグマは読まないので、`selSourceUnpackedness` はいつも `NoSourceUnpackedness` である。
`Maybe`、`Either`、`Bool`、`Ordering`、リスト、`()`、7 個までの組は、`Generic` のインスタンスを持つ。
`deriving Lift` と `deriving Generic1` は、名前を挙げたエラーになる。

`Data.Data` の `Data` は、対応する構築子のある型で stock の添付導出と単独導出を扱う。導出した `gfoldl` と `gunfold` は宣言のフィールド順と構築子番号を使う。`toConstr` と `dataTypeOf` は構築子と型のメタデータを返す。`gmapMp` と `gmapMo` はフィールド順で変換候補を列挙する。標準インスタンスの先行実装は `Int`、`Char`、リストを含む。[ADR 0341](adr/0341-support-the-haskell-extensions-that-golem-packages-need.md)。
GHC は関数の引数の中の関数の引数（`(a -> Int) -> Int`）に現れる型引数を `Functor` で受けいれるが、mimoid はエラーにする。
関数の引数、構築子とレコードのフィールドの型には、`(forall a. Show a => a -> String)` のような量化した型を書ける（[ADR 0183](adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)）。
渡す式は、その型で検査する。`forall` の変数を特定の型に決める式と、変数が範囲の外の型に出る式は誤りにする。
量化した型の変数は、使う所ごとに新しい型を当てる。制約のある量化した型の値は、制約の辞書を引数に取る関数である。
引数やフィールドの型が分かっている所のラムダは、その型から引数の量化を受け取る。`withRestore (\restore -> …)` の `restore` は、注釈が無くても、二つの型で使える。
`f $ e` は `f e` と同じに検査する。量化した引数を取る関数を、ほかの演算子やバッククォートで中置にすると、GHC と違い誤りになる。
`Int -> forall a. a -> a` は、`forall a. Int -> a -> a` と同じに扱う。GHC は二つを別の型とする。
`Maybe (forall a. a)` のように量化した型を型の引数に書くと、`… cannot be an argument of a type (ImpredicativeTypes)` の誤りになる。`map f [id]` の `f` の引数が量化した型であるときのように、型変数に量化した型が当たると、`a type variable cannot stand for the quantified type …` の誤りになる。

名前は型の検査で解決し、解決できない名前はコンパイルのエラーにする（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
名前は、局所の束縛、そのモジュールの最上位の定義、取り込んだモジュールの公開の名前の順に探す。
どれにも見つからない名前は、関数の呼び出し、値としての参照、演算子、バッククォートの中置のいずれで使っても `unknown function '<名前>'` のエラーになる。
`M.noSuchFn` のような修飾した名前も同じ扱いで、別名 `M` が指すモジュールに公開の名前が無ければエラーになる。
エラーのとき、`mimoid-hs` は 1 で終わり、実行ファイルも MCOR も書かない。

演算子の優先順位は、名前を解決した先の定義ごとに持つ（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。
このため、ほかのモジュールにある同じ名前の演算子の宣言と、ファイルを渡す順では、優先順位は変わらない。
`infixl`、`infixr`、`infix` の宣言は、モジュールの最上位、クラスの本体、`let`、`where` に書ける。
`let` と `where` の中の宣言は、同じ組の束縛だけに効く。
宣言の無い演算子は、引数やパターンで束縛したものも含めて、`infixl 9` とする。
標準のライブラリの演算子と、バッククォートで使う関数の優先順位は、GHC 9.10.3 と同じである。

式の単項の `-` は、優先順位 6 の左結合の演算子として、Haskell 2010 の 10.6 節の規則で解く（[ADR 0233](adr/0233-resolve-haskell-prefix-negation-by-fixity.md)）。
すぐ後の項から、優先順位 7 以上の演算子が続く所までの値に、`Prelude` の `Num` の `negate` を一度だけ使う。
このため、``-7 `mod` 3`` は `-1`、`-2 ^ 2` は `-4` である。
モジュールで `-` や `negate` を定義し直しても、`-` の優先順位を宣言しても、この規則は変わらない。

次の式は、`cannot mix prefix negation and '<演算子>' without parentheses` のエラーにする。

- 単項の `-` のすぐ前の演算子の優先順位が 6 以上である（`x + -y`）。
- `-` のかかる範囲のすぐ後の演算子が、優先順位 6 で、左結合でない。
- 単項の `-` を含む `e` のセクション `(e op)` か `(op e)` で、`op` の優先順位が、`e` の一番外の演算子より低くない（`(- 2 *)`、`(+ -2)`）。
  一番外が単項の `-` なら、優先順位 6 の左結合とみなす。
  優先順位が等しいときは、一番外の演算子が、`(e op)` では左結合、`(op e)` では右結合なら受けいれる。

`(- e)` はセクションではなく、符号を変えた式である。
二項演算子どうしの、並べられない組（`a == b == c` など）は、エラーにしない。
パターンの `-` は、すぐ後の数のリテラルだけにかかり、続く演算子の優先順位に左右されない。
`NegativeLiterals` と `LexicalNegation` には対応せず、有効にするとエラーにする。

利用者のモジュールから取り込んだ名前は、`import` の形に応じて解決する。
`import M (f)` は列挙した名前だけを、`import M` と `import M hiding (...)` は全ての修飾しない名前を、そのモジュールの公開の名前として扱う。
一覧の名前は、値、型とクラス、構築子を区別して引く（[ADR 0236](adr/0236-reject-unknown-names-in-haskell-import-lists.md)）。
`import M (T)` は型かクラスの `T` だけを取り込み、同じ名前の構築子を取り込まない。構築子、フィールド、メソッドは、`T(A, b)` か `T(..)` で取り込む。
`import qualified M as L` や `import M qualified as L` の後の `L.f` は、修飾を外した `f` の公開の名前を指す。

一覧に、`M` が公開していない名前があれば、その名前を使わなくても、次のエラーになる。
`A` は、その `import` を書いたモジュールの名前である。

| 条件 | 文面 |
| --- | --- |
| 名前が無い | `module 'M' does not export 'nope' (imported by 'A')` |
| `T` に添えて公開した名前に無い | `module 'M' does not export 'T(nope)' (imported by 'A')` |
| 構築子の名前だけを書いた | `'T1' is a constructor of 'T' in module 'M'; import it as 'T(T1)' (imported by 'A')` |
| パターンシノニムを `pattern` なしで書いた | `'P' is a pattern synonym in module 'M'; import it as 'pattern P' (imported by 'A')` |

`M` が mimoid の持つ標準のモジュールなら、上の二つの括弧の中は `(imported by 'A'; mimoid may not have it yet)` になる。
`import M (pattern P)` は、構築子かパターンシノニムの `P` だけを取り込み、同じ名前の型を取り込まない。どちらも無ければ、`module 'M' does not export pattern 'P'` で始まり、括弧の中が一つ目の行と同じエラーになる。
`import M (type T)` の `T` は型かクラスだけを指し、値や構築子の名前なら、名前が無いエラーになる。`hiding (type K)` は型 `K` だけを隠す。

ライブラリのどこかに定義がある名前は、GHC 9.10.3 がその名前を公開する全ての標準のモジュールから公開する。
例外は、`Prelude` の `IOError`、`Applicative(liftA2)`、`GHC.Word` の `byteSwap16`、`byteSwap32`、`byteSwap64`、`W#`、`GHC.Int` の `I#`、`Data.Text.Array` の構築子 `ByteArray`、`Unsafe.Coerce` の `unsafeCoerce#`、`Data.ByteString.Internal` の `plusForeignPtr` と、`GHC.ForeignPtr` が公開する `Foreign.ForeignPtr` の関数である。

`hiding` の一覧の無い名前は、警告も出さずに無視する。
`hiding (K)` は型 `K` と構築子 `K` を、`hiding (K())` は型だけを、`hiding (K(L))` は型 `K` と構築子 `L` を、`hiding (K(..))` は型と、`K` に添えて公開された全ての名前を隠す。
`T` に添えて公開されていない名前は、`hiding (T(A))` に書いても隠さない。

呼び出し元は、GHC の拡張の指定をソースの外から渡せる（[ADR 0189](adr/0189-tell-the-haskell-frontend-which-extensions-are-on.md)）。
`mimoid-hs` は cabal ファイルを読まない。

| コマンドのオプション | `HaskellCompileOptions` | 意味 |
| --- | --- | --- |
| `-X<名前>` | `extensions` の、パスを省いた要素 | 渡した全てのソースに当てる |
| `--extensions-for <パス>=<名前>[,<名前>...]` | `extensions` の、パスを書いた要素 | そのファイルか、そのディレクトリの下のファイルに当てる |
| `-D<名前>[=<値>]` | `cpp_defines` | `CPP` を有効にした全てのソースで、CPP の名前を定義する。値を省くと `1` で、同じ名前は後のものを使う |
| `--package <名前>=<版>` | `packages` | その名前と版の cabal のパッケージの、`Paths_<名前>` のモジュールを使えるようにする。繰り返して書ける |

一つのソースには、当たる要素のうち、パスが最も長い一つだけを使う。
パスは渡された文字列のまま、`.` を除いたコンポーネントごとに比べ、絶対パスと相対パスを直して比べることはしない。
同じパスの要素が二つあると、エラーにする。
標準のライブラリのモジュールは、自分のプラグマだけに従う。

cabal が作るモジュール `Paths_<名前>` は、`--package` で渡した名前と版から、import されたときだけ作る（[ADR 0215](adr/0215-add-data-version-and-paths-modules.md)）。
モジュールの名前では、パッケージの名前の `-` を `_` に替える。
名前は、英字を一つは含む ASCII の英数字の並びを `-` でつないだもの、版は、9 桁までで余分な先頭の `0` の無い整数を `.` でつないだものとし、ほかの形と、同じ名前の重なりはエラーにする。
同じ名前のモジュールを、渡したソースか `external_symbols` が持つときは、そちらを使う。
公開する名前は、cabal の作るものと同じである。
`getDataDir` など `get` で始まる関数は、`<名前>_datadir` などの環境変数の値を返す。
cabal と違い、mimoid にはインストール先が無いので、環境変数が無いときは `isDoesNotExistError` の例外になる。
パスの区切りは、どの対象でも `/` である。

有効な拡張は、次の順に決める。

1. 言語の版（`Haskell98`、`Haskell2010`、`GHC2021`、`GHC2024`）を、プラグマの最後のもの、渡された一覧の最後のもの、`GHC2021` の順に選び、その版の拡張を有効にする。
2. 渡された一覧の名前を、書かれた順に当てる。
3. ファイルのプラグマの名前を、書かれた順に当てる。

`No` で始まる名前は拡張を無効にする。伴う拡張と別名は GHC 9.10.3 に従う。
プラグマは、`module` か最初の宣言より前の `LANGUAGE` と、`OPTIONS_GHC` の `-X` を読む。
`CPP` を有効にしたソースでは、前処理の後の本文のプラグマを使う。

関数の形のマクロは、名前の直後に `(` があるときに、対応する `)` までを呼び出しとして読む（[ADR 0204](adr/0204-compile-alex-and-happy-output.md)）。

- 名前と `(` の間に空白があると、展開しない。マクロの本体と `#if` の条件の中では、空白があっても展開する。
- 文字列と文字のリテラルは、一つのまとまりとして読む。
- 丸括弧の中の `,` は引数を区切らない。角括弧、波括弧、注釈の中の `,` は区切る。
- 引数は行をまたげる。またいだ行の数だけ展開の後に空の行を置くので、行の番号は変わらない。
- 引数の数が定義と違うときと、ファイルの終わりまで `)` が無いときは、誤りにする。

GHC は、`x'` の `'` を文字のリテラルの始まりと見て、`FST(x', 2)` を展開しない。
mimoid は展開するので、GHC が誤りにするプログラムを通す。
`Safe`、`Trustworthy`、`Unsafe` は受け付けて無視する。
表に無い名前は `Unsupported extension: <名前>` のエラーにする。
`StrictHaskell2010` では、`extensions` が空でないとエラーにする。

拡張の表は `languages/haskell/src/extensions.rs` の `EXTENSIONS` にあり、次の四つに分ける。

| 扱い | 拡張 |
| --- | --- |
| 有効か無効かで、同じソースの意味を変える | `AllowAmbiguousTypes`、`CPP`、`MonoLocalBinds`、`MonomorphismRestriction`、`OverloadedLists`、`OverloadedStrings`、`StarIsType`、`StaticPointers`、`Strict`、`StrictData`、`UndecidableInstances` |
| 指定に関わらず構文を読む | `AutoDeriveTypeable`、`BangPatterns`、`BinaryLiterals`、`BlockArguments`、`CApiFFI`、`ConstrainedClassMethods`、`ConstraintKinds`、`CUSKs`、`DataKinds`、`DatatypeContexts`、`DeepSubsumption`、`DefaultSignatures`、`DeriveFoldable`、`DeriveFunctor`、`DeriveGeneric`、`DeriveTraversable`、`DerivingStrategies`、`DisambiguateRecordFields`、`DoAndIfThenElse`、`DuplicateRecordFields`、`EmptyCase`、`EmptyDataDecls`、`EmptyDataDeriving`、`ExistentialQuantification`、`ExplicitForAll`、`ExplicitNamespaces`、`FieldSelectors`、`FlexibleContexts`、`FlexibleInstances`、`ForeignFunctionInterface`、`FunctionalDependencies`、`GADTSyntax`、`GeneralizedNewtypeDeriving`、`HexFloatLiterals`、`ImplicitPrelude`、`ImportQualifiedPost`、`InstanceSigs`、`InterruptibleFFI`、`KindSignatures`、`LambdaCase`、`ListTuplePuns`、`MagicHash`、`MultiParamTypeClasses`、`MultiWayIf`、`NamedFieldPuns`、`NondecreasingIndentation`、`NullaryTypeClasses`、`NumericUnderscores`、`PatternGuards`、`PatternSynonyms`、`PolyKinds`、`PostfixOperators`、`RankNTypes`、`RecordWildCards`、`RelaxedPolyRec`、`RoleAnnotations`、`ScopedTypeVariables`、`StandaloneDeriving`、`StandaloneKindSignatures`、`TraditionalRecordSyntax`、`TupleSections`、`TypeApplications`、`TypeFamilies`、`TypeInType`、`TypeOperators`、`TypeSynonymInstances`、`UnboxedSums`、`UnboxedTuples`、`UndecidableSuperClasses`、`UnliftedNewtypes`、`ViewPatterns` |
| 宣言は受け付け、使うとエラーにする | `Arrows`、`DeriveAnyClass`、`DeriveDataTypeable`、`DeriveLift`、`DerivingVia`、`ExtendedLiterals`、`GADTs`、`GHCForeignImportPrim`、`ImplicitParams`、`ImpredicativeTypes`、`IncoherentInstances`、`LiberalTypeSynonyms`、`LinearTypes`、`NPlusKPatterns`、`NamedWildCards`、`OverlappingInstances`、`PackageImports`、`ParallelArrays`、`ParallelListComp`、`PartialTypeSignatures`、`QualifiedDo`、`QuantifiedConstraints`、`QuasiQuotes`、`RecursiveDo`、`RequiredTypeArguments`、`TemplateHaskell`、`TemplateHaskellQuotes`、`TransformListComp`、`TypeAbstractions`、`TypeData`、`TypeFamilyDependencies`、`UnicodeSyntax`、`UnliftedDatatypes`、`UnliftedFFITypes` |
| 有効にするとエラーにする | `AlternativeLayoutRule`、`AlternativeLayoutRuleTransitional`、`ApplicativeDo`、`ExtendedDefaultRules`、`JavaScriptFFI`、`LexicalNegation`、`MonadComprehensions`、`NegativeLiterals`、`NumDecimals`、`OverloadedLabels`、`OverloadedRecordDot`、`OverloadedRecordUpdate`、`RebindableSyntax`、`RelaxedLayout` |

有効にするとエラーにする拡張の文面は `extension <名前> is not supported (ADR 0189)` である。
初めから有効な `FieldSelectors` は、無効にすると同じ文面のエラーにする。
使うとエラーにする拡張のうち、`TemplateHaskell` の接合と引用、`QuasiQuotes` の引用は `<拡張> syntax is not supported (ADR 0189)` のエラーにする。
ほかは、構文、型、名前のエラーになる。構文のエラーには、そのソースで有効な、この扱いの拡張の名前を添える。
拡張を無効にしても、GHC と違い、その構文を読む。たとえば `LambdaCase` を有効にしていないソースの `\case` も受け付ける。

拡張ごとの範囲は、次のとおりである（[ADR 0183](adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)）。

- `BangPatterns`: パターンの中の `!p` は、外側の照合が成功した後、左から順に値を求める。
  `let !p = e` は、本体の前に `e` を `p` と照合する。`p` の中の、`!` の無い変数の値は求めない。
  `let (a, !b) = e` のように最も外側に `!` が無い束縛は、変数を使うまで何も求めない。
- `Strict`: `StrictData` も有効にする。関数の引数、ラムダ、`case` の枝、`do` と内包表記とガードの `<-`、`let` と `where` の束縛の、パターンの最も外側に `!` があるものとして扱う。
  パターンの中、トップレベルの束縛、型クラスの辞書を取る局所の値には効かない。
  `let` と `where` の `~p` は遅延のままにする。ほかの所の `~p` は、`Strict` の無いソースの `p` と同じに読む。`~x` は値を求めず、`~(a, b)` は組まで求め、`~(~(a, b))` は遅延になる。
- `StrictData`: `data` の全てのフィールドに `!` があるものとして扱う。`~T` のフィールドは遅延のままにし、`newtype` には効かない。
  `StrictData` が無効なソースの `~T` はエラーにする。
- `CPP`: `darwin_HOST_OS`、`linux_HOST_OS`、`mingw32_HOST_OS`、`wasi_HOST_OS` と、`aarch64_HOST_ARCH`、`x86_64_HOST_ARCH`、`wasm32_HOST_ARCH` を、出力の対象から決めて定義する。
  コメントの中の行は、`#` で始まっても指令として読まない。プラグマ（`{-# … #-}`）はコメントではないので、中の指令とマクロを、GHC と同じく処理する（[ADR 0068](adr/0068-haskell-cpp-and-library-syntax.md)）。
  `#include` で読んだファイルは、C のコメント（`/* … */`）を除いてから処理する。
  対象は `--target`、API では `HaskellCompileOptions` の `target` で渡し、省くとコンパイラを動かす環境とする。
  `Int` などの大きさの定義は、wasm でも 64 ビットの値である。
  `__LINE__` は行の番号に、`__FILE__` は渡されたパスの文字列リテラルに置き換える。
- `NumericUnderscores`: 数字の間、`0x`、`0o`、`0b` の直後、指数の `e` と `p` の直前に `_` を続けて書ける。
- 小数点の無い指数の定数（`1e3`）は、小数点を足した定数と同じ `Fractional` の定数である（[ADR 0202](adr/0202-add-haskell-data-time-and-data-fixed.md)）。
- `BinaryLiterals`、`HexFloatLiterals`（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）: `0b1011` と `0x1.8p1` を読む。16 進の小数は、`Double` と `Float` のそれぞれに一度だけ丸める。
- `PostfixOperators`: `(e op)` を `(op) e` と読むので、`op` の引数は一つでもよい。
- `ExplicitNamespaces`: `import` と公開の一覧の名前の前の `type` を読む。
- `DatatypeContexts`: `data` と `newtype` の文脈を読み捨てる。GHC と違い、構築子に制約は付かない。
- `BlockArguments`: `do`、`case`、`\case`、`\cases`、`if`、`let`、ラムダを、括弧も `$` も付けずに関数の引数に書ける。引数を受け取る関数の位置にも書ける。括弧で囲んだ式と同じ結果になる。パターンの中では使えない（[ADR 0299](adr/0299-support-haskell-block-arguments.md)）。
- `LambdaCase`: `\cases` は、引数の数が同じ枝を、関数の定義を並べたときと同じ順に照合する。引数の数が違うとエラーにする。
  `LambdaCase` が無効なソースの、枝が一つでガードの無い `\cases x -> e` は、`cases` を引数とするラムダと読む。
- `PatternSynonyms`: 同義語のフィールドで更新する式は、同義語で分けてから作り直すので、型が変わってよい。
  同義語の型には、右辺のパターンと組み立ての式が使うクラスの制約が付く（[ADR 0270](adr/0270-pass-dictionaries-to-haskell-pattern-synonyms.md)）。
  照合、組み立て、フィールドの選択と更新は、使う場所の型のインスタンスを使うので、`pattern One = 1` は `Int` にも `Double` にも使える。
  型注釈を書くときは、要る制約を全て書かなければならない。
  ビューパターンの関数を通して自分を使う同義語は、エラーになる。
  公開と取り込みの一覧に `pattern P` と書くと、パターンシノニムか構築子の `P` だけを指し、型は含まない。
  無い名前はエラーになる。
  `pattern` は変数の名前にも使える。
  `where` の中の組み立ての定義は、複数の等式、パターン、ガードを使え、引数の数がパターンシノニムと違ってもよい。
  余りの引数は結果の関数に渡す。
  引数の数は、全ての等式で同じでなければならない（[ADR 0202](adr/0202-add-haskell-data-time-and-data-fixed.md)）。
  単方向の同義語のフィールドでの更新はエラーにする。
- `TypeApplications`: 前に空白があり、後に空白が無い `@型` を、型の適用として読む。関数の名前、メソッド、構築子のすぐ後に書き、値の引数より前に置く。
  型変数を決める順は、`forall` があればその順、無ければ制約を含む型注釈に左から現れた順である。
  メソッドはクラスの型変数が先で、`data` のふつうの構築子は型の引数の順、`where` の形の構築子は書かれた型注釈の順である。
  `@_` は型変数を一つ飛ばし、`@(Maybe _)` の `_` は推論で決まる。
  型注釈の無い関数とパターンシノニムへの型の適用、型変数より多い型の適用、`@(forall a. …)` はエラーにする。
  パターンの中の `Just @t x` は、GHC と違いエラーにする。
- `ScopedTypeVariables`: 型注釈の先頭の `forall` の型変数を、本体の式とパターンの型注釈、局所の型注釈、`@` の型で使える。その制約は、関数が受け取った辞書で満たす。
  パターンの型注釈の、範囲に無い型変数は、その注釈より右のパターンと、パターンの変数が見える所の全てで、推論で決まる一つの型を表す（[ADR 0300](adr/0300-bind-type-variables-in-haskell-pattern-annotations.md)）。この拡張の指定に関わらず同じである。
  パターンの束縛 `p = e` の左辺では、範囲に無い型変数は誤りになる。
  クラスの既定のメソッドの本体では、クラスの型変数と、メソッドの型の先頭の `forall` の型変数を使える。
  インスタンスの頭には `instance forall a. C (T a)` のように `forall` を書ける。頭と文脈の型変数を全て並べなければ、範囲に無いという誤りになる。
  インスタンスのメソッドの本体では、インスタンスの頭の型変数と、インスタンスの中に書いたそのメソッドの型注釈（`InstanceSigs`）の `forall` の型変数を使える。
  クラスに書いたメソッドの型の `forall` の型変数は、GHC と同じく、インスタンスの本体では使えない。
  インスタンスの中の型注釈が、クラスのメソッドの型より狭いときはエラーにする。
  式の型注釈にある、どの範囲にも無い型変数は、推論で決まる型として扱う。GHC はそれを新しい型変数で量化する。
  クラスとインスタンスの頭の型変数は、この拡張が無効なとき（`Haskell2010` など）には使えない。
- `TypeFamilies`: クラスの関連型（クラスの中の `type F a`、インスタンスの中の `type F T = U`）と、トップレベルの `type family F a`、`type instance F T = U` を読む。`:: K` の種は読んで捨てる。
  型族の適用は、当てはまるインスタンスの右辺に置き換える。引数が決まらずに置き換えられない間は、決まるまで等しさを持ち越す。
  同じ適用に当てはまるインスタンスが二つあると、右辺が同じでもエラーにする。GHC は右辺が同じなら受けいれる。
  インスタンスの関連型の引数は、インスタンスの頭の型と同じでなければならない。関連型は `C(..)`、`C(F)`、`type F` で取り込み、公開できる。
  置き換えが 200 段を超えるとエラーにする。GHC は、`UndecidableInstances` が無ければ、終わらないかもしれないインスタンスの宣言をエラーにする。
  閉じた型族（`where` の付く `type family`）、データ族、単射の注釈、関連型の既定の定義は、エラーにする。
- 種: `(a :: K)`、型の中の `(t :: K)`、`data T :: K`、`type T :: K` を読む。種は検査せず、捨てる。`data T :: K1 -> K2 where …` は、矢印ごとに型の引数を一つ持つ。
  `type T :: K` には、同じモジュールに `T` の宣言が要る。
  `*` は `Data.Kind.Type` と同じ種である。`NoStarIsType` では、`*` は型の演算子である。
- `TypeOperators`: 型、型シノニム、クラス、型族の名前に演算子を使え、`a + b` と `(+) a b` のどちらでも書ける。`` a `T` b `` も読む。
  結びつきは、その演算子を宣言したモジュールの、同じ名前の優先順位の宣言で決まる。`~` は `infix 4` である。
  公開と取り込みの一覧では、値の演算子と区別するために `type (+)` と書く。
- `DataKinds`: 型の中の文字列、自然数、`'C`、`a ':> b` と、型の名前に当てはまらない構築子の名前を、引数を取れる型として扱う。同じ値は同じ型である。
  `GHC.TypeLits` の `KnownSymbol`、`KnownNat`、`KnownChar` は、`SSymbol s`、`SNat n`、`SChar c` を返すメソッドを一つずつ持ち、`symbolVal`、`natVal`、`charVal` がその値を取り出す（[ADR 0253](adr/0253-give-unsafe-coerce-a-defined-meaning.md)）。`SSymbol`、`SNat`、`SChar` は、`String`、`Natural`、`Char` の `newtype` である。
  型の中の文字列は `KnownSymbol` を、自然数は `KnownNat` を満たす。型の中の文字は読めない。三つのクラスのインスタンスは宣言できない。
  型の中のリストと組（`'[a, b]` など）と、型の上の計算は無い。
- `OverloadedLists`: 式の `[a, b]` を `fromListN 2 [a, b]`、`[a ..]` などの列を `fromList [a ..]`、パターンの `[p, q]` を `(toList -> [p, q])` と読む。
  名前は、取り込みに関わらず `GHC.IsList` のものである。リストの内包表記と `:` は、いつもリストである。
  型が決まらないときは、リストとは決めずにエラーにする。
  `IsList` のインスタンスは、リスト、`NonEmpty`、`ZipList`、`ByteArray`、`Data.Map`、`Data.Set` などにある。`ZipList` のものは `Control.Applicative` を取り込むと見える。`GHC.Exts` も `IsList` を公開する。
- `StaticPointers`: `static` を予約語にし、`static e` を型 `IsStatic p => p t` の式と読む。無効なソースでは、`static` は変数の名前である。
  `e` は、トップレベルの名前と、`e` の中で束縛した変数だけを使える。GHC は、局所の変数に依存しない `let` の変数も使える。
  GHC と違い、`t` に `Typeable` を求めない。
  `GHC.StaticPtr` は `StaticPtr`、`deRefStaticPtr`、`StaticKey`、`staticKey`、`StaticPtrInfo`、`staticPtrInfo`、`IsStatic` を公開する。`unsafeLookupStaticPtr` と `staticPtrKeys` は無い。
  `staticKey` は `static` の位置ごとに違う値で、GHC の値とは違う。
- 型の別名は、制約（`type S = Show`）と制約の組（`type SE a = (Show a, Eq a)`、入れ子でもよい）を表してよい（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。`(() :: Constraint)` は、制約が無いことを表す。別名は、制約を読むときに展開する。クラスは、`D Show` のように型の引数にも書ける。型変数を頭に持つ制約（`c a =>`）は、エラーになる。
- 等しさの制約 `t1 ~ t2` は、型注釈、クラスの宣言の上位の制約、インスタンスの文脈に書ける（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。`TypeOperators` や `TypeFamilies` の指定は要らない。
  呼ぶ側では二つの型が等しいことを求め、関数の本体では、型変数か型族の適用を、もう片方の型に置き換えて使う。
  `instance (a ~ Char) => C [a]` は、`C [t]` に当てはめた後に `t` を `Char` と決める。
  クラスの制約を仮定すると、その上位の等しさも仮定する。存在型の構築子の辞書から外の型についての等しさを仮定する枝の中では、枝の外の型を決められず、決まらないまま残るとエラーになる。
  どちらの側も型変数か型族の適用でない等しさ、`a ~ [a]` のように循環する等しさ、同じ型変数を二つの違う型にする等しさは、GHC と違い、使わなくてもエラーになる。
  量化した型の引数の中、パターンシノニムの型、構築子の制約の `~` は、エラーにする。

`foreign import` と `foreign export` で、C の関数を呼び、Haskell の関数を C に公開できる（[ADR 0184](adr/0184-call-c-functions-from-haskell.md)）。
呼びかたは `ccall` と `capi` で、`safe`、`unsafe`、`interruptible` は同じに扱う。

| 宣言 | 意味 |
| --- | --- |
| `foreign import ccall "F"` | Haskell の型から作った原型で `F` を呼ぶ。名前を省くと Haskell の名前を使う |
| `foreign import capi "H.h F"` | `H.h` を `#include` した C で `F` を呼ぶ。`F` はマクロでもよい |
| `foreign import capi "H.h value F"` | `F` の値を読む |
| `foreign import ccall "&F"`、`capi "H.h &F"` | `F` の番地を返す |
| `foreign export ccall "F" f :: T` | `f` を C の関数 `F` として公開する |

`"wrapper"`、`"dynamic"`、`prim`、`javascript` は `foreign import "wrapper" is not supported (ADR 0184)` の形のエラーにする。
同じ名前の公開が二つあると `foreign export <名前> is defined twice` のエラーにする。

引数と結果に書ける型は次のとおりで、それを包む `newtype` と、それを指す型の別名でもよい。
結果は `IO` に包んだものと `()` でもよい。
ほかの型は `foreign import <名前>: type <型> cannot be passed to C (ADR 0184)` のエラーにする。

| Haskell の型 | C の型 |
| --- | --- |
| `Int8` から `Int64`、`Word8` から `Word64` | `int8_t` から `int64_t`、`uint8_t` から `uint64_t` |
| `Int`、`Word` | `int64_t`、`uint64_t` |
| `Double`、`Float` | `double`、`float` |
| `Bool` | `uint8_t`（`0` か `1`） |
| `Foreign.C.Types` の型 | 対応する C の型（`CInt` は `int`） |
| `Ptr a`、`FunPtr a`、`ConstPtr a`、`StablePtr a` | ポインター |

`Foreign.C.Types` の幅は、64 ビットの macOS と Linux のものである。
`Foreign.C.Types` の型と、`Foreign.Ptr` の `IntPtr`、`WordPtr` のインスタンスは、中の型のものである。`show (IntPtr 5)` は `5` になる（[ADR 0297](adr/0297-add-the-instances-that-no-adr-covers.md)）。
`ForeignPtr` の `==`、`compare`、`show` は、その番地のものである。

標準のライブラリは、C を使わない形と、C と `Ptr` を共有する形の二つを持つ。
利用者のソースに `foreign` の宣言が一つでもあるか、利用者のソースが `Foreign`、`Foreign.C.*`、`Foreign.ForeignPtr`、`Foreign.StablePtr`、`Foreign.Marshal.Array`、`GHC.Foreign` のどれかを取り込むか、次の表の名前を使うと、CPP の `MIMOID_FFI` を定義して後の形を使い、ほかは前の形を使う。

次の名前は、後の形のときだけある。
モジュールを取り込み、その名前をソースに書くと、後の形になる。

| モジュール | 名前 |
| --- | --- |
| `Foreign.Ptr` | `FunPtr`、`nullFunPtr`、`castFunPtr`、`castFunPtrToPtr`、`castPtrToFunPtr`、`IntPtr`、`WordPtr`、`ptrToIntPtr`、`intPtrToPtr`、`ptrToWordPtr`、`wordPtrToPtr`、`alignPtr` |
| `Foreign.Marshal.Alloc` | `finalizerFree` |
| `Foreign.Marshal.Utils` | `maybeWith`、`maybePeek` |
| `Data.ByteString`、`Data.ByteString.Char8`、`Data.ByteString.Short` | `packCString`、`packCStringLen`、`useAsCString`、`useAsCStringLen` |
| `Data.ByteString.Unsafe` | `unsafePackCString`、`unsafePackMallocCString`、`unsafeUseAsCString` |

`Ptr` の `Eq`、`Ord`、`Show` のインスタンスも、後の形のときだけある。
インスタンスを使うだけでは、後の形にならない。
生成する C は、使われる関数の分だけである。
後の形の `Ptr` は、バイト列の長さが 0 なら C の番地を、それ以外なら管理されたバイト列の中の位置を表す。

- `malloc` の仲間、`newArray`、`newCString` は C の `malloc` の番地を返す。`free` は C の番地には C の `free` を呼び、管理された番地には何もしない。
- `alloca` の仲間、`with`、`withArray`、`withCString`、`mallocForeignPtr` の仲間、`ByteString` の中身は、管理されたバイト列である。C に渡した番地は、C の関数か、`alloca` などに渡した動作が終わるまで有効である。
- 空の `ByteString` と大きさ 0 の割り当ても、`NULL` でない番地を渡す。GHC は、空の `ByteString` に `NULL` を渡す。
- `unsafePackCStringLen` は中身を写す。`unsafePackMallocCStringLen` は写した後すぐに元の領域を解放する。
- `newForeignPtr` の後始末の関数は、`finalizeForeignPtr` を呼んだときか、プログラムの終わりに一度だけ呼ぶ。値が使われなくなった時点では呼ばない。
- `StablePtr` は、`freeStablePtr` を呼ぶまで値を保つ。
- `CString` と `GHC.Foreign` の文字の符号化は、いつも UTF-8 である。
- `getErrno` は、最後に戻った C の関数の直後の `errno` を返す。

C の関数の中から、公開した関数を呼び返せる。
公開した関数の捕まえない例外と実行時のエラーは、診断を標準エラー出力に書き、終了コード 70 でプログラムを止める。
Haskell を動かしているスレッドのほかからの呼び返しも、同じく止める。
`forkIO` のスレッドが呼んだ C の関数からの呼び返しは許す（[ADR 0216](adr/0216-run-haskell-threads-and-processes.md)）。

`mimoid-hs` は、`--c-source <ファイル>`（一緒にコンパイルする C）、`--c-include <ディレクトリ>`（ヘッダーを探す場所）、`--link-arg <引数>`（リンクの引数）を受け取る。
`--emit exe` と `--emit sharedlib` では、生成した C とこれらを `CC`（既定は `cc`）でコンパイルしてリンクする。
ほかの `--emit` では、生成した C を `<出力>.ffi/` に書く。
API では、`compile_program_to_output` の返す `HaskellCompileOutput` の `ffi` に、C の本文と宣言の一覧が入る。
`wasm32-*` では `foreign import <名前>: C functions are not supported for <対象> (ADR 0184)` のエラーにする。

`prim'` で始まる名前は標準のライブラリのために予約し、利用者のソースが型の宣言、関数の定義の左辺、ラムダのパターン、`do` の束縛でこの名前を定義するとコンパイルのエラー（`reserved name '<名前>'`）にする。

標準のライブラリは Haskell のソースで書いて `languages/haskell/lib/` に置き、バイナリに埋め込む。

構文解析を省くため、標準のライブラリの構文木も、前もって作ってソースの隣に置き、バイナリに埋め込む（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)、[ADR 0257](adr/0257-build-haskell-library-trees-after-cpp.md)）。
木は、CPP を通した後の文を構文解析したままの形で作る。構文の形を揃える処理（[ADR 0223](adr/0223-read-the-rest-of-haskell-2010-patterns.md)）と、インスタンスを導く処理は、木を読んだ後に行う。
`lib/M.hs` の木は `lib/M.cst` で、`MIMOID_FFI` を定義すると文が変わるモジュールは、そのときの木の `lib/M.ffi.cst` も持つ。
標準のライブラリは、対象の機種によって値が変わる CPP の名前を使わない。
木を読むのは、形式の版、書き出すコードの版、libpeghs の版、文のハッシュ、文法のハッシュが、全て今の値と同じときだけで、ほかのときは文を構文解析する。
`languages/haskell/lib/`、文法、libpeghs の版のどれかを変えたら、`languages/haskell` で `cargo run --example gen_base_trees` を動かして木を作り直す。
作り直しを忘れてもコンパイルの結果は変わらず遅くなるだけで、CI の試験 `adr0197_i10_trees_match_the_sources` が失敗する。

下ろしは、利用者のモジュールと、それらが取り込む標準のライブラリのモジュールを、一つのモジュールにまとめて下ろす。
定義の無い型の宣言は、`prim'` で始まる予約の組み込みだけに許し、下ろしが中間表現の演算（整数と浮動小数点数の演算、参照、配列、バイト列、例外、「Haskell の入出力」の節のホスト効果）で実装する。
`prim'` で始まらない名前に定義が無いと、標準のライブラリの中でもエラーになる。
`Prelude` の `&&` と `||` は、引数が二つそろった所では、関数の呼び出しでなく分岐に下ろす（[ADR 0295](adr/0295-lower-haskell-boolean-operators-to-branches.md)）。
`a && b` は `if a then b else False`、`a || b` は `if a then True else b` と同じである。
`b` は分岐の末尾にあるので、`b` の末尾にある直接の再帰は、回数によらず決まった大きさのスタックで動く。
引数が足りない所では、ふつうの関数を使う。
`Double` と `Float` の `show` は GHC と同じ形にする。元の数に読み戻せる最短の桁を、`0.1` 以上 `10^7` 未満では小数で、ほかでは指数で書く。

`Float` は、`Double` と別の型 `Prelude.Float` である（[ADR 0169](adr/0169-make-haskell-float-binary32.md)）。
値は、binary32 で表せる binary64 の値とし、中間表現では `Double` と同じ `Float64` で表す。
四則、`sqrt`、`fromInteger` と、型が `Float` に決まる数のリテラルとリテラルのパターンは、正確な値を binary32 に一度だけ丸めた値になる。
ほかの `Floating` の関数は、`Double` の結果を丸める。
`read` は、書かれた数を binary32 に一度だけ丸める。

`Rational` は `Ratio Integer` の別名で、約分した分子と正の分母を `Integer` で持つ正確な分数である（[ADR 0188](adr/0188-make-haskell-rational-exact.md)）。
四則、比較、`show`、`read`、列挙の値は GHC と同じである。
`Ratio Int` のように幅のある型の `Ratio` は、GHC と同じ順で計算し、途中であふれた値も GHC と同じになる。ただし、`minBound` を `gcd` に渡す計算の値は、GHC と違うことがある。
`Ratio Integer` は、掛ける前に共通の因数で割り、小さい数どうしを計算する。
分母が `0` になる計算は、`ArithException` の `RatioZeroDenominator` を投げる。
`Data.Ratio` は `Ratio`、`Rational`、`%`、`numerator`、`denominator`、`approxRational` を公開する。構築子 `:%` は公開しない。`Prelude` は、このうち `Rational` だけを公開する。

`RealFrac` は Haskell 2010 のメソッドの全てを持ち、`Double`、`Float`、`Ratio`、`CDouble`、`CFloat` をインスタンスに持つ。
`Double` と `Float` の `truncate`、`round`、`floor`、`ceiling`、`properFraction` は、結果の整数を `Integer` で求め、`fromInteger` で結果の型にする。絶対値が `2^62` 未満の値では、`Integer` をヒープに置かない。
無限大は、`Double` では符号に合わせて `2^1024` か `-2^1024`、`Float` では `2^128` か `-2^128` にし、NaN は `3 * 2^1023` と `3 * 2^127` にする。
これらの値の下位の 64 ビットは `0` なので、`Int` と固定幅の型では `0` になる。

`toRational` は正確な値を返し、`Double` と `Float` の `fromRational` は、最も近い値に一度だけ丸める。
`realToFrac` は、`fromRational (toRational x)` と同じ値を返す。ただし、`Double`、`Float`、`CDouble`、`CFloat` の間では、NaN、無限大、`-0.0` を保つ。GHC の `-O0` は、NaN を `Infinity` に、`-0.0` を `0.0` に変える。

`Double` の `Floating` の関数は、`logBase` を除いて、真の値に最も近い `Double` を返す（[ADR 0181](adr/0181-match-ghc-floating-point-functions.md)）。
真の値が二つの `Double` の真ん中なら、最近接偶数の値を返す。
値は、ネイティブと wasm で同じである。
関数は `Prelude.hs` に Haskell で書き、C のライブラリは呼ばない。
初めに二つの `Double` の和で計算し、誤差の上限から値が一つに決まらないときだけ、`Integer` の固定小数点で、桁を 2 倍にしながら計算し直す。
無限大、NaN、定義域の外の引数では、C の規格の附属書 F と同じ値を返す。
GHC は C のライブラリの値を返すので、有限の値では最後の桁が GHC と違うことがある。
違うことがある関数は、`exp`、`log`、`sin`、`cos`、`tan`、`asin`、`acos`、`atan`、`sinh`、`cosh`、`tanh`、`asinh`、`acosh`、`atanh`、`**`、`log1p`、`expm1` と、これらから求める `logBase`、`atan2`、`log1pexp`、`log1mexp` である。
`log1p`、`expm1`、`log1pexp`、`log1mexp` は `Floating` のメソッドで、`Numeric` と `GHC.Float` が公開し、`Prelude` は公開しない。
関数の表、係数、誤差の上限は `scripts/check-float-functions.py` が作り、`check` で `Prelude.hs` の値、計算の誤差、返す値を確かめる。

`RealFloat` は Haskell 2010 のメソッドの全てと `isDenormalized`、`isIEEE` を持ち、GHC と同じ値を返す。
上位のクラスは `RealFrac` と `Floating` である。
`encodeFloat` は、`Int` に入らない整数では 53 ビットより下の桁を捨て、ほかでは最も近い値に丸める。
`Double` と `Float` は `Enum` のインスタンスで、列挙は、上限に刻みの半分を足した値まで続ける。
`Double` と `Float` の `read` は、前の空白、括弧、`-` とその後の空白、小数、指数、16 進、8 進、2 進の数、`NaN`、`Infinity` を読む。
値は、書かれた数に最も近い値に一度だけ丸める。

`Ord` の既定の実装は、`x <= y` を `compare x y` が `GT` でないこと、`x >= y` を `y <= x`、`x > y` を `not (x <= y)`、`x < y` を `not (y <= x)` とする。
組、`Maybe`、`Either` と、構築子が 3 個以下で `deriving` した型は、`x < y` を GHC と同じ式で求める（[ADR 0280](adr/0280-compare-the-last-field-with-the-operator-itself.md)）。
構築子が同じなら、最後を除くフィールドを順に `compare` で比べ、`LT` なら `True`、`GT` なら `False` とする。最後のフィールドは `<` で比べる。
構築子が違うなら、`compare x y` が `LT` であることとする。
`x > y` は `y < x`、`x <= y` は `not (y < x)`、`x >= y` は `not (x < y)` である。
構築子が 4 個以上で、フィールドを持つ構築子がある型は、既定の実装を使う。
`deriving` した `newtype` は、中の型の比較を使う。
`Data.Ord` の `Down` は、`min` と `max` を含む全ての比較で、中の値の左右を入れ替える。
`show (Down 1)` は `Down 1` で、`Read` も同じ形を読む（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。
この違いは、NaN を含む値の比較だけに現れる。

`Data.Char` の述語、`generalCategory`、`toUpper`、`toLower`、`toTitle` は、全ての文字で GHC 9.10.3 と同じ答えを返す（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。
Unicode 15.1.0 の表は、`scripts/gen-haskell-unicode.py` が書いた `GHC.Unicode.Tables` にあり、これらの関数に届くプログラムだけが含む。
ASCII の文字は、表を読まずに答える。
`isSpace`、`words`、`read` は 22 個の空白を比べて決めるので、表を使わない。
`Char` と `String` の `show` は、制御文字を `\DEL` や `\SO\&H` のように、GHC と同じ名前で書く。
`Numeric` は、整数の `showIntAtBase`、`showInt`、`showBin`、`showOct`、`showHex`、`showSigned`、`readInt`、`readBin`、`readOct`、`readDec`、`readHex` と `lexDigits` のほかに、`showEFloat`、`showFFloat`、`showGFloat`、`showFFloatAlt`、`showGFloatAlt`、`showFloat`、`showHFloat`、`floatToDigits` を公開する。
`readFloat` は、符号の無い数を `Double` の `read` と同じ字句で読む。`Rational` では正確な値、`Double` と `Float` では一度だけ丸めた値を返す。`NaN` と `Infinity` は読まない。
`readSigned` は、`-` と括弧の付いた数を、渡した関数で読む。
`GHC.Float` は、`Double`、`Float`、`Int` の間の変換と、`castDoubleToWord64` などのビット列との変換を公開する。

`Word8`、`Word16`、`Word32`、`Word64`、`Word` と、`Int8`、`Int16`、`Int32`、`Int64` の 9 個は、`Int` とも互いとも違う型である（[ADR 0173](adr/0173-make-haskell-fixed-width-integers-distinct-types.md)）。
`HaskellInterface` では、`GHC.Word.Word8`、`GHC.Int.Int8`、`Prelude.Word` のような修飾した名前で示す。
`GHC.Exts` の `W#` は `Word` の、`I#` は `Int` の、`C#` は `Char` の、`D#` は `Double` の、`F#` は `Float` の構築子である。
`I8#`、`W64#` のような、固定幅の型の構築子は公開しない。配列のモジュールは、内部のモジュール `GHC.Internal.FixedWidth` にあるパターンシノニムを使う（[ADR 0205](adr/0205-add-haskell-arrays.md)）。

値は `Int` と同じ生の 64 ビットで、いつも型ごとに決まった形にしておく。
幅が 64 より小さい型では、幅より上の桁を、符号なしの型は `0` で、符号つきの型は符号で埋める。
`Word` と `Word64` は 64 ビットの並びをそのまま使い、除算、剰余、大小の比較、右シフトを符号なしの演算で行う。
桁があふれる演算は、64 ビットで計算してから、この形に直す。

`quot`、`rem`、`div`、`mod`、`quotRem`、`divMod` は、`Int` と 9 個の型で、除数が `0` のときに `divide by zero` の例外を投げる。
符号つきの型の `minBound` を `-1` で割る `quot` と `div` は、`arithmetic overflow` の例外を投げ、`rem` と `mod` は `0` を返す。
シフトとビットの操作は、量が負のときに `arithmetic overflow` の例外を投げる。
`succ`、`pred`、`toEnum`、`fromEnum` は、結果が型に入らないときに GHC と同じ文面の例外を投げる。
除算とシフトの例外は `ArithException`、`succ` などの例外は `ErrorCall` である（[ADR 0190](adr/0190-check-the-type-of-haskell-exceptions.md)）。

`throw` は、`throwIO` と同じく、渡した値の `toException` の結果をそのまま投げ、同じ型の `catch` と `try` は投げた値を受け取る（[ADR 0190](adr/0190-check-the-type-of-haskell-exceptions.md)）。
`throw` は値が求められたときに、`throwIO` は動作を実行したときに投げる。

`Char`、`Bool`、`Ordering`、`()`、`deriving` した `Enum` の `succ`、`pred`、`toEnum`、`Data.Char` の `chr`、`digitToInt`、`intToDigit`、`!!`、`foldr1`、`foldl1`、`cycle`、`fromJust`、`Data.Map` の `!` は、範囲の外の引数で、GHC 9.14.1 と同じ文面の `ErrorCall` を投げる（[ADR 0190](adr/0190-check-the-type-of-haskell-exceptions.md)）。
整数の型、`GeneralCategory`、`deriving` した型の `succ`、`pred`、`toEnum`、`index` の範囲の外の文面は、GHC 9.10.3 のものである（[ADR 0297](adr/0297-add-the-instances-that-no-adr-covers.md)）。
`newtype` の `deriving Ix` の `index` は、中の型の `index` で、文面も中の型のものになる。
`chr` と `Char` の `toEnum` は `0` から `0x10FFFF` までを受け付け、サロゲートも許す。
`enumFrom`、`enumFromThen`、`enumFromTo`、`enumFromThenTo` は `Enum` のメソッドで、`[a ..]` などの式はこれを呼ぶ。
`Int` と 9 個の型の列は、`maxBound` か `minBound` で終わる。
`Bool`、`Ordering`、`()`、`Enum` を導出した型の `[x ..]` は、最後の構築子で終わる。
同じ型の `[x, y ..]` は、`y` が `x` より後なら最後の構築子、前なら最初の構築子を越えずに終わり、同じなら `x` が終わらずに続く（[ADR 0263](adr/0263-end-haskell-enumerations-at-the-last-constructor.md)）。
`enumFrom` を書かずに手で書いたインスタンスでは、最後の値の後で `toEnum` を呼ぶ。

`Int` と 9 個の型の `read` は同じ形を読み、読んだ値を型の幅で折り返す。
10 進と、`0x`、`0o`、`0b` で始まる数、数字の前の `-`、全体を囲む括弧を読み、`12.5` や `1e3` は整数として読まない。

`Integer` は、`Int` と別の型 `Prelude.Integer` で、値は正確な整数である（[ADR 0175](adr/0175-make-haskell-integer-exact.md)）。
中間表現の正確な整数で表し、63 ビットに入る値は即値、ほかの値はヒープの値になる。
両方が即値の加減乗、除算、比較は 64 ビットの命令で計算し、ほかは正確に計算する。
即値でない値の除算、シフト、`show`、`integerLog2` は、`__exact_quot` などの組み込みで計算する（[ADR 0185](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md)）。
絶対値が `2^32` ビットを超える計算の値を使うと、GHC と違い、`numeric overflow` の失敗 `6` で止まる。
値を置くメモリーが足りないときは、失敗 `4` で止まる。
この二つの失敗は例外ではないので、`catch` では捕まえられない。
`mimoid-hs` が作るネイティブの実行形式は、どちらの失敗でも文面を標準エラー出力に書き、終了コード `70` で終わる（[ADR 0234](adr/0234-report-runtime-failures-from-language-executables.md)）。
`Int` と固定幅の型の `fromInteger` は、型の幅で折り返す。
`Integer` の `Enum` のメソッドは `Integer` で計算し、`[a ..]` は終わらない。
`Integer` の `Bits` のメソッドは、上の桁に符号が限りなく続く 2 の補数の桁ごとに計算する。`FiniteBits` のインスタンスは無い。
負の位置の `testBit` は、GHC と同じく、値が負なら `True`、ほかは `False` を返す。[ADR 0175](adr/0175-make-haskell-integer-exact.md) の表は、値によらず `False` と書く。

`Numeric.Natural` の `Natural` は、`Integer` の `newtype` で、`0` 以上の値だけを持つ。
結果が負になる計算と変換は、`ArithException` の `Underflow` を投げる。
`toEnum` は負の値で、`fromEnum` は `2^63` 以上の値で、GHC と同じ文面の例外を投げる。
減る列 `[a, b ..]` は `0` で終わる。
`Bits` と `Ix` のインスタンスも持つが、`complement` は例外を投げる。

型の決まらない数は、Haskell 2010 と同じく、`Integer`、`Double` の順に選んで決める。

整数のリテラルとリテラルのパターンは、書かれた基数によらず、決まった型に応じて次の値になる。

| 決まった型 | 値 |
| --- | --- |
| `Integer` | 書かれた値。絶対値が `2^4194304` 以上ならコンパイルのエラー（[ADR 0185](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md)） |
| `Int` と 9 個の固定幅の型 | 型の幅で折り返した値。桁数に上限は無い |
| `Double`、`Float` | 書かれた値を一度だけ丸めた値 |
| `Rational` | 書かれた値を分子、`1` を分母とする定数 |
| 決まらない型、`Natural`、利用者が定義した型 | `Integer` のリテラルを `fromInteger` に渡した値 |

小数のリテラルとリテラルのパターンは、型が決まるまで、書かれた桁と指数のまま持つ（[ADR 0188](adr/0188-make-haskell-rational-exact.md)）。

| 決まった型 | 値 |
| --- | --- |
| `Double`、`Float` | 書かれた値を一度だけ丸めた値 |
| `Rational` | 約分した分子と分母の定数。どちらかが `2^4194304` 以上ならコンパイルのエラー |
| 決まらない型、利用者が定義した型 | `Rational` の定数を `fromRational` に渡した値 |

`fromIntegral` の結果は、`fromInteger (toInteger x)` と等しい。
変換元が `Int` か 9 個の固定幅の型、変換先が `Int`、9 個の固定幅の型、`Double`、`Float` だと分かる式は、`Integer` を作らずに直接変換する。

`x ^ n` は、GHC と同じ順で 2 乗を繰り返して計算するので、`Double` の丸めも GHC と同じになる。
`n` が負なら、`Negative exponent` の例外を投げる。

型の幅に入らないリテラルには警告を出さない。

標準のライブラリは、`Prelude` のほかに次のモジュールを持ち、peg-runtime と既存のプログラムが使う名前を公開する（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
`mapM_`、`forM_`、`sequence_`、`foldM`、`foldM_`、`msum`、`concat`、`concatMap`、`and`、`or`、`any`、`all`、`notElem` は、どの `Foldable` にも使える（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。
これらは要素を `toList` で取り出してから、リストの関数で処理する。
`replicateM`、`replicateM_`、`filterM`、`forever`、`zipWithM`、`zipWithM_` は `Applicative` だけを求める。
`Prelude`、`Control.Monad`、`Data.List`、`Data.Foldable` が公開する同じ名前は同じ関数なので、組み合わせて import しても曖昧にならない。
`liftA2` は `Applicative`、`foldMap'` と `foldr'` は `Foldable`、`sconcat` と `stimes` は `Semigroup` のメソッドで、`<*>` と `liftA2`、`<>` と `sconcat` は、どちらか一方を定義すればよい。
`span`、`break`、`partition`、`lines` は、先頭の結果を、残りを求めずに返す。
`foldl'` は、最初の値も求める。
`Prelude` は `foldr`・`foldl`・`foldl'` とともに遅延定義の `scanl`・`scanl1`・`scanr`・`scanr1` を提供する（[ADR 0142](adr/0142-prelude-scanl-and-overloaded-strings-patterns.md)、`accepted-pending` として先行実装済み）。

| モジュール | 作り |
| --- | --- |
| `Control.Exception`、`System.Exit`、`System.IO.Error`、`Data.Typeable` | 例外の型と、投げる、捕まえる、後始末をする関数を置く（[ADR 0190](adr/0190-check-the-type-of-haskell-exceptions.md)）。中身は `GHC.Internal.Exception` にある。 |
| `Control.Monad`、`Control.Monad.State.Strict`、`Data.Char`、`Data.IORef` | 既存のプログラムが使う関数を置く。`IORef` は中間表現の参照で作る。`Control.Monad` は `MonadPlus` を持ち、`Functor`、`Monad`、`MonadFail` を、`Control.Monad.State.Strict` は `MonadIO` を再公開する。 |
| `Control.Monad.ST`、`Control.Monad.ST.Unsafe`、`Data.STRef` | `ST s a` は `State# s -> (# State# s, a #)` の `newtype` で、`runST` はその動作を値が要る所で実行する。動作の結果は、使うまで求めない（[ADR 0292](adr/0292-return-single-results-unevaluated.md)）。`STRef` は `IORef` の `newtype` である。`stToIO` は、`Control.Monad.ST` と `GHC.IO` が公開する。型の引数 `s` で状態のスレッドを分けることは検査しない。 |
| `Data.Map`、`Data.Map.Lazy`、`Data.Map.Strict`、`Data.Set` | containers 0.7 のソースから `scripts/import-containers.sh` で作る。公開の名前は containers と同じで、`Data.Map.Merge.Strict`、`Data.Map.Merge.Lazy`、`Data.Map.Internal`、`Data.Set.Internal` なども使える。重みで釣り合いを取る木（delta = 3、ratio = 2）である。`Data.Map` と `Data.Map.Lazy` は値を評価せず、`Data.Map.Strict` は containers が評価する所で値を評価する。型は一つで、`fmap` と `traverse` はどちらから使っても値を評価しない。鍵はいつも評価する。`Data`、`Lift` のインスタンスは無い。`RULES` は効かない（[ADR 0199](adr/0199-complete-haskell-containers.md)）。 |
| `Data.Containers.ListUtils` | `nubOrd`、`nubOrdOn`、`nubInt`、`nubIntOn` を、見た要素の `Set` で作る。結果は遅延で、無限のリストにも使える（[ADR 0199](adr/0199-complete-haskell-containers.md)）。 |
| `Data.IntMap`、`Data.IntMap.Lazy`、`Data.IntMap.Strict`、`Data.IntSet` | 同じスクリプトで作る。鍵のビットで分ける木で、公開の名前は containers と同じである。`Data.IntMap.Merge.Strict` と `Data.IntMap.Merge.Lazy` もある。`Data.IntSet` は 64 ビットの組ごとに要素を持つ。遅延と正格の別は `Data.Map` と同じである（[ADR 0199](adr/0199-complete-haskell-containers.md)）。 |
| `Data.Sequence`、`Data.Tree`、`Data.Graph` | 同じスクリプトで作る。公開の名前は containers と同じである。`Data.Sequence` のパターンシノニム `Empty`、`:<\|`、`:\|>` と、`Data.Graph` の `CyclicSCC` も使える。`Generic`、`Data`、`Lift` のインスタンスは無い（[ADR 0199](adr/0199-complete-haskell-containers.md)）。 |
| `Control.Applicative.Backwards`、`Control.Applicative.Lift`、`Control.Monad.Signatures`、`Control.Monad.Trans.*`、`Data.Functor.Constant`、`Data.Functor.Reverse` | transformers 0.6.1.1 の 24 のモジュールを、同じ名前で、そのソースから作る。扱いは、この表の後に書く（[ADR 0201](adr/0201-add-haskell-monad-transformers.md)）。 |
| `Data.Functor.Contravariant` | base 4.20 と同じ公開の名前を持つ（[ADR 0201](adr/0201-add-haskell-monad-transformers.md)）。`Alt`、`Sum`、`Product`、`Compose`、`GHC.Generics` の型と、`Category` のインスタンスは無い。 |
| `Data.Binary`、`Data.Binary.Get`、`Data.Binary.Put`、`Data.Binary.Builder` | binary 0.8.9.3 のソースから作り、書くバイト列は GHC と同じである（[ADR 0207](adr/0207-add-haskell-data-binary.md)）。扱いは、この表の後に書く。 |
| `Data.Complex` | base 4.20.2.0 のソースから作り、公開の名前を全て持つ（[ADR 0217](adr/0217-add-haskell-data-complex.md)）。式は GHC と同じで、三角関数や対数を通る値は、最後の桁が GHC と違うことがある。`Data`、`Generic`、`Generic1` のインスタンスは無い。`NFData` のインスタンスは `Control.DeepSeq.Complex` にある。 |
| `Data.Fixed` | base 4.20.2.0 のソースから `scripts/import-time.sh` で作り、公開の名前を全て持つ（[ADR 0202](adr/0202-add-haskell-data-time-and-data-fixed.md)）。`Fixed` と `HasResolution` の引数の種は `Type` だけなので、`Fixed 1000` のように型の数で分解能を書くと、誤りになる。`Data` のインスタンスは無い。 |
| `Data.Time`、`Data.Time.Calendar`、`Data.Time.Clock`、`Data.Time.LocalTime`、`Data.Time.Format` など | time 1.12.2 の 17 の公開のモジュールを、同じ名前で、そのソースから作る（[ADR 0202](adr/0202-add-haskell-data-time-and-data-fixed.md)）。時計と時間帯を読む関数は無い。扱いは、この表の後に書く。 |
| `Data.Version` | base 4.20.2.0 のソースから作る（[ADR 0215](adr/0215-add-data-version-and-paths-modules.md)）。`Generic` と `IsList` のインスタンスは無い。 |
| `Control.Category`、`Control.Arrow`、`Data.Bool`、`Data.Eq`、`Text.Show` | base 4.20 と同じ公開の名前を持つ（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。`Arrow` は `Category` を上位のクラスに持つ。関数、`Kleisli`、`ArrowMonad` と、`Control.Applicative` の `WrappedMonad`、`WrappedArrow` は、base と同じインスタンスを持つ（[ADR 0214](adr/0214-add-the-remaining-base-instances-and-ghc-clock.md)）。`Generic`、`Generic1`、`Data` のインスタンスは無い。`Alternative IO` の `<\|>` は、`IOException` だけを捕まえて次の動作へ進む。`empty` は `user error (mzero)` を投げる。 |
| `Text.Read`、`GHC.Read`、`Text.Read.Lex`、`Text.ParserCombinators.ReadP`、`Text.ParserCombinators.ReadPrec` | base 4.20.2.0 と同じ公開の名前を持ち、ghc-internal 9.1003.0 のソースから作る（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。扱いは、この表の後に書く。 |
| `Control.DeepSeq`、`Control.DeepSeq.Internal` | deepseq 1.5.0.0 のソースから作る。扱いは、この表の後に書く。 |
| `Data.ByteString`、`Data.ByteString.Internal`、`Data.ByteString.Lazy`、`Data.ByteString.Builder` | `ByteString` は、中間表現のバイト列、開始の位置、長さの三つを評価済みで持つ構築子 `BytesSlice` で、作った後に書き換えない。`take`、`drop`、`splitAt`、`stripPrefix`、`break`、`split` などはバイト列を共有し、`copy` は使う部分だけの新しいバイト列を作る。長さが 0 の切り出しは、元のバイト列を残さない。`BytesSlice` と、書き込み先のバイト列の型 `Bytes` は、標準ライブラリだけが使える。`BS` のパターンは、開始の位置を足した番地と長さを見せる。`BS` の式は、管理された番地ではバイト列を共有し、C の番地では中身を写す（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。`copyBytes` はネイティブおよび Wasm の一括コピー `PrimOp::BytesCopy` を用いる（[ADR 0101](adr/0101-bound-native-stack-usage-for-generated-parsers.md)、[ADR 0126](adr/0126-haskell-text-literal-utf8-and-builder-bulk-copy.md)）。`Data.ByteString` の `readFile`、`hGetSome`、`hPut` は、オンデマンドの `golem_host` ホストエフェクト（`rt_file_size`、`rt_read_file_into`、`rt_hget_some_into`、`rt_hput_bytes`）を用い、Wasm32 ではファイルシステムを無効のまま（`readFile` は `UnsupportedOperation`、`hGetSome stdin` は空バイト列、`hPut stdout/stderr` は生バイト列出力）にする（[ADR 0140](adr/0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)）。 |
| `Control.Concurrent`、`Control.Concurrent.MVar` | 「Haskell のスレッド」の節に書く（[ADR 0216](adr/0216-run-haskell-threads-and-processes.md)）。 |
| `System.Process` | 「Haskell の子プロセス」の節に書く（[ADR 0216](adr/0216-run-haskell-threads-and-processes.md)）。 |
| `System.IO`、`System.Environment`、`Data.Text.IO`、`Data.ByteString` と `Data.ByteString.Builder` の入出力 | 「Haskell の入出力」の節に書く（[ADR 0196](adr/0196-write-haskell-handles-to-their-own-files.md)）。 |
| `Debug.Trace` | GHC 9.10.3 と同じ 17 個の名前を公開する（[ADR 0291](adr/0291-add-haskell-debug-trace.md)）。`trace` とその仲間は、文字列を終わりまで求めてから、標準エラー出力（番号 `2`）へ、文字列と改行を一度の `rt_hput_bytes` で、UTF-8 で書く。サロゲートと `\0` は捨て、`\0` を捨てたときは警告の行を続ける。書くことの失敗は無視して値を返す。書く回数と順は GHC の `-O0` と同じで、最適化と出力の対象で変わらない。`traceStack` は経路を書かず、`traceEvent` や `traceMarker` は文字列を求めるだけで、何も書かない。 |
| `Data.Text`、`Data.Text.Internal`、`Data.Text.Array`、`Data.Text.Unsafe` | `Text` は、text の版 2 と同じく、UTF-8 のバイト列（`Data.Text.Array` の `Array`。開始の位置を持たない）と開始の位置とバイトの数を持つ構築子 `Text` である。定数リテラルの `OverloadedStrings` と `Data.Text.pack` はコンパイル時に静的 UTF-8 `Text` へ展開する（[ADR 0126](adr/0126-haskell-text-literal-utf8-and-builder-bulk-copy.md)）。`pack` はサロゲートの符号位置を U+FFFD にする。`break` と `Data.Text.Unsafe` の `takeWord8`、`dropWord8` はバイト列を共有する。`toUpper`、`toLower`、`toCaseFold`、`toTitle` は、Unicode 16.0.0 の表で、一つの文字を三つまでの文字に変える。表は `scripts/gen-haskell-unicode.py` が作る。部分関数の例外の文面は、text 2.1.3 と同じである。`encodeUtf8` は `Text` のバイト列を共有する。`decodeUtf8'` は、入力がバイト列の全体なら共有し、一部なら使う部分だけを写す（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。 |
| `Data.ByteString.Lazy`、`Data.ByteString.Lazy.Internal`、`Data.ByteString.Lazy.Char8` | 遅延の `ByteString` は、空でない正格の `ByteString` の並びで、`Empty` と `Chunk` の二つの構築子を持つ。続きは、要るまで評価しない。塊の大きさは、bytestring 0.12.2.0 と同じである。`defaultChunkSize` は 32,752 バイト、`smallChunkSize` は 4,080 バイトである（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。 |
| `Data.ByteString.Builder`、`Data.ByteString.Builder.Internal` | `Builder` は部品の木で、書き込むときに塊を作る。初めの塊は 4,080 バイト、次からは 32,752 バイトで、部品の最大の大きさが残りに入らなければ次の塊へ移る。8,160 バイトを超える `byteString` は、写さずに一つの塊にする。塊の切れ目は GHC と同じである（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。 |
| `Data.ByteString.Short` | `ShortByteString` は、使う部分だけのバイト列を持つ（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。 |
| `Data.Text.Encoding`、`Data.Text.Lazy.Encoding`、`Data.Text.Encoding.Error` | Unicode 標準の表 3-7 に合うバイトの並びを、正しい UTF-8 とする。正しくない並びでは、文字の始まりにも続きにもならないバイトごとに、`OnDecodeError` を一度呼ぶ。`lenientDecode` は、そのバイトごとに U+FFFD を置く。入力が文字の途中で終わるときは、残りのバイトごとに呼ぶ。`streamDecodeUtf8With` は、途中のバイトを次の塊に渡す。UTF-16 と UTF-32 も復号する（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。 |
| `Data.Text.Lazy`、`Data.Text.Internal.Lazy` | 遅延の `Text` は、空でない正格の `Text` の並びである。`defaultChunkSize` は 16,368 バイト、`smallChunkSize` は 112 バイトで、text 2.1.3 と同じである（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。 |
| `Data.Text.Lazy.Builder`、`Data.Text.Lazy.Builder.Int`、`Data.Text.Lazy.Builder.RealFloat` | `Builder` は、112 バイトの塊に書く。残りに入らない部品は次の塊に書き、128 バイトを超える `fromText` は写さずに一つの塊にする（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。 |
| `Data.Text.Read`、`Data.Text.Lazy.Read` | 数を読む。遅延の `decimal` は、text 2.1.3 と同じく、空でない入力が数字で始まらないとき、失敗ではなく 0 を返す（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。 |
| `Data.Ix`、`GHC.Ix`、`Data.Array`、`GHC.Arr` | ghc-internal 9.1003.0 と array 0.5.8.0 のソースから、`scripts/import-array.sh` が作る（[ADR 0205](adr/0205-add-haskell-arrays.md)）。公開の名前と、範囲の外の添字と与えていない要素の文面は、GHC 9.10.3 と同じである。`Ix` のインスタンスは、`Int`、`Integer`、`Natural`、`Word`、固定幅の整数、`Char`、`Bool`、`Ordering`、`GeneralCategory`、`()`、`Void`、`Proxy`、2 個から 15 個の組にある。`Solo` のインスタンスは、`Data.Ix` を読み込むプログラムだけが持つ。`Array` の `Read` のインスタンスは、`GHC.Internal.Read.Array` にある。 |
| `Data.Array.Base`、`Data.Array.IArray`、`Data.Array.Unboxed`、`Data.Array.MArray`、`Data.Array.ST`、`Data.Array.IO`、`Data.Array.Unsafe`、`Data.Array.MArray.Safe`、`Data.Array.ST.Safe`、`Data.Array.IO.Safe`、`GHC.IOArray` | 上と同じ二つのソースから、`scripts/import-array.sh` が作る（[ADR 0205](adr/0205-add-haskell-arrays.md)）。`UArray`、`STUArray`、`IOUArray` の要素の型は、`Bool`、`Char`、`Int`、`Word`、`Float`、`Double`、`Int8` から `Int64`、`Word8` から `Word64` の 14 個で、ほかの型はインスタンスが無い誤りになる。要素は、配列を作るときに求める。`UArray` の `Read` のインスタンスは、`GHC.Internal.Read.UArray` にある。`Ptr`、`FunPtr`、`StablePtr` の要素、`hGetArray`、`hPutArray`、遅延の `ST` のインスタンス、`Data.Array.Storable` は無い。`unsafeAt`、`unsafeRead`、`unsafeWrite` に範囲の外の位置を渡すと、`GHC.Exts: an index outside the array` の `ErrorCall` を投げる。`unsafeFreeze` と `unsafeThaw` は、GHC と違って、いつも配列を写す。`runSTArray` と `runSTUArray` は写さない。 |
| `Data.Vector` | vector 0.13.2.0 と同じ名前と結果を持つ（[ADR 0206](adr/0206-add-haskell-data-vector.md)）。扱いは、この表の後に書く。 |
| `Numeric.Natural`、`GHC.Num.Integer` | `Natural` の扱いは、この表の前に書いた。`GHC.Num.Integer` は、`Integer` と、2 を底とする対数を切り捨てる `integerLog2 :: Integer -> Word` だけを公開する。`integerLog2` は `0` 以下の値で `0` を返す。 |
| `Data.Word`、`Data.Int`、`GHC.Word`、`GHC.Int` | `Word8`、`Word16`、`Word32`、`Word64`、`Word`、`Int8`、`Int16`、`Int32`、`Int64` は独立した型で、GHC と同じく型の幅で折り返す。扱いは、この表の前に書いた。 |
| `Data.Functor`、`Data.Functor.Const`、`Data.Functor.Identity`、`Data.Ord`、`Data.Tuple` | base 4.20.2.0 の公開の名前を全て持つ（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。`Const` と `Identity` の `show` は、`Down` と同じく `Identity 1` のように欄の名前を出さない。`Solo` の構築子は `MkSolo` で、`Solo` はそのパターンシノニムである。`(->) r` の `Functor`、`Applicative`、`Monad`、結果が `Semigroup` か `Monoid` の関数、組の `Functor`（7 個まで）と `Applicative`、`Monad`（4 個まで）のインスタンスは、`Prelude` にある。 |
| `Data.Monoid`、`Data.Semigroup`、`Data.Bifoldable`、`Data.Bitraversable` | base 4.20.2.0 の公開の名前を全て持つ（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。GHC と同じく、`Data.Semigroup` は `NonEmpty` を公開しない（[ADR 0306](adr/0306-keep-nonempty-out-of-haskell-data-semigroup.md)）。`First` と `Last` は、`Data.Monoid` では `Maybe` を包み、`Data.Semigroup` では値をそのまま包む、別の型である。二つのモジュールに共通の型は `GHC.Internal.Data.Semigroup.Internal` にある。 |
| `Control.Monad.Fix`、`Control.Monad.Zip` | base 4.20.2.0 の公開の名前を全て持つ（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。`fixIO` は `System.IO` に、`fixST` は `Control.Monad.ST` にある。動作が終わる前に自分の結果を求めると、`fixIO` は `cyclic evaluation in fixIO`、`fixST` は `<<loop>>` の `ErrorCall` を投げる。GHC の例外の型は、`FixIOException` と `NonTermination` である。 |
| `Data.Functor.Classes`、`Data.Functor.Compose`、`Data.Functor.Product`、`Data.Functor.Sum` | `Eq1`、`Ord1`、`Show1`、`Eq2`、`Ord2`、`Show2` は、GHC と違い、`forall a. Eq a => Eq (f a)` の形の上位のクラスと、`Eq2` などから作る既定の実装を持たない（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。`liftEq`、`liftCompare`、`liftShowsPrec` は、インスタンスが必ず定義する。`Read1` と `Read2` も上位のクラスを持たない。 |
| `Data.List.NonEmpty`、`Data.Foldable1`、`Data.Bifoldable1` | base 4.20.2.0 の公開の名前を全て持つ（[ADR 0200](adr/0200-add-nonempty-and-foldable1.md)）。`NonEmpty` は `Prelude` のソースにあるが、`Data.List.NonEmpty` を import したときだけ見え、emet には `Prelude` の型として見せない。`Foldable1` のインスタンスは、`Generic` の表現の型を除き、base と同じ型にある。`NonEmpty` を返す `initsNE` と `tailsNE` は、`Data.Text`、`Data.Text.Lazy`、`Data.ByteString`、`Data.ByteString.Lazy` と、後の二つの `Char8` のモジュールにある。`Data.Graph` の `SCC` は、`NonEmpty` の代わりにリストを持つ。 |
| `Data.List`、`Data.Maybe`、`Data.Bits`、`Numeric`、`Data.String` | `sortOn` は安定な併合整列で、鍵を要素ごとに一度だけ計算する。`groupBy`、`inits`、`tails`、`subsequences`、`permutations`、`zipWith3` は、結果を要る分だけ作る。`iterate'` と `scanl'` は、値を求めてからリストに入れる。`Data.Bits` の演算は型クラス `Bits` と `FiniteBits` のメソッドで、`Bits` のインスタンスは `Int`、`Integer`、`Natural` と 9 個の固定幅の型に、`FiniteBits` のインスタンスは `Int` と 9 個の固定幅の型にある。`Numeric` は `Floating` を、`GHC.Exts` は `IsString` を再公開する。 |
| `Text.Printf` | base 4.20.2.0 のソースから `scripts/import-base.sh` で作り、公開の名前とインスタンスを全て持つ（[ADR 0203](adr/0203-add-haskell-text-printf.md)）。書式の誤りは、base と同じ文面の `ErrorCall` を投げる。正格と遅延の `Text` の `PrintfArg` のインスタンスは、text と違い、`Data.Text` ではなくこのモジュールにある。`Text.Printf` を import しないプログラムは、このモジュールを読み込まない。 |
| `GHC.Err`、`GHC.Num` | happy の生成物が取り込む名前だけを持つ。`GHC.Err` は `error`、`errorWithoutStackTrace`、`undefined`、`GHC.Num` は `Num(..)`、`subtract`、`quotRemInteger`、`Integer`、`Natural` である（[ADR 0204](adr/0204-compile-alex-and-happy-output.md)）。 |
| `GHC.Generics` | `Generic` と、`Rep` を作る型、`Generically` を持つ。`Generic1` の仲間と、箱に入れない値の `URec` の仲間は無い（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。 |
| `System.FilePath`、`System.FilePath.Posix`、`System.FilePath.Windows` | filepath 1.5.4.0 のソースから `scripts/import-filepath.sh` で作り、公開の関数は GHC と同じ値を返す。`System.FilePath` は、どの対象でも POSIX の規則の `System.FilePath.Posix` を再公開する。`getSearchPath` は、環境変数 `PATH` を分ける（[ADR 0212](adr/0212-complete-haskell-directory-and-filepath.md)）。 |
| `GHC.Exts`、`Unsafe.Coerce` | `Any` は値の無い型である。`unsafeCoerce` と、`GHC.Exts` の演算の一覧は、この表の後に書く。 |

`unsafeCoerce` と `unsafeCoerce#` は、使う場所の前後の型で動きが決まる（[ADR 0253](adr/0253-give-unsafe-coerce-a-defined-meaning.md)）。
型シノニムを開き、`newtype` を中身に置き換えてから、次の表を上から順に当てはめる。
`Natural` は、GHC と同じく `newtype` として扱わない。

| 前後の型 | 動き |
| --- | --- |
| どちらかが `Any`、型変数、解けない型族 | 型の分からない値にして渡す（組み込み `__reinterpret`）。元の型へ戻すと、元の値になる |
| 同じ型構築子で、引数の値の表しかたも同じ | 値をそのまま返す |
| `ByteArray#` と `MutableByteArray# s`、`Array#` と `MutableArray# s` | 値をそのまま返す |
| どちらかが `()` | 型変数と同じ |
| `Int`、`Int64`、`Word`、`Word64` の間 | ビットの列を変えない |
| 上の四つと、`Integer`、`Natural` の間 | `Integer` と `Natural` からは下位の 64 ビットを取る。`Integer` へは `Int` として、`Natural` へは `Word` として読んだ値にする |
| `Integer` と `Natural` の間 | 値をそのまま返す |
| `C t => s` から `u -> s` | 引数を、クラス `C` のただ一つのメソッドにした辞書を渡す。`C` は上位のクラスを持たない |
| 構築子の数と、フィールドの数と型が同じデータ型 | 同じ順の構築子に付け替える |
| ほか | 使った場所の行と列を付けて、コンパイルの誤りにする |

同じ型構築子の引数は、どちらかが型変数、`Any`、`()` なら合う。値に使わない引数、種が `Type` でない引数は比べない。
`Int`、`Int64`、`Word`、`Word64` は互いに合い、`newtype` は中身で比べる。
標準ライブラリのモジュールの中の使用は調べない。

`GHC.Exts` のバイト列の読み書き `index…Array#`、`read…Array#`、`write…Array#` は、`Char`、`WideChar`、`Int`、`Word`、`Float`、`Double`、`Int8` から `Int64`、`Word8` から `Word64` の 14 個の型にある（[ADR 0205](adr/0205-add-haskell-arrays.md)）。
値は低いほうのバイトから並び、位置は要素の番号である。
範囲の外の位置では、`GHC.Exts: an index outside the array` の `ErrorCall` を投げる。

`GHC.Exts` には、配列とバイト列の演算に加えて、次の演算がある（[ADR 0204](adr/0204-compile-alex-and-happy-output.md)）。

| 種類 | 名前 |
| --- | --- |
| 列挙 | `tagToEnum#`、`dataToTag#` |
| `Int#` | `negateInt#`、`quotInt#`、`remInt#`、`quotRemInt#`、`>#`、`/=#`、`uncheckedIShiftL#`、`uncheckedIShiftRA#`、`uncheckedIShiftRL#` |
| `Word#` | `plusWord#`、`minusWord#`、`timesWord#`、`quotWord#`、`remWord#`、`xor#`、`neWord#`、`gtWord#`、`geWord#`、`leWord#` |
| 文字 | `ord#`、`chr#`、`eqChar#`、`neChar#` |
| 幅の変換 | `narrow8Int#`、`narrow16Int#`、`narrow32Int#`、`narrow8Word#`、`narrow16Word#`、`narrow32Word#` |
| 幅を持つ型との変換 | `int8ToInt#`、`int16ToInt#`、`int32ToInt#`、`int64ToInt#`、`word16ToWord#`、`word64ToWord#` と、それぞれの逆、`word16ToInt16#`、`int16ToWord16#`、`word32ToInt32#`、`int32ToWord32#` |
| バイト列を引く | `indexCharOffAddr#`、`indexWideCharOffAddr#` と、`Int`、`Int8`、`Int16`、`Int32`、`Int64`、`Word`、`Word8`、`Word16`、`Word32`、`Word64` の `index…OffAddr#` |
| 並べ替え | `byteSwap16#`、`byteSwap32#`、`byteSwap64#`、`byteSwap#` |

- `Int8#`、`Int16#`、`Int32#`、`Int64#` は `Int#` の、`Word8#`、`Word16#`、`Word32#`、`Word64#` は `Word#` の別名である。GHC が型の誤りにする `Int16#` と `Int#` の混同は、mimoid では通る。
- バイト列は、低いほうのバイトから読む。管理されたバイト列では範囲を調べ、外のバイトは `0xFF` として読む。C の番地では調べない。GHC の文字列のリテラルの後ろにある `0` のバイトは、mimoid には無い。
- `tagToEnum#` は、引数の無い構築子だけの型に結果の型が決まる所で、引数を付けて使う。ほかの所では、コンパイルの誤りになる。`dataToTag#` は、引数の型の構築子が決まる所で使う。
- `0` での除算、最小値の `-1` での除算、64 以上のシフトは、GHC では結果が決まっていない。mimoid は止まらず、どのターゲットでも同じ値を返す（[ADR 0170](adr/0170-report-numeric-failures.md)）。
- 凍らせた配列 `Array#` には、`indexArray#`、`sizeofArray#`、`unsafeFreezeArray#`、`unsafeThawArray#`、`copyArray#`、`cloneArray#`、`freezeArray#`、`thawArray#` があり、`MutableArray#` には `sameMutableArray#` もある（[ADR 0205](adr/0205-add-haskell-arrays.md)）。`Array# a` は `MutableArray# RealWorld a` の別名で、GHC が型の誤りにする二つの混同は、mimoid では通る。`unsafeFreezeArray#` と `unsafeThawArray#` は写さず、同じ配列を返す。`freezeArray#`、`thawArray#`、`cloneArray#`、`copyArray#`、`copyMutableArray#` は、要素を求めずに写す。`indexArray#` と `readArray#` は、GHC と違い、結果の組を調べたときに要素も求める。`copyMutableArray#` は、同じ配列の重なる範囲も正しく写す。配列の外の結果は、GHC では決まっていない。mimoid では、`indexArray#` と写す演算は `ErrorCall` を投げ、`readArray#` は `0` のビット列を返し、`writeArray#` は何もしない。

`Data.Vector` は、vector 0.13.2.0 の公開の名前と結果に合わせて、mimoid が自分で書いたモジュールである（[ADR 0206](adr/0206-add-haskell-data-vector.md)）。
`scripts/gen-vector.py` が `lib/Data/Vector/vector.hs.in` から作るので、作ったファイルは直接に変えない。
要素は、使うまで求めない（[ADR 0292](adr/0292-return-single-results-unevaluated.md)）。
`slice`、`take`、`drop`、`tail` などは、要素を写さず、元と同じ配列を指す。
範囲の外の添字は `index out of bounds (5,3)`、範囲の外の `slice` は `invalid slice (2,3,3)`、空の列の `maximum` などは `empty stream` の `ErrorCall` になる。
`unsafeIndex` などの範囲を調べない関数は、範囲の外の添字で止まるか、切り出す前の配列の別の要素を返す。
`NFData` と `NFData1` のインスタンスは `Control.DeepSeq.Vector` にある。

次のものは無い。

- `convert`、`toArray`、`fromArray`、`toArraySlice`、`unsafeFromArraySlice`。書くと、名前が無い誤りになる。
- `create`、`createT`、`modify`、`freeze`、`thaw`、`copy`、`unsafeFreeze`、`unsafeThaw`、`unsafeCopy` と、`Data.Vector.Mutable`、`Data.Vector.Unboxed`、`Data.Vector.Strict`。
- `Read`、`Read1`、`IsList`、`MonadFix`、`MonadZip`、`Eq1`、`Ord1`、`Show1`、`Data` のインスタンス。
- `Data.Vector.Generic`、`Data.Vector.Storable`、`Data.Vector.Primitive`。

`Read` は、`readsPrec`、`readList`、`readPrec`、`readListPrec` を、GHC と同じ互いの既定の実装で持つ（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。
後の二つは `Prelude` からは見えず、`Text.Read` か `GHC.Read` を import すると見える。
`Int` や `Double` などの数は、`ReadPrec` を通らずに読む。
`Prelude` の `read` は、読み方が二つ以上あると `Prelude.read: ambiguous parse` の例外を投げる。

クラスと数のインスタンスは `Prelude` のソースに、ほかのインスタンスと `lex`、`readParen` は `GHC.Internal.Read` とその下のモジュールにある。
コンパイラは、利用者のソースに `Read`、`read`、`reads`、`lex`、`readParen` か、`readsPrec` などの名前があるときだけ、これらを読み込む。
`Numeric` と `Data.Functor.Classes` を使うプログラムは、`GHC.Internal.Read` だけを読み込む。

`Control.DeepSeq` は、deepseq 1.5.0.0 のソースに `scripts/deepseq.patch` を当てて作る（[ADR 0211](adr/0211-add-mtl-classes-and-control-deepseq.md)、`accepted-pending` のうち `Control.DeepSeq` だけを先行実装済み）。
`scripts/import-deepseq.sh` が二つのファイルを作り、`--check` を付けると、作り直した結果がリポジトリーのファイルと同じかを確かめる。
公開する名前は、元のパッケージの `NFData`、`NFData1`、`NFData2`、`deepseq`、`force`、`$!!`、`<$!!>`、`rwhnf`、`rnf1`、`rnf2` である。

`Control.DeepSeq.Internal` は、クラスと、関数と、`Prelude` の型のインスタンスを持ち、`Prelude` だけを読み込む。
`Control.DeepSeq` は、`Control.DeepSeq.Internal` を再公開し、`Data.Int`、`Data.Word`、`Data.Array`、`Data.IORef` などの型のインスタンスを足す。
`Data.Map`、`Data.Set`、`Data.IntMap`、`Data.IntSet`、`Data.Sequence`、`Data.Tree`、`Data.Graph` と、正格と遅延の `Text` と `ByteString`、`Vector` の型は、`NFData` のインスタンスだけのモジュール（`Control.DeepSeq.Map` など）を一つずつ持つ。
`Foreign.C.Types` の数の型のインスタンスは `Control.DeepSeq.CTypes` に、`Fixed` のインスタンスは `Control.DeepSeq.Fixed` にある。
これらのモジュールは、型のモジュールと `Control.DeepSeq.Internal` の両方を読み込むプログラムだけが、import が無くても読み込む。
基本ライブラリのモジュールの import が、クラスと型の両方に届くときは、そのインスタンスのモジュールを、使うモジュールより先に処理する。
`Read` のインスタンスだけのモジュールも、同じ順に処理する。
`NFData` を使わないプログラムは、`Data.Map` などを使っても、これらを読み込まない。

元のパッケージとの違いは次のとおりである。

- `NFData1` と `NFData2` は、上位のクラスを持たない。`NFData1 f` の制約だけから、`NFData (f a)` は導けない。
- `Generic` を使う既定の定義が無い。`rnf` を定義しない `NFData` のインスタンスは、コンパイルのエラーになる。
- 標準のライブラリに無い型（`Ratio`、`NonEmpty`、`MVar` など）のインスタンスは無い。`Array` のインスタンスは、添字が `Int` のものだけである。`FunPtr` のインスタンスは、`FunPtr` の型と同じく、C の関数を使うプログラムだけにある。

標準のライブラリのクラスは、中に `{-# MIMOID_REQUIRED rnf #-}` と書いて、インスタンスが必ず定義するメソッドを決める。
名前はコンマで区切って並べられる。
利用者のソースに書いたこのプラグマは、読み飛ばす。

binary 0.8.9.3 の `Data.Binary` と、その `Get`、`Put`、`Builder` のモジュールは、ソースを前処理し、`scripts/binary.patch` を当てて作る（[ADR 0207](adr/0207-add-haskell-data-binary.md)）。
`scripts/import-binary.sh` がファイルを作り、`--check` を付けると、作り直した結果がリポジトリーのファイルと同じかを確かめる。
`Get` の結果、読んだ位置、失敗の文面と、`Put` が作るバイト列は、GHC 9.10.3 の binary と同じである。
塊の区切りは、同じとは限らない。

`Binary` のインスタンスには、`put` と `get` の両方を書く。
GHC と違って、`deriving Generic` をした型の、中身の無い `instance Binary T` は、誤りになる。
代わりに、`put` で欄を順に書き、`get` で同じ順に読む。
`Data.Binary.Generic` は無い。

次のものも無い。

- `Data.Tree` の `Tree`、`Fingerprint`、型の実行時の表現、`Option`、`GHC.Generics` の型のインスタンス
- `Data.Binary.Get.Internal` の `readNWith`

`flush` は、塊を区切らずに何も書かない。
`Word` と `Int` は、どの対象でも 8 バイトで書く。
名前が `host` で終わる関数は、どの対象でもリトルエンディアンで読み書きする。

time 1.12.2 の 17 の公開のモジュールは、`Data.Time`、`Data.Time.Calendar`、`Data.Time.Calendar.Easter`、`.Julian`、`.Month`、`.MonthDay`、`.OrdinalDate`、`.Quarter`、`.WeekDate`、`Data.Time.Clock`、`Data.Time.Clock.POSIX`、`.System`、`.TAI`、`Data.Time.Format`、`Data.Time.Format.ISO8601`、`.Internal`、`Data.Time.LocalTime` である（[ADR 0202](adr/0202-add-haskell-data-time-and-data-fixed.md)）。
これらと `Data.Fixed` は、二つのパッケージのソースを前処理し、`scripts/time.patch` を当てて作る。
`scripts/import-time.sh` がファイルを作り、`--check` を付けると、作り直した結果がリポジトリーのファイルと同じかを確かめる。
暦、書式、読み取り、`UTCTime` の計算の結果は、GHC 9.10.3 の time と同じである。
次の名前は無く、使うと、名前が無い誤りになる。

- 時計を読む `getCurrentTime`、`getPOSIXTime`、`getSystemTime`、`getTime_resolution`、`taiClock`
- 時間帯を読む `getTimeZone`、`getCurrentTimeZone`、`getZonedTime`、`utcToLocalZonedTime`

`Data` と `Lift` のインスタンスは無い。
これらのモジュールは、ホストエフェクトを足さない。

transformers 0.6.1.1 の 24 のモジュールは、そのソースを前処理し、`scripts/transformers.patch` を当てて作る（[ADR 0201](adr/0201-add-haskell-monad-transformers.md)）。
`scripts/import-transformers.sh` がファイルを作り、`--check` を付けると、作り直した結果がリポジトリーのファイルと同じかを確かめる。
関数の結果は元のパッケージと同じで、`Lazy` のモジュールは結果の組を先に求めず、`Strict` のモジュールは束縛のたびに求める。

元のパッケージとの違いは次のとおりである。

- `MonadTrans` は、上位の制約 `forall m. Monad m => Monad (t m)` を持たない。`MonadTrans t` と `Monad m` だけから `Monad (t m)` を得るプログラムは、型の誤りになる。
- `MonadFix`、`MonadZip`、`Bifoldable`、`Bitraversable`、`Data.Functor.Classes` のクラスのインスタンスは無い。変換子、`Backwards`、`Lift`、`Reverse` の `Eq`、`Ord`、`Show`、`Read` と、`Constant` の `Show` と `Read` も、`Data.Functor.Classes` を使うので無い。
- `ReaderT` の `Contravariant` のインスタンスは無い。
- `Generic` と `Data` のインスタンスは無い。

GHC 9.10.3 の base が公開する型のインスタンスの一覧は、`languages/haskell/tests/data/base-instances.tsv` にある（[ADR 0214](adr/0214-add-the-remaining-base-instances-and-ghc-clock.md)）。
一行に、クラス、インスタンスの宣言、mimoid での扱いを、タブで区切って書く。

| 扱い | 意味 |
| --- | --- |
| `have` | mimoid にあり、GHC と同じ前提の制約で使える |
| `pending <ADR の番号>` | その ADR が足す |
| `excluded <理由>` | 足さない |

`have` の行は、どれも試験でコンパイルする。
一覧は、`scripts/list-base-instances.py` が GHC から作り、既にある行の扱いを残す。
新しい行の扱いは空で、書くまで試験が失敗する。

また、Haskell 下ろしおよび MCOR 最適化では、`INLINE` / `INLINABLE` / `NOINLINE` プラグマと `GHC.Exts.inline` の伝達、非ボックス化型・純粋スカラー `PrimOp`・正格注釈に対する `LetThunk` 回避（[ADR 0124](adr/0124-haskell-inline-pragma-and-strict-let.md)）、`State# s` 幽霊トークン消去と `UnboxedTuples` / `UnboxedSums` の非ボックス化・ケース融合（[ADR 0125](adr/0125-unboxed-tuples-sums-and-state-token-elimination.md)）、`State#` を除いた欄が一つで、それが持ち上げられた型か同じ種類の組である非ボックスの組を、セルに入れず、中身を求めずに返すこと（[ADR 0292](adr/0292-return-single-results-unevaluated.md)）、`Pat::Con` のスクルティニ強制と非リフトフィールドのサンク化抑止（[ADR 0130](adr/0130-force-unboxed-tuple-sum-scrutinees.md)）、公開 FFI エントリ戻り値の自動強制および `Let`-wrapped `NewtypeClosure` 循環クロージャの非循環化（[ADR 0131](adr/0131-auto-force-ffi-return-and-reclaim-remaining-parser-heap.md)）、`deriving` 展開の再パースへの外部パーサコールバック伝播（[ADR 0134](adr/0134-pass-parser-callback-in-hs-derive.md)）、`peg-hs` 向け標準ライブラリ拡充（`Data.ByteString.Char8`、`Data.Sequence`、`Text.Read`、`Numeric.Natural`、`Data.Graph`、`Data.Map`、`System.FilePath`、`Data.Array`、`Data.Array.Byte`、`Data.Text.IO`、[ADR 0135](adr/0135-expand-hs-base-library-for-peg-hs.md)）、`peg-grammar` 向け `System.Directory`（`doesFileExist`、`pathIsSymbolicLink`）・`System.IO.Error`（`IOError`、`IOErrorType`、`isPermissionError`、`isDoesNotExistError`、`mkIOError`、`ioError`）・`Control.Exception` 拡張（`IOException`、`IOErrorType`、`try`）およびオンデマンド `golem_host` ホストエフェクト（[ADR 0137](adr/0137-system-directory-and-io-error-for-peg-grammar.md)）、`GHC.IO`・`Foreign.*`・`Addr#` / `ByteArray#` による `Peg.Runtime.Cbor.Direct` 対応（[ADR 0132](adr/0132-support-ghc-io-and-cbor-direct-for-parser-speedup.md)）、および `readWord32Array#`・`writeWord32Array#`・`copyMutableByteArray#`・`setByteArray#` のネイティブ `PrimOp`（`BytesGetU32`、`BytesSetU32`、`BytesCopy`、`BytesFill`）（[ADR 0128](adr/0128-native-word32-array-and-bulk-copy-primops.md)）を備える。
さらに、`Haskell.hpeg` と `mimoid-hs` は `PatternGuards`（カンマ区切り複数ガード、`pat <- expr`、`let` ガード）、`PatternSynonyms`（型注釈、単方向 `<-`、暗黙双方向 `=`、明示双方向 `<- ... where ...`、レコード形式 `{...}`、およびクロスモジュール公開）、ならびに `ViewPatterns`（`(expr -> pat)`、単独およびタプル内）に対応する（[ADR 0136](adr/0136-haskell-pattern-guards-pattern-synonyms-and-view-patterns.md)）。
パターンシノニムの名前には、`:<|` のような演算子も使える（[ADR 0199](adr/0199-complete-haskell-containers.md)）。
注釈は `pattern (:<|) :: …`、定義は `pattern x :<| xs <- …` か `pattern (:<|) x xs <- …`、逆向きの定義は `where` の中の `x :<| xs = …` と書く。文字の名前も、バッククォートで挟めば中置で定義できる。
公開と import の一覧には、`pattern (:<|)` か、型に付けて `Seq (.., (:<|))` と書く。優先順位は、`infixr` などの宣言に従う。
ビューパターンは、リストの要素、レコードのフィールドの `=` の右、非ボックスの組と和の要素、別のビューパターンの `->` の右では、括弧なしでも書ける（[ADR 0288](adr/0288-scope-view-patterns-in-bindings.md)）。
ラムダの引数、`case` の選択肢、`<-` の左には、括弧が要る。
ビューパターンの式では、一緒に照合するパターンのうち、左に書いたものが束縛した変数を使える。
関数やラムダの左の引数、同じ組やリストや構築子の左のパターン、先に書いたレコードのフィールドが、これに当たる。
同じ名前が外側にもあれば、左のパターンの変数を選ぶ。
右に書いたパターンの変数は使えない。
レコードのパターンのフィールドは、宣言の順でなく、パターンに書いた順に照合する（[ADR 0183](adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)）。
`let`、`where`、トップレベルのパターンの束縛では、ビューパターンの式の名前を、同じパターンの左の変数、その束縛の組の外側の名前の順に探す（[ADR 0288](adr/0288-scope-view-patterns-in-bindings.md)）。
束縛の組は、一つの `let` か `where`、または一つのモジュールのトップレベルの、束縛の全体である。
組の中のほかの関数と変数は見えず、外側に同じ名前が無ければ誤りになる。
トップレベルの外側は、取り込んだ名前と、同じモジュールのクラスのメソッド、構築子、フィールドで、同じモジュールの関数と変数は `Main.f` と修飾しても見えない。
関数の束縛の引数に書いたビューパターンの式からは、組の中の名前が見える。
また、`peg-hs` 向けの純粋標準ライブラリシンボル計 47 エントリを備える（[ADR 0139](adr/0139-peg-hs-pure-stdlib-symbols.md)）。`Data.Text` は 26 関数（`all`、`any`、`breakOn`、`breakOnEnd`、`cons`、`count`、`drop`、`dropEnd`、`dropWhile`、`dropWhileEnd`、`filter`、`foldr`、`head`、`lines`、`span`、`split`、`splitAt`、`stripEnd`、`stripPrefix`、`stripStart`、`stripSuffix`、`take`、`takeWhile`、`takeWhileEnd`、`unwords`、`words`）を公開する。スライス操作は UTF-8 文字境界を保ち、`head` の空入力と `breakOn`・`breakOnEnd`・`count` の空検索語は実行時エラーで停止する。`Data.Map.Strict` は `Data.Map.Internal` の 8 関数（`elems`、`fromList`、`keys`、`map`、`member`、`null`、`toAscList`、`toList`）を再エクスポートし、新規 5 関数（`filter`、`fromListWith`、`fromSet`、`keysSet`、`mapWithKey`）を公開する。`Data.Map.Internal` の `map`・`mapWithKey`・`fromListWith`・`fromSet` は値を `prim'seq` で正格化し、`fromListWith` は `f new old` の順で結合する。加えて、`Data.Set` は `disjoint`、`Data.Char` は `isAsciiUpper`、`Data.List` は `inits` と `mapAccumL`、`Data.ByteString` は純粋 4 関数（`breakSubstring`、`isPrefixOf`、`null`、`splitAt`）を公開する。
また、`mimoid-hs` は埋め込み `BASE_LIBRARY` 内のモジュールとその推移的インポートを `is_lib: true` でコンパイルする `compile_base_library_module_with_parser_and_options` を公開する一方、ユーザーソース向け API は引き続き `is_lib: false` と `prim'*` 予約保護を維持する（[ADR 0140](adr/0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)）。
加えて、`mimoid-hs` のトップレベル値（関数、パターン束縛、双方向パターンシノニム構築子、およびレコードフィールドセレクタ）の内部コアシンボルは、`is_lib`・公開可否・`main` にかかわらず常に `<mod_sym>__<raw>` に修飾される。`exports` が空のときは `apply_exports` が `ValKind::Fn.sym` 一致で各モジュールの型シグネチャを引き当て、`exports` が明示されたときだけ非修飾の公開ラッパをエントリモジュール優先・次いで全モジュール中一意の順で生成する（[ADR 0156](adr/0156-qualify-exported-haskell-fn-symbols.md)）。基本ライブラリの `prim'` で始まる関数は、基本ライブラリの外から名前で参照できないので、公開の関数にしない。最適化は、その引数の型を呼び出しから求める（[ADR 0181](adr/0181-match-ghc-floating-point-functions.md)）。
`mimoid-hs` は、`main` を持つか export を指定したプログラムでは、基本ライブラリの本体のうち、起点から届くものだけを型推論して下ろす（[ADR 0283](adr/0283-infer-and-lower-only-used-library-bodies.md)）。
後で処理する本体は、シグネチャのある関数、クラスの既定のメソッド、インスタンスのメソッドである。
起点は、利用者のモジュールの関数、export の名前が指す関数、実行時の補助の関数である。
`keep_all_instances` が `true` なら、全てのインスタンスの辞書を足す。

処理の順は次のとおりである。

1. `infer_module` が、基本ライブラリのモジュールの型、クラス、インスタンスの頭部と上位のクラスの証拠、パターンシノニム、シグネチャの無い束縛を型推論し、本体が使う名前と、その時点で見えるインスタンスを `ModuleEnv` に残す。
2. 利用者のモジュールは、使わない関数も含めて、全ての本体を型推論する。
3. 下ろしは、基本ライブラリの関数の正格な引数と、値がサンクにならない戻り値を、シグネチャと左辺から先に記録し、利用者のモジュールを下ろす。
4. `lower_used` が、下ろした式に現れた関数の名前を、見つけた順に調べる。後で処理する本体を指していれば、`ModuleEnv` で型推論して下ろし、その式の名前も調べる。辞書の関数と、シグネチャの無い関数も、名前が現れたときに下ろす。

`ModuleEnv` のインスタンスは、そのモジュールの型推論を終えた時点のものなので、利用者のモジュールが重なるインスタンスを足しても、基本ライブラリの本体が使う辞書は変わらない。
使わない本体の型の誤りは、利用者のコンパイルでは報告しない。
代わりに、`adr0283_i2_every_library_body_compiles` が、全てのモジュールの全ての本体を型推論して下ろす。

`mimoid-hs` は、基本ライブラリのモジュールを下ろす間に `Out::funcs` に足した関数（トップレベルの関数、インスタンスのメソッド、辞書の関数、部分適用の関数、およびラムダの関数）を基本ライブラリの関数として記録し、`apply_exports` と任意のホストエフェクトの処理の後に、到達しないものを `drop_unreachable_lib_funcs` で `FrontendCoreModule::funcs` から落とす。除去は、`mimoid_entry` を持つか export を指定したプログラムだけで行い、`mimoid_entry` が無く export も空のライブラリのビルドでは関数を落とさない。起点は、`mimoid_entry`、export を指定したときの `is_pub == true` の関数、および基本ライブラリの関数でないすべての関数（利用者のモジュールの関数とそのラムダと部分適用の関数、`_hs_*` の関数、`apply_exports` の包み関数と `<名前>__inner` の関数）の和集合であり、`HaskellCompileOptions::keep_all_instances` が `true` のときは全てのインスタンスの辞書の関数も起点に加わる（[ADR 0240](adr/0240-keep-haskell-instance-dictionaries-on-request.md)）。起点からは、`App`、`Closure`、および `Var` の参照をたどる。残る関数の参照はすべて出力の関数を指すので、`optimize == false` でも下ろせる。到達する基本ライブラリの関数は公開関数のまま残るので、Wasm の export は、到達する基本ライブラリの関数と利用者の関数だけになる（[ADR 0178](adr/0178-drop-unreachable-haskell-base-library-functions.md)）。
また、深いサンク強制連鎖と文字列連結のスタック消費削減のため、シングルスレッド（`!is_mt`）Wasm の `build_rt_force` は `pending_head` 反復ループ（例外・メータリングエラー時は恒等サンク関数で親サンクを `UNFORCED` へ巻き戻す）を用い、`simplify_core` は非自己再帰の `Force(LetThunk { name, value, body: Var(name) })` を `Force(value)` へ簡約し、Haskell 下ろしは飽和した `Prelude.seq` 呼び出しを `let_strict(t, force(a), b)` へ直接降下する。あわせて、`Data.Text.Internal` の `concatTexts`・`unlinesTexts`・`intercalateTexts`、`Data.Text.length`、および `Prelude.lengthFrom` はトップレベルの正格末尾再帰ヘルパーと `prim'seq` により `O(1)` スタックで動作する（[ADR 0157](adr/0157-reduce-deep-thunk-force-stack-depth.md)）。
さらに、mSSA の下ろしは、入口のブロックが純粋な前置きに続いて、自身の捕捉から読んだ値（`Copy` を挟むものを含む）への `Force(child)` を持つ非公開のサンク関数を、`SsaInst::ThunkYield` で `child` の強制を `yield` する初期関数と、強制した値を受け取って残りを計算する継続関数に分ける。シングルスレッドの Wasm の `build_rt_force_iter_cont` とネイティブの `__mimoid_force` は、`yield` を受けると親サンクと継続関数を明示的な継続スタック（`4096` バイトのチャンクに `168` フレーム）へ積んで `child` を評価し、`Add(Force(acc), 1)` のような先頭の `Force` を持つ深いサンク連鎖をコールスタックの深さに依存せずに評価する。先頭で定数を `Force` するサンクは分けない。前置きで作った箱は、`yield` の直後に解放されるためである。エラーのときは継続スタックを呼び出し開始時の深さまで戻し、積んだサンクを `UNFORCED` に戻す。ネイティブは空になったチャンクを一つだけ残して次に使い、二つ目からは OS に返す。残したチャンクは `__mimoid_reset_heap` が返す。マルチスレッドでは `ThunkYield` は `child` を直接強制して継続関数を呼ぶ（[ADR 0160](adr/0160-iterative-non-tail-force-continuation-stack.md)、[ADR 0176](adr/0176-split-thunks-only-on-captured-children.md)、[ADR 0222](adr/0222-allocate-large-blocks-from-spans.md)）。

ネイティブの実行は、生成するコードの本体を変えずに、大きなスタックの上で動く（[ADR 0182](adr/0182-run-haskell-on-large-stacks.md)）。`CompileOptions::run_stack_bytes` は実行用のスタックの大きさで、既定値は公開の定数 `DEFAULT_RUN_STACK_BYTES`（`1 << 30`、1 GiB）である。`0` はスタックを切り替えないことを表し、`0` でない値は 2 MiB 以上で 64 KiB の倍数でなければならず、ほかの値はコンパイルのエラー（`CompileErrorKind::Validation`）になる。切り替えるのは `Aarch64AppleDarwin`、`Aarch64UnknownLinuxGnu`、`X86_64UnknownLinuxGnu`、`X86_64UnknownLinuxMusl` の出力であり、Wasm の三つの対象と Windows の二つの対象の出力は `run_stack_bytes` によらず同じバイト列になる。

切り替えの関数は、スレッドごとの予約の下端 `base` と、予約したスタックの上で動いている切り替えの関数の入れ子の数 `nest` を持つ。`nest` が `0` でなければ、`nest` を増やして切り替えずに本体を呼ぶため、ホストの関数から公開の関数へ再入した呼び出しは、最も外側の呼び出しのスタックの上で動く。`base` が `0` なら、`run_stack_bytes` の領域を無名の私有の写像として `mmap` で予約し（Linux では `MAP_NORESERVE` を付ける）、下端の 1 MiB（`RUN_STACK_GUARD_BYTES`）を `PROT_NONE` の番兵のページにする。どちらかの `mmap` が失敗したら、呼ばれたスレッドのスタックのまま本体を呼ぶ。予約できたら、スタックポインタを予約の上端に切り替え、整数のレジスタで渡る引数を保ち、スタックで渡る引数（aarch64 では 9 個目から、x86_64 では 7 個目から）を新しいスタックへ写して本体を呼ぶ。本体から戻ると、元のスタックポインタに戻して `nest` を減らし、本体の戻り値を返す。mimoid の公開の関数は、浮動小数点数を含むすべての引数と戻り値を整数のレジスタとスタックで受け渡す（mSSA の `Float64` は binary64 のビット列、Haskell の `Double` と `Float` は `TAG_BOXED_F64` の箱へのポインタ）ため、切り替えの関数は浮動小数点数のレジスタを扱わない。`error`、照合の失敗、計量の上限は公開の関数から普通に戻るため、そのときも `nest` とスタックポインタは呼ぶ前に戻る。予約は、スレッドが終わるか `__mimoid_release_run_stack()` を呼ぶまで残り、2 回目からの呼び出しは予約を使い回す。予約を使い切ると番兵のページに触れてシグナルで終わり、mimoid の診断は出さない。

`EmitKind::Exe` では、実行形式の入口が利用者の入口の関数（`mimoid_entry`、なければ `main`）を切り替えの関数として呼び、状態をデータ領域に置く。`EmitKind::StaticLib`、`SharedLib`、`Obj` では、公開の関数（`is_pub` か名前が `main` の関数）ごとに切り替えの関数を公開の名前の大域のシンボルとして作り、本体を `<公開の名前>__mimoid_rs_body` の局所のシンボルにする。mimoid の中の呼び出しは本体を直接呼ぶ。`__mimoid_drop` などの大域のランタイムの関数は切り替えない。シングルスレッドモードのライブラリは状態をデータ領域に置き、一つの予約を別のスレッドからの順の呼び出しで共有する。マルチスレッドモードのライブラリは、最初の呼び出しで一つのスレッドが `pthread_key_create` を一度だけ呼び、状態を `calloc` した 16 バイトのスレッド固有データに置く。キーの後始末の関数は、スレッドが終わるときにそのスレッドの予約を `munmap` で戻す。このため、マルチスレッドモードのライブラリは `pthread_key_create`、`pthread_getspecific`、`pthread_setspecific`、`calloc`、`free` を取り込む。ライブラリは大域の関数 `__mimoid_release_run_stack()` を持ち、この関数は呼んだスレッドの `nest` が `0` で予約があればそれを `munmap` で戻し、予約したスタックの上から呼ばれたときは何もしない。`compile_to_host_native_exe` は既定の `run_stack_bytes` で C のシムを作り、`compile_to_host_native_exe_with_options` は与えたオプションで作る。

Wasm の実行は、既定ではホストのスタックを使う。
シングルスレッドの Wasm では、`CompileOptions::wasm_stack` を `WasmStackMode::Heap` にするか、`languages/` の言語の実行ファイルに `--wasm-stack heap` を付けると、深くなった評価のフレームをヒープに移して続ける（[ADR 0301](adr/0301-suspend-deep-wasm-evaluation-to-the-heap.md)）。
スタックを大きくできないブラウザのように、小さなスタックのホストで動かすための形である。
ネイティブとマルチスレッドの出力に指定すると、`--wasm-stack heap needs a single-threaded Wasm target (ADR 0301)` の誤りになる。
既定の `WasmStackMode::Host`（`--wasm-stack host`）の出力は、この仕組みが無いときと同じバイト列である。

`Heap` で深さがスタックに制限されなくなるのは、サンクの連なり、クロージャの呼び出しの重なり、関数の再帰である。
ホストの関数を挟んで重なる呼び出しの深さは、ホストのスタックに制限されたままである。
モジュールは `Host` に無い取り込みを持たず、公開の関数は同期で値を返す。
Wasm は `Host` より大きくなり、深くならないプログラムも、入口と呼び出しの後の確かめを行う。

`Heap` の変換は、組み立て終えたモジュールを読み、書き換える（`crates/mimoid-wasm/src/wasm/suspend.rs`）。
表を通して呼ぶ関数、呼び出しの輪に入る関数、それらを直に呼ぶ関数を、中断できる関数とする。
実行時の関数も同じ決まりで選ぶ。
中断できる関数を末尾でない形で呼ぶたびに、待っている呼び出しの数を 1 増やし、戻ると 1 減らす。
この数が 30 に届くと、呼ばれた関数は引数をヒープのフレームに控えて戻り、待っていた関数も、続けた後に使う局所変数を控えて順に戻る。
公開の関数は、フレームが無くなるまで、いちばん内側から一つずつ続け、最後の結果を返す。
上限の 30 は、いちばん小さい WebKit の Web Worker のスタックで決めた。
60 個の局所変数を持つ関数の再帰は、上限 100 ではあふれ、75 では動いた。
局所変数がさらに多い関数が続くと、30 段に届く前にあふれるおそれが残る。
ホストの関数から呼び直された公開の関数は、自分の呼び出しで出来たフレームだけを続ける。

フレームは mimoid の割り当てで取り、`__mimoid_heap_in_use` とヒープの上限に数え、続けたところで解放する。
計量の段の数と深さには数えない。
制限の失敗かトラップで止まると、フレームが残る。
`__mimoid_reset_heap` は、残ったフレームの連なりと、待っている呼び出しの数を始めの値に戻す。
`Heap` では、関数の外に出ないセル（[ADR 0092](adr/0092-mssa-perceus-uniqueness-and-local-alloc.md)）も普通のセルとしてヒープに置く。

Windows のネイティブと Wasm では、mimoid はスタックを切り替えず、ホストがスタックを大きくする。ホストごとに要る設定は次のとおりである。

| ホスト | 要る設定 |
| --- | --- |
| emet のネイティブ（Darwin と Linux） | 無い。mimoid が公開の関数で切り替える |
| emet のネイティブ（Windows） | mimoid の公開の関数を、`run_stack_bytes` 以上のスタックのスレッドから呼ぶ |
| Aleph のネイティブ | emet を子のプロセスとして動かすため、emet の行に従う |
| Aleph の webview（Tauri の Web Worker） | スタックを大きくする API が無く、ホストの既定のスタックの上限が残る |
| Node.js | `worker_threads` の `Worker` の中で動かし、`resourceLimits.stackSizeMb` を `1024` にする。メインスレッドの `--stack-size` は使わない |
| wasmtime の埋め込み | `Config::max_wasm_stack` を `1 << 30` にし、Wasm を呼ぶスレッドのスタックを `max_wasm_stack` に 8 MiB を足した大きさ以上にする（非同期の実行では `async_stack_size` を同じだけにする） |
| ブラウザ | スタックを大きくする API が無く、ホストの既定のスタックの上限が残る |

大きなスタックを取れないホストでは、生成したコードのスタックの使い方で上限が決まる。基本ライブラリの `elem`、`notElem`、`any`、`all`、`and`、`or`、リストの `==`、`concat`、`concatMap`、リスト内包表記は、飛ばす要素の数によらず決まった大きさのスタックで動く。Chrome の Web Worker では `foldr` が深さ `520`、`foldl` が `678` まで通る。スタックが溢れると、V8 では公開の関数の呼び出しから `RangeError: Maximum call stack size exceeded` が投げられ、wasmtime では `call stack exhausted` のトラップになる。溢れたインスタンスは続けて使えると定めず、ホストは捨てて作り直す。mimoid の診断として報告したいホストは、計量を有効にし、`default_depth_limit` をホストのスタックに収まる深さより小さく決めると、スタックが溢れる前に `ERR_DEPTH_LIMIT` で止まり、`__mimoid_last_error()` が `2` を返す。Haskell の E2E テストの実行器は、既定のスタックの確かめのために Wasm を Node.js のメインスレッドで動かし続け、`run_wasm_in_worker` で `stackSizeMb` が `1024` の `Worker` の中でも動かせる。`Worker` の中の例外は、メッセージを標準エラーに書き、終了コード `1` で終える。

次の場では、一般のコードの深い再帰が動かない。

| 場 | 動かない範囲 | 動かすのに要るもの |
| --- | --- | --- |
| ブラウザと Aleph の webview の Wasm | Chrome の Web Worker で `foldr` の深さ 520 を超えるもの | 大きさを決められる Wasm のスタック切り替えか、伸びるスタックが既定で使えるようになること、または `Force` を分割して継続をヒープに置く変換 |
| Node.js と wasmtime で、ホストが表の設定をしないとき | 既定のスタックで溢れる深さ | ホストの設定（上の表） |
| Windows のネイティブ | ホストのスレッドのスタックで溢れる深さ | Windows での切り替えの実装と、Windows で実行形式を動かす CI のテスト |
| 予約の大きさを超える深さ | `run_stack_bytes` を使い切る深さ | `run_stack_bytes` を大きくすること。診断を出すにはシグナルのハンドラー |
| シングルスレッドモードを、複数のスレッドから同時に呼ぶホスト | すべての深さ。同時に呼んだ二つ目のスレッドは文面を書いて `abort` で止まる（「マルチスレッド並行ランタイム」の節、[ADR 0194](adr/0194-stop-concurrent-calls-into-single-thread-libraries.md)） | マルチスレッドモードを使うこと |
| 予約したスタックの上で動くホストのコールバックが、自分のスタックの範囲を前提にするとき | スレッドのスタックの範囲を調べる実行環境 | コールバックを元のスタックに戻して呼ぶ仕組み |

循環したサンクは、フロントエンドが渡した出自とともに報告する。`FrontendCoreModule.origins`（`RuntimeOrigin { cyclic_message }` の表）と `CycleMode::BlackholeAt(OriginId)` は最適化と mSSA への下ろしを通して残り、`BlackholeAt` は `Blackhole` と同じ命令を生成したうえで、持ち上げたサンク関数の出自を `SsaProgram.thunk_origins` に記録する。バイナリ形式は表または `BlackholeAt` があるときだけ版 2 とフラグ `MCORE_BIN_FLAG_ORIGINS_V2`（`0x0100`）を立て、それ以外は従来のバイト列を保つ。ネイティブと Wasm の `force` は循環を検出すると、計量と `TrapMode` によらず `__mimoid_cyclic_report`（Wasm は `$rt_cyclic_report`）を呼び、エラー `3` と出自を記録する。出自は、循環したセルの番地を CAF セルの番地と比べ、一致しなければセルの `+16` をサンク関数の識別子（ネイティブはアドレス、Wasm は関数の表の添字）と比べる並びをコードに出して引き、データ領域に表を置かない。ネイティブと wasm32-wasip1 の実行形式は、出自の文面（無いときは `mimoid: runtime error 3: cyclic thunk\n`）を標準エラー出力に一度書いて終了コード `70`（`EX_SOFTWARE`）で終わる。ライブラリの出力は `__mimoid_last_error_origin()`（出自が無いときと `__mimoid_reset_heap`・`__mimoid_set_limits` の後は `-1`）を公開し（ネイティブは内部に「出自 + 1」を持ち、`0` を出自なしとする）、Wasm は計量が無くても `__mimoid_last_error` を公開する。モジュールの静的リンクは同じ文面の出自を一つにまとめ、`BlackholeAt` の番号を付け替える（[ADR 0161](adr/0161-report-cyclic-thunk-with-frontend-origin.md)、[ADR 0168](adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md)）。
`FrontendCoreModule.cafs`（`CafDecl { func, origin }`）に挙げたトップレベルの 0 引数関数は CAF として、実行（ライブラリでは `__mimoid_reset_heap` の間）ごとに高々一度だけ評価する。検証は、引数を持つもの、本体の純粋さが `MutOrHostEffect` のもの（宣言が `ReadOnlyEffect` の外部の効果の呼び出しと `Throw` は許す）、存在しないもの、重複、範囲の外の出自を拒み、バイナリ形式はフラグ `MCORE_BIN_FLAG_CAFS_V2`（`0x0200`）の後ろに表を書く。mSSA は CAF ごとに `__mimoid_caf_<func>` の入口関数（サンク関数の ABI、`InlineHint::Never`）を作り、CAF 自身の入口のほかからの参照を `SsaInst::CafRef` と `Force` に下ろす。CAF への参照は非末尾再帰の CPS 変換の呼び出しグラフに数えない。セルは参照カウントが `i32::MAX` の不滅のサンクセル（32 バイト）で、`+12` の `result_traced` は `func` の型によらず `1` とする。単一スレッドの Wasm はセルを初期値つきの静的データに置く。ネイティブは `.data` のゼロのセルを、マルチスレッドの Wasm は能動的なデータセグメントの外（マルチスレッドの管理の領域の後ろでヒープの前）のゼロのセルを、最初の参照で初期化する（マルチスレッドでは `+0` の比較交換で初期化する者を一人に決め、タグを最後に原子的に公開し、ほかのスレッドはタグが立つまで待つ）。そのため、一つの共有メモリに後からインスタンスを作っても評価済みのセルは書き直されない。`__mimoid_reset_heap` は全てのセルを初期状態（単一スレッドの Wasm は初期値、そのほかはゼロ）に戻し、評価が例外で終わったセルは `UNFORCED` に戻って次の参照で評価し直す。評価中の CAF を同じスレッドが再び強制すると、`CafDecl.origin` を出自として報告する（[ADR 0162](adr/0162-caf-global-thunk-cells.md)、[ADR 0168](adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md)）。
mSSA への下ろしは、最適化と刈り込みの後の `BuiltinCall` の名前と引数の数の組が `BACKEND_BUILTINS`（`List.length`/1、`List.reverse`/1、`List.range`/2、`List.isEmpty`/1、`String.length`/1、`__match_fail`/0、`__assume_fail`/0、`__numeric_overflow`/0、`__division_by_zero`/0、`__integer_out_of_range`/0、`__fixed_width_overflow`/0、`__invalid_char`/0、`__unsupported`/0、`__reinterpret`/1）に無ければ、`unknown builtin '<名前>' with <引数の数> argument(s)` の `CompileErrorKind::Lowering` で失敗する。最適化が無効なとき（計量が `Exact` のときを含む）は刈り込みが無いので、到達しない関数の中の呼び出しも拒む。三つのコード生成は、表に無い組の `SsaInst::Builtin` を定数にせず、`backend has no lowering for builtin '<名前>' with <引数の数> argument(s)` の `CompileErrorKind::Backend` で失敗する。`__match_fail` と `__assume_fail` は、純粋さの推論で割り算と同じ `PartialPure` とし、mSSA で種類を持つ終端 `SsaTerm::RuntimeFail { code: MatchFail | AssumeFail }` に下ろす。数の失敗の四つの組み込みと `__invalid_char` も同じ形で下ろす（「数の計算と失敗」の節）。`__unsupported` は、終端は同じだが、純粋さは `Throw` と同じ `MutOrHostEffect` とする。`RuntimeFail` はエラーの値 `7`（`8`）を `DATA_OFF_ERR`（Wasm は `$error` の大域変数）に書き、ネイティブと wasm32-wasip1 の実行形式では、`TrapMode` と計量によらず、`mimoid: runtime error 7: match failure\n`（`mimoid: runtime error 8: assumption failed\n`）を標準エラー出力に一度書いて終了コード `70` で終わる（ネイティブは `__mimoid_runtime_fail`、Wasm は `fd_write(2, …)` と `proc_exit(70)` を呼ぶランタイムの関数）。ほかの出力では、計量が有効で `TrapMode::StructuredError` のネイティブは `0` を返して `__mimoid_last_error()` が `7`（`8`）を返し、それ以外（Wasm の全ての設定を含む）は `SsaTerm::Trap` と同じ命令で止まる。Emet の PoC のフロントエンドは、`emet_builtins` に載る名前の呼び出しのうち組が `BACKEND_BUILTINS` に無いものを `CoreExpr::IntLit(0)` に下ろす（[ADR 0163](adr/0163-reject-unknown-builtins-and-abort-on-match-failure.md)）。
ネイティブ単独実行（`EmitKind::Exe`）では、`SsaInst::HostCall` を含み `HostDispatchMode::ContextTable` の場合に `emit_exe_entry` が `__mimoid_standalone_host_dispatch` を登録するため、C シム（`shim.c`）なしで `rt_putstr`、`rt_does_file_exist`、`rt_path_is_symlink`、`rt_file_size`、`rt_read_file_into`、`rt_hget_some_into`、`rt_hput_bytes` を実行できる（Linux AArch64 / x86_64 は直接システムコール、Darwin AArch64 は既存の `libSystem.B.dylib` から `_write`・`_read`・`_open`・`_close`・`_stat`・`_lstat`・`___error` を直接インポート、Windows x86_64 は非対応スタブで `0` / `-3` を返却し、未知の `op_id` は `*out_err = 1` を設定して `NATIVE_ERR_HOST_EFFECT` で停止する、[ADR 0140](adr/0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)）。`rt_hopen` など「Haskell の入出力」の節の残りのホスト効果と、`rt_thread_fork`、`rt_thread_delay`、「Haskell の子プロセス」の節と「Haskell のディレクトリ」の節のホスト効果に届くプログラムは、ビルドの誤りにし、文面に使えない関数の名前を入れる（[ADR 0196](adr/0196-write-haskell-handles-to-their-own-files.md)）。
例外を捕まえないまま `main` から戻ると、mimoid が作る入口はエラー `9`（`UncaughtException`）を記録し、`main` の値を標準出力に書かずに終わる。macOS と Linux の実行形式（`EmitKind::Auto` と `Exe`）と wasm32-wasip1 の実行形式は、`mimoid: runtime error 9: uncaught exception\n` を標準エラー出力に一度書いて終了コード `70`（`EX_SOFTWARE`）で終わる。Windows の実行形式は、文面を書かずに終了コード `70` で終わる。wasm32-wasip2 は `unreachable` で止まり、wasm32-unknown-unknown の実行形式と `Obj` には報告の処理を入れない（[ADR 0167](adr/0167-report-uncaught-exceptions.md)）。

実行形式の入口は、引数の無い `mimoid_entry` があればそれを、無ければ引数の無い `main` を一度だけ呼ぶ。`mimoid_entry` の値は書かず、終了コードにする。wasm32-wasip2 の `run` は、この値が `0` でなければ失敗を返す。`main` の値は標準出力に書く。`mimoid_entry` は 6 言語のフロントエンドが作る（[ADR 0196](adr/0196-write-haskell-handles-to-their-own-files.md)）。

6 言語のフロントエンドの CLI が作るネイティブの実行形式には、`mimoid_entry` が要る。
無ければ、`no entry point: the first source file has no main function` の誤りになる。
OCaml のプログラムは、最上位の束縛を順に実行するので、入口をいつも持つ（[ADR 0285](adr/0285-run-ocaml-top-level-bindings-once.md)）。
F# のプログラムも、入口をいつも持つ（[ADR 0325](adr/0325-run-fsharp-top-level-expressions-in-order.md)）。
ライブラリと Wasm には、入口が無くてもよい（[ADR 0284](adr/0284-start-executables-only-at-an-entry-point.md)）。

Scala 3 では、最初に渡したソースの次の関数が入口の候補になる。

| 候補 | 置き場所 |
| --- | --- |
| `@main`（`@scala.main` も同じ）の付いた関数 | パッケージの直下か、`object` の中 |
| 引数を一つ以上持つ `main` | パッケージの直下か、`object` の中 |
| 引数の無い `main` | `object` の中 |

候補が一つなら、それを呼ぶ `mimoid_entry` を作る。
候補が二つ以上なら、`several main functions: a, B.main` のように、候補の名前をソースの順に並べた誤りになる。
`@main` の関数が引数を持つと、``unsupported: the @main function `run` has parameters`` の誤りになる。
`@main` の関数の戻り値は捨て、終了コードは `0` にする。`main(args)` には仮の値を渡す。

C のソースも C の引数も使わない実行形式は、`mimoid_entry` のほかの関数を C に公開しない。
このため、ソースの関数の名前が `malloc` のような C の関数と重なっても、C の関数は置き換わらない。
パッケージやモジュールに属さない `main` の記号は、C の `main` と重ならないように `_0main` にする。
C を使う Haskell の実行形式は、C から呼ばれる関数があるので、今までどおり公開する。

`CompileOptions::rt_host_effects` は、`rt_` で始まるホスト効果を wasm32-wasip1 の実行形式で誰が渡すかを決める。ほかの出力では効かない。

| 値 | 動作 |
| --- | --- |
| `Import`（既定） | `golem_host` から読み込む |
| `Wasi` | モジュールの中の関数に置き換える。`rt_putstr` と `rt_hput_bytes` は `fd_write` で書き、`rt_hget_some_into` は `fd_read` で読む。`rt_hwait` は `poll_oneoff` と `fd_read`、`rt_arg_into` は `args_get`、`rt_env_into` は `environ_get`、`rt_thread_delay` は `poll_oneoff` を使う。`rt_hclose`、`rt_hcheck`、`rt_handle_encoding`、`rt_handle_set_encoding` は、線形メモリの表だけを変える。ファイルを開く、調べる、読むものは `-3` を返す。使わない WASI の関数は読み込まない |

`mimoid-hs` は、`--target wasm32-wasip1 --emit exe` のときだけ `Wasi` を使う。そのため、この実行形式は WASI の実行環境だけで動く（[ADR 0196](adr/0196-write-haskell-handles-to-their-own-files.md)）。

ライブラリ（`StaticLib`、`SharedLib`、Wasm のライブラリ）の公開関数は、例外で抜けたことをホストに知らせ、印を次の呼び出しへ持ち越さない。例外を投げうるプログラムでは、公開関数の大域のシンボルに包みを置き、本体は内部の名前にする。[ADR 0182](adr/0182-run-haskell-on-large-stacks.md) の切り替えの関数がある出力ではそれを包みとし、ほかの出力（Wasm、Windows のネイティブ、`run_stack_bytes` が 0 のもの）では同じ形の包みを作る。包みは本体の前後で呼び出しの深さ（ネイティブはデータ領域の `DATA_OFF_LIB_CALL_DEPTH`、マルチスレッドの出力では原子的に増減する。Wasm は大域変数 `$lib_call_depth`）を数え、いちばん外側の呼び出しから戻るときに例外の印が立っていれば、例外の値を `__mimoid_drop` で解放して印を消し、エラーの値が 0 なら `9`（`UncaughtException`）を書き、`0` を返す。先に起きた制限の失敗などのエラーの値は残す。ホストの関数から呼んだ内側の呼び出しは印を消さず、外側の呼び出しが例外として抜ける。ホストは公開関数の値を使う前に `__mimoid_last_error()` を読み、`9` なら値を使わない。エラーの値は、制限の失敗と同じく `__mimoid_reset_heap` か `__mimoid_set_limits` を呼ぶまで残る。`__mimoid_reset_heap` は、例外を投げうるプログラムでは例外の印と値も 0 にする（[ADR 0193](adr/0193-report-exceptions-that-leave-library-functions.md)）。

下ろしは推論の結果に従う（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
型クラスは、宣言したモジュールと名前をつないだ、修飾した名前（`Prelude.Eq`、`M.Pretty`）で区別する（[ADR 0180](adr/0180-identify-haskell-classes-by-qualified-name.md)）。
別々のモジュールが宣言した同じ名前のクラスは、別のクラスである。別のモジュールが再公開しても、クラスの名前は変わらない。
制約は、クラスの名前と型の列を持つ（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。クラスの引数の数は、`class N where` の 0 個を含むどの数でもよい。型の数がクラスの引数の数と違う制約とインスタンスはエラーになる。
上位のクラスも、`class C [a] => K a` の `C [a]` のように型を持つ制約である。`K` の辞書は `C [a]` の辞書を持つ。上位のクラスが自分に戻る宣言は `superclass cycle for class 'Main.K'` のエラーになる。
制約は、次の順に解く（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。

1. 型注釈かインスタンスの文脈が仮定する制約と、その上位のクラスに同じ制約があれば、それを使う。内側の仮定を先に使う。インスタンスのメソッドは、そのインスタンス自身も仮定する。
2. 決まっていない型変数を決めれば仮定と同じになりうる制約は、型変数が決まるまで持ち越す。
3. 当てはまるインスタンスを一つ選び、その文脈の制約を解く。

クラスは `class C a b | a -> b` のように関数従属を持てる（[ADR 0210](adr/0210-add-functional-dependencies-and-default-signatures.md)）。従属のどちらの側も空でよい。
解けずに持ち越すか誤りになる制約の、決まっていない型変数は、次の順に従属で決める。上位のクラスの従属も使う。

1. 仮定と、同じ範囲か外側の範囲で持ち越している制約のうち、左の引数が同じもの全てと、右の引数を同じ型にする。
2. 左の引数が制約に当てはまるインスタンス全てと、右の引数を同じ型にする。

同じ型にできなければ、`4:15: type mismatch: Bool vs Int (functional dependency 'a -> b' of class 'Main.C')` のエラーになる。
注釈の固定の型変数は、従属では決めない。従属で型が決まった制約は、1 番目の規則から解き直す。
一般化しない型変数から従属で決まる型変数も、一般化しない。
型注釈、メソッドの型、インスタンスの文脈の型変数が決まるかを調べるときも、文脈の従属をたどる。

従属を持つクラスのインスタンスは、宣言の所で次の二つを調べる。

- 左の引数を同じ型にでき、そのとき右の引数を同じ型にできないインスタンスが見えていれば、`functional dependency 'a -> b' of class 'Main.C' conflicts between instances` のエラーになる。見えるのは、同じモジュールと、直接か間接に import したモジュールのインスタンスである。import したものどうしは比べない。
- 右の引数の型変数が左の引数から決まらなければ、`instance 'Main.C [a] b' does not determine 'b'` のエラーになる。`UndecidableInstances` があれば、インスタンスの文脈の従属をたどって決まるものも認める。

クラスの宣言には、メソッドの既定の本体の型を `default p :: Show a => a -> String` のように書ける（[ADR 0210](adr/0210-add-functional-dependencies-and-default-signatures.md)）。
注釈の型は、文脈を除けば、型変数の名前のほかはメソッドの型と同じでなければならない。注釈には既定の本体が要る。
注釈の先頭の `forall` の型変数は、本体の中の型注釈で使える。既定の型注釈があるときは、メソッドの型の `forall` の型変数は使えない。
既定の本体は、クラスの宣言で一度だけ、注釈の型で検査する。インスタンスが無くても、本体の誤りを報告する。
既定の本体を使うインスタンスは、注釈の文脈の制約を、インスタンスの文脈、そのインスタンス自身、メソッドの文脈から解く。解けなければ、インスタンスの宣言の位置で `no instance for 'Show T' (needed by the default definition of 'p')` のエラーになる。メソッドを自分で定義したインスタンスでは解かない。

インスタンスは、GHC と同じ規則で選ぶ。当てはまるものが二つ以上あるときは、より特殊なものを選ぶ。選べるのは、広いほうに `{-# OVERLAPPABLE #-}` か `{-# OVERLAPS #-}`、特殊なほうに `{-# OVERLAPPING #-}` か `{-# OVERLAPS #-}` があるときである。`{-# INCOHERENT #-}` は `OVERLAPS` の働きも持つ。
一つに決まらなければ `overlapping instances for 'Main.C String': Main.C [a], Main.C String` のエラーになる。今は当てはまらないが、型変数を決めれば当てはまるインスタンスがあるときも、選ばない。`INCOHERENT` のインスタンスは、この邪魔をしない。
`INCOHERENT` のほかでは、インスタンスを宣言する順は結果に影響しない。型変数の名前のほかが同じ頭のインスタンスを二つ宣言すると `duplicate instance` のエラーになる。

解く途中で同じ制約に戻ると、辞書は自分を参照する。型変数を含まない辞書は、実行ごとに一度だけ作る。型変数を含む辞書は、式を評価するたびに作り、解放しない。
次のどれかを超えると、`solving 'Main.C Char' goes deeper than 200` のようなエラーになる。

- インスタンスの文脈をたどる深さ: 200
- 一つの制約の型に現れる型構築子と型変数の数: 20,000
- ソースの一つの制約から生まれる制約の数と、従属で型変数を決めた回数の和: 20,000

利用者のファイルの誤りは、どの段階のものでも、`<ファイル>:<行>:<列>: <文面>` か `<ファイル>: <文面>` の形で、ファイルの名前が頭に一度だけ付く（[ADR 0290](adr/0290-name-the-file-in-haskell-errors.md)）。
拡張の指定の誤りは、行だけを持つ。
`<ファイル>` は、呼び出し側が渡したパスのままである。CLI は、さらに頭に `haskell: ` を付ける。

| 誤り | 付けるファイル |
| --- | --- |
| 構文、拡張、導出、型推論、下ろし | そのモジュールのファイル |
| import に書いた無い名前、無いモジュール | import を書いたファイル |
| import の循環 | 文面が名前を示すモジュールのファイル |
| 同じ名前のモジュール | 後に渡したファイル |

基本ライブラリの中の誤りは、ファイルの名前の代わりに `in the base library module M: ` で始まる。
入口のモジュールが無いなど、ファイルを一つに決められない誤りには、何も付けない。

制約の誤りは、`Main.hs:5:9: no instance for 'Show N' (in 'f')` のように、行と列を持つ（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。
位置は GHC に合わせ、制約を生んだ次の所の先頭を指す。

| 制約を生んだもの | 指す所 |
| --- | --- |
| 変数、演算子、リテラル | その名前か、リテラル |
| 左の演算子のセクション `(x +)` | 括弧の中の先頭 |
| 前置の `-`、`[a ..]` の形の列 | その式 |
| `do` の `Monad` | `let` でない最初の文 |
| インスタンスの上位のクラスと、従属の検査 | `instance` の後の、文脈か頭 |
| クラスの引数でない型変数を持つ従属 | その従属 |
| 導出したインスタンス | `deriving` の中のクラスの名前 |
| 既定の型注釈が要る制約 | `instance` の後の、文脈か頭 |
| 既定の型注釈 | メソッドの名前。本体が無いときは `class` |
| 型から決まらない型変数 | 型注釈、メソッドの宣言、型注釈の無い束縛 |
| 引数の数が違うクラス | そのクラスの名前 |

一つの最上位の束縛の組に誤りが二つ以上あれば、ソースの順で最初のものを報告する。

局所の束縛も、最上位の束縛と同じ規則で一般化する（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。
制約の付いた型になる局所の束縛は、辞書を引数に取る。互いに再帰する束縛は、型注釈が無くても、組の全員が同じ辞書を取る。
型注釈の無い局所の束縛の使用が全て同じ型と同じ辞書なら、その辞書を固定した一つの定義にし、辞書を渡さない。

次の拡張が、一般化する範囲を変える。

- `MonomorphismRestriction`（宣言が無くても有効）: 引数を書かない束縛かパターンの束縛が組にあれば、制約の付いた型変数を一般化しない。`NoMonomorphismRestriction` で外せる。外して一般化した `!p = e` は、GHC と同じく、束縛した所では評価しない。
- `MonoLocalBinds`（`GADTs`、`TypeFamilies`、`TypeFamilyDependencies`、`LinearTypes`、`GHC2024` も有効にする）: 型注釈の無い局所の束縛のうち、決まっていない型を外の変数から受け取るものを一般化しない。その型は、制約があっても既定の型にせず、外側での使用から決める。

型を書かないトップレベルの値の型は、定義したモジュールの中で決まる（[ADR 0267](adr/0267-close-the-types-of-exported-haskell-values.md)）。
使う側のモジュールの使いかたでは変わらない。

型注釈のあるパターンの変数に、制約の付いた型は書けない（`unsupported: 'x' is bound by a pattern and its signature has a class context`）。

モジュール `Main`（`module` の宣言の無いソースを含む）が定義する `main` は、Haskell 2010 の 7 節のとおり `IO t` の型を持つ。モジュールの束縛を全て推論した後で、入口が `main` を `IO t` の型で使うものとして扱う。型注釈の無い `main = pure ()` の `Applicative` は `IO` に決まり、`main = Just ()` は型の誤りになる。
`Main` でないモジュールの `main` は、ほかの名前と同じに扱う。
`Main` が公開する `main` は、`import` したもの（`module Main (main) where import M (main)`、`module Main (M.main)`、`module Main (module M)`）でも、`(main, x) = …` のようにパターンで束縛したものでもよい。
`Main` が自分の `main` を公開の一覧に書かないとき（`module Main (go)`）と、`main` として公開する名前が自分の定義と修飾の無い `import` の両方にあるとき（`module Main (main)` と、`module` の宣言の無いソース）は、GHC と同じく誤りにする。
最上位の `!p = e` も、GHC と同じく誤りにする。

どこからも決まらない型変数は、`default` の宣言の型の列から選ぶ。宣言が無ければ `Integer`、`Double` の順に試し、全ての制約を満たす最初の型にする。
選ぶのは、数のクラスの制約が一つ以上あり、全ての制約が標準のクラスのものであるときだけである。`OverloadedStrings` が有効なら、`IsString` の制約も数のクラスと同じに扱う。
標準のクラスは、GHC 9.10.3 の `GHC.Builtin.Names` の `standardClassKeys` のうち `random` パッケージのものを除いたものである。
それ以外は `ambiguous type variable: cannot choose an instance for 'Main.C, Num'` のようなエラーになる。

`default` の宣言は一つのモジュールに一つだけ書け、`default ()` は既定の型を無くす。導出したインスタンスの本体には、宣言は効かない。数のクラスのインスタンスが無い型は `the default type 'Bool' is not an instance of 'Num'` のエラーになる。
型注釈とクラスのメソッドの制約に、型から決まらない型変数があれば、`ambiguous type variable: the type of 'f' does not decide the types in 'Show a'` の形のエラーになる。インスタンスの文脈に、頭から決まらない型変数があるときも同じである。`AllowAmbiguousTypes` で外せる。

制約、上位のクラス、インスタンスの頭、`deriving` に書いた名前は、型と同じスコープから引く。修飾した名前（`instance M.Pretty Char`）も書ける。
スコープに無い名前は `unknown class 'Pretty'`、型とクラスを合わせて二つ以上に当たる名前は `ambiguous class 'Pretty': M.Pretty, N.Pretty`、型に当たる名前は `'T' is not a class` のエラーになる。
数のリテラル、`do`、範囲の式、文字列のリテラル、数のクラスの既定は、標準ライブラリのクラスを使う。利用者が同じ名前のクラスを宣言しても、意味は変わらない。
エラーのメッセージは、`Prelude` のクラスだけを修飾しない名前で、ほかのクラスを修飾した名前で示す。

構築子は、`data S = forall a. Show a => S a` のように、データ型に無い型変数と制約を持てる（[ADR 0183](adr/0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)）。
`data S where S :: Show a => a -> S` の形も同じ意味で、レコードのフィールドも書ける。
構築子の値は、制約の辞書をフィールドの前に持つ。パターンで分けた範囲では、その辞書で制約を満たす。
構築子の型変数が範囲の外の型に出ると、`the type variable 't5' would escape its scope` のエラーになる。
型にその型変数が現れるフィールドは、パターン、構築、更新には使えるが、関数には使えない。
この構築子を持つ型の `deriving`、この構築子の `newtype`、パターンの束縛、遅延パターン、パターンシノニムは、エラーになる。
`HaskellCtorSig::is_existential` は、この構築子で `true` になる。呼び出し元は、その値を直接に作ることも分けることもしてはならない。

`where` の形の構築子の結果の型は、宣言した型に互いに違う型変数を並べたものに限る。
ほかの型は `constructor I refines the result type to E Int, which needs GADTs; GADTs is not supported (ADR 0183)` のエラーになる。

型シノニムは、書いた順によらず解く。後で定義したシノニムを、右辺に書ける（[ADR 0230](adr/0230-resolve-haskell-type-synonyms-in-any-order.md)）。
シノニムの循環は、使うかによらず `cycle in type synonyms: A, B` のエラーになる。文面は、循環の全ての名前を書いた順に示す。
間に `data` か `newtype` が入る再帰は、循環ではない。

次の範囲ごとに、一つの名前を一度だけ定義できる（[ADR 0272](adr/0272-reject-duplicate-haskell-definitions.md)）。

| 範囲 | 名前 |
| --- | --- |
| モジュールの値 | トップレベルの関数とパターンの変数、クラスのメソッド、`data` と `newtype` とパターンシノニムのフィールド、`foreign import` |
| モジュールの構築子 | `data` と `newtype` の構築子、パターンシノニム |
| モジュールの型 | `data`、`newtype`、型シノニム、クラス |
| 一つの `let` か `where` | 関数とパターンの変数 |
| 一つのインスタンス、一つのクラスの既定の定義 | メソッド |
| 一組のパターン | 変数 |
| 一つの型かクラスの宣言 | 型の引数 |

一つの型の複数の構築子は、同じフィールドを持てる。一つの構築子の中では持てない。
`DuplicateRecordFields` を付けたモジュールでは、違う型も同じ名前のフィールドを持てる。関数やメソッドとは重ねられない。
関数の節は続けて書き、引数の数をそろえる。間にほかの定義、型注釈、宣言があると、後の節は二つ目の定義になる。
`{-# INLINE f #-}` のようなプラグマは、GHC と違い、節の間に書ける。
型注釈も、一つの範囲で一つの名前に一つだけ書ける。
誤りは、二つ目に現れた場所とともに、次の文面で示す。パターンの変数の誤りには、場所が付かない。

| 誤り | 文面 |
| --- | --- |
| 二重の定義（値、構築子、型の引数） | `<行>:<列>: 'f' is defined twice` |
| 二重の定義（型） | `<行>:<列>: type 'A' is defined twice` |
| 引数の数の違い | `<行>:<列>: the equations of 'f' have different numbers of arguments` |
| 二つの型注釈 | `<行>:<列>: 'f' has two type signatures` |
| パターンの変数の重複 | `the patterns bind 'x' twice` |

モジュールの公開の一覧には、修飾した名前も書ける。公開する名前は、修飾を除いたものである（[ADR 0226](adr/0226-export-haskell-names-written-with-a-qualifier.md)）。
一覧の名前は、書いたとおりの修飾でスコープから引く。自分のモジュールの定義は、一覧でも式、パターン、型でも、`<モジュール>.<名前>` の形でも引ける。
`T(..)` は、`T` に属するもののうち、修飾した形だけのものも含めて、スコープにあるものだけを公開する。
構築子、フィールド、メソッドが属するかは、名前ではなく、定義した型とクラスで決める。
公開の一覧に `pattern` を付けずに書いた大文字の名前 `P` は、型かクラスの `P` だけを指す。同じ名前のパターンシノニムがあっても、型を公開する。
型もクラスも無ければ、GHC と同じくエラーになる（`exported name 'P' is not in scope`）。パターンシノニムを単独で公開するには `pattern P` と書く。
パターンシノニムは、名前を書いたときと、取り込み元が型に添えて公開したときだけ、型と一緒に公開する。`T(.., P)` のように、`..` とほかの名前を並べてもよい。

公開の一覧の誤りは、次のとおりに示す。

| 条件 | 誤り |
| --- | --- |
| 名前がスコープに無い | `exported name '<名前>' is not in scope` |
| 括弧の中の名前が、その型かクラスに属さないか、スコープに無い | `exported name '<型>(<名前>)' is not in scope` |
| パターンシノニムの結果の型が、添えた型とも型変数とも違う | `pattern synonym '<名前>' cannot be exported with '<型>'` |
| 二つ以上の別のものに当たる | `ambiguous exported name '<名前>'` |
| 別のものを、同じ種類の同じ名前で公開する | `conflicting exports for '<修飾しない名前>'` |

値の重なりは、片方でも型のフィールドなら誤りにせず、後に書いた項目の値を公開する。

型クラスは辞書で渡す。
辞書のコンストラクタは `_Dict_<修飾したクラスの名前>`、インスタンスのシンボルは `<モジュール>__inst_<クラス>_<型>` で、クラスと型には修飾した名前を使う（`Main__inst_Prelude__Show_Main__T`）。
インスタンスのメソッドはそれに `__<メソッド>` を付け、既定のメソッドは `<クラスを宣言したモジュール>__dm_<クラス>_<メソッド>` とする。
記号の置き換えでシンボルが重なれば、モジュールを処理する順と宣言の順で後のものに、`_2` から順に、使われていない番号を付ける。
インスタンスごとに辞書を作る関数とメソッドの関数を置き、クラスの制約を持つ最上位の関数は辞書を引数に取る。
名前の各出現には、推論した型に合う辞書を渡す。辞書のインスタンスが決まっていれば、そのインスタンスのメソッドの関数を直接呼ぶ。

外の呼び出し元は、`compile_program_with_options` などが返す `HaskellInterface` を使い、クラスの制約を持つ公開関数を辞書つきで呼べる（[ADR 0166](adr/0166-expose-instances-in-haskell-interface.md)）。
`HaskellInterface::instances` は、読み込んだ全てのモジュールのインスタンスのうち、辞書の関数が同じ出力の `core` に残るものを、型推論が調べる順に並べた表で、公開の一覧では絞らない（[ADR 0240](adr/0240-keep-haskell-instance-dictionaries-on-request.md)）。
全てのインスタンスの表は、同じ順で、`HaskellInterface` の非公開のフィールド `instance_table` が持つ。
`HaskellCompileOptions::keep_all_instances`（既定は `false`）を `true` にすると、`main` の有無に関係なく、全てのインスタンスの辞書が `core` に残る（[ADR 0240](adr/0240-keep-haskell-instance-dictionaries-on-request.md)）。
このとき `core` に残る基本ライブラリの関数は、`mimoid_entry` か残した辞書から参照をたどって全て届く。大きさに上限は無い（[ADR 0289](adr/0289-check-reachability-instead-of-size-with-all-haskell-instances.md)）。
ビルドごとの辞書の扱いは次の表のとおりである。「`main` を持つビルド」は、入口（最初に渡したソース）のモジュールが `main` を定義し、出力に `mimoid_entry` があるビルドであり、入口でないモジュールの `main` は扱いに関係しない。

| ビルド | `keep_all_instances` | 辞書 | `instances` |
| --- | --- | --- | --- |
| `main` の無いビルド（export は空） | `false` または `true` | 全て残る | 全てのインスタンス |
| `main` を持つビルド | `false` | 到達しない基本ライブラリの辞書が落ちる | 定義の残るインスタンスだけ |
| `main` を持つビルド | `true` | 全て残る | 全てのインスタンス |
| export を指定したビルド | `compile_program_with_exports_and_options` に渡した値（`compile_program_with_exports` は `false`） | `false` なら到達しない基本ライブラリの辞書が落ちる | 返さない |

利用者のモジュールのインスタンスの辞書は、どのビルドでも残る。
`main` も定義するライブラリのモジュールを入口に置き、型クラスの制約を持つ関数を辞書つきで呼ぶ呼び出し元は、`keep_all_instances` を `true` にする。
`HaskellInterface::resolve_instance` は、クラスの名前と、型変数の無い型の列（クラスの引数ごとに一つ）を受け取り、型推論が選ぶインスタンスの辞書を作る木 `HaskellDict` を返す。
コンパイラが辞書を作る `GHC.TypeLits.KnownSymbol` には、インスタンスの関数が無いので、`NoInstance` を返す。
クラスは修飾した名前、データ型は `HaskellDataSig::qualified_name`、型シノニムは展開した形で渡す。クラスの名前には、公開関数の `scheme.preds` の `class` をそのまま渡せる。
インスタンスの選びかたは型推論と同じで、一つに決まらなければ `Overlapping` を返す。自分に戻る制約の辞書は木にならないので、`TooDeep` を返す（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。文脈だけに現れる型変数は、`class_fundeps` と `class_supers` が持つ従属で決める（[ADR 0210](adr/0210-add-functional-dependencies-and-default-signatures.md)）。
修飾しないクラスの名前は、`Prelude` のクラスでも、知らないクラスとして `NoInstance` を返す（[ADR 0180](adr/0180-identify-haskell-classes-by-qualified-name.md)）。
`Int`、`Double`、`Char`、`Bool`、`Ordering`、`IO`、`Maybe`、`Either` は `Prelude.` を省いてもよく、`String` は `[Char]` として扱う。
型変数を含む型は `OpenType`、インスタンスが無ければ、前提の順の深さ優先で最初に解けなかった制約を持つ `NoInstance`、前提をたどる深さが 64 を超えるか、照合する型の大きさの合計が `2^18` を超えれば `TooDeep` を返す。
型族の適用は `HaskellInterface::family_instances` のインスタンスで置き換えてから照合し、選んだインスタンスの `equalities` が成り立たなければ `NoInstance` を返す（[ADR 0221](adr/0221-support-the-rest-of-ghc2021.md)）。
公開関数の型の `t1 ~ t2` は `scheme.equalities` にあり、呼び出し元が満たすか、空でない関数を拒む。
照合は `instance_table` で行うので、選ぶインスタンスは辞書が落ちたかに関係しない。
木が最後まで解け、その木に辞書の関数が `core` に無いインスタンスがあれば、木を前提の順の深さ優先で親を子より先に見て、最初に見つけた節の制約を持つ `Dropped` を返す（[ADR 0240](adr/0240-keep-haskell-instance-dictionaries-on-request.md)）。
エラーは `OpenType`、`TooDeep`、`NoInstance` の後に `Dropped` を調べる。

辞書は次の約束で渡す。

- 最初に渡したソースのモジュールに `main` が無ければ、渡した全てのソースのモジュールの、制約を持つ公開関数の `core_symbol` は、`scheme.preds` の順に並べた辞書を先頭に受け取り、その後に、型に現れる全ての引数を受け取る。定義の左辺に書いていない引数も受け取る。最も外側の辞書は、値で渡してもサンクに包んで渡してもよい。最初に渡したソースのモジュールに `main` があれば、どのモジュールの公開関数にもこの約束は当てはまらない。
- `HaskellDict` の辞書は、`core_symbol` の関数を、`args` の辞書をサンクに包んで適用した値である。`args` が空のときは、引数の無い適用とする。`instances` の各インスタンスと、`resolve_instance` が `Ok` で返す `HaskellDict` の `core_symbol` の関数は、同じ `HaskellCompileOutput` の `core` に必ず定義がある（[ADR 0240](adr/0240-keep-haskell-instance-dictionaries-on-request.md)）。
- 辞書の中の並びは約束に含めない。

`HaskellInterface::exports` と `HaskellInterface::data_types` は、最初に渡したソースのモジュールの公開の一覧だけを持つ。
`name` は、一覧に修飾した名前で書いたものも、修飾を除いた名前になる。

`HaskellDataSig` は、データ型のコンストラクタを二つの一覧で伝える（[ADR 0179](adr/0179-report-unexported-constructors-in-haskell-interface.md)）。
`constructors` は、そのモジュールが公開した、その型のコンストラクタを、宣言の順に持つ。
`declared_constructors` は、公開しているかに関わらず、宣言の全てのコンストラクタの名前を、宣言の順に持つ。
`has_hidden_constructors` は、公開していないコンストラクタが一つ以上あるときだけ真を返す。
公開していないコンストラクタの引数の数、フィールドの名前、型は渡さない。

- `declared_constructors` にあって `constructors` に無い名前は、内部の情報である。呼び出し元は、その名前を使うコードを書かせてはならない。
- 一つの型が、いくつものモジュールから違う一覧で公開されていても、`declared_constructors` は同じである。呼び出し元は、`qualified_name` が等しい型の `constructors` を合わせ、`declared_constructors` の順に並べてよい。
- `declared_constructors` が空でも、値の無い型とは限らない。`Int` と `ByteString` の宣言にも、コンストラクタが無い。

ほかのモジュールの公開関数は、そのモジュールを最初に渡してコンパイルした `HaskellInterface` で引く。
`core_symbol` はソースを渡す順で変わらないので、その名前で、全てのソースを一度に渡した `core` の関数を呼べる。

`HaskellInterface::data_types` の `HaskellDataSig::is_newtype` は、宣言が `newtype` のとき `true` である（[ADR 0186](adr/0186-erase-haskell-newtype-constructors.md)）。
このとき、構築子の値を作るか読む呼び出し元は、セルを作らず、フィールドの値をそのまま使い、照合で値を求めない。

`newtype` の構築子は、実行時の表現を持たない（[ADR 0186](adr/0186-erase-haskell-newtype-constructors.md)）。標準ライブラリの `newtype` も同じである。
そのため、`newtype` の宣言は、フィールドがちょうど一つの構築子を、ちょうど一つ持たなければならない。
その構築子は、自分の型変数、制約、フィールドの `!` と `~` を持てない。
反する宣言は、`1:13: the constructor 'N' of a newtype must have exactly one field, but it has 0` のような、位置の付いたエラーになる。

- `N x` の表現は `x` の表現と同じで、構築子の適用は引数の値を求めない。関数として使う `N` は、恒等の関数である。
- `N p` の照合は、同じ値と `p` の照合である。`N _` と `N x` は値を求めない。
- フィールドの選択は値を求めて返す。レコードの更新は、新しいフィールドの値になる。`seq` は、中の値を求める。
- `coerce` は値を変えない。`newtype` と元の型の間、およびそれを引数に持つ同じ型の構築子の間で使える。GHC と違い、型は `a -> b` で、`Coercible` の制約を持たない。使う場所の型で調べ、表しかたの違う型への `coerce` は誤りにする（[ADR 0253](adr/0253-give-unsafe-coerce-a-defined-meaning.md)）。型変数や、解けない型族が残る場所では、調べない。

正格の `ByteString` の受け渡しは、入口で変わる（[ADR 0198](adr/0198-complete-haskell-text-and-bytestring.md)）。
`HaskellCompileOutput` を返すライブラリの入口（`compile_program_with_options`、`compile_program_with_parser_and_options`、`compile_base_library_module_with_parser_and_options`）は、値を変換しない。フロントエンドには次を約束する。

- 引数、結果、フィールド、リスト、型変数のどこでも、`ByteString` は構築子 `Data.ByteString.Internal.BytesSlice` の値である。タグは、ほかの構築子と同じく名前から求める。
- フィールドは順に、バイト列、開始の位置、長さで、どれも評価済みである。
- 開始の位置と長さは 0 以上で、その和はバイト列の長さを超えない。フロントエンドが作る値も、これを満たす。
- 引数の型は `FrontendValType::Unknown` である。`HaskellInterface` は、`BytesSlice` を公開の構築子として示さない。

CLI と、`compile_program`、`compile_program_to_output`、`compile_program_with_exports`、`compile_program_with_exports_and_options` は、公開の関数を包み、ホストに `ByteString` をバイト列そのもの（[ADR 0050](adr/0050-call-haskell-functions-from-a-host-with-byte-strings.md)）として見せる。

- 引数は写さない。結果は、バイト列の全体ならそのまま、一部なら写して渡す。
- 変換するのは、引数か結果そのもの、組・`Maybe`・`Either` の要素、関数の引数と結果、`IO` の動作の結果である。これらは入れ子にできる。関数は呼んだとき、`IO` の動作は動かしたときに変換する。
- 型の中の型族は結果の型に、`a ~ ByteString` のような等式の変数は等しい型に置き換えてから、変換する場所を決める。`forall` の付いた引数の中も変換する。フロントエンドの入口の型は、宣言のままである。
- 変換する結果は、`ByteString` と、そこに届くまでの構築子、関数、動作の値を評価して返す。`Just (error "boom")` は、`Maybe ByteString` なら呼んだときに例外になり、`Maybe Int` なら評価しない。
- リスト、`Map`、利用者の `data` の中の値は `BytesSlice` の値のまま、型変数で渡る値は受け取ったまま渡す。`newtype N = N ByteString` の値も、型が `N` なので変換せず、`BytesSlice` の値のまま渡す（[ADR 0186](adr/0186-erase-haskell-newtype-constructors.md)）。遅延の `ByteString` と `Text` も変換しない。
- `AbiManifest` は、`ByteString` の引数だけをバイト列の型とする。

`where`、`let`、`do` の `let` で定義した、引数を一つ以上取る関数は、トップレベルの関数に持ち上げ、外の変数を先頭の引数に加える（[ADR 0187](adr/0187-call-local-haskell-functions-directly.md)）。
引数のそろった呼び出しは、持ち上げた関数の直接の呼び出しである。閉包は、関数を値として使うときと、引数の足りない呼び出しのときだけ作る。外の変数は、値を求めずに渡す。
自分か、互いに呼び合う組の関数への、引数のそろった末尾の呼び出しは、トップレベルの関数でも局所の関数でも、スタックを使わない。
閉包の末尾の適用は、スタックを使う。引数で受け取った関数、`go = \x -> …` のように引数の無い定義で作った関数、`f $! x` を通した呼び出しがこれに当たる。

`pure` と `return` は、推論した型の `Monad` のインスタンスのものを使う。
`do` の文に `e ;` か `p <- e` があれば、ブロックの型は `m a` で、`m` に `Monad` を求める。
最後の式と `let` だけの `do` は、`let` の式か最後の式そのものに下ろす。型は最後の式の型で、モナドでなくてよい（[ADR 0207](adr/0207-add-haskell-data-binary.md)）。
モナドの `do` は、その `Monad` の辞書の `>>=` と `>>` に下ろす。ただし `IO` の `do` は、`IO` のインスタンスの `>>=` を展開した形に下ろす。
`do` の束縛 `p <- e` のパターンが合わないと、そのモナドの `MonadFail` の `fail` を呼ぶ（[ADR 0201](adr/0201-add-haskell-monad-transformers.md)）。`p` が失敗しうるときは型推論が `MonadFail` の制約を足すので、インスタンスの無いモナドでは型の誤りになる。変数、`_`、`~p` と、中のパターンが失敗しない組、`!p`、`x@p`、`p :: t`、ビューパターン、構築子が一つだけの型の構築子は、失敗しないものとする。パターンシノニムは、`COMPLETE` があっても失敗しうるものとする。`fail` に渡す文字列は `Pattern match failure in 'do' block` で、GHC と違ってファイルの名前と行が付かない。

`{-# SPECIALIZE #-}` と `{-# SPECIALISE #-}` は、書かれた型に決まる辞書を引数に取らない版を作る（[ADR 0201](adr/0201-add-haskell-monad-transformers.md)）。
関数の版は最上位の宣言から、インスタンスの版は `SPECIALIZE instance` から作り、呼び出しの辞書が版の辞書と同じとき、その版を呼ぶ。
版が消すのは、辞書の木が全てインスタンスだけから成る制約で、残りの制約の辞書は引数で受け取る。
版の有無で、プログラムの結果は変わらない。

| 指定 | 扱い |
| --- | --- |
| 段の番号（`[1]`、`[~1]`）、`INLINE`、`NOINLINE` | 読み飛ばし、版を作る |
| カンマで並べた型 | 型ごとに版を作る |
| `=>` で残した制約 | 版の辞書の引数にする |
| import した名前、制約の無い関数、決まる制約が一つも無い型、前と同じ辞書の組 | 型を調べ、版を作らない |
| 無い名前、宣言と合わない型、制約が足りない型、インスタンスが無い型 | 誤り |
| `let` と `where` の関数 | 読み飛ばす |
| インスタンスの中の、一つのメソッドの指定 | そのインスタンスが定義するメソッドかだけを調べ、版を作らない |

`{-# MIMOID_SPECIALIZE f :: T = g #-}` は、`f` の `T` での版として、同じモジュールの関数 `g` を使う。
標準のライブラリだけが使え、利用者のファイルでは注釈として読み飛ばす。

文字列のリテラルは文字のリスト（`[Char]`）にする。ただし `OverloadedStrings` を有効にしたモジュールでは、`Data.String` の `IsString` のインスタンスの `fromString` を文字のリストに適用した値にする。
文字列のリテラルと、型が `String` に決まる文字列のパターンの長さには、上限が無い。
2048 字までの文字列は入れ子の `Cons` に、それより長い文字列はバイト列の定数にする。
バイト列は UTF-8 で、サロゲートを含む文字列だけは、1 文字の番号を 7 ビットずつの 3 バイトにする。
実行時には、`Mimoid.Literal` の `unpackLit` か `unpackLitWide` が、64 バイトまでの塊ごとに、読まれた所までを文字のリストに戻す。
2048 字を超えるパターンは、`eqLit` が値と先頭から比べ、最初の違いで止まる。
2048 字を超える文字列のあるモジュールは、`import` に書かなくても `Mimoid.Literal` に依存し、その名前は見えない。`Mimoid.Literal` には、2048 字を超える文字列を書かない（[ADR 0219](adr/0219-compile-long-haskell-literals.md)）。
128 要素を超えるリストの式は、128 要素ずつの塊に分け、後ろの塊から順に遅延した束縛にする。
中間表現の深さの上限のため、およそ 48 万個（計算）を超える要素のリストの式は、コンパイルの誤りになる（[ADR 0219](adr/0219-compile-long-haskell-literals.md)）。
同じく `OverloadedStrings` を有効にしたモジュールでは、文字列リテラルパターンも `IsString a` および `Eq a` 制約を要求し、`Data.Text.Text` では静的 UTF-8 `Text`、それ以外では `fromString` を用いて `Eq.(==)` で照合する（[ADR 0142](adr/0142-prelude-scanl-and-overloaded-strings-patterns.md)、`accepted-pending` として先行実装済み）。無効時は従来どおり `[Char]` として型付けする。
値は遅延して評価する。関数の引数、構築子の欄、`let` と `where` の束縛はサンクにし、値が要る所で評価する。
`Int`、`Char`、`Double`、および一様な位置の値は、バックエンドの一様表現（[ADR 0053](adr/0053-uniform-representation-for-values-in-untyped-positions.md)、[ADR 0067](adr/0067-uniform-value-comparisons-and-exactint-ops.md)）に従う。
構築子で作った値は、バックエンドの欄の再利用（`DropReuse`）の対象から外す。バックエンドの参照の数は、サンクと変数で共有した値を数えないため、再利用すると共有した値を書き換える。
例外の型、クラス、投げる関数は、モジュール `GHC.Internal.Exception` にある（[ADR 0190](adr/0190-check-the-type-of-haskell-exceptions.md)）。
どのプログラムもこのモジュールを読み、`Control.Exception`、`System.IO.Error`、`System.Exit`、`Data.Typeable` が再公開する。`Prelude` からは `ioError` と `userError` だけが見える。`IOErrorType` には、ほかに、「Haskell の入出力」の節の失敗の種類がある。
投げる値はいつも `SomeException` で、中の値と、その型の `Exception` の辞書を持つ。
`fromException` は、中の値の型と求める型が等しいときだけ `Just` を返すので、`catch`、`try`、`handle` は、型の違う例外を同じ値のまま外側へ通す。
型は、クラス `Typeable` の辞書で比べる。辞書は `TypeRep` で、構築子のモジュールと名前と、適用の木である。
フロントエンドが、型の構築子ごとのインスタンスと、適用のインスタンス `(Typeable f, Typeable a) => Typeable (f a)` を作る。利用者がインスタンスを書くとエラーにし、`deriving (Typeable)` は何もしない。
別々にコンパイルした成果物の間では、同じ名前のモジュールの同じ名前の型を、中身が違っても同じ型とみなす。

組み込みの失敗は、次の型の例外になる。文面は、GHC 9.14.1 の文面から、ソースの場所と、メソッドの名前を囲む制御文字を除いたものである。

| 失敗 | 型 |
| --- | --- |
| `error`、`undefined` | `ErrorCall` |
| パターン、ガード、`MultiWayIf`、フィールドの更新の失敗 | `PatternMatchFail` |
| フィールドの選択 | `RecSelError` |
| 書かなかったフィールド | `RecConError` |
| 定義の無いメソッド | `NoMethodError` |
| `IO` の `fail` と、`IO` の `do` のパターンの失敗 | `IOException` |
| `0` での除算 | `ArithException` の `DivideByZero` |
| `minBound` を `-1` で割る計算、負の量のシフト | `ArithException` の `Overflow` |
| `Natural` が負になる計算 | `ArithException` の `Underflow` |

`main` を持つプログラムは、捕まえない例外で次のとおりに終わる。`mimoid_entry` は、wasm とライブラリでもこの終了コードを返す。

| 例外 | 標準エラー出力 | 終了コード |
| --- | --- | --- |
| `ExitSuccess` | 書かない | `0` |
| `ExitFailure n` | 書かない | `n` が `1` から `255` なら `n`、ほかは `255` |
| 標準出力へ書いたときの `resource vanished` の `IOException` | 書かない | `0` |
| ほか | `mimoid: uncaught exception <型>: <文面>` | `1` |

`<型>` は `Main.E` のようにモジュールの名前を付け、型の適用は `Main.P (Prelude.Int)` の形で書く。`<文面>` は `displayException` の結果の初めの 65536 文字である。
文面を求める途中で別の例外が起きたら、文面の代わりに `(exception while showing the message)` と書く。

GHC と違う所は次のとおりである。

- スレッドを作らないプログラムには、ほかのスレッドから例外が届かないので、`mask` の類は、渡された動作をそのまま実行する。`getMaskingState` は、いつも `Unmasked` を返す。スレッドを作るプログラムでは、[ADR 0250](adr/0250-stop-haskell-computation-at-safepoints.md) の決まりに従う。
- `UserInterrupt` を捕まえないと、終了コードは `130` ではなく `1` になる。
- `show` した `TypeRep` に、種の引数が出ない。`Proxy Int` は、GHC では `Proxy * Int` である。引数の足りない `->` も `->` と書く。
- `Data.Typeable` の `eqT` は無い。型の等しさの値を作るのに `GADTs` が要るからである。
- `IOErrorType` の構築子を、`Control.Exception` と `System.IO.Error` が公開する。

最上位の値は、初めて使うときに一度だけ評価し、その値を使い続ける（[ADR 0220](adr/0220-evaluate-haskell-top-level-values-once.md)）。
下ろしは、次の関数を `FrontendCoreModule.cafs` に挙げる。

| 対象 | 挙げる関数 | 循環の文面の名前 |
| --- | --- | --- |
| 引数の無い束縛 | その関数 | `Main.x` |
| パターンの束縛 `(a, b) = e` | `e` を評価する隠した関数と、変数ごとに `e` の値を分ける関数 | 隠した関数は最初の変数の `Main.a`。変数の関数は、その変数 |
| 前提の無いインスタンスの、引数の無いメソッド | その関数。既定の定義から受け取るときは、インスタンスごとに作る関数 | `Main.C.m` |
| 前提の無いインスタンスの辞書 | 辞書を作る関数 | `Main.C T` |

次のものは挙げず、使うたびに計算する。

- 型クラスの制約があり、辞書を受け取るもの。
- 型が `Int#`、`Word#`、`State#`、または箱に入らない組と和のもの。
- 本体が、数や文字の定数、引数の無い構築子、何も捕まえないラムダのもの。
- 使われないもの。入口、利用者のモジュールの関数、公開する関数のどれからも、たどり着けないものである。

`NOINLINE` の有無、最適化の有無、宣言したモジュールは、評価の回数を変えない。
公開する値を外から呼ぶときと、Haskell の中で使うときは、同じ値を共有する。
本体が状態を変える命令か外部の効果を直に持つときは、`cafs` の検証が拒むので、下ろしは本体を隠した関数に移す。

評価の回数と失敗の扱いは、GHC と二つの点で違う。

- 評価が例外で終わった値は、次に使うときに評価し直す。`unsafePerformIO` の副作用は繰り返す。
- 自分の値を使う値を評価すると、プログラムが止まる。GHC の `NonTermination` のように例外として捕まえられない。

循環したときは `mimoid: Main.x depends on its own value` を報告する。
報告のしかたは、出力の形で変わる。

| 出力の形 | 文面 | 終わりかた |
| --- | --- | --- |
| `wasm32-wasip1` の実行形式 | 標準エラー出力に書く | 終了コード `70` |
| 中間表現から直に作るネイティブの実行形式 | 標準エラー出力に書く | 終了コード `70` |
| `mimoid-hs` が作る、外部の効果を使うネイティブの実行形式 | 標準エラー出力に書く | 終了コード `70` |
| ライブラリ | 書かない | `TrapMode` に従う |

評価した値は、プログラムの終わりまで残り、途中では回収しない。
`nats = [0 ..]` のような無限のリストを長く読むと、読んだ分のメモリが増え続ける。引数を受け取る関数に書き換えると、使い終えた後に解放される。
ライブラリでは、`__mimoid_heap_in_use()` は、評価した値の分だけ大きいままになる。`__mimoid_reset_heap` は、最上位の `IORef` の中身も含めて、全ての値を評価する前に戻す。
同じモジュールを二つのライブラリに入れると、値もライブラリごとに一つずつになる。

Haskell のフロントエンド（`mimoid-hs`）は、peg-hs が生成するパーサーと peg-runtime が使う次の構文を読む（[ADR 0048](adr/0048-haskell-syntax-for-peg-hs-generated-parsers.md)）。

- 構築子の引数は、`data` と `newtype` の宣言の行より深く字下げした位置だけで読む。宣言の行と同じか浅い字下げの次の行は、次の宣言である。
- `data`、`newtype`、`type`、`class` の型の引数と `instance` の型も、宣言の行より深く字下げした位置だけで読む。このため、構築子の無い `data T a` の次の行の型の宣言は、次の宣言として読む（[ADR 0049](adr/0049-haskell-base-library-for-peg-runtime.md)）。
- 型の位置の `[]` は、リストの型構築子である（`instance Functor []`）。
- `deriving` のクラス名は、修飾した名前（`P.Eq`）でもよい。
- 修飾した演算子（`P..`、`P.<*>`、`P.==`）は、中置と区間 `(P.op)` の両方で使える。
- 構築子の引数（`ArgType`）とレコードのフィールド（`FieldDecl`）の型は、正格の印 `!` を付けてよい。型推論は子ルール `StrictMark` の有無で `strict_fields` を記録し、下ろし（`build_con`）は、正格フィールドには `delay_strict`（構築時の WHNF 評価、既知 WHNF 変数集合 `whnf_vars` に含まれる変数は冗長な `Force` を省略）、非正格フィールドには `delay`（遅延評価）を適用する。また非空構築子式は `_hcon` の `LetRec` ラッパーを置かずに直接 `MakeCon` として出力し、`let_strict` は `Purity::MutOrHostEffect` ではなく `Purity::PartialPure`（既知の純粋スカラまたは WHNF 変数の正格 `let` は `purity: None`）を付与し、`simplify_core` では `Force` を束縛する明示的 `PartialPure` だけを保護して純粋 DCE と展開を妨げない（[ADR 0143](adr/0143-fix-strict-record-fields-and-dotted-ctor-lookup.md)、[ADR 0146](adr/0146-perceus-ownership-unification-reuse-and-remove-hcon.md)）。
- 型は `forall s.` で量化してよい。`->` の右にも `forall` を書ける。
- レコードの構築 `C {f = e}`、更新 `e {f = e'}`、パターン `C {f = p}` を読む。ラムダの引数のパターンにも、`\C {f = p} y -> e` のように括弧を付けずに書ける。フィールドの無い宣言 `data E = E {}` も読み、`E` は引数の無い構築子になる。
- as パターン `v@p` を読む。`@` の前には空白を置かない。空白があると型の適用として読むので、`v @p` と `v @ p` はエラーになる。
- 遅延パターン `~p` と正格のパターン `!p` は、すぐ後が空白でも演算子の文字でもなく、すぐ前が識別子、リテラル、閉じる括弧でないときに読む。`a!i = e` は演算子 `!` の定義になる。すぐ前がそれらの `~` は誤りにし、`~!`、`!~`、`@~` は一つの演算子と読む。重ねるときは `~(!x)`、`p@(~x)` と書く（[ADR 0223](adr/0223-read-the-rest-of-haskell-2010-patterns.md)）。
- 構築子は、`型 :+ 型`、``型 `C` 型``、`(:+) 型 …`、`(:%) { … }` の形でも宣言できる。両側の型には `!` を付けてよく、`Maybe a :+ [a]` のように型の適用も書ける。フィールドの名前には `(<+>)` のような演算子も書ける。
- パターンの `a :+ b`、`` a `C` b ``、`x : xs` は、式と同じく、名前を解決した先の構築子の優先順位で組み直す。`(,) a b` は `(a, b)` と同じである。
- `(x op y) z … = e` は、`op x y z … = e` と同じに、トップレベル、`let`、`where`、クラスの既定のメソッド、インスタンスのメソッドで読む。
- `case` の選択肢より浅く字下げした `where` は、`case` を含む関数の `where` として読む。
- 関数の定義と `case` の選択肢の `where` は、その定義か選択肢の行の字下げより深い位置だけで読む。このため、`where` を持つ選択肢の後の、選択肢より浅い `where` は、`case` を含む関数の `where` として読む。
- `MagicHash` が有効なファイルでは、`-1#`、`-1.5##`、`-1.5#` を一つのリテラルとして読む。`-` の直前に、名前、数、文字か文字列のリテラル、`)`、`]`、`}` が空白なしで続くときは、二項の `-` である。このため、`n -1#` は `n` を `-1#` に適用する式で、`n-1#` は引き算である（[ADR 0204](adr/0204-compile-alex-and-happy-output.md)）。
- `MagicHash` が有効なファイルでは、`'a'#`、`1.5##`、`1.5#` を `Char#`、`Double#`、`Float#` のリテラルとして読む。`1.5##` と `1.5#` は、GHC と同じく、パターンには使えない。
- `"…"#` は、文字を 1 バイトずつ並べる。`'\xFF'` より大きい文字は、誤りにする。
- `deriving Show` は、`Int#`、`Word#`、`Char#`、`Double#`、`Float#` と書いた引数を、`3#`、`3##`、`'a'#`、`1.0##`、`1.0#` の形で表示する。同じモジュールの型の別名を通した引数も、同じ形で表示する。取り込んだ別名を通した引数は、表示できない。
- `{` で始めたブロックでは、続きの行の字下げを調べない。項目は `;` か `}` で終わり、`;` を書き忘れると構文の誤りになる。中に書いた波括弧の無いブロックは、字下げで区切る（[ADR 0204](adr/0204-compile-alex-and-happy-output.md)）。
- alex 3.5.4.2 と happy 2.2 が作る Haskell のファイルを、書き換えずに読む。`alex -g` と `happy -agc` の形と、`alex` と `happy -a -g` の形の両方を試験で確かめている（[ADR 0204](adr/0204-compile-alex-and-happy-output.md)）。

これらの構文は次のように下ろす。

- 修飾した名前と演算子は、`import` が持ち込んだ修飾（モジュールの名前と `as` の名前）を外した名前に解決する。構築子とレコードのフィールドは、修飾を外した名前で探す。変数と演算子は、修飾が標準のライブラリのモジュールのものなら修飾を外した名前で組み込みの照合を探し、利用者のモジュールのものなら修飾を外した名前の公開の関数を呼ぶ。標準のライブラリの修飾で組み込みの照合に無い名前は、上に書いたとおり `unknown function` のエラーになる。また、下ろしが修飾した名前で照合する `Data.Map`、`Data.Map.Strict`、`Data.Set` の修飾は外さない。
- レコードの構築は、フィールドを宣言の順に並べた構築子の適用になる。指定しなかったフィールドがあると、構築子の引数は構築の前に評価されるので、構築のときに `ErrorCall` を投げる。更新は、指定したフィールドを全て持つ構築子ごとに値を分解し、そのフィールドだけを差し替えて組み直す。型は、その分解と組み直しを `case` で書いた式と同じに決めるので、型の引数は変わってよい（[ADR 0275](adr/0275-let-haskell-record-updates-change-types.md)）。ただし、差し替えないフィールドに現れる型の引数は、元のままである。構築子の制約の辞書は、新しい型のものを使う。フィールドがスコープにあれば、構築子はスコープに無くてもよい。パターンは、指定したフィールドの位置にそのパターンを、他の位置に `_` を置いた構築子のパターンになる。レコードの構文で宣言しなかった構築子には、`C {}` だけを使える。
- 遅延パターン `~p` の照合は、値を求めずに成功する。`p` の変数は、使ったときに値を `p` と照合して取り出し、元の値は高々一度だけ求める。照合に失敗すると、変数を使った所で、パターンの束縛と同じ例外になる。`p` の変数は一般化しない。`~` の中で `Int#` などの持ち上げられていない型の変数を束縛すると、`a lazy pattern cannot bind a variable of the unlifted type Int#` のエラーになる（[ADR 0223](adr/0223-read-the-rest-of-haskell-2010-patterns.md)）。
- `case` は、次のどれかのときにだけ、選択肢を見る前に、調べる値を求める（[ADR 0262](adr/0262-evaluate-haskell-case-scrutinees-only-when-a-pattern-needs-them.md)）。
  - 値の型が、名前が `#` で終わる型か、非ボックスの組か和である。
  - 先頭の選択肢のパターンが、`newtype` でない構築子、組、リスト、`()`、`!p`、文字のリテラル、`Prelude` の数の型か `String` のリテラルである。`x@p`、`p :: T` と、`newtype` の構築子の `N p` は `p` に従う。
  - 選択肢が無い。
- ほかの `case` は、値を遅らせて照合に渡す。`_`、変数、`~p`、ビューパターン、パターンシノニム、ほかの型のリテラルが先頭にある `case` が、これに当たる。値を求めるのは、照合か選択肢の式が使うときで、高々一度である。
- `()`、`I# p`、`W# p`、`C# p`、`D# p`、`F# p`、`Ptr p`、`ByteArray p` の照合は、どの場所でも値を求める（[ADR 0271](adr/0271-evaluate-values-matched-by-haskell-unit-and-boxed-patterns.md)）。
  `IO p` の照合は値を求めない。
  `let` と `where` のパターンの束縛は、`!` が無ければ、変数を使うまで値を求めない。
- `let` と `where` のパターンの束縛が、持ち上げられていない型の変数を束縛するときは、値を先に求める。
- 記号の構築子の中間表現の名前は、記号を演算子の関数と同じ綴りに置き換えたもの（`M.:+` は `M._cl_pl`）で、綴りの無い文字は `_x<文字コードの 16 進>` にする。`HaskellInterface::data_types` には `:+` のまま書く。`Show` の導出は、中置で宣言した構築子を `1 :+ 2`、前に置いて宣言したものを `(:+) 1 2` の形で示す。
- `do` の中の `p <- e` で `p` が変数の他のパターン（タプル、構築子、`_`）のときは、受け取った値を `p` と照合し、`p` の変数を後の文に束縛する。照合に失敗したときは `ErrorCall` を投げて止まる。
- 2 要素から 15 要素までのタプルは `Show`、`Read`、`Bounded` の、5 要素までは `Semigroup` と `Monoid` のインスタンスも持つ（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。
- `Prelude` は 2 要素から 15 要素までのタプルに対する `Eq` と短絡辞書順比較の `Ord` インスタンスを定義し、下ろしの `register_ctors` は `_Tuple2` から `_Tuple15` までを事前登録する（`_Tuple2` から `_Tuple4` の固定タグ `105`、`106`、`107` は不変、[ADR 0152](adr/0152-haskell-tuple-ord-eq-and-ascii-mnemonic-escapes.md)）。
- Haskell の文字リテラルと文字列リテラルは、Haskell 2010 第 2.6 節の全 34 種の ASCII 制御名エスケープ（大文字のみ、最長一致）を復号し、未定義または小文字の制御名はエラーとして拒否する（`CharTok` は `( 'DC' [1-4] / [A-Z]+ )` を受理する、[ADR 0152](adr/0152-haskell-tuple-ord-eq-and-ascii-mnemonic-escapes.md)）。
- Haskell のリテラルの数のエスケープは、`0` から `0x10FFFF` までの番号を受け付け、それを超える番号をビルドの誤りにする。
  サロゲート（`0xD800` から `0xDFFF`）は、リテラルの種類ごとに次のとおり扱う。`"…"#` のほかの行は、式とパターンの両方に当てはまる（[ADR 0213](adr/0213-keep-surrogates-in-haskell-literals.md)）。

  | リテラル | サロゲートの扱い |
  | --- | --- |
  | `Char` | その番号の値 |
  | `String` | その番号の要素。続けて書いた二つのサロゲートも、一つの文字にまとめない |
  | `Text` | `U+FFFD` に変える。`Data.Text.pack` を実行した値と同じになる |
  | ほかの `IsString` の型 | `String` を `fromString` に渡す |
  | `"…"#` | ビルドの誤り。`0xFF` を超えるほかの文字も同じである |

- `Prelude` は `Foldable` と `Traversable` 型クラスおよび `[]`、`Maybe`、`Either a` の各インスタンス（デフォルトメソッドは `Data.Monoid` のラッパー型に非依存）と `Functor`、`Foldable`、`Traversable` の `(,) a` のインスタンス（第 1 要素に非正格）を直接定義・エクスポートし、`Data.Foldable` と `Data.Traversable` はこれらを再エクスポートする。暗黙の `Prelude` インポートは GHC `base` と同様に `Foldable` の `fold`、`foldMap'`、`foldr'`、`toList` と `Semigroup` の `sconcat`、`stimes` を除いて取り込み、`GHC.Exts.IsList` や `Data.Map` 等の `toList` と衝突しない。`Data.Map.Internal` は `Functor (Map k)`、`Foldable (Map k)`、`Traversable (Map k)`（キー昇順走査、値は `prim'seq` で正格評価）と `mapMaybe`（`link`/`link2` で平衡条件と `size` を維持）を提供し、`Data.Map` と `Data.Map.Strict` は `mapMaybe` を、`Data.Map.Strict` は加えて `(!)` を再エクスポートする。`Data.Text` は `map :: (Char -> Char) -> Text -> Text`（`pack (P.map f (unpack t))`）を公開する（[ADR 0153](adr/0153-prelude-traverse-pair-functor-and-map-helpers.md)）。

`scripts/fetch-libpeghs.sh` が固定する版の peg-hs について、`peg-hs gen` が Emet の文法から作るモジュールと、peg-runtime の `Peg/Runtime/Internal.hs` を `mimoid-hs` が構文エラーなしに読むかは、`sh scripts/check-peg-hs-syntax.sh <peg-hs のクローン> <Emet.hpeg> [<peg-hs の CLI>]` で確かめる（[ADR 0320](adr/0320-check-haskell-against-the-pinned-peg-hs.md) の A1）。
同じ版の peg-runtime の `src` の全てのモジュールと、Emet の文法から作るモジュールを入力にした `mimoid-hs --emit mcor` が 0 で終わるかは、`sh scripts/check-peg-runtime-mcor.sh <peg-hs のクローン> <Emet.hpeg> [<peg-hs の CLI>]` で確かめる（[ADR 0320](adr/0320-check-haskell-against-the-pinned-peg-hs.md) の A2）。
どちらのスクリプトも、環境変数 `PEG_HS_REV` があれば固定の代わりにその版を使い、渡した CLI の出力がその版のものと違えば、確かめる前にエラーにする。

Scala 3、F#、OCaml、Idris 2、Koka のフロントエンドは、下ろし方を持たない宣言を捨てずに、コンパイルのエラーにする（[ADR 0051](adr/0051-report-unsupported-declarations-in-language-frontends.md)）。
宣言の並びを走査する箇所は、届いた宣言を、下ろす宣言、コードを出さない宣言（型の別名、型の宣言、`import`、`open`、結合の宣言、処理系への指示、`data` のように構築子を登録するだけの宣言、本体の定義を持たない `class` など、Idris 2 の `failing` の塊）、下ろせない宣言に分け、ソースで最初の下ろせない宣言を `` <ファイル>:<行>:<列>: unsupported declaration `<規則の名前>` `` の形で報告する。
このとき CLI は 1 で終わり、出力ファイルを作らない。
CLI は、構文エラーなど `compile_source` が返す他のエラーにも `<ファイル>: ` を頭に付ける。
F# のフロントエンドは、名前が同じで型引数の数が違う型（`Box` と `Box<'T>` など）を、別の型として区別する（[ADR 0324](adr/0324-tell-fsharp-types-apart-by-type-parameters.md)）。
型として書いた名前（注釈、`:?`、`:>`、`inherit`、`interface`、`new`、型の略称の右側）は、書いた型引数の数が合う型だけを指す。
式の `Box.Make` や `Shape.Line` は、型引数を書けばその数の型を指し、書かなければ、型引数の無い型、ただ一つの型引数を持つ型の順に選ぶ。どちらでも決まらなければ `` ambiguous type `Pair`: write the type arguments, as in `Pair<_>` `` のエラーにする。
パターンの `Shape.Line` は、その場合を持つ、最も後に宣言した型のものである。
型の名前を書かない場合と欄は、使う所より前の、最も後に宣言した型のものになる。
同じ名前空間の二つのファイルが同じ名前の場合を宣言し、ほかのファイルが型の名前を書かずに使うと、ファイルの順が決まらないので `` ambiguous name `Dot`: two files of this module declare it `` のエラーにする。

F# の値、関数、能動パターン、判別共用体の場合、入れ子のモジュールの名前は、使う所より前に書いた次のもののうち、最も後のものを指す（[ADR 0325](adr/0325-run-fsharp-top-level-expressions-in-order.md)）。

- 同じモジュールの宣言。`let rec` の組の中では、組の名前も見える。
- `open M`。`M` の公開の名前を、その位置で宣言したとみなす。
- `[<AutoOpen>]` のモジュール。その終わりの位置で `open` したとみなす。

無ければ、囲むモジュールを同じ決まりで内側から外側へ探し、それでも無ければ標準ライブラリを探す。
ほかのファイルの名前は、このファイルの始めより前にあるとみなす。
`module rec` と `namespace rec` の中では、中の全ての宣言が初めから見える。
パターンの中の名前は、場合、能動パターンの場合、`[<Literal>]` の定数だけを指し、ほかの値は隠さない。
`List.map` のように修飾した名前では、見えるモジュールのうち同じ名前のものを後のものから順に見て、その名前を持つものを選ぶ。
型の名前とレコードのフィールドの名前には、この順を使わない。

F# のモジュールの束縛とメンバーは、名前の後に型引数を書ける（`let swap<'a, 'b> (x: 'a) (y: 'b) = ...`、`member _.Id<'T>(x: 'T) = ...`。[ADR 0326](adr/0326-read-explicit-type-parameters-in-fsharp.md)）。
呼ぶ側に書いた型（`swap<int, string>`）は、書いた順に当て、`_` は推論に任せる。
数が合わなければ `` `swap` takes 2 type arguments, but 1 is written `` のエラーにする。型引数を書かない定義に型を書いた呼び出しでは、書いた型を読み飛ばす。
制約（`when` の後）は読み飛ばす。
型引数を書いた値（`let made<'T> : 'T list = ...`）は、参照するたびに計算する。
関数やクラスの中の `let` に型引数を書くと、`explicit type parameters are only allowed on the bindings of a module and on members` のエラーにする。

Scala 3、F#、OCaml、Idris 2、Koka のフロントエンドは、全ての記号をモジュールの完全な名前で修飾し、名前を全ての入力ファイルの公開の名前の表から解決する（[ADR 0052](adr/0052-module-qualified-symbols-and-import-resolution.md)）。
モジュールの名前は、Scala 3 では `package` の句と囲む `object`、F# では `namespace` と `module`、Idris 2 と Koka では `module` の見出し（無ければファイルの名前）、OCaml ではファイルの名前の頭を大文字にしたものである。
Koka では標準ライブラリを除き、親ディレクトリを持つファイルで宣言した名前がファイルパスの末尾と一致してそれより短いとき、パス成分列を正規モジュールパスとして衝突を防ぎ、`import` と `pub import` の末尾一致では共通ディレクトリが最長の最寄り候補を選ぶ（[ADR 0075](adr/0075-koka-short-module-headers-and-path-resolution.md)）。
関数と構築子の記号はモジュールの名前で修飾し、ラムダなど下ろしが作る名前は `<モジュール>__1f<入力の番号>_<名前>` の形にする。
ただし、OCaml の型の構築子とレコードの記号は、モジュールの名前を含まない（[ADR 0311](adr/0311-share-ocaml-constructors-by-name.md)）。

六つの言語のフロントエンドは、違う名前から、いつも違う記号を作る（[ADR 0281](adr/0281-give-every-source-name-its-own-symbol.md)）。
記号は、`.` か `/` で区切ったモジュールの名前の部品と、定義の名前を、順に `__` でつないだものである。
英数字と `_` だけでできていて、英字か `_` と英字で始まり、`__` を含まず、`_` で終わらない名前は、そのまま使う。
ほかの名前は、`0` の後に、次の表で一文字ずつ直したものを続ける。
記号の全体が数字で始まるときは、前に `_` を付ける。

| 文字 | 綴り | 文字 | 綴り | 文字 | 綴り |
| --- | --- | --- | --- | --- | --- |
| 英数字 | そのまま | `_` | `_u` | `'` | `_q` |
| `<` | `_lt` | `>` | `_gt` | `=` | `_eq` |
| `*` | `_st` | `+` | `_pl` | `-` | `_mn` |
| `/` | `_dv` | `$` | `_dl` | `:` | `_cl` |
| `\|` | `_br` | `!` | `_ex` | `&` | `_am` |
| `^` | `_ct` | `%` | `_pc` | `?` | `_hk` |
| `#` | `_ha` | `@` | `_at` | `\` | `_bs` |
| `~` | `_tl` | `.` | `_dt` | ほかの文字 | `_x<文字コードの 16 進>z` |

例えば、`Main` の `foo_bar` は `Main__foo_bar`、`x'` は `Main__0x_q`、`%%` は `Main__0_pc_pc`、`A_` の `x` は `_0A_u__x` である。

Haskell の下ろしが作る関数の記号は、基にした記号の後に `__1` と種類をつなぐ。

| 関数 | 記号 |
| --- | --- |
| ラムダ | `<モジュール>__1lam<n>` |
| 持ち上げた局所の関数 | `<モジュール>__1loc<n>_<直した名前>` |
| 文字列の定数 | `<モジュール>__1text<n>`、`<モジュール>__1addr<n>` |
| 再帰する辞書 | `<モジュール>__1dict<n>` |
| パターンシノニムの照合 | `<モジュール>__1match_<直した名前>` |
| 部分適用 | `<関数>__1pap<k>` |
| トップレベルの値の効果 | `<関数>__1effects` |
| 公開の包みの中身 | `<関数>__1inner` |
| `foreign import` の本体 | `<関数>__1ffi` |

構築子を作る関数の記号は、`_hs_mk_` の後に構築子の記号をつないだものである。
構築子のタグは修飾した名前から作り、組み込みの構築子（`None`、`Some`、`Just`、`Nil` など）のタグは変えない。
CLI は、全ての入力を構文解析し、各ファイルの公開の名前を集めて表を作ってから、各ファイルを下ろす。
F# のほかの言語では、修飾しない名前は、局所の束縛、同じモジュール、`import` と `open` で持ち込んだ名前、同じパッケージや名前空間のほかのファイル、組み込みの名前の順に探す。
同じ強さで二つのモジュールから持ち込んだ名前を使うと `ambiguous name` のエラーに、どこにも見つからない名前は `` <行>:<列>: unresolved name `<名前>` `` のエラーになり、推測した記号は出さない。
入力に無いモジュールを `import` や `open` で名指すと `` unknown module `<名前>` `` のエラーになる。
ただし、言語ごとに決めた標準のライブラリのモジュール（`scala.*`、`System.*`、`Prelude`、`Data.*`、`std/*` など）は、入力に同じ名前のモジュールが無ければ読み飛ばす（Koka と F# は埋め込んだソースにも無いときだけ）。
非公開の名前（Scala 3 と F# の `private`、Idris 2 の `export` の無い定義、Koka の `pub` の無い定義）は、ほかのモジュールから見えない。

Koka のフロントエンドは、下ろしの前に式の型を検査し、多重定義と暗黙の引数を型で選ぶ（[ADR 0061](adr/0061-koka-type-directed-overloads-and-implicit-parameters.md)）。
検査は、最上位の関数の型の宣言があればそれを使い、無ければ本体から推論して一般化し、効果の行は読み飛ばす。
修飾子を付けて定義した名前（`fun int/show`）は、修飾した名前（`int/show`）のほかに、修飾しない名前（`show`）の候補にもなる。
上の順で名前が最初に見つかったところに同じ名前の関数が複数あれば、すぐには `ambiguous name` にせず、引数の型と期待する結果の型に合う候補をちょうど一つ選ぶ。
二つ以上が合えば `ambiguous name` のエラーに、一つも合わなければ `` <行>:<列>: no overload of `<名前>` for `<型>` `` のエラーになる。
修飾した名前は、その修飾子に合うモジュールか修飾子の定義だけから選び、`x.f(...)` と `x.f` は、`f(x, ...)` と `f(x)` と同じに選ぶ。
呼び出しが `?name : T` の形の引数を与えなければ、呼び出しの位置で見える `name` のうち `T` に合う定義を同じ選び方で選んで渡し、選んだ定義の暗黙の引数も再帰的に選ぶ。
この再帰は 8 段までで、超えると `` implicit parameter `?<名前>` is nested deeper than 8 `` のエラーになる。
名前で照合する組み込みの関数は、ハンドラーの節の `resume` と `resume-shallow` だけである。
上の順で同じモジュールに候補があっても、どれも合わなければ、`import` したモジュールの候補からも選ぶ。
`default/` の修飾子を持つ定義（`default/show/println`）は、ほかに合う候補が無いときだけ選ぶ。
既定の値を持つ引数（`precision : int = -21`）を呼び出しが与えなければ、定義したモジュールが作る既定の値の関数を呼んで渡す。
`name = expr` の名前付き引数は `?name` と同様に通常の仮引数と既定値付き仮引数およびデータ構築子にも使え、名前付き引数を先に割り当ててから残りの位置引数を割り当て、省略した既定値フィールドも構築子の既定値関数から補う（[ADR 0076](adr/0076-koka-named-and-default-arguments.md)）。
引数は、名前の無いものを書いた順に、次に名前付きのものを書いた順に計算し、省いた引数の既定の値を最後に計算する。
既定の値の式からは、同じ一覧の前の仮引数が見える。
局所の関数と、関数を持つ値の呼び出しでも、名前のある引数を名前で、残りを順に渡す。
局所の関数が省ける引数を持てば、省いた引数の既定の値を、その関数の前に見える名前を使って計算する。
局所の関数は、使う所ごとに型の変数を決める。
関数を受ける引数（`fn(x) ...`、括弧の中の `{ ... }`、呼び出しの後ろに続く関数）の本体は、呼ぶ関数を選んだ後に、その引数の型で検査する。
`int`、`float64`、`bool`、`char`、`ssize_t` 以外の型（`int64` など）の二項演算子と、文字列の `++` 以外の演算子は、`(+)` のような名前の多重定義から型で選ぶ。
`int`、`float64`、`bool`、`char`、`string`、`ssize_t` の組み込みの演算は、関数の検査の終わりに決まった型の演算にする（[ADR 0309](adr/0309-use-checked-types-in-the-koka-frontend.md)）。
片方の引数だけの型が決まれば、もう片方も同じ型とする。
型の決まらない演算と、型検査が定義を選ばなかった演算は、`int` の演算で代えずに、下の `no operation for operator` のエラーにする。
標準のライブラリの中の、決まらない演算は、実行すると止まる式にする。
式の型が、それを使う所の型と違えば、エラー ``<行>:<列>: type mismatch: expected `<型>`, found `<型>` `` にする。
位置は、合わない式か引数の始まりで、引数の数が合わなければ呼び出しの始まりである。
型の分からない式は、どの型とも合うものとし、効果の型は比べない。
前置の演算子 `!` と `~` は、`!` が参照か局所の変数なら読み出し、`bool` なら否定とし、ほかは `(!)` か `(~)` の定義を引数の型で選んで呼ぶ（[ADR 0225](adr/0225-select-koka-operators-by-type.md)）。
Koka の `mask` は、処理の無い効果（`div`、`ndet`、`console`、`alloc`、`read`、`write`、`st`、`local`、`total`）だけを並べたとき、渡した関数か塊をそのまま動かす。ほかの効果を含む `mask` と `mask behind` は、最も内側の処理を飛ばせないので、コンパイルのエラーにする。
`parse-int` は、Koka 3.2.9 と同じ書式を読み、読めなければ `Nothing` を返す（[ADR 0312](adr/0312-follow-each-languages-numbers-and-bounds.md)）。
書式は、符号の後の十進の数字か、`0x` に続く（`hex` が真なら前置きの無い）十六進の数字で、数字の前の `_` を飛ばす。
十進では、`1.50e1` のように、値が整数になる小数部と指数も読む。
`int` の `^` と、`float64` の `%` と `^` も、同じく定義を選んで呼ぶ。`float64` の `^` は `extern` の表に無いので、実行すると `unsupported extern` で止まる。
計算を決められない演算子は、型検査のエラーか、下ろしのエラー `<行>:<列>: no operation for operator <演算子>` にする。
`float64` の `%` は、NaN の並びを除いて、全ての値で C の `fmod` と同じ値を返す。
型が決まらない二項演算子は `int` に決め打ちせず、[ADR 0061](adr/0061-koka-type-directed-overloads-and-implicit-parameters.md) の `ambiguous name`（または `no overload of`）のエラーにする（[ADR 0066](adr/0066-fix-koka-big-integer-patterns-indexing-and-untyped-operators.md)）。
`e[i]` の添字は `@index(e, i)` の、添字への代入 `e[i] := v` は `assign/@index`（`std/core/vector` の `local-var` と `ssize_t` では `unsafe-assign/@index`）の多重定義を型で選ぶ。
局所の `var` のベクトルへの代入 `v[i] := e` は、添字と `e` を計算し、範囲を確かめた後に、ベクトルを変数から取り出し、`ArrayUnshare` を当てて書き、変数に戻す（[ADR 0316](adr/0316-assign-through-mutable-fields.md)）。
ほかから見えるベクトルは変わらず、その変数だけが指すベクトルは写さない。
`local-var` 型の引数は、局所の `var` と同じに、セルとして読み書きする（[ADR 0316](adr/0316-assign-through-mutable-fields.md)）。
構造体の値への呼び出し `s(k = 3)` は、`s` を一度だけ計算し、書いた欄だけが違う新しい値を作る。
構築子が一つの型ごとに、値と全ての欄を受ける `<型>/@copy` を作り、省いた欄の既定の値を元の値の欄にする。
`ref` の欄は、写しと元が同じ `ref` を指す。
名前の無い引数での呼び出しは、型の不一致のエラーにする。
16 進の浮動小数点数リテラルは、有限の値なら Koka 3.2.9 と同じビット列になる（[ADR 0227](adr/0227-round-hexadecimal-float-literals-once.md)）。
桁を集めた整数が `2^63` より小さければ最も近い値に丸め、`2^63` 以上なら 53 ビットより下を切り捨て、`2^e` を掛けた結果が非正規化数なら、もう一度最も近い値に丸める。
`0x1.8` のように `p` は省ける。範囲を超える値は、エラーにせず無限大にする。
大きな整数のリテラルのパターン（`BigIntLit`）は、等しい正確な整数にだけ当たるよう等値検査に下ろす。
`pub alias` 宣言は `%alias:` として `NameEnv` へ書き出し、型検査器は同じモジュールと読み込み先の型エイリアスを上限 32 段まで展開して単一化し、循環時は `cyclic type alias` のエラーにする（[ADR 0074](adr/0074-koka-type-alias-expansion.md)）。

Koka のフロントエンドは、標準のライブラリを、実行ファイルに埋め込んだ koka-lang/koka `6ae3355` の `lib/std` のソース（`languages/koka/lib/`、Apache License 2.0、`NOTICE`）から下ろす（[ADR 0058](adr/0058-koka-standard-library-from-source-and-top-level-values.md)）。
埋め込むのは `std/core`、`std/num`、`std/os`、`std/data`、`std/time`（構文解析できない `timezone` と `ut1` を除く）と `std/text/parse` である。
プログラムは、`std/core` を除く全てのモジュールが暗黙に `import` する `std/core` と、入力が `import` したモジュールを、推移的に得る。
入力に同じ名前のモジュールがあれば入力を使い、埋め込んだソースにも入力にも無い `std` のモジュールだけを上の決まりで読み飛ばす。
`pub import` は持ち込んだモジュールの公開の名前を再び公開し、その名前は [ADR 0061](adr/0061-koka-type-directed-overloads-and-implicit-parameters.md) の多重定義の候補になる。
ライブラリの定義は、入力を下ろした後に、呼ばれるものだけを、推移的に、そのモジュールの文脈で下ろす。
`struct` は頭を大文字にした名前の構築子（`yield-context` は `YieldContext`）を定義し、構築子が一つの型の名前の付いたフィールドは `<型>/<フィールド>` の取り出しの関数になる。
複数の構築子を持つ `type` では、同じ名前の明示定義が無ければ各構築子に判定関数 `is-<先頭小文字化名>`（`Nil` に `is-nil` など）を自動生成する（[ADR 0078](adr/0078-koka-constructor-tester-predicates.md)）。
`std/core/types` のリスト、`maybe`、組の構築子は、組み込みの構築子のタグを使う。

Koka のコンパイラは、標準ライブラリの構文解析を省くため、前もって作った構文木を `languages/koka/trees/` から実行ファイルに埋め込む（[ADR 0484](adr/0484-embed-library-syntax-trees-in-four-frontends.md)）。
`std/core/list` の木は `trees/std/core/list.cst` で、モジュールごとに一つ置く。`std/text/parse` の木は、`starts-with` を置き換えた後の文から作る。
木は、文法が返したままの形で、[ADR 0257](adr/0257-build-haskell-library-trees-after-cpp.md) の形式で書く。関数の引数に書いた `_+_` や `_+1` のような式を無名関数に展開する処理は、木を読んだ後に行う。
木を読むのは、形式の版、書き出すコードの版、libpeghs の版、文のハッシュ、文法のハッシュが、全て今の値と同じときだけで、ほかのときは文を構文解析する。
`scripts/fetch-lang-libs.sh` の Koka のコミット、`std/text/parse` の置き換え、文法、libpeghs の版のどれかを変えたら、`sh scripts/fetch-lang-libs.sh koka` でソースを取得し、`languages/koka` で `cargo run --example gen_library_trees` を動かして木を作り直す。
読んだ木は、一つのプロセスの中でだけ共有し、ファイルには保存しない。
作り直しを忘れてもコンパイルの結果は変わらず遅くなるだけで、CI の試験 `adr0484_i1_trees_match_the_sources` が失敗する。

埋め込んだソースの `extern` は、修飾した Koka の名前（`std/core/int/int-add`）で `languages/koka/src/externs.rs` の表を引き、mimoid の組み込みの演算を組み合わせた関数に下ろす。
`std/os/path` の `partsep` は `/`、`pathsep` は `:` である。
`homedir` は環境変数 `HOME` の値で、無ければ `.` である。
`tempdir` は `TMPDIR`、`TMP`、`TEMP` のうち初めに見つかった値で、どれも無ければ `/tmp` である。
この二つは、呼ぶプログラムだけがホストの効果 `rt_env_into` を宣言する。
`realpath`、`cwd`、`app-path` の `extern` は表に無い。
表に無い `extern` もコンパイルでき、呼ばなければ何も起きない。
呼ぶと、`` unsupported extern `<名前>` `` の行を標準出力に書き、`__unsupported` で止まる（[ADR 0107](adr/0107-ocaml-koka-external-decl-lowering.md)、[ADR 0259](adr/0259-stop-on-unsupported-externals.md)）。
`try` と `finally` のハンドラーは実行しない。
入力のファイルの `extern`（`ExternDecl`）は、引き続き `unsupported declaration` として扱う（[ADR 0090](adr/0090-koka-user-extern-and-fixed-int-interop-boundary.md)）。
`std/core/types` の `cctx` 関連 `extern`（`cctx/empty`、`cctx/(++.)`、`cctx/(++)`、`@cctx-create`、`@cctx-extend`、`@cctx-compose-extend` 等）は、破壊的再利用を行わない純粋な構成適用関数として組み込み表から下ろす（[ADR 0090](adr/0090-koka-user-extern-and-fixed-int-interop-boundary.md)）。
`std/core/hnd` の `yielding` は常に偽であり、ハンドラーは [ADR 0012](adr/0012-general-handle-branches-and-dynamic-effects.md) のハンドラーに下ろす。
`finally(fin, action)` は Koka のソースから下ろさず、`action` が正常に戻るときと例外で抜けるときの両方で `fin` を一度だけ呼び、例外で抜けるときは `fin` の後に同じ例外を投げ直す（[ADR 0065](adr/0065-koka-int-finally-and-float-show-match-koka.md)）。

Koka の `with e` は、同じ塊の残りを関数にし、`e` の最後の引数として渡す（[ADR 0327](adr/0327-read-remaining-koka-expression-forms.md)）。
`e` が呼び出しなら、その引数に足す。`e` を囲む括弧は外して見る。
ほかの式なら、`e` の値を、残りの関数だけを引数にして呼ぶ。
`with x <- e` と `with x = e` では、残りの関数が `x` を受け取る。`x` に書けるのは、名前か `_` だけである（ほかは `` unsupported pattern in `with` ``）。
残りの中の `return` は、残りの関数だけから抜ける。

次の形は、右の形と同じ意味である。

| 形 | 同じ意味の形 |
| --- | --- |
| `val p = e1 in e2` | `{ val p = e1; e2 }` を塊として計算した値 |
| 式の位置の `{ … }`（`({ … })` など） | `fn() { … }` |
| `[p1, …, pn]` のパターン | `Cons(p1, … Cons(pn, Nil))` |

`ctx e` は、`e` の中の `hole` を穴として残した値を作る。
穴までの道の横にある引数は、`ctx` を計算するときに、書いた順に一度だけ計算する。
値は、穴に入れる値を受け取って、穴までの構築子を作るクロージャである。同じ `ctx` を何度使っても、前の結果は変わらない。
穴は一つだけで、構築子（組とリストの式を含む）の引数の中だけに置ける。
欄の順でない名前つきの引数や、既定値のある欄を持つ構築子の引数には置けない。
どれも `` `ctx` needs exactly one `hole`, under constructors only `` のエラーにし、`ctx` の外の `hole` は `` `hole` outside `ctx` `` のエラーにする。

構築子のパターンは、初めに名前の無い引数を前の欄から当て、次に名前の付いた引数（`Pt(a, z = c)`）を残りの欄に当てる。
書かなかった欄は、どの値にも合う。

| 誤り | 文面 |
| --- | --- |
| 残った欄に無い名前 | `` `Pt` has no field `q` left to match `` |
| 同じ欄を二度書く | `` field `x` is matched more than once `` |
| 引数が多い | `` `Pt` has 3 fields, but 4 patterns are written `` |

ハンドラーは、`with`、`handle(action) { 節 }`、関数の値になる `handler { 節 }` の三つの形で書ける（[ADR 0328](adr/0328-run-koka-finalizers-when-an-operation-does-not-resume.md)）。
`handler { 節 }` は、`action` を受け取り、`with handler { 節 }` の下で呼ぶ関数である。
節は次の順に走る。

| 順 | 走るもの | 例外を投げたとき |
| --- | --- | --- |
| 1 | `initially(0)` | `finally` は走らない |
| 2 | `val` の節の右辺。書いた順に、操作を読む回数によらず一度だけ | `finally` が走る |
| 3 | 本体 | `finally` が走る |
| 4 | `return` の節 | `finally` が走る |
| 5 | `finally` | 残りの外側の後始末の後に、その例外が外へ出る |

操作の節が無いハンドラーも書ける。
二つ目の `finally` か `initially` の節は、`` a handler has more than one `finally` clause `` の形のエラーにする。

操作が再開せずに抜けるとき、操作の所からそのハンドラーまでの、途中の後始末（`finally` の関数と節）は、内から外へ一度ずつ走る。

| 節 | 節の本体と後始末の順 |
| --- | --- |
| `final ctl` | 途中の後始末の後に、節の本体 |
| 再開しない `ctl` の枝 | 節の本体の後に、途中の後始末 |
| 再開する前に例外を投げた `ctl` の節 | 途中の後始末の後に、その例外が外へ出る |
| 再開しない `raw ctl` の枝 | 途中の後始末は走らない |

後始末が例外を投げると、残りの後始末の後にその例外が外へ出て、`final ctl` の節の本体は走らない。
再開した先が抜けたときの値は、抜けた操作を扱うハンドラーの、最も内側の `resume` の値になる。
`try` は、抜けることを捕まえない。
`fun` の節が投げた例外は、操作の所を通らずにハンドラーの外へ出るので、途中の後始末と `try` は動かない。

`ctl` か `final ctl` で宣言した操作は、値を包む構築子か、抜けることを表す `Unwind` を返し、操作の所が `Unwind` を例外として投げる。
`Unwind` は、ハンドラーを置くたびに新しく作る印を持ち、同じ印のハンドラーが受け取る。
印は、プログラムの入口が置くハンドラーが数える。

通常の `ctl` 節にある直接の `resume` が同じ節内で逐次実行される場合は、再呼出し可能な閉包として保持し、各再開を同じ操作直後から実行する（[ADR 0408](adr/0408-allow-sequential-koka-resumption-in-ordinary-clauses.md)）。
外側の共有セルは自動で巻き戻さず、再開前の経路で再開せずに終了または例外を送出する場合は途中の `finally` を実行する。

次の節は、`<行>:<列>` の付いたエラーにする。

- 関数の値（`fn`、局所の関数、引数の `{ … }`、`with` の後の部分）の中の `resume`（`finally` 節のない節の末尾で返す閉包の中を除く）。
- `fun` か `val` で宣言した操作の、`resume` で終わらない枝を持つ節と、`final ctl` の節。

埋め込んだ標準のライブラリの節のうち未対応のものは、エラーにせず、走らせた所で同じ文面を書いて止まる。
`std/text/parse` の `parse` は `ctl pick` による逐次再開で動き、`starts-with`、`||`、`choose`、`optional`、`many` と、これを使う `std/os/path` の `path` も動く（[ADR 0327](adr/0327-read-remaining-koka-expression-forms.md)、[ADR 0408](adr/0408-allow-sequential-koka-resumption-in-ordinary-clauses.md)）。

`std/core/exn` の `throw-exn` は mimoid の例外を投げ、`final ctl throw-exn` の節はそれを捕まえる。
捕まえない例外は、`uncaught exception: <文面>` と改行を標準出力に書き、終了コード `1` で終わる（[ADR 0308](adr/0308-stop-when-no-pattern-matches.md)）。
どの枝にも合わない `match` と、合わない `val` と引数のパターンは、`std/core/exn` の `error-pattern` と同じ例外を投げる。
文面は `<モジュール>(<行>,<桁>): <定義の名前>: pattern match failure` で、桁は行の始めからのバイトの数で数え、二文字に足りなければ左に空白を置く。
`lazy match` の桁は、`match` の桁である。
定義の名前は、照合を囲む一番内側の `fun` か `val` の名前で、後に文が続く式の文の中では `_` になる。
`int` は常に mimoid の正確な整数（`ExactInt`）である（[ADR 0065](adr/0065-koka-int-finally-and-float-show-match-koka.md)）。上限の無い Koka の `int` と違い、絶対値が `2^32` ビットを超える計算は失敗 `6` で止まる（[ADR 0185](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md)）。
`int` の演算は、正確な整数の演算と `__exact_*` の組み込みに下ろす。
加減乗除、剰余、`abs`、`is-odd`、`show`、`count-digits`、`is-exp10` は、引数と正しい結果が限りの内なら、途中の計算で限りを超えて止まることはない（[ADR 0172](adr/0172-fix-koka-exact-integer-edges.md)）。
`int` を `int64`、`int32`、`ssize_t`、`char` などに変える `extern` は、値を 64 ビットの範囲に丸めてから渡し、それらから `int` を返す `extern` の結果は正確な整数にする。
`int` の `/` と `%` は、`std/core/int` の `(/)` と `(%)` と同じユークリッドの除算であり、0 での除算は商が 0、余りが割られる数になる。
`pow(i, e)` は、`e` が 0 なら 1、`i` が 0 か 1 なら `i`、`i` が -1 なら `e` の偶奇で 1 か -1 を返し、ほかの `i` では、負の `e` に 0 を返す（[ADR 0172](adr/0172-fix-koka-exact-integer-edges.md)）。
`mul-exp10(i, n)` は `i * 10^n` を返す。`n` が負なら、`|i|` を `10^(-n)` で割った商を `q` として、`i` が正なら `q`、負なら（割り切れるときも）`-q - 1` を返す。`i` か `n` が 0 なら `i` を返す（[ADR 0172](adr/0172-fix-koka-exact-integer-edges.md)）。
`int` から `float64` への変換は止まらず、絶対値が `2^1024` 以上なら、符号に合う無限大を返す（[ADR 0172](adr/0172-fix-koka-exact-integer-edges.md)）。
`int64` の演算は 64 ビットで、`int32` の演算は 32 ビットで折り返す。
`float64` の `show-fixedx` と `show-expx` は、koka-lang/koka `6ae3355` の `kk_double_show_fixed` と `kk_double_show_exp` と同じ文字列を返す（[ADR 0065](adr/0065-koka-int-finally-and-float-show-match-koka.md)）。
精度が負のときは、読み戻すと元の値になる最短の指数表記の桁を使い、値の 2 進の正確な値を正確な整数で偶数への丸めをする。

最上位の `val x = e` は、引数を持たない関数 `x` として名前を持つ。
入口（`main`）を持つプログラムでは、入口が `main` の前に、入力の全ての `val` と、プログラムが読むライブラリの `val` の右辺を、モジュールの依存の順と宣言の順に、ちょうど一度だけ評価する。
`val` は、入口が置く末尾で再開するハンドラーの操作で読み、入口のほかの関数は外へ公開しない。
入口から届かない関数は、型を検査した後に除く。
入口を持たないプログラムでは、`val` を読むたびに右辺を評価し、右辺が純粋でない `val` を読む式は `` <行>:<列>: unsupported expression `<名前>` `` のエラーになる。
右辺が純粋とは、`fn`、ハンドラー、`with`、`var`、局所の関数を含まず、右辺の名前が全て、構築子、`True`、`False`、または同じモジュールの定義のうち効果の無い（`total` の）結果の型を宣言した関数か `extern`、同じく純粋な `val` であることである。

OCaml の型の構築子は、名前と引数の数で決まり、どの型のものでも同じ値になる（[ADR 0311](adr/0311-share-ocaml-constructors-by-name.md)）。
そのため、型が違う同じ名前の構築子を選び分けることは無く、構築子が `open` されていなくてもよい（[ADR 0054](adr/0054-ocaml-constructors-from-other-modules-without-qualification.md)）。
入力の型と、標準ライブラリの公開の型のどれにも無い名前は、`` unresolved name `<名前>` `` のエラーになる。
修飾した名前 `M.C` は、`M` の型だけを探す。
引数の数は、書いた形で決める。

| 書いた形 | 引数の数 |
| --- | --- |
| `C` | 0 |
| `C e`（`e` は組の形でない） | 1 |
| `C (e1, …, en)` | `n` 個の `C` があれば `n`、引数一つの `C` だけがあれば 1 |
| パターン `C _` | 1 以上のどの数にも合う |

引数 `n` 個（`n` は 2 以上）の `C` と、`n` 個の組を受けうる引数一つの `C` の両方が、入力と標準ライブラリの公開の型にあるときは、`n` 個の `C` も、`n` 個の組一つを引数に持つ値になる（[ADR 0330](adr/0330-hold-ocaml-constructor-arguments-in-one-tuple.md)）。
どちらの `C` も同じ値になるので、`C (e1, …, en)` と、パターンの `C (p1, …, pn)` に、修飾した名前も注釈も要らない。
標準ライブラリの側の `C` と、型の構築子と値を共有する例外も、同じ形になる。
式の中のモジュールの型も、入力の型に数える。
この形は、プログラムの全ての入力を見て決まる。リストの `::` は、この形にしない。

OCaml の例外と、`type t += X` で足した構築子は、宣言ごとに違うものである。
式の `C` が、見える例外と型の構築子の両方に当たれば、修飾した名前か注釈で決め、`raise`、`raise_notrace`、`Printexc.raise_with_backtrace` の引数では例外を選ぶ。
どれでも決まらなければ、`` `C` is both an exception and a constructor; write its type, as in `(C : exn)` `` のエラーになる。
同じ名前と引数の数の例外がほかに無い例外は、型の構築子と値が同じなので、選ばなくてよく、エラーにもならない。標準ライブラリの `Exit` と `Not_found` も、これに当たる。
`try` の腕と `exception` のパターンは例外だけに、ほかのパターンは例外と型の構築子の両方に合う。
型の構築子と値が同じ例外が、見える例外とは別にあるときは、ほかのパターンも同じエラーになる。

OCaml の違う構築子、レコード、例外の名前のハッシュが同じになれば、`` `<名前>` and `<名前>` have the same tag; rename one `` のエラーになる。

OCaml、F#、Idris 2、Scala 3 のフロントエンドは、入れ子のモジュールと名前空間を下ろす（[ADR 0056](adr/0056-nested-modules-and-namespaces-in-language-frontends.md)）。
下ろす形は、OCaml の `module M = struct ... end` と `module M : S = struct ... end`、F# の `namespace`（一つのファイルに複数、`namespace rec`、`namespace global`）と入れ子の `module M =`、Idris 2 の `namespace N`、Scala 3 の `object` の中の `object` と `package a { ... }` である。
入れ子のモジュールの完全な名前は、外のモジュールの完全な名前に入れ子の名前を足したもので、中の定義の記号と構築子のタグはこの名前で修飾する。
F# の `namespace` も `module` の見出しも無いファイルは、ファイル名の語幹の先頭を大文字にした名前のモジュールになる。
F# のほかの言語では、修飾しない名前は、今いるモジュールから外側のモジュールへ順に探し、内側の名前が外側の名前を隠す。
F# のほかの言語では、修飾した参照 `N.f` の `N` は、今いるモジュールから外側へ順に入れ子のモジュールを探してから、上の順で探す。
入れ子の中の `open` と `import` は、その入れ子の終わりまで効く。
Idris 2 の同じファイルの二つの `namespace` が同じ名前を定義し、修飾せずに使うと `ambiguous name` のエラーになる。
Idris 2 の同じファイルの、使う場所を囲まない一つの `namespace` の関数が、`interface` のメソッドと同じ名前を持つときは、使う場所の型と実装の有無で一つに決める。
一つに決まらなければ、`ambiguous name` のエラーになる。
F# の `[<AutoOpen>]` を付けた `module` は、外の `namespace` か `module` を `open` すると一緒に `open` され、同じ名前空間のほかのファイルからは `open` せずに使える。
OCaml の `include M` は、`M` が入力か入れ子のモジュールなら `M` の公開の名前を今のモジュールの名前として `M` の記号のまま持ち込み、`include struct ... end` は中の定義を今のモジュールに直接書いたものとして下ろす。
OCaml のシグネチャと F# の `[<RequireQualifiedAccess>]` は、公開の範囲と修飾の強制に使わない。
OCaml の `module rec` と第一級のモジュールは、下ろせない宣言のまま残る。

OCaml のフロントエンドは、標準のライブラリを、実行ファイルに埋め込んだ ocaml/ocaml のリリース `5.5.2`（`c7b6787`）の `stdlib/` のソース（`languages/ocaml/lib/`、リンクの特例を付けた GNU LGPL 2.1、`NOTICE`）から下ろす（[ADR 0064](adr/0064-ocaml-standard-library-from-source-and-local-opens.md)）。
埋め込むのは、選んだライブラリが名指すモジュールと、`CamlinternalLazy` や `Sys`、`Format`（最小実装）などの標準モジュールであり、`Printf`、`Scanf`、`Effect` は埋め込まない。
プログラムは、全てのモジュールが暗黙に `open` する `Stdlib` と、入力が名指すモジュールを、推移的に得る。
入力に同じ名前のモジュールがあれば入力を使い、[ADR 0052](adr/0052-module-qualified-symbols-and-import-resolution.md) の `STDLIB_MODULES` による読み飛ばしは、埋め込んだソースに無いモジュールにだけ当てはめる。
ライブラリの定義は、入力を下ろした後に、呼ばれるものだけを、推移的に、そのモジュールの文脈で下ろす。
`Printf.printf` と `Printf.sprintf` などの書式の関数は、名前で照合して下ろす。

OCaml のコンパイラは、標準ライブラリの構文解析を省くため、前もって作った構文木を `languages/ocaml/trees/` から実行ファイルに埋め込む（[ADR 0484](adr/0484-embed-library-syntax-trees-in-four-frontends.md)）。
`List` の木は `trees/List.cst` で、モジュールごとに一つ置く。mimoid が書いた `Format` と `Mimoid_printf` の木も置く。
木は、文法が返したままの形で、[ADR 0257](adr/0257-build-haskell-library-trees-after-cpp.md) の形式で書く。
木を読むのは、形式の版、書き出すコードの版、libpeghs の版、文のハッシュ、文法のハッシュが、全て今の値と同じときだけで、ほかのときは文を構文解析する。
`scripts/fetch-lang-libs.sh` の OCaml のコミット、mimoid が書いた二つのモジュール、文法、libpeghs の版のどれかを変えたら、`sh scripts/fetch-lang-libs.sh ocaml` でソースを取得し、`languages/ocaml` で `cargo run --example gen_library_trees` を動かして木を作り直す。
作り直しを忘れてもコンパイルの結果は変わらず遅くなるだけで、CI の試験 `adr0484_i1_trees_match_the_sources` が失敗する。

`Printf` と `Format` の書式は、OCaml 5.5.2 のコンパイラと同じ規則で読む（[ADR 0256](adr/0256-follow-ocaml-printf-formats.md)）。
次の変換に、フラグ、幅、精度、`*` を、OCaml が許す組み合わせの全てで付けられ、結果は OCaml と同じ文字列になる。

| 変換 | 扱い |
| --- | --- |
| `%d`、`%i`、`%u`、`%x`、`%X`、`%o` と、`l`、`n`、`L` を付けたもの | 整数。負の数を `%u`、`%x`、`%X`、`%o` で書くと、型の幅（`int` は 63 ビット、`%l` は 32 ビット、ほかは 64 ビット）の符号の無い数になる |
| `%f`、`%F`、`%e`、`%E`、`%g`、`%G`、`%h`、`%H` | 小数。正確な 10 進の値を求めて丸めるので、どのターゲットでも同じ結果になる。`nan` には符号を付けない |
| `%s`、`%S`、`%c`、`%C`、`%b`、`%B` | 文字列、文字、真偽 |
| `%a`、`%t` | `sprintf`、`ksprintf` では関数が返す文字列を入れ、出力先のある関数では、出力先を渡して順に呼ぶ |
| `%%`、`%@`、`%!`、`%,` | `%`、`@`、何もしない、何もしない |

値は、書いた順に一度だけ計算する。
値が足りないときは、残りの値を受け取る関数を返し、多いときは、作った結果に残りの値を渡す。

`Format` の書式では、`@.` と `@\n` を改行に、`@@` を `@` にし、`@?` は何も出さない。
箱と折り返しの指示（`@[`、`@]`、`@,`、`@ `、`@;` など）、`%(…%)`、`%{…%}`、読み込み用の変換（`%[`、`%r`、`%_d` など）、`Format.asprintf` と `Format.kasprintf` の `%a` と `%t` は、作らない。
これらを含む書式を実行すると、`` unsupported format `<変換>` in `<関数>` `` と書いて、捕まえられない失敗で止まる。
OCaml が拒む書式は、`` <ファイル>:<行>:<列>: invalid format `<書式>` `` のコンパイルのエラーになる。
実行の時に決まる書式も、コンパイルのエラーになる。

幅、精度、小数の変換は、`camlinternalFormat.ml` の関数を写した `languages/ocaml/src/mimoid_printf.ml` にあり、使うプログラムだけに入る。
`string_of_float` が使う `caml_format_float` と、`caml_hexstring_of_float` も、この関数で作る。

同じモジュールで同じ名前を二度以上定義する最上位の `let` は、定義ごとに別の記号を持つ。

OCaml の最上位の束縛と式は、書いた順に、一度ずつ実行する（[ADR 0285](adr/0285-run-ocaml-top-level-bindings-once.md)）。
最上位の値は CAF（[ADR 0162](adr/0162-caf-global-thunk-cells.md)）であり、自分の番に計算し、後の参照は同じ値を読む。
定数、引数の無い構築子、何も捕まえない関数は、CAF にせず、引数の無い関数のままにする。
`let (a, b) = e` などのパターンの束縛は、`e` を一度計算して合わせ、各変数をそこから取り出す。
`let rec` の関数でない値は、組の全てを一つの CAF で作る。
`module M = struct ... end`、`include struct ... end`、ファンクタの適用は、書いた位置で中を実行し、ファンクタの値は適用ごとに別である。
式の中の `let module M = struct ... end` の値は、参照するたびに計算し、中の `let () = ...` と `let _ = ...` は実行しない。
標準ライブラリの値も CAF だが、初めに参照したときに計算し、標準ライブラリの `let () = ...` と `let _ = ...` は実行しない。

`mimoid_entry` は、使われるファイルを先に、使うファイルを後に実行する。
使う関係の無いファイルは、入口のほかをコマンドに並べた順に、入口を最後に実行する。
使うとは、ソースにほかの入力のモジュールの名前が出ることであり、同じファイルで宣言したモジュールやファンクタの引数を指す名前は数えない。
ファイルが互いに使うときは、`cyclic dependency between files: a.ml -> b.ml -> a.ml` の誤りにする。
捕まえない例外が起きると、そこで止まり、後の束縛は実行しない。
`--export` を付けると、挙げた記号だけを公開し、その関数を初めに呼んだときに、最上位を一度だけ実行する。
例外で終わった実行は数えず、次の呼び出しで初めからやり直す。

最上位の値と関数の名前は、その式より前に書いた束縛、`open`、`include` のうち、その名前を持つ最も後のものを指し、`let rec` の組では組の名前を先に見る。
前に無ければ、囲むモジュール（内側のモジュールより前に書いたものだけ）、`Stdlib` の順に探す。
ファンクタの本体の名前は、ファンクタの定義より前に書いたものを指す。

OCaml の `mutable` のフィールドの欄は参照のセルを持ち、`e1.f <- e2` は、`e1`、`e2` の順に評価してセルに書く（[ADR 0277](adr/0277-assign-ocaml-mutable-fields.md)）。
`{ e with ... }` は可変フィールドのセルを作り直し、パターンは読んだ時点の値に合わせる。
`ref` の値はセルそのものであり、`r.contents` は `!r` と同じである。
`mutable` でないフィールドへの代入は `` unsupported assignment `...` `` の誤りになる。
フィールドの読み書き、`{ e with ... }`、レコードのパターンは、そのフィールドを全て持つプログラムの全ての型（ほかのファイル、入れ子のモジュール、標準ライブラリを含む）を候補にし、値のタグでフィールドの組を見分ける（[ADR 0287](adr/0287-use-ocaml-records-from-other-files.md)）。
レコードの値は、フィールドを名前の順に持つ（[ADR 0311](adr/0311-share-ocaml-constructors-by-name.md)）。フィールドの組が同じ型の値は、宣言の順が違っても同じである。
同じ組の型のどれかで `mutable` のフィールドは、その組の全ての型で、欄に参照のセルを持つ。
`contents` だけを持つレコードの値は、`ref` と同じセルである。
修飾した名前 `M.f` は、候補を `M` の型に絞る。
入力に `m.mli` があり、レコードの型を `type t` とだけ書いていれば、`M` の外からはその型のフィールドが見えない。入れ子のモジュールのシグネチャは、フィールドを隠さない。
候補が無ければ、誤りになる。
レコードを作る式 `{ a = 1; c = 2 }` は、フィールドの組が全て一致する型が、入力か標準ライブラリに一つでもあれば、その値を作る。型が `open` されていなくてもよい。
一致する型が無ければ、`` no record type has exactly the fields `a`, `d` `` の誤りになる。
`assert e` は、`e` が偽なら `Assert_failure (ファイル, 行, 桁)` を投げる。
どの腕にも合わない `match` と `function`、合わない `let` と引数のパターンは、`Match_failure (ファイル, 行, 桁)` を投げる（[ADR 0308](adr/0308-stop-when-no-pattern-matches.md)）。
桁は、行の始めからのバイト数である。
位置は、次の表のとおりで、`ocamlopt` と同じである。

| 形 | 位置 |
| --- | --- |
| `match` | 式の始め。その式だけを囲む括弧か `begin` があれば、いちばん外の括弧の始め |
| `function` | `function` の語 |
| 式の中の `let p = e in`。`p` は一つだけで、`Some`、`::`、`()` などの構築子を含み、属性が無い | `match` と同じ |
| ほかの `let` | パターンの始め。`(p : t)` では `p` の始め |
| 関数の引数 | 引数の始め。ラベルがあれば、ラベルの始め |

`s.[i]` は `String.get s i` と同じで、範囲の外では `Invalid_argument "index out of bounds"` を投げる。
`a.(i)` は `Array.get a i`、`a.(i) <- v` は `Array.set a i v` と同じで、範囲の外では同じ例外を投げ、配列を変えない（[ADR 0286](adr/0286-compare-ocaml-values-by-structure.md)）。
評価の順は `a`、`i`、`v` である。
`Array.unsafe_get` は範囲の外で `0` を返し、`Array.unsafe_set` は何もしない。

`=`、`<>`、`<`、`<=`、`>`、`>=`、`compare` と、同じ意味の `external` は、値を構造と中身で比べる（[ADR 0286](adr/0286-compare-ocaml-values-by-structure.md)）。
型の分からない値は、動かしたときにヘッダーの札で種類を見分けて比べ、整数とみなすことは無い。
両辺が即値なら、その場で整数として比べる。
小数は数として比べるので、`0.0` と `-0.0` は等しい。
`nan` は、演算子ではどの値とも順が無く、`<>` だけが真になる。`compare` では、`nan` どうしは等しく、ほかの全ての数より小さい。
文字列と `Bytes` は辞書の順、配列は長さ、要素の順、参照のセルは中身で比べる。
構築子は、引数の無いもの、引数のあるものの順で、それぞれの中では型の宣言の順であり、同じ構築子なら引数を左から比べる。
関数に着くと `Invalid_argument "compare: functional value"` を投げる。`compare` は、同じ値どうしなら中を見ずに `0` を返す。
違う例外の順は、札（名前のハッシュ）の順である。OCaml では作られた順に付く番号で決まるので、この順に頼るプログラムの結果は違うことがある。
求め終えた遅延の値は中の値で比べる。求めていない遅延の値と、求めた結果が例外だった遅延の値に着くと、求めずに、関数と同じ例外を投げる。
レコードは、宣言の順にフィールドを比べる。
同じ名前の二つの構築子か、同じ組のフィールドの順が、型によって違うときは、その二つの順を求めたところで、`` the order of `M` and `N` differs between types `` と書いて、捕まえられない失敗で止まる（[ADR 0311](adr/0311-share-ocaml-constructors-by-name.md)）。
違うフィールドが一つだけのレコードは、止めずに比べる。
`=` と `<>` は止まらない。ただし、フィールドの順が型によって違い、値の違うフィールドと、関数を含むフィールドの両方があるレコードでは、同じ文面で止まる。
`a == b` は、即値かアドレスが同じときと、同じ引数の無い構築子のときに真になる。小数と分かる値は、数として比べる。
比較の関数は、リンクするプログラムが作るか、パターンに書く構築子だけを扱い、比較を使わないプログラムには入らない。
`--export` で公開した関数に C から小数を渡すときは、ヘッダーに小数の札を持つ値にする。印の無いビットの並びは、整数と見分けられない。

`lazy e` は、`e` を初めて使うときに一度だけ求める値を作る（[ADR 0298](adr/0298-delay-lazy-values-in-the-strict-frontends.md)）。
`e` が定数、変数、関数なら、`Lazy.from_val e` と同じく、すぐに求めた値になる。
使うのは `Lazy.force`、`Lazy.force_val`、パターン `lazy p` で、入れ子の遅延の値は一段ずつ求める。
`e` が例外で終わると、使うたびに同じ例外を投げ、`e` は求めなおさない。
`Lazy.is_val` は、値を求め終えたときだけ真になる。
標準ライブラリの `Lazy` のうち、`force`、`force_val`、`from_fun`、`from_val`、`is_val` は、埋め込みのソースの代わりに、フロントエンドが下ろす。
`let rec` の値は、`lazy` の中で互いを使える。
OCaml との違いは、次の三つである。

- 求める途中で自分の値を求めると、`Lazy.Undefined` を投げずに、`ocaml: a lazy value needs its own value (CamlinternalLazy.Undefined)` と標準エラーに書いて止まる。終了コードは `70` で、`try` では受けられない。
- OCaml は、`lazy (1, 2)` のような小さな組や構築子も、すぐに求めた値にする。ここでは使うときに求めるので、`Lazy.is_val` の結果が違う。
- 求め終えた値と求めていない値を `=` で比べると、OCaml は偽を返すことがある。ここでは `Invalid_argument "compare: functional value"` を投げる。

パターン `'a'..'z'` は、両端を含む文字の範囲に合い、`'z'..'a'` も同じ範囲である。
`match e with ... | exception p -> ...` の例外の腕は、`e` が投げた例外だけを受け、腕の本体と `when` の条件が投げた例外は受けない（[ADR 0278](adr/0278-match-exceptions-in-ocaml.md)）。
値と例外をいちばん外の `|` でつないだ腕は、どちらの場合にも選ばれ、本体のコードは二つになる。
`try` のどの腕にも、`match` のどの例外の腕にも合わない例外は、同じ値のまま外へ投げ直す。
例外の腕だけの `match` は、`match without a value case` の誤りにする。

出力の `external` は、書く先の番号が `2` なら `rt_hput_bytes` で標準エラー出力に、ほかなら `rt_putstr` で標準出力に書く（[ADR 0279](adr/0279-write-ocaml-stderr-and-exit-codes.md)）。
`prerr_string`、`Printf.eprintf`、`Format.eprintf` などは、番号 `2` に書く。
書いたバイトはためず、`flush` は何もしない。
`--export` のライブラリは、公開した関数が標準エラー出力に書くときだけ `rt_hput_bytes` を取り込む。

プログラムは、次の終了コードで終わる。

| 終わりかた | 終了コード | 標準エラー出力 |
| --- | --- | --- |
| 普通に終わる | `0` | なし |
| `exit n` | `n` の下位 8 ビット | なし |
| 捕まえない例外 | `2` | `Fatal error: exception Main.E(1, "b", _)` の形の 1 行 |
| 中間表現の失敗（数の超過、メモリー不足など） | `70` | `mimoid: runtime error` で始まる行 |

どの例外の腕も `exit` を捕まえず、`Fun.protect` の `finally` も呼ばれない。
初めの三つの終わりかたでは、`at_exit` に登録した関数を、後のものから一度ずつ呼ぶ。
文面の引数は、宣言の型が `int`、`char`、`bool` なら整数で、`string` なら `"` で囲んで、ほかの型なら `_` で書く。
名前が分かるのは、組み込みの例外と、入力のファイルのモジュールで宣言した例外である。
関数の中で宣言した例外と、標準ライブラリで宣言した例外（`Exit` など）は、`_` と書く。

入力のファイルにある次の形は、呼ばれない関数の中でも、`` ocaml: main.ml:3:12: unsupported binding operator `let* a = 1 in a` `` の形の誤りにする。
引用は 60 文字までで、一つのファイルに複数あれば、書いた順に全て出す。

| 形 | 例 |
| --- | --- |
| `lazy` の式とパターン | `lazy e`、`lazy p` |
| 束縛の演算子 | `let* a = e in e` |
| 多相ヴァリアント | `` `A ``、`#t` |
| オブジェクト | `object ... end`、`new c`、`{< ... >}`、`o#m` |
| 拡張 | `[%foo ...]`、`let%foo`、`match%foo`、`;%foo`（`[%atomic.loc e.f]` と `[%extension_constructor C]` を除く） |
| 添字の演算子 | `e.%(i)` |
| ラベル付きの組 | `(~x:1, ~y:2)`、`(~x, ..)` |
| 文字でない範囲、小数、配列、`effect` のパターンと、`match` の腕のいちばん外でない `exception` のパターン | `1..5`、`1.5`、`[\|a; b\|]`、`effect E, k`、`Some (exception p)` |

埋め込んだ標準ライブラリのソースは、この検査の対象にしない。
残る形の数は、試験 `adr0277_i8_library_forms_are_listed` に固定する。

関数の引数は、書いた順ではなく、ラベルで仮引数に合わせる（[ADR 0314](adr/0314-match-ocaml-arguments-by-label.md)）。
`f ~a`、`f ?a`、`f ~(a : t)` は、`f ~a:a`、`f ?a:a`、`f ~a:(a : t)` と同じである。
引数の値は、書いた順に一度ずつ求める。
仮引数が残る適用は、残りを受け取る関数になり、渡した引数の値はその関数を作るときに求める。
省略できる引数は、渡せば `Some`、省けば `None` として届き、`?(x = d)` の `d` は、省いたときだけ求める。
`x |> f` と `f @@ x` は、`f x` として合わせる。

ラベルの並びは、関数の定義、型の注釈、型の宣言、レコードのフィールド、`.mli` の `val` から読み、型は推論しない。
標準ライブラリの並びは `.mli` のもので、`stdlib_meta.bin` に入れる。
並びから決まらない次の形は、コンパイルの誤りにする。

| 形 | 文面 |
| --- | --- |
| 並びの分からない関数に、ラベルのある引数を渡す | `` the labels of `f` are not known; write its type, as in `(f : a:int -> int)` `` |
| 並びに無いラベルを渡す | `` `g` has no parameter labeled `c` `` |
| 省略できない仮引数に `?a:e` を渡す | `` parameter `a` of `g` is not optional; write `~a` `` |
| 結果が関数かもしれない関数に、ラベルを全て省いて引数を渡す | `` `g` may return a function; write the labels of its arguments `` |
| 省略できる引数を持つ関数を、待つ並びの分からない所で値として使う | `` `f` has optional parameters; write `fun y -> f y` `` |
| ラベルを持つ関数を、待つ並びの分からない所で値として使う | `` the labels of `g` are lost here; write `fun x y -> g ~a:x ~b:y` `` |
| 違う並びを待つ所で値として使う | `` `g` takes `~b` where `~a` is expected `` |

`List.map f l` の `f`、リストの要素、参照の中身は、待つ並びの分からない所である。
注釈の無い仮引数 `h` は、`rec` の無い `let` の関数の中で、同じラベルの並びで呼ぶことだけに使えば、その並びを待つとみなす。
待つ並びに省略できる引数が無ければ、省略できる引数を持つ関数は、それを省いて呼ぶ関数に直して渡す。

埋め込んだソースの `external` は、宣言の最初の文字列（`"%identity"`、`"caml_create_bytes"` など）で `languages/ocaml/src/externs.rs` の表を引き、mimoid の組み込みの演算を組み合わせた関数に下ろす。
表は、表現の演算と整数、文字列とバイト列、配列、固定幅の整数と浮動小数点数、例外、入出力の順に並べる。
表に無い `external` もコンパイルでき、呼ばなければ何も起きない。
呼ぶと、`` unsupported external `<文字列>` `` の行を標準出力に書き、`__unsupported` で止まる（[ADR 0107](adr/0107-ocaml-koka-external-decl-lowering.md)、[ADR 0259](adr/0259-stop-on-unsupported-externals.md)）。
`try` はこれを捕まえない。
入力のファイルの `external` は、最上位に加えて入れ子モジュール、`let module`、展開したファンクタ本体の中でも、`%` で始まるものだけを同じ表で下ろし、ほかは下ろせない宣言である（[ADR 0083](adr/0083-ocaml-module-reexports-functors-and-c-stub-boundaries.md)）。
`int`、`int64`、`nativeint` は mimoid の 64 ビットの整数であり、`int32` の演算は 32 ビットで折り返す。
文字列とバイト列は同じ表現であり、チャンネルはファイル記述子の番号である。
標準の出力と標準のエラーへの書き込みは、どちらも [ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md) のホストの効果 `rt_putstr` を通す。

OCaml のコンパイラが定義する例外（`Not_found`、`Failure`、`Invalid_argument` など）は、組み込みの構築子である。
`stdlib.ml` の `exception Not_found = Not_found` のような `exception X = Y` は、`Y` の構築子の別名であり、`Exit` は `Stdlib` の構築子である。
`type t = M.t = A | B` のように型を出し直す宣言の構築子は、`M` の構築子の別名である。

OCaml のフロントエンドは、局所の `open` `M.( e )`、`M.[ e ]`、`M.[| e |]`、`M.{ e }` を、`let open M in` の同じ式として下ろす。
局所の `open` で開いたモジュールの名前は、今のモジュールの名前と、外で束縛した局所の名前を隠す。
文法は、`p as x :: z` を `(p as x) :: z` と読み、名前の無いラベルの引数 `~_:e` と `?_:e` を読む。
下ろしは、ほかに次の形を扱う: `for` の繰り返し、リストのパターン `[p1; p2]`、演算子 `|>`、`@@`、`@` などを `( op )` の関数の呼び出しとする二項演算。

OCaml の `Sys` モジュールは `languages/ocaml/lib/stdlib/sys.ml` として埋め込み、64 ビット幅かつリトルエンディアンの環境値（`big_endian = false`、`word_size = 64`、`int_size = 63`、`max_array_length = 2^54 - 1`、`max_string_length = 2^57 - 9`、`os_type = "Unix"`、`backend_type = Native`、`ocaml_version = "5.5.2"`）および `%opaque` の `Sys.opaque_identity` と決定論的なスタブを提供する（[ADR 0081](adr/0081-ocaml-sys-constants-and-bigarray-primitives.md)、[ADR 0258](adr/0258-refuse-unrepresentable-array-lengths.md)）。
`Bigarray`（`Genarray`、`Array0`、`Array1`、`Array2`、`Array3`）は 7 欄の構築子 `_Bigarray` で表し、`Char`、`Int8_signed`、`Int8_unsigned` はバイト列、その他は配列の欄を用いて `sub` と `slice` で同じバッキングストアを共有する。
`%caml_ba_*`、`caml_ba_*`、`%caml_bigstring_{get,set}{16,32,64}`（`u` 版を含む）は、`languages/ocaml/src/externs.rs` の表で C レイアウトと Fortran レイアウトの添字変換、範囲検査（範囲外では `Invalid_argument`）、リトルエンディアン固定幅アクセスに下ろす。

OCaml の 16 進の浮動小数点数リテラルは、範囲を超えて無限大や `0` になる値と `-0` を含めて、OCaml 5.5.2 と同じビット列になる（[ADR 0227](adr/0227-round-hexadecimal-float-literals-once.md)）。
先頭の 0 を除いた 15 桁を集め、その先に 0 でない桁があれば最下位のビットを 1 にし、最も近い値に丸めてから `2^e` を掛ける。結果が非正規化数なら、もう一度最も近い値に丸める。
OCaml のタプルパターン要素はコンマの直前に限り `p as x` を受理し、末尾要素の `as` はタプル全体の別名とする（[ADR 0082](adr/0082-ocaml-grammar-as-tuple-hex-ints-and-recursive-values.md)）。
整数のリテラルは、`0x`、`0o`、`0b` の接頭辞と、`l`、`L`、`n` の接尾辞を読む。
型の幅は、接尾辞が無ければ 63 ビット、`l` は 32 ビット、`L` と `n` は 64 ビットである。
十進のリテラルは、OCaml と同じく、符号の有無によらず `2^(幅 - 1)` までを読む。
符号の無い `4611686018427387904`（`2^62`）は、`int` の最小値になる。
接頭辞の付くリテラルは、幅に入る符号の無い数を読み、符号つきの値にする（`0x7fffffffffffffff` は `-1`）。
範囲を超えるリテラルは、コンパイルの誤りにする。

OCaml の数と添字は、次のとおりに扱う（[ADR 0312](adr/0312-follow-each-languages-numbers-and-bounds.md)）。

| 式 | 結果 |
| --- | --- |
| `int` の `+`、`-`、`*`、`/`、`~-`、`lsl`、`lsr`、`succ`、`pred`、`incr`、`decr`、`Int64.to_int`、`Nativeint.to_int`、`int_of_float` | 63 ビットの符号つきの整数に切る。値は 64 ビットの整数で持つ |
| `lsr` | 63 ビットの符号の無い数としてずらす |
| `int`、`int32`、`int64`、`nativeint` の 0 での除算と剰余 | 例外 `Division_by_zero`。リテラルの `0` でない除数は調べない |
| 配列、文字列、`Bytes` の範囲外の読み書き | 例外 `Invalid_argument "index out of bounds"`。`unsafe` の付く関数は調べない |
| `int_of_string`、`Int32.of_string`、`Int64.of_string`、`Nativeint.of_string` | リテラルの書式に接頭辞 `0u` を足したものを読む。十進の正の数は型の最大値までとする。読めなければ例外 `Failure`（文面は関数の名前） |
| `float_of_string` | 前の空白、`_`、十進と 16 進の小数、`nan`、`inf`、`infinity`（大文字も同じ）を読む。十進は、正確な値から一度だけ丸める。読めなければ例外 `Failure "float_of_string"` |

OCaml の文字と文字列のリテラルの逃がしは、次のとおりに読む（[ADR 0313](adr/0313-read-every-string-escape-and-format.md)）。

| 逃がし | 値 |
| --- | --- |
| `\\`、`\"`、`\'`、`\n`、`\t`、`\b`、`\r`、`\ ` | 一つの文字 |
| `\DDD`、`\oOOO`、`\xHH` | その番号の一つのバイト。255 を超えればコンパイルの誤りにする |
| `\u{…}` | 文字列では、その文字の UTF-8。桁は 6 桁までとし、文字でない番号と、文字のリテラルの中では、コンパイルの誤りにする |
| 行の終わりの `\` | 改行と、次の行の始めの空白とタブを捨てる |
| ほか（桁の足りない `\12` を含む） | 文字列では `\` と次の文字を残す。文字のリテラルでは、コンパイルの誤りにする |

`{|…|}` の中は、逃がしを読まない。
局所の `let rec` と関数と値が混在する `let rec ... and ...` は、全束縛名を先にスコープへ入れてから `CycleMode::Blackhole` の `LetRec` として下ろし、値束縛を欠落させない。

OCaml のモジュール参照と `include` は、`module A = B` の多段連鎖と入れ子内の別名および `include (M : S)` のシグネチャ制約を剥がして元の定義モジュールまで辿る（[ADR 0083](adr/0083-ocaml-module-reexports-functors-and-c-stub-boundaries.md)）。
ファンクタ定義 `module F (X : S) = ...`（多引数を含む）と適用 `module M = F(X)`、`include F(X)`、`F(struct ... end).v` は型制約を消去してコンパイル時に具象展開し、インラインレコード構築子 `C of { ... }` もレコードとして下ろす。
C スタブを前提とするパッケージおよび `cppo` 未前処理ファイル（`IF_AT_LEAST`）は言語機能の欠落とは区別し、C スタブの `external` は引き続き `PrimitiveDecl` の未対応宣言として報告する。

OCaml の `Format` モジュールは主要出力関数（`pp_print_string`、`pp_print_int`、`pp_print_float`、`pp_print_char`、`pp_print_bool`、`pp_print_newline`、`pp_print_space`、`pp_force_newline`、`pp_print_list`）、整形器（`std_formatter`、`err_formatter`、`str_formatter`、`flush_str_formatter`）、および静的書式文字列を受け取る `fprintf`、`printf`、`eprintf`、`sprintf`、`asprintf`、`ksprintf`、`kasprintf` を提供する（[ADR 0089](adr/0089-ocaml-format-stdlib-and-optcomp-boundary.md)）。`pp_print_float` は、OCaml と同じく `string_of_float` の文字列を書く。動的書式文字列や `make_formatter` 等の未対応機能は呼び出し時にエラーとする。また `ppx_optcomp` の `[@@if ...]` 属性を OCaml `5.5.2`（`(5, 5, 2)`）の `ocaml_version` に対して静的に評価し、偽の項目をインタフェース収集と下ろしから除外し、未知の条件式はエラーとして報告する。

Idris 2 のフロントエンドは、下ろす前に、最上位の定義、実装のメソッド、既定のメソッドの本体を、宣言の型に照らして検査する（[ADR 0057](adr/0057-type-checking-for-idris2-records-and-interfaces.md)）。
型の項、単一化、`interface` の実装の解決は、言語に依らない共通の部品（`languages/common/src/types.rs`）に置く。
暗黙の引数は単一化で決めるメタ変数にし、決まらない整数のリテラルは `Int` に、決まらないリストの構文は `List` にする。
型の中の関数の呼び出しは、一つの節の `Type` を返す定義を一段だけ展開し、ほかは型の検査を諦めて「決まらない」型にする。
ただし、同じファイルの最上位の関数の引数の型と節の右辺の型では、パターンで場合を分ける `Type` を返す関数（`IntOrChar True = Int` など）の呼び出しも、節のパターンか `case x of` の選択肢が引数の値を決めたときに、当てはまる節の型にする。
呼び出す側で受け取る結果の型には当てはめないので、`the` で型を書く。
決まらない型の式は今までどおり下ろす。
型の引数（`(a : Type)`、`{a : Type}`）と多重度 `0` の引数（`(0 n : Nat)`）は、下ろした関数の引数に含めず、呼び出しでも渡さない。
型でない多重度 `0` 以外の暗黙の引数（`{n : Nat}`、`{default 5 n : Nat}`、`interface` でない `{auto p : T}`、および `interface` でない `C =>` 制約）は、本体が値を読むもの、構築子と `interface` メソッドが受けるもの、関数値に渡るものを実行時に渡す（[ADR 0336](adr/0336-pass-idris-implicit-arguments-at-run-time.md)）。
値を読まれない関数の暗黙の引数は実行時に渡さず、呼び出しで値が決まらなくても誤りにしない。
多重度 `0` の引数、`let 0` の名前、値を読むのに呼び出しや構築で値が決まらない暗黙の引数は、位置を付けて `` cannot determine the value of `<名前>` `` のコンパイルの誤りにする。ただし、等しさの証明は `Refl` になる。
多重度 `0` の引数を渡す所では、値を読まない。
左辺の暗黙パターン（`{n = S k}`、`@{pat}`）は照合して束縛し、`{default e x}` の省略時は既定式 `e` を評価する。`{auto x}` と `interface` でない `C =>` 制約は、可視の局所変数を優先して唯一解を探し、無ければ深さ 50 まで構築子の探索を行う。候補が複数あるときは同じ誤りにする。
宣言の型の小文字の名前は、引数を持たずに現れれば、同じ名前の関数があっても暗黙の引数になる。引数を付けて使うだけの名前は、暗黙の引数にしない。
`Language.Reflection.TT` と `Language.Reflection.TTImp` は引用に要るので、この誤りにせず、呼んだ所で同じ文面を標準出力に出して失敗 `14` で止まる。
宣言と食い違う型が分かった式は `<行>:<列>: type mismatch` のエラーに、レコードのフィールドかメソッドの選択に要る型が決まらない式は `` <行>:<列>: cannot determine the type for `<名前>` `` のエラーに、当てはまる実装の無い制約は `` <行>:<列>: no implementation of `<interface>` for `<型>` `` のエラーになる。

Idris 2 の `record` は、構築子が一つの `data` と、フィールドごとの射影の関数に下ろす。
`constructor` の節が無い `record` の構築子は、ソースから名指せない `__mk<R>` である。
`f r`、`r.f`、`(.f)`、`R.f` と更新 `{ f := v, g $= h } r` は、`r` の型の `record` を選ぶ。
`where` を持たない `record` の前方宣言は、型名だけを登録しコードを出さない（[ADR 0084](adr/0084-idris2-implicit-records-and-infix-clause-definitions.md)）。
`record` の多重度 `0` の暗黙および `auto` フィールドは実行時の構築子から除き、非 `0` の `auto` フィールドには制約解決の辞書または `auto` 探索（明示の `@{d}` を優先）を、省略された通常の暗黙フィールドには型検査で決まった値を渡し、決まらないときは `` cannot determine the value of `<名前>` `` の誤りにする。
名前付き引数 `MkR { b = 2, a = 1 }` はフィールド名で引数位置を揃え、入れ子の更新（`{ a.b := v }`）は下ろさない。
左辺に中置演算子や後置射影（`_.f`）を置く節は、`FixDecl` と既定の優先順位に従って頭と引数を取り出して通常の関数へ下ろし、レシーバの型がレコードでない後置射影式 `e.f` は同名の `(.f)` 関数をレシーバの型で選んで呼び出す。
パターン中の中置構築子、`StrLit`、および `@` パターンはそれぞれの構築子と文字列照合と束縛へ下ろす。

Idris 2 の `interface` は、親の辞書とメソッドを順に並べた辞書の構築子に下ろす。
実装は、制約の辞書を受け取って辞書を返す関数に、制約を持つ関数は辞書を先頭の引数で受け取る関数に下ろす。
メソッドの呼び出しと制約を持つ関数の呼び出しは、検査した型から解決した辞書を使う。
名前を付けた実装（`[name]`）は `@{name}` で明示したときだけ使い、実装が定義しないメソッドには既定の実装を入れる。
宣言した `interface` のメソッドは、同じ名前の組み込みの関数（`show`、`pure` など）より先に見つかる。
ほかのモジュールの公開の `interface`、実装、`record`、関数の型も、名前の表で渡して解決に使う。
プログラムが自ら宣言していないときは、`Prelude` の基本データ型（`Nat`、`Bool`、`Ordering`、`Maybe`、`Either`、`List`、`List1`、`Pair`、`Unit`、`Dec`、`Prec`）と基本 `interface`（`FromString`、`Num`、`Neg`、`Abs`、`Fractional`、`Integral`、`Eq`、`Ord`、`Show`、`Semigroup`、`Monoid`、`Functor`、`Applicative`、`Monad` など）およびプリミティブ既定実装を組み込みのテーブルへ登録する（[ADR 0085](adr/0085-idris2-fromstring-overloads-and-elab-derivation.md)）。
Idris 2 の整数の値は、検査で決まった型で形が決まる（[ADR 0312](adr/0312-follow-each-languages-numbers-and-bounds.md)）。

- `Integer` と `Nat` は、上限の無い正確な整数である。
- `Int` と `Int64` は 64 ビット、`Int8` から `Int32` と `Bits8` から `Bits64` は名前の幅の整数である。`+`、`-`、`*`、`negate`、`shiftL`、`cast` と、最小値を `-1` で割る `div` の結果は、型の幅と符号に切る。
- `Bits64` の除算、比較、右シフト、`show` は、符号なしで計算する。

型を書かない整数のリテラルの型は、Idris 2 と同じく `Integer` である。
整数のリテラルは、式でもパターンでも、決まった型の値にする。`Double` では浮動小数点数、`Fin` では `FZ` と `FS`（1000 まで）、型の変数と利用者の型では `Num` の実装の `fromInteger` の結果になる。
`Num` の実装が無い型のリテラルと、型の分からない値に渡して型が決まらないリテラルは、コンパイルの誤りにする。

`Num`、`Neg`、`Abs`、`Fractional`、`Integral` は、組み込みのインターフェースである。
組み込みの実装は `Int`、幅のある整数、`Integer`、`Nat`、`Double` にあり、`Nat` は `Num` だけ、`Double` は `Integral` のほかを持つ。
`Integral Nat` は、`Data.Nat` を import したモジュールだけで使える。
型の変数と利用者の型の計算は実装のメソッドを呼び、数の型の計算は直接下ろす。
`minus` の結果と、`Nat` への `cast` の結果は、負なら 0 にする。
`strIndex` の範囲外の添字、空の文字列の `strHead` と `strTail`、無限大や `NaN` から整数への `cast` は、例外を投げて止まる。
`print` と `printLn` は、引数の型の `Show` の実装を使い、`show` と同じ文字列を出す。
組み込みの `Show` の文字列は Idris 2 0.8.0 に合わせ、`Double` は Chez Scheme の `number->string` の形（`4.5`、`1e-4`、`1e10`、`+inf.0`、`5e-324|1`）で、`String` と `Char` は引用符とエスケープを付けて出す。
構築子の引数の中の負の数と、引数を持つ構築子は、括弧で囲む。
四則演算、`div`、`mod`、`++`、比較、`abs`、`negate`、`cast`、`show`、`print`、`printLn`、`length` の動きは、検査で決まった型で選ぶ。
`length` は、`List` の要素の数か、`String` の長さになる。
文字列は UTF-8 で持ち、長さ、添字、部分文字列は、Idris 2 と同じく文字（符号位置）の数で数える（[ADR 0321](adr/0321-count-strings-in-each-languages-units.md)）。
添字と長さを求めるには文字列を前から読むので、`strIndex` は位置に、`length` は長さに比例する時間がかかる。
`reverse` は `List` と `String` を、`toUpper` と `toLower` は `Char` と `String` を受け、引数の型で選ぶ。
`toUpper` と `toLower` は、ASCII の文字だけを変える。
`strSubstr` は負の位置と長さを 0 とみなし、`strSubstr` と `substr` は文字列の終わりを越える部分を除く。
型が決まらないときと、その型に実装が無いときは、整数とみなさず、行と列を付けてコンパイルの誤りにする。
文面は `` cannot determine the type for `+` ``、`` `+` is not supported for `List Integer` ``、`` `cast` from `D` to `Int` is not supported `` である。
ただし、式の形から浮動小数点数か文字列と分かる式は、その型の演算にする。
`Num a` のような制約の無い型の変数の計算は、`` `+` is not supported for the type variable `a` `` の誤りになる。
値の前の `-` は、すぐ後の値だけに掛かり、`-x + y` は `(-x) + y`、``-7 `mod` 2`` は ``(-7) `mod` 2`` である。
標準ライブラリの名前空間（`Data`、`Control`、`System` など）のモジュールの中では、これらの型の誤りでコンパイルを止めず、実行した所で、モジュールの名前を付けた同じ文面を標準出力に出して失敗 `14` で止まる（[ADR 0259](adr/0259-stop-on-unsupported-externals.md)）。

下ろしかたの無い式、演算子、パターンは、使わない関数の中でも、標準ライブラリの名前空間のモジュールの中でも、コンパイルの誤りにする（[ADR 0307](adr/0307-reject-unsupported-expressions-and-patterns.md)）。
文面は、`` <ファイル>:<行>:<列>: unsupported expression `<規則の名前>` ``、`` unsupported operator `<演算子>` ``、`` unsupported pattern `<規則の名前>` `` である。
今は下ろせない主な形は、`[> …]` と穴 `?h` である。
型だけを書く式は、実行時の値を持たないので、`()` と同じ値にする。

次の形は、型の検査の前に、Idris 2 と同じ規則で、ほかの式に書き換える（[ADR 0323](adr/0323-lower-remaining-idris-forms.md)）。

| 形 | 書き換えた後 |
| --- | --- |
| `!e` | 囲む範囲の外側の `e >>= \x => …` と、`x` |
| `[\| f x y \|]`、`N.[\| … \|]` | `pure f <*> x <*> y`。`N` があれば、`N` の `pure` と `<*>` |
| `N.do` | `N` の `>>=` と `>>` の呼び出し。中の `[\| … \|]`、内包表記、`pure` も `N` のものを使う |
| `[e \| x <- xs, c]` | `do { x <- xs; guard c; pure e }` |
| `[a..b]`、`[a, b..c]`、`[a..]`、`[a, b..]` | `rangeFromTo`、`rangeFromThenTo`、`rangeFrom`、`rangeFromThen` の呼び出し |
| `(,)`、`(x, )`、`(, y)` | 組を作る関数 |
| `(.f.g)`、`.f.g` | `\r => r.f.g` |
| `prefix` で宣言した演算子の `op e` | `(op) e`。結ぶ範囲は、宣言の強さで決める |

`!e` を束縛する範囲は、最も内側の、`do` の一つの文、節や `case` の枝の右辺、ラムダ式の本体、`let` の本体、`if` の `then` と `else` の枝である。
一つの範囲の `!e` は、左から右の順に、内側のものを先に束縛する。
組み込みの `Range` の実装は、`Double` のほかの数の型と `Char` にある。型の変数の範囲は、`Range a` の制約が無ければ誤りになる。
`Stream` が無いので、`rangeFrom` と `rangeFromThen` は、実行した所で文面を書いて失敗 `14` で止まる。
`guard` の組み込みの実装は、`Maybe` と `List` にある。

依存の組は、型の所では `DPair` の型として読み、式とパターンでは `MkDPair a b` にする。`(a ** b ** c)` は `MkDPair a (MkDPair b c)` である。
`(x ** b)` の `x` が束縛の無い名前のときは、式の所でも型として読む。
`fst`、`snd` と `.fst`、`.snd` は、引数の型が組か依存の組かによって、その一つめか二つめの値を取り出す。一つめの値は、実行時にも残す。
二つめの値の型が一つめの値に依存して決まらないとき、その値のリテラルの型は決まらず、誤りになる。

`with` を持つ節 `f p1 … pn with (e1) | … | (em)` は、`e1` から `em` までを左から一度ずつ求め、補助の関数を呼ぶ。
補助の関数は、`f` の引数と、`with` の値を受け取り、内側の節を、上から順に調べる。

- 左辺が `_` の内側の節は、外側の節の左辺のパターンを使う。
- 内側の節の左辺の、関数を当てはめたパターン（`xs ++ [x]` など）は、照合しない。その変数は、`|` の後のパターンが束縛する。
- どの節にも合わなければ、失敗 `7` で止まる。外側の関数の、後の節へは進まない。
- `proof p` の `p` の値は、`Refl` である。
- 内側の節の右辺の `f x1 … xn | v` は、値 `v` を渡して、補助の関数を呼ぶ。`f` の `with` の外では、誤りになる。
- 型の中の `e` は、内側のパターンの値に置き換える。

パターンの構築子の名前が、いくつもの型にあるときは、照合する値の型の構築子を選ぶ。
いくつもの名前空間にある関数の名前は、引数の型に合うものが一つなら、それを選ぶ。
`data View : List a -> Type` の `a` のように、型の適用に現れない型の引数が決まらないとき、その型のリテラルは、`Integer` にせず、誤りにする。

式の `_` と `%search` の値は、コンパイルのときに、次の順に決める。

1. 型、多重度 `0` の引数、等しさの証明は、実行のときに読まないので、値を持たない。
2. `_` は、型の検査が一つに決めた値にする。値は、リテラル、`Nat` の `Z` と `S`、見えている変数のどれかである。`len : (n : Nat) -> Vect n Integer -> Nat` のとき、`len _ [1, 2]` の `_` は `2` になる。
3. `%search` は、型がインターフェースの制約なら、その実装の辞書にする。
4. `%search` は、その型を持つ見えている変数が一つだけなら、その変数にする。
5. ほかは、位置を付けて、`` cannot determine the value of `_` `` か `` cannot determine the value of `%search` `` の誤りにする。

型の中の関数の適用（`x + S y` など）は計算しないので、それが決める `_` は、誤りになる。
暗黙の引数は、実行のときの値を持たないので、`_` と `%search` の値に選ばない。
多重度 `0` の明示のフィールドを持つ `record` の構築子は、その引数を受け取り、値には入れない。

引用は、書いた式や宣言を、`Language.Reflection.TTImp` と `Language.Reflection.TT` の構築子で作った値にする。
値を作るには、この二つのモジュールのソースを、入力に加える。

| 形 | 値の型 |
| --- | --- |
| `` `(e) `` | `TTImp` |
| `` `{n} `` | `Name` |
| `` `[ds] `` | `List Decl` |

- 値は、位置の `FC` を含めて、Idris 2 0.8.0 と同じである。
- 式は、`if` を `case` に、`do` を `>>=` と `>>` に、演算子を関数の適用に書き換えた後の形になる。
- パターンの変数と、宣言の型の自由な小文字の名前は、`IBindVar` になる。
- `~e` は、`e` の値をその場所に入れる。
- 宣言は、型の宣言、`with` の無い節、`data` を引用できる。

次の形が引用の中にあれば、その位置で `` unsupported expression `<規則の名前> in a quotation` `` の誤りにする。

- `with` の節と、`data` のほかの種類の宣言
- 引用、`!e`、`[> …]`、補間のある文字列、`"""` の文字列
- `N.do` と `N.[| … |]`
- `(* a + b)` のように、演算子の結ぶ範囲が節の外へ出るもの

`Name` の `show` は、名前空間の無い名前で動く。
名前空間のある名前と `TTImp` の `show` は、実装の無い標準の名前（`reverse` など）を呼ぶ所で止まる。

下ろせない形を使うため、標準ライブラリ（`cecc1d5d` の `libs/prelude` と `libs/base`）の 150 ファイルのうち 34 はコンパイルできない。
その名簿は `languages/idris2/tests/unsupported-std-files.txt` にあり、コンパイルできないファイルの集まりが名簿と等しいことと、失敗の文面が下ろしかたの無い形の誤りだけであることを、試験が確かめる（[ADR 0323](adr/0323-lower-remaining-idris-forms.md)）。
試験は、`sh scripts/fetch-lang-libs.sh idris2-std` が `languages/idris2/.std-libs` に取得したソースを読み、CI では、ソースが無ければ不合格になる。
実装の無い標準の名前（`reverse`、`sum`、`either`、`prim__` で始まる名前、`Text.Parser` の `Grammar` のほかの `<|>` など）は、コンパイルを通し、呼んだ所で `` <モジュール>: <行>:<列>: unresolved name `<名前>` `` を標準出力に出して失敗 `14` で止まる。
関数の値として渡すだけなら止まらない。
標準ライブラリの名前空間のモジュールの中では、解決できない名前を全て同じ扱いにする。
利用者のモジュールの中の、標準のものでない名前は、`unresolved name` のコンパイルの誤りである。
`id`、`const`、`the`、`believe_me` などの引数を返す名前は、引数が足りなければ関数の値になり、多ければ残りを結果に渡す。
`Double` の定数のパターンは、負の数も含めて、値が等しいときに当たる。
`[< a, b ]` は、式でもパターンでも `Lin :< a :< b` と同じである。
`[a, b]` は、検査で決まった型が `List` でなければ、その型の `Nil` と `::` で作り、照らす。
二つの構築子を持たない型では、コンパイルの誤りにする。
`div` と `mod` は、余りが負にならない除算である。0 で割ると失敗 `10` で止まる（[ADR 0170](adr/0170-report-numeric-failures.md)）。
組、`Either`、`()` の `==` と大小の比較は、要素の `Eq` と `Ord` の実装を使う。
`cast` は、整数、`Double`、`Char`、`String` のあいだの変換を行う。
文字列から数への `cast` は、Idris 2 0.8.0 の Chez Scheme と同じく `string->number` の十進の書式で読み、数として読めない文字列は 0 にする。
書式は、符号、整数、小数、指数、分数 `n/d`、`+inf.0`、`-inf.0`、`+nan.0` であり、前後の空白は許さない。
整数へは 0 の方へ切り捨て、`Double` へは最も近い値に丸める。
幅のある整数へは、`Double` と文字列からも、正確な整数にしてから幅で切る。

`do` は、検査で決まったモナドの `>>=` で下ろす。
`IO` と、`HasIO io` の `io` の `do` は、書いた順に動く文の列にする。
`Maybe`、`Either e`、`List`、および `IO` には組み込みの `Functor`、`Applicative`、`Monad` の実装を使い、利用者のモナドと `Monad m` の制約には、その辞書を使う。
モナドが決まらない `do` と、`Monad` の実装が無い型の `do` は、行と列を付けてコンパイルの誤りにする。

また、`IO` と `HasIO io` の `io` の動作は、引数の無いクロージャの値であり、動かすたびに動く（[ADR 0334](adr/0334-run-idris-io-actions-each-time.md)）。
`IO` を返すと宣言した関数、結果の型が `IO` または `HasIO` に決まる局所の関数、`do` の文、`unsafePerformIO` の引数、および `--export` で公開した関数と `main` では動作を直に動かす。
それ以外の式と多相の呼び出しでは、動作の値を作って渡す。
そのため、`Functor`、`Applicative`、`Monad` の制約を持つ関数を `IO` で呼べる。
さらに、`fromPrim` と `primIO` は、動かすときに世界の値を `PrimIO` の関数へ渡し、`MkIORes` の中の値を返す。

束縛 `パターン <- 式 | 選択肢` と `let パターン = 式 | 選択肢` は、パターンに当たらない値を選択肢に渡す。
当たった選択肢の値が、`do` か `let` の全体の値になる。
束縛、`let`、ラムダのパターンと選択肢が全ての値を受けないときは、Idris 2 と同じくコンパイルの誤りにする。
`partial` の関数ではコンパイルを通し、当たらない値で失敗 `7` で止まる。
添字を持つ型の値で、残る構築子が型から起こりえないかを決めていないときも、コンパイルを通し、当たらなければ失敗 `7` で止まる。

`Prelude` の `Nat` の値は、0 以上の整数である。
`Z` は 0、`S n` は `n` に 1 を足した値になり、数のリテラルや計算の結果と区別しない。大きさの上限は無い。
パターンの `Z` は 0 に、`S k` は 0 より大きい数に当たり、`k` はそれより 1 小さい数になる。

三つ以上の要素の組は、Idris 2 の型のとおりに右へ入れ子にした二つ組である。
`(a, b, c)` と `(a, (b, c))` は同じ値であり、`fst` と `snd` はその二つ組の要素を返す。

文字列と文字のリテラルのエスケープは、Idris 2 と同じ読みかたをする。
読みかたは次の表のとおりである（[ADR 0313](adr/0313-read-every-string-escape-and-format.md)）。

| 書きかた | 文字 |
| --- | --- |
| `\a` `\b` `\f` `\n` `\r` `\t` `\v` `\\` `\"` `\'` | それぞれの制御文字と記号 |
| `\NUL` から `\US`、`\SP`、`\DEL` | その名前の制御文字 |
| `\` と十進、`\x` と十六進、`\o` と八進の数字 | その番号の文字。桁の数は限らない |
| `\&` | 空 |
| 知らないエスケープ | `\` を捨てる |
| 文字でない番号（`0xD800` から `0xDFFF`、`0x10FFFF` を超える数） | 番号 0 の文字 |

`#"..."#` の中では、`\#` で始まるものだけをエスケープとして読む。
`"""` で囲む複数行の文字列は、閉じる引用符の前の空白を各行から取り除く。
字下げの足りない行と、引用符と同じ行の文字は、コンパイルの誤りにする。
`\{e}` は、`e` の型の `Interpolation` の実装の `interpolate` が返す文字列を、その場所に入れる（[ADR 0322](adr/0322-choose-idris-interpolation-by-type.md)）。
組み込みの実装は `String` にあり、`String` の値はそのまま使う。
整数の型（`Int`、`Integer`、`Nat`、`Int8` から `Int64`、`Bits8` から `Bits64`）の実装は、`Data.Primitives.Interpolation` を import したときだけ使え、`show` と同じ文字列になる。
利用者の実装、名前を付けた実装、`Interpolation a =>` の辞書も使う。
実装が無いときは `` no implementation of `Interpolation` for `<型>` ``、型が決まらないときは `` cannot determine the type for `interpolate` `` の誤りにする。

期待型が決まった式位置の文字列リテラルは `FromString` 実装の `fromString` を呼び出し、決まらない文字列リテラルは `String` として扱う。
`%runElab` のうち `derive`、`deriveIndexed`、`deriveMutual`、`derivePattern` による標準インターフェースの導出は、対象型が存在する場合に実装と辞書を合成して下ろし、`%transform` はコードを出さずに読み飛ばす。
`deriveParserState` など汎用リフレクション評価を要する `%runElab` は、下ろせない宣言のまま残る。

Idris 2 の `parameters` と `using` の塊は、中の定義に引数と制約を足した最上位の定義として下ろす（[ADR 0062](adr/0062-idris2-parameters-blocks-and-determining-parameters.md)）。
`parameters` の塊の中の定義は、塊の引数を宣言の型の先頭に持ち、明示の引数は明示の引数に、暗黙の引数は暗黙の引数に、`auto` の引数は制約になる。
入れ子の塊では、外の塊の引数が内の塊の引数より前に来る。
塊の外からの呼び出しは塊の明示の引数を明示して渡し、塊の中の呼び出しは、呼び出す側と呼ばれる側が共に入る塊の明示の引数を、同じ順に先頭に渡す。
型の引数と多重度 `0` の引数は、ほかの引数と同じく、下ろした関数の引数に含めない。
`using` の塊の中の宣言は、塊の `名前 : 型` のうち名前が宣言の型に現れるものを多重度 `0` の暗黙の引数に、塊の制約のうち変数が宣言の型に現れるものを宣言の制約にする。
塊の中に置けるのは関数の型の宣言と定義と、コードを出さない宣言だけで、`data`、`record`、`interface`、実装などは下ろせない宣言として報告する。
節の引数が宣言の型の明示の引数より少ない一つの節の定義（`sh = show`）は、残りの引数に右辺を適用する関数として下ろす。

Idris 2 の、どの節にも合わない関数、`case`、パターンは、捕まえられない失敗 `7` で止まる（[ADR 0308](adr/0308-stop-when-no-pattern-matches.md)）。
`let` で束縛した名前を本体が使わなければ、その値を計算しない。

Idris 2 の `Lazy t` と `Inf t` の値は、初めて使うときに一度だけ求める（[ADR 0298](adr/0298-delay-lazy-values-in-the-strict-frontends.md)）。
`Delay e` は求める前の値を作り、`Force x` とパターン `Delay p` は値を求める。入れ子の遅延の値は一段ずつ求める。
書かない `Delay` と `Force` は、型の検査が補う。`Lazy t` を期待する所の `t` の式には `Delay` を、`t` を期待する所の `Lazy t` の値には `Force` を足し、どちらも `Lazy t` ならそのまま渡す。
期待する型は、`if` と `case` の枝、`let` の本体、ラムダ、リスト、組、関数と構築子の引数へ渡す。`Lazy t` を期待する `if` と `case` は、条件をすぐに求め、枝だけを遅らせる。
期待する型が何でもよい所（`printLn x` など）の `Lazy t` の値には、`Force` を足す。
型が分からず、補うかを決められない所は、`` cannot determine the type for `Force` `` か `` `Delay` `` と標準出力に書いて止まるコードにする。
引数の無い最上位の `Lazy t` の値は CAF にし、使う所の全てで一つの値を使う。
Idris 2 0.8.0 との違いは、次のとおりである。

- Idris 2 は、`Lazy` の引数を使うたびに求めなおす。ここでは一度だけ求めるので、`unsafePerformIO` のような式の中の副作用の回数が違う。
- 型を書かない `let` で遅延の値に名前を付けると、Idris 2 はそこで値を求める。ここでは使うときに求める。
- 求める途中で自分の値を求めると、`idris2: a lazy value needs its own value` と標準エラーに書いて、終了コード `70` で止まる。Idris 2 は止まらない。
- `Lazy t` と `Inf t` を同じ型として扱い、`%auto_lazy off` を読み飛ばすので、Idris 2 が型の誤りにするプログラムを受けることがある。

Idris 2 の `Data.IOArray` の配列は、要素を `Maybe` で持つ（[ADR 0316](adr/0316-assign-through-mutable-fields.md)）。
`newArray` は `Nothing` で埋め、`readArray` は書いていない要素と範囲の外で `Nothing` を返し、`writeArray` は書いたかどうかの `Bool` を返す。
`Data.IORef` の `newIORef`、`readIORef`、`writeIORef`、`modifyIORef` は、中間表現の参照のセルを作り、読み、書く。

決定の引数（`| a`）を持つ Idris 2 の `interface` は、ほかの `interface` と同じく辞書の型に下ろす（[ADR 0062](adr/0062-idris2-parameters-blocks-and-determining-parameters.md)）。
その制約は、決定の引数の位置の型だけで実装を選び、ほかの引数の型を選んだ実装の頭から単一化で決める。
使う定義の宣言の制約に、決定の引数の位置の型が同じものがあれば、実装より先にその制約の辞書を選ぶ。
決定の引数の位置の型に当てはまる実装が二つ以上あれば、使う箇所で `` <行>:<列>: ambiguous implementation of `<interface>` for `<型>` `` のエラーにし、使わなければエラーにしない。

6 言語のフロントエンドは、入れ子の深い構文木と、UTF-8 でないソースを受け付ける（[ADR 0059](adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md)）。
`libpeghs` が返す構文木の JSON は、入れ子の段数に上限を持たない専用の読み手（`languages/common/src/peghs.rs` の `read_cst_json`）で読み、構文木の形でない JSON はエラーにする。
外から来る JSON の 512 段の上限（[ADR 0026](adr/0026-independent-coverage-fuzzing-and-input-hardening.md)）は変えない。
CLI と `compile_program` は、構文解析から下ろしまでを 512 MiB のスタックを持つスレッドで動かし、構文木の節は再帰せずに捨てる。
OCaml のフロントエンドは、256 個を超える式を並べた `;` の並びを 256 個ずつの別の関数に分けて下ろし、式の入れ子を mimoid の中間表現の上限（4096 段）の内に、一つの関数の局所変数の数を Wasm の上限の内に収める。
CLI は、UTF-8 として正しくないソースを Latin-1 として読み、各バイトを同じ番号の文字にした文字列を構文解析に渡す。
このとき、`<ファイル>: warning: decoded as Latin-1` を、ファイルごとに一回の実行で一度だけ標準エラーに出す。
OCaml のフロントエンドは、Latin-1 として読んだファイルの文字と文字列のリテラルを元のバイトに戻し、`print_char` は 1 バイトを書く。
ほかの言語は、リテラルを読み替えた後の文字のまま扱う。

F#、Idris 2、Koka、Scala 3、および Haskell の文法は、ライブラリの検査で構文解析を通らなかった次の構文を読む（[ADR 0060](adr/0060-grammar-gaps-found-by-the-library-trial.md)、`accepted-pending` として先行実装済み）。
足した構文は、同じ意味の今ある構文と同じに下ろし、足した構文を使わないソースの構文木は変わらない。
Haskell の再エクスポート（`module M (module N)`）も実装済みであり、`languages/haskell/tests/e2e.rs` の `adr0060_i1_haskell_module_reexport_parses`、`adr0060_i1_i2_haskell_module_reexport_runs`、および `adr0060_i2_haskell_module_reexport_alias_types_and_lib_symbols` で検証する。

- F#: `else` の次の行の `if` の後に同じ字下げの文が続くときは、その `if` を `else` の本体のブロックの最初の文として読む。文が続かないときは、今までどおり `elif` の枝として読む。
- F#: 能動パターンの名前は、括弧と `|` のあいだに空白を置いてよい（`let ( |A|B| ) n = ...`、シグネチャの `val ( |A|B| ) : ...`）。
- Idris 2: `let` で束縛する局所の関数の節は、`let` の列より右の `where` のブロックを持ってよい（`do` の中と、`let ... in` の両方）。
- Koka: `with override<...>` は、効果の注釈を持つハンドラーとして読む。
- Koka: 字下げを戻した行から始まる `fn(...)` は、直前の呼び出しの後置のラムダとして読む。その行は、`fn` と同じ列の `}` か、`fn` より浅い行で閉じる（`std/time/timezone.kk` の `(try ... fn(exn) ... })`）。
- Koka: 字下げで開いた暗黙ブロックは、同じ行または深い列に明示の `}`（`fn` と同じ列の閉じ `}` は除く）が現れたときにも閉じる（`std/time/ut1.kk` の `once` ブロックなど、[ADR 0077](adr/0077-koka-explicit-close-brace-for-implicit-blocks.md)）。
- Scala 3: 型の位置の `A with B` を、`A & B` と同じ段の複合型として読む。下ろしは、`&` と同じく型を使わない。
- Scala 3: 括弧の中では、改行の後の `(...)` と `{...}` を、直前の式に続く引数の並びとして読む。

Koka、Scala 3、F# のフロントエンドは、関数の値を渡す引数とパターンを、次のとおり下ろす（[ADR 0063](adr/0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md)）。
Koka の呼び出しの後に続く後置のラムダ（`fn(...) ...`）と中括弧の塊（`{ ... }`）は、括弧の引数の後に続く最後の引数になる。
Scala 3 の複数の引数の並びを持つ関数は、全ての並びの引数を一つの並びにした関数に下ろし、全ての並びを渡す呼び出しを一つの呼び出しに、一部の並びだけを渡す呼び出しを残りの並びを順に受け取る関数の値にする。
Scala 3 の中括弧の塊の引数（`f(41) { y => y + 1 }`）は、括弧の引数と同じに扱う。
並びの大きさは、ほかのファイルの関数には名前の表の隠れた名前（`%lists:`）で渡し、局所の `def` にも当てはめる。並びの大きさが分からないときと、引数が並びの途中で終わるときの一部の呼び出しは、`unsupported expression` のエラーにする。
F# の演算子の優先順位と結合は、F# の言語仕様の 4.4.2 の表と同じである。
`|>`、`<|`、`>>`、`<<`、`&&&`、`|||`、`<<<`、`>>>` は、`=` や `<` と同じ一つの優先順位の左結合で、`&&` と `||` より強く、`^`、`@`、`::`、`+` より弱い。
利用者が定義した演算子は、先頭の `.` を除いた最初の文字で優先順位が決まる（`.||` は `|>` と同じ）。

F# の `let (|A|B|) x = ...` は、`A` と `B` を、値を作る式では定義の外から見えない構築子として宣言し、節のパターン全体が能動パターンの場合だけ、定義を照合する値に当てた結果をその構築子で照合する。
照合に失敗した節は、後の節に移る。
部分の能動パターン（`(|A|_|)`）は `Some` の照合に、`Div 3 x` の `3` のような引数は値に下ろし、ほかのパターンの中の能動パターンは `unsupported pattern` のエラーにする。
Scala 3 のフロントエンドは、下ろしかたの無い式、演算子、パターンを、`` <ファイル>:<行>:<列>: unsupported expression `<規則の名前>` ``、`` unsupported operator `<演算子>` ``、`` unsupported pattern `<規則の名前>` `` のエラーにする（[ADR 0307](adr/0307-reject-unsupported-expressions-and-patterns.md)）。
今は、`inline` の付いた `match`、`?=>` の関数、下に書く形の名前渡しの引数、名前付きの引数、既定の値のある引数を省いた呼び出し、`xs*` の引数、`catch f`、`new A with B`、`s` と `f` と `raw` のほかの補間、塊の中のクラスと `extension`、クラスと `enum` の本体の式の文とパターンの `val`、足りない親の構築子の引数、知らない記号の演算子（`1 :+ 2`）、小数の `%`、値の型と同じだと推論で分からない、クラスでない型（`Any` の値への `String`、`Int`、`List[Int]` など）の付いたパターン、`::` のほかの中置のパターン、名前の付いたパターン、`` `x` `` のパターンが、これに当たる。
知らないメンバーは、受け手の型が分かれば `` unsupported member `<型>.<名前>` ``、分からなければ `` cannot determine the type for `<名前>` `` を、場所と共に標準出力に書いて、`__unsupported` で止まるコードにする。知らないクラスの `new` は、同じく `` unsupported class `<名前>` `` で止まる（[ADR 0305](adr/0305-infer-types-in-the-scala-frontend.md)）。
`length` も、文字列、配列、`List` のどれか分からなければ、このコードにする。
埋め込んだ Scala 3 の標準ライブラリにある下ろしかたの無い形も、エラーにせず、実行した所で同じ文面を書いて止まる。
`try … finally` は、本体と `catch` が値を返しても例外を投げても、後始末を 1 回実行してから、その値を返すか、例外を投げなおす。
Scala 3 の小数の定数のパターンは、等しい小数にだけ合う。
Koka のフロントエンドは、下ろしかたの無い式、文、パターンを、`` <ファイル>:<行>:<列>: unsupported expression `<規則の名前>` `` か `` unsupported pattern `<規則の名前>` `` のエラーにする（[ADR 0307](adr/0307-reject-unsupported-expressions-and-patterns.md)）。
今は、名前つきのハンドラー、`_` の式、`x` と `r` と `a[i]` のほかへの代入、欄の名前の付いた組のパターン（`(fst = a, b)`）が、これに当たる。
埋め込んだ Koka の標準ライブラリの同じ形は、エラーにせず、実行した所で同じ文面を書いて `__unsupported` で止まる。
パターンは、その枝を調べる所で止まる。
小数の定数のパターンは、等しい小数にだけ合う。
Koka の `return e` は、最も内側の関数を `e` の値で終え、残りを動かさない（[ADR 0310](adr/0310-lower-early-returns-as-exits.md)）。
無名関数、引数の `{ … }`、`while` の条件と本体、`with` の後の部分、ハンドラーの節も、それぞれ一つの関数である。
関数の外の `return`（最上位の `val` の右辺と、引数の既定の値の中）は、`` <ファイル>:<行>:<列>: unsupported return in this position `` のエラーにする。
Scala 3 の `return e` は、最も内側の `def` を `e` の値で終え、残りを動かさない。
`while` と `try` の中からも抜け、`finally` は先に 1 回だけ動く。その `finally` が例外を投げれば、`return` は取り消される。
無名関数と `lazy val` の中の `return` は、専用の値を投げて、それを作った呼び出しの `def` を終える。利用者の `catch` のうち、`Throwable` と型の無い `case` だけが、この値を捕まえて `return` を取り消す。`def` が終わった後なら、捕まえられない例外 `scala.runtime.NonLocalReturnControl` になる。
`def` の外と `finally` の中の `return` は、Koka と同じ文面のエラーにする。
`return` の値は、同じ行か、字下げした次の行に書く。
Koka の呼び出しの後置と、Scala 3 の引数の並びで、下ろしが知らない種類の構文木の節は、`` <ファイル>:<行>:<列>: unsupported expression `<規則の名前>` `` のエラーにする。

F# のフロントエンドは、標準ライブラリ `FSharp.Core` の主要モジュールを、実行ファイルに埋め込んだ純 F# のソース（`languages/fsharp/lib/FSharpCore.fs`、MIT ライセンス、`LICENSE` と `NOTICE`）から下ろす（[ADR 0079](adr/0079-fsharp-core-stdlib-and-dotnet-boundary.md)）。
`Operators`（`[<AutoOpen>]`）、`Option`、`ValueOption`、`Result`、`List`、`Array`、`Seq`、`String`、`Map`、`Set`、`Printf`、`Async`、`Builders`（`seq` と `async`）を下ろし、呼び出しが使うモジュールだけをオンデマンドで読み込んで生成する。
入力に同じ名前のモジュールがあれば入力を優先し、埋め込んだソースに無い `System.*`、`Microsoft.*`、`FSharp.*` と未実装の `STDLIB_MODULES` の `open` だけを読み飛ばす。
標準ライブラリの内部プリミティブ（`__mimoid_*`）は埋め込んだ `FSharpCore.fs` からのみ呼ぶことができ、利用者のコードから呼ぶと `unresolved name` のエラーにする。
後置のドットアクセス（`x.Member`）は、既知の型メンバー、レコードフィールド、`.Length`、構築子、`Option` と `ValueOption` の `.IsSome` や `.IsNone` や `.Value` 以外は、解決できないメンバーとして `` unresolved name `<名前>` `` を報告し、`.NET` 基本クラスライブラリを黙って通さない。
レコード式（`{ Name = ... }`）は、このファイル、外側のモジュール、`open` したモジュールの順に、同じフィールドの組を持つレコード型を探す。フィールドは `M.Name`、`T.Name`、`M.T.Name` とも書ける。
ほかのファイルのレコードのフィールドは、`open` していなくても `x.Name` で読める。`private` のレコードは、ほかのモジュールからは作ることも読むこともできない。

F# のコンパイラは、標準ライブラリの構文解析を省くため、前もって作った構文木を `languages/fsharp/trees/` から実行ファイルに埋め込む（[ADR 0484](adr/0484-embed-library-syntax-trees-in-four-frontends.md)）。
`FSharpCore.fs` は、モジュールごとの文に分けてから構文解析するので、木もモジュールごとに一つ置く（`trees/Operators.cst` など）。型の宣言 `FSharpCore.types.fsi` の木は `trees/FSharpCore.types.cst` である。
木は、文法が返したままの形で、[ADR 0257](adr/0257-build-haskell-library-trees-after-cpp.md) の形式で書く。
木を読むのは、形式の版、書き出すコードの版、libpeghs の版、文のハッシュ、文法のハッシュが、全て今の値と同じときだけで、ほかのときは文を構文解析する。
`languages/fsharp/lib/`、文法、libpeghs の版のどれかを変えたら、`languages/fsharp` で `cargo run --example gen_library_trees` を動かして木を作り直す。
作り直しを忘れてもコンパイルの結果は変わらず遅くなるだけで、CI の試験 `adr0484_i1_trees_match_the_sources` が失敗する。

F# の `lazy e` と `Lazy<T>.Create f` は、初めて使うときに一度だけ求める値を作る（[ADR 0298](adr/0298-delay-lazy-values-in-the-strict-frontends.md)）。
使うのは `x.Value`、`x.Force()`、パターン `Lazy p` で、入れ子の遅延の値は一段ずつ求める。
求める途中で例外が起きると、使うたびに同じ例外を投げ、`e` は求めなおさない。
`x.IsValueCreated` は、値を求め終えたときだけ真になる。
`=` は、遅延の値を求めず、同じ一つの値かどうかで比べる。
求める途中で自分の値を求めると、`fsharp: a lazy value needs its own value (System.InvalidOperationException)` と標準エラーに書いて、終了コード `70` で止まる。.NET の例外と違い、`try` では受けられない。
`Lazy<T>` の構築子、`let rec x = lazy ...` のような値の再帰、`string` と `%A` への遅延の値は、コンパイルのエラーにする。

F# のフロントエンドは、下ろす前に全ての入力の型を推論し、演算、比較、変換を値の型で選ぶ（[ADR 0303](adr/0303-infer-types-in-the-fsharp-frontend.md)）。
推論は、共通の型の部品（`languages/common/src/types.rs`、`infer.rs`）の上に `languages/fsharp/src/typeck.rs` で行い、式の位置から型を引く表を作る。
型を推論で選ぶ所は、次のとおりである。

| 所 | 選びかた |
| --- | --- |
| `+`、`-`、`*`、`/`、`%`、単項の `-`、`abs` | 整数、浮動小数点数、文字列（`+` だけ） |
| `=`、`<>`、`<`、`<=`、`>`、`>=`、`compare`、`min`、`max` | 整数、浮動小数点数、文字列、真偽、文字、列挙型。組、リスト、配列、`option`、`Result`、レコード、判別共用体は構造で比べる |
| `&&&`、`\|\|\|`、`^^^`、`~~~`、`<<<`、`>>>` | 整数の型の大きさと符号。`&&&`、`\|\|\|`、`^^^`、`~~~` は列挙型も |
| `**` | 浮動小数点数と、`int` を指数にする `bigint` |
| `int`、`int64`、`byte` などの整数の型の名前、`char`、`bigint`、`float`、`float32` | 変換する前の型。整数の型、`char`、`float` は文字列も読む。`float32` は浮動小数点数と 32 ビット以下の整数 |
| 浮動小数点数が要る所の `int` の式 | 浮動小数点数に変換する |

F# の演算子は、その場所で見える利用者の定義（`let (+.) a b = ...`）、被演算子の型の静的メンバー（`static member (+)`）、F# の演算の順に選ぶ。
利用者は `+` などの F# の演算子も定義し直せる。`rec` の無い定義は、その定義の後から効く。
`<<<` の結果は型の範囲に収め、シフトの数は型のビット数で割った余りを使う。`>>>` は、符号つきの型では符号を保ち、符号なしの型では 0 で埋める。
`**` は、真の値に最も近い浮動小数点数を返し、`nan` や無限大の扱いは IEEE 754 に従う。.NET の値は、使う C のライブラリにより最後の桁が違うことがある。
次の場合は、演算子の位置をつけた誤りにする。

- ビットの演算子と `**` で、被演算子の型が決まらない: `` cannot determine the type for `<演算子>` ``
- 被演算子の型にその演算が無い: `` unsupported operator `<演算子>` for the type `<型>` ``
- 演算子の定義が無い（`!`、`^`、`||>` を含む）: `` unresolved name `(<演算子>)` ``
- 一つの型が同じ演算子を二つ以上定義する: `` unsupported overloaded operator `(<演算子>)` ``
- 利用者が定義し直した `&&` か `||` を、二つの式の間で使う: `` unsupported redefinition of the operator `<演算子>` ``

F# の数の定数は、10 進、16 進（`0x`）、8 進（`0o`）、2 進（`0b`）と、接尾辞 `y`、`uy`、`s`、`us`、`l`、`u`、`ul`、`n`、`un`、`L`、`uL`、`UL`、`f`、`F`、`lf`、`LF`、10 進の `I`（`bigint`）を読む。
10 進でない符号つきの整数は、型のビットの並びを表す。`0xFFy` は -1 である。
型の範囲を超える定数は `` `<定数>` is outside the range of `<型>` ``、`decimal`（`1.5m`）の定数は `` unsupported constant `<定数>` `` の誤りにし、定数の位置をつける。

F# の整数の計算と変換は、.NET 8 と同じ値になる（[ADR 0312](adr/0312-follow-each-languages-numbers-and-bounds.md)）。値は 64 ビットで持ち、いつも型の範囲に入れておく。

| 所 | 結果 |
| --- | --- |
| `+`、`-`、`*`、単項の `-`、`<<<`、整数どうしの変換 | 型の幅に切る。`char` は 16 ビットの符号なしとして切る |
| `/`、`%` の除数が 0 | 例外 `Attempted to divide by zero.` |
| 32 ビットと 64 ビットの符号つきの型の、最小値を -1 で割る `/` と `%` | 例外 `Arithmetic operation resulted in an overflow.`。`sbyte` と `int16` の `/` は幅に切る |
| 符号つきの型の最小値の `abs` | 例外 `Negating the minimum value of a twos complement number is invalid.` |
| `uint64` と `unativeint` の `/`、`%`、比較、文字列、`float` への変換 | 符号なしの 64 ビットの数として計算する |
| 浮動小数点数から 32 ビット以上の整数 | 0 の側へ丸め、範囲の外は型の最大値か最小値、`nan` は 0 にする |
| 浮動小数点数から 32 ビットより狭い整数と `char` | `int` にしてから、型の幅に切る |
| 配列と文字列の範囲外の添字、`a.[i] <- v` と `a.[i].X <- v` の添字、`Array.get`、`Array.set`、`Array.item` | 例外 `Index was outside the bounds of the array.` |
| リストの範囲外の添字、`List.item`、`Seq.item` | .NET の `ArgumentException` の文面の例外 |

F# の、位置や個数を受け取る関数は、集まりの外の引数に、.NET 8 と同じ文面の例外を投げる（[ADR 0329](adr/0329-stop-silent-differences-in-fsharp-ranges-and-signs.md)）。
`Array` の `sub`、`take`、`skip`、`fill`、`blit`、`map2`、`zip`、`List` の `take`、`skip`、`map2`、`zip`、`init`、`replicate`、`chunkBySize`、`windowed`、`String` の `init`、`replicate` がこの扱いになる。
負の個数の `Array.skip` と `List.skip` は `0` とみなし、負の個数の `Array.truncate` は空の配列を返す。
`Array.fill` は、配列の終わりまで書いてから例外を投げる。`Array.blit` は、例外を投げるときは一つも書かず、同じ配列の重なる範囲も写す前の値を写す。
`List.map2` は、短いほうのリストが終わるまで関数を呼んでから例外を投げる。
.NET の `Array.sub` は位置と個数の和が 32 ビットを越えると別の例外を投げるが、このときも集まりの外の引数の文面にする。

F# の項目の並びでは、項目の桁から始まり、すぐ後ろに空白の無い `+` と `-` は、新しい項目の符号である（[ADR 0329](adr/0329-stop-silent-differences-in-fsharp-ranges-and-signs.md)）。
`x` の次の行の同じ桁に `-y` と書けば二つの項目になり、`- y` と書けば引き算になる。括弧の中と、関数などの本体の並びも同じである。

浮動小数点数の変換は、aarch64 の .NET 8 の結果に合わせる。
計算、`abs`、変換の型が推論で決まらない所は、幅を推測しない。実行すると `` <ファイル>:<行>:<列>: cannot determine the type for `<演算>` `` を出して止まる。

F# の `bigint` は、上限の無い整数である。`+`、`-`、`*`、`/`、`%`、単項の `-`、`**`、比較、`abs`、`string`、`%A`、`%O`、`sum` を使える。
除数が 0 なら整数と同じ例外、`**` の指数が負なら `ArgumentOutOfRangeException` の文面の例外を投げる。
`bigint` への変換は、整数と浮動小数点数から行う。`bigint` から整数への変換は、型の範囲の外なら例外を投げる。

F# の `int "12"` などは、前後の空白と `_` を除いてから読む。
整数は、10 進のほかに `0x`、`0o`、`0b` の付いた形を、型のビットの並びとして読む。`sbyte`、`byte`、`int16`、`uint16` は 32 ビットで読んでから範囲を確かめるので、`sbyte "0xFF"` は例外になる。
`float` は、10 進の小数、指数、`NaN`、`Infinity` を読み、正確な値から一度だけ丸める。範囲を超える数は無限大か 0 になる。
読めない文字列は `FormatException`、範囲の外は `OverflowException` の、.NET と同じ文面の例外を投げる。

F# の `x :? T` と `x :?> T` は、次の場合だけ調べられる（[ADR 0317](adr/0317-lower-fsharp-ranges-use-and-type-tests.md)）。

| `x` の型 | `T` | 調べかた |
| --- | --- | --- |
| `exn` | `exn` か、`raise` に書ける型と `MatchFailureException` | 例外の型の名前と、その親 |
| 入力が定義したクラス | `inherit` でつながるクラス | 値の構築子の印。親の値は、子を調べると偽になる |
| `T` と同じ型 | `null` を値に持たないクラス | いつも真 |
| `obj` | 引数まで決まった型。下の誤りの型を除く | `obj` の値が持つ型の名前。クラスと例外は、値の印 |

ほかの場合は、値の型がコンパイルのときに決まらないので、`` unsupported type test `:? <型>` `` か `` unsupported cast `:?> <型>` `` で始まる、位置つきの誤りにする。`downcast` も、`obj` から決まった型への変換のほかは誤りにする。
パターンの `:? T as y` は、`y` を `T` の値として束縛する。
当たらない `:?>` は、例外 `System.InvalidCastException` を起こす。

`box e`、`e :> obj`、`upcast e` と、`obj` を受け取る引数、欄、要素、代入に書いた値は、構築子 `_Object` の値になる。`_Object` は、.NET が型に付ける名前と、元の値を持つ。`int list` と `string list` は名前が違い、`Shape` と `Shape<'T>` も違う。
`null`、`None`、`()` は、`obj` では `null` になる。`null` は、`:? int option` と `:? unit` に合い、ほかの型には合わない。
`:?>` と `unbox` は、型が合わなければ `` Unable to cast object of type '<型>' to type '<型>'. `` の例外を、`null` を持たない型への `null` なら `NullReferenceException` を投げる。列挙型と `int` は、`:?` では別の型、`:?>` では互いに変換できる型である。
`obj` の値について、次の所は推測せずに止めるか、誤りにする。

- 型の決まらない値の `box x` は、型を持たない `_Object` を作る。クラスか例外の `:?` には答え、ほかの `:?` では `` <ファイル>:<行>:<列>: cannot determine the type of this value `` を出し、失敗 `14` で止まる。インターフェースの値も同じである。`seq<T>` の値は `:? seq<T>` に合い、リスト、配列、集合、文字列、ほかの `seq` への `:?` では止まる。
- `obj` を持つ型の `=`、`<>`、`List.contains` などの比較は誤りにする。片方が `null` の `=` と `<>` は使える。
- インターフェース、要素が `obj`、クラス、配列、`seq` のどれかである配列と `seq`、`inherit` でつながる型引数つきのクラスへの `:?` と `:?>` は誤りにする。
- .NET が場合ごとの型の名前を文面に書く判別共用体と、関数の `:?>` が外れたときは、失敗 `14` で止まる。

F# の `float32` は `float` で持ち、`+`、`-`、`*`、`/`、`%` と `float32` への変換のたびに、最も近い単精度の値へ丸める。ちょうど中間の値は偶数へ丸める。
`float32` の定数は、10 進の桁から単精度へ一度だけ丸める。
`float32` の `**`、`string`、`%O`、`%A`、精度が 0 か引数の `%g` と、32 ビットより大きい整数から `float32` への変換は、位置つきの誤りにする。
浮動小数点数だと分かっていても `float` か `float32` かが決まらない値の演算は、`` cannot determine the type for `<演算>` `` の誤りにする。

F# のパターンは、整数、真偽、文字、文字列、浮動小数点数の定数、`null`、変数、`_`、組、リスト、配列、構築子、`|`、`&`、`as` を値と比べる。
浮動小数点数は IEEE 754 の等しさで比べ、`nan` はどの定数にも当たらない。`[| ... |]` は、長さが同じで、全ての要素が当たるときに当たる。
レコード（`{ X = p }`）、名前つきのフィールド（`C(x = p)`）、バイト列（`"a"B`）、`?x`、値を計算しない `[<Literal>]`（`1 + 2` など）のパターンは、`` unsupported pattern `<パターン>` `` の位置つきの誤りにする。
どの節にも当たらない `match` と、当たらない束縛や引数は、例外 `The match cases were incomplete` を起こす。`try ... with` のどの節にも当たらない例外は、そのまま外へ伝える。文の `for` は当たらない要素を飛ばし、内包の `for` は同じ例外を起こす。

コンピュテーション式の中の `if`、`match`、`for` は、その本体も項の並びとして下ろす。`yield` の無い式では、`unit` でない値の式を `Yield` にする。型が決まらない式は誤りにする。
項に要るメンバーがビルダーに無ければ、`` the builder has no member `<メンバー>` for this use `` の誤りにする。`while` は `While`、`try` は `TryWith` と `TryFinally` のメンバーを使う。`use` の項は `seq` と内包だけで使え、`match!`、`use!`、`and!` の項は誤りにする。
`[ ... ]` と `[| ... |]` は、項が要素だけでなければ、`seq` のコンピュテーション式と同じ書きかたの項として下ろし、その場で全ての項を計算する。`[for x in xs -> e]`、`[if c then yield e]`、`[yield! xs]` などがこれに当たる。項が要素だけのときは、`unit` の要素とほかの型の要素が混じれば誤りにする。

F# の範囲 `a .. b` と `a .. s .. b` は、整数、`char`、`float`、`float32` で使える（[ADR 0317](adr/0317-lower-fsharp-ranges-use-and-type-tests.md)）。
端と間隔は、書いた順に一度ずつ計算する。`for i in a .. b do` はリストを作らずに数える。端が型の最大値や最小値でも、数はあふれない。
小数の範囲の要素の数と値は、.NET 8 と同じ式で求める。`[0.0 .. 0.1 .. 0.3]` は三つの要素を持つ。
間隔が `0` か `nan` のとき、または小数の端が `nan` のときは、`System.ArgumentException` を起こす。
`bigint` の範囲は誤りにする。
`let inline f a b = [a .. b]` のように、型が推論で決まらない範囲は、動かしたときに端と間隔の値の印で整数か `float` かを見分ける。印から .NET の要素が決まらない値では、`` <ファイル>:<行>:<列>: cannot determine the type for `..` `` を出し、失敗 `14` で止まる。止まるのは、小さい整数で表せない `bigint`、`float32` を使うプログラムの小数、`uint64` か `unativeint` を使うプログラムの負の数である。

`for` は、範囲、リスト、配列、文字列、`seq` を読む。文字列は UTF-16 の単位で読む。
値の型が推論で決まらなければ、実行のときに値の種類を見分ける。どれでもない値では、`` <ファイル>:<行>:<列>: cannot iterate over this value `` を出し、失敗 `14` で止まる。

F# の `seq` は、要素を読むときに、読んだ分だけ計算する（[ADR 0319](adr/0319-delay-fsharp-sequences.md)）。
リスト、配列、文字列は、`seq` を受け取る所にそのまま渡す。配列は、読むときの中身になる。
`seq { ... }` と `Seq` の関数の結果は、構築子 `_Seq` の値で、読み始める関数と、元の値の種類（`seq`、集合、分からない）を持つ。二度読めば、中の計算も二度起きる。
読む側は、一度に一つの要素を受け取り、最後まで読むか、途中でやめるときに後始末の関数を一度呼ぶ。後始末は、内側の `use` と `finally` から順に動く。
要素を読む所で例外が起きれば、読む側に例外が届く前に、中の後始末を終える。二つの `seq` を並べて読む `Seq.zip` と `Seq.map2` では、例外を投げた側を先に後始末する。
`seq { a .. b }` は、端と間隔を式の所で一度計算し、要素は読むときに一つずつ作る。
自分を最後に `yield!` で呼ぶ `seq` は、段の数によらず、スタックを積まない。

| `Seq` の関数 | 動き |
| --- | --- |
| `map`、`filter`、`take`、`collect` など、`seq` を返す関数 | 結果を読むときに、要るだけ元を読む |
| `init`、`initInfinite` | 要素を使うまで、要素の関数を呼ばない。`length` では呼ばない |
| `sort`、`sortBy`、`sortWith`、`rev`、`groupBy` | 結果の初めの要素を読むときに、元を全て読む |
| `head`、`exists`、`tryFind`、`item` など | 答えが決まれば、読むのをやめる |
| `length`、`fold`、`sum`、`toList` など | その場で最後まで読む |
| `cache` | 読んだ要素を覚える。元が例外を投げれば、覚えた要素を捨て、次は元を初めから読む |

`Seq.minBy`、`Seq.maxBy`、`Seq.average`、`Seq.countBy` は、まだ無い。
`Seq` の関数が `seq` でない値を受け取れば、`cannot read this value as a sequence` を出し、失敗 `14` で止まる。
`seq<T>` の値の `%A`、`=`、`<>` は、動かしたときの値の種類で決まる。

| 値 | `%A` | `=` |
| --- | --- | --- |
| リスト、配列、文字列 | その値の `%A` と同じ | 同じ種類どうしなら中身で比べ、違う種類なら偽 |
| 集合 | `set [1; 2]` | 集合どうしなら中身で比べ、ほかとは偽 |
| そのほかの `seq` | `seq [1; 2; 3; 4; ...]`。要素を四つまで書き、続きがあるかを知るために五つめまで読む | 同じ値のときだけ真 |

`%A` の途中で要素の計算が例外を投げれば、その `seq` の所に `Error: ` と文面を書く。
集合は中ではリストなので、`seq` が要る所に渡した集合は、集合の印を持つ `_Seq` にする。マップと、型の分からないリストも、分からない印を持つ `_Seq` にし、その `%A` と `=` は、文面を出して失敗 `14` で止まる。
`Seq.ofArray`、`Array.toSeq`、`Map.toSeq` は、.NET と同じく、新しい `seq` を返す。
要素の型が決まらない `seq` の `%A` と `=`、`seq` を含む値の `<`、`compare`、`sort`、`min`、`max` と、集合の要素やマップのキーへの使用は、誤りにする。`string` と `%O` も誤りにする。
型の決まらない値の `=` は、値が `_Seq` か、`_Seq` を要素に持つリストなら、`` cannot compare a value of the type `seq` `` を出し、失敗 `14` で止まる。`_Object` でも、`` cannot compare a value of the type `obj` `` を出して同じく止まる。
`_Seq` を作りうる入力 (`seq` か `Seq` の語、または波括弧と `..` を持つファイル) も、`_Object` を作りうる入力 (`obj`、`Object`、`box` の語を持つファイル) も一つもないプログラムには、この検査を入れない。

F# の `use x = e` は、その範囲の終わりで、`x` の `Dispose` を一度だけ呼ぶ（[ADR 0317](adr/0317-lower-fsharp-ranges-use-and-type-tests.md)）。
`System.IDisposable` を `interface ... with` で実装したクラス、その子のクラス、`{ new System.IDisposable with ... }` の値に使える。`null` には何もしない。
二つ以上の `use` は、書いた順の逆に呼ぶ。例外が外へ伝わるときも呼び、`Dispose` が例外を起こせば、その例外に置き換わる。`using e f` も同じである。
`Dispose` を持たない値では、範囲の終わりに `` <ファイル>:<行>:<列>: cannot dispose of this value `` を出し、失敗 `14` で止まる。
最上位の `use` と、`async` や利用者のビルダーの中の `use` は誤りにする。

F# の例外は、型の名前と文面を持つ（[ADR 0317](adr/0317-lower-fsharp-ranges-use-and-type-tests.md)）。

| 起こす式 | 型 |
| --- | --- |
| `failwith m`、`raise (Failure m)` | `System.Exception` |
| `invalidArg p m` | `System.ArgumentException`。文面は `m (Parameter 'p')` |
| `invalidOp m` | `System.InvalidOperationException` |
| `raise (System.T(...))` | `System.T` |
| `raise (E v)` | `exception E of ...` の宣言。文面は `E` と、`%A` の形の値である |
| どの節にも当たらない `match` | `Microsoft.FSharp.Core.MatchFailureException` |
| 埋め込みのライブラリと演算 | .NET 8 と同じ型と文面 |

`raise` に書ける `System` の型は、`Exception`、`SystemException`、`ArgumentException`、`ArgumentNullException`、`ArgumentOutOfRangeException`、`ArithmeticException`、`DivideByZeroException`、`OverflowException`、`FormatException`、`IndexOutOfRangeException`、`InvalidCastException`、`InvalidOperationException`、`NullReferenceException`、`Collections.Generic.KeyNotFoundException` である。
構築子の引数は、無し、文面、パラメーターの名前と文面の組だけを受け付ける。`e.Message` は文面を返し、`reraise ()` は `with` の節の中だけで使える。
`exn` か、`exn` を含む値の `=` や `<`、`exn` の `string` と `%A` は誤りにする。`exception F = E` と、メンバーを持つ例外の宣言も誤りにする。
どこでも受けない例外は、標準エラー出力に `Unhandled exception. <型>: <文面>` を書き、プログラムを止める。ネイティブの終了コードは `134` である。.NET が続けて書く呼び出しの列は書かない。

F# の `{ r with X = v }` は、`r` を一度だけ計算し、`X` だけが違う新しいレコードを作る。レコードのフィールドの値は、書いた順に計算する。`{ r with A.B = v }` は、`A` の中の `B` だけが違うレコードを作る。同じ `A` の中への変更は、最初に書いた所でまとめて計算する（[ADR 0315](adr/0315-run-scala-for-loops-and-keep-record-updates.md)）。`A` がフィールドの名前とも型やモジュールの名前とも読めるときは誤りにする。
`new T(...)` は、入力が定義したクラス `T` の `T(...)` と同じである。

F# のレコードの `mutable` のフィールドは参照のセルを持ち、代入はセルに書くので、同じ値を指す全ての名前から新しい値が見える（[ADR 0316](adr/0316-assign-through-mutable-fields.md)）。
読み、パターン、比較、`%A` はセルの中身を使い、`{ r with X = v }` は書いていない `mutable` のフィールドの今の値を新しいセルに入れる。
パターンの `{ A = p }` は、値の印でレコードの型を選び、照合したときの値を束縛する。
`[<Struct>]` のレコードはセルを持たない。`p.X <- v` は、`X` だけが違う新しい値を、`p` を置いてある `let mutable` の変数、`mutable` のフィールド、配列の要素に書く。

クラスの `member val N = e` は、`e` を `let` と書いた順に一度だけ計算し、隠したフィールドに置く。
`with get` と `set` を書いたプロパティは、読みと書きの二つのメソッドになり、`Item` のプロパティは `c.[i]` と `c.[i] <- v` で使える。
`ref`、`!`、`:=`、`.Value` は、`contents` という `mutable` のフィールドを持つ、`FSharpCore.fs` のレコードで動く。

F# の最上位の値と式は、ファイルごとに、書いた順に、多くても一度だけ計算する（[ADR 0325](adr/0325-run-fsharp-top-level-expressions-in-order.md)）。
初めに渡したファイルは入口の始めに、ほかのファイルは、そのファイルの値を初めて読むか書くときに、入れ子のモジュールの値と式、`static member val` を含めて全て計算する。
どの値も参照されないファイルの値と式は、実行しない。
式の値は、`do` の有無によらず捨てる。`yield`、`return`、`do!` のように、コンピュテーション式の中だけの形は、`` unsupported declaration `SeqItem` `` の誤りにする。
最上位の `let` の左には、`let (a, b) = e`、`let _ = e`、`let () = e` のように、パターンも書ける。`e` は一度だけ計算し、合わなければ局所の `let` と同じ例外を起こす。
大文字で始まる名前は、入力のどれかに同じ名前の場合があれば、その場合とみなす。その場合が見えない所のパターンは、`` unsupported declaration `Binding` `` の誤りにする。

入口になるのは、初めに渡したファイルの `[<EntryPoint>]` を付けた関数だけであり、返した整数が終了コードになる。
この関数が無ければ、ファイルの値と式を計算し、終了コード `0` で終わる。属性の無い `main` は、ほかの関数と同じである。
ほかのファイルの `[<EntryPoint>]` は、`` the entry point must be in the first input, `Main.fs` `` の誤りにする。

最上位の計算が例外で終わると、そのファイルの後の宣言は実行しない。
値を参照した所と、入口の始めでは、`System.TypeInitializationException` を起こし、その後の参照も、計算し直さずに同じ例外を起こす。
文面は `The type initializer for '<ファイルのモジュールの名前>' threw an exception.` であり、.NET が型の名前に付けるアセンブリの名前は書かない。
初めに渡したファイルに `[<EntryPoint>]` の関数が無いときは、元の例外をそのまま起こす。

値はセルに置き、計算の途中で、まだ計算していない値を読むと、文面を書いて止まる。
定数だけの値、関数、型の変数を持つ値は、引数の無い関数か関数のままで、読んでも計算を始めない。`let mutable` の値は、定数でもセルに置く。

F# の代入の左は、変数、`e.X`、`e.[i]`、`e.[i..j]` である。受け手、添字、右辺をこの順に一度ずつ計算する。
`e.X <- v` は、`X` という `mutable` のフィールドか `set` を持つ型の中から、値の印で書く所を選ぶ。
`a.[i..j] <- b` は、`b` の始めの `j - i + 1` 個を写し、範囲が収まらないときは一つも書かずに例外を起こす。
型の分からない値の `e.[i] <- v` は、`Item` の `set` を持つ型がプログラムにあれば、文面を書いて止まり、無ければ配列への書き込みにする。
ほかの左の形、書けないフィールド、置いてある場所の無い構造体への代入は、`` unsupported assignment target `<式>` `` の誤りにする。`X` を書ける別の型もあるときは、構造体に当たった所で、実行すると止まる。
`try ... finally` は、値が決まった後と、例外が外へ伝わる前に、`finally` の式を一度だけ計算する。

`List`、`Array`、`Seq` の `sum` と `sumBy` は、要素の型の足し算を使う。整数の和が型の範囲を超えれば、例外 `Arithmetic operation resulted in an overflow.` を起こす。
型が合わない二つの値の `+`、`-`、`*`、`/`、`%`（`"a" * 2` など）は、コンパイルは通し、計算するときに伝言を書いてプログラムを止める。
型が決まらない `sum` は `` cannot determine the type for `List.sum` ``、64 ビットの符号なし整数などの `sum` は `` unsupported operator `List.sum` for the type `<型>` `` の誤りにする。
`sort`、`sortBy`、`min`、`max`、`minBy`、`maxBy`、`contains`、`distinct`、`distinctBy` などは、要素かキーの型の比べかたを使う。型が決まらないときは、整数として比べる。

`Map` と `Set` は、`compare` の順に並べたリストで持つ。`toList`、`fold`、`iter`、`map`、`filter`、`keys` などは、キーの順に要素を渡す。
同じキーを `Map` に入れると、後の値が残る。`Set` に等しい要素を入れても、元の集合のままである。
キーを比べる関数（`add`、`find`、`ofList`、`union` など）は、キーの型の比べかたを使う。型が決まらなければ `` cannot determine the type for `Map.add` `` の誤りにし、整数とは見なさない。
`Map` どうし、`Set` どうしの `=`、`<`、`compare` は、並べた要素を先頭から順に比べる。
`string` と `%O` は先頭の 3 個まで、`%A` は 9 個までを書く。
`for` で `Map` の要素を取り出す式は誤りにする。

下ろす方法の無い式は `` unsupported expression `<式>` ``、宣言は `unsupported declaration` などの、位置つきの誤りにし、ほかの値に置き換えない。
`lazy`、`assert`、`fixed`、`match!`、引用（`<@ ... @>`）、匿名レコード、部分列（`xs.[1..]`）、バイト列（`"a"B`）などがこれに当たる。

比較の結果は .NET と同じである。文字列は UTF-16 の符号単位の順に並べ、`compare` は最初に異なる符号単位の差か、長さの差を返す。
`nan` を含む値の `<` などは偽になり、`compare` は `nan` を含む値にも順を付ける。
構造で比べるのは、型の全ての部分が決まる場合だけである。比べかたを自分で定める型（`[<CustomEquality>]` など）、クラス、関数、`seq` を含む値は、構造で比べない。
推論は型の誤りを報告しない。型が決まらない所は、リテラルや注釈から分かる浮動小数点数、配列、文字列のほかは、整数として扱う。
環境変数 `MIMOID_FSHARP_UNDETERMINED` を設定すると、型が決まらない所と原因を標準エラー出力に書く。

F# のフロントエンドは、列挙型、`[<Literal>]` 定数、主構築子とメンバーを持つクラスや構造体、型拡張（`type T with member ...`）、オブジェクト式（`{ new T with ... }`）、コンピュテーション式（`seq`、`async`、利用者のビルダー）、`.fsi` シグネチャファイル、および追加の構文を下ろす（[ADR 0080](adr/0080-fsharp-types-members-ce-fsi-and-syntax.md)）。
列挙型と `[<Literal>]` の整数、浮動小数点数、真偽値、文字、文字列定数は、式とパターンの双方で定数の値に展開する。
クラスと構造体は、主構築子からフィールド束縛、`do` の式、メンバーの閉包を詰めた表現を作り、インスタンスメンバー、静的メンバー、プロパティ、同じモジュールの型拡張を下ろす。
クラスの `inherit C(...)` は、親の値と自分のフィールドを並べた値にし、親のメンバーは親の値に対して呼ぶ。親を持つクラスの `override` と、`System.IDisposable` のほかのインターフェースの実装は誤りにする（[ADR 0317](adr/0317-lower-fsharp-ranges-use-and-type-tests.md)）。
オブジェクト式はメソッド名を閉包と並べた仮想テーブルの表現に下ろし、`.fsi` シグネチャファイルは同じモジュールの公開名だけを残して構築子タグの重複を防ぐ。
コンピュテーション式はビルダーの `Bind`、`Return`、`ReturnFrom`、`Yield`、`YieldFrom`、`Combine`、`Delay`、`Zero`、`Run`、`For` の呼び出しへ変換する。
`FSharp.hpeg` の括弧内改行演算子は、中置演算の列制約だけを緩め、引数の列制約と項の区切り制約を保つことで構文木の互換性と解析速度を維持する。

Scala 3 のフロントエンドは、`class`、`abstract class`、`sealed class`、`trait`、無名クラス、`object` の継承、最上位と各本体の `val` / `var` / `lazy val` とパターン分解の `PatDef`、および本体に `def` を持つ `enum` を下ろす（[ADR 0070](adr/0070-scala3-classes-traits-and-patdef-lowering.md)）。
クラスと無名クラスのインスタンスは、線形化（C3 に準ずる右優先の継承順）に従うメソッドとフィールドのテーブルを持つ `_Inst` 構築子として表し、`override` と `super` 呼び出しを動的に解決する。
`object` による継承はシングルトン `_Inst` を生成し、最上位および `object` の `val` と `var` は入口（`main`）の開始前に依存順で一度だけ初期化し、`lazy val` は初回参照時に一度だけ評価する。
本体に `def` を持つ `enum` は構築子表現を保ったままメソッドを `this` 引数付き関数として下ろし、パターン分解 `val (a, b) = e` と `val x, y = e` は右辺を一度だけ評価して全変数を束縛する。
`class` と `trait` の内部に定義された `class` と `trait` は、隠しフィールド `_outer` として囲むクラスのインスタンスを受け取り、囲むクラスとその祖先のメソッド、`val`、`var`、および `lazy val` を非修飾名と `<外側クラス>.this` から参照および更新できる（[ADR 0485](adr/0485-allow-scala3-inner-classes-to-access-enclosing-members.md)）。
`new <外側式>.<内部クラス>(...)` は指定された外側式を `_outer` として生成し、外側のインスタンスが無い文脈での `new <外側クラス名>.<内部クラス>(...)` はコンパイルのエラーにする。

Scala 3 のフロントエンドは、`given` と `using`、`implicit` 定義、コンテキスト境界 `[T: C]`、`extension` メソッドと `implicit class`、プレースホルダ無名関数（`_`）、単一抽象メソッド（SAM）変換、および `NotGiven[T]` を型解決付きで下ろす（[ADR 0071](adr/0071-scala3-given-using-extension-and-typeclass-resolution.md)）。
`summon[T]`、`implicitly[T]`、および省略された `using`/`implicit` 引数は、局所変数、静的スコープ、明示およびワイルドカードインポート、コンパニオンオブジェクトの順で暗黙候補（条件付き `given` の最大 16 段再帰導出と `NotGiven[T]` を含む）から一意な辞書を合成し、重複は `ambiguous given`、欠如は `no implicit instance` のエラーにする。
`extension` と `implicit class` はレシーバに固有メソッドが無い場合にレシーバ型との単一化で展開し、`_` を直接含む式は出現順に引数へ束縛した無名関数または単一抽象メソッドトレイトの `_Inst` 実装へ変換する。

Scala 3 のフロントエンドは、`languages/scala3/lib/` に埋め込んだ純粋 Scala 標準ライブラリ核（基底型、`scala.annotation`、`Predef`、`Option`、`Either`、`Try`、`List`、`scala.math`、`Ordering`、および文字列の順）と組み込み演算（`__mimoid_scala_*` および `java.lang.{Math, Integer, Long}` の純粋演算）により、標準定義を入力の再定義無しで解決する（[ADR 0072](adr/0072-scala3-standard-library-and-jdk-boundary.md)）。

Scala 3 のコンパイラは、標準ライブラリの構文解析を省くため、前もって作った構文木を `languages/scala3/trees/` から実行ファイルに埋め込む（[ADR 0484](adr/0484-embed-library-syntax-trees-in-four-frontends.md)）。
`lib/scala/List.scala` の木は `trees/scala/List.cst` で、ファイルごとに一つ置く。
木は、文法が返したままの形で、[ADR 0257](adr/0257-build-haskell-library-trees-after-cpp.md) の形式で書く。`for` をメソッドの呼び出しに書き換える処理は、木を読んだ後に行う。
木を読むのは、形式の版、書き出すコードの版、libpeghs の版、文のハッシュ、文法のハッシュが、全て今の値と同じときだけで、ほかのときは文を構文解析する。
`languages/scala3/lib/`、文法、libpeghs の版のどれかを変えたら、`languages/scala3` で `cargo run --example gen_library_trees` を動かして木を作り直す。
作り直しを忘れてもコンパイルの結果は変わらず遅くなるだけで、CI の試験 `adr0484_i1_trees_match_the_sources` が失敗する。

Scala 3 の小数の文字列は、Java 19 からの `Double.toString` と同じ形にする（[ADR 0305](adr/0305-infer-types-in-the-scala-frontend.md)）。
読み戻すと同じ値になる最短の桁を使い、一桁で足りるときは、二桁までで値に最も近いものを選ぶ。大きさが `0.001` 以上 `10000000` 未満なら `12.5`、ほかは `1.0E-4` の形にする。
Scala 3 のパターン `x: T` は、`T` がクラス、トレイト、`case class`、`enum` なら、値が `T` か `T` を継ぐ型のときだけ合う。
Scala 3 の標準の例外は、埋め込んだクラスのインスタンスである。`catch` のどの `case` にも合わない例外は、投げなおす。
捕まえられなかった例外は、`Exception in thread "main" <クラスの完全な名前>: <文面>` を標準エラー出力に書き、終了コード `1` で終わる。文面が `null` なら名前だけを書き、`toString` を定義した例外はその結果を書く。スタックトレースは書かない。
標準の例外の完全な名前は、Scala と同じく `java.lang.RuntimeException`、`java.util.NoSuchElementException`、`scala.NotImplementedError` などである。
トップレベルか `object` の `val` を初期化する間の、捕まえられなかった例外も、同じ形で書いて終わる。Scala が書く `java.lang.ExceptionInInitializerError` は付けない。
どの `case` にも合わない `match` と関数、合わない `val` のパターンは、`scala.MatchError` を投げる（[ADR 0308](adr/0308-stop-when-no-pattern-matches.md)）。
`getMessage` は、Scala 3.5.0 と同じ `<値の文字列> (of class <クラスの名前>)` を、最初に読むときに作る。
値の型かクラスの名前が分からなければ、読んだ所で `` cannot determine the type for `getMessage` `` を書き、失敗 `14` で止まる。
クラスの名前が分からないのは、型引数の型の値、`Vector`、`Range`、引数の無い `enum` の `case`、名前の無いクラスと、照合の所に直接書いていない、`Int`、`Long`、`Double`、`Char`、`Boolean` だけの二つ組である。
Scala 3 のフロントエンドは、下ろす前に全ての入力の型を推論し、演算、比較、表示を値の型で選ぶ（[ADR 0305](adr/0305-infer-types-in-the-scala-frontend.md)）。
推論は、組、`case class` の欄、`List`、`Option`、パターンの変数、無名関数、型の引数を持つ関数の結果を通った値にも、型を付ける。推論が型を決められなくても、コンパイルのエラーにはしない。
`Int` の `+`、`-`、`*`、`/`、`<<`、`>>>` と単項の `-` は、結果を 32 ビットに丸める。シフトの数は、`Int` なら下の 5 ビット、`Long` なら下の 6 ビットを使う。
Scala 3 の名前渡しの引数（`x: => T`）は、呼ぶ前に求めず、使うたびに求める（[ADR 0298](adr/0298-delay-lazy-values-in-the-strict-frontends.md)）。
関数、メソッド、クラスの構築子、`extension` のメソッド、演算子が受け取れる。
`Option` の `getOrElse` と `fold`、`Either` の `getOrElse`、`List` の `fill` も、引数を名前渡しで受け取る。
名前渡しかどうかは、呼ぶ相手の宣言で決める。
受け手の型が分からず、同じ名前の関数が名前渡しの引数を持つときは、引数を求めずに、`` cannot determine the type for `=>` `` を場所と共に書いて止まる。
次の形は、コンパイルのエラーにする。

- 名前渡しの引数を取る関数の型（`(=> T) => U`）。
- `case class` と `enum` の欄、`using` の引数、`extension` の受け手の名前渡し。
- 名前渡しの引数を取る関数を、値として使うこと、一部の引数の並びだけで呼ぶこと、`super` から呼ぶこと。
- 名前渡しの引数を取るメソッドを、関数リテラルで実装すること（SAM 変換）。

Scala 3 の数と添字は、Java 21 で動く Scala 3.5.0 と同じ値と例外になる（[ADR 0312](adr/0312-follow-each-languages-numbers-and-bounds.md)）。
`toByte`、`toShort`、`toChar`、`toInt`、`toLong` は、値を型の幅に切る。小数は、範囲の外なら最大値か最小値に、`NaN` は `0` にし、32 ビットより狭い型へは `Int` にしてから切る。`Int.MaxValue`、`Double.NaN` などの定数も使える。
整数の `/` と `%` は、除数が `0` なら例外 `ArithmeticException` を投げる。使わない値の計算も投げる。
範囲の外の添字は、配列では `ArrayIndexOutOfBoundsException`、文字列の `charAt` と `substring` では `StringIndexOutOfBoundsException`、`List` では `IndexOutOfBoundsException` を投げる。要素への代入は、右辺を計算した後、書く前に添字を調べる。文字列の添字は UTF-8 のバイトで数える。
文字列の `toByte`、`toShort`、`toInt`、`toLong` は、符号と、BMP の十進の数字だけを読む。`toDouble` は、前後の空白、末尾の `f` と `d`、`0x` の小数、`NaN`、`Infinity` も読む。読めない文字列は `NumberFormatException` を投げ、`toIntOption` などは `None` を返す。
`BigInt` は埋め込みライブラリのクラスで、正確な整数を持つ。四則、`%`、`/%`、シフト、比較、`pow`、`mod`、`gcd`、`abs`、`min`、`max`、`signum`、`bitLength`、`toInt`、`toLong`、`toDouble` を持ち、`BigInt` が要る所にある整数は `BigInt` に変換する。
`Double` が要る所にある整数の型の式は、`Double` に変換する。
`if`、`match`、`try` の枝と `List`、`Array`、`Vector` の要素では、推論の結果を置く場所が型を決めておらず、`Int` の定数以外の値が一つ以上あってすべて同じ `Int` 以外の数の型を持つなら、定数をその型に変換する（[ADR 0346](adr/0346-give-int-constants-the-type-of-the-other-branches.md)）。
`Any` や合併型が期待される場所には、この推論規則を適用しない。
`case class`、`enum`、組、`List`、`Option` の `==` は、同じ構築子で欄が全て等しいときに真になる。`equals` を定義したクラスはその `equals` を使い、ほかのクラスと配列は同じものかどうかを調べる。
`println`、`toString`、`s"…"`、文字列の `+` は、`P(1,a)`、`Some(a)`、`List(1, 2)`、`(1,a)`、`()`、`null` の形で書き、`toString` を定義したクラスはその結果を、例外は `<クラスの完全な名前>: <文面>` を、`case object` は名前を書く。`toString` を定義していないクラスのインスタンスを書く所では、`` unsupported member of `<クラス>` `` を書いて止まる。
`Any`、`AnyVal`、`AnyRef`、`Matchable` の値は、値と型の情報の組にする（[ADR 0305](adr/0305-infer-types-in-the-scala-frontend.md)）。型の情報は、種類、型の名前、表示の関数、比較の関数を持つ。`null` は組にしない。
合併型 `A | B` の値も、`Any` と同じ組にする。ただし、全ての候補がクラスのインスタンスなら、値が自分の型を持つので組にしない。枝や並びの要素の型が違い、共通の親の型が無ければ、`Any` として扱う。
`Any` の値への `case x: T`、リテラル、構築子のパターンは、組の型の情報で選ぶ。`Any` の `==` は、両方が数か文字なら数の型をそろえて比べ、ほかは種類が同じときだけ中の値を比べる。
`List[Int]` の値を `List[Any]` の所へ渡すように、作り終えた入れ物の要素や関数の引数と結果を `Any` に広げる所は、`` <ファイル>:<行>:<列>: unsupported conversion from `<型>` to `<型>` `` を書いて止まる。`Any` の `Some(1)` を `case Some(x)` で受ける所も同じである。
型の引数の型の値は、実行時に受け取った型の情報で比べ、表示し、`Any` にする（[ADR 0305](adr/0305-infer-types-in-the-scala-frontend.md)）。型の情報は、それを使う関数と、その関数を呼ぶ関数だけが受け取る。クラスのインスタンスと、型の引数を持つ `given` は、作るときの型の情報を持つ。上書きできるメソッドは、どれか一つの定義が使うなら、全ての型の引数の情報を受け取る。
呼ぶ側が型の引数を決められないときは、型の情報を使う所で `` <ファイル>: cannot determine the type of a value `` を書いて止まる。`implicit class` のメソッドと、`super` のメソッドの呼び出しは、型の情報を渡さない。
推論が型を決められなかった値は、今は整数として計算、比較、表示する。
両辺が文字列と分かる `<`、`<=`、`>`、`>=` は、UTF-16 の単位の番号を前から比べた順にする（[ADR 0305](adr/0305-infer-types-in-the-scala-frontend.md)）。片方だけが文字列と分かるときは、`` unsupported operator `<演算子>` `` のエラーにする。
Scala 3 の値の呼び出し `v(i)` は、`v` の型で決める。配列は要素、文字列は文字、`apply` を持つクラスのインスタンスは `apply`、ほかは関数の呼び出しにする。
Scala 3 の代入の左には、`var` の変数、`c.n`（クラスか `case class` の `var` か `n_=`）、`a(i)`（配列か、`update` を持つクラス）を書け、受け手はどの式でもよい。
受け手、引数、右辺を、この順に一度ずつ計算する。受け手が配列か `update` を持つクラスか分からない `e(i) = v` は、`` cannot determine the type for `update` `` を書いて止まる。
`case class` の `var` の引数と、本体の `val` と `var` は、参照のセルに置く（[ADR 0316](adr/0316-assign-through-mutable-fields.md)）。本体の欄は構築子の引数の欄の後に続く隠した欄で、パターン、`==`、表示は、これを見ない。パターンが束縛した `var` の値は、照合した時の値である。
`e.copy(y = 3)` は、`e` と引数を書いた順に一度ずつ計算し、同じ型の新しい値を作る。元の値とは欄を共有せず、本体の初めの値の式をもう一度計算する。利用者が `copy` を定義していれば、それを呼ぶ。
引数の無い関数の値 `() => e` は、使わない引数を一つ持つクロージャにし、呼び出しは `()` を渡す。
`l op= r` は、`l` が `op=` を持てばその呼び出しに、持たなければ `l = l op r` にし、受け手と引数を一度だけ、`r` より先に計算する。
ほかの左の形、`val`、演算を決めるための型が分からない欄と要素への `op=` は、`` unsupported assignment target `<式>` `` のエラーにする。
Scala 3 の `for` は、下ろす前に、構文木の上で `foreach`、`map`、`flatMap`、`withFilter` の呼び出しに書き換える（[ADR 0315](adr/0315-run-scala-for-loops-and-keep-record-updates.md)）。
`yield` があれば最後の生成器を `map`、ほかを `flatMap` に、無ければ全てを `foreach` にする。`if` は `withFilter` に、生成器に続く値の定義は `e.map { case x @ p => d match { case y @ q => (x, y) } }` にする。
生成器のパターンは、`case` が付くか、変数、`_`、型の付いた変数、それらの組のほかの形なら、合わない要素を先に `withFilter` で除く。
受け手は、これらのメソッドを持てばよく、利用者のクラスでもよい。`List`、`Option`、`Either`、`Try`、配列、文字列、`Range`、`Vector` が `foreach` を持つ。
`Range` は `a to b`、`a until b`、`r by n` で作り、要素の数を 64 ビットで数えるので、`Int` の端の値でも要素の数だけ動いて終わる。`by 0` は `IllegalArgumentException` を投げる。
`Range` と `Vector` は、`length`、`size`、`isEmpty`、`nonEmpty`、`head`、`last`、`sum`、`map`、`flatMap`、`foreach`、`withFilter`、`toList`、添字を持つ。`Range` の `map` と `flatMap` は `Vector` を返す。`Vector` は中で `List` を持つので、添字は要素の数に比例する時間がかかる。
`List`、`Vector`、`Range` の `==` は、どの組でも、要素を順に比べる。
`flatMap` は、関数が `Option`、`Range`、`Vector` を返せば `List` に直してからつなぐ。関数の結果の型が分からなければ `` cannot determine the type for `flatMap` `` を、要素の型の分からない `sum` は `` cannot determine the type for `sum` `` を書いて止まる。
名前の中置の演算子 `a f b` は、メソッドの呼び出し `a.f(b)` と同じに下ろす。
`_` を引数に持つ関数の範囲は、`_` だけでも `_: T` だけでもない、最も内側の式（引数、括弧の中、塊の文など）である。`f(_)` は `x => f(x)` に、`f(_ * 2)` は `f(x => x * 2)` になる。
組を一つ受ける関数が要る所の `(a, b) => e` と `_ + _` は、組の要素を引数に受ける。引数を二つ以上受ける関数が要る所の `{ case (a, b) => e }` は、引数を組にして照合する。
`Float` は、最も近い単精度の値を 64 ビットの小数で持ち、`+`、`-`、`*`、`/`、整数と `Double` からの変換のたびに、一度だけ丸める。`Double` と混ぜた計算は `Double` になる。文字列は、単精度に読み戻せる最短の桁を、`Double` と同じ形で書く。
`math.round` は、二つの整数の真ん中を大きいほうへ丸め、`Double` では `Long`、`Float` では `Int` を返す。
`C.this` は、`C` のメソッドの中と、その中の無名クラスの中で、`C` のインスタンスを表す。ほかの所では `` unsupported expression `SimpleRef` `` のエラーにする。
Scala 3 のリテラルの逃がしは `\b` `\t` `\n` `\f` `\r` `\"` `\'` `\\` と `\uHHHH`（`u` は何個でもよい）で、ほかは誤りである。`"""…"""` と `raw"…"` は読まない（[ADR 0313](adr/0313-read-every-string-escape-and-format.md)）。
文字列の上位と下位のサロゲートの対は一つの文字にし、片方だけなら誤りにする。
`f"…"` は、値のすぐ後の書式を読み、無ければ `%s` とする。

| 変換 | 受け取る値 | 旗 |
| --- | --- | --- |
| `%d` | 整数、`Char`、`BigInt` | `-` `0` `+` 空白 `(` `,` |
| `%x` `%X` `%o` | 整数、`Char`。負の数は型の幅の二の補数 | `-` `0` |
| `%c` | `Char`、`Byte`、`Short`、`Int` | `-` |
| `%b` | `Boolean` | `-` |
| `%s` | 全て | `-` |
| `%f` `%g` | 小数、整数、`Char` | `-` `0` `+` 空白 `(` `,` |
| `%e` | 小数、整数、`Char` | `-` `0` `+` 空白 `(` |
| `%n` `%%` | 取らない | `%%` だけが `-` |

幅は `%n` のほかに、精度は小数、`%s`、`%b` に付く。小数は、最短の桁の十進数を四捨五入して丸める。幅と `%s` の精度は、UTF-16 の単位で数える。
型の合わない値と、Scala が拒む書式は `` invalid format `<書式>` ``、Scala にあって mimoid が作らない書式（`%h`、`%S`、`#`、`%1$s` など）は `` unsupported format `<書式>` `` のコンパイルのエラーにする。
型の分からない値の `%b`、`%f`、`%e`、`%g` と、型の分からない負の数の `%x`、`%o` は、`` cannot determine the type for `<変換>` `` を書いて止まる。
`scala.*` と `scala.Predef.*` は最下位優先度で暗黙スコープに入り、入力ファイルが同名のモジュールまたは定義を持つ場合は入力の定義を優先する。
補間文字列リテラル（`InterpolatedString`）は式と文字列片の `PrimOp::Append` 連結へ下ろし、埋め込み核と純粋演算に無い `java.*` や未実装の `scala.*` 参照には `unsupported stdlib or jdk symbol`、引用と接合（`'{ ... }` と `${ ... }`）および `scala.quoted` または `scala.compiletime` の参照には `unsupported macro construct` のエラーを返す。

言語共通ドライバの `compile_sources` は複数ファイル入力時に 2 パスの並列構文解析と即時 CST 解放を行い、Scala 3 文法は字句規則と宣言および文規則の `%nomemo` 指定により大規模入力でのメモリ増大を抑える（[ADR 0073](adr/0073-scala3-parser-budget-and-java-library-replacement.md)）。
100 KB 反復 Scala 3 ソースの構文解析と下ろしに対する CPU 時間および最大 RSS の予算は [Scala 3 予算一覧](scala3/budgets.md) に定め、`bin/scala3-parse-ms` と `bin/scala3-parse-mib` で計測する。
純粋 Scala 3 評価対象は本体および推移的依存ソースに `.java` ファイルも外部 Java パッケージ依存も持たないライブラリに限定する。

言語共通ドライバの並列ワーカー数上限は環境変数 `MIMOID_PARSE_THREADS`（未設定または無効値は既定値 `1`、上限は入力ファイル数で丸める）で制御し、`2` 以上の場合は `COMPILE_STACK_BYTES` スタックのワーカーへストライド割り当てを行い、エラー時は最小の入力インデックスのエラーを返す（[ADR 0088](adr/0088-fsharp-library-replacement-and-parallel-parse.md)）。
純粋 F# 評価対象は、本体と推移的 F# 依存に `.cs` と `.csproj` を含まず、`FSharp.Core` と .NET 基本クラスライブラリ以外の外部 C# NuGet パッケージに依存しないライブラリに限定する（[ADR 0088](adr/0088-fsharp-library-replacement-and-parallel-parse.md)）。
F# の `string` と `printfn`、`sprintf` は、浮動小数点数を .NET 8 の不変カルチャーと同じ文字列にする（[ADR 0303](adr/0303-infer-types-in-the-fsharp-frontend.md)）。
`string` と `%O` は読み戻すと同じ値になる最短の桁を、`%A` は有効数字 10 桁までを出す。
`%f`、`%e`、`%g` とその大文字は、精度を指定でき、無ければ 6 桁である。桁への丸めは正確な値から行い、真ん中の値は偶数に丸める。
書式の幅、`-`、`0`、`+`、空白の指定と、幅と精度を引数から取る `*` を使える。幅は UTF-16 の単位で数え、引数の幅が負なら例外を投げる。
引数の足りない `printf`、`printfn`、`sprintf` は、残りの引数を取る関数になる（`List.iter (printfn "%d") xs`、`x |> printfn "%d"`）。渡した引数は、関数を作るときに一度だけ計算する。リテラルでない書式は誤りにする。
`float32` は `float` と同じ 64 ビットの値で計算し、その最短の桁を出す。

F# の書式は、F# のコンパイラーの `CheckFormatStrings.fs` と同じ形だけを読む（[ADR 0313](adr/0313-read-every-string-escape-and-format.md)）。

| 変換 | 結果 |
| --- | --- |
| `%d`、`%i` | 十進数。幅と、`-`、`0`、`+`、空白を使える |
| `%u`、`%x`、`%X`、`%o`、`%B` | 符号なしの十進、十六進、八進、二進の数。負の数は、型の幅の二の補数にする。型が決まらない負の数では、`` cannot determine the type for `%x` `` を出して止まる |
| `%s`、`%c`、`%b`、`%O` | 幅と `-` を使える |
| `%a`、`%t`、`%M` | `` unsupported format `%a` `` の誤り |

知らない変換、二度書いたフラグ、`%05s` のように変換が受け付けない指定は、`` invalid format `%05s` `` の誤りにする。整数の変換に渡した整数でない値と、多すぎる引数も誤りにする。

F# の文字と文字列のリテラルは、次の逃がしを読む。

| 逃がし | 読みかた |
| --- | --- |
| `\n` `\t` `\b` `\r` `\a` `\f` `\v` `\\` `\"` `\'` | F# の決めた文字 |
| `\DDD`、`\xHH`、`\uHHHH`、`\UHHHHHHHH` | 番号の文字。文字列の `\DDD` は番号の下の 8 ビットを使う |
| 行の終わりの `\` | 次の行の始めの空白まで読み飛ばす |
| ほかの `\` | 文字列では `\` と次の文字を二つとも残し、文字では `` invalid escape `\q` `` の誤りにする |

`0x10FFFF` を超える番号と、文字のリテラルの `0xFFFF` を超える番号は誤りにする。
文字列の中で上位と下位のサロゲートが続けば一つの文字にし、片方だけなら U+FFFD にする。文字のリテラルは、サロゲートの番号をそのまま持つ。
`@"…"` と `"""…"""` は、逃がしを読まない。
文字列は共通の `languages/common/src/float_text.rs` が作り、指数の形や `.0` の有無は言語ごとに指定する。

F# の文字列は、UTF-16 の単位で数える（[ADR 0321](adr/0321-count-strings-in-each-languages-units.md)）。
`s.Length`、`s.[i]`、`s.[a..b]`、`String` の関数、`for` と `seq` は、どれも 1 単位を `char` 一つとして扱い、代理対の片方も失わない。
`s.[a..b]`、`s.[a..]`、`s.[..b]`、`s.[*]` は、.NET と同じく、外へ出た範囲を文字列の中へ縮め、残りが無ければ空の文字列を返す。`s.[^i]` は誤りにする。

中では、1 単位を 2 バイトで、下の桁を先に並べた文字列の値で持つ。リテラルのほか、数や文字から作る文字列も、いつもこの形にする。
この形に変える関数は `languages/common/src/utf16.rs` にあり、プログラム全体の文字列の演算を、下ろした後に一度に置き換える。

外とやり取りする文字列は UTF-8 である。

- 標準出力では、代理対を一つの文字にまとめ、片方だけの単位を U+FFFD に変える。出力の終わりの上位の単位は、次の出力の始めにつなぎ、プログラムの終わりまで残れば書かない。
- 捕まえない例外の文面も UTF-8 で書く。
- `--export <記号>` は、挙げた関数だけを公開し、引数と結果の文字列を UTF-8 で受け渡す。文字列がどこにあるか型から決められない関数と、リストなどの中に文字列を持つ関数は、`` cannot change the strings of a function of the type `<型>` `` の誤りにする。

F# の `string`、`%O`、`%A` は、値の型を使って文字列を作る。整数、浮動小数点数、真偽、文字、文字列、`unit`、`option`、`voption`、リスト、配列、組、`Map`、`Set`、レコード、判別共用体を書ける。
型が決まらなければ `` cannot determine the type for `string` ``、ほかの型と列挙体は `` unsupported `%A` of the type `<型>` `` の誤りにする。整数とは見なさない。
`string` と `%O` は .NET の `ToString` と同じで、真偽を `True`、`Some 1` を `Some(1)`、リストを先頭の 3 個まで、配列を `System.Int32[]` のような型の名前で書く。`None` と `()` は、`string` では空の文字列、`%O` では `<null>` になる。レコードと判別共用体は `%A` と同じに書く。
`ToString` を定義した型と、`Result` などのライブラリの判別共用体の `string` と `%O` は誤りにする。
`%A` は、整数に型の接尾辞をつけ、文字と文字列を引用符で囲み、レコードの項目を一行ずつに分けて桁をそろえる。
一行が 80 文字を超える `%A` は、.NET が入れる改行を作れないので、伝言を書いてプログラムを止める。改行できる所が無い一つの文字列は、長くてもそのまま書く。
幅、精度、`0` をつけた `%A` は、部分のある型では誤りにする。`private` か `internal` の型と、`StructuredFormatDisplay` をつけた型の `%A` も誤りにする。

F# の条件付きコンパイル指令（`#if`、`#elif`、`#else`、`#endif`）は、構文解析の前に前処理で評価し、指令行と偽の分岐を元の改行を保った空行へ置き換える（[ADR 0486](adr/0486-define-fsharp-conditional-compilation-symbols.md)）。
既定の定義済みシンボルは `COMPILED` の 1 つだけであり、`DEBUG`、`TRACE`、`NET`、`NETCOREAPP`、`INTERACTIVE`、`FSHARP`、`true`、および `false` を含む未定義の識別子は偽と評価する。
条件式は `!`、`&&`、`||`（優先順位 `!` > `&&` > `||`）、括弧 `(...)`、および行末の `//` コメントを受け付け、有効な分岐にある文字列リテラルと入れ子のブロックコメント `(* ... *)` の中の `#` 行は指令として扱わない。

`mimoid-fsharp` の CLI は `-d:<symbol>`、`--define:<symbol>`、`-d <symbol>`、および `--define <symbol>` を繰り返し受け取り、`;` や `,` で分割せずに識別子 `[A-Za-z_][A-Za-z0-9_]*` を定義集合へ追加する（`--dump-cst` でも同じ定義集合を適用する）。
閉じられていない `#if`、対応の無い `#elif` / `#else` / `#endif`、`#else` 後の `#elif` / `#else`、構文不正な条件式、および不正な `-d` / `--define` 指定は、すべて非 0 終了のエラーで拒否する。

### Haskell の入出力

`System.IO`、`System.Environment`、`Data.Text.IO`、`Data.ByteString` の入出力は、モジュール `GHC.Internal.IO` の上に書く（[ADR 0196](adr/0196-write-haskell-handles-to-their-own-files.md)）。
どのプログラムもこのモジュールを読み、`Prelude` の `putStr`、`putStrLn`、`print`、`readFile`、`writeFile`、`appendFile` はここにある。

`Handle` は番号と名前の組で、`0`、`1`、`2` が `stdin`、`stdout`、`stderr` である。
開いたファイルには `3` から順に番号を付け、一度使った番号は使わない。
番号で等しさを決め、`show` は `{handle: <stdout>}` の形にする。構築子は公開しない。
開いているか、どの符号かという状態は、ホストの表に置く。

| 関数 | 動作 |
| --- | --- |
| `putStr`、`putStrLn`、`print`、`hPutStr`、`hPutStrLn`、`Data.Text.IO` の同じ名前の関数 | 文字列を `Handle` の符号でバイト列にし、`rt_hput_bytes` で書く。2047 文字ごとに区切って書く |
| `Data.ByteString` の `hPut`、`hPutStr`、`putStr`、`Data.ByteString.Builder` の `hPutBuilder` | バイト列をそのまま書く |
| `Data.ByteString.Char8` と `Data.ByteString.Lazy.Char8` の `hPutStrLn`、`putStrLn` | バイト列と改行を書く。正格のバイト列が 1024 バイトより短ければ、改行と一緒に一度で書く |
| `Data.ByteString.Lazy` の `readFile`、`hGetContents`、`getContents`、`interact` | 塊が要るときに、32,752 バイトまで読む。入力の終わりで `Handle` を閉じる |
| `openFile`、`withFile`、`openBinaryFile`、`withBinaryFile`、`hClose` | モードは `ReadMode`、`WriteMode`、`AppendMode`、`ReadWriteMode`。同じファイルを書く `Handle` は一つだけ開ける。装置と i ノードの番号で調べ、`WriteMode` でファイルを空にするのは、その後にする。`hClose` は何度呼んでもよい |
| `Data.ByteString` と `Data.Text.IO` の `hGetContents` と `getContents`、`hGetContents'` | 終わりまで読んでから返し、`Handle` を閉じる |
| `Data.ByteString` の `hGetSome` | 読めるだけのバイトを返す。入力の終わりでは空になる |
| `getChar`、`getLine`、`hGetChar`、`hGetLine`、`Data.Text.IO` の `getLine` と `hGetLine` | 1 バイトずつ読み、後のバイトを `Data.ByteString` の読み取りに残す（[ADR 0197](adr/0197-complete-the-general-haskell-modules.md)）。入力の終わりなら `end of file` の例外にする |
| `getContents`、`interact`、`hGetContents` | 求められたときに、4,096 バイトまでを読む。後でほかの関数がその `Handle` を読むと `illegal operation (handle is semi-closed)` の例外にし、終わりまで読むと閉じる |
| `readIO`、`readLn` | 値を一つ読む。読めなければ `user error (Prelude.readIO: no parse)` の例外にする。`Read` の値を読むプログラムだけに読み込む |
| `putChar` | `putStr` を 1 文字で呼ぶ |
| `hWaitForInput` | 読めるまで待つ。入力の終わりなら `end of file` の例外にする |
| `readFile`、`Data.Text.IO` の `readFile`、`Data.ByteString` の `readFile` | `Handle` を使わずに、終わりまで読んでから返す。前の二つは `utf8` で文字に変える |
| `writeFile`、`appendFile`、`Data.Text.IO` の同じ名前の関数、`Data.ByteString` の `writeFile` | `withFile` の上に書く |
| `hFlush`、`hSetBuffering` | `Handle` が使えるかだけを確かめる |
| `hSetEncoding`、`hSetBinaryMode`、`mkTextEncoding`、`utf8`、`char8` | 符号を変える。`mkTextEncoding` は `UTF-8` と `UTF-8//ROUNDTRIP` だけを受け付ける |
| `getArgs`、`getProgName`、`lookupEnv`、`getEnv` | `getProgName` は、最初の引数の、最後の `/` より後ろである |

書くバイトをためないので、どの関数を混ぜても書いた順に並び、失敗で止まる前に書いたバイトは失われない。
区切りの文字を求める途中で例外が起きたら、その区切りは書かない。
符号にできない文字があったら、その前までを書いて例外にする。

初めの符号は、ロケールによらず `utf8` である。
ファイルの名前、引数、環境変数は、いつも `UTF-8//ROUNDTRIP` で変換する。

| 符号 | 読むとき | 書くとき |
| --- | --- | --- |
| `utf8` | 不正なバイトは例外 | サロゲートと範囲の外の番号は例外 |
| `UTF-8//ROUNDTRIP` | 不正なバイト `b` は `U+DC00 + b` | `U+DC80` から `U+DCFF` は 1 バイト。ほかのサロゲートと範囲の外の番号は例外 |
| `char8` と、`hSetBinaryMode h True` | バイトをそのまま文字にする | 下位 8 ビットを書く |

ホスト効果は、失敗を負の番号で返し、ライブラリがそれを `IOException` にする。

| 番号 | 意味 | 種類の `show` |
| --- | --- | --- |
| `-1` | 無い | `does not exist` |
| `-2` | 許可が無い | `permission denied` |
| `-3` | ほか、またはその環境で使えない | `unsupported operation` |
| `-4` | 既にある | `already exists` |
| `-5` | 使用中 | `resource busy` |
| `-6` | 空きが無い | `resource exhausted` |
| `-7` | ディレクトリである、またはパスの途中がディレクトリでない | `inappropriate type` |
| `-8` | 読む側がいない | `resource vanished` |
| `-9` | 閉じている、または無い `Handle` である | `illegal operation` |
| `-10` | 読むだけ、または書くだけの `Handle` である | `illegal operation` |
| `-11` | 入力の終わり | `end of file` |
| `-12` | 空でない | `unsatisfied constraints` |
| `-13` | 引数が正しくない、名前が長すぎる、またはリンクが循環している | `invalid argument` |
| `-14` | ディレクトリでない | `inappropriate type` |
| `-15` | 子プロセスがまだ動いている | 例外にしない |

不正なバイトと、符号にできない文字の種類は `invalid argument`、知らない符号の名前の種類は `does not exist` である。

使える範囲は、出力の形で違う。

| 出力 | 使えるもの |
| --- | --- |
| C をリンクした macOS と Linux の実行形式（`mimoid-hs` の既定） | 全て。`SIGPIPE` を無視し、`-8` で受ける |
| C を使わない実行形式 | 標準の三つの `Handle` への読み書き、`hFlush`、`hSetBuffering`、`readFile` の三つ。ほかに届くプログラムはビルドの誤りになる |
| `Wasi` の wasm32-wasip1 | ファイルのほかの全て。ファイルを開く、読むと `unsupported operation` の例外になる |
| `golem_host` から読み込む wasm | ホストが渡すもの |
| Windows | 標準出力と標準エラー出力への書き込みだけ。動かして確かめていない |

`rt_hopen`、`rt_hclose`、`rt_hcheck`、`rt_hwait`、`rt_handle_encoding`、`rt_handle_set_encoding`、`rt_arg_into`、`rt_env_into` は、届くプログラムだけが宣言する。
`hSetEncoding` と `hSetBinaryMode` に届かないプログラムは、符号をホストに問い合わせない。
開く関数と閉じる関数に届かないプログラムは、`hFlush` と `hSetBuffering` を番号だけで確かめる。

GHC と違う所は次のとおりである。

- `BlockBuffering` でも、書いた直後にファイルに現れる。標準出力が閉じているときは、`putStrLn` を呼んだときに例外になる。
- `Prelude` の `readFile` は遅延しない。不正なバイトの例外は、呼んだときに起きる。
- `readFile` の三つの関数は、書くために開いているファイルも読める。
- `isEOF`、`hSeek` などは無い。
- `hGetChar` と `hGetLine` は、不正なバイトの例外を投げる前に、その文字か行を読み終えている。GHC は読む前の位置に残す。
- `interact` の出力は、2047 文字ごとに書く。

### Haskell のディレクトリ

`System.Directory` は、directory 1.3.8.5 と同じ手順を、`languages/haskell/lib/System/Directory.hs` に書いたものである（[ADR 0212](adr/0212-complete-haskell-directory-and-filepath.md)）。
`doesFileExist` と `pathIsSymbolicLink`（[ADR 0137](adr/0137-system-directory-and-io-error-for-peg-grammar.md)）のほか、次の関数と型を持つ。

| 種類 | 名前 |
| --- | --- |
| 調べる | `doesDirectoryExist`、`doesPathExist`、`getFileSize`、`getSymbolicLinkTarget`、`listDirectory`、`getDirectoryContents` |
| 作る、消す | `createDirectory`、`createDirectoryIfMissing`、`createFileLink`、`createDirectoryLink`、`removeFile`、`removeDirectory`、`removeDirectoryLink`、`removeDirectoryRecursive`、`removePathForcibly` |
| 名前を変える、写す | `renamePath`、`renameFile`、`renameDirectory`、`copyFile`、`copyPermissions` |
| パス | `canonicalizePath`、`makeAbsolute`、`makeRelativeToCurrentDirectory`、`getCurrentDirectory`、`setCurrentDirectory`、`withCurrentDirectory` |
| 探す | `findExecutable`、`findExecutables`、`findExecutablesInDirectories`、`findFile`、`findFiles`、`findFileWith`、`findFilesWith`、`exeExtension` |
| 決まった場所 | `getHomeDirectory`、`getTemporaryDirectory`、`getAppUserDataDirectory`、`getUserDocumentsDirectory`、`getXdgDirectory`、`getXdgDirectoryList`、`XdgDirectory`、`XdgDirectoryList` |
| 許可 | `Permissions`、`getPermissions`、`setPermissions` と、欄を読む、変える関数 |

`System.Posix.Directory` は `createDirectory` だけを、`System.Posix.Types` は `CMode` と `FileMode` だけを持つ。
`CMode` は、どの OS でも `Word32` を包む。

ホスト効果は `languages/common/src/paths.c` にあり、OS の一つの操作だけを行う。条件を分ける処理は Haskell の側にある。
失敗の番号は「Haskell の入出力」の節の表のとおりである。

| ホスト効果 | 動作 |
| --- | --- |
| `rt_path_stat` | パスの種類（`1` ファイル、`2` ディレクトリ、`3` リンク）、大きさ、モードのどれかを返す |
| `rt_path_access` | 読む、書く、動かす許可を調べる |
| `rt_path_mkdir`、`rt_path_unlink`、`rt_path_rmdir`、`rt_path_rename`、`rt_path_chmod`、`rt_path_symlink`、`rt_chdir` | 同じ名前の OS の関数を呼ぶ |
| `rt_path_copy` | 先と同じディレクトリに一時的なファイルを作り、書き終えてから名前を変える。先での失敗は番号から `100` を、先の親での失敗は `200` を引いて返す |
| `rt_dir_into`、`rt_readlink_into`、`rt_realpath_into`、`rt_cwd_into`、`rt_home_into` | 結果のバイト列が入るだけの場所があれば書き、要る長さを返す |

NUL を含むパスでは、ホストを呼ばずに `invalid argument` の失敗とする。
UTF-8 でない名前は「Haskell の入出力」の節の `UTF-8//ROUNDTRIP` で文字にするので、`listDirectory` が返した名前でそのファイルを開ける。

| 出力 | 動作 |
| --- | --- |
| C をリンクした macOS と Linux の実行形式とライブラリ | 動く |
| C を使わない実行形式 | `doesFileExist` と `pathIsSymbolicLink` だけが動き、ほかはビルドの誤りになる |
| `Wasi` の wasm32-wasip1、Windows | ホスト効果が `-3` を返す。`doesDirectoryExist` と `doesPathExist` は `False`、失敗を例外にする関数は `unsupported operation` の例外になる |
| `golem_host` から読み込む wasm | ホストが渡すもの |

GHC と違う所は次のとおりである。

- `doesFileExist` は、普通のファイルでだけ `True` を返す。GHC は、ディレクトリでなければ `/dev/null` のような装置でも `True` を返す。
- 環境変数 `HOME` と `TMPDIR` が空のとき、`getHomeDirectory` は利用者の一覧にある場所を、`getTemporaryDirectory` は `/tmp` を返す。GHC は空の文字列を返す。
- 名前を変える関数とリンクを作る関数の例外は、元のパスかリンクのパスを持つ。GHC の例外はパスを持たない。
- 例外の場所は、呼んだ関数の名前だけである。文面に OS の説明は入らない。
- 時刻を扱う関数、`copyFileWithMetadata`、`System.Directory.OsPath` は無い。

### Haskell のスレッド

`Control.Concurrent` と `Control.Concurrent.MVar` は、モジュール `GHC.Internal.Conc` の上に書く（[ADR 0216](adr/0216-run-haskell-threads-and-processes.md)）。
`forkIO` は OS のスレッドを一つ作る。
mimoid のコードを動かし、ヒープに触れるのは、「順番」を持つ一つのスレッドだけである。
そのため、プログラムは `ConcurrencyMode::SingleThread` で作り、参照カウントは原子的でない。
[ADR 0095](adr/0095-multithreaded-concurrent-runtime.md) の `MultiThread` は使わない。

順番は `languages/common/src/threads.c` の錠と待ち行列が管理し、並んだ順に渡す。
順番を渡すのは、次のときだけである。

| 操作 | 渡しかた |
| --- | --- |
| `Handle` の読み書きと `hWaitForInput` | OS を呼ぶ前に放し、戻ってから並ぶ |
| `threadDelay` | 眠る前に放し、起きてから並ぶ。`0` 以下なら `yield` と同じ |
| `yield` | 放して、すぐに並ぶ |
| `takeMVar`、`putMVar`、`readMVar` が待つとき | ほかのスレッドが起こすまで並ばない |
| ほかのスレッドが使っている `Handle` への読み書きと `hClose` | 先の操作が終わるまで並ばない |
| ほかのスレッドが評価しているサンクを使うとき | 評価が終わったかを、ほかのスレッドが順番を放すたびに調べ直す |
| 安全点（[ADR 0250](adr/0250-stop-haskell-computation-at-safepoints.md)） | 20 ミリ秒待ったスレッドが要求の印を立てていれば、並んで渡す。「譲らない区間」の中では渡さない |
| スレッドの終わり | 放す |

`main` が終わると、ほかのスレッドは後始末を動かさずに消える。
子スレッドが捕まえない例外は、`main` と同じ形の文面を標準エラー出力に書き、そのスレッドだけを終える。`ExitCode` も同じである。
`BlockedIndefinitelyOnMVar` と `ThreadKilled` では、何も書かない。
ヒープの上限のような続けられない失敗は、どのスレッドで起きてもプログラムを終える。

動けるスレッドも、OS の中で待つスレッドも無くなると、`MVar` を待つ全てのスレッドが `BlockedIndefinitelyOnMVar` の例外を受ける。
`MVar` を待つスレッドが無く、サンクを待つスレッドだけが残ったら、循環として止まる。

`MVar` の値は、待ち始めた順に、一つのスレッドだけに届く。
`readMVar` で待つスレッドは、先に待つ `takeMVar` より前に、全てが値を受ける。

安全点は、再帰する関数とループのほかに、`IO` の動作を表す閉包の入口にもありうる。
このため、`IORef` を読んでから書く関数は、間に評価やループが無くても、`GHC.Internal.Exception` の `prim'holdTurn` で囲んで「譲らない区間」にする。
区間の中では、順番も非同期の例外も渡らない。
区間では、利用者の値を評価せず、待つ操作を呼ばない。引数の参照は、区間に入る前に評価する。
例外で抜けるときも、区間の深さは元に戻る。
スレッドを作らないプログラムでは、下ろしが `prim'holdTurn` を、渡された動作そのものに置き換える（`languages/haskell/src/lower.rs` の `run_without_holding_turn`）。

標準のライブラリのうち、共有する値を読んでから書く関数は、次のとおりである。

| 関数 | 読んでから書くもの | 扱い |
| --- | --- | --- |
| `takeMVar`、`putMVar`、`readMVar` が待つとき | `MVar` の値と、待つスレッドの並び | 区間。状態を見ることと並ぶことを、一つの区間で行う |
| `tryTakeMVar`、`tryPutMVar` と、待たない `takeMVar`、`putMVar` | 同じ。値を渡して、待つスレッドを起こすことも含む | 区間 |
| `MVar` を待つのをやめるとき | 待つスレッドの並び | 区間。値が渡っていないことを見て、並びから外す |
| `tryReadMVar`、`isEmptyMVar`、待たない `readMVar` | 読むだけ | 囲まない |
| `atomicModifyIORef`、`atomicModifyIORef'` | `IORef` | 区間。`'` の付く関数は、結果の評価を区間の後で行う |
| `modifyIORef`、`modifyIORef'`、`STRef` の関数 | `IORef`、`STRef` | 囲まない。GHC でも、ほかのスレッドが間に入る |
| `hClose`、`hGetContents` | 遅延して読む `Handle` の一覧 | 区間。`hGetContents` は、一覧に無いことを見て足すまでを一つの区間で行い、二つのスレッドのうち一つだけが成功する |
| `Handle` の読み書き | `handles.c` の表 | 囲まない。C の中に安全点は無い。Haskell の側に緩衝は無い |
| `getProcessExitCode`、`waitForProcess` | 子の終了コード | 区間。OS から受け取ることと書くことを、一つの区間で行う。`waitForProcess` が待つのは区間の前 |
| `addForeignPtrFinalizer`、`finalizeForeignPtr` | 後始末の一覧 | 区間。後始末は、一覧から外した後に動かす |
| `atomically`、`newTVar` の類 | `TVar`、時計、番号、待つスレッドの並び、実行中のスレッドの一覧 | 区間（[ADR 0251](adr/0251-add-haskell-stm.md)）。一覧は、終わりまで評価してから書く |
| `TVar` の読み書き、`TMVar`、`TQueue`、`TChan` | スレッドごとの記録 | 囲まない。共有する値に触れるのは `atomically` と `readTVar` の区間だけである |
| `ByteString`、`Text`、それらの `Builder` の確保と書き込み | 新しく作ったバイト列 | 囲まない。書き終えるまで、ほかのスレッドに渡らない |
| `fixIO`、`fixST` | 新しく作った参照 | 囲まない。書くのは一度だけである |

`MVar` を待つスレッドは、並んでから待ち終わるまで、`MASK` を `1` 以上にする。
非同期の例外は、安全点ではなく待ちの中だけで届くので、例外で終わるスレッドは必ず並びから外れる。
例外が届く前に値を受け取っていれば、値を返し、例外は次に届く場所で届く。
例外を投げた側が取り消していれば、並んだ場所のまま待ち続ける。

後始末のある関数は、GHC の `base` と同じく、非同期の例外をマスクして書く。
利用者の動作だけを、呼ばれたときの `MASK` に戻して実行する。

| 関数 | マスクする範囲 | 利用者の動作の `MASK` |
| --- | --- | --- |
| `bracket`、`bracket_`、`bracketOnError` | 確保と後始末 | 呼ばれたときの値。確保と後始末は `1` 以上 |
| `finally` | 後始末 | 呼ばれたときの値。後始末は `1` 以上 |
| `onException` | `mask` を使わない。後始末は `catch` の決まりで `1` 以上になる | 呼ばれたときの値 |
| `withMVar`、`modifyMVar_`、`modifyMVar` | 値を取ってから戻すまで | 呼ばれたときの値 |
| `withMVarMasked`、`modifyMVarMasked_`、`modifyMVarMasked`、`swapMVar` | 同じ | `1` 以上 |
| `forkFinally` | 子を作ってから、終わりの動作を終えるまで | 呼ばれたときの値。終わりの動作は `1` 以上 |
| `withFile`、`withBinaryFile` | 開いてから閉じるまで | 呼ばれたときの値 |
| `atomically` | 取引の始めから、書き終えるか、並びから外れるまで | 呼ばれたときの値 |
| `timeout`、`withCreateProcess`、`callProcess`、`callCommand`、`readProcess` の類、`System.Directory` の `withCurrentDirectory` | `bracket` か `bracketOnError` の上に書く | 同じ |

この表の関数と `mask` の類は、安全点を置くプログラムだけで変わる。
標準のライブラリは、マスクしない関数 `f` と、マスクする関数 `f'masked` を持つ（`mask` の類と、`MVar` の待ちを含む）。
プログラムがスレッドを作る関数か `throwTo` に届くときだけ、下ろしが `f` を `f'masked` に置き換える（`languages/haskell/src/lower.rs` の `put_in_place`）。
`f'masked` の中の `f` は、マスクしない関数を指す。
ほかのプログラムでは、`f'masked` を下ろさないので、成果物は変わらない。
`forkFinally` は、いつもスレッドを作るので、一つだけである。

非同期の例外を投げるとき、`MASK` が `0` なら `1` にする。
`mask` の類の中から例外が出るときも、`MASK` を下げない。
どちらも、例外を捕まえた `catch` が、覚えた値から決め直す。
このため、続けて届いた二つ目の例外が、後始末より先に届くことは無い。

`languages/common/src/threads.c` を `T_YIELD_ALWAYS` を付けてコンパイルすると、区間の外の全ての安全点で順番を渡す。
囲み忘れた関数を、時間に頼らずに見つけるための、検査用の設定である。

ランタイムのデータ領域のうち、次の 11 個の語はスレッドごとに持ち、順番を渡すときに `__mimoid_swap_thread_state(save, load)` で入れ替える（`crates/mimoid-native/src/lib.rs` の `THREAD_STATE_WORDS`）。

- 呼び出しの深さと、投げている途中の例外の二つの語。
- サンクを評価する途中の続きの四つの語。
- [ADR 0182](adr/0182-run-haskell-on-large-stacks.md) の実行用のスタックの二つの語。
- [ADR 0193](adr/0193-report-exceptions-that-leave-library-functions.md) の公開関数の深さと、[ADR 0194](adr/0194-stop-concurrent-calls-into-single-thread-libraries.md) の、中にいるスレッドの番号。

ランタイムは、循環を報告する直前に、`__mimoid_set_thunk_wait` で登録した関数を呼び、`0` が返ったときだけ報告する。
この二つの関数、錠、待ち行列は、`rt_thread_fork` に届くプログラムにだけ入る。

使える範囲は、出力の形で違う。どこでも `MVar` は動く。

| 出力 | `forkIO` | `threadDelay` |
| --- | --- | --- |
| C をリンクした macOS と Linux の実行形式（`mimoid-hs` の既定） | 動く | 動く |
| C を使わない実行形式 | ビルドの誤り | ビルドの誤り |
| `mimoid-hs` の wasm32-wasip1 の実行形式 | `unsupported operation` の例外 | `poll_oneoff` で眠る |
| ほかの wasm、ライブラリ、Windows | `unsupported operation` の例外 | 同じ例外 |

`forkIO` を使えない出力では、`mimoid-hs` が `rt_thread_` で始まるホスト効果と、子プロセスのホスト効果を定数に置き換えるので、ホストから読み込むものは増えない（`languages/common/src/cli.rs` の `remove_system_effects`）。

GHC と違う所は次のとおりである。

- 複数のコアを使わない。`getNumCapabilities` は `1`、`rtsSupportsBoundThreads` は `False` を返し、`runInBoundThread` は例外にする。
- `foreign import` の C の関数が待つ間、ほかのスレッドは動かない。
- `mkWeakThreadId`、`forkOS`、`forkOn` は無い。

### Haskell の子プロセス

`System.Process` は、process 1.6.26.1 と同じ名前と意味の関数を持つ（[ADR 0216](adr/0216-run-haskell-threads-and-processes.md)）。
子プロセスは、`languages/common/src/processes.c` が `posix_spawnp` で作る。
使えるのは、C をリンクした macOS と Linux の実行形式だけである。
C を使わない実行形式ではビルドの誤りになり、ほかの出力では `unsupported operation` の例外になる。

| ホスト効果 | 動作 |
| --- | --- |
| `rt_proc_spawn` | 引数、環境、作業ディレクトリ、三つの流れの指定を並べたバイト列から子を作り、パイプの `Handle` の番号と記述子を書く。返す値はプロセスの番号 |
| `rt_proc_wait` | 二つ目の引数が `0` でなければ、子の終わりを待って `0` を返し、状態は取らない。`0` なら状態を取る。状態は、終了コードか、256 に信号の番号を足した数である |
| `rt_proc_signal` | 子に信号を送る |
| `rt_pipe` | パイプを作り、二つの `Handle` の番号と記述子を書く |
| `rt_getpid` | 自分のプロセスの番号を返す |

`CreatePipe` で作った `Handle` は「Haskell の入出力」の節の表に入り、初めの符号は `utf8`、名前は `fd:<記述子>` である。
パイプの記述子は `FD_CLOEXEC` を持つので、`UseHandle` で渡した子のほかには残らない。
子プロセスの `SIGPIPE` は既定の動作に戻す。

`waitForProcess` は、子の終わりを待つ間、ほかのスレッドに順番を渡す。
終了コードは `ProcessHandle` に覚えるので、何度呼んでも、どのスレッドから呼んでも同じ値を返す。
信号で終わった子の終了コードは、`ExitFailure` の負の値である。

`CreateProcess` の欄は GHC と同じ全てがある。
`close_fds`、`create_group`、`delegate_ctlc`、`new_session`、`child_group`、`child_user` を既定の値から変えると、`unsupported operation` の例外になる。

GHC と違う所は次のとおりである。

- `callProcess`、`callCommand`、`system`、`rawSystem` の間に Ctrl-C を押すと、親も終わる。
- 引数、環境変数、パスの途中に `U+0000` があると、`invalid argument` の例外になる。
- `interruptProcessGroupOf` と `createPipeFd` は無い。

## リリース用コンパイラの配布

GitHub Release は、`aarch64-apple-darwin` と `x86_64-unknown-linux-gnu` 向けに `mimoid-<tag>-<host>.tar.gz` を、`x86_64-pc-windows-msvc` 向けに `mimoid-<tag>-x86_64-pc-windows-msvc.zip` を配布する（[ADR 0036](adr/0036-seven-language-compiler-release-assets.md)、[ADR 0122](adr/0122-windows-target-ci-release-and-nightly.md)、[ADR 0151](adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)）。
macOS と Linux の各アーカイブには Emet の `emetc` と補助ファイル、および `mimoid-{hs,scala3,ocaml,fsharp,koka,idris2}` が含まれる。
Windows の `.zip` アーカイブには、上流 `peg-hs` / `libpeghs` が Windows を支援するまでの移行措置として、`bin/mimoid.exe`、`bin/mimoid.wasm`、`LICENSE`、`BUILD-COMMIT`、および `RUN-REQUIREMENTS.md` を含める（`emet-parse.exe`・`emetc`・6 言語フロントエンドは未同梱、[ADR 0122](adr/0122-windows-target-ci-release-and-nightly.md) の `Status` 参照）。
macOS と Linux のアーカイブの `licenses/` には、libpeghs と peg-runtime のライセンスに加えて、コンパイラが埋め込む標準ライブラリのソースの `<言語>.LICENSE` と `<言語>.NOTICE`（`ocaml`、`koka`、`fsharp`、`scala3`）、および `mimoid-hs-base.NOTICE` を入れる。
`mimoid-ocaml` が埋め込む OCaml のソースは LGPL なので、mimoid のために変えた `sys.ml` と、`camlinternalFormat.ml` から作った `mimoid_printf.ml` を含めて、`licenses/ocaml-stdlib/` にソースのまま入れる。
どれかが無いか、取得した OCaml か Koka のソースが固定したコミットのものでなければ、`scripts/package-compilers.sh` は失敗する。
各アーカイブはタグが指すコミットからビルドし、macOS と Linux は展開後に 7 言語のコンパイルで検証する。
公開前に全 3 ホストのアーカイブと `SHA256SUMS`（3 行）を `scripts/stage-compiler-release.sh` および `scripts/attach-compiler-release.sh` で検証し、リリースの下書きへ添付する（[ADR 0036](adr/0036-seven-language-compiler-release-assets.md)、[ADR 0151](adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)）。

## 回帰ベンチマーク基盤と静的命令計量

[benchmarks/](../benchmarks) 配下に 7 種類の共通ワークロード（`workloads.emet` および `workloads.json` の 6 種と、循環 `LetThunk` を用いた無限リストワークロード `cyclic_ones.emet` および `cyclic_ones.json`）、8 段階フリーリスト計測付き C ドライバ `driver.c`、および Node.js 検証ドライバ `driver.js` を備える（[ADR 0006](adr/0006-benchmark-harness-and-mssa-valtype.md)、[ADR 0009](adr/0009-cyclic-letthunk-and-perceus-drop.md)）。
`sh scripts/run-benchmarks.sh`（または軽量検証用の `--quick`）で Wasm とホストネイティブの実測値およびコンパイル統計を取得できる。
静的機械語とコンパイル内訳の計測では、[src/native/mod.rs](../src/native/mod.rs) 公開の `measure_aarch64_text_metrics` で AArch64 機械語セクションの総命令数、ロードおよびストア命令数、および分岐命令数を決定的に集計でき、`mimoid compile` に `--profile` または `--profile-json` を渡せばパス別時間と成果物サイズの内訳を本体だけで計測できる（[ADR 0028](adr/0028-builtin-compile-ir-and-size-profiler.md)）。
初期ベースライン記録およびその後の計測スナップショットは `docs/benchmarks/` に保存する。

## 人気ライブラリの上流テスト

`scripts/run-upstream-tests.sh inventory SOURCE_ROOT` は、6 言語各 20 件の選定マニフェストを検査し、引数のキャッシュにある `.fetched-rev` を照合する。出力の `uninvestigated` は上流のテスト定義が未確認であることを示す。固定キャッシュ印の一致は、上流スイートの通過とは別の段階である。[ADR 0357](adr/0357-run-pinned-popular-library-test-suites.md)。

`plan LOCK TARGET` は準備済みのバージョン 1 の依存ロックを検査し、依存順のノード、ソース、フィクスチャ、インクルードパスとリンク入力を表示する。ロックはタブ区切りで、`version`、`root`、`node`、`input`、`edge`、`flag` レコードを使う。`inspect-cabal MANIFEST SUITE GHC_VERSION` は Haskell2010 の Cabal ファイルから明示した `exitcode-stdio-1.0` スイートのソースと依存宣言を静的に抽出する。外部依存の固定とロック生成はこのコマンドの対象外である。[ADR 0358](adr/0358-build-upstream-test-dependency-graphs.md)。

`inspect-build LANGUAGE DEFINITION TARGET` は sbt の JVM テスト構成、Dune の単一 `test`、MSBuild の明示的な `Compile`、Koka のエントリから見えるローカル import、Idris 2 の ipkg の静的な範囲を読める。出力には依存や生成の宣言を含み、解決済みロックは別途準備する。`discover SOURCE_ROOT NEW_LOG_DIR` は固定キャッシュ印を照合し、120 本の候補定義に静的検査を適用する。各リポジトリの診断と集計を出力し、テスト実行段階は未実行として記録する。



`verify-closures REFERENCE_MANIFEST MIMOID_MANIFEST NEW_OUTPUT_DIR` は準備済みの二つのマニフェストにある依存ロック、ツール、入力のダイジェストを検査する。同じ対象と共有するソース・フィクスチャの識別子とダイジェストを要求し、順序付き引数を保存した検証済みの記録を出力する。`account-closures BUNDLE_ROOT` は選定済みの 120 行について、各経路のマニフェストの検証結果を集計する。各マニフェストのタブ区切りレコードは `version`、`engine`、`selection`、`lock`、`tool`、`input`、`approval`、`arg`、`env` を使う。ロック、ツールと入力のパスはマニフェストの親ディレクトリを基準に読む。マニフェスト検証は依存の自動取得や上流ツールの動的解決を行わない。[ADR 0368](adr/0368-freeze-complete-upstream-test-closures.md)。


`admit-splices MANIFEST SHA EXPECTED_PLAN ORIGINAL_ROOT EXPANDED_ROOT NEW_DIR` は、別途管理した期待計画と明示した台帳の SHA-256 を使って事前生成済みの Haskell splice 展開を検証する。パッケージ、リビジョン、GHC、依存グラフ、拡張と CPP 設定、元と展開後のソースの範囲とダイジェストを照合する。検証した UTF-8 本文を元のモジュール配置で新しいディレクトリに置く。このコマンドは GHC や splice を起動しない。[ADR 0365](adr/0365-prepare-explicit-haskell-splice-expansions.md)。

`run-stage LOCK TARGET APPROVAL WORK EXE [ARG...]` はロックを検査した後に、別途承認したコマンド一つを隔離バックエンドに渡す。現在は空の環境変数集合を要求する。macOS では上流プロセスからの fork と exec、`posix_spawn` を拒否する。信頼ホストから予定した子ステージを実行するときは `run-child-stage LOCK TARGET PARENT_APPROVAL CHILD_APPROVAL WORK ID EXE [ARG...]` を使う。親承認が子承認の ID とダイジェストを固定し、子承認の実行物、作業先、環境、引数が要求と一致したときに起動する。実行ファイルのみを列挙した従来の承認は上流の実行経路で拒否する。[ADR 0370](adr/0370-enforce-child-invocation-approvals.md)。未対応の環境や隔離エラーでは実行が失敗する。`compile-mcor` はソースのみの依存ロックから Mimoid の引数を組み立て、エントリと依存ソースを隔離内のコンパイラに渡す。入力と出力はログに残して比較できる。選定された上流スイートの全件実行は準備済みの依存ロックとランナーを揃えてから行う。

`check-guest PLAN APPROVED_SHA` は、承認済みの Linux ゲスト計画、固定物と既存の比較用マニフェストを検証する。静的検査を通過しても、信頼済みのゲスト監督プロセスが実行時の隔離と停止を確認できない場合は `isolation-unsupported` を返す。[ADR 0373](adr/0373-broker-upstream-build-tool-processes-in-a-linux-guest.md)。

`run-pair` は固定ロックと別々の承認、既存の専用作業ディレクトリを使って両経路のログを先に確保し、参照側の実行が失敗した場合も Mimoid 側の実行を試す。標準出力・標準エラー・終了値を経路別に記録し、両方が終了コード 0 の場合に ID を照合する。`compare SELECTION REFERENCE_STDOUT MIMOID_STDOUT` は、選択ファイルの各行を独立に確定したテスト ID として読む。双方の記録に同じ ID と `pass`、同じ出力が必要である。個別 ID を取得できないスイートは `compare-suite REFERENCE MIMOID` で、スイート入口、選択条件、実行件数、通過件数、終了値、出力を照合する。確定済みの結果は `summarize` で固定リビジョンに照合し、上流スイートと smoke test の通過件数を別々に集計する。OCaml の期待出力を照合する `compare-ocaml-expect` は、独立に確定した試験とチェックポイントが両ランナーの記録にあることを検査する。[ADR 0367](adr/0367-expand-pinned-ocaml-ppx-for-inline-tests.md)。


`mimoid-koka --koka-syntax-profile 3.1.3` は、明示指定した実行で `ctx` 式内の `_` を穴として扱う。元のソース位置、穴の個数の検査、評価順序を保持する。指定が無い場合は従来の構文を使い、未検証の版を指定すると入力を読む前に拒否する。固定した上流試験に使う参照版はプロジェクトの根拠から選ぶ。[ADR 0371](adr/0371-select-koka-context-hole-syntax-by-version.md)。

`mimoid-ocaml --dune-module-map FILE MAIN.ml ...` は、準備済みの Dune モジュール対応を読み込む。TSV の `unit` は所有元、単位名、マップのディレクトリからのソースパスを持つ。`export` は公開パスと所有元・単位名、`local` は所有元の内側の別名、`depends` は単位間の依存を記録する。マップの公開パスと所有元内の別名を名前解決に使い、宣言した依存順に初期化する。Dune からマップを自動生成する工程は未実装である。[ADR 0372](adr/0372-resolve-ocaml-dune-wrapped-library-modules.md)。

## 形式検証（Lean 4 と TLA+）

`formal/` 配下の Lean 4 証明（停止性 4 モジュール、マルチスレッド安全性 1 モジュール、および循環の回収 1 モジュール、`lean-toolchain` は `leanprover/lean4:v4.7.0`）は、`sorry`・`admit`・`sorryAx` 依存 0 件で実証明を完了済みである（[ADR 0102](adr/0102-lean-compiler-termination-proofs.md)、[ADR 0103](adr/0103-multithreaded-safety-proofs.md)、[lean-dependencies-termination.md](lean-dependencies-termination.md)、[lean-dependencies-multithreaded.md](lean-dependencies-multithreaded.md)、[ADR 0209](adr/0209-reclaim-cyclic-lazy-values.md)、[lean-dependencies-cycle-collection.md](lean-dependencies-cycle-collection.md)）。
また、並行プロトコル `formal/MultithreadedRcAndThunk.tla`（`formal/MultithreadedRcAndThunk.cfg`）の TLC 2.19 モデル検査結果も [lean-dependencies-multithreaded.md](lean-dependencies-multithreaded.md) に記録済みである。
`formal/HaskellThreads.tla` は、Haskell のスレッドが待つ規則と起こす規則を調べる（[ADR 0216](adr/0216-run-haskell-threads-and-processes.md)）。値がちょうど一つの `takeMVar` に順に届くこと、報告する循環が本物であること、プログラムが必ず終わることを、3 スレッド、`MVar` 1 個、サンク 2 個、操作 2 回ずつの範囲で確かめる。
安全点で順番が渡る動作（[ADR 0250](adr/0250-stop-haskell-computation-at-safepoints.md)）も持ち、一つの実行で 1 回まで起こる。
`MVar` の操作は、`prim'holdTurn` で順番を保持する間だけを一つの動作とし、起こすスレッドごとにも動作を分ける。

`scripts/ci/check-threads-model.sh` は、このモデルを `languages/common/src/threads.c` と `GHC.Internal.Conc` に両方の向きで照らす（[ADR 0475](adr/0475-check-the-thread-model-against-the-runtime.md)）。
モデルからコードへは、TLC 2.19 が書き出す状態の図の全ての遷移を本物の実装で再生し、一歩ごとに状態を比べる。
ふだんは 2 スレッドのモデルと、操作の数かサンクを減らした 3 スレッドのモデル二つを再生する。
PR は `--threads 2` で、毎晩は `--threads 3` で動かす（[ADR 0476](adr/0476-replay-three-threads-only-at-night.md)）。
`--threads 3` を付けると、減らさない 3 スレッドのモデルも再生し、実装に入れて見つかることを確かめる誤りを 6 個から 24 個に増やす。
コードからモデルへは、乱数で操作を選ぶプログラムの 12 本の記録と、`languages/haskell/tests/adr0216/` の `thunks.hs` と `order.hs` の記録の先頭の 3,000 行が、モデルの動作の列かを `formal/HaskellThreadsTrace.tla` で調べる。
土台は `languages/haskell/tests/adr0475/` にあり、C コンパイラに渡る `shim.c` の前後に足すので、製品のコードは変わらない。

`formal/HaskellThreads.map.tsv` は、`threads.c` のロックを取る関数、スレッドの場所、スレッドの欄、ファイルの `static` の変数が、モデルの何に当たるかを書く。
`cargo test` の `adr0475` は、`threads.c` にあって一覧に無い名前と、その逆を、名前を示して失敗にする。
モデルに無いもの（ハンドルの待ち、ほかのスレッドからの例外）は、理由の ADR とともに `-` と書き、記録の照合はそこで止める。
`scripts/ci/check-formal.sh` は全 6 `.lean` ファイルの型検査とコード内 `sorry`/`admit`/`sorryAx` ゼロ検査（および `--tla` 指定時の TLC 検査）を実行する（[ADR 0151](adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)）。

## mCore の関数についての証明の検査（`crates/mimoid-proof`、`formal/mcore/`）

各言語のコンパイラは、`--proofs <file>` を渡すと、mCore の関数についての Lean の証明と、TLA+ の仕様を検査してから出力を置く（[ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md)）。
Lean の証明の対象は、リンクと、出力の種類に応じたエフェクトの除去を終えた、最適化の直前の `FrontendCoreModule` である。
検査はコード生成と並行に進み、失敗すれば、出力を置かずに 0 でない値で終わる。
検査の結果は `ProofTable` に入り、`FrontendCoreModule` には入らないので、出力は `--proofs` の有無によらずバイト単位で同じである。

### 一覧のファイル

一覧はタブで区切った 4 列のファイルで、空の行と `#` で始まる行を読み飛ばす。

| 種類 | 2 列目 | 3 列目 | 4 列目 |
| --- | --- | --- | --- |
| `lean` | リンクした後の関数の名前。二つ以上なら `,` で区切る | 命題の名前 | 証明の名前 |
| `require` | 証明を必ず要する関数の名前 | `-` | `-` |
| `tla` | `-` | 仕様のファイル（`<モジュール>.tla`） | TLC の設定のファイル |

命題と証明の名前は `<モジュール>.<名前>` と書く。
モジュールのファイルは一覧と同じディレクトリから探し、名前の先頭から最も長く一致するファイルを使う。
仕様と設定のファイルは、一覧のディレクトリからのパスで書く。
次のものは、ファイルの名前と行番号を示すエラーにする。

- 列の数や種類が違う行と、2 回目の同じ行。一つの仕様に、設定の違う行をいくつ書いてもよい。
- プログラムに無い関数と、証明の行が無い `require` の関数。
- 命題のファイルが、証明のファイルか `Prog` を読み込むもの。Lean のモジュール（`Lean` で始まるもの）を読み込むもの。
- 命題のファイルのうち、`implemented_by`、`extern`、`unsafe`、`partial` を使うものと、`include_str`、`initialize`、`run_cmd`、`#eval` など、控えの鍵に入らないものを読みうる書きかたをするもの。命題のファイルが読み込むファイルも同じである。

### 検査の手順

`mimoid-proof` は、一覧の関数から届く関数を Lean のモジュール `Prog` に書き出す。
変数と join は、関数ごとに束縛の順の番号にする。
意味の定義に無い式は `unsupported` と書き出し、どの値にもならない。
関数の `assumes` は、本体を囲む `assume` として書き出す。

検査には Lean v4.36.0 を使い、次の順で進める。

1. `Prog` と命題のファイルだけを読み、行ごとの命題 `Goal.g<i>` を作る。そこから届く宣言を `leanexport` で書き出す。
2. `Goal.g<i>` が下の形であることを確かめる。続けて命題の定義を外側から開き、頭が `Computes`、`ComputesSeq`、`PartiallyComputes` のどれでもなければ失敗とする。
3. 証明のファイルを読み、`theorem Check.c<i> : Goal.g<i>` を作って、届く宣言を書き出す。
4. 書き出した宣言で、`Check.c<i>` の型が `Goal.g<i>` そのものであること、`Goal.g<i>` から届く宣言が 1 と同じであること、公理が `propext`、`Classical.choice`、`Quot.sound` だけであることを調べる。
5. 書き出した宣言を `con-leche` に渡し、全て受理されることを確かめる。

`Goal.g<i>` は、書き出した関数を含む全てのプログラムについての命題で、次の形をしている（[ADR 0474](adr/0474-prove-statements-for-every-program-containing-the-functions.md)）。

```text
∀ P : Mimoid.Program, P.Has Prog.program → <命題> P Prog.<関数> …
```

`P.Has Q` は、`Q` の全ての関数が、同じ番号で `P` にもあることを表す。
ほかに関数が無いことに頼る命題は、この形では証明できない。
証明のファイルは、`theorem solve_ok (h : P.Has Prog.program) : TotalsSpec.Solve P Prog.Main__solve` のように、`P` と仮定 `h` を取る定理を書く。

Lean は、`MIMOID_LEAN_BIN` のディレクトリ、`elan` が置いた場所、`PATH` の順に探す。
検査の要る行があるのに Lean が無ければ失敗とする。

### TLA+ の仕様の検査

`tla` の行は、設定の定数の範囲で仕様が性質を守ることを、TLC 2.19（TLA+ v1.7.4）で調べる。
検査は、Lean の検査と並行に進む。
合格は証明ではないので定理に数えず、報告には調べた定数を必ず出す。

```text
proofs: 2 theorems checked (1 from the cache), 1 specification checked within T = {1, 2}
proofs: a checked specification is no proof: it says nothing about other constants, or about whether the program follows it
```

仕様が二つ以上なら、一つ目の行は `within the constants below` とし、仕様ごとに定数の行を出す。
定数の無い設定は `within no constants` と出す。

TLC は、環境変数 `TLA2TOOLS_JAR` の `tla2tools.jar`（`PATH` の `java` で動かす）、`PATH` の `tlc` の順に探す。
`TLA2TOOLS_JAR` があるのにそのファイルが無ければ、`tlc` は使わずに失敗とする。
検査の要る行があるのに TLC が無い場合と、TLC が出力に書く版とリビジョンが 2.19 のものでない場合も、失敗とする。

TLC の「No error has been found」と終了コード 0 だけでは、合格としない。
初期状態が一つも無いときも、仕様が探索を途中で止めたときも、TLC はこの二つを返すからである。
合格とするのは、次の全てがそろったときである。

- 終了コードが 0 で、エラーのメッセージが無い。
- 探索の完了、状態の数、探索の深さのメッセージが、一つずつある。
- 見つけた状態が一つ以上あり、調べていない状態が残っていない。

#### 設定のファイル

mimoid は設定を読み、読み取ったものを書き直して TLC に渡す。
両者の読みかたが食い違い、報告に無い制限が効くことを防ぐためである。
使えるのは `CONSTANT`、`SPECIFICATION`、`INIT` と `NEXT`、`INVARIANT`、`PROPERTY`、`CHECK_DEADLOCK TRUE` だけである。
定数の値は、数、文字列、`TRUE` と `FALSE`、モデル値、それらの集合とする。
調べる範囲や性質を減らすのに報告の定数には現れないものは、次のとおり、行番号を示すエラーにする。

| 拒否するもの | 理由 | 代わりの書きかた |
| --- | --- | --- |
| `CONSTRAINT`、`ACTION_CONSTRAINT`、`SYMMETRY`、`VIEW`、`TYPE`、`TYPE_CONSTRAINT` | 一部の状態を調べなくなる | 仕様の定数で範囲を決める |
| `CHECK_DEADLOCK FALSE` | 途中で止まる動作を見逃す | 正常な終わりを、状態の変わらない一歩として仕様に書く |
| `T <- Small` の形の定数 | 値が報告に出ない | `=` で値を書く |

仕様のファイルでは、`TLCSet`、`TLCGet`、`RandomElement`、`JavaTime`、`Randomization` を使えない。
これらは、調べる状態を、仕様ではなく探索の進みかたや乱数で変える。
特に `TLCSet("exit", TRUE)` は、不変条件の違反があっても、全ての状態を調べたという出力のまま探索を終わらせる。
この検査はコメントの中の語も区別しない。

仕様が定数を使わずに自分で範囲を狭めていること（`x < 3` を動作の条件に書くなど）は検出しない。
状態が無限にある仕様では、TLC が終わらない。

#### 仕様が読み込むファイル

TLC は、仕様と、名前の現れる `.tla` だけを写した一時ディレクトリで動く。
写すのは、仕様と同じディレクトリにあり、仕様か、写した `.tla` の中にモジュールの名前が現れるファイルである。
`EXTENDS` や `INSTANCE` を構文として読まないので、使わないファイルを写すことはある。
必要なファイルを写し損ねたときは TLC が失敗するので、控えの鍵に入らないファイルを読んで合格することはない。
同じ理由で、`JAVA_TOOL_OPTIONS` などの環境変数は TLC に渡さない。

### 控え

`--proof-check` は、既定の `changed` なら変わった行だけを、`full` なら全ての行を検査する。
`off` は検査せず、検査しなかった定理と仕様の数を警告に出す。
合格した行は、一覧と同じディレクトリの `.mimoid-proofs/` に、鍵の SHA-256 を名前とするファイルで残す。
`lean` の行の鍵は、行の欄と命題、届く関数の名前と `Prog` での番号、変数の番号を付け直した mCore と注釈、使うコンストラクタと組み込み関数と CAF の宣言、`formal/mcore/` の中身、読み込む `.lean` のファイル、Lean の版、`mimoid-proof` のソース、許す公理から作る。
関数の番号は到達した順に付くので、一覧の途中に行を足すか、ある関数が呼ぶ関数が増減すると、後の番号がずれ、ほかの行も検査し直すことがある。
循環のエラーが示すソースの位置は鍵に入れないので、コメントの変更では検査し直さない。
`tla` の行の鍵は、行の欄、仕様と共に写す全ての `.tla`、読み取った設定、TLC の版、`mimoid-proof` のソースから作る。

### 合格が意味しないこと

合格しても、次の部分は正しいと仮定している。

- 命題とモデルが望む性質を表していること、意味の定義が mimoid の実行と合っていること。
- mCore を Lean の項に書き出す部分、フロントエンドが付ける注釈、最適化とコード生成とランタイム。
- `con-leche`、`leanexport`、OS、ハードウェア。

次の誤りは検出しない。

- 命題に書いていない性質（余分な評価、メモリ、速さ）の誤り。
- 前提を満たさない入力での誤りと、証明の無い関数の誤り。
- GHC と mimoid の意味の違い。

`PartiallyComputes` の命題は停止を述べないので、合格の報告にそのことを書く。
文字を Lean の `Char` で表す命題（`IsChar`）は、Haskell の `Char` にあるサロゲート（U+D800 から U+DFFF）を含まない。
`shortKagi` の命題もこれに当たり、サロゲートを含む文字の列については何も述べない。

仕様の合格は、ほかの定数での動作と、プログラムが仕様に従うことを示さない。
記録の照合の合格は、ほかの実行について何も示さない。

### `mimoid-proof`

`mimoid-proof` は、`.mcor` のファイルについて、関数の名前の一覧（`names`）、Lean のファイルの書き出し（`export`）、ビルドなしの検査（`check`）を行う。
`trace` は、プログラムの実行の記録を仕様と照らす。

#### 記録の照合（`trace`）

```text
mimoid-proof trace <spec.tla> --config <file> <log>
```

記録が仕様の動作の一つであれば合格し、そうでなければ、進めなくなった行を示して失敗する。
記録は、テスト用のプログラムが一行に一つの動作を書いたファイルである。

```text
Enter 1
Leave 1
```

一行は空白で区切り、最初の語が動作の名前、残りが引数である。
`Enter 1` は、仕様の定義 `Log_Enter` に 1 を渡したものと読む。
仕様には、次の定義を置く。

```text
vars == <<holder, done>>
Log_Enter(t) == Enter(t)
Log_Leave(t) == Leave(t)
```

- `Log_<名前>` は、動作の名前ごとの定義である。記録は `Log_` で始まる定義だけを指せるので、`Next` のような、どの一歩にも当てはまる定義を記録から使うことはできない。
- `vars` は、全ての変数の組である。漏れた変数があると、合うはずの記録が合わないことがある。

引数は、数字だけの語（先頭に `-` があってもよい）なら整数、ほかは文字列の値になる。
モデル値を使う設定では、`Log_` の定義の中で文字列から直す。
一行は、設定の `SPECIFICATION` か `NEXT` が許す一歩で、かつ `Log_` の定義も満たさなければならない。
設定からは定数と動作だけを使い、不変条件と時相の性質は調べない。

次の記録は、仕様と照らす前にエラーにする。

- 空の記録。記録の出し忘れと区別できない。
- 改行で終わらない記録。書いている途中で切れた行は、別の動作に見えることがある。
- 動作の無い行、名前に英数字と `_` のほかの文字がある行、`"`、`\`、制御文字、ASCII の外の文字がある行、TLC の整数の範囲（32 ビット）を超える数がある行。

行の切れ目で終わる記録は、プログラムが途中で止まったものでも合格する。

記録の照合は、仕様の n 番目の一歩を記録の n 行目で絞った探索で行う。
探索の深さが、進めた行の数を示す。
深さを使うのは、「全ての状態を調べた」という上の条件がそろった結果だけなので、TLC が途中で落ちても合格にも「合わない」にもならない。

#### 試験

Lean か TLC を動かす試験は `cargo test` に入れず、`scripts/ci/check-mcore-proofs.sh` と `scripts/ci/check-threads-model.sh` が CI の `formal` ジョブで動かす。
このスクリプトは `formal/mcore/` も検査し、次のことを確かめる。

- 意味の定義と付属の補題に、`sorry` や `axiom` などの禁止した語が無い。主な定理は `con-leche` に受理され、許した公理だけを使う。禁止した語の検査は `cargo test -p mimoid-proof` でも動く。
- `formal/mcore/examples/` の `proofs.tsv` が、`mimoid-hs` でコンパイルした `Totals.hs` で合格する。足し算を引き算に変えると失敗する。
- golem の関数 `shortKagi` についての証明が、`formal/mcore/examples/golem/` に写した `NestedKagi.hs` を使うプログラムで合格する。同じ検査の 2 回目は控えを使い、かぎ括弧の対を変えると失敗して出力を残さない。20 個の入力で、解釈器と、最適化ありとなしの生成物が同じ値を出す。
- Koka の `int` の関数についての証明が、`mimoid-koka` で合格する。
- `formal/mcore/examples/lock/` の、`MVar` のロックを使う `Threads.hs` を `mimoid-hs` でコンパイルして動かした記録が、`Lock.tla` に合う。ロックの 2 行を外したプログラムの記録と、空の記録は失敗する。
- `Int` と `Integer` を混ぜて自動で作った関数と、リストをたどる関数で、解釈器 `callN` が値を返す入力では、最適化ありとなしの生成物が同じ値を出す。意味の無い式に当たった入力は数えて表示し、1 割を超えれば失敗とする。

## CI 運用、実行時間予算、および独立ファジング（`fuzz/`、`scripts/fuzz.sh`）

CI は [ADR 0001](adr/0001-ci-docs-only-and-time-budget.md)、[ADR 0005](adr/0005-golem-style-docs-ci-skip.md)、[ADR 0025](adr/0025-per-language-independent-ci-filtering.md)、[ADR 0026](adr/0026-independent-coverage-fuzzing-and-input-hardening.md)、[ADR 0151](adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)、[ADR 0478](adr/0478-cancel-superseded-main-ci-runs.md)、[ADR 0479](adr/0479-share-compiled-test-artifacts-across-ci-shards.md)、[ADR 0480](adr/0480-rightsize-macos-ci-shards-and-linux-offload.md)、[ADR 0481](adr/0481-add-rust-build-cache-and-unify-cache-actions.md)、[ADR 0482](adr/0482-track-ci-total-compute-and-queue-metrics.md)、および [ADR 0488](adr/0488-remove-rust-cache-from-languages-job.md) に基づき、`.github/workflows/` の 8 ワークフローで構成する。

- `docs.yml`: `adr` ジョブによる `adr-guard v0.18.0` の検査（[ADR 0033](adr/0033-update-adr-guard-to-v0.14.0.md)、[ADR 0151](adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)）。`pull_request` は PR ごとに重複実行を取り消し、`main` への `push` は取り消さない。
- `ci.yml`: `changes`、`rust`、`targets`（対応するターゲットごとの `cargo check`）、`formal`（`formal/**`、`lean-toolchain`、`scripts/ci/check-mcore-proofs.sh` の対象、および `scripts/ci/check-threads-model.sh` の対象の変更時のみ起動。後者は、`--threads 2` で動かす）、`build-languages`（変更言語ごとの単一ビルド、`ubuntu-latest` での `fmt`、`clippy`、および Haskell 向け `wasm32-wasip1` 検査と圧縮アーカイブ共有、`retention-days: 1`、[ADR 0479](adr/0479-share-compiled-test-artifacts-across-ci-shards.md)、[ADR 0488](adr/0488-remove-rust-cache-from-languages-job.md)）、`languages`、`haskell-e2e`（`ubuntu-latest` は 32 shard 全量、`macos-15` は Darwin 固有および ABI 代表テストを上限 2 shard で実行、[ADR 0480](adr/0480-rightsize-macos-ci-shards-and-linux-offload.md)）、`language-tests`（`ubuntu-latest` のみ）の各ジョブと `ci` ゲート。全ジョブの `actions/cache` は SHA 固定の v6.1.0 へ統一し、Rust をコンパイルする各ジョブ（`rust`、`targets`、`rc-balance`、`small-first-arena`、`build-languages`）は `Swatinem/rust-cache` v2.9.3 でワークスペース成果物を `main` ブランチ限定で保存し、展開済みバイナリを実行する `languages` には配置しない（[ADR 0481](adr/0481-add-rust-build-cache-and-unify-cache-actions.md)、[ADR 0488](adr/0488-remove-rust-cache-from-languages-job.md)）。`concurrency` は `pull_request` を `ci-pr-<PR番号>`、`main` への `push` を `ci-push-refs/heads/main` へ束ねて双方で古い実行を自動キャンセルする（[ADR 0478](adr/0478-cancel-superseded-main-ci-runs.md)）。`languages/<言語>/test-seconds.txt` を持つ言語（Scala 3、OCaml、F#、Koka）の試験ファイルは、`scripts/ci/language-tests.sh` が、このファイルの秒数を使って、`languages` と、その言語の `language-tests` のどれか一つに割り当てる。ファイルを持たない言語の試験は、Haskell のほかは `languages` が全て動かす。`changes` ジョブは `scripts/test-release-assets.sh`、`scripts/test-lang-libs.sh`、および `scripts/test-adr0151.sh` も実行し、予算計測結果を `budget-results-*` アーティファクトとして出力する。
- `nightly.yml`: 毎晩の `warm-libpeghs-cache`、`windows-nightly`、`peg-hs-head-lib`（`tett23/peg-hs` の HEAD から `libpeghs` を作る）、`peg-hs-head`（その `libpeghs` で、言語ごとに分けて試験を動かす。Haskell は `languages/haskell/e2e-shard.sh` で 4 つに分ける）、`popular-libs-nightly`（F# は 2 つ、Scala 3 は 6 つのジョブに、`scripts/run-popular-libs.sh --shard` で分ける）、`ocaml-compare-bench`（[ADR 0286](adr/0286-compare-ocaml-values-by-structure.md) の実装の前と今の速さの比較。合否にしない）、`formal-nightly`（Lean 4、TLC 2.19、`scripts/ci/check-mcore-proofs.sh`、および 3 スレッドの `scripts/ci/check-threads-model.sh`）、`nightly-budgets`（[docs/scala3/budgets.md](scala3/budgets.md)、[docs/budgets-nightly.md](budgets-nightly.md)）、および通常 CI からオフロードした `macos-language-tests-nightly` と `macos-haskell-e2e-nightly`（[ADR 0480](adr/0480-rightsize-macos-ci-shards-and-linux-offload.md)）。`cancel-in-progress: false` により後続実行で取り消さない。実機でしか数えられない macOS の命令数の予算（[docs/budgets-manual-macos.md](budgets-manual-macos.md)）は、CI では計らず、手で計る。
- `official-tests.yml`: 週次および手動実行による 6 言語公式テストスイートの全量実行。
- `compiler-release.yml`: タグプッシュ等での 3 ホスト配布バンドル生成、添付、および失敗時の `report-ci-failure release` 報告ジョブ（タグ `push` 時は自動キャンセルしない）。
- `budget-report.yml`: `CI` と `Nightly verification` の完了時に `--report-from` で `budget-violation` issue を更新する分離報告ワークフロー（最小権限 `contents: read`、`issues: write`、`actions: read`）。`conclusion != 'cancelled'` の実行だけを対象とし、キャンセルされた `main` 実行では起票しない。`CI` の `default_branch` 実行完了時（および `workflow_dispatch` で `CI` の `run_id` を指定した時）は、全ジョブ JSON をページネーション付きで取得して `$RUNNER_TEMP/ci-run-jobs.json` へ保存し、`MIMOID_CI_JOBS_JSON` 経由で [docs/budgets-ci-run.md](budgets-ci-run.md)（`bin/ci-run-compute-seconds` による合計計算時間 `<= 3600` 秒と `bin/ci-macos-queue-seconds` による `macos-15` 最大キュー待ち時間 `<= 900` 秒）を事後計測し、`--fail-on-violation` を付けずに `budget-violation` issue へ記録する（[ADR 0482](adr/0482-track-ci-total-compute-and-queue-metrics.md)）。
- `report-ci-failure.yml`: `Nightly verification` と `Official Tests (Full)` の完了時に `report-ci-failure --run` で `ci-failure` issue を更新する分離報告ワークフロー（最小権限 `contents: read`、`issues: write`、`actions: read`）。
- `bench-compare.yml`: `workflow_dispatch` で固定 2 コミットの `scripts/run-benchmarks.sh --quick` 比較を実行し、未達時に `report-ci-failure bench` で報告するワークフロー。`suite` に `exe-heap` を選ぶと、代わりに [ADR 0239](adr/0239-reclaim-values-in-native-executables.md) の試験と、`bin/exe-heap-cost --cachegrind` による実行形式の命令数の比較を、x86_64 と aarch64 の Linux で動かす。結果は概要と成果物に残し、issue には報告しない。
`scripts/ci/changed-paths.sh`、`scripts/ci/needs-build.sh`（既定、`--languages`、および `--list`）、`scripts/ci/docs-refs.sh`、および `scripts/ci/gate.sh` により、ビルドやテストの入力として明示されていない文書ファイル（ルートおよび `languages/<lang>/` 配下直下の `README*` と `*.md` や `docs/?*` と `languages/*/docs/?*`）または独立ファジングパッケージ `fuzz/` 配下だけを変更した場合は `rust` と `languages` の両ジョブをスキップし、`changes` ジョブ内のスクリプトおよび参照検査だけは常に実行する。
`languages/<lang>/` の非文書ファイルのみを変更した場合は該当言語クレートだけ（`languages/common/` や `scripts/fetch-libpeghs.sh` または `scripts/build-languages.sh` の変更時は `common` と全 6 言語クレート）を `languages` マトリクスで検証して `rust` ジョブを省略する（`haskell` クレートは `RUST_TEST_THREADS=1` で実行、[ADR 0105](adr/0105-compile-speed-and-crate-splitting.md)）。
それ以外のルート変更では `rust` ジョブでフォーマット、Clippy、テスト、全 9 つの第 1 級ターゲットの `cargo check` を実行し、触れていない言語クレートは再ビルドせず、[予算一覧](budgets.md)に定めた 300 秒以内で完了する。夜間には `.github/workflows/nightly.yml` が `windows-latest` 上でのフルテスト・ネイティブ実行検証と `tett23/peg-hs` HEAD に対する互換性監視を実行する（[ADR 0122](adr/0122-windows-target-ci-release-and-nightly.md)）。また、6 言語の人気ライブラリ検証は各言語 20 種のマニフェスト `languages/<lang>/popular-libs.tsv` を備え、ローカルの既定実行および通常 CI では `scripts/fetch-popular-libs.sh` / `scripts/run-popular-libs.sh`（`--mode sample`）がランダムに 10 種だけを取得・コンパイルし、夜間 CI（`popular-libs-nightly`、`--mode full`）のみ全 20 種をビルドする（[ADR 0133](adr/0133-twenty-popular-libraries-and-sampling-ci.md)）。
カバレッジ駆動ファジングはルートパッケージのゼロ外部依存制約を守るため空の `[workspace]` を持つ独立パッケージ [fuzz/Cargo.toml](../fuzz/Cargo.toml)（`fuzz_mcore_binary`、`fuzz_mcore_structured`、`fuzz_json_and_emet_ast`、`fuzz_c_abi`）と補助スクリプト [scripts/fuzz.sh](../scripts/fuzz.sh)（`build`、`--smoke`、`run`、`repro`、`list`）へ分離し、長時間の連続ファジングは通常 PR CI では実行せず、`tests/fuzz_regression_adr0026.rs`（[ADR 0026](adr/0026-independent-coverage-fuzzing-and-input-hardening.md)）の決定論的回帰テストで常時検証する。
