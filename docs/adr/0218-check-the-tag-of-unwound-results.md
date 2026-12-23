# ADR 0218: 例外で戻った呼び出しの結果を、タグを調べてから解放する

Status: accepted

## 文脈

ヒープのポインターを返すと宣言した関数が例外を投げ、呼んだ側が生き残ると、aarch64 の実行ファイルが `SIGSEGV` で落ちる。
この形は、Emet の利用者が普通に書くプログラムで起きる。
Emet は、`String`、組、関数、`List a` などを返す関数を、`HeapPtr` を返すと宣言するためである。

次のプログラムは、Emet の関数の中で Haskell の `error` を呼び、外側の Haskell の `try` で受ける。
正しい値は `542` だが、落ちる。
Emet と Haskell の間の値の変換は、ここでは省いて書く。

```text
-- Haskell
boom n = if n == 3 then error "boom" else n
guarded k n = case unsafePerformIO (try (evaluate (k n))) of { Left _ -> 42; Right v -> v }

-- Emet
describe :: Int -> Int -> String
describe k n
  | k > 0 = describe (k - 1) n ++ "a"
  | boom n == 1 = "one"
  | otherwise = "other"

size n = String.length (describe 2 n)
main = guarded size 1 * 100 + guarded size 3
```

この ADR は、例外を投げた呼び出しの結果の解放だけを直す。
[ADR 0238](0238-return-correctly-from-expanded-tail-calls.md)（起案中）が扱う、`Float64` の返り値とトランポリンの出口の誤りとは、別に実装できる。

## 調査した事項

調査は 2026-12-23 に、mimoid の main の `16a2f07` で行った。
行番号もこの版のものである。
ネイティブは `aarch64-apple-darwin`、Wasm は `wasm32-unknown-unknown` を Node.js で動かした。
x86_64 では動かしていない。

### 原因

例外を投げた関数は、値の代わりに 0 を返す。
統一した表現では、0 はタグの付いた `1` になる。
呼んだ側は、`ExcCheck` で例外を見つけ、例外の枝で、受け取った値を `Drop` で解放する。
受け取った値をどこでも使わないときは、`Drop` は呼び出しのすぐ後、`ExcCheck` の前に入る（`crates/mimoid-ir/src/mssa/rc.rs` の `insert_perceus_rc`）。

aarch64 は、`Drop` をその場の命令に開く。
[ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md) の「5. インライン RC 高速パス」は、`HeapPtr` と分かる値では、即値の検査を省くと決めた。
実装は、`HeapPtr`、`Bytes`、`HostOpaque` の値で、0 だけを調べる（`crates/mimoid-native/src/aarch64.rs:6839` の `known_heap_ptr`）。
どちらの `Drop` でも、この型の値が `1` のことがあるので、番地 1 を参照カウントとして読んで落ちる。

x86_64 は、いつも `__mimoid_drop` を呼ぶ（`crates/mimoid-native/src/x86_64.rs:7255`）。
この関数はタグを調べるので、起きないと見られる。
Wasm では、同じ試験で起きなかった。

### 起きること

| 形 | main の aarch64 | main の Wasm |
| --- | --- | --- |
| 上の Emet のプログラム | `SIGSEGV` | `542` |
| `HeapPtr` と宣言した関数が投げる | `SIGSEGV` | 正しい |
| `HeapPtr` の関数が、投げる `Unknown` の関数を末尾で呼ぶ | `SIGSEGV` | 正しい |
| `HeapPtr` と宣言した関数が投げ、呼んだ側が結果を使わない | `SIGSEGV` | 正しい |
| `Unknown` か `SmallInt` と宣言した関数が投げる | 正しい | 正しい |

最適化の有無で、結果は同じだった。
Haskell のフロントエンドは、関数を `HeapPtr` と宣言しないので、Haskell だけのプログラムでは起きないと見られる。

## 決定

例外を投げたかもしれない呼び出しの結果を、例外が無いと分かる前か、例外の枝で解放するときは、宣言した型によらず、値のタグを調べる。
aarch64 では、`Drop` をその場に開かず、タグを調べる `__mimoid_drop` を呼ぶ。

対象の `Drop` は、次の二つである。
「例外の枝」は、`ExcCheck` の結果で分かれる `CondBr` の、真の側のブロックである。

