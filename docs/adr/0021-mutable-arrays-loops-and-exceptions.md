# ADR 0021: 可変セル・配列・バイト配列・反復ループおよび同期例外

Status: superseded [{"part":"`ArrayNew` と `BytesNew` の「`len <= 0` は長さ `0` に丸める」と、境界の表の `len <= 0` の行のうち、負の長さ","by":["docs/adr/0258-refuse-unrepresentable-array-lengths.md"],"kind":"replace"}]

## 文脈

[ADR 0020](0020-float64-bitwise-and-string-primops.md) により `Float64`、ビット・符号なし演算、および拡張文字列プリミティブが整備されたが、対象 6 言語（Haskell/GHC、Scala 3、OCaml 5、F# 8、Koka 3、および Idris 2）の公式テストスイートと実運用 OSS ライブラリでは、不変データと単一モジュール内の代数的エフェクトだけでは表現できない 3 つの命令的・状態的要素が広く用いられている。

先行調査の[公式テスト試行報告](../research/official-testsuite-compilation-trial.md)および[OSS ライブラリ試行報告](../research/oss-libraries-compilation-trial.md)でも、Scala 3 の可変 `var` 再代入（112 箇所）・`while` ループ（63 箇所）・`try/catch`（53 箇所）、GHC の `IORef`/`MutVar#`/`MutableByteArray#`/`catch#`/`raise#`、OCaml の `ref`/`Array`/`Bytes`/`try ... with`、F# の `ref`/`array`/`try ... with`/`while`、Koka のローカル `var`/`vector`、および Idris 2 の `IORef`/`Buffer` が共通のブロッカーとして現れている。

本 ADR は、既存の純粋最適化と単調な Arena/Perceus 参照カウントの安全性を壊さずに、`MutRef`・`MutArray`・`ByteArray` の各可変データ構造、SSA ループへ直接降下する `While` 構文、および高階クロージャやモジュール境界を跨いで巻き戻せる同期例外 `Throw`/`TryCatch` を `mcore-ir` v2 と全バックエンドへ追加する。

## 調査した事項

現行コードベースを精査し、次の一次事実を確認した。

- **式とプリミティブの拡張余地（[src/mcore.rs](../../src/mcore.rs)、[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)）**：[src/mcore.rs](../../src/mcore.rs)（29–79 行および 88–185 行）の `PrimOp` はタグ `0..=47`（`Add`〜`StrSlice`）、`FrontendExpr`（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) 102–197 行）はタグ `0..=26`（`Var`〜`FloatLit`）を占めている。`expr_purity`（[src/mcore.rs](../../src/mcore.rs) 394 行）は現在 `Div`/`Mod`/`UDiv`/`UMod` のみを `PartialPure` とみなし、可変読み書きを `Impure` として保護する分岐を持たない。
- **Perceus RC と可変要素の安全性（[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)）**：`mssa.rs` の SSA 最適化（2375 行）は `is_pure_hoistable_inst`（[src/mssa.rs](../../src/mssa.rs) 1903–1936 行）を通じて `CSE`・`LICM` 対象を判定している。Wasm の `build_rt_rc_adjust`（[src/wasm.rs](../../src/wasm.rs) 1102–1186 行）は `val` を `i32` へ丸めてからアドレス判定を行っており、上位 32 ビットを持つ任意整数・浮動小数点ビット列との判別を持たない。またネイティブ側（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) 831–833 行）は現在 `has_thunks` が真のときだけ `DATA_OFF_HEAP_MIN`/`MAX` を更新している。
- **既存エフェクトと同期例外の違い（[src/mcore.rs](../../src/mcore.rs) 2337–2403 行）**：`CoreExpr::Handle`/`Perform` は静的単発・または CPS `Bounce` 経路（`bounce_returning_funcs`）を通じて継続捕捉を行うため、通常の高階クロージャ呼び出し（`ApplyClosure`）や `While` ループの深い位置から任意の例外を投げ、`try/catch` で巻き戻す用途には CPS オーバーヘッドとクロージャ伝搬が過大となる。

## 実装すること

### 1. 可変セル・配列・バイト配列プリミティブと安全性境界（[src/mcore.rs](../../src/mcore.rs)、[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)）

