# ADR 0162: トップレベルの 0 引数束縛を CAF にする大域サンクセル

Status: superseded-pending {"changes":[{"part":"実装すること 1. フロントエンドからの CAF の指定のうち、純粋さが MutOrHostEffect のものを拒む部分と、不変条件 I7 の MutOrHostEffect の関数を拒む部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"},{"part":"実装すること 2. CAF セルのうち、result_traced を ret_type の may_be_heap_ptr で決める部分と、セルを初期値つきでデータ領域に置く部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"},{"part":"実装すること 4. 状態遷移のうち、CAF の出自を出自の表に CAF セルの番地を鍵として載せる部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"},{"part":"実装すること 5. ライブラリの出力での初期化と不変条件 I5 のうち、ネイティブとマルチスレッドの Wasm のセルを初期値に戻す部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"}],"depends":["docs/adr/0161-report-cyclic-thunk-with-frontend-origin.md"]}

## 文脈

mimoid は、トップレベルの 0 引数の関数を参照するたびに、その関数を呼び出して評価し直す。
値を一度だけ評価して覚える大域の場所 (CAF、constant applicative form) が IR にもバックエンドにも無いためである。
そのため、トップレベルの束縛が評価の途中で自分を再び要求しても、評価中であることを検出できない (調べた事項 4)。

一方、フロントエンドの `tett23/emet` は、`tett23/emet ADR 0134` でトップレベルの 0 引数束縛を CAF (実行ごとに一度だけ評価してメモ化し、評価中の再要求を `E04102` とする) と決めた。
emet の木構造の評価器と mSSA VM はこの意味に従うが、mimoid でコンパイルしたネイティブは止まらず、Wasm は範囲外のメモリアクセスでトラップするか止まらない。
emet の試験 (`tests/adr0135.rs:802-805`) は、この差のためにトップレベルの行をネイティブと Wasm で試さずにいる。

