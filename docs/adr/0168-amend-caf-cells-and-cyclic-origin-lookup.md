# ADR 0168: CAF セルと循環の出自の引き方を実装に合わせて改める

Status: accepted-pending {"depends":["docs/adr/0162-caf-global-thunk-cells.md"]}

## 文脈

[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) は循環サンクの報告に出自を付ける仕組みを、[ADR 0162](0162-caf-global-thunk-cells.md) はトップレベルの 0 引数束縛を大域のサンクセル (CAF セル) で評価する仕組みを決めた。
二つの ADR は、ブランチ `impl/adr-0161-0162` (`36f006a7b2635e738db429f417220f904ff6f3ce`、PR tett23/mimoid#115) で一緒に実装された。
この実装は、ADR の本文と 5 つの点で違う。
以下では、この 5 つを「違い 1」から「違い 5」と呼び、調べた事項と実装することの番号をこれに揃える。
そのうち違い 1 から違い 4 は、ADR の決定のままでは値が壊れるか、ADR が求める入力が書けないために、実装が ADR から離れたものである。
違い 5 は、ADR が想定していなかった Wasm の共有メモリでの振る舞いである。

本 ADR は、違いのそれぞれについて、ADR の元の文、実装、変える理由を示し、どちらを正とするかを決める。
違い 1 から違い 4 は実装を正とし、ADR の文を改める。
違い 5 は、実装をさらに変える。

## 調べた事項

`tett23/mimoid` の `impl/adr-0161-0162` (`36f006a7b2635e738db429f417220f904ff6f3ce`) を読んだ。
`origin/main` は `68d88ab94f96ce3509ecefdced6fdb403f72dd3a` で、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) と [ADR 0162](0162-caf-global-thunk-cells.md) はどちらも `accepted-pending` である。
以下の行番号は、断りのない限り `36f006a` のものである。

### 1. CAF セルの `result_traced`

[ADR 0162](0162-caf-global-thunk-cells.md) の実装すること 2 は、`result_traced` を「`func` の戻り値の型 `ret_type` がヒープのポインタになりうる (`may_be_heap_ptr`) ときに `1`、そうでないときに `0`」と決めた。

一方、CAF の入口 `__mimoid_caf_{func}` は、サンク関数の ABI で値を返す。
入口の `CoreFunc` は `ret_type: ValType::Unknown` で作られ (`crates/mimoid-ir/src/mssa/mod.rs:106`)、型の推論も入口の戻り値の型を書き換えない (`crates/mimoid-ir/src/mssa/types.rs:1080-1085`、注釈は「CAF entries are called through the thunk ABI and return uniform values」)。
そのため、`func` の `ret_type` が `ValType::Scalar` でも、入口は 63 ビットの即値に収まらない `Int` をヒープの箱にして返す。
試験も、`2^62` を返す CAF を評価した後にヒープの使用量が増えることを確かめている (`crates/mimoid-wasm/tests/adr0162.rs:729-730`)。
ところが、`ValType::Scalar.may_be_heap_ptr()` は偽である (`crates/mimoid-ir/src/builtins.rs:20-24` は `HeapPtr`、`SmallInt`、`HostOpaque`、`Bytes`、`Unknown` だけを真とする)。

`result_traced` は、評価済みのセルの値を返すときに `dup` するかを決める。
aarch64 の `__mimoid_force` は、評価済みのセルで `result_traced` が `0` なら値を `dup` せずに返す (`crates/mimoid-native/src/aarch64.rs:2422-2436`)。
したがって、ADR の規則では、`2^62` を返す `Scalar` の CAF のヒープの箱は、最初の参照の後に参照した側の `drop` で解放され、セルは解放された番地を指したまま残ると考える。
これはコードを読んだ判断である。

