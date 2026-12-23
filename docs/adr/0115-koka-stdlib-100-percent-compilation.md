# ADR 0115: Koka 標準ライブラリ全 64 ファイルのコンパイル通過および `adr0053_a2` 修正

Status: superseded [{"part":"数値リテラル解析と I4 のうち、16 進の浮動小数点数リテラルの値の決まりと、`p` を必ず要る形","by":["docs/adr/0227-round-hexadecimal-float-literals-once.md"],"kind":"replace"}]

## 文脈

[ADR 0107](0107-ocaml-koka-external-decl-lowering.md) の導入により、Koka フロントエンドは未実装の `extern` 宣言を実行時エラー送出の安全スタブとして下ろせるようになり、標準ライブラリ `languages/koka/lib/std/**/*.kk` 全 64 ファイルの `--emit obj` 単体コンパイル通過数は `13/64` から `29/64` へ向上した。しかし、残る 35 ファイルは依然として型検査、ローワリング、シンボル生成、数値リテラル解析、およびコンパイル時間超過で失敗しており、`100%`（`64/64`）の通過には至っていない。

さらに、既存の E2E テスト `cargo test --manifest-path languages/koka/Cargo.toml --all-targets` において、`adr0053_a2_int64_list_and_map` が Wasm32 バックエンドで失敗している。具体的には、`i64::MIN`（`-9223372036854775808`）をタプルと `maybe<int64>` 経由で取り出して表示する箇所が `9223372036854775806` に化ける問題が残っている。

この ADR は、Koka 標準ライブラリ全 64 ファイルを `--emit obj` で通過させ、かつ `cargo test --manifest-path languages/koka/Cargo.toml --all-targets` を全件通過させるための原因切り分けと修正設計を定める。

## 調査した事項

`./languages/koka/target/release/mimoid-koka --emit obj` を用いて `languages/koka/lib/std/**/*.kk` 全 64 ファイルを `ThreadPoolExecutor(max_workers=4)`・`timeout=60` で実行し、`cargo test --manifest-path languages/koka/Cargo.toml adr0053_a2_int64_list_and_map` の MSSA ダンプおよび Native 実行結果を確認した。さらに、`languages/koka/src/` と `crates/mimoid-ir/src/mssa.rs` の該当箇所を直接読んだ。

### 1. 標準ライブラリ 64 ファイルのコンパイル結果（29 通過 / 35 失敗）

| 失敗カテゴリ | 件数 | 代表ファイルとエラー内容 |
| --- | --- | --- |
| effectful `val` 拒否 | 9 | `std/core.kk:252`（`unique-count`）、`std/time/duration.kk:29` 等 |
| オーバーロード解決失敗 | 11 | `std/num/float64.kk:714`（`parse-eof`）、`std/core/tuple.kk:29`（`fst`）等 |
| 曖昧な名前解決 | 4 | `std/num/random.kk:87`（`int`）、`std/text/parse.kk:111`（`is-empty`）等 |
| 未解決の名前 | 1 | `std/time/locale.kk:22`（`month-names`） |
| デフォルト引数シンボル欠落 | 3 | `std/core/vector.kk`、`std/core/bytes.kk`、`std/core/string.kk`（`vlist__default1`） |
| 数値リテラル解析失敗 | 3 | `std/num/int32.kk`（`-0x80000000`）、`std/time/date.kk`・`timer.kk`（`0x1.0p54`） |
| タイムアウト（60s 超過） | 4 | `std/time/format.kk`、`instant.kk`、`parse.kk`、`time.kk` |

タイムアウトした 4 ファイルを単独実行（CPU 競合なし）で計測したところ、いずれも内部で上記のいずれかのエラー（`instant.kk` は 31.40s で `effectful val`、`format.kk` は 30.58s で `no overload of instant`、`parse.kk` は 51.83s で `no overload of choose`、`time.kk` は 66.61s で `unresolved name name`）で停止していた。コンパイルに 30〜67 秒を要する理由は、`mimoid-koka` がコンパイルごとにインポートされる標準ライブラリ全モジュールを再パース・再型検査・再ローワリングしているためである。

