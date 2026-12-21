# ADR 0163: 知らない名前の組み込みをビルドで拒み、照合の失敗で実行を止める

Status: accepted-pending

## 文脈

mimoid のコード生成は、実装していない名前の組み込みの呼び出し (`BuiltinCall`) を、エラーにせずに定数 `0` にする。
wasm、aarch64、x86_64 の三つのコード生成が同じ形をしており、ビルドも実行も成功するため、利用者は誤りに気づけない。

この振る舞いは、フロントエンドの `tett23/emet` で誤った値を生んでいる。
`tett23/emet ADR 0136` (提案中) は、emet の mCore への変換の誤りで、`List.sum [1, 2, 4]` がネイティブと wasm で `7` ではなく `0` になることを調べた。
原因の一つは、emet が定義の無い関数を組み込みとして mimoid に渡し、mimoid がそれを `0` にすることである。
もう一つは、emet が照合の失敗を `__match_fail` という名前の組み込みとして渡し、mimoid がこれも `0` にすることである。
照合の失敗は本来は実行を止めるべき事態であり、`0` を値として返すと、誤りが後の計算に紛れる。

そこで本 ADR (ベースコミット `eed2abbdbf412e45dbedb1f88a76031af385f315`) は、知らない名前の組み込みをビルド時のエラーにし、`__match_fail` と `__assume_fail` を実行時の失敗として扱うと決める。
二つの変更は同じ版に入れる。
`__match_fail` は emet の多くの関数に入るので、一つめだけを入れると、そうした関数を含むプログラムがビルドできなくなるためである。
コードの注釈が「`0` を返す組み込み」と呼ぶ名前の扱いもあわせて決める。
実行形式での失敗の報告の形は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) (提案中) の循環サンクの報告と揃える。

## 調査した事項

調査は 2026-12-22 に、`tett23/mimoid` の `origin/main` (`eed2abb`) と、emet が `Cargo.toml:14-15` で固定している `d05d60e8f9ce9194eab6a6629bc072913d4d154d` で行った。
`git diff d05d60e8 eed2abb -- crates | wc -l` の出力は `0` であり、以下の `crates/` の行番号は両方の版で同じである。
`src/` の行番号は `eed2abb` のものである。

### 1. コード生成の既定の枝

三つのコード生成は、`SsaInst::Builtin` を名前と引数の数の組で照合し、どれにも当たらない組を既定の枝で `0` にする。
wasm は `crates/mimoid-wasm/src/wasm/codegen.rs:1823-1829` で `i64.const 0` を書き、注釈は `// Stub for host/golem-doc IR builtins (returns 0)` である。
aarch64 は `crates/mimoid-native/src/aarch64.rs:6612-6617` で `asm.mov_imm64(rd, 0)` を、x86_64 は `crates/mimoid-native/src/x86_64.rs:6796-6801` で `asm.mov_ri64(rd, 0)` を出す。
照合の始まりは `codegen.rs:1774`、`aarch64.rs:6562`、`x86_64.rs:6746` である。
三つの関数は、どれも `Result<(), LowerError>` を返す (`codegen.rs:458`、`aarch64.rs:5502`、`x86_64.rs:5649`)。
したがって、既定の枝でエラーを返す形に変えられる。

三つのコード生成が実装する名前は、次の五つの組だけである (`codegen.rs:1775-1811`、`aarch64.rs:6563-6605`、`x86_64.rs:6747-6789`)。
照合は引数の数も含むので、知っている名前でも引数の数が違えば既定の枝に入る。

| 名前 | 引数の数 |
| --- | --- |
| `List.length` | 1 |
| `List.reverse` | 1 |
| `List.range` | 2 |
| `List.isEmpty` | 1 |
| `String.length` | 1 |

同じ名前の一覧は、ほかに 2 か所で別々に書かれている。
`crates/mimoid-native/src/lib.rs:210-216` は、`String.length` を除く四つを呼び出しとして扱う。
`crates/mimoid-ir/src/mssa/types.rs:1391-1396` は、五つの戻り値の型を決め、ほかの名前を `ValType::Unknown` にする。

### 2. `BuiltinCall` が SSA の命令になるまで