- 例外の枝にあり、その `ExcCheck` より前に同じブロックで作った値を解放する `Drop`。
- 呼び出しとその `ExcCheck` の間にあり、呼び出しの結果を解放する `Drop`。結果を使わないときに入る。

二つ目を入れないと、結果を使わない呼び出しで落ちる。
一つ目だけの試作を aarch64 で動かし、最適化の有無によらず `SIGSEGV` になることを確かめた。

`Scalar` と `Float64` の値には `Drop` が入らない（`crates/mimoid-ir/src/mssa/rc.rs:411` の `is_tracked`）ので、対象にならない。
例外を投げなかったときの値は、`__mimoid_drop` が参照カウントを 1 だけ減らすので、その場に開いた `Drop` と同じ結果になる。

ほかの `Drop` と、すべての `Dup` は変えない。

[ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md) の「5. インライン RC 高速パス」のうち、`HeapPtr` の `Drop` で即値の検査を省く部分に、この例外を足す。
この ADR を採択するときに、0149 のステータスの行に書く。

## 実装すること

1. `crates/mimoid-ir/src/mssa/cfg.rs` に、「決定」の二つの `Drop` が解放する値を、ブロックごとに求める関数 `results_of_unwound_calls` を足す。
2. `crates/mimoid-native/src/aarch64.rs` で、その値の `Drop` を `__mimoid_drop` の呼び出しにする。
3. 「テスト設計」の試験を、`tests/unwound_results_adr0218.rs` に足す。
4. `docs/specifications.md` の、例外の検査の説明に、「決定」を書く。

Emet では、mimoid の版を上げるだけでよい。

## 実装しないこと

- 例外の命令を持たないモジュールから、例外を投げる別のモジュールの関数を呼ぶ形。例外の検査そのものが無い。
- トランポリンの中の例外で残るヒープの値と、`Float64` の返り値。[ADR 0238](0238-return-correctly-from-expanded-tail-calls.md)（起案中）で扱う。

## CLI の呼び出しとヘルプ

CLI の呼び出しとヘルプは変えない。

## 型とデータ構造

型は変えない。

## 不変条件

- I1: どの型を返すと宣言した関数が投げた例外も、最適化の有無と対象によらず、外側の `TryCatch` に届く。
- I2: 例外を投げないときに実行する命令は、結果を使わない呼び出しの `Drop` のほかは、変わらない。

境界の入力は、次のとおりである。
どれも、投げない、投げる、投げない、投げるの順に呼ぶ。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `HeapPtr`、`Bytes`、`HostOpaque`、`SmallInt`、`Unknown` と宣言した関数が投げる | `1`、`42`、`1`、`42`。ヒープの残りは 0 | I1 |
| `HeapPtr`、`Bytes`、`HostOpaque`、`SmallInt`、`Unknown` と宣言した関数が投げ、呼んだ側が結果を使わない | 同上 | I1 |
| `Scalar`、`Float64` と宣言した関数を、末尾でない所で呼び、投げる | 同上 | I1 |
| `HeapPtr` の関数が末尾で呼んだ、`Unknown` の関数、必ず投げる関数、クロージャが投げる | 同上 | I1 |
| `HeapPtr` を返す再帰が、セルを持ったまま投げる。2 段 | 同上 | I1 |
| 同じ再帰の 1000 段。トランポリンを通る | `1`、`42`、`1`、`42`。残りは [ADR 0238](0238-return-correctly-from-expanded-tail-calls.md)（起案中）で直す | I1 |
| 受け取った側が、例外の後に同じ大きさのセルを作る | 作ったセルの値。ヒープの残りは 0 | I1 |

## 受けいれ条件

- A1: 「テスト設計」の試験が、Wasm、aarch64、x86_64 で、最適化の有無によらず通る。CI は `macos-15` と `ubuntu-latest` で本体の試験を動かすので（`.github/workflows/ci.yml:110`）、三つとも CI で確かめる。
- A2: 本体の既存の試験が、期待値を変えずに通る。出力を比べる `tests/symbol_interning_speed_adr0031.rs` を含む。

## テスト設計

試験は mcore-ir を直接書き、境界の入力の表の行を一つずつ確かめる。
それぞれの呼び出しを 11 回繰り返す。