### 2. `lower.rs` および `typeck.rs` の一次原因

1. **effectful top-level `val` 拒否（9 件 + `instant.kk`）**: `languages/koka/src/lower.rs:1195-1205`（`check_extern`）が `!self.scope.has_main && self.scope.impure.get(sym)` の場合にコンパイルエラーを返している。一方、`lower_top_val`（`languages/koka/src/lower.rs:1174-1191`）自体は `{sym}__init` と `perform("{sym}__val")` を生成しており、`--emit obj` でライブラリ単体をビルドする段階では `main` が存在しないのが自然である。
2. **0 引数関数の引数渡しと期待型未伝搬（`float64.kk:714`、`ddouble.kk:790`、`decimal.kk:91`、`utc.kk:743`、`os/path.kk:113`、`os/dir.kk`、`time/astro.kk:166`）**: `languages/koka/src/typeck.rs:2733-2747`（`arg_expr`）は `cands.iter().all(takes_args)` を条件としているため、0 引数関数（`pdouble`、`proot`、`pleap`、`zero` 等）が `PendingKind::FuncVal` に入らず、期待型なしで即座に呼び出し型または曖昧エラーへ落ちてしまう。
3. **リスト内 `Block` 式（`std/time/parse.kk:65`）**: `languages/koka/src/typeck.rs:3000-3010`（`atom` の `ListExpr`）が要素の `Block`（`{ ... }`）を `self.expr(e, env, None)` で評価するため、0 引数関数 `() -> a` ではなく本体の型 `a` と推論され、`choose` 等の `list<() -> e a>` 引数と一致しない。
4. **`abstract struct` の `pub` フィールドアクセサ（`std/time/format.kk:142`、`std/time/time.kk:110`）**: `languages/koka/src/lower.rs:3403-3411`（`ctor_decls`）および `languages/koka/src/typeck.rs:306-321`（`accessors`）が `StructDecl` 全体の可視性 `type_pub = is_pub(sd)` のみを参照しているため、`abstract struct time`（`std/time/time.kk:27-35`）や `abstract struct timescale`（`std/time/instant.kk:70-72`）の `pub` 付きフィールド（`instant`、`name`）のアクセサが非公開になる。
5. **演算子 `||` / `&&` のオーバーロード無視（`std/time/calendar.kk:89`）**: `languages/koka/src/typeck.rs:2625, 3301` で `"&&" | "||" | ":="` が `overloadable = false` に固定され常に `bool` を返すため、`std/core/string/(||)` や `std/os/path/(||)` が選択されない。
6. **`tuple5` の正規化漏れ（`std/core/tuple.kk:29`）**: `languages/koka/src/typeck.rs:339-346`（`norm_type_con`）が `tuple2`〜`tuple4` のみを扱い、`"tuple5" => "(,,,,)"` が欠落している。
7. **TRMC（`ctx` / `hole`）の型推論未対応（`std/core/list.kk:185`）**: `languages/koka/grammar/Koka.hpeg:515, 517` に `hole` と `ctx` があるが、`languages/koka/src/typeck.rs:2980`（`atom`）に `ctx`/`hole` の型付け分岐が無く、`cctx<a, b>` が推論されない。
8. **`EffectDecl` オペレーションの型未登録（`std/num/random.kk:87`、`std/text/parse.kk:111`）**: `languages/koka/src/typeck.rs:1011-1017` は `OpDecl` の名前を `effect_ops` に記録するだけで、型シグネチャを `schemes` に登録しない。そのため `random-int32()` や `satisfy(...)` の型が `Ty::Undetermined` となり、後続の `.int` やラムダ引数 `s.is-empty` が全候補と単一化して `ambiguous` になる。
9. **構造体デフォルト式のスコープ不足（`std/time/locale.kk:22`）**: `languages/koka/src/lower.rs:1155-1170`（`lower_field_defaults`）が空の環境・仮引数でデフォルト式を下ろしているため、先行フィールド `month-names` を参照できない。
10. **`extern` デフォルト引数のヘルパー未生成（`std/core/vector.kk:148`、`bytes.kk`、`string.kk`）**: `languages/koka/src/lower.rs:1209-1226`（`lower_extern_def`）が `DefaultExpr` を持つ `extern` パラメータ（`vlist(v, tail = [])`）に対して `default_symbol(sym, p)` を生成していない。
11. **数値リテラル解析（`std/num/int32.kk`、`std/time/date.kk`、`timer.kk`）**: `languages/koka/src/lower.rs:3095-3111` は符号 `-` の除去より先に `strip_prefix("0x")` を行うため `-0x80000000` に失敗する。また、`lower.rs:3086-3092` は `f64::from_str` に依存しているため `0x1.0p54` 等の 16 進浮動小数点リテラルに失敗する。
12. **その他の個別箇所（`hnd.kk:320`、`int64.kk:621`、`download.kk:102`）**: `std/core/hnd.kk:320` はエフェクト変数を伴う高階引数の単一化不整合による。`std/num/int64.kk:621` はファイル末尾改行なし行の `clmulrev(x, y).show-hex` において第 2 引数 `() -> _` が紛れ込む問題による。`std/time/download.kk:102` は `appdir() ++ path(...)` と書かれているが、`std/os/path.kk` には `(++)` が存在せず `(/)` のみが定義されている。