フロントエンドの `FrontendExpr::BuiltinCall` は、`crates/mimoid-ir/src/frontend_ir.rs:1501-1523` で `CoreExpr::BuiltinCall` になる。
宣言のある名前は、引数の数が宣言と違えば `builtin '<名前>' expects <宣言> args, got <実際>` で失敗し (`frontend_ir.rs:1503-1511`)、このエラーは `src/lib.rs:200` で `CompileErrorKind::Validation` になる。
宣言の種別が `BuiltinKind::Div` で引数が二つのときだけ割り算の演算に変わり、`BuiltinKind::Stub` の名前はそのまま残る。
`BuiltinKind` は `Div` と `Stub` の二つである (`crates/mimoid-ir/src/builtins.rs:46-49`)。
mimoid が既定で登録する組み込みは `div` だけである (`builtins.rs:107-117`)。
mSSA への変換は、`crates/mimoid-ir/src/mssa/lower.rs:3480-3495` で名前を確かめずに `SsaInst::Builtin` を出す。
`SsaInst::Builtin` を作る箇所は、ここだけである (`git grep -n "SsaInst::Builtin {" eed2abb -- crates src`)。
mSSA への変換の前に、mCore の最適化は、公開の関数、`main`、`mimoid_entry` から到達しない関数を消す (刈り込み、`crates/mimoid-ir/src/mcore/prune.rs:138-167`)。
刈り込みは最適化が有効なときだけ行い (`crates/mimoid-ir/src/mcore/mod.rs:61-68,86-90`)、計量が `Exact` のときは最適化が無効になる (`src/lib.rs:435`)。
mSSA への変換の誤りは、`src/lib.rs:467` で `CompileErrorKind::Lowering` に、コード生成の誤りは `src/lib.rs:522` で `CompileErrorKind::Backend` になる。

### 3. 「`0` を返す組み込み」の出どころ

mimoid の中で、実装の無い名前の `BuiltinCall` を作るのは、Emet の PoC のフロントエンド (`src/emet/`) だけである。
`src/emet/builtins.rs:256-346` の `emet_builtins` は、80 個の名前を `BuiltinKind::Stub` で登録する。
内訳は `List` が 16、`String` が 22、`Inline` が 17、`Block` が 10、`Host` が 13、`File` と `Symbol` が 1 ずつである (`git show eed2abb:src/emet/builtins.rs | grep -o 'reg("[^"]*", [0-9]*, BuiltinKind::Stub'` を接頭辞で数えた)。
このうちコード生成が実装するのは調べた事項 1 の五つで、残りの 75 個は `0` になる。
`src/emet/lower.rs:96` (部分適用のための包む関数の本体) と `src/emet/lower.rs:1486` (呼び出し) が、これらの名前の `CoreExpr::BuiltinCall` を作る。
このフロントエンドは、`mimoid lower-emet` (`src/main.rs:93`) と、Emet の AST を入力とする `mimoid compile` (`src/lib.rs:635`) で使われる。

`codegen.rs:1824` の注釈は、この PoC の一覧を指すと判断した。
注釈は `e547ccb` ([ADR 0002](0002-emet-wasm-poc.md) と [ADR 0003](0003-tier1-build-targets.md) の実装) で入り、同じコミットの `src/builtins.rs` が同じ 80 個を登録していたためである (`git log -S "Stub for host/golem-doc"`)。
一覧は `5e47a0c` ([ADR 0011](0011-frontend-core-ir-boundary.md)) で `src/emet/` に移った。

一方、`languages/` の六つの言語のフロントエンドは、`BuiltinCall` を作らない。
`git grep -n "BuiltinCall" eed2abb -- languages` の当たりは全て、式をたどる照合 (`BuiltinCall { args, .. }`) であり、値を作る箇所は無かった。
mimoid の試験で知らない名前の `BuiltinCall` を作るのは `crates/mimoid-ir/tests/adr0150.rs:113` の `id` だけで、この試験はバイナリ形式の往復だけを確かめ、コード生成に渡さない。
ファジングの `fuzz/fuzz_targets/fuzz_mcore_structured.rs:397-409` は任意の名前の組み込みを宣言するが、コンパイルのエラーを許す (`fuzz_mcore_structured.rs:592-611` の `if let Ok`)。

### 4. emet が渡す組み込み