- `adr0218_i1_function_declared_as_heap_pointer_throws`
- `adr0218_i1_heap_pointer_function_tail_calls_a_uniform_function`
- `adr0218_i1_recursion_that_builds_cells_throws`
- `adr0218_i1_handler_allocates_after_a_heap_pointer_call`
- `adr0218_i1_unused_result_of_a_function_that_throws`: 結果を使わない行。末尾で `Unknown` の関数を呼ぶ形と、クロージャを呼ぶ形も含む。
- `adr0218_i1_function_declared_as_scalar_or_float_throws`: `Scalar` と `Float64` の行。

I2 は、「測った結果」の上の三つのプログラムで、main と実装のオブジェクトファイルをバイト単位で比べて確かめる。

初めの 4 個は、main では aarch64 で全て失敗した。
結果を使わない試験も、同じ形のものが main の aarch64 で失敗した。`Scalar` と `Float64` の試験は、同じ形のものが main でも通った。
二つの `Drop` を対象にした実装では、6 個とも aarch64 と Wasm で通った。

`e31e9b2` に実装を載せたデバッグビルドでは、`cargo test --workspace` の 496 個が、既存の試験の期待値を変えずに全て通った。
`CARGO_TARGET_DIR` を指定して動かすと、`adr0010_i5_cross_elf64_link_and_cli_rejection_boundaries` が main でも落ちる。
リンカと mimoid の実行ファイルが同じディレクトリに置かれ、「リンカが無い」場合を試せないためで、この ADR の誤りではない。

## 測った結果

main の `e31e9b2` と、その上に二つの `Drop` を対象にした実装を載せたものを、2026-12-23 に比べた。
命令の数は、`aarch64-apple-darwin` の実行ファイルを 5 回測った最小の値である。
単位は百万である。

| プログラム | main | 実装 |
| --- | --- | --- |
| `fib 35`（`Scalar`） | 827.2 | 824.9 |
| 底が 1.0 の `fib 32`（`Float64`） | 219.3 | 219.3 |
| 100 段の再帰から 30 万回例外を投げる | 1282.8 | 1284.3 |
| `HeapPtr` の関数が返したセルの中身を使う。1000 万回、投げない | 1387.3 | 1389.6 |
| `HeapPtr` の関数が返したセルを使わない。1000 万回、投げない | 1256.5 | 1215.7 |
| `Unknown` の関数が投げた例外を、毎回受ける。1000 万回 | 575.6 | 615.5 |

上の三つは、main と実装でオブジェクトファイルがバイト単位で同じである。差は計測の揺れである。
結果を使わない行は、1 回あたり 4 命令減った。セルの参照カウントが 1 なので、main でも最後に `__mimoid_drop` を呼び、その前の検査が無くなるためである。
参照カウントが 2 以上の値では、その場で減らす代わりに関数を呼ぶので、増えると見られる（推測）。
最後の行は、例外 1 回あたり 4 命令増えた分である。

| 出力（バイト） | main | 実装 |
| --- | --- | --- |
| 上の Emet のプログラム、aarch64 のオブジェクト、最適化あり | 75078 | 69078 |
| 同じ、最適化なし | 5123528 | 5115984 |
| 同じ、Wasm、最適化あり | 39677 | 39677 |

この Emet のプログラムは、main では最適化の有無によらず落ち、実装では `542` を出した。
aarch64 で減るのは、開いた命令より、関数の呼び出しのほうが短いためである。

## トレードオフ

例外を受けるたびに、数命令増える。
例外を投げない経路で変わるのは、結果を使わない呼び出しの `Drop` が、関数の呼び出しになることだけである。

ほかに二つの案を考えた。

- **`HeapPtr` などを返すと宣言した関数だけ、代わりの値を 0 のビットにする。** `Drop` は 0 を読み飛ばすので、宣言した関数が自分で投げるときは落ちなくなる。しかし、`Unknown` の関数を末尾で呼ぶと、呼んだ先が作った `1` がそのまま返り、落ちる。
- **aarch64 の `Drop` が、いつもタグを調べる。** この誤りは直るが、例外を投げないときの `Drop` にも命令が増える。

## 参考文献

- [ADR 0147](0147-interprocedural-may-throw-exception-analysis.md): 例外の検査を入れる所の解析
- [ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md): `Dup` と `Drop` をその場に開く決定
