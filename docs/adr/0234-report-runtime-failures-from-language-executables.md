# ADR 0234: 言語のコマンドが作る実行形式で、実行時の失敗を文面と終了コード 70 で知らせる

Status: accepted-pending {"depends":["docs/adr/0190-check-the-type-of-haskell-exceptions.md"]}

## 文脈

`mimoid-hs` が作るネイティブの実行形式は、実行時の失敗で、何も書かずに停止命令で止まる。
シェルから見た終了コードは `133` で、利用者には、数があふれたのか、mimoid の不具合なのかが分からない。
同じプログラムを wasm32-wasip1 で作り、文字を書く関数 `golem_host.rt_putstr` を渡して動かすと、文面を書いて `70` で終わる。

[ADR 0170](0170-report-numeric-failures.md) は、ネイティブの実行形式が文面と `70` で終わると決めた。
しかし、言語のコマンドは、ほとんどのプログラムをライブラリとして作り、C の `main` とリンクする。
そのため、利用者には実行形式でも、0170 の表ではライブラリの行が当てはまる。

この ADR は、言語のコマンドが作る実行形式を、0170 の実行形式の行に合わせる。
ライブラリを自分のプログラムに埋め込む利用者の動きは変えない。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
mimoid は、main の `db5027a` に [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) と [ADR 0175](0175-make-haskell-integer-exact.md) の実装を載せたブランチの `9b16035` で、行番号もこの版のものである。
GHC は 9.14.1 である。

### 今の終わりかた

どのプログラムも、先に `putStrLn "a"` を実行する。
`a` は、どちらの処理系でも書かれた。

| 式 | mimoid のネイティブ | GHC |
| --- | --- | --- |
| `(2 :: Integer) ^ (5000 :: Int) > 0` | 出力なし、`133` | 計算できるので失敗しない |
| `let x = x + 1 :: Int in x` | 出力なし、`133` | `<<loop>>`、`1` |
| `div 1 (0 :: Int)` | 出力なし、`133` | `divide by zero`、`1` |
| `head ([] :: [Int])` | 出力なし、`133` | `Prelude.head: empty list`、`1` |

下の二つは、Haskell の例外である。
[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) が、文面と終了コード `1` にする。
この ADR が扱うのは、0190 の後にも残る、上の二つのような失敗である。

今の mimoid では、捕まえない Haskell の例外も、循環したサンクの失敗として止まる。
`_hs_main` が例外を捕まえ、自分を参照するサンクを評価して止めるためである（`abort_program`、`languages/haskell/src/lower.rs:1210`）。
0190 が、この止めかたをなくす。

wasm32-wasip1 の実行形式が文面と `70` で終わることは、`adr0175_i8` の試験が確かめている。

### 実行形式の作りかた

言語のコマンドは、macOS、aarch64 の Linux（glibc）、x86_64 の Linux で、ホスト効果を使うプログラムを `compile_to_host_native_exe` に渡す（`languages/common/src/cli.rs:940-968`）。
この関数は、`EmitKind::StaticLib` のライブラリを作り、C の `main` とリンクする（同 `73`）。
`putStrLn` を使うプログラムは、どれもここを通る。
この関数は、六つの言語のコマンドが共有する。

次のプログラムは、このライブラリの道を通らない。

- ホスト効果を使わないプログラムと、Windows 向けのプログラムは、`EmitKind::Exe` か `Auto` になる。
- 利用者が `--emit staticlib` などを選んだものは、選んだ出力になる。
- `--dump-mcore`、`--dump-mssa`、`--stats` を付けたものは、`EmitKind::Exe` か `Auto` になる。

### 失敗を止めるコード

ネイティブのバックエンドは、実行形式を作るかどうかを `emit_entry` で決める（`crates/mimoid-native/src/aarch64.rs:728`、`x86_64.rs:809`）。
この値が、入口を作るかと、失敗を文面で知らせるかの両方を決める。