実装は、ネイティブも Wasm も `result_traced` を常に `1` にする (`crates/mimoid-native/src/aarch64.rs:4764-4765`、`crates/mimoid-native/src/x86_64.rs:5102-5103`、`crates/mimoid-wasm/src/wasm/mod.rs:794`)。
試験 `adr0162_i4_int_caf_values_survive_repeated_references` (`crates/mimoid-native/tests/adr0162.rs:896`、`crates/mimoid-wasm/tests/adr0162.rs:704`) は、`4096` と `2^62` を返す `Scalar` の CAF を 1,000 回ずつ参照し、同じ大きさのセルを確保しながら値とヒープの使用量が変わらないことを確かめる。
実装者の報告では、この試験を ADR の規則に一時的に替えたコードで動かすと、ネイティブも Wasm も失敗した。
本 ADR の起案では、この再現をまだ確かめていない (「確かめていないこと」を参照)。

### 2. 出自の表の形とネイティブの `DATA_OFF_ERR_ORIGIN`

[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の実装すること 2 は、「サンク関数の識別子と `o` の組の表をデータ領域に置く」と決めた。
[ADR 0162](0162-caf-global-thunk-cells.md) の実装すること 4 は、CAF の出自を「この表に、CAF セルの番地を鍵として載せる」と決めた。

実装は、表をデータに置かず、比較の並びとしてコードに出す。
aarch64 の `emit_cyclic_report_arm` (`crates/mimoid-native/src/aarch64.rs:4797-4859`) は、循環したセルの番地を CAF セルの番地と一つずつ比べ、一致しなければセルの `+16` をサンク関数のアドレスと一つずつ比べる。
x86_64 の `emit_cyclic_report_x64` (`crates/mimoid-native/src/x86_64.rs:5116`) と Wasm の `build_rt_cyclic_report` (`crates/mimoid-wasm/src/wasm_embed.rs:2101-2165`) も同じ順で比べる。
出自の文面は、ネイティブでは読み出し専用のデータ (`RelocTarget::Rodata`) に、Wasm では静的データに置く。

ネイティブのオブジェクトの出力には、データにアドレスを書く再配置が無い。
`RelocKind` は `Aarch64Call26`、`Aarch64Jump26`、`Aarch64AdrpAddPage21`、`X86CallRel32`、`X86JmpRel32`、`X86LeaRipRel32` の 6 つで、全て命令の中の再配置である (`crates/mimoid-native/src/lib.rs:798-805`)。
データ領域は大きさだけを持ち、中身はゼロで初期化される (`crates/mimoid-native/src/lib.rs:983-989` の `data_size`、注釈は「Size of the zero-initialized data section」)。
そのため、サンク関数のアドレスを鍵とする表をデータに置けない。

同じ理由で、ネイティブの `DATA_OFF_ERR_ORIGIN` は「出自 + 1」を持ち、`0` を出自なしとする (`crates/mimoid-native/src/lib.rs:1014-1015`)。
ゼロの初期値のまま出自なしを表すためである。
`__mimoid_last_error_origin` は、この値から 1 を引いて返す (`crates/mimoid-native/src/aarch64.rs:3153-3158`)。
`__mimoid_set_limits` と `__mimoid_reset_heap` は `0` を書く (`aarch64.rs:3140`、`4863-4866`)。
Wasm の `GL_ERROR_ORIGIN` は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) のとおり出自をそのまま持ち、無いときは `-1` である (`crates/mimoid-wasm/src/wasm_embed.rs:2108-2109`、`2169-2172`)。

### 3. ネイティブの CAF セルの初期化

[ADR 0162](0162-caf-global-thunk-cells.md) の実装すること 2 は、CAF セルを「データ領域の不滅のサンクセル」とし、`+0` から `+24` の初期値を決めた。
実装すること 5 は、`__mimoid_reset_heap` が全ての CAF セルを初期値に戻すと決めた。