emet は、定義の無い関数の名前が `builtin_arity` (emet `src/compiler/mcore_ir.rs:51-68`) で引ければ、`BuiltinKind::Stub` の `BuiltinCall` にする (emet `src/compiler/mcore_ir.rs:1925-1932`)。
照合の失敗は `__match_fail` (emet `src/compiler/mcore_ir.rs:2006-2011`)、`assume` の条件の外れは `__assume_fail` (emet `src/compiler/mcore_ir.rs:1995-2001`) という引数 0 の組み込みになる。
行番号は調査の時点の emet の main (`ea7e026`) のものである。

emet の main のデバッグビルドで、次の二つのプログラムを `--emit mcore-ir` にし、出力の組み込みの表を読んだ。

| プログラム | 組み込みの表 | aarch64-apple-darwin の実行形式 | wasm32-wasip1 (wasmtime 50.0.1) |
| --- | --- | --- | --- |
| `g n \| n <= 0 = 100`、`g n = n + 1`、`main = g 5` | `__match_fail` (引数 0、`Stub`) | `0` を出力し、終了コード `0` | `0` を出力し、終了コード `0` |
| `import std::List`、`main = List.sum [1, 2, 4]` | `Foldable.foldl'` (引数 3、`Stub`) | `0` を出力し、終了コード `0` | `0` を出力し、終了コード `0` |

一つめのプログラムの `--dump-mcore` では、`g` の最初の等式の本体が `If (n <= 0) 100 MatchFail` だった。
`g 5` の正しい値は `6` であり、ガードの外れが次の等式に進まないのは emet の誤りである (`tett23/emet ADR 0136`)。
しかし、その誤りが `0` という値になって現れるのは、mimoid が `__match_fail` を `0` にするためである。

emet の標準ライブラリのモジュールも、`Stub` の組み込みを出す。
80 個のモジュールのうち 5 個を `emet build stdlib/<M>.emet --stdlib --emit mcore-ir` にしたところ、`Alternative` は `Alternative.empty`、`Applicative.pure`、`Foldable.foldr`、`Functor.fmap` を、`Arrow` は `__match_fail` を表に持ち、ほかの 3 個の表は空だった。
残りの 75 個のモジュールは調べていない。
`tett23/golem` の `.emet` は、試した 4 ファイルが golem の外では `E04002` と `E02102` で止まったので、golem の文書がどの組み込みを渡すかは確かめていない。

emet は、mimoid の `Lowering`、`Backend`、`Validation` のエラーを `E09008` に、`Unsupported` を `E09009` に写し、mimoid の文面をそのまま出す (emet `src/compiler/mod.rs:292-300`)。

### 5. 実行を止める既存の終端 `SsaTerm::Trap`

mSSA には、実行を止める終端 `SsaTerm::Trap` がある (`crates/mimoid-ir/src/mssa/llir.rs:392`)。
wasm は `unreachable` を (`codegen.rs:2641-2643`)、aarch64 は `brk` を (`aarch64.rs:7453-7458`)、x86_64 は `ud2` を (`x86_64.rs:7626-7631`) 出す。
ただし、ネイティブでは、計量が有効で `TrapMode::StructuredError` のとき、`Trap` は `bail_label` へ飛び、エラーの値を書かずに `0` を返す (`aarch64.rs:5399-5403`、`aarch64.rs:5479-5485`)。
また、新しいブロックの終端の既定値も `Trap` である (`lower.rs:275-284`)。
したがって、`Trap` は「到達しないはずの場所」の印も兼ねており、失敗の種類を持たない。

ランタイムのエラーの値は 1 から 6 まで使われている (`crates/mimoid-native/src/lib.rs:976-981`、`crates/mimoid-wasm/src/wasm_embed.rs:30-35`)。
ネイティブはエラーの値を `DATA_OFF_ERR` (`lib.rs:960`) に書く。

### 6. 引数の無い `BuiltinCall` の純粋さ

mCore の純粋さの推論は、`BuiltinCall` の純粋さを引数の純粋さの最大とする (`crates/mimoid-ir/src/mcore/purity.rs:140-144`)。
そのため、引数の無い `__match_fail` は `Purity::TotalPure` になる。
一方、零で割ると止まりうる `PrimOp::Div` などは、一つ上の `Purity::PartialPure` になる (`purity.rs:106-107`、順は `crates/mimoid-ir/src/mcore/ir.rs:8-13`)。
最適化が `TotalPure` の式を条件の分岐の外へ動かすか、両方の分岐を先に評価するかは確かめていない。
今は `__match_fail` が `0` を返すので、動かしても値は変わらない。
実行を止める形に変えると、動かされた失敗が、取らない分岐からでも実行を止めうる (推測)。

