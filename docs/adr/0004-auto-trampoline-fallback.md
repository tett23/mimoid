# ADR 0004: 末尾再帰最適化不可時の自動トランポリン変換

Status: accepted

## 文脈

現在の `mimoid` は、自己末尾再帰を同一関数内の分岐ループへ変換し、相互末尾再帰や外部末尾呼出しを `SsaTerm::TailCall` として WebAssembly の `return_call` またはネイティブの末尾ジャンプ命令へ低下させている（[ADR 0002](0002-emet-wasm-poc.md)、[ADR 0003](0003-tier1-build-targets.md)）。
しかし、末尾呼出し最適化（TCO）を適用できない経路では、現状すべて通常の関数呼出しへフォールバックしているため、深い再帰でコールスタックを使い切る問題が残っている。
本 ADR は、既存の TCO が効く経路のゼロオーバーヘッド性を保ったまま、TCO が効かないすべての再帰および末尾呼出しを自動でトランポリン変換する設計を定める。

## 調査した事項

現在のコードベースを精査し、TCO が効かない原因となる以下の一次事実を確認した。

- `src/mssa.rs`（236–279 行、338–361 行）では、`CoreExpr::App { is_tail: true, .. }` が自己再帰のときだけ `loop_header` への `SsaTerm::Br` に低下し、他関数への末尾呼出しは `SsaTerm::TailCall` になる。
- `src/mcore.rs`（117–120 行）および `src/mssa.rs`（695–708 行）では、クロージャ適用 `CoreExpr::CallClosure` が `is_tail` 情報を持たず、末尾位置にあっても `SsaInst::ApplyClosure` と `SsaTerm::Return` の組として通常のクロージャ適用呼出しに低下する。
- `src/wasm.rs`（2007–2017 行）では、`TailCallMode::PlainCall`（`--no-tail-call` 指定時）の `SsaTerm::TailCall` がトランポリンではなく通常の `call`（`0x10`）および `return`（`0x0F`）を出力する。
- `src/native/aarch64.rs`（1422–1440 行）では `args.len() > 8` の `SsaTerm::TailCall` が通常呼出し `bl_sym` と `ret` にフォールバックし、`src/native/x86_64.rs`（1373–1391 行）では `args.len() > 6` の `SsaTerm::TailCall` が通常呼出し `call_sym` と `ret` にフォールバックする。
- `src/wasm.rs`（972 行、1810–1845 行）、`src/native/aarch64.rs`（1314–1330 行）、および `src/native/x86_64.rs`（1265–1281 行）のいずれでも、クロージャのヒープ表現は `24 + captures.len() * 8` バイトを確保しており、オフセット 20 から 23 の 4 バイト領域が未使用である。さらに、`src/wasm.rs`（1772 行）、`src/native/aarch64.rs`（1285 行）、および `src/native/x86_64.rs`（1236 行）の `SsaInst::LoadTag` はオフセット 4 の 32 ビットタグを符号付き 32 ビット値として読み込む。
- `src/native/aarch64.rs`（958–970 行）および `src/native/x86_64.rs`（936–948 行）のクロージャアダプタは、`captures` の数がレジスタ引数上限（AArch64 は 8 個、x86_64 は 6 個）未満の固定個数であることを前提にレジスタへ展開している。また `src/wasm.rs`（1867–1871 行）は `ApplyClosure` に 0 個の引数を渡すと何もしないため、サンク起動にはダミー引数を 1 個渡す必要がある。

## 実装すること

本 ADR では、`mCore` 上での非末尾再帰の自動 CPS（継続渡しスタイル）変換と、`mSSA` 上での TCO 不可末尾呼出しの自動トランポリン変換の 2 段構成を実装する。

### 1. `CoreExpr::CallClosure` と `SsaTerm::TailApplyClosure` による末尾情報の保存

`src/mcore.rs` の `CoreExpr::CallClosure` に `is_tail: bool` フィールドを追加し、式変換時に変数経由または部分適用由来の末尾クロージャ呼出しへ `is_tail` を伝播させる。
`src/mssa.rs` の `SsaTerm` には `TailApplyClosure { closure: VReg, args: Vec<VReg> }` を追加し、`lower_tail_expr` が `CoreExpr::CallClosure { is_tail: true, .. }` を `SsaTerm::TailApplyClosure` へ低下させるようにする。

### 2. `mCore` における非末尾再帰の自動 CPS 変換

`src/mcore.rs` で型クラス単相化、Algebraic Effect の低下、正格化、簡約、および不要依存引数除去を終えた後に、`rewrite_non_tail_recursion` パスを実行する。
同パスは `CoreProgram` の静的呼出しグラフから Tarjan 法で強連結成分（SCC、自己再帰 1 関数を含む）を求め、次のどちらかを満たす再帰 SCC を非末尾再帰と判定する。