| `PrimOp`（ワイヤタグ） | 引数と返却型 | 純度と失敗境界 | ヒープ表現 |
| --- | --- | --- | --- |
| `RefNew` (`48`) | `(init) -> HeapPtr` | `Impure` | `24` バイト、`TAG_MUTREF`（`0x4D52_4546`）、`ptr_mask = 1`、`[16] = init` |
| `RefGet` (`49`) | `(r) -> Unknown` | `Impure`、`r == 0` なら `0` | `[r + 16]` を読み `Dup` して返す |
| `RefSet` (`50`) | `(r, val) -> Scalar(0)` | `Impure`、`r == 0` なら無操作 | `Dup(val)` 後に旧値 `Drop(old)`、続いて `[r + 16] = val` |
| `ArrayNew` (`51`) | `(len, init) -> HeapPtr` | `Impure`、`len <= 0` は長さ `0` に丸める | `16 + len * 8` バイト、`TAG_MUTARRAY`（`0x4D41_5252`）、`[8] = len` |
| `ArrayLen` (`52`) | `(arr) -> Scalar` | `TotalPure`、`arr == 0` なら `0` | `[arr + 8]`（`u32` を符号拡張なし `i64` 化） |
| `ArrayGet` (`53`) | `(arr, idx) -> Unknown` | `Impure`、範囲外なら `0` | `[arr + 16 + idx * 8]` を読み `Dup` して返す |
| `ArraySet` (`54`) | `(arr, idx, val) -> Scalar(0)` | `Impure`、範囲外なら無操作 | `Dup(val)` 後に旧要素 `Drop(old)`、続いて上書き |
| `BytesNew` (`55`) | `(len) -> HeapPtr` | `Impure`、`len <= 0` は長さ `0` に丸める | `16 + ((len + 7) & !7)` ゼロ初期化、`TAG_BYTEARRAY`（`0x4241_5252`）、`ptr_mask = 0` |
| `BytesLen` (`56`) | `(b) -> Scalar` | `TotalPure`、`b == 0` なら `0` | `[b + 8]`（`u32 -> i64`） |
| `BytesGet` (`57`) | `(b, idx) -> Scalar` | `Impure`、範囲外なら `-1` | `[b + 16 + idx]` の符号なしバイト値（`0..=255`） |
| `BytesSet` (`58`) | `(b, idx, byte) -> Scalar(0)` | `Impure`、範囲外なら無操作 | `byte & 0xFF` を `[b + 16 + idx]` へ書き込む |

- **`MutRef`/`MutArray` と `DropReuse` の共存**：可変セルや配列に格納されたヒープオブジェクトが後続のパターン照合で `DropReuse` に誤って再利用・破壊されないよう、`RefNew`/`RefSet`/`ArrayNew`/`ArraySet` は格納時に `Dup` を実行し、`RefSet`/`ArraySet` の上書き前には旧値を `Drop` する。
- **任意 `Unknown` 値に対する RC 防御（`has_mut_ops` ゲート）**：可変セルには整数、`Float64`（`-2.0` のビット列 `0xC000_0000_0000_0000` 等は 8 バイト整列）、`rodata` 文字列、およびヒープポインタが混在しうる。Wasm32 の `build_rt_rc_adjust` は上位 32 ビット非ゼロ値と `(memory.size << 16)` 外を弾き、ネイティブ AArch64/x86_64 は `has_mut_ops` が真のとき `DATA_OFF_HEAP_MIN..=DATA_OFF_HEAP_MAX` 範囲外を安全に無視する。さらに `__mimoid_drop` は `rc == 0` となった `TAG_MUTARRAY` の全 `len` 要素を順番に `Drop` してから解放する。
- **最適化との整合**：`ArrayLen`・`BytesLen` を除く上記可変読み書きプリミティブは `expr_purity` で `Purity::Impure`、`is_pure_hoistable_inst` で `false` とし、`CSE`・`LICM`・デッドコード削除で消去または並べ替えられないようにする。

### 2. `While` 反復構文、`Throw`、および `TryCatch`（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)、[src/mcore.rs](../../src/mcore.rs)、[src/mssa.rs](../../src/mssa.rs)）