## 実装すること

### 1. コード生成が実装する組み込みの表

`crates/mimoid-ir/src/builtins.rs` に、コード生成が実装する組み込みの表 `BACKEND_BUILTINS: &[(&str, usize)]` を置く。
表には、調べた事項 1 の五つの組と、`("__match_fail", 0)`、`("__assume_fail", 0)` を載せる。
`crates/mimoid-native/src/lib.rs:210-216` と `crates/mimoid-ir/src/mssa/types.rs:1391-1396` の名前の一覧は、本 ADR では変えない。

### 2. 知らない組み込みを mSSA への変換で拒む

`lower.rs:3480` の `CoreExpr::BuiltinCall` の変換は、名前と引数の数の組が `BACKEND_BUILTINS` に無ければ、`LowerError` を返す。
文面は `unknown builtin '<名前>' with <引数の数> argument(s)` とする。
このエラーは `src/lib.rs:467` で `CompileErrorKind::Lowering` になり、emet では `E09008` になる。
検査は最適化の後の mCore に対して行うので、最適化が有効なときは、刈り込みで消える到達しない関数の中の組み込みを拒まない。
最適化が無効なとき (計量が `Exact` のときを含む) は刈り込みが無いので、到達しない関数の中の組み込みも拒む。
文面には、`CompileError::classify_message` (`src/lib.rs:89-105`) が種類を変える語 (`unhandled algebraic effect`、`host effect`、`exceeds limit` など) を含めない。

### 3. コード生成の既定の枝をエラーにする

`codegen.rs:1823-1829`、`aarch64.rs:6612-6617`、`x86_64.rs:6796-6801` の既定の枝は、定数 `0` を出さずに `LowerError` を返す。
文面は `backend has no lowering for builtin '<名前>' with <引数の数> argument(s)` とする。
このエラーは `src/lib.rs:522` で `CompileErrorKind::Backend` になる。
実装すること 2 の検査を通った組み込みは既定の枝に入らないので、この枝は検査と表の食い違いを見つけるための守りである。
`codegen.rs:1824` の注釈は消す。

### 4. 照合の失敗と前提の失敗で実行を止める

mSSA に、種類を持つ失敗の終端 `SsaTerm::RuntimeFail { code: RuntimeFailure }` を足す。
`lower.rs:3480` の変換は、`__match_fail` を `RuntimeFail { code: MatchFail }` に、`__assume_fail` を `RuntimeFail { code: AssumeFail }` にし、その後の命令を新しい到達しないブロックに置く (`lower.rs:3817-3836` の `Throw` と同じ形)。
`SsaTerm::Trap` の意味は変えない。

ランタイムのエラーの値に、`7 = MatchFailure` と `8 = AssumeFailure` を足す。
`RuntimeFail` に達したときは、まず `DATA_OFF_ERR` (wasm では `GL_ERROR`) にその値を書き、出力の種類に応じて次のとおり終える。

| 出力 | 振る舞い |
| --- | --- |
| ネイティブの実行形式 (`EmitKind::Auto` と `Exe`) | 文面を標準エラー出力へ書き、終了コード `70` で終わる。`TrapMode` と計量の設定によらない |
| wasm32-wasip1 の実行形式 | 文面を `fd_write(2, …)` で書き、`proc_exit(70)` を呼ぶ。`TrapMode` と計量の設定によらない |
| ライブラリ、ネイティブの `Obj`、wasm32-wasip2 の `ComponentCore`、wasm32-unknown-unknown | ネイティブで `bail_label` があれば (計量が有効で `TrapMode::StructuredError` のとき) そこへ飛んで `0` を返す。ほか (Wasm の全ての設定を含む) は `SsaTerm::Trap` と同じ命令で止まる |

文面は、`MatchFailure` では `mimoid: runtime error 7: match failure\n`、`AssumeFailure` では `mimoid: runtime error 8: assumption failed\n` とする。
文面を書く処理は、ヒープの確保とサンクの強制をしない。

### 5. 失敗の組み込みを純粋と見なさない

`purity.rs:140-144` は、`__match_fail` と `__assume_fail` の `BuiltinCall` を、引数によらず割り算と同じ `Purity::PartialPure` とする。
`PartialPure` にするだけで最適化が失敗を分岐の外へ動かさなくなるかは確かめていないので、実装で確かめ、足りなければ動かさない扱いを足す。
最適化はどれも、取らない分岐にある二つの組み込みを、分岐の外へ動かしてはならない (不変条件の I5)。
ほかの最適化が名前で組み込みを扱う箇所 (`crates/mimoid-ir/src/mssa/boxing.rs:893-905` など) も、同じく確かめる。