ネイティブの実装は、データ領域のゼロのセルを、最初の参照で初期値にする (`emit_caf_cell_ref_arm`、`crates/mimoid-native/src/aarch64.rs:4730-4777`、x86_64 は `emit_caf_cell_ref_x64`、`x86_64.rs:5079`)。
参照は、`+4` のタグが `0` なら `+8` に `UNFORCED`、`+12` に `0x8000_0000`、`+16` に入口のアドレス、`+24` に `0`、`+0` に `i32::MAX` を書き、最後に `+4` に `TAG_THUNK` を書く。
マルチスレッドの出力では、`+0` の比較交換で初期化する者を一人に決め、ほかのスレッドは `+4` のタグが立つまで待つ。
`__mimoid_reset_heap` は、セルを初期値ではなくゼロに戻す (`emit_reset_cyclic_state_arm`、`aarch64.rs:4861-4873`、x86_64 は `x86_64.rs:5202`)。
理由は違い 2 と同じで、データ領域に入口のアドレスを初期値として書けないためである。

### 4. 検証の純粋さの判定

[ADR 0162](0162-caf-global-thunk-cells.md) の実装すること 1 は、純粋さが `Purity::MutOrHostEffect` の `CafDecl` を拒むと決めた。
一方、同じ ADR の不変条件の表は、評価の回数を `ReadOnlyEffect` の外部の効果の呼び出しの回数で数える行 (I1) と、本体が条件つきで例外を投げる行 (I6) を挙げる。
純粋さの推論は、外部の効果の呼び出し (`HostCall`、`Perform`) と `Throw` をどちらも `MutOrHostEffect` とする (`crates/mimoid-ir/src/mcore/purity.rs:128-130`、`192`)。
したがって、元の文のままでは、I1 と I6 の入力そのものが検証で拒まれる。

実装の `validate_cafs` (`crates/mimoid-ir/src/frontend_ir.rs:1745-1810`) は、CAF の本体を Core に降ろした後、`host_effects` で `ReadOnlyEffect` と宣言された外部の効果の呼び出しを引数の評価に、`Throw` を引数の評価に置き換えてから、純粋さを推論する (`frontend_ir.rs:1774-1805`)。
置き換えた後の本体が `MutOrHostEffect` なら拒む。
試験 `adr0162_i7_caf_validation_rejects_invalid_decls` (`crates/mimoid-ir/tests/adr0162.rs:158`) は、宣言のない外部の効果の呼び出しを本体に持つ CAF を拒み、同じ呼び出しを `ReadOnlyEffect` と宣言すると通すことを確かめる。

### 5. Wasm の共有メモリでのインスタンスの作成

Wasm の実装は、CAF セルを初期値つきで静的データに置く (`crates/mimoid-wasm/src/wasm/mod.rs:781-803`)。
静的データは、一つの能動的なデータセグメントとして出す (`mod.rs:1618-1629`、セグメントの印 `0x00` は「active segment, memory 0」)。
WebAssembly の仕様では、能動的なデータセグメントは、モジュールをインスタンス化するたびにメモリへ書き込まれる (参考文献の WebAssembly Core Specification の Instantiation)。
共有メモリを取り込む出力 (`emit_wasm_with_shared_memory_import`、`mod.rs:181-186`) では、一つのメモリに二つ以上のインスタンスを作る。
したがって、後から作ったインスタンスは、評価済みか評価中の CAF セルを初期値に書き直すと考える。
これはコードと仕様を読んだ判断であり、本 ADR の起案では生成したモジュールで確かめていない。

マルチスレッドの出力のほかの書き換わる状態は、この問題を避けている。
フリーリストの領域は単一スレッドのときだけ静的データに含め (`mod.rs:844-847`)、マルチスレッドの管理の領域とヒープはセグメントの後ろに置く (`mod.rs:848-849`)。
試験 `adr0162_i8_mt_caf_single_evaluation` (`crates/mimoid-wasm/tests/adr0162.rs:739`) は、注釈 (`adr0162.rs:734-737`) で「インスタンス化が CAF セルを含む能動的なデータセグメントを共有メモリへ書き込むので、どのワーカーも CAF を参照する前にインスタンス化する」と述べ、この問題を避けて試している。

## 実装すること

### 1. `result_traced` は常に `1`

CAF セルの `+12` の `result_traced` は、`func` の `ret_type` によらず `1` とする。
CAF の入口はサンク関数の ABI で一様な表現の値を返し、その値はヒープの箱でありうるためである (調べた事項 1)。
即値で返る値でも `1` で壊れないことは、`4096` を返す CAF を 1,000 回参照して値とヒープの使用量が変わらない試験 (調べた事項 1) で確かめている。
今の実装はこの決定のとおりであり、コードは変えない。

