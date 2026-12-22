# ADR 0161: 循環サンクのエラーをフロントエンドの出自つきで外へ伝える

Status: superseded-pending {"changes":[{"part":"実装すること 2. 出自の表のコード生成のうち、サンク関数の識別子と出自の組の表をデータ領域に置く部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"},{"part":"実装すること 3 の手順 2、実装すること 4、型とデータ構造のうち、ネイティブの DATA_OFF_ERR_ORIGIN に出自をそのまま書き、出自なしと既定と戻す値を -1 とする部分","by":["docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md"],"kind":"replace"}]}

## 文脈

mimoid のネイティブと Wasm のランタイムは、評価中のサンクを同じスレッドが再び強制したとき、循環サンク (`ERR_CYCLIC_THUNK`、値 `3`) として検出する。
ところが、既定の `TrapMode::WasmTrap` では、検出した後にハードウェアのトラップ (aarch64 の `brk #0`、x86_64 の `ud2`) か Wasm の `unreachable` を実行するだけで、どのサンクが循環したかを外へ伝えない。
そのため、実行形式を利用者が直接動かすと、終了の理由はシグナル (aarch64 では `SIGTRAP`) か Wasm のトラップとしてしか現れない。

一方、フロントエンドの `tett23/emet` は、`tett23/emet ADR 0134` と `tett23/emet ADR 0135` で、実行時の循環を全バックエンドで診断コード `E04102` とし、循環した束縛の名前と位置を示すことを求めている。
emet の木構造の評価器と mSSA VM は既に `E04102` を出すが、mimoid でコンパイルしたネイティブと Wasm は上のトラップで止まる。
emet の試験 (`tests/adr0135.rs:628`) は、この差を「`E04102` の代わりにトラップを受けいれる」として仮に許している。

そこで本 ADR (ベースコミット `eed2abbdbf412e45dbedb1f88a76031af385f315`) は、循環サンクを検出したときに、フロントエンドが渡した文面 (診断コードと位置を含む) を実行形式が標準エラー出力へ書き、決まった終了コードで終わる仕組みを定める。
ライブラリの出力では、エラーの種類と出自の番号をホストが読み出せるようにする。
トップレベルの 0 引数束縛の CAF 化は [ADR 0162](0162-caf-global-thunk-cells.md) が扱い、CAF の循環も本 ADR の仕組みで報告する。

## 調査した事項

`tett23/mimoid` の `origin/main` (`eed2abbdbf412e45dbedb1f88a76031af385f315`) と、emet が `Cargo.toml:14-15` で固定している `d05d60e8f9ce9194eab6a6629bc072913d4d154d` を調べた。
`git diff d05d60e8 origin/main -- crates` の出力は 0 行であり、両者の間の 2 コミットは文書のリンクの修正だけである。
したがって、以下の行番号は両方の版で同じである。

### 1. ネイティブの循環の検出とトラップ

`crates/mimoid-native/src/lib.rs:978` は `NATIVE_ERR_CYCLIC_THUNK: u64 = 3` を定め、`lib.rs:960` は書き込み先の `DATA_OFF_ERR: usize = 64` を定める。
aarch64 の `__mimoid_force` は、循環を `aarch64.rs:2255`、`2416`、`2458` の 3 か所で検出し、`DATA_OFF_ERR` に `3` を書いた後、`TrapMode::WasmTrap` のときは `brk` (`aarch64.rs:2258`、`2419`、`2461`) を実行する。
`TrapMode::StructuredError` のときは、`0` を返すか `unwind_error_pending` へ分岐する。
x86_64 は `x86_64.rs:2355` と `2527` で同じく検出し、`ud2` (`x86_64.rs:2358`、`2530`) を実行する。

emet の impl/adr-0135 (`3f1b6f9`) の debug ビルドで、`where { c = False; x = c ? 1 : x }` を aarch64-apple-darwin の実行形式にして動かすと、終了コードは `133` (`SIGTRAP`) で、標準出力と標準エラー出力は空だった。
同じ実行形式を `objdump -d` で逆アセンブルすると、`mov x11, #0x3`、`str x11, [x9, #0x40]`、`brk #0` の並びが 2 か所にあった。