### 6. 「`0` を返す組み込み」を Emet の PoC のフロントエンドの表に移す

コード生成から `0` を返す既定の枝を除くので、`0` を返す組み込みは、それを望むフロントエンドが明示する。
mimoid の中でこれに当たるのは、調べた事項 3 の Emet の PoC のフロントエンドの 75 個の名前だけである。
`src/emet/lower.rs:96` と `src/emet/lower.rs:1486` は、`emet_builtins` に載る名前の呼び出しのうち、名前と引数の数の組が `BACKEND_BUILTINS` に無いものを、`BuiltinCall` ではなく `CoreExpr::IntLit(0)` に下ろす。
組で比べるので、`List.length` を引数二つで呼ぶような、今はコード生成の既定の枝で `0` になる呼び出しも `0` のままになる。
75 個の名前は `emet_builtins` の表と `BACKEND_BUILTINS` の差から決まり、別の一覧を書かない。
これにより、PoC のフロントエンドが受けいれるプログラムと、その値は変わらない。
`src/emet/builtins.rs` の表の上に、名前と引数の数の組が `BACKEND_BUILTINS` に無い呼び出しは値 `0` に下ろすと注釈を書く。

### 7. [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) との関係

本 ADR の実行形式の終わり方は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) が循環サンクに定める形と同じにする。
終了コードは同じ `70` (`MIMOID_EXIT_RUNTIME_ERROR`) を使い、文面は同じ `mimoid: runtime error <値>: <説明>\n` の書式にする。
ライブラリの出力の扱いは、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) と違う。
[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) は、循環で `StructuredError` のライブラリが計量の有無によらず値 `0` で戻るとするが、本 ADR は既存の `bail_label` だけを使い、`0` で戻るのは計量が有効なネイティブのライブラリに限る (実装すること 4 の表)。
本 ADR は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の出自の表 (`origins`、`BlackholeAt`) を使わず、決まった文面だけを書く。
emet の `E04105` と位置を実行形式で出すには、出自の表を `RuntimeFail` にも広げる別の ADR が要る。

二つの ADR のどちらが先に実装されてもよい。
先に実装する側が、文面を書いて終了コード `70` で終える処理と `MIMOID_EXIT_RUNTIME_ERROR` を足し、後の側はそれを使う。
`docs/specifications.md:134` のエラーの値の一覧には、`7 = MatchFailure` と `8 = AssumeFailure` を足す。

### 8. 版と emet の同期

実装すること 2 から 6 は、文脈に書いた理由で mimoid の同じ版に入れる。
emet は、この版に固定を上げるときに、`tett23/emet ADR 0136` (またはその後続の emet の ADR) で次を行う。

- `Foldable.foldl'`、`Foldable.foldr`、`Applicative.pure`、`Functor.fmap`、`Alternative.empty` など、定義の無いまま `Stub` で渡している名前を、定義に解決するか emet のビルド時の診断で拒む。
- `E09008` の文面に組み込みの名前が出ることを試験で確かめる。
- 照合の失敗に達するネイティブと wasm の実行形式が、終了コード `70` と `mimoid: runtime error 7: match failure` で終わることを試験で確かめる。

## 実装しないこと

`BuiltinKind` に失敗の種別を足す変更と、バイナリ形式の mcore-ir の変更は行わない。
emet は既に決まった名前 `__match_fail` と `__assume_fail` で渡しているので、名前で十分である。
`SsaTerm::Trap` の振る舞い (ネイティブの `bail_label` で `0` を返すことを含む) は変えない。
`lib.rs:210-216` と `types.rs:1391-1396` の名前の一覧を `BACKEND_BUILTINS` にまとめる整理は、本 ADR では行わない。
新しい組み込み (`List.take`、`Foldable` のメソッドなど) をコード生成に足すことはしない。
emet の診断コード (`E04105` など) と位置を、実行形式の文面に入れることはしない。
golem の文書が渡す組み込みを洗い出す作業は、emet の同期の ADR に任せる。

## 型とデータ構造