### 3. `adr0053_a2_int64_list_and_map` の原因

`adr0053_a2_int64_list_and_map` を Native（`--emit exe`）で実行すると `-9223372036854775808` を正しく出力するのに対し、Wasm32 でのみ `9223372036854775806` になる。`--dump-mssa` 出力を確認したところ、`main` の `bb4` で `Just(vb)` から `LoadField { dst: 19, src: 11, index: 0 }` により取り出した `v19`（`i64::MIN` を格納した `BoxInt` ヒープポインタ）の直後に `Dup { src: 19 }` が存在せず、直後に `Drop { src: 11 }` が実行されていた。

原因は `crates/mimoid-ir/src/mssa.rs:7625-7641`（`collect_immortal_vregs`）にある。この関数は `MakeImmortal` だけでなく `BoxInt { dst, .. }` と `UnboxInt { src, .. } | DecodeBits { src, .. }` のレジスタを無条件に `immortal` 集合へ追加している。しかし、`BoxInt` は `crates/mimoid-wasm/src/wasm.rs:6989-7058` で `rc = 1` の通常のヒープオブジェクトとして確保されており不死身ではない。結果として、`v19` に対する `Dup` が省略された状態で `Drop { src: 11 }` が `Just` とそのフィールド `v19` を解放（freelist 返却）し、後続の `bb7` の `UnboxInt` が解放済みメモリを読む Use-After-Free が発生していた。

## 実装すること

### 1. `mssa.rs` の `BoxInt` RC 管理修正（`adr0053_a2` 解消）

`crates/mimoid-ir/src/mssa.rs:7625-7641`（`collect_immortal_vregs`）から `SsaInst::BoxInt`、`SsaInst::UnboxInt`、および `SsaInst::DecodeBits` を除外し、`MakeImmortal` のみを不死身として扱う。これにより `LoadField` で取り出した `BoxInt` ポインタに対して通常の `Dup`/`Drop` が挿入され、親コンストラクタ解放時の Use-After-Free を防ぐ。

### 2. フロントエンドのエラー・シンボル・リテラル修正（`lower.rs`）