### 2. Wasm の循環の検出とトラップ

`crates/mimoid-wasm/src/wasm_embed.rs:32` は `ERR_CYCLIC_THUNK: i32 = 3` を定める。
`runtime_emit.rs:1369`、`1396` (`build_rt_force`) と `1924` (`build_rt_force_iter`) は、`metering_active` が真のときだけ `GL_ERROR` に `3` を書く。
`trap_on_error` が真のときは、`runtime_emit.rs:1374`、`1401`、`1929` で `unreachable` を実行する。
`crates/mimoid-wasm/src/wasm/mod.rs:429` は `trap_on_error = !metering_active || trap_mode == TrapMode::WasmTrap` と定めるため、計量が無効 (`MeteringMode::Disabled`、既定) のときは、循環でエラーの値を残さずに必ずトラップする。
また、`__mimoid_last_error` の書き出し (`mod.rs:418-421`、`1097-1098`) も `metering_active` のときに限られる。

同じ `where` の例を wasm32-wasip1 にして `wasmtime 50.0.1` で動かすと、終了コードは `134` で、標準エラー出力は `wasm trap: wasm \`unreachable\` instruction executed` だった。

### 3. 既定の設定とライブラリ向けの読み出し

`crates/mimoid-ir/src/options.rs:155-161` の `TrapMode` は既定を `WasmTrap` とし、`options.rs:183-193` の `ResourceLimits::default()` は計量を `Disabled` とする。
emet は `src/embed.rs:247` で `ResourceLimits::default()` を使う。
ネイティブの `__mimoid_last_error` (`aarch64.rs:2898`、`x86_64.rs:3020`) は、`aarch64.rs:2828` の `if is_library || metering_active` の中でだけ出力される。
実行形式の入口 `emit_exe_entry` (`aarch64.rs:4368`) は、`main` の後に例外の印 `DATA_OFF_EXC_ACTIVE` だけを調べ (`aarch64.rs:4393`)、`DATA_OFF_ERR` を調べない。

### 4. サンクの出自を表す情報が無いこと

`CoreExpr::LetThunk` は `name`、`cycle_mode`、`value`、`body` だけを持つ (`crates/mimoid-ir/src/expr.rs:47`)。
`CycleMode` は `StrictCycleError` と `Blackhole` の 2 値で、`Copy` である (`crates/mimoid-ir/src/mcore/ir.rs:15-19`)。
サンクの関数は `__mimoid_thunk_{N}` という連番の名前で持ち上げられ (`crates/mimoid-ir/src/mssa/lower.rs:2799`)、束縛の名前やソースの位置は残らない。
フロントエンドが mimoid に渡す `FrontendCoreModule` (`crates/mimoid-ir/src/frontend_ir.rs:66-73`) にも、位置や診断の文面を渡す欄は無い。
`LetThunk {` は、構築とパターンを合わせて `crates` と `languages` の 34 ファイルに 177 か所現れる (`rg -c 'LetThunk \{'`)。

### 5. `CycleMode` の値で振る舞いを分ける箇所

`CycleMode` を値として比べる箇所がある。
`lower.rs:2902` は `cycle_mode == CycleMode::Blackhole` のときだけ値をブラックホールつきのサンクとして確保し、`crates/mimoid-ir/src/mcore/tailrec.rs:581`、`586`、`678`、`683`、`940`、`945`、`1073` は `Blackhole` かどうかで変換を変え、`crates/mimoid-ir/src/mcore/thunk.rs:768` は `matches!(cycle_mode, StrictCycleError | Blackhole)` で判定する。
これらは `==` と `matches!` で書かれているため、`CycleMode` に変種を足してもコンパイラは知らせない。
バイナリ形式の mcore-ir ([ADR 0016](0016-binary-mcore-ir-and-crate-api.md)) は、`CycleMode` を `0` と `1` の札で書き (`crates/mimoid-ir/src/frontend_ir.rs:2991-3004`)、ほかの札を拒む。
emet は、mimoid へ `FrontendCoreModule` を渡すときにこのバイナリ形式に変える (emet `src/embed.rs:1028` の `to_binary_bytes`)。