- **`MCOR` v2 フラグと式タグ**：
  - `MCORE_BIN_FLAG_MUT_EXC_V2 = 0x0010` を `MCORE_BIN_KNOWN_FLAGS_V2` へ追加する。
  - `FrontendExpr::While { cond, body }`（タグ `27`）、`FrontendExpr::Throw(expr)`（タグ `28`）、`FrontendExpr::TryCatch { body, catch_var, handler }`（タグ `29`）を追加し、対応する `CoreExpr` バリアントを追加する。
  - 新規プリミティブ（`48..=58`）または新規式（`27..=29`）を含むモジュールは自動的に `schema_version = 2` と `MCORE_BIN_FLAG_MUT_EXC_V2` を付与し、`v1` ストリームでの出現を拒否する。
- **`While` の直接 SSA ループ降下**：`CoreExpr::While { cond, body }` は `mssa.rs` でヘッダブロック `hdr_bb`・本体ブロック `body_bb`・脱出ブロック `exit_bb` の 3 ブロック構成へ直接降下し、`exit_bb` で Unit 値 `0` を返す。
- **検査付き同期例外巻き戻し（`SsaInst::ExcThrow` / `ExcCheck` / `ExcTake`）**：
  - 実行時状態に `EXC_ACTIVE`（0 または 1）と `EXC_VAL`（`i64`）を追加し、`program_has_exceptions(program)` が偽のモジュールでは例外チェックと追加命令を一切出力しない。
  - `FuncBuilder` に `catch_stack: Vec<BlockId>` を持たせ、`TryCatch { body, catch_var, handler }` ごとに捕捉ブロック `catch_bb` と合流ブロック `done_bb` を生成する。`Throw(e)` は `ExcThrow { val }` 実行後に最も内側の `catch_bb` へ分岐（同一関数内に捕捉が無ければ関数から早期 `Return(0)`）し、`TryCatch` の `catch_bb` は先頭で `ExcTake` を実行して `EXC_ACTIVE = 0` へ戻してから `handler` を評価するため、入れ子の `TryCatch` や `catch` 節内からの再送出も追加のハンドラスタックなしで正しく動作する。
  - `program_has_exceptions` が真の間は、`Call`・`ApplyClosure`・`ApplyClosureStep`・`Force` の直後に `ExcCheck` と条件分岐を挿入し、`EXC_ACTIVE != 0` なら同一関数の `catch_bb` または呼び出し元へ巻き戻す（ただし既知の `TotalPure` 直接呼び出しと `TailCall` はチェック不要）。
  - 遅延サンクの `Force` 補助関数は、サンク評価から例外が未処理で返った場合（`EXC_ACTIVE != 0`）にサンク状態を `EVALUATED` へ確定させず `UNFORCED` へ戻し、`0` を返して例外を呼び出し元へ伝搬させる。
  - トップレベルの `_start` / 埋め込みエントリが `EXC_ACTIVE != 0` で終了した場合は、Wasm トラップまたは構造化エラー終了（`ERR_HOST_EFFECT` / 非ゼロ終了コード）として扱う。

## 実装しないこと

- 継続を複数回再開する一般非同期例外やスタックレス継続の汎用化は本 ADR の対象外とする（既存の `CoreExpr::Handle`/`Perform` で扱う）。
- スレッドを跨ぐ可変参照やアトミック CAS 操作はマルチスレッドランタイム ADR へ委ね、本 ADR では単一スレッド実行モデルを対象とする。

## 不変条件

| ID | 不変条件 | 確認観点 |
| --- | --- | --- |
| I1 | `RefNew`/`RefGet`/`RefSet`、`Array*`、`Bytes*` の読み書き結果と境界処理が Wasm32 と ARM64 で一致する | `Ref` の自己更新・閉包共有、範囲外 `ArrayGet = 0`・`BytesGet = -1`・`BytesSet` の下位 8 ビットマスクが双方で一致すること |
| I2 | `MutRef` と `MutArray` に整数・`Float64`・`rodata`・ヒープポインタを混在格納して解放してもクラッシュや `DropReuse` 破壊が起きない | `-2.0`（`0xC000_0000_0000_0000`）や大整数、コンストラクタ（後続の `case` で再利用候補となる値）を格納・上書きした後に安全に解放・読み出しできること |
| I3 | `While` ループが反復回数に比例したスタック消費や CPS フレーム確保なしに正しく停止・状態更新する | 10,000 回反復の `While` ループで `MutRef` / `MutArray` を更新し、Wasm32・ARM64 とも期待値を返すこと |
| I4 | `Throw`/`TryCatch` が関数呼び出し・`ApplyClosure`・`While`・入れ子 `TryCatch`・遅延 `Force` を跨いで巻き戻す | 深い再帰・高階クロージャ・`Force` 内の `Throw` が外側の `TryCatch` で捕捉され、未捕捉トップレベル例外のみ異常終了すること |
| I5 | `MCOR` v2 フラグ `0x0010` の往復シリアライズと v1 ヘッダでの拒否が保たれる | 全新規 `PrimOp`（`48..=58`）と `While`/`Throw`/`TryCatch` が v2 で往復し、v1 デコードで失敗すること |
| I6 | 可変命令・例外未使用の既存ワークロードの性能予算が劣化しない | [ADR 0015](0015-known-closure-and-constructor-unboxing.md) の AArch64 `mem_insns <= 1160` および既存全テストが回帰なく通過すること |