### 2. 出自は比較の並びで引く

循環を報告する処理 (ネイティブの `__mimoid_cyclic_report`、Wasm の `$rt_cyclic_report`) は、出自を次の順の比較で決める。

1. 循環したセルの番地を、CAF セルの番地と一つずつ比べる。一致すれば、その `CafDecl.origin` を出自とする。
2. 一致しなければ、セルの `+16` を、`thunk_origins` のサンク関数の識別子 (ネイティブではアドレス、Wasm では関数の表の添字) と一つずつ比べる。一致すれば、その出自とする。
3. どれとも一致しなければ、出自なしとする。

比較の並びはコードに出し、データ領域に表を置かない。
出自の文面は、ネイティブでは読み出し専用のデータに、Wasm では静的データに置く。
比べる順と、確保も強制もしないことは、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) と [ADR 0162](0162-caf-global-thunk-cells.md) の決定のままである。

ネイティブの `DATA_OFF_ERR_ORIGIN` は「出自 + 1」を持ち、`0` を出自なしとする。
既定の値は `0` であり、`__mimoid_set_limits` と `__mimoid_reset_heap` は `0` を書く。
`__mimoid_last_error_origin` は、この値から 1 を引いて返すので、ホストが読む値は [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) のとおり出自の番号か `-1` である。
Wasm の `GL_ERROR_ORIGIN` は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) のとおり出自をそのまま持ち、既定を `-1` とする。
今の実装はこの決定のとおりであり、コードは変えない。

### 3. ネイティブの CAF セルは最初の参照で初期化する

ネイティブの CAF セルは、ゼロで初期化されるデータ領域に 32 バイトずつ置く。
タグ (`+4`) が `0` のセルを「初期化前」とし、`SsaInst::CafRef` は初期化前のセルに初期値を書いてからアドレスを返す。
初期値は [ADR 0162](0162-caf-global-thunk-cells.md) の実装すること 2 の値に、実装すること 1 の `result_traced = 1` を合わせたものである。
タグを最後に書き、マルチスレッドの出力ではタグを解放の順序で書き、初期化する者を `+0` の比較交換で一人に決める。
`__mimoid_reset_heap` は、ネイティブの CAF セルをゼロに戻す。
ゼロに戻したセルは次の参照で初期値になるので、[ADR 0162](0162-caf-global-thunk-cells.md) I5 の「次の参照で評価し直す」は保たれる。
今の実装はこの決定のとおりであり、コードは変えない。

### 4. 検証は宣言した読み取りの効果と `Throw` を許す

`CafDecl` の検証は、CAF の本体の純粋さを次のとおりに判定する。
`host_effects` で `ReadOnlyEffect` と宣言された外部の効果の呼び出し (`HostCall`、`Perform`) は、その引数の評価として扱う。
`Throw` は、その引数の評価として扱う。
こうして置き換えた本体の純粋さが `MutOrHostEffect` なら、その `CafDecl` を拒む。
そのほかの拒む条件 (存在しない関数、引数を持つ関数、重複、範囲の外の出自) は、[ADR 0162](0162-caf-global-thunk-cells.md) のままである。

`ReadOnlyEffect` の呼び出しを許すのは、外部の状態を変えない呼び出しを一度だけ評価して覚えても、観測できる振る舞いが参照ごとの評価と変わらないためである。
`Throw` を許すのは、例外で終わった評価のセルが `UNFORCED` に戻って次の参照で評価し直す ([ADR 0162](0162-caf-global-thunk-cells.md) I6) ので、例外を投げる CAF も意味が定まるためである。
今の実装はこの決定のとおりであり、コードは変えない。

### 5. Wasm のマルチスレッドの出力では CAF セルをデータセグメントの外に置く