### 6. 評価中のセルの `+16`

ネイティブの単一スレッドの `__mimoid_force` は、評価中のセルの `+16` にサンク関数のアドレスを残し、評価済みにするときに `0` を書く (`aarch64.rs:2532-2536`)。
例外の巻き戻し (`unwind_error_pending`) は、保留中の親のセルの `+16` を `__mimoid_thunk_id` に書き換える (`aarch64.rs:2568-2578`)。
ネイティブのマルチスレッドの出力では、評価を始めるときに `+16` を `owner_tid` に書き換え、関数のアドレスはスタックに退避する (`aarch64.rs:2276-2283`)。
Wasm のセルは、`+16` に関数の表の添字を `i64` で持つ (`crates/mimoid-wasm/src/wasm/codegen.rs:1563`)。
Wasm の評価中と巻き戻しの後の `+16` の扱いは調べていない。

## 実装すること

### 1. 出自の表と `CycleMode::BlackholeAt`

`FrontendCoreModule` と `CoreProgram` に、出自の表 `origins: Vec<RuntimeOrigin>` を足す。
`RuntimeOrigin` は、循環を検出したときに書く文面 `cyclic_message: String` を持つ。
表の添字を `OriginId(u32)` とする。

サンクの出自は、`CycleMode` に足す `BlackholeAt(OriginId)` で示す。
`BlackholeAt` は、評価の意味では `Blackhole` と同じに扱う。
`CycleMode` は `Copy` のままとし、既存の `LetThunk` の構築は変えない。
`CycleMode::is_blackhole(self) -> bool` を足し、`Blackhole` と `BlackholeAt` で真を返す。
調べた事項 5 の `==` と `matches!` の箇所は、全てこの関数で判定するように書き換える。
そのうえで、インライン展開やサンクの沈め込みなどの変換は `cycle_mode` を値として運ぶので、出自は変換を通っても残る。

バイナリ形式の mcore-ir には、新しいフラグ `MCORE_BIN_FLAG_ORIGINS_V2` を足す。
このフラグが立つとき、`origins` の表を書き、`BlackholeAt(o)` を札 `2` と `o` で書く。
`origins` が空で `BlackholeAt` を使わないモジュールは、フラグを立てず、今と同じバイト列になる。

### 2. 出自の表のコード生成

mSSA への変換は、`BlackholeAt(o)` の `LetThunk` から持ち上げたサンク関数の名前と `o` の組を、`SsaProgram` の `thunk_origins` に記録する。
一つの `o` に二つ以上のサンク関数が対応してもよい。
バックエンドは、サンク関数の識別子と `o` の組の表をデータ領域に置く。
ネイティブでは、セルの `+16` のサンク関数のアドレスを鍵とする。
Wasm では、セルの `+16` の関数の表の添字を鍵とする (調べた事項 6)。
文面の文字列も、データ領域に置く。

鍵を引けないときは、出自が無いものとして扱う。
調べた事項 6 のとおり、ネイティブのマルチスレッドの出力では評価中のセルの `+16` が `owner_tid` になり、例外の巻き戻しを経た親のセルの `+16` は `__mimoid_thunk_id` になる。
これらのセルが循環したときは、既定の文面を書く。
Wasm で同じ書き換えがあるかは、実装で確かめ、あれば同じく既定の文面を書く。

### 3. 循環を検出したときの振る舞い

循環を検出した全ての箇所 (上の aarch64 の 3 か所、x86_64 の 2 か所、Wasm の 3 か所、および [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) が足す継続スタックの経路) で、次を行う。

1. `DATA_OFF_ERR` (Wasm では `GL_ERROR`) に `3` を書く。Wasm でも計量の有無によらず書く。
2. 循環したサンクの出自の番号を、巻き戻しの前に引き、新しい `DATA_OFF_ERR_ORIGIN` (Wasm では新しい大域変数 `GL_ERROR_ORIGIN`) に書く。出自が無いときは `-1` を書く。
3. 出力の種類に応じて、次の表のとおりに終える。