| 場所（aarch64 / x86_64） | `emit_entry` が真のとき | 偽のとき |
| --- | --- | --- |
| `RuntimeFail`（`8106` / `8469`） | `__mimoid_runtime_fail` を呼ぶ | 値を書き、停止命令 |
| 正確な計算の超過（`4333` / `4604`） | 同じ | 値を書き、停止命令 |
| 循環したサンク（`5013` / `5365`） | 文面を書き、`70` で終わる | 値を書いて戻り、停止命令 |

`__mimoid_runtime_fail` は、エラーの値を書き、文面を標準エラー出力に書いて終わる（`aarch64.rs:5053`）。
ヒープの確保もサンクの強制もしない。

macOS のライブラリが読み込む記号の表には、`_mmap` と `_munmap` だけがあり、`_write` と `_exit` は無い（`aarch64.rs:973-976`）。
表に無い記号の呼び出しは、オブジェクトを作るときにもリンクのときにも、誤りにならない（`crates/mimoid-native/src/macho.rs:149`）。

macOS では `_write` と `_exit` を呼び、Linux ではシステムコールを直に使う。
Linux の終わりかたは `exit`（aarch64 は `93`、x86_64 は `60`）で、`exit_group` ではない（`aarch64.rs:5098`、`x86_64.rs:5156`）。
`exit` は呼んだスレッドだけを終えるので、ほかのスレッドがあるとプロセスが残る。
[ADR 0216](0216-run-haskell-threads-and-processes.md) は、言語のコマンドが作る実行形式でスレッドを動かす。

### 試作

1 の設定、macOS の aarch64 の分だけの条件、3 の変更を書いた `mimoid-hs` で、次の結果を得た。
Linux、x86_64、4 の変更は試していない。

| プログラム | 標準出力 | 標準エラー出力 | 終了コード |
| --- | --- | --- | --- |
| `putStrLn "a"` の後に、上限を超える `Integer` の冪 | `a` | `mimoid: runtime error 6: numeric overflow` | `70` |
| `putStrLn "a"` の後に、`let x = x + 1 :: Int in x` | `a` | `mimoid: runtime error 3: cyclic thunk` | `70` |
| `print 1` | `1` | なし | `0` |
| `putStrLn "a"` の後に、`error "boom"`（0190 の実装の前） | `a` | `mimoid: runtime error 3: cyclic thunk` | `70` |
| 1 行目と同じ。`_write` と `_exit` を記号の表に足さない | `a` | なし | 終わらない。CPU を使い続けた |

4 行目は、`error` の文面ではなく、循環したサンクの文面になる。
wasm32-wasip1 で同じプログラムを動かすと、今も同じ文面と `70` になる。

### 前の ADR が決めたこと

| ADR | 決めたこと |
| --- | --- |
| [0170](0170-report-numeric-failures.md) | 実行形式は文面と `70`。ライブラリは文面を書かず、プロセスを終えない。言語の終了コードに合わせることは別の ADR に任せる |
| [0167](0167-report-uncaught-exceptions.md) | 言語のフロントエンドが作る実行形式を、範囲の外とする |
| [0190](0190-check-the-type-of-haskell-exceptions.md) | 捕まえない Haskell の例外は `1`。中間表現が止める失敗は `133` のままで、`1` と見分けられる |
| [0220](0220-evaluate-haskell-top-level-values-once.md) | `x = x + 1` の文面は、ホスト効果を使うネイティブの実行形式では出ない。直すことは、ほかの失敗と一緒に決める |
| [0185](0185-remove-the-4096-bit-limit-of-exact-integers.md) | メモリーが足りない計算を、失敗 `4` として文面と `70` で終える |

## 実装すること

### 1. 失敗したときの終わりかたを、出力の種類と分ける

`CompileOptions` に、`exit_on_runtime_failure` を足す。
既定は `false` である。
`true` のとき、ネイティブの `Obj` と `StaticLib` は、実行時の失敗を実行形式と同じに終える。