- 同一 SCC 内の関数を呼び出す `CoreExpr::App` のうち、`is_tail == false` のものが 1 つ以上存在する。
- 再帰 SCC 内の関数が、非末尾位置（`is_tail == false`）に `CoreExpr::CallClosure` を持ち、その戻り値を使って後続の演算やデータ構築を行う。

判定された SCC に属する各関数 `f(p_1, ..., p_n)` に対して継続引数 `__k` を末尾に追加した関数 `f__cps(p_1, ..., p_n, __k)`（`is_pub: false`）を生成し、元の関数 `f`（元の `is_pub` を保持する）は恒等継続クロージャ `__tramp_id(x) = x` を渡して `f__cps(p_1, ..., p_n, Closure(__tramp_id, []))` を末尾呼出しする薄いラッパへ書き換える。
`f__cps` の本体変換は式中の左内側から最初の非末尾対象呼出しを切り出し、残余計算と現在の継続 `__k` の自由変数を捕捉する新しいトップレベル継続関数 `__tramp_k_<id>(caps..., hole)` を生成して、その本体も再帰的に CPS 変換する。
これにより、線形再帰、相互非末尾再帰、および木構造の多重再帰を含め、再帰経路のすべての呼出しが `App { is_tail: true }` または `CallClosure { is_tail: true }` へ変換される。

なお、自己末尾再帰のみで構成され `is_tail == false` の再帰呼出しを持たない SCC はこの変換の対象外とし、既存の自己ループ最適化をそのまま維持する。

### 3. `mSSA` における統一トランポリン降格 (`lower_trampolines`)

ターゲット情報（`TargetTriple`）および末尾呼出しモード（`TailCallMode`）が定まった段階で、`src/mssa.rs` に `lower_trampolines` パスを実行し、ターゲット上で直接 TCO できない末尾呼出しだけを統一トランポリンへ変換する。
直接 TCO できない末尾呼出しの基準は次のとおりである。

| 末尾呼出しの種類 | TCO 不可と判定する条件 | 維持される既存 TCO 経路 |
| --- | --- | --- |
| 自己ループ `SsaTerm::Br` | （なし。常に TCO 済み） | 同一関数内分岐ループ |
| `SsaTerm::TailCall`（Wasm 3 種） | `TailCallMode::PlainCall` のとき | `TailCallMode::ReturnCall` の `return_call` |
| `SsaTerm::TailCall`（`aarch64-*`） | `args.len() > 8` のとき | `args.len() <= 8` の直接 `b` 命令 |
| `SsaTerm::TailCall`（`x86_64-*`） | `args.len() > 6` のとき | `args.len() <= 6` の直接 `jmp` 命令 |
| `SsaTerm::TailApplyClosure` | すべてのターゲットおよびモード | （なし） |

TCO 不可の末尾呼出しを 1 つでも持つ関数、およびそこから `SsaTerm::TailCall` で到達可能な関数群と末尾呼出し先クロージャ群をトランポリン参加集合 $T$ とする。
$T$ に属する各関数 `g(params...)` について、バウンス構造体を返す本体関数 `g__tramp_step(params...)` を生成し、元の関数 `g(params...)` は `g__tramp_step` を起動して完了まで反復するトランポリンループ（`tramp_loop`）へ置き換える。

### 4. `Bounce` 表現、多引数パック、およびクロージャステップフラグ

トランポリンがやり取りするステップ戻り値 `Bounce` は、符号付き 32 ビット読込み時に正の値となる 2 つの専用タグを持つ既存の `SsaInst::AllocCon` セルで表現する。

- **完了値（Done）**: タグ `TAG_TRAMP_DONE = 0x5452_444E`（1 フィールド `[val]`）。ループ側は `LoadField(b, 0)` で結果を取り出し、`Drop` 後に `Return(res)` する。
- **継続ステップ（More）**: タグ `TAG_TRAMP_MORE = 0x5452_4D52`（1 フィールド `[step_thunk]`）。ここで `step_thunk` は、対象関数の引数を `AllocCon(tag: 0, fields: args)` に梱包した単一ポインタ `pack` 1 個だけを捕捉しダミー引数 1 個を受け取る固定 2 引数関数 `callee__tramp_thunk(pack, _dummy)` のクロージャとする。

`step_thunk` を常に固定 2 引数（捕捉 1 個およびダミー引数 1 個）に統一することで、元の関数が 0 引数または 9 引数以上であっても、Wasm の 0 引数ノーオペレーション制約やネイティブアダプタのレジスタ数制限に一切触れず全 7 ターゲットの既存クロージャ機構だけで起動できる。