| 出力 | 振る舞い |
| --- | --- |
| ネイティブの実行形式 (`EmitKind::Auto` と `Exe`) | 出自の文面 (無いときは既定の文面) を標準エラー出力へ書き、終了コード `70` で終わる。`TrapMode` によらない |
| wasm32-wasip1 の実行形式 (`WasmFlavor::WasiP1`) | 出自の文面 (無いときは既定の文面) を `fd_write(2, …)` で書き、`proc_exit(70)` を呼ぶ。`TrapMode` によらない |
| ライブラリ (ネイティブの `StaticLib`/`SharedLib`、Wasm の `UnknownUnknown`/`SharedImport`) | `TrapMode` に従う (`WasmTrap` はトラップ、`StructuredError` は値 `0` で戻る) |
| そのほか (ネイティブの `Obj`、wasm32-wasip2 の `ComponentCore`) | 今と同じ |

Wasm の循環の検出箇所では、トラップするかを `trap_mode == TrapMode::WasmTrap` だけで決め、`mod.rs:429` の `trap_on_error` の `!metering_active` の条件を使わない。
循環でないエラーの箇所は、今の `trap_on_error` のままとする。

既定の文面は `mimoid: runtime error 3: cyclic thunk\n` とする。
終了コード `70` は、BSD の `sysexits.h` の `EX_SOFTWARE` と同じ値である。

### 4. ライブラリ向けの読み出し

ネイティブのライブラリの出力は、今も計量の有無によらず `__mimoid_last_error` を書き出す (調べた事項 3)。
Wasm のライブラリの出力でも、計量の有無によらず `__mimoid_last_error` を書き出す。
新しい `__mimoid_last_error_origin` を足し、最後のエラーの出自の番号 (無いときは `-1`) を返す。
`__mimoid_set_limits` と `__mimoid_reset_heap` は、`DATA_OFF_ERR_ORIGIN` を `-1` に戻す。
mimoid のコンパイルの結果には `origins` の表をそのまま返し、ホストが番号から文面を引けるようにする。

### 5. 循環の文面を一度だけ書くこと

実行形式で文面を書いた後は、他のエラーの経路へ進まずに終える。
文面を書く処理は、ヒープの確保とサンクの強制をしない。
そのため、ヒープが壊れた状態や、評価中のサンクが残った状態でも文面を書ける。

### 6. emet 側の同期

emet は、別の emet ADR で次を行う。
`where` の `lazy` のサンクと CAF ([ADR 0162](0162-caf-global-thunk-cells.md)) ごとに、`error[E04102]: …` と位置の行を含む文面を `origins` に入れ、`CycleMode::BlackholeAt` を付ける。
`StrictCycleError` ではなく `BlackholeAt` を付けるので、`lower.rs:2870-2873` のビルド時の拒否を通らない。
`tests/adr0135.rs:628` のトラップの許容をやめ、終了コード `70` と標準エラー出力の `E04102` を確かめる。

## 実装しないこと

循環でないエラー (`ERR_STEP_LIMIT`、`ERR_DEPTH_LIMIT`、`ERR_HEAP_LIMIT`、`ERR_HOST_EFFECT`、`ERR_NUMERIC_OVERFLOW`) の報告の仕方は変えない。
これらは今のトラップのままとし、要るときは別の ADR で同じ仕組みに載せる。
マルチスレッドで別のスレッドが評価中のサンクを待つ経路 (`owner_tid` が異なるとき) は循環ではないので、変えない。
マルチスレッドの出力と例外の巻き戻しを経たセルで出自を引く仕組み (実装すること 2) は入れない。
emet は単一スレッドで出力する (emet `src/embed.rs:246`)。
出自の文面の書式 (診断コードや位置の表し方) は、フロントエンドが決め、mimoid は解釈しない。
`StrictCycleError` で拒まれる `where` の循環 (`lower.rs:2872` の `unbound variable '…' in cyclic binding`) をビルド時の診断に位置を付ける変更は、本 ADR で扱わない。