```rust
// crates/mimoid-ir/src/builtins.rs
pub const BACKEND_BUILTINS: &[(&str, usize)] = &[
    ("List.length", 1),
    ("List.reverse", 1),
    ("List.range", 2),
    ("List.isEmpty", 1),
    ("String.length", 1),
    ("__match_fail", 0),
    ("__assume_fail", 0),
];

// crates/mimoid-ir/src/mssa/llir.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeFailure {
    MatchFail,  // ランタイムのエラーの値 7
    AssumeFail, // ランタイムのエラーの値 8
}

pub enum SsaTerm {
    // 既存の Br、CondBr、TailCall、TailApplyClosure、Return、Trap に加える
    RuntimeFail { code: RuntimeFailure },
}
```

ネイティブには `NATIVE_ERR_MATCH_FAIL: u64 = 7` と `NATIVE_ERR_ASSUME_FAIL: u64 = 8` を、wasm には `ERR_MATCH_FAIL: i32 = 7` と `ERR_ASSUME_FAIL: i32 = 8` を足す。
`SsaTerm` を照合する箇所 (`cfg.rs`、`boxing.rs`、`escape.rs`、`types.rs`、`rc.rs`、`trampoline.rs`、`profiler.rs`、`crates/mimoid-native/src/lib.rs:248`、三つのコード生成) は、`RuntimeFail` を後続の無い終端として `Trap` と同じに扱う。

## 不変条件

- I1: 最適化と刈り込みの後に名前と引数の数の組が `BACKEND_BUILTINS` に無い `BuiltinCall` が残るモジュールのコンパイルは、全てのターゲットで、`CompileErrorKind::Lowering` と、その名前を含む文面で失敗し、成果物を返さない。
- I2: 三つのコード生成は、知らない組の `SsaInst::Builtin` を受け取ると、その名前を含む `CompileErrorKind::Backend` のエラーを返し、定数を出さない。
- I3: `__match_fail` (`__assume_fail`) に達したネイティブと wasm32-wasip1 の実行形式は、`TrapMode` と計量の設定によらず、終了コード `70` で終わり、標準エラー出力にちょうど `mimoid: runtime error 7: match failure\n` (`mimoid: runtime error 8: assumption failed\n`) を 1 回含み、`main` の値を標準出力に書かない。
- I4: `TrapMode::StructuredError` で計量が有効なネイティブのライブラリの出力で `__match_fail` (`__assume_fail`) に達すると、呼び出しは `0` を返し、その後の `__mimoid_last_error()` は `7` (`8`) を返す。
- I5: 取らない分岐にある `__match_fail` と `__assume_fail` は、最適化の有無によらず、結果も終了コードも変えない。
- I6: 知らない組み込みと失敗の組み込みに達しないプログラムの実行形式の標準出力、標準エラー出力、終了コードは、本 ADR の前と同じである。
- I7: Emet の PoC のフロントエンドで、`emet_builtins` に載り、名前と引数の数の組が `BACKEND_BUILTINS` に無い呼び出しを含むプログラムは、コンパイルに成功し、その呼び出しの値は `0` である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 組み込みを含まないモジュール (`main = 42`) | 今と同じ出力 `42` と終了コード `0` | I6 |
| `List.length [1, 2, 4]` (表にある組がちょうど一つ) | `3` | I6 |
| `List.length` を引数の数 2 で宣言し、引数二つで呼ぶ (知っている名前で引数が一つあふれる) | `Lowering` のエラー、文面に `List.length` | I1 |
| `Foldable.foldl'` を引数の数 3 で宣言し、引数三つで呼ぶ (知らない名前) | `Lowering` のエラー、文面に `Foldable.foldl'` | I1 |
| 到達しない関数だけが知らない組み込みを呼ぶ (最適化が有効) | 刈り込みで消え、コンパイルに成功する | I1, I6 |
| 同じモジュールを最適化を無効にしてコンパイルする | `Lowering` のエラー、文面にその名前 | I1 |
| `SsaInst::Builtin { name: "nope", args: [] }` をコード生成に直接渡す | `Backend` のエラー、文面に `nope` | I2 |
| `If (x > 0) 1 (BuiltinCall __match_fail)` で `x = 5` | `1`、終了コード `0` | I5 |
| 同じ式で `x = 0` (実行形式、ネイティブと wasm32-wasip1) | 終了コード `70`、`mimoid: runtime error 7: match failure` が 1 回 | I3 |
| 同じ式を `TrapMode::StructuredError` と計量 `Aggregated` で実行形式にして `x = 0` | 終了コード `70`、同じ文面が 1 回 | I3 |
| 同じ式で `BuiltinCall __assume_fail`、`x = 0` | 終了コード `70`、`mimoid: runtime error 8: assumption failed` が 1 回 | I3 |
| 同じ式をネイティブのライブラリにし、`StructuredError` と計量 `Aggregated` で `x = 0` | 戻り値 `0`、`__mimoid_last_error() == 7` | I4 |
| PoC の Emet で `List.take 2 [1, 2, 4]` | コンパイルに成功し、値は `0` (今と同じ) | I7 |