マルチスレッドの Wasm の出力では、CAF セルを能動的なデータセグメントの外に置く。
置き場所は、マルチスレッドの管理の領域と同じく、静的データの後ろでヒープの前の領域とし、`heap_init` をその分だけ後ろにずらす。
このセルは、新しく作った共有メモリではゼロであり、インスタンスを作ってもデータセグメントに書き直されない。
参照は、ネイティブのマルチスレッドの出力 (実装すること 3) と同じく、タグが `0` のセルを `+0` の比較交換 (`i32.atomic.rmw.cmpxchg`) で一人が初期化し、タグを原子的な書き込み (`i32.atomic.store`) で最後に公開する。
ほかのスレッドはタグが立つまで待つ。
`__mimoid_reset_heap` は、マルチスレッドの出力の CAF セルをゼロに戻す。

単一スレッドの Wasm の出力は、今のとおり CAF セルを初期値つきで静的データに置き、`__mimoid_reset_heap` は初期値に戻す。
単一スレッドの出力は、一つのメモリに一つのインスタンスしか作らないためである。

試験 `adr0162_i8_mt_caf_single_evaluation` の注釈が述べる「CAF を参照する前に全てのワーカーをインスタンス化する」という順序の制約は、この実装で要らなくなる。
試験の手順はそのまま残し、注釈を改める。

### 6. 試験の名前と文書

違い 1 から違い 5 で変えた不変条件を確かめる試験は、`adr` スキルの決まり (後の ADR が前の ADR の不変条件を変えたときは、試験の名前を変えた側の ADR の番号に付け直す) に従い、本 ADR の番号に付け直す。
付け直す試験は、受けいれ条件に挙げる。
`docs/specifications.md` の CAF と循環の報告の段落 (`36f006a` の `docs/specifications.md:246-247`) は、違い 1 から違い 4 を既に実装のとおりに書いている。
その段落に本 ADR へのリンクを足し、違い 5 のマルチスレッドの Wasm のセルの置き場所を書き足す。

## 実装しないこと

違い 1 から違い 4 のコードは変えない。
本 ADR は、それらについて ADR の文を実装に合わせるだけである。

ネイティブのオブジェクトの出力に、データにアドレスを書く再配置を足すことはしない。
足せば出自の表と CAF セルの初期値をデータに置けるが、Mach-O、ELF、COFF の 3 つの書き出しに新しい再配置を入れることになり、違い 2 と違い 3 の振る舞いは変わらないためである。

マルチスレッドの Wasm の出力で、CAF セルのほかの静的データ (文字列、多倍長整数、不滅のクロージャ、循環の文面) がインスタンスの作成で書き直されることは扱わない。
これらは実行の途中で書き換わらない値なので、同じ値で書き直されても振る舞いは変わらない。

`result_traced` を `func` の型から細かく決める (即値にしかならない型で `0` にする) 最適化はしない。
評価済みのセルを参照するたびの `dup` の呼び出しが減るだけであり、型の推論が入口の戻り値の型を決めない今の作り (調べた事項 1) では、正しく決められる場面が限られるためである。

## 型とデータ構造

型とデータ構造は変えない。
CAF セルの配置 (32 バイト、`+0` から `+24`) と、`CafDecl`、`RuntimeOrigin`、`OriginId`、`SsaInst::CafRef` は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) と [ADR 0162](0162-caf-global-thunk-cells.md) のままである。
ネイティブの `DATA_OFF_ERR_ORIGIN` は、`i64` の大きさのまま、持つ値の意味だけを「出自 + 1、`0` は出自なし」とする。

## 不変条件