1. **effectful `val` の許容（`lower.rs:1195-1205`）**: `--emit obj` 等のライブラリビルド（または非エントリコンパイル）では `has_main == false` であっても `self.scope.impure` によるコンパイル時拒否を行わない。リンク時に `main` 側が `val` 初期化子を実行する設計と整合させる。
2. **`extern` デフォルト引数生成（`lower.rs:1209-1226`）**: `lower_extern_def` 内でパラメータの `DefaultExpr` に対しても `lower_default_param` を呼び出し、`default_symbol(sym, p)` 関数を生成する。
3. **構造体デフォルト式の先行フィールド束縛（`lower.rs:1155-1170`）**: `lower_field_defaults` を `lower_default_param` と同じ先行パラメータ引き渡し方式に改め、`std/time/locale.kk:22` のような先行フィールド参照を可能にする。
4. **`abstract struct` の `pub` フィールドアクセサ公開（`lower.rs:3403-3411`、`typeck.rs:306-321`）**: フィールド自体が `pub` 修飾を持つ場合は、`type_pub` が `false`（`abstract struct`）であってもアクセサ関数を公開（`public: true`）とする。
5. **数値リテラル解析（`lower.rs:3085-3112`）**: 整数リテラルは先に符号 `-` を分離してから `0x`/`0X` プレフィックスを判定し、`-0x80000000` を正しくパースする。浮動小数点リテラルは `0x` / `0X` で始まる 16 進表記（`[+-]?0[xX][0-9a-fA-F_]+(\.[0-9a-fA-F_]*)?[pP][+-]?[0-9_]+`）を `f64` へ変換するパーサを追加する。

### 3. 型検査器の解決能力拡張（`typeck.rs`）

1. **`EffectDecl` 内 `OpDecl` の型登録（`typeck.rs:1011-1017`）**: `EffectDecl` の `OpDecl` からパラメータ型と戻り値型を読み取り、モジュール内 `schemes` および公開 `Scope` に登録する。
2. **0 引数関数の遅延解決と `ListExpr` 内の `Block`（`typeck.rs:2733-2747, 3000-3010`）**: `arg_expr` で 0 引数関数候補も `PendingKind::FuncVal` へ入れ、`select_call` 後に期待型 `want` に応じて関数値または 0 引数呼び出しを選択する。`ListExpr` 内の `Block` 要素は 0 引数関数型 `() -> a` として推論する。
3. **`||` / `&&` のオーバーロード解決（`typeck.rs:2625, 3301`）**: `||` と `&&` も `binary` で既存のオーバーロード候補（`string/(||)`、`path/(||)` 等）を優先して解決し、両辺が `bool` で候補がない場合のみ短絡評価の組み込み `bool` 演算へフォールバックする。
4. **`tuple5` 正規化・`ctx`/`hole` 型付け・`hnd.kk` / `int64.kk:621` / `download.kk:102` 対応**:
   - `norm_type_con` に `"tuple5" => "(,,,,)"` を追加する。
   - `atom` に `Kw<'hole'>` と `Kw<'ctx'>` の型付け（`cctx<a, b>` 型構築）を追加する。
   - `std/core/hnd.kk:320` のエフェクト変数単一化、および `std/num/int64.kk:621` の末尾改行なし行に `() -> _` が混入するパース/型検査バグを修正する。
   - `std/time/download.kk:102` の `appdir() ++ path(...)` については、`std/os/path` に `(++)` を追加せず、`download.kk` 本体の該当箇所が本家実装の `(/)` 相当であることを踏まえ、`std/time/download.kk:102` を `/` へ修正するか、あるいは `std/os/path` のエイリアス境界として扱う（実装時に最小差分の方法を選択する）。

### 4. コンパイル時間短縮（`timeout=60` 解消）

インポートされる標準ライブラリ各モジュールのパース・型検査・ローワリング結果をプロセス内またはキャッシュで共有・高速化し、`std/time/*.kk` を含む全モジュールが `max_workers=4` 環境でも 60 秒以内にコンパイルを完了するようにする。