また、`TailApplyClosure { closure, args }` をトランポリンから安全に実行するため、全ターゲットの `MakeClosure` で未使用だったオフセット 20 の 4 バイト領域を **クロージャステップフラグ（`0` は生値返却、`1` は `Bounce` 返却）** として定義し、部分適用クロージャ生成時（`build_rt_apply1` および `__mimoid_apply1`）もこの 4 バイトを新クロージャへコピーする。
さらに、`mssa::SsaInst` にオフセット 20 を読み出す `ClosureFlags { dst: VReg, closure: VReg }` を追加する。
トランポリン内で `TailApplyClosure` を実行する共通ステップ関数は、対象クロージャを実行した後に `ClosureFlags` を確認し、フラグが `1` なら戻り値をそのまま次の `Bounce` として返し、フラグが `0` なら戻り値を `TAG_TRAMP_DONE` に包んで返すことで、通常関数クロージャと CPS 継続クロージャが混在してもポインタ誤解釈を起こさない。

### 5. CLI、最適化統計、および既存経路との整合

`OptimizationStats` に CPS 変換した関数数 `cps_functions_converted` およびトランポリン変換した関数数 `trampolines_lowered` を追加する。
既存の `--no-tail-call` オプションは引き続き Wasm の `return_call` 出力を抑止しつつ、今後は `PlainCall` 時に自動トランポリン変換が発動することで、オプション指定時も相互末尾再帰のスタック安全性を維持する。
`--no-opt` 指定時であっても、`TailCallMode::PlainCall`、ネイティブ多引数、および末尾クロージャ適用に対するスタック安全性の保証として `lower_trampolines` を実行する設計とし、TCO が効かない状態でのサイレントなスタック溢れを防ぐ。

## 実装しないこと

- ユーザー定義 Algebraic Effect の一般継続（`GeneralCont`）そのもののインタープリタ化（既存の `lower_handles_in_expr` が生成した継続関数と `CallClosure` は、本 ADR の末尾伝播とトランポリンにより自動的にスタック安全化される）。
- `return_call_indirect` やネイティブ間接末尾ジャンプ（レジスタ経由の直接末尾跳躍）の独自追加。本 ADR は既存の間接呼出し規約を保ったまま、`Args` パックと `Bounce` ステップにより全 7 ターゲットを一律にカバーする。
- すでに自己ループ化（`SsaTerm::Br`）またはレジスタ上限内直接 `TailCall` で処理できている関数へのトランポリン挿入。

## 不変条件

- I1: 呼び出し後に演算やコンストラクタ構築を含む自己非末尾再帰、多重非末尾再帰、および相互非末尾再帰のプログラムは、コンパイル時に自動 CPS 変換とトランポリン化が行われ、深さ 100,000 回の直線再帰および深い再帰木でもコールスタックを消費せず期待結果を返す。一方、自己末尾再帰のみから成る関数は `mCore` の CPS 変換および `mSSA` のトランポリン化を受けず、引き続き単一関数内の `SsaTerm::Br` ループへ低下する。
- I2: `CoreExpr::CallClosure` が末尾位置に現れた場合は `SsaTerm::TailApplyClosure` へ低下してトランポリン経由で実行され、高階関数や継続クロージャを用いた深さ 100,000 回の末尾呼出しでもスタックオーバーフローを起こさない。
- I3: WebAssembly ターゲットにおいて `TailCallMode::PlainCall`（`--no-tail-call`）を指定したとき、`SsaTerm::TailCall` を含む相互末尾再帰は自動トランポリン変換により 100,000 回以上の反復を完走し、`TailCallMode::ReturnCall`（既定）の直接 `TailCall` は引き続き `return_call` 命令（`0x12`）を出力する。
- I4: ネイティブターゲットで引数がレジスタ渡し上限（`aarch64-*` では 9 個以上、`x86_64-*` では 7 個以上）を超える `SsaTerm::TailCall` は自動トランポリン変換により 100,000 回以上の相互再帰でもスタックオーバーフローせず、レジスタ上限以内の直接 `TailCall` は引き続き末尾ジャンプ命令（`b` または `jmp`）を出力する。
- I5: トランポリン対象の継続クロージャと通常の生値返しクロージャを混在させるプログラムでも、クロージャヘッダオフセット 20 のフラグおよび部分適用コピーにより生値を `Bounce` ポインタと誤認せず、全 7 つの第 1 級ターゲットで `Cargo.toml` の依存ゼロ制約および全既存テスト（`fmt`、`clippy`、`cargo test`）を通過する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 自己末尾再帰のみ（例: 累積変数付き `sum_acc(100000, 0)`） | CPS 変換されず `Br` ループへ低下し、`cps_functions_converted == 0` かつ期待値で終了する | I1 |
| 自己非末尾再帰（例: `sum_n(n) = if n <= 0 then 0 else n + sum_n(n - 1)` で `n = 100000`） | 自動 CPS 変換とトランポリン化によりスタック溢れせず `5000050000` を返す | I1 |
| 非末尾木再帰（例: `fib(20)` 相当の左右両枝再帰）および相互非末尾再帰 | 両枝の継続が連鎖末尾化され正しい値（`6765` 等）を返す | I1 |
| 末尾位置のクロージャ適用を含む 100,000 回の再帰高階関数（`apply_loop`） | `SsaTerm::TailApplyClosure` からトランポリン経由でスタック溢れせず完了する | I2, I5 |
| Wasm で `--no-tail-call`（`TailCallMode::PlainCall`）を指定した 100,000 回相互末尾再帰 `even`/`odd` | `return_call` を使わずにトランポリンで完走し、既定 `ReturnCall` 時は `0x12` を出力する | I3 |
| ARM64（引数 9 個）および x86-64（引数 7 個）の 100,000 回相互末尾再帰 | トランポリン経由でスタック溢れせず完走し、引数 6 個以下の相互末尾再帰は `b` / `jmp` を保つ | I4 |
| 生値返しクロージャ（部分適用含む）を末尾で呼ぶ関数と再帰継続の混在モジュール | `ClosureFlags` により生値と `Bounce` が正しく判別され全 7 ターゲットで検証を通過する | I2, I5 |