## 受けいれ条件

- A1: テスト設計の試験が全て通り、既存の試験 (`crates/*/tests/`、`tests/`、`languages/*/tests/`) も通る。
- A2: aarch64-apple-darwin と x86_64 (Linux) の実行形式、および wasm32-wasip1 を `wasmtime` で動かして、I3 が成り立つ。
- A3: emet が本 ADR の版に固定を上げた後、`tett23/emet ADR 0136` の同期の試験で、`Foldable.foldl'` を残したプログラムのネイティブと wasm のビルドが `E09008` と `Foldable.foldl'` を含む文面で終わり、照合の失敗に達する実行形式が終了コード `70` で終わる。

## テスト設計

- `crates/mimoid-ir/tests/adr0163.rs`:
  - `adr0163_i1_unknown_builtin_rejected_at_lowering`: 不変条件の表の I1 の 4 行を、`compile_frontend_core` で wasm32-wasip1 と aarch64-apple-darwin のそれぞれに通し、表の期待のとおりの成否と、失敗では `CompileErrorKind::Lowering` と文面の名前を確かめる。
  - `adr0163_i5_failure_builtin_is_not_pure`: `__match_fail` と `__assume_fail` の純粋さが `PartialPure` であることと、`If` の取らない分岐の失敗が最適化の後も分岐の中に残ることを確かめる。
- `crates/mimoid-wasm/src/wasm/codegen.rs`、`crates/mimoid-native/src/aarch64.rs`、`crates/mimoid-native/src/x86_64.rs` の単体試験:
  - `adr0163_i2_backend_default_arm_errors`: 知らない名前の `SsaInst::Builtin` を一つ含む `SsaProgram` を組んでコード生成に渡し、エラーと文面を確かめる。
- `crates/mimoid-native/tests/adr0163.rs` と `crates/mimoid-wasm/tests/adr0163.rs`:
  - `adr0163_i3_match_and_assume_fail_exe_exits_70`: 不変条件の表の I3 の 3 行を実行形式にして動かし、終了コード、標準エラー出力、空の標準出力を確かめる。各実行に 10 秒の時間制限を付ける。
  - `adr0163_i4_library_failure_sets_last_error`: ネイティブのライブラリで I4 の行を確かめる。
  - `adr0163_i5_i6_untaken_failure_and_known_builtins_unchanged`: I5 と I6 の行を、最適化の有無の両方で確かめる。
- `tests/adr0163.rs`:
  - `adr0163_i7_poc_emet_zero_builtins_are_explicit`: PoC の Emet で I7 の行をコンパイルし、mCore に `BuiltinCall` が残らず `IntLit(0)` があることと、値が `0` であることを確かめる。
- A2 の手順: aarch64-apple-darwin と x86_64 (Linux) の CI のジョブ、または手元の機械で `adr0163_i3_match_and_assume_fail_exe_exits_70` を動かす。
- A3 の手順: emet の同期の ADR の試験として、emet の側に置く。

## トレードオフ

知らない組み込みを拒む場所には三つの案がある。
第一の案は、三つのコード生成の既定の枝だけでエラーを返すものである。
変更は小さいが、同じ検査を三か所に持ち、どのターゲットでも同じ文面になることを保ちにくい。
第二の案は、`FrontendCoreModule` の検証 (`validate`) で宣言の表を拒むものである。
誤りは最も早く分かるが、刈り込みで消える到達しない関数の中の呼び出しまで拒む。
本 ADR は、最適化の後の mSSA への変換で一度だけ確かめる第三の案を採り、既定の枝のエラーは守りとして残す。
第三の案でも、最適化が無効なときは刈り込みが無いので、第二の案と同じく到達しない関数の中の呼び出しを拒む。