### 境界と既知条件の整理

| 境界条件 | 期待される振る舞い | 対応不変条件 |
| --- | --- | --- |
| `ArrayNew(len, init)` / `BytesNew(len)` の `len <= 0` | 長さ `0` の配列・バイト配列を生成し、`ArrayLen` / `BytesLen` は `0` を返す | I1 |
| `ArrayGet` / `ArraySet`・`BytesGet` / `BytesSet` の負添字または `>= len` | 範囲外読みは `ArrayGet = 0`、`BytesGet = -1`、範囲外書きは無操作となる | I1 |
| `MutArray`/`MutRef` 内の `0xC000_0000_0000_0000`（`Float64` 等） | `Dup`/`Drop` がヒープ範囲外として無視し、メモリアクセス違反を起こさない | I2 |
| `TryCatch` の `catch` 節内での再 `Throw` と入れ子 `TryCatch` | 内側捕捉時に `EXC_ACTIVE` を即座に `0` へ戻すため、再 `Throw` が外側 `TryCatch` へ届く | I4 |
| `Force` 中の `Throw` | サンクを `EVALUATED` へ確定させず `UNFORCED` に戻して再試行可能性と伝搬を保つ | I4 |

## 受けいれ条件

- A1：`tests/mutable_loops_and_exceptions_adr0021.rs` に定義した不変条件 `I1`–`I5` の全テストが Wasm32 実行、ARM64 実行、および Linux x86_64 コード生成で成功する。
- A2：既存の全テストスイート、`adr0015` の `mem_insns <= 1160` 予算、`--no-default-features` ビルド、`c-abi` ビルド、および `adr-guard` 検証がすべて成功し、`Cargo.toml` の `[dependencies]` が空のまま保たれる。

## テスト設計

1. `MCOR` v2 ラウンドトリップと境界検査（`adr0021_i5_mcor_mut_exc_roundtrip_and_v1_reject`）：`PrimOp` `48..=58` と `While`/`Throw`/`TryCatch` の往復および v1 ヘッダ拒否を確認する。
2. 可変セル・配列・バイト配列・ループ（`adr0021_i1_i2_i3_refs_arrays_bytes_and_while`）：`MutRef` のクロージャ共有と置換、`MutArray` のポリモーフィック混在（整数・`-2.0` float・コンストラクタ＋`DropReuse` 安全性検証）と範囲外処理、`BytesNew`/`Get`/`Set`、および 10,000 回 `While` ループを Wasm32・ARM64 で実行し、x86_64 バイナリ生成も検証する。
3. 同期例外（`adr0021_i4_try_catch_unwind_closures_and_thunks`）：直接呼び出し・高階クロージャ経由・`While` ループ内・入れ子 `TryCatch`・再 `Throw`・遅延サンク `Force` 内からの `Throw`、ならびに未捕捉例外時の異常終了（Wasm トラップ / 非ゼロ終了）を検証する。

## トレードオフ

- スレッドローカル相当の例外状態フラグ方式は `setjmp`/`longjmp` や DWARF 巻戻し表を不要にし、Wasm32 と libc 非依存を含む全ネイティブターゲットへ一貫して最小実装を提供できる反面、`has_exceptions` 有効モジュールの非純粋関数呼び出し直後に 2 命令のフラグ検査コストが加わる。ただし例外未使用モジュールには一切出力されないため、既存ワークロードへの影響はない。

## 参考文献

- [公式コンパイラテストスイートを用いた GHC と Scala 3 のコンパイル検証](../research/official-testsuite-compilation-trial.md)
- [OSS ライブラリの Wasm・ARM64 コンパイル試行報告](../research/oss-libraries-compilation-trial.md)