## 受けいれ条件

- A1: `tests/trampoline_adr0004.rs` の結合テストが、自己末尾再帰非劣化、非末尾再帰 100,000 段実行、相互末尾再帰の `--no-tail-call` 実行、多引数（9 個以上）相互末尾再帰、末尾クロージャ高階再帰、および通常クロージャ混在のすべての境界入力について、`wasmtime` / `node` およびネイティブ実機（`aarch64-apple-darwin` 直接実行）または `objdump` 検証で期待結果を返すことを確かめる。
- A2: 既存の結合テスト群（`tests/poc_adr0002.rs`、`tests/poc_adr0003.rs`、`scripts/test-emet-poc.sh`、`scripts/test-compiler-build.sh`）が回帰なくすべて成功する。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、全 7 ターゲットの `cargo check`、および `adr-guard` がすべて成功する。

## テスト設計

- 実装前に `tests/trampoline_adr0004.rs` へ `adr0004_i1_...` から `adr0004_i5_...` までの失敗テストを先に追加し、実装前の状態で非末尾 100,000 回再帰や `--no-tail-call` 相互再帰またはネイティブ多引数再帰が失敗、スタックオーバーフロー、または期待未達成になることを確認する。
- その後、`src/mcore.rs` の `CallClosure` 拡張および `rewrite_non_tail_recursion`、`src/mssa.rs` の `TailApplyClosure` / `ClosureFlags` / `lower_trampolines`、ならびに `src/wasm.rs` / `src/native/aarch64.rs` / `src/native/x86_64.rs` の `MakeClosure` オフセット 20 対応を実装し、各不変条件テストを順次通す。
- 最後に、`node`、`wasmtime`、および `aarch64-apple-darwin` 実機直接実行（深い再帰が実際に OS のスタック制限下で落ちず完走すること）と Linux ターゲット向けバイナリ検証（`objdump -d`）を実行して受けいれ条件を確かめる。

## トレードオフ

- **汎用 CPS と統一 `Bounce` 方式の採用**: 末尾呼出し TCO 不能時だけを対象にする方式と比べ、`mCore` に自動 CPS 変換を置くことで呼び出し後に演算や `MakeCon` が続く非末尾再帰も一切書き換えなしでスタック安全にできる一方、非末尾再帰の深い枝では継続クロージャをヒープに割り当てるためメモリ確保コストが発生する。既存の自己末尾再帰とレジスタ内直接末尾呼出しを厳格に除外することで、本来 TCO が効く高速パスには一切の追加コストを与えない。
- **`mSSA` 層での変換とコードジェネレータ最小変更**: トランポリンループと多引数 `pack` を各ターゲットのアセンブラや Wasm エンコーダごとに個別実装せず、`mSSA` の `AllocCon` / `MakeClosure` / `ClosureFlags` へ落とすことで、全 7 ターゲットの保守箇所を極小化できる。

## 参考文献

- [ADR 0002](0002-emet-wasm-poc.md)
- [ADR 0003](0003-tier1-build-targets.md)
- [仕様案](../../docs/research/backend-specification-draft.md)
- [最適化手法の調査](../../docs/research/optimization-techniques-and-llvm-triage.md)