| 出力 | `false`（既定） | `true` |
| --- | --- | --- |
| `Auto`、`Exe` | 文面と `70` | 同じ |
| ネイティブの `Obj`、`StaticLib` | 値を書き、0170 の表に従う | 文面と `70` |
| `SharedLib`、wasm、Windows の `Obj` と `StaticLib` | 今と同じ | 指定を受け付けず、`Validation` の誤りにする |

`true` のときは、`TrapMode` と計量の設定によらない。
これは 0170 の実行形式の行と同じである。

Windows では、`Auto` と `Exe` も数の超過の文面を書かない（0170 の表）。
この設定では変えない。

バックエンドは、失敗の三つの場所と、`__mimoid_runtime_fail` を出力する条件で、`emit_entry` の代わりに「`emit_entry` か、この設定」を見る。
macOS では、設定が `true` のとき、読み込む記号の表に `_write` と `_exit` を足す。
入口を作るか、スタックをどう切り替えるか、公開の記号をどうするかは、今と同じく `emit_entry` だけで決める。

### 2. 対象の失敗

実行形式が文面を書く失敗の全てを対象にする。
今の値では、`3`、`6`、`7`、`8`、`10`、`11`、`12`、`13` である。
0185 の失敗 `4` も、実装したときに同じ扱いにする。

数の失敗だけに限らないのは、同じ関数と同じ条件が、全ての失敗を扱うからである。
限るには、条件を足す必要があり、循環したサンクは `133` のまま残る。

失敗 `9`（捕まえない例外）は、C の `main` から呼ぶ `mimoid_entry` が例外を捕まえるので、この設定では変わらない。
ただし、0190 の前の Haskell の例外は、循環したサンクとして止まるので、試作の 4 行目のとおり、誤った文面になる。
このため、この ADR は 0190 の後に実装し、採択のときのステータスの `depends` に 0190 を書く。
計量の上限の失敗も変えない。

### 3. 言語のコマンド

`compile_to_host_native_exe_with_options` が、`StaticLib` を作るときに、この設定を `true` にする。
呼び出し元の値は使わない。
この関数が作るのは、いつも実行形式だからである。

利用者が `--emit staticlib` や `--emit obj` を選んだときは、この関数を通らず、`false` のままである。
C の `main` は変えない。

Haskell のほか、この関数を使う Koka などのコマンドも、同じに変わる。
言語ごとに分ける理由が無い。
0170 の文面と終了コードは、言語によらない。

### 4. スレッドのあるプロセスを終える

Linux のプロセスを終えるシステムコールを、`exit_group`（aarch64 は `94`、x86_64 は `231`）に変える。
実行形式と、この設定のライブラリの両方に当てはめる。
macOS の `_exit` は、プロセスを終えるので変えない。

二つのスレッドが同時に失敗すると、文面が二つ出ることがある。
終了コードは `70` のままである。

### 5. 終了コード

失敗の終了コードは、GHC の `1` に合わせず、`70` にする。

- 循環したサンクのように、GHC にもある失敗は、GHC では例外で、`1` で終わる。mimoid では捕まえられないので、同じものではない。
- 数の上限やメモリーの不足は、mimoid の限界である。`1` にすると、プログラムが自分で失敗を知らせたのか、mimoid が止めたのかを見分けられない。
- wasm32-wasip1 と、ホスト効果を使わない実行形式は、今も `70` である。

`exitWith (ExitFailure 70)` とは、終了コードだけでは見分けられない。
文面の `mimoid: runtime error` で見分ける。

### 6. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| 0170 | ライブラリと `Obj` は文面を書かず、プロセスを終えないこと | 補う。既定は変えず、設定を有効にしたときだけ変わる |
| 0167 | 言語のフロントエンドが作る実行形式を変えないこと | 補う。例外が残って終わるときの扱いは変えない |
| 0190 | 中間表現が止める失敗の終了コードが `133` であるという説明 | 置き換える。`70` になる。例外の `1` は変えない |
| 0220 | ホスト効果を使うネイティブの実行形式では、文面を書かず、停止命令で止まること | 置き換える。文面と `70` になる |