- I1: CAF セルを初期化した後の `+12` の最上位ビット (`result_traced`) は、`func` の `ret_type` によらず `1` であり、`Scalar` の CAF が返したヒープの箱は、何度参照しても参照した側の `drop` で解放されない。
- I2: 循環を報告する処理は、循環したセルが CAF セルならその `CafDecl.origin` を、そうでなく `+16` が `thunk_origins` のサンク関数の識別子ならその出自を、どちらでもなければ出自なしを報告し、ヒープの確保とサンクの強制をしない。
- I3: ネイティブの `__mimoid_last_error_origin()` は、`DATA_OFF_ERR_ORIGIN` が `0` のとき `-1` を返し、出自 `o` の循環を記録した後は `o` を返す。
- I4: ネイティブの CAF は、最初の参照でも、`__mimoid_reset_heap` でセルをゼロに戻した後の参照でも、本体を一度だけ評価して値を返す。
- I5: `CafDecl` の検証は、`ReadOnlyEffect` と宣言されていない外部の効果の呼び出しを本体に持つ CAF を拒み、`ReadOnlyEffect` と宣言された外部の効果の呼び出しと `Throw` だけを理由には拒まない。
- I6: マルチスレッドの Wasm の出力で、一つの共有メモリに、CAF を評価した後に新しいインスタンスを作って同じ CAF を参照しても、本体の評価は 1 回で、両方のインスタンスが同じ値を得る。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Scalar` の CAF が `4096` (即値) を返し、1,000 回参照する | 毎回 `4096`、ヒープの使用量の差が `0` | I1 |
| `Scalar` の CAF が `2^62` (箱) を返し、同じ大きさのセルを確保しながら 1,000 回参照する | 毎回 `2^62`、ヒープの使用量の差が `0` | I1 |
| CAF の自己循環に出自 `0` を付ける | 出自 `0` の文面と終了コード `70` | I2 |
| 出自なしの CAF の自己循環 | 既定の文面と終了コード `70` | I2 |
| `BlackholeAt(1)` の `where` のサンクの循環 (CAF なし) | 出自 `1` の文面 | I2 |
| ネイティブのライブラリで、出自 `0` の循環の後 | `__mimoid_last_error_origin() == 0` | I3 |
| 上の後に `__mimoid_reset_heap` | `-1` | I3 |
| ネイティブのライブラリで、CAF を評価し、`__mimoid_reset_heap` の後に再び参照する | 2 回目も同じ値、本体の評価は合わせて 2 回 | I4 |
| 本体が `ReadOnlyEffect` と宣言した外部の効果を呼ぶ CAF | 検証を通る | I5 |
| 同じ呼び出しを宣言しない CAF | 検証のエラー | I5 |
| 本体が条件つきで `Throw` する CAF | 検証を通る | I5 |
| マルチスレッドの Wasm で、インスタンス A が CAF を評価した後にインスタンス B を作り、B が同じ CAF を参照する | 本体の評価は 1 回、A と B が同じ値 | I6 |
| マルチスレッドの Wasm で、二つのワーカーがどちらもインスタンスを作ってから同時に参照する | 本体の評価は 1 回、同じ値 | I6 |

## 受けいれ条件

- A1: I1 から I5 は、`36f006a` にある次の試験で確かめ、試験の名前を本 ADR の番号に付け直して通る。
  - I1: `crates/mimoid-native/tests/adr0162.rs` と `crates/mimoid-wasm/tests/adr0162.rs` の `adr0162_i4_int_caf_values_survive_repeated_references` を `adr0168_i1_int_caf_values_survive_repeated_references` にする。
  - I2: `crates/mimoid-native/tests/adr0162.rs` と `crates/mimoid-wasm/tests/adr0162.rs` の `adr0162_i2_caf_cycle_exits_70`、`crates/mimoid-native/tests/adr0161.rs` と `crates/mimoid-wasm/tests/adr0161.rs` の `adr0161_i1_i2_cyclic_exe_exits_70_with_origin_message` と `adr0161_i6_innermost_cycle_origin_reported` で確かめる。これらは [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) と [ADR 0162](0162-caf-global-thunk-cells.md) の不変条件も確かめるので、名前に本 ADR の番号を足して、`adr0162_i2_adr0168_i2_caf_cycle_exits_70`、`adr0161_i1_i2_adr0168_i2_cyclic_exe_exits_70_with_origin_message`、`adr0161_i6_adr0168_i2_innermost_cycle_origin_reported` にする。
  - I3: `crates/mimoid-native/tests/adr0161.rs` の `adr0161_i3_i7_library_last_error_origin` を `adr0161_i3_i7_adr0168_i3_library_last_error_origin` にする。
  - I4: `crates/mimoid-native/tests/adr0162.rs` の `adr0162_i5_reset_heap_reinitializes_caf_cells` を `adr0162_i5_adr0168_i4_reset_heap_reinitializes_caf_cells` にする。
  - I5: `crates/mimoid-ir/tests/adr0162.rs` の `adr0162_i7_caf_validation_rejects_invalid_decls` を `adr0162_i7_adr0168_i5_caf_validation_rejects_invalid_decls` にする。`Throw` の行は、`Throw` を本体に持つ CAF を組んで動かす `crates/mimoid-native/tests/adr0162.rs` と `crates/mimoid-wasm/tests/adr0162.rs` の `adr0162_i6_caf_exception_rollback_and_retry` で確かめ、`adr0162_i6_adr0168_i5_caf_exception_rollback_and_retry` にする。
- A2: `crates/mimoid-wasm/tests/adr0168.rs` の `adr0168_i6_late_instance_keeps_evaluated_caf` が、I6 の表の 1 行目 (評価した後に作ったインスタンス) を確かめて通る。`adr0162_i8_mt_caf_single_evaluation` を `adr0162_i8_adr0168_i6_mt_caf_single_evaluation` にし、2 行目を確かめて通る。
- A3: 既存の試験 (`cargo test --workspace`) が通る。

## テスト設計

- A1 の試験は、`36f006a` の中身を変えずに名前だけを付け直す。
  付け直した後に `rg -n 'fn adr0168_' crates` で、I1 から I5 の番号が全て現れることを確かめる。
- `crates/mimoid-wasm/tests/adr0168.rs`:
  - `adr0168_i6_late_instance_keeps_evaluated_caf`: `counted_module` 相当のモジュール (`k = tick 5` を CAF にし、`one_ref v = k + v`) をマルチスレッドで共有メモリを取り込む形に出す。
    Node で共有メモリを一つ作り、インスタンス A を作って `one_ref(0)` を呼び、次にインスタンス B を作って `one_ref(0)` を呼ぶ。
    `tick` の呼び出しが合わせて 1 回で、両方の戻り値が `10` であることを確かめる。
    本 ADR の実装の前のコードでは、`tick` の呼び出しが 2 回になると見込む。
- I6 の 2 行目は、注釈を改めた `adr0162_i8_adr0168_i6_mt_caf_single_evaluation` で確かめる。

## トレードオフ

第一の案は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) と [ADR 0162](0162-caf-global-thunk-cells.md) の文のとおりに実装を直すものである。
違い 1 では、`Scalar` の CAF の箱の値が解放されて壊れる (調べた事項 1)。
違い 2 と違い 3 では、ネイティブの書き出しにデータの再配置を足す必要がある。
違い 4 では、ADR 自身の I1 と I6 の入力が書けない。
どれも ADR の文の誤りか、書き出しの制約を見落とした決定なので、採らない。

第二の案は、違い 5 を制約として文書に書き、ホストに「CAF を参照する前に全てのインスタンスを作る」ことを求めるものである。
コードは変わらないが、ワーカーを後から足すホスト (スレッドの池を伸ばすものなど) では、評価済みの CAF が初期値に戻り、本体を評価し直す。
評価中のセルが書き直されると、二つのスレッドが同じ CAF を評価する。
この誤りはホストからは見えにくく、マルチスレッドの管理の領域が既にセグメントの外にあるので、CAF セルも同じ扱いにする方が一貫する。
そのため、採らない。

本 ADR が採る第三の案は、違い 1 から違い 4 は実装を正として ADR の文を改め、違い 5 はマルチスレッドの Wasm のセルをネイティブと同じく最初の参照で初期化する形にするものである。
代わりに、マルチスレッドの Wasm の `CafRef` は、初期化済みかを確かめる原子的な読み出しを参照ごとに行う。
ネイティブのマルチスレッドの出力も同じ読み出しをしているので、新しい種類の負担ではない。

## 採択のときのステータスの記録

本 ADR を採択したら、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) と [ADR 0162](0162-caf-global-thunk-cells.md) のステータスを次のとおりにする。
二つの ADR が `accepted-pending` のままなら `superseded-pending` を、PR tett23/mimoid#115 のマージで `accepted` になった後なら同じ配列の `superseded` を使う。

[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) のステータスの行の値は次のとおりである。

```text
superseded-pending {"changes":[{"part":"実装すること 2. 出自の表のコード生成のうち、サンク関数の識別子と出自の組の表をデータ領域に置く部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"},{"part":"実装すること 3 の手順 2、実装すること 4、型とデータ構造のうち、ネイティブの DATA_OFF_ERR_ORIGIN に出自をそのまま書き、出自なしと既定と戻す値を -1 とする部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"}]}
```

[ADR 0162](0162-caf-global-thunk-cells.md) のステータスの行の値は次のとおりである。

```text
superseded-pending {"changes":[{"part":"実装すること 1. フロントエンドからの CAF の指定のうち、純粋さが MutOrHostEffect のものを拒む部分と、不変条件 I7 の MutOrHostEffect の関数を拒む部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"},{"part":"実装すること 2. CAF セルのうち、result_traced を ret_type の may_be_heap_ptr で決める部分と、セルを初期値つきでデータ領域に置く部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"},{"part":"実装すること 4. 状態遷移のうち、CAF の出自を ADR 0161 の表に CAF セルの番地を鍵として載せる部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"},{"part":"実装すること 5. ライブラリの出力での初期化と不変条件 I5 のうち、ネイティブとマルチスレッドの Wasm のセルを初期値に戻す部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"}],"depends":["docs/adr/0161-report-cyclic-thunk-with-frontend-origin.md"]}
```

本 ADR 自身は、違い 5 の実装と試験の付け直しが残るので、採択したら `accepted-pending` にする。

## 確かめていないこと

- 違い 1 で、ADR の規則に替えたコードで `adr0162_i4_int_caf_values_survive_repeated_references` が失敗することは、実装者の報告であり、本 ADR の起案では再現していない。
- 違い 5 で、後から作ったインスタンスが CAF セルを初期値に書き直すことは、コードと WebAssembly の仕様を読んだ判断であり、生成したモジュールでは確かめていない。

## 参考文献

- [ADR 0161: 循環サンクのエラーをフロントエンドの出自つきで外へ伝える](0161-report-cyclic-thunk-with-frontend-origin.md)
- [ADR 0162: トップレベルの 0 引数束縛を CAF にする大域サンクセル](0162-caf-global-thunk-cells.md)
- `tett23/mimoid` `36f006a7b2635e738db429f417220f904ff6f3ce` (`impl/adr-0161-0162`): `crates/mimoid-ir/src/mssa/mod.rs:80-115`、`crates/mimoid-ir/src/mssa/types.rs:1080-1085`、`crates/mimoid-ir/src/builtins.rs:20-24`、`crates/mimoid-ir/src/mcore/purity.rs:128-130,192`、`crates/mimoid-ir/src/frontend_ir.rs:1745-1810`、`crates/mimoid-native/src/lib.rs:798-805,964-989,1014-1015`、`crates/mimoid-native/src/aarch64.rs:2422-2436,3140,3153-3158,4730-4873`、`crates/mimoid-native/src/x86_64.rs:5079-5210`、`crates/mimoid-wasm/src/wasm/mod.rs:181-186,781-803,844-849,1618-1629`、`crates/mimoid-wasm/src/wasm_embed.rs:2069-2180`、`crates/mimoid-ir/tests/adr0162.rs:158`、`crates/mimoid-native/tests/adr0162.rs:752,896`、`crates/mimoid-wasm/tests/adr0162.rs:704,734-739`、`docs/specifications.md:246-247`
- [WebAssembly Core Specification 2.0, 4.5.4 Instantiation](https://webassembly.github.io/spec/core/exec/modules.html#instantiation): 能動的なデータセグメントは、インスタンス化の手順の中で `memory.init` と同じ働きでメモリへ書き込まれる。