## 型とデータ構造

```rust
// crates/mimoid-ir/src/mcore/ir.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OriginId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleMode {
    StrictCycleError,
    Blackhole,
    /// `Blackhole` と同じ意味で評価し、循環の検出時に `origins[id]` を報告する (ADR 0161)。
    BlackholeAt(OriginId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeOrigin {
    /// 循環の検出時に実行形式が fd 2 へ書く文面。末尾の改行を含めてそのまま書く。
    pub cyclic_message: String,
}

impl CycleMode {
    /// `Blackhole` と `BlackholeAt` で真 (ADR 0161)。
    pub const fn is_blackhole(self) -> bool;
}

// CoreProgram と FrontendCoreModule に足す欄
pub origins: Vec<RuntimeOrigin>,

// crates/mimoid-ir/src/mssa/llir.rs (SsaProgram に足す欄)
pub origins: Vec<RuntimeOrigin>,
/// `BlackholeAt(o)` から持ち上げたサンク関数の名前と `o` (ADR 0161)。
pub thunk_origins: BTreeMap<String, OriginId>,

// crates/mimoid-ir/src/frontend_ir.rs
pub const MCORE_BIN_FLAG_ORIGINS_V2: u16 = 0x0100;
```

ネイティブのデータ領域には `DATA_OFF_ERR_ORIGIN` (`i64`、既定 `-1`) を足し、`NATIVE_DATA_SIZE` を 8 バイト増やす。
Wasm には可変の `i32` の大域変数 `GL_ERROR_ORIGIN` (既定 `-1`) を足す。
実行形式の終了コードは `MIMOID_EXIT_RUNTIME_ERROR: i32 = 70` とする。

## 不変条件

- I1: 循環サンクを検出したネイティブと wasm32-wasip1 の実行形式は、`TrapMode` と計量の設定によらず、終了コード `70` で終わり、シグナルや Wasm のトラップで終わらない。
- I2: I1 のとき、単一スレッドの出力で、循環したサンクが `BlackholeAt(o)` から作られ例外の巻き戻しを経ていなければ、標準エラー出力はちょうど `origins[o].cyclic_message` を 1 回含み、出自が無ければちょうど `mimoid: runtime error 3: cyclic thunk\n` を 1 回含む。
- I3: `TrapMode::StructuredError` のライブラリの出力で循環を検出した後、`__mimoid_last_error()` は `3` を返し、`__mimoid_last_error_origin()` は循環したサンクの出自の番号 (無いときは `-1`) を返す。これは計量の有無によらない。
- I4: `BlackholeAt(o)` を付けたサンクの評価の結果 (値、メモ化、例外のロールバック) と、最適化と mSSA への変換で生成する命令は、`Blackhole` を付けた同じサンクと同じである。
- I5: 循環しないプログラムの実行形式の標準出力、標準エラー出力、終了コードは、本 ADR の前と同じである。
- I6: 入れ子の循環 (外側のサンク `a` の評価中に内側のサンク `b` が自分を強制する) では、最初に循環を検出したサンク `b` の出自を報告する。
- I7: `__mimoid_set_limits` または `__mimoid_reset_heap` を呼んだ後、`__mimoid_last_error_origin()` は `-1` を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `origins` が空で、循環しないプログラム | 今と同じ出力と終了コード、今と同じバイナリ形式のバイト列 | I5 |
| `where { c = False; x = c ? 1 : x }` の `x` に `BlackholeAt(0)` を付けた実行形式 (ネイティブ、wasm32-wasip1) | 終了コード `70`、標準エラー出力に `origins[0]` の文面が 1 回 | I1, I2 |
| 同じ入力で出自を付けない (`Blackhole`) | 終了コード `70`、既定の文面が 1 回 | I1, I2 |
| 同じ入力を `TrapMode::StructuredError` と計量 `Aggregated` で実行形式にする | 終了コード `70`、同じ文面 | I1, I2 |
| `x = c ? 1 : x` で `c = True` (循環しない) | `1` を出力し、終了コード `0` | I4, I5 |
| ライブラリの出力で同じ循環を `StructuredError`、計量 `Disabled` で呼ぶ | 戻り値 `0`、`__mimoid_last_error() == 3`、`__mimoid_last_error_origin() == 0` | I3 |
| 上の後に `__mimoid_reset_heap` を呼ぶ | `__mimoid_last_error_origin() == -1` | I7 |
| `a` が `b` を強制し、`b` が自分を強制する (出自 `0` と `1`) | `b` の出自 `1` の文面だけを書く | I2, I6 |
| 深さ `1,000` の `yield` 連鎖の自己循環 ([ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) I4 の入力) に出自を付ける | 終了コード `70`、その出自の文面が 1 回 | I1, I2 |