照合の失敗の止め方にも三つの案がある。
第一の案は、既存の `SsaTerm::Trap` に下ろすものである。
変更は最も小さいが、実行形式はシグナルか wasm のトラップで終わり、失敗の種類が外に出ない。
さらに、計量が有効で `StructuredError` のネイティブの出力では、エラーの値を書かずに `0` を返す (調べた事項 5)。
これは本 ADR が除こうとしている「黙った `0`」と同じなので、採らない。
第二の案は、フロントエンドが照合の失敗を `Throw` に下ろすものである。
`TryCatch` が失敗を捕まえられてしまい、照合の失敗の意味と合わないので、採らない。
本 ADR は、種類を持つ終端 `RuntimeFail` を足す第三の案を採る。
代わりに、`SsaTerm` を照合する全ての箇所に変種を足す変更が要る。

`0` を返す組み込みの扱いにも三つの案がある。
第一の案は、75 個の名前を許す一覧をコード生成の側に置くものである。
コード生成がフロントエンドの名前を知ることになり、ほかのフロントエンドが同じ名前を使ったときにも黙って `0` になる。
第二の案は、PoC のフロントエンドでも 75 個の名前を拒むものである。
仕様が PoC の Emet に受けいれると書く組み込み関数名 (`docs/specifications.md:24`) を拒むことになり、PoC の振る舞いが変わる。
本 ADR は、`0` を PoC のフロントエンドの中で明示する第三の案を採る。

本 ADR の後は、今は `0` を返して動いているように見える emet のプログラムがビルドできなくなる。
emet の標準ライブラリのモジュールが `Stub` の組み込みを出すことは確かめたが (調べた事項 4)、利用者のプログラムと golem の文書のどれが影響を受けるかは確かめていない。
しかし、それらのプログラムの値は emet の木構造の評価器と食い違っており (`tett23/emet ADR 0136`)、誤った値を黙って返すより、ビルドで止める方が誤りに早く気づける。
`__match_fail` と `__assume_fail` の名前は、mimoid の組み込みの名前の空間で予約される。

## 参考文献

- [ADR 0011](0011-frontend-core-ir-boundary.md)
- [ADR 0016](0016-binary-mcore-ir-and-crate-api.md)
- [ADR 0018](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) (提案中)
- `tett23/emet ADR 0136` (提案中、`docs/adr/0136-fix-mcore-shadowing-guard-fallthrough-and-stub-builtins.md`)
- `tett23/mimoid` `eed2abbdbf412e45dbedb1f88a76031af385f315` (`d05d60e8f9ce9194eab6a6629bc072913d4d154d` と `crates` の差分なし): `crates/mimoid-wasm/src/wasm/codegen.rs:458,1774-1829,2641-2643`、`crates/mimoid-native/src/aarch64.rs:5399-5403,5479-5502,6562-6617,7453-7458`、`crates/mimoid-native/src/x86_64.rs:5649,6746-6801,7626-7631`、`crates/mimoid-native/src/lib.rs:210-216,960,976-981`、`crates/mimoid-wasm/src/wasm_embed.rs:30-35`、`crates/mimoid-ir/src/builtins.rs:46-49,107-117`、`crates/mimoid-ir/src/frontend_ir.rs:1501-1523`、`crates/mimoid-ir/src/mssa/lower.rs:275-284,3480-3495,3817-3836`、`crates/mimoid-ir/src/mssa/llir.rs:369-393`、`crates/mimoid-ir/src/mssa/types.rs:1391-1396`、`crates/mimoid-ir/src/mcore/purity.rs:106-107,140-144`、`crates/mimoid-ir/src/mcore/ir.rs:8-13`、`crates/mimoid-ir/src/mcore/prune.rs:138-167`、`crates/mimoid-ir/src/mcore/mod.rs:61-90`、`src/lib.rs:64-105,200,435,467,522,635`、`src/emet/builtins.rs:256-346`、`src/emet/lower.rs:96,1486`、`src/main.rs:93`
- `tett23/mimoid` `e547ccb` (`src/builtins.rs`) と `5e47a0c`
- `tett23/emet` `ea7e026`: `Cargo.toml:14-15`、`src/compiler/mcore_ir.rs:51-68,1925-1932,1995-2011`、`src/compiler/mod.rs:292-300`
- FreeBSD `sysexits(3)`: `EX_SOFTWARE` (70)