そこで本 ADR (ベースコミット `eed2abbdbf412e45dbedb1f88a76031af385f315`) は、フロントエンドが指定したトップレベルの 0 引数の関数を、データ領域に置いた不滅の大域サンクセル (CAF セル) で評価する仕組みを定める。
CAF セルは、ヒープのサンクと同じ配置と状態遷移を持ち、既存の `__mimoid_force` でメモ化と循環の検出を受ける。
循環の報告は [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の仕組みに従う。

## 調査した事項

`tett23/mimoid` の `origin/main` (`eed2abbdbf412e45dbedb1f88a76031af385f315`) と、emet が固定している `d05d60e8f9ce9194eab6a6629bc072913d4d154d` を調べた。
`git diff d05d60e8 origin/main -- crates` の出力は 0 行であり、以下の行番号は両方の版で同じである。

### 1. IR に大域の可変の場所が無いこと

`SsaInst` (`crates/mimoid-ir/src/mssa/llir.rs:106-366`) の 51 の変種には、大域の値を読み書きする命令が無い (`global` と `static` を含む行は 0 行)。
`SsaProgram` (`llir.rs:12-17`) は `funcs`、`ctors`、`host_effects`、`reachable_ctors` だけを持つ。
`CoreExpr` は `define_expr_node!` (`crates/mimoid-ir/src/expr.rs:12`) の 34 の変種を持ち、大域の値を表す変種は無い。
`CoreProgram` (`crates/mimoid-ir/src/mcore/ir.rs:198-205`) は `syms`、`funcs`、`func_by_sym`、`ctors`、`host_effects` を、`FrontendCoreModule` (`crates/mimoid-ir/src/frontend_ir.rs:66-73`) は `schema_version`、`source_lang`、`ctors`、`builtins`、`host_effects`、`funcs` を持ち、どちらも大域の値を表す欄を持たない。
コードと文書 (`docs/` を除く) を `rg -i '\bCAF\b'` で探しても、該当は 0 件だった。

### 2. 0 引数の関数の参照の降ろし方

`crates/mimoid-ir/src/mssa/lower.rs:3174-3184` は、`CoreExpr::Var(name)` の `name` が 0 引数の関数のとき、`SsaInst::Call { func: name, args: [] }` を出す。
引数 0 の `CoreExpr::App` も、末尾でない位置では `SsaInst::Call` に (`lower.rs:3461-3474`)、末尾の位置では `lower_tail_expr` (`lower.rs:2226`) で `SsaTerm::TailCall` に (`lower.rs:2255`)、自分への末尾の参照ならループの先頭への分岐に (`lower.rs:2244-2252`) 降ろす。
したがって、参照ごとに関数の本体を評価し直し、結果を覚えない。
emet は、`src/compiler/mcore.rs:3108-3113` で、0 引数の束縛の参照を `Var` ではなく引数 0 の `App` (末尾の位置では `is_tail: true`) にしている。

### 3. ヒープのサンクセルの配置

aarch64 の `SsaInst::AllocThunk` (`crates/mimoid-native/src/aarch64.rs:6407-6439`) は、32 バイト以上のセルに次を書く。
`+0` に参照カウント `1`、`+4` に `TAG_THUNK`、`+8` に `THUNK_STATE_UNFORCED`、`+12` に `meta` (最上位ビットが `result_traced`、下位が捕捉の数)、`+16` にサンク関数のアドレス、`+24` から捕捉 (無いときは `0`) である。
参照カウント `i32::MAX` のセルは不滅として扱われ、`SsaInst::MakeImmortal` (`aarch64.rs:6251-6259`) がこの値を書く。
Wasm の `dup` と `drop` も `i32::MAX` を不滅として扱う (`crates/mimoid-wasm/src/wasm/runtime_emit.rs:52-56`、`113-117`)。
Wasm のセルは同じ配置で、`+16` に関数の表の添字を `i64` で持つ (`crates/mimoid-wasm/src/wasm/codegen.rs:1563`)。
`+12` の `result_traced` は、サンクの値の式から `thunk_result_traced` (`lower.rs:2725-2759`) で決まり、ヒープのポインタになりえない値では `0` である。
評価済みにするとき、`__mimoid_force` は値を `+24` に、`result_traced` だけを `+12` に、`0` を `+16` に書く (`aarch64.rs:2532-2536`)。

### 4. emet での再現

emet の impl/adr-0135 (`3f1b6f9`) の debug ビルドで、次のトップレベルの束縛を aarch64-apple-darwin の実行形式と wasm32-wasip1 (`wasmtime 50.0.1`) にして、12 秒の時間制限で動かした。
`tk` と `enc` は `tests/adr0135.rs:23-37` の補助関数である。

| ソース | ネイティブ | wasm32-wasip1 |
| --- | --- | --- |
| `xs = lazy xs`、`main = enc (tk 3 xs)` | 12 秒で止まらない (時間制限の終了コード `142`) | 終了コード `134`、`wasm trap: out of bounds memory access` |
| `f n = x + n`、`x = f 1`、`main = x` | 12 秒で止まらない (`142`) | 終了コード `134`、`out of bounds memory access` |
| `c = False`、`x = c ? 1 : x`、`main = x` | 12 秒で止まらない (`142`) | 12 秒で止まらない (`142`) |
| `xs = 1 : lazy xs`、`main = enc (tk 3 xs)` (循環するが生産的) | `2814` (正しい) | `2814` (正しい) |

同じ `x = c ? 1 : x` を `where` に置くと、ネイティブは `brk` で終了コード `133`、Wasm は `unreachable` で終了コード `134` になり、サンクの循環として検出される ([ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の調べた事項 1、2)。
`x = c ? 1 : x` では、`x` の本体の自分への末尾の参照がループの先頭への分岐に降りる (調べた事項 2) ので、止まらないと考える。
これはコードを読んだ判断であり、生成したコードでは確かめていない。
ほかの行でネイティブが止まらないのは末尾呼び出しで呼び出しが続くため、Wasm の範囲外のアクセスはヒープかスタックが尽きるためと推測するが、確かめていない。

## 実装すること

### 1. フロントエンドからの CAF の指定

`FrontendCoreModule` と `CoreProgram` に `cafs: Vec<CafDecl>` を足す。
`CafDecl` は、CAF にする関数の名前 `func` と、循環を報告する出自 `origin: Option<OriginId>` ([ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md)) を持つ。
`cafs` に無い 0 引数の関数は、今と同じく参照ごとに呼び出す。
したがって、emet のほかのフロントエンド (Haskell、Koka、OCaml など) の振る舞いは変わらない。

検証 (`FrontendCoreModule` の検証) は、次の `CafDecl` を拒む。
`func` が存在しないもの、引数を一つ以上持つもの、純粋さが `Purity::MutOrHostEffect` のもの、同じ `func` を二度挙げたもの、`origin` が `origins` の範囲の外のものである。
最適化は、CAF の関数を参照の場所へインライン展開しない。

### 2. CAF セル

各 CAF に、データ領域の不滅のサンクセルを一つ置く。
配置はヒープのサンクセル (調べた事項 3) と同じとし、初期値は次のとおりとする。
`+0` は `i32::MAX`、`+4` は `TAG_THUNK`、`+8` は `THUNK_STATE_UNFORCED`、`+16` は CAF の入口の関数 `__mimoid_caf_{func}` (ネイティブではアドレス、Wasm では関数の表の添字)、`+24` は `0` である。
`+12` の捕捉の数は `0` とし、`result_traced` は `func` の戻り値の型 `ret_type` がヒープのポインタになりうる (`may_be_heap_ptr`) ときに `1`、そうでないときに `0` とする。
`__mimoid_caf_{func}` はサンク関数の呼び出しの規約 (`__thunk_self` を受ける) に従い、`func` を引数なしで呼んだ結果を返す。
マルチスレッドの出力では、ヒープのサンクセルと同じ原子的な状態遷移と `owner_tid` を使う。

### 3. 参照の降ろし方と新しい命令

`SsaInst` に `CafRef { dst: VReg, caf: String }` を足す。
`CafRef` は、CAF セルのアドレスを `dst` に置き、参照カウントを変えない。
`cafs` にある関数への参照は、`Call` と `TailCall` の代わりに `CafRef` と `Force` に降ろす。
対象は、`CoreExpr::Var` の 0 引数の参照 (`lower.rs:3174`)、末尾でない引数 0 の `App` (`lower.rs:3461`)、末尾の引数 0 の `App` (`lower.rs:2233`、自分への参照のループへの分岐を含む) の全てである。
末尾の位置では、`Force` の結果を返す。
ネイティブはデータ領域への再配置 (aarch64 の `adrp`/`add`、x86_64 の `lea` の RIP 相対) で、Wasm は線形メモリの静的な番地の定数で `CafRef` を降ろす。

### 4. 状態遷移

CAF セルの状態は、ヒープのサンクと同じく次の 3 つをとる。

| 状態 | 意味 | 強制したとき |
| --- | --- | --- |
| `THUNK_STATE_UNFORCED` (初期化前) | まだ評価していない | `BLACKHOLE` にして `__mimoid_caf_{func}` を評価し、結果を `+24` に覚えて `EVALUATED` にする |
| `THUNK_STATE_BLACKHOLE` (評価中、マルチスレッドでは同じ値の `THUNK_STATE_EVALUATING`) | 評価の途中 | 同じスレッドなら循環として [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の報告をする。出自は `CafDecl.origin` |
| `THUNK_STATE_EVALUATED` (評価済み) | 値を覚えている | 覚えた値を `dup` して返す |

CAF の出自は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の表に、`+16` の値ではなく CAF セルの番地を鍵として載せる。
循環を検出したとき、セルの番地が CAF セルの番地の範囲にあればこの鍵で引き、なければ [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の `+16` の鍵で引く。
マルチスレッドの出力や例外の巻き戻しの後は評価中のセルの `+16` が書き換わる ([ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の調べた事項 6) が、CAF セルの番地は変わらないので、CAF の循環はどの出力でも出自を報告できる。

評価中に例外が出たときは、ヒープのサンクと同じロールバック ([ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md)、[ADR 0158](0158-native-thunk-id-dup-before-return.md)) で `UNFORCED` に戻し、次の強制で評価し直す。

### 5. ライブラリの出力での初期化

`__mimoid_reset_heap` は、全ての CAF セルを初期値 (状態、`meta`、`+16`、`+24`) に戻す。
ヒープを捨てた後に、セルが捨てたヒープの値を指したまま残らないようにするためである。
`+16` を戻すのは、評価済みにするときに `+16` に `0` が書かれ (`aarch64.rs:2532-2536`)、例外のロールバック (`unwind_error_pending`) が `+16` を `__mimoid_thunk_id` に書き換えうる (`aarch64.rs:2568-2578`) ためである。

### 6. バイナリ形式

`cafs` は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の `origins` と同じく、バイナリ形式の mcore-ir ([ADR 0016](0016-binary-mcore-ir-and-crate-api.md)) に新しいフラグ `MCORE_BIN_FLAG_CAFS_V2` で書く。
`cafs` が空のモジュールは、フラグを立てず、今と同じバイト列になる。

### 7. emet 側の同期

emet は、別の emet ADR で、トップレベルの 0 引数の値束縛を `cafs` に挙げ、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の `origins` に `E04102` の文面を入れる。
`tests/adr0135.rs:802-805` のトップレベルの行を試さない措置をやめ、ネイティブと Wasm で `E04102` を確かめる。

## 実装しないこと

`cafs` に挙げない 0 引数の関数を自動で CAF にすることはしない。
Haskell などのフロントエンドで CAF を使うかは、それぞれの ADR で決める。
CAF の値を実行の途中で解放する仕組み (CAF の回収) は入れない。
実行形式では、CAF の値はプロセスの終わりまで残る。
引数を持つ関数のメモ化はしない。
大域の可変の変数を一般に読み書きする命令 (`load`/`store`) は入れず、CAF セルの参照だけを足す。

## 型とデータ構造

```rust
// crates/mimoid-ir/src/mcore/ir.rs (CoreProgram に足す欄)
pub cafs: Vec<CafDecl>,

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CafDecl {
    pub func: String,
    /// 循環の報告に使う出自 (ADR 0161)。`None` は既定の文面。
    pub origin: Option<OriginId>,
}

// crates/mimoid-ir/src/frontend_ir.rs (FrontendCoreModule に足す欄)
pub cafs: Vec<CafDecl>,

// crates/mimoid-ir/src/mssa/llir.rs
pub struct SsaProgram {
    // 既存の欄に加えて
    pub cafs: Vec<CafDecl>,
}

// crates/mimoid-ir/src/frontend_ir.rs
pub const MCORE_BIN_FLAG_CAFS_V2: u16 = 0x0200;

pub enum SsaInst {
    // 既存の変種に加えて
    /// CAF セルのアドレスを `dst` に置く。参照カウントを変えない (ADR 0162)。
    CafRef { dst: VReg, caf: String },
}
```

CAF セルの大きさは、ヒープのサンクセルの最小と同じ 32 バイトとし、8 バイトに揃える。

## 不変条件

- I1: `cafs` に挙げた関数 `c` について、一度の実行 (ライブラリでは `__mimoid_reset_heap` の間) で `c` の本体を評価する回数は、`c` を何度参照しても高々 1 回である。ただし、評価が例外で終わった回は数えない。
- I2: `c` の評価が終わらないうちに同じスレッドが `c` を再び強制すると、ネイティブと wasm32-wasip1 の実行形式は 10 秒以内に [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) I1 と [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) I2 のとおりに終わり、報告する出自は `CafDecl.origin` である。
- I3: `cafs` を空にしたプログラムの出力 (値、標準出力、終了コード)、生成した関数の集まり、バイナリ形式のバイト列は、本 ADR の前と同じである。
- I4: CAF の値は参照の場所でヒープの値と区別なく使え、ライブラリの出力で呼び出しの戻り値を全て解放した後の `__mimoid_heap_in_use()` は、`cafs` を空にした同じプログラムの値に、評価済みの CAF の値とそこからたどれる値のバイト数を足したものに等しい。
- I5: `__mimoid_reset_heap` の後、全ての CAF セルは初期値と同じ内容を持ち、次の参照で評価し直す。
- I6: CAF の評価が例外で終わった後に再び参照すると、本体を評価し直し、例外が出なければ値を返す。
- I7: 検証は、引数を持つ関数、`MutOrHostEffect` の関数、存在しない関数、重複、範囲の外の `origin` を挙げた `CafDecl` を拒む。
- I8: マルチスレッドの出力で、二つのスレッドが同じ CAF を同時に強制しても、本体の評価は 1 回で、両方が同じ値を得る。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `cafs` が空 | 今と同じ出力 | I3 |
| `cafs` に一つ、`main` が 0 回参照 | 本体を評価しない | I1 |
| 同じ CAF を `main` が 1 回参照 | 評価 1 回、値を返す | I1, I4 |
| 同じ CAF を `main` が 1,000 回参照 (評価の回数を `ReadOnlyEffect` の外部の効果の呼び出しの回数で数える) | 評価 1 回 | I1 |
| `xs = 1 : lazy xs` を CAF にし、`main = enc (tk 3 xs)` | `2814` | I1, I4 |
| `xs = lazy xs` を CAF にし、`main = enc (tk 3 xs)` | 10 秒以内に終了コード `70` と出自の文面 | I2 |
| `f n = x + n`、`x = f 1` で `x` を CAF にする | 10 秒以内に終了コード `70` と出自の文面 | I2 |
| `c = False`、`x = c ? 1 : x` で `x` を CAF にする | 10 秒以内に終了コード `70`。`c = True` なら `1` | I1, I2 |
| ライブラリで、`Int` のリストを返す CAF を参照する関数を呼び、戻り値を解放する | `__mimoid_heap_in_use()` の差が CAF のリストのバイト数に等しい | I4 |
| CAF の本体が条件つきで例外を投げ、捕捉した後に条件を変えて再び参照する | 2 回目に値を返す | I6 |
| ライブラリで CAF を評価し、`__mimoid_reset_heap` の後に再び呼ぶ | セルが初期値に戻り、2 回目も同じ値を返す | I5 |
| 引数 1 つの関数を `cafs` に挙げる | 検証のエラー | I7 |
| マルチスレッドの出力で 2 スレッドが同じ CAF を同時に強制する | 評価 1 回、同じ値 | I8 |

## 受けいれ条件

- A1: `crates/mimoid-ir/tests/adr0162.rs`、`crates/mimoid-native/tests/adr0162.rs`、`crates/mimoid-wasm/tests/adr0162.rs` が不変条件の表の全ての行を確かめて通り、既存の試験も通る。
- A2: aarch64-apple-darwin と x86_64 (Linux) の実行形式、および wasm32-wasip1 を `wasmtime` で動かして、I2 の 3 つの循環の行が 10 秒以内に終了コード `70` で終わる。
- A3: emet の同期の ADR の試験で、`tests/adr0135.rs` の `top_level_` の 3 行がネイティブと Wasm で `E04102` を出す。

## テスト設計

- `crates/mimoid-ir/tests/adr0162.rs`:
  - `adr0162_i3_empty_cafs_unchanged`: `cafs` が空のとき、降ろした `SsaProgram` が本 ADR の前と同じ (`CafRef` を含まない) ことと、バイナリ形式のバイト列が変わらないことを確かめる。
  - `adr0162_i7_caf_validation_rejects_invalid_decls`: 検証が拒む 5 通りを確かめる。
- `crates/mimoid-native/tests/adr0162.rs` と `crates/mimoid-wasm/tests/adr0162.rs`:
  - `adr0162_i1_i4_caf_evaluated_at_most_once`: CAF の本体に置いた `ReadOnlyEffect` の外部の効果の呼び出しの回数で、参照 0 回、1 回、1,000 回のときの評価の回数を数える。
  - `adr0162_i1_i4_productive_cycle_returns_2814`: `xs = 1 : lazy xs` 相当の Core を組み、`2814` を確かめる。
  - `adr0162_i2_caf_cycle_exits_70`: 不変条件の表の 3 つの循環の行を、10 秒の時間制限で動かし、終了コード `70` と文面を確かめる。
  - `adr0162_i4_caf_heap_in_use_after_release`: ライブラリの出力で、`cafs` が空のときと CAF にしたときの、戻り値を解放した後の `__mimoid_heap_in_use()` の差を確かめる。
  - `adr0162_i5_reset_heap_reinitializes_caf_cells`: ライブラリの出力で評価、`__mimoid_reset_heap`、再評価を行い、セルの内容と値を確かめる。
  - `adr0162_i6_caf_exception_rollback_and_retry`: 例外のロールバックの後の再評価を確かめる。
  - `adr0162_i8_mt_caf_single_evaluation`: マルチスレッドの出力で同時の強制を確かめる。
- A2 の手順: aarch64-apple-darwin と x86_64 (Linux) の CI のジョブ、または手元の機械で、`adr0162_i2_caf_cycle_exits_70` を動かす。

## トレードオフ

第一の案は、mimoid が 0 引数で純粋な関数を全て自動で CAF にするものである。
フロントエンドの変更が要らないが、Haskell などのほかのフロントエンドの振る舞いとメモリの使い方が一度に変わり、CAF の値が実行の終わりまで残ることで、今は回収される大きな値が残りうる。
emet の求める循環の報告の出自も渡せない。
影響の範囲が広いので、本 ADR では採らず、フロントエンドが `cafs` で選ぶ形にする。

第二の案は、大域の可変の変数を一般に読み書きする `GlobalLoad`/`GlobalStore` の命令を足し、初期化前、評価中、評価済みの状態をフロントエンドか mimoid の変換が Core の上で組み立てるものである。
CAF のほかにも使えるが、メモ化、循環の検出、例外のロールバック、マルチスレッドの待ちを、`__mimoid_force` とは別にもう一度実装することになる。
二つの実装の食い違いが新しい不具合の元になるので、採らない。

本 ADR が採る第三の案は、CAF をデータ領域の不滅のサンクセルとし、既存の `__mimoid_force` に任せるものである。
メモ化、循環の検出、ロールバック、マルチスレッドの扱いをそのまま使え、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の出自の報告も同じ経路で働く。
代わりに、`__mimoid_reset_heap` がセルを戻す処理と、`unwind_error_pending` がセルの `+16` を書き換えることへの備えが要る。
また、CAF の値は回収されないので、大きな CAF はメモリを使い続ける。

## 参考文献

- [ADR 0016: バイナリ形式 mcore-ir の採用、mcore-ir JSON の破棄、およびクレート直接入力 API の整備](0016-binary-mcore-ir-and-crate-api.md)
- [ADR 0157: 深いサンク強制連鎖と標準ライブラリ文字列連結のスタック消費削減](0157-reduce-deep-thunk-force-stack-depth.md)
- [ADR 0158: ネイティブ `__mimoid_thunk_id` による子サンク返却前の参照カウント増加](0158-native-thunk-id-dup-before-return.md)
- [ADR 0160: 非末尾 `Force` を含む深いサンク連鎖の反復継続スタック](0160-iterative-non-tail-force-continuation-stack.md)
- [ADR 0161: 循環サンクのエラーをフロントエンドの出自つきで外へ伝える](0161-report-cyclic-thunk-with-frontend-origin.md)
- `tett23/mimoid` `eed2abbdbf412e45dbedb1f88a76031af385f315` (`d05d60e8f9ce9194eab6a6629bc072913d4d154d` と `crates` の差分なし): `crates/mimoid-ir/src/mssa/llir.rs:12-17,106-366`、`crates/mimoid-ir/src/expr.rs:12`、`crates/mimoid-ir/src/mcore/ir.rs:198-205`、`crates/mimoid-ir/src/frontend_ir.rs:66-73`、`crates/mimoid-ir/src/mssa/lower.rs:2226-2255,2725-2759,3174-3184,3461-3474`、`crates/mimoid-native/src/aarch64.rs:2532-2536,2568-2578,6251-6259,6407-6439`、`crates/mimoid-wasm/src/wasm/runtime_emit.rs:52-56,113-117`、`crates/mimoid-wasm/src/wasm/codegen.rs:1563`
- `tett23/emet` `3f1b6f90e3ef92c0a1125ae2f55052eb7e3b32e0` (impl/adr-0135): `docs/adr/0134-keep-explicit-lazy-thunks.md`、`docs/adr/0135-diagnose-non-productive-cycles.md`、`src/compiler/mcore.rs:3108-3113`、`tests/adr0135.rs:23-37,802-805`