## 受けいれ条件

- A1: `crates/mimoid-native/tests/adr0161.rs` と `crates/mimoid-wasm/tests/adr0161.rs` が不変条件の表の全ての行を確かめて通り、既存の試験 ([ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md)、[ADR 0158](0158-native-thunk-id-dup-before-return.md) を含む) も通る。
- A2: aarch64-apple-darwin と x86_64 (Linux) の実行形式、および wasm32-wasip1 を `wasmtime` で動かして、I1 と I2 が成り立つ。
- A3: emet の同期の ADR の試験で、`tests/adr0135.rs` の `where_` の行がネイティブと wasm で `E04102` を標準エラー出力に出し、トラップの許容が要らなくなる。

## テスト設計

- `crates/mimoid-native/tests/adr0161.rs` と `crates/mimoid-wasm/tests/adr0161.rs`:
  - `adr0161_i1_i2_cyclic_exe_exits_70_with_origin_message`: 出自つき、出自なし、`StructuredError` と計量 `Aggregated` の組の 3 通りで実行形式を作り、終了コードと標準エラー出力を確かめる。各実行に 10 秒の時間制限を付ける。
  - `adr0161_i3_i7_library_last_error_origin`: ライブラリの出力で循環させ、`__mimoid_last_error` と `__mimoid_last_error_origin` を読み、`__mimoid_reset_heap` の後に `-1` に戻ることを確かめる。
  - `adr0161_i4_i5_non_cyclic_unchanged`: `BlackholeAt` と `Blackhole` で同じ値とメモ化 (評価の回数) になること、循環しないプログラムの出力が変わらないことを確かめる。
  - `adr0161_i6_innermost_cycle_origin_reported`: 入れ子の循環で内側の出自が報告されることを確かめる。
  - `adr0161_i1_i2_yield_chain_cycle_reports_origin`: [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の継続スタックの経路の循環でも報告されることを確かめる。[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の実装の前は、この試験を `#[ignore]` にする。
- `crates/mimoid-ir/tests/adr0161.rs`:
  - `adr0161_i4_blackhole_at_survives_optimization`: インライン展開とサンクの沈め込みを通した後も `BlackholeAt(o)` の `o` が残り、降ろした `SsaProgram` の命令が `Blackhole` のときと同じで、`thunk_origins` に `o` が入ることを確かめる。
  - `adr0161_i4_i5_binary_roundtrip`: `BlackholeAt` と `origins` を含む `FrontendCoreModule` がバイナリ形式を往復して変わらず、`origins` が空で `BlackholeAt` を使わないモジュールのバイト列が今と同じことを確かめる。
- A2 の手順: aarch64-apple-darwin と x86_64 (Linux) の CI のジョブ、または手元の機械で、`adr0161_i1_i2_cyclic_exe_exits_70_with_origin_message` を動かす。

## トレードオフ

第一の案は、出自を持たずに、終了コードと標準エラー出力の決まった形 (例: `mimoid: runtime error 3`) だけを決めるものである。
実装は小さいが、利用者が実行形式を直接動かすときにフロントエンドが間に入れないため、emet は `E04102` も束縛の位置も出せない。
`tett23/emet ADR 0135` の求める位置つきの診断を満たさないので、採らない。

第二の案は、フロントエンドがエラーを受ける関数 (ホストのフック) を Core の関数として渡し、ランタイムが循環の検出時にそれを呼ぶものである。
文面を自由に組めるが、評価中のサンクが残った状態で利用者のコードを動かすため、フックの中の強制が再び循環し、ヒープの確保が壊れた状態に触れうる。
加えて、フックを呼ぶ規約を、ネイティブの 2 アーキテクチャと Wasm の全ての検出箇所に入れる必要がある。
安全に書ける範囲が狭いので、採らない。

本 ADR が採る第三の案は、フロントエンドがコンパイル時に文面を渡し、ランタイムは表を引いて書くだけにする。
ランタイムは確保も強制もしないので、壊れた状態でも報告でき、文面の書式はフロントエンドが持つ。
代わりに、サンクごとの表の分だけデータ領域が大きくなり、実行形式の循環の振る舞いが `TrapMode` に従わなくなる。
後者について、実行形式で `StructuredError` を選んでも、今は `emit_exe_entry` が `DATA_OFF_ERR` を調べない (調べた事項 3)。
そのため、エラーを報告せずに `main` の戻り値を出力しうると判断した (コードを読んだ判断であり、動かしてはいない)。
報告して終える方が利用者に分かりやすいので、実行形式では `TrapMode` に従わせない。

## 参考文献

- [ADR 0016: バイナリ形式 mcore-ir の採用、mcore-ir JSON の破棄、およびクレート直接入力 API の整備](0016-binary-mcore-ir-and-crate-api.md)
- [ADR 0157: 深いサンク強制連鎖と標準ライブラリ文字列連結のスタック消費削減](0157-reduce-deep-thunk-force-stack-depth.md)
- [ADR 0158: ネイティブ `__mimoid_thunk_id` による子サンク返却前の参照カウント増加](0158-native-thunk-id-dup-before-return.md)
- [ADR 0160: 非末尾 `Force` を含む深いサンク連鎖の反復継続スタック](0160-iterative-non-tail-force-continuation-stack.md)
- [ADR 0162: トップレベルの 0 引数束縛を CAF にする大域サンクセル](0162-caf-global-thunk-cells.md)
- `tett23/mimoid` `eed2abbdbf412e45dbedb1f88a76031af385f315` (`d05d60e8f9ce9194eab6a6629bc072913d4d154d` と `crates` の差分なし): `crates/mimoid-native/src/lib.rs:960,978`、`crates/mimoid-native/src/aarch64.rs:2255-2461,2828,2898,4368-4393`、`crates/mimoid-native/src/x86_64.rs:2355-2358,2527-2530,3020`、`crates/mimoid-wasm/src/wasm_embed.rs:32`、`crates/mimoid-wasm/src/wasm/runtime_emit.rs:1369-1401,1924-1929`、`crates/mimoid-wasm/src/wasm/mod.rs:418-429,1097`、`crates/mimoid-ir/src/options.rs:155-161,183-193`、`crates/mimoid-ir/src/expr.rs:47`、`crates/mimoid-ir/src/mcore/ir.rs:15-19`、`crates/mimoid-ir/src/mssa/lower.rs:2799,2870-2873,2902`、`crates/mimoid-ir/src/mcore/tailrec.rs:581-1073`、`crates/mimoid-ir/src/mcore/thunk.rs:768`、`crates/mimoid-ir/src/frontend_ir.rs:66-73,2991-3004`、`crates/mimoid-native/src/aarch64.rs:2276-2283,2532-2578`、`crates/mimoid-wasm/src/wasm/codegen.rs:1563`
- `tett23/emet` `3f1b6f90e3ef92c0a1125ae2f55052eb7e3b32e0` (impl/adr-0135): `docs/adr/0134-keep-explicit-lazy-thunks.md`、`docs/adr/0135-diagnose-non-productive-cycles.md`、`tests/adr0135.rs:628,802`、`src/embed.rs:246-247,1028`
- FreeBSD `sysexits(3)`: `EX_SOFTWARE` (70)