これらの ADR の本文は変えず、この ADR を採択するときに、ステータスの行へ関係を書く。

### 7. 文書

[仕様](../specifications.md)の失敗の表に、この設定と、言語のコマンドが作る実行形式の終わりかたを書く。
Haskell の節の、数があふれたときの説明に、文面と `70` を足す。

## 実装しないこと

- 中間表現の失敗を、Haskell の例外として捕まえられるようにすること。
- C ABI の `MimoidCompileOptions` への項目の追加。埋め込みの利用者に要る設定ではない。C ABI は、いつも `false` を使う。
- 言語のコマンドの新しい引数。
- `SharedLib` と wasm のライブラリ。
- スタックのあふれと、不正な番地の読み書きで止まる場合。
- 失敗したソースの位置を文面に入れること。
- Windows のライブラリ。言語のコマンドは、Windows では `EmitKind::Exe` を使い、0170 のとおり `70` で終わる。

## 型とデータ構造

```rust
// crates/mimoid-ir/src/options.rs
pub struct CompileOptions {
    // 今ある項目は同じ
    /// Reports runtime failures from a native `Obj` or `StaticLib` like an executable: writes the
    /// message to stderr and exits with `MIMOID_EXIT_RUNTIME_ERROR`. Off by default, because it
    /// ends the host process.
    pub exit_on_runtime_failure: bool,
}

// crates/mimoid-native/src/{aarch64,x86_64}.rs
let emit_entry = as_exe && !is_library;
let report_failures = emit_entry || opts.exit_on_runtime_failure;
```

`CompileOptions` は公開の構造体で、項目を全て書いて作る利用者は、コンパイルの誤りになる。
`..CompileOptions::default()` を使えば、変えなくてよい。
emet は、この書きかたをしている（emet の `src/compiler/mod.rs:324-336`、`src/embed.rs:793-808`）。

## 不変条件

- I1: macOS と Linux で、言語のコマンドが作る実行形式は、2 の失敗が起きると、`mimoid: runtime error` で始まる文面か、循環したサンクの出自の文面を、標準エラー出力に書き、`70` で終わる。
- I2: 失敗の前に標準出力へ書いたものは、失われない。`_exit` は C の標準入出力のバッファーを書き出さないので、`shim.c` が書くたびに `fflush` を呼ぶこと（`cli.rs:137`、`314`）に頼る。
- I3: `exit_on_runtime_failure` が `false` のとき、ネイティブの `Obj`、`StaticLib`、`SharedLib` のバイト列は、変更の前と同じである。
- I4: 失敗しないプログラムの出力と終了コードは変わらない。
- I5: 捕まえない Haskell の例外と `exitWith` の終了コードは変わらない。
- I6: ほかのスレッドが動いていても、失敗したプロセスは終わる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `putStrLn "a"` の後に、上限を超える `Integer` の冪 | 標準出力 `a`、標準エラー `mimoid: runtime error 6: numeric overflow`、`70` | I1、I2 |
| `putStrLn "a"` の後に、`let x = x + 1 :: Int in x` | 標準出力 `a`、循環したサンクの文面、`70` | I1、I2 |
| Koka の `println((2).pow(n))` で、上限を超える `n` | 失敗 `6` の文面、`70` | I1 |
| 中間表現で、`__match_fail` など 2 の組み込みを呼ぶホスト効果のあるモジュール | それぞれの文面、`70` | I1 |
| 同じモジュールを、既定の設定の `StaticLib` にして C から呼ぶ | 文面なし。`__mimoid_last_error()` と終わりかたは今と同じ | I3 |
| `--emit staticlib --export <関数>` で作った Haskell のライブラリ | `__mimoid_runtime_fail` を含まない。今と同じ | I3 |
| 設定を `true` にした `SharedLib`、wasm、Windows の `StaticLib` | `Validation` の誤り | なし（1 の表） |
| 1 行目を、標準出力をパイプにして動かす | パイプから `a` を読める | I2 |
| `print 1` | `1`、`0` | I4 |
| `error "x"`、`exitWith (ExitFailure 3)` | `1`、`3` | I5 |
| 眠っているスレッドがある C のプログラムから、設定を `true` にしたライブラリを呼んで失敗させる | `70` で終わる | I6 |