## 実装しないこと

- すべての未実装 `extern` 関数（`float64-to-bits`、`std/os/file` の OS システムコール等）の個別ネイティブ実装（[ADR 0107](0107-ocaml-koka-external-decl-lowering.md) の遅延エラー安全スタブを維持する）。
- Koka の完全な代数エフェクト行多相（Row Polymorphism）の全面再設計（`hnd.kk:320` 等の通過に必要な最小限の単一化修正にとどめる）。

## 型とデータ構造

`crates/mimoid-ir/src/mssa.rs` および `languages/koka/src/` の公開 IR 型には破壊的変更を加えない。`typeck.rs` の `PendingKind::FuncVal` 解決拡張および `Accessor` 可視性判定の変更箇所を示す。

```rust
/// `PendingKind::FuncVal` の解決時（`typeck.rs`）
/// 期待型 `want` が関数型でない場合（0 引数呼び出し）と関数型の場合の双方を扱う。
enum FuncValResolution {
    CallZeroArg { sym: String, ret: Ty },
    FunctionValue(ImplicitVal),
}

/// `Accessor` 生成時（`typeck.rs` / `lower.rs`）
/// `abstract struct` であってもフィールド個別に `pub` が付いていれば公開する。
let field_pub = is_pub(field_node);
let accessor_public = c.type_pub || field_pub;
```

## 不変条件

- `I1`: `BoxInt` でボックス化された値はヒープ上で参照カウント管理され、親コンストラクタの `Drop` 後も生存している使用箇所で Use-After-Free を起こさない。
- `I2`: `has_main == false` のオブジェクト単体コンパイル（`--emit obj`）において、effectful なトップレベル `val` を読み取るモジュールはコンパイル時エラーにならず通過する。
- `I3`: `DefaultExpr` を持つ `extern` 宣言および先行フィールドを参照する `struct` デフォルト式は、対応する `default_symbol` 関数を生成しリンク時に未定義シンボルエラーを起こさない。
- `I4`: 負の 16 進整数リテラル（`-0x...`）および 16 進浮動小数点リテラル（`0x...p...`）は、対応する正確な数値または `f64` 値へパースされる。
- `I5`: 0 引数関数を引数として渡す呼び出しおよびリスト要素内の `Block`（`{ ... }`）は、期待される関数型 `() -> a` に従って解決される。
- `I6`: `EffectDecl` 内の `OpDecl` は型シグネチャを持ち、後続のドット呼び出しや高階引数へ正確な型を伝搬する。
- `I7`: `abstract struct` の `pub` フィールドおよび `tuple5` のフィールドアクセサは、他モジュールから型整合を保って解決できる。
- `I8`: `||` および `&&` は標準ライブラリのオーバーロード（`string/(||)`、`path/(||)` 等）を優先して解決し、該当がない場合のみ組み込み `bool` 演算を使う。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `i64::MIN` をタプル・`maybe<int64>` 経由で取り出し `show` する（Wasm32 / Native） | 両バックエンドで `-9223372036854775808` を出力する | `I1` |
| `main` を持たない `std/core.kk` や `std/time/duration.kk` を `--emit obj` でコンパイル | コンパイルに成功しオブジェクトファイルを出力する | `I2` |
| `std/core/vector.kk` の `vlist(v)` 呼び出しと `std/time/locale.kk` の `month-names-short` | `vlist__default1` と `month-names` が解決され通過する | `I3` |
| `-0x80000000`（`int32.kk`）と `0x1.0p54`（`float64.kk`）を含む入力 | リテラルパースエラーにならず正確な値へ変換される | `I4` |
| `parse-eof(pdouble)`・`choose([ { ... } ])`・`instant-at-j2000(zero)` | `pdouble` や `{ ... }` が関数型、`zero` が一意に解決される | `I5` |
| `random-int32().int` と `satisfy( fn(s) s.is-empty ... )` | `random-int32` が `int32`、`s` が `sslice` になり曖昧エラーにならない | `I6` |
| `t.instant`（`abstract struct time`）と 5-tuple の `.fst` | アクセサが解決され型チェックを通過する | `I7` |
| `name \|\| "UTC"`（`string`）と `True \|\| False`（`bool`） | 前者は `string/(||)`、後者は組み込み `bool` として型付けされる | `I8` |

## 受けいれ条件

- `A1`: `cargo test --manifest-path languages/koka/Cargo.toml --all-targets`（`adr0053_a2_int64_list_and_map` を含む）が Wasm32・Native ともに全件通過する。
- `A2`: `./languages/koka/target/release/mimoid-koka --emit obj` による `languages/koka/lib/std/**/*.kk` 全 64 ファイルのコンパイルが `ThreadPoolExecutor(max_workers=4)`・`timeout=60` 条件で `64/64`（`100%`）通過する。
- `A3`: `cargo clippy --manifest-path languages/koka/Cargo.toml --all-targets -- -D warnings` が警告なしで通過する。

## テスト設計

- `adr0115_i1_boxint_in_tuple_and_maybe_preserves_i64_min`: `adr0053_a2_int64_list_and_map` と同等の構造で `BoxInt` の `Dup`/`Drop` 後に `i64::MIN` が破壊されないことを検証する（`I1`）。
- `adr0115_i2_effectful_top_val_compiles_with_emit_obj`: `main` のないモジュールで effectful `val` を参照しても `--emit obj` が通過することを検証する（`I2`）。
- `adr0115_i3_extern_and_struct_field_defaults_resolve`: デフォルト引数付き `extern` と先行フィールド参照付き `struct` がコンパイル・実行できることを検証する（`I3`）。
- `adr0115_i4_negative_hex_int_and_hex_float_literals`: `-0x80000000` と `0x1.0p54` が正しくパース・評価されることを検証する（`I4`）。
- `adr0115_i5_zero_arg_func_value_and_block_list_element`: 0 引数関数の高階渡しとリスト内 `{ ... }` ブロック要素の型推論を検証する（`I5`）。
- `adr0115_i6_effect_op_types_propagate_to_method_and_lambda`: `OpDecl` の型がドット呼び出しとラムダ引数へ伝搬することを検証する（`I6`）。
- `adr0115_i7_abstract_struct_pub_field_and_tuple5_accessor`: `abstract struct` の `pub` フィールドと 5-tuple アクセサの外部参照を検証する（`I7`）。
- `adr0115_i8_logical_or_overload_and_bool_fallback`: `string/(||)` と `bool` の `||` が期待どおりに分岐・評価されることを検証する（`I8`）。

## トレードオフ

`BoxInt` を `collect_immortal_vregs` から除外すると、ヒープ上の `BoxInt` に対して `Dup`/`Drop` 命令が増えるが、リファレンスカウントによる正確な寿命管理が保証され、Use-After-Free によるサイレントなデータ破壊を根絶できる。また、フロントエンドの期待型伝搬と `OpDecl` 型登録の強化は、コンパイラの型推論複雑度をわずかに上げるものの、標準ライブラリの手書きワークアラウンドや部分除外を行わずに `64/64`（`100%`）の互換性を達成できる。

## 参考文献

- `[P1]` [ADR 0053: 値表現の統一ボックス化](0053-uniform-representation-for-values-in-untyped-positions.md)。
- `[P2]` [ADR 0058: Koka の標準のライブラリを Koka のソースから下ろし、`extern` を mimoid の組み込みの演算に置き換え、最上位の `val` を下ろす](0058-koka-standard-library-from-source-and-top-level-values.md)。
- `[P3]` [ADR 0107: OCaml の `PrimitiveDecl` と Koka の `ExternDecl` の組込マップおよび安全スタブによる遅延エラー下ろし](0107-ocaml-koka-external-decl-lowering.md)。