上限を超える冪は、0185 を実装すると `2^32` ビットを超えるものになる。
試験の指数は、実装したときの上限に合わせる。

## 受けいれ条件

- A1: 上の表の入力を、macOS の aarch64 と Linux の x86_64 で動かし、期待と一致する。
- A2: 設定が `false` の `StaticLib` と `Obj` を、macOS で変更の前後に作り、バイト列が一致する。
- A3: 既存の 0163、0167、0170 の試験と、六つの言語の試験が通る。

## テスト設計

| 試験 | 場所 | 確かめること |
| --- | --- | --- |
| `adr0234_i1_failures_exit_70` | `tests/` | 中間表現の失敗を一つずつ起こし、文面と `70` を確かめる |
| `adr0234_i3_library_default_unchanged` | `tests/` | 既定のライブラリが文面を書かず、値を返す |
| `adr0234_i6_exits_with_other_threads` | `tests/` | スレッドのある C のプログラムが、10 秒以内に終わる |
| `adr0234_rejects_unsupported_outputs` | `tests/` | `SharedLib`、wasm、Windows のライブラリの誤り |
| `adr0234_i1_haskell_executable` | `languages/haskell/tests/` | I1、I2、I4、I5 |
| `adr0234_i1_koka_executable` | `languages/koka/tests/` | I1 |

A2 は、実装したときに手で一度確かめる。

## トレードオフ

この節の案は、どれも試していない。
採った案は、「試作」の節の範囲だけを動かした。

### C の `main` で停止の信号を受け取る案

`main` に `SIGTRAP` と `SIGILL` の処理を置き、`__mimoid_last_error()` を読んで文面を書けば、中間表現を変えずに済む。
しかし、デバッガーが使う信号を奪い、mimoid の不具合による停止も同じ処理に入る。
循環したサンクの文面を出自から選ぶ表も、C の側に写す必要がある。

### 失敗したときに呼ぶ関数を登録する案

ライブラリに `__mimoid_set_failure_handler` を足し、C の `main` が文面を書く関数を渡す。
埋め込みの利用者も使える。
その代わり、公開の記号が一つ増え、既定のライブラリのバイト列も変わる。
埋め込みの利用者がこの機能を求めたときに、別の ADR で足せる。

### `EmitKind::Exe` で作る案

[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) は、C の `main` を使わずにホスト効果を動かす実行形式を足した。
言語のコマンドをこれに変えれば、失敗の扱いも揃う。
しかし、ホスト効果の処理を、C ではなく、バックエンドごとの命令で書く必要がある。
[ADR 0196](0196-write-haskell-handles-to-their-own-files.md) と [ADR 0216](0216-run-haskell-threads-and-processes.md) は、`Handle` の表とスレッドの処理を C の `shim.c` に足すと決めたので、作り直すことになる。

### 終了コードを言語に合わせる案

`mimoid-hs` だけ `1` にすれば、`1` だけを失敗とみなすスクリプトには合う。
しかし、多くの呼び出し元は `0` かどうかを見るので、`70` で足りる。

## 参考文献

- Linux の `exit(2)` と `exit_group(2)`。https://man7.org/linux/man-pages/man2/exit.2.html 、https://man7.org/linux/man-pages/man2/exit_group.2.html （手元で開いていない）
