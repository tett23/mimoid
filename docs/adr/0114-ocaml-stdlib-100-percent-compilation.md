# ADR 0114: OCaml 標準ライブラリ全 60 ファイルの 100% コンパイル通過とテスト高速化

Status: superseded [{"part":"標準ライブラリの全 60 ファイルを入力として通すことのうち、下ろせない構文を含むファイル","by":["docs/adr/0277-assign-ocaml-mutable-fields.md"],"kind":"replace"},{"part":"入れ子のモジュールの `let () = …` を捨てる部分","by":["docs/adr/0285-run-ocaml-top-level-bindings-once.md"],"kind":"replace"},{"part":"`stdlib_meta.bin` に、ラベルの並びを足し、形式の番号を上げること","by":["docs/adr/0314-match-ocaml-arguments-by-label.md"],"kind":"supplement"}]

## 文脈

[6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md) の時点で、`mimoid-ocaml` による OCaml 標準ライブラリ（`languages/ocaml/lib/stdlib/*.ml` 全 `60` ファイル）の `--emit obj` 単体コンパイルは `19/60` の通過にとどまっていた。その後、[ADR 0107](0107-ocaml-koka-external-decl-lowering.md) により `PrimitiveDecl` の統一マップと未実装外部宣言の遅延エラー化が導入され、`external` 宣言の未対応による停止は解消された。

しかし、`ADR 0107` 適用後の現状を実測したところ、`ThreadPoolExecutor(max_workers=4)`・`timeout=60` の条件下では `8/60` しか通過せず、`52` 件が失敗した。失敗の内訳は、`60` 秒タイムアウトが `48` 件、シャドウイングされた `external` によるシンボル重複エラーが `2` 件（`obj.ml`、`weak.ml`）、名前解決エラーが `2` 件（`printexc.ml`、`type.ml`）である。さらにタイムアウトした `arg.ml` と `bool.ml` を単独実行すると、それぞれ `62.58` s で `bprintf` 未解決、`57.50` s で `false` 未解決に到達した。

加えて、テストスイート `cargo test --manifest-path languages/ocaml/Cargo.toml --all-targets` でも、`tests/adr0059.rs` の `5` テストだけで実行開始から `60` 秒以上を要する状況が確認された。本 ADR は、OCaml 標準ライブラリ全 `60` ファイルを `--emit obj` で `100%`（`60/60`）通過させ、かつ `cargo test --manifest-path languages/ocaml/Cargo.toml --all-targets` を現実的な時間で全件通過させるための言語機能補完と標準ライブラリ読込設計を定める。

## 調査した事項

### 1. 標準ライブラリ 60 件の実測結果とボトルネック

`./languages/ocaml/target/release/mimoid-ocaml <src.ml> -o <out.o> --emit obj` を `languages/ocaml/lib/stdlib/*.ml` 全 `60` ファイルに対して `ThreadPoolExecutor(max_workers=4)`・`timeout=60` で実行したところ、通過は `8` 件（`mutex.ml`、`nativeint.ml`、`option.ml`、`out_channel.ml`、`pair.ml`、`parsing.ml`、`uchar.ml`、`unit.ml`、所要 `33.83`–`51.02` s）、失敗は `52` 件であった。失敗のうち `48` 件が `TIMEOUT`（`60` s 超過）、`2` 件が `module link error: conflicting function definition`（`obj.ml`、`weak.ml`）、`2` 件が `unresolved name`（`printexc.ml`、`type.ml`）である。

続いて、所要時間の内訳を切り分けるため、`--dump-cst`（文法ロードと単体パースのみ）と `--emit obj` を単独プロセスで計測した。`--dump-cst` は `unit.ml` が `0.43` s、`type.ml` が `0.62` s、`bool.ml` が `0.73` s、`obj.ml` が `1.21` s、`printexc.ml` が `2.32` s、`weak.ml` が `2.91` s、`arg.ml` が `3.18` s、`stdlib.ml` が `8.80` s で完了した。一方、`--emit obj` は `unit.ml` で `35.05` s、コンパイル途中で失敗する `bool.ml` でも `57.50` s、`arg.ml` で `62.58` s を要した。

この差は、プロセス起動ごとの `stdlib::with_library`（`languages/ocaml/src/stdlib.rs:338-357`）にある。`compile_source_text`（`languages/ocaml/src/lower.rs:1032`）は名前解決用の `ModuleInterface` を得るために `stdlib::with_library` を呼び出し、`Stdlib`（`649` 行）、`CamlinternalFormatBasics`（`749` 行）、`Format`（`62` 行）および入力が参照する全依存標準ライブラリを毎回 `libpeghs` でフルパースし、`read_cst_json` でデコードしている。さらに `stdlib::load`（`languages/ocaml/src/stdlib.rs:316-334`）は未読込モジュール `pending` が `2` 件以上あると、`pending` の件数分の `256 MiB` スタックのスレッドを一斉に `spawn_scoped` するため、外部 `4` 並列や `cargo test` のマルチスレッド実行と重なると `libpeghs` 競合とメモリ圧迫（`1` プロセスあたり約 `600`–`800` MB）を引き起こす。

### 2. `obj.ml` と `weak.ml` のシンボル重複（2 件）

`obj.ml` は `conflicting function definition 'Obj__Ephemeron__create'`、`weak.ml` は `conflicting function definition 'Weak__create'` でリンクエラーとなる。`languages/ocaml/lib/stdlib/obj.ml:103-107` および `languages/ocaml/lib/stdlib/weak.ml:20-30` では、いずれも `external create` を宣言した直後に `let create l = ... create l` で同名のラッパー関数を定義し、旧定義をシャドウイングしている。

しかし、`LowerCtx::register_items`（`languages/ocaml/src/lower.rs:1734-1786`）は `LetBindings` だけを重複管理テーブル `defs`（`self.shadow`）へ登録しており、`PrimitiveDecl`（`1739-1744` 行）を `defs` に含めない。その結果、`lower_extern`（`languages/ocaml/src/lower.rs:2202`）と `lib_contexts`（`languages/ocaml/src/lower.rs:414`）が `self.def_sym` ではなく `self.top_sym(&name)` を使うため、`external create` と `let create` が同じシンボル名で重複出力される。

### 3. `bool.ml` の `false` / `true` パターン未解決

`bool.ml:27:25: unresolved name \`false\`` は、`let to_float = function false -> 0. | true -> 1.`（`languages/ocaml/lib/stdlib/bool.ml:27`）のパターンで発生する。`bool.ml:16` には `type t = bool = false | true` があるものの、`is_predefined_ctor`（`languages/ocaml/src/lower.rs:5301-5306`）が `"true"` と `"false"` を構築子登録から除外している。

式側の `lower_simple_atom_body`（`languages/ocaml/src/lower.rs:4611-4616`）は `ConstrLongident` に対して `full == "true"` と `full == "false"` を `bool_lit` へ特別変換する。しかし、パターン側の `lower_simple_pattern`（`languages/ocaml/src/lower.rs:5064-5079`）は `short == "None"` しか特別扱いしておらず、`false` と `true` が `self.resolve_ctor(cl)` へ渡って未解決エラーとなる。なお、`languages/common/src/ast_kit.rs:325` は `Pat::Bool(b)` をすでにサポートしている。

### 4. `arg.ml` と `printexc.ml` の `open Printf` 未解決

`arg.ml:88:9: unresolved name \`bprintf\`` および `printexc.ml:27:5: unresolved name \`sprintf\`` は、いずれも先頭で `open Printf`（`arg.ml:61`、`printexc.ml:16`）を行ったうえで非修飾の `bprintf`、`eprintf`、`printf`、`fprintf`（`arg.ml:401`）、`sprintf` を呼び出している箇所で発生する。

このエラーは二重の欠落に起因する。第一に、`open_module`（`languages/ocaml/src/lower.rs:2419`）と `enter_local_open`（`languages/ocaml/src/lower.rs:3969`）は `EMBEDDED` に含まれない標準モジュール（`Printf` 等）を `is_stdlib_module` でスキップして `self.opens` に積まないため、`open Printf` の履歴が残らない。第二に、`builtin_path`（`languages/ocaml/src/lower.rs:2538-2569`）が `Format` の `open` のみを特別扱いしており、`lower_builtin_call`（`languages/ocaml/src/lower.rs:3493-3555`）にも `Printf.bprintf` と `Printf.fprintf` の腕が存在しない。

### 5. `type.ml` の第一級モジュールと `[%extension_constructor ...]`

`type.ml:40:11: unresolved name \`A.Id\`` は `languages/ocaml/lib/stdlib/type.ml:31-41` の `Id` モジュールで発生する。`make`（31–32 行）は `(module struct type t = a type _ id += Id : t id end)` を返し、`uid`（34–35 行）は `((module A) : a t)` を受け取って `Obj.Extension_constructor.id [%extension_constructor A.Id]` を呼び、`provably_equal`（37–40 行）は `match A.Id with B.Id -> Some Equal | _ -> None` を実行する。

構文規則 `languages/ocaml/grammar/OCaml.hpeg` は `SimpleAtom` の `(module ModuleExpr)`（453 行）、`SimplePattern` の `(module ModuleName ...)`（585 行）、および `Extension`（757 行）をすでにパースする。しかし、`lower_simple_atom_body` には `ModuleExpr` と `Extension` の処理が無く、`unit()` へフォールスルーする。また、`lower_simple_pattern` にも `ModuleName` の処理が無いため `Pat::Wild` となり、`param_name`（`languages/ocaml/src/lower.rs:5330-5355`）は `((module A) : a t)` から誤って型変数 `a`（`LidTok`）を拾ってしまう。

## 実装すること

### 1. 標準ライブラリの事前解析キャッシュと `stdlib::load` 並列度制限

ビルド済みまたは事前生成した標準ライブラリキャッシュを導入し、`compile_source_text` での毎プロセス `libpeghs` フルパースを廃止する。具体的には、`languages/ocaml/src/stdlib.rs` の `EMBEDDED` 全 `61` モジュールについて、外部依存ゼロの軽量バイナリ形式で `ModuleInterface` と `ExternInfo` の事前解析テーブル（およびオンデマンドで `CstNode` を構築またはキャッシュする仕組み）を用意し、名前解決段階の `stdlib` パース時間をゼロにする。

あわせて、`stdlib::load`（`languages/ocaml/src/stdlib.rs:322-332`）が `pending` ごとに無制限に `256 MiB` スタックのスレッドを立てる実装を改め、同時実行ワーカー数の上限を `4`（`pending.len().min(4)`）に制限する。これにより、外部並列実行時および `cargo test --manifest-path languages/ocaml/Cargo.toml --all-targets` 実行時のスレッド爆発とメモリ圧迫を防ぐ。

### 2. `PrimitiveDecl` のシャドウイング統合

`LowerCtx::register_items`（`languages/ocaml/src/lower.rs:1739-1744`）で `PrimitiveDecl` を `defs` へ登録し、`LetBindings` と共通の `self.shadow` テーブルで連番シンボル（`__shadowed0` 等）を割り当てる。対応する `lower_extern`（`2202` 行）、`lib_contexts`（`414` 行）、および `own_externs` 登録では `top_sym` ではなく `def_sym(&name, at)` を用いる。これにより、`obj.ml` と `weak.ml` のように `external create` を直後の `let create` が上書きする場合でも、両者が異なるシンボルを持ち、かつ `let create` 本体内から直前の `external create` を正しく呼び出せる。

### 3. `bool` コンストラクタのパターンと修飾参照

`lower_simple_pattern`（`languages/ocaml/src/lower.rs:5064-5079`）の `ConstrLongident` 分岐で、`short == "true"` に対して `Ok(Pat::Bool(true))`、`short == "false"` に対して `Ok(Pat::Bool(false))` を返す。あわせて `lower_simple_atom_body`（`4611-4616` 行）の式側も `short_ctor_name(&full)` で `"true"` と `"false"` を判定し、`Bool.true` や `Stdlib.false` のような修飾参照でも同様に `bool_lit` へ下ろす。

### 4. `open Printf` と `Printf.bprintf` / `Printf.fprintf`

`open_module`（`languages/ocaml/src/lower.rs:2419`）と `enter_local_open`（`3969` 行）において、`is_stdlib_module` に該当する未埋め込みモジュールも `self.opens.push(ModulePath(path.to_vec()))` で開いた履歴へ記録する。さらに `builtin_path`（`2538-2569` 行）は `self.opens.iter().rev()` を走査し、`Format` と `Printf` のうちより新しく開かれたモジュールに応じて非修飾のフォーマット関数（`Printf` 側は `fprintf`、`printf`、`eprintf`、`sprintf`、`bprintf`、`ksprintf`、`kbprintf`、`ifprintf`、`ibprintf`、`ikfprintf`）を修飾付きへ展開する。

`lower_builtin_call`（`3493-3555` 行）には `"Printf.fprintf"`（`Stdlib.output_string oc s` へ展開）、`"Printf.bprintf"`（`Buffer.add_string buf s` へ展開）、`"Printf.ksprintf"`（`Format.ksprintf` 腕へ統合）、および `"Printf.ifprintf" | "Printf.ibprintf" | "Printf.ikfprintf"`（`unit()` へ展開）を追加する。また、`module_roots`（`234-247` 行）は `Printf` または `bprintf` を含む入力に対して `"Buffer"` を依存ルートへ追加し、`Buffer.add_string` の解決を保証する。

### 5. 第一級モジュール値・パターン・`[%extension_constructor ...]`

第一級モジュールで生成される拡張コンストラクタを扱うため、`LowerCtx` に `local_mod_vars: BTreeMap<String, String>`（モジュール変数名から実行時 `int` ID 変数名への写像）を追加する。`(module struct ... end)`（`SimpleAtom` の `ModuleExpr`）は呼び出しごとに一意の整数 ID を採番する式へ下ろし、`((module A) : a t)`（`SimplePattern` の `ModuleName`）は `Pat::Var("A")` として束縛し、関数引数（`bind_fun_params` で `param_name` が型変数 `a` を拾わないよう `Pat::Var(v)` を優先）・`let` 束縛・`match` 腕の環境で `local_mod_vars` に登録する。

`[%extension_constructor A.Id]`（`Extension` で `AttrId == "extension_constructor"`）は、`A` が `local_mod_vars` にあれば 2 要素タプル `("_Tuple2", TAG_TUPLE2, [str_lit("Id"), var(&mod_var)])`、静的コンストラクタであれば `[str_lit(sym), int(tag)]` へ下ろす。`A.Id`（式）は `local_mod_vars` 参照時に `var(&mod_var)` を返し、`B.Id`（パターン）は `lower_match_cases` で `Pat::Wild` へ置換したうえでスクルティニ変数との等価判定 `prim(PrimOp::Eq, [var(&scrut), var(&mod_var)])` をガード式へ自動合成する。

## 実装しないこと

- 第一級モジュールに対する汎用的な値・関数テーブルの動的ディスパッチ（`type.ml` 以外の任意の第一級モジュール関数呼び出しは対象外）。
- 動的書式文字列（実行時に組み立てられる `format4` 文字列）のサポート。
- `Obj.Extension_constructor` が呼ぶ未実装プリミティブ（`%obj_field` 等）自体の `externs.rs` 実装。これらは `ADR 0107` の遅延エラースタブで `--emit obj` を通過し、実行時呼び出しのみトラップする。
- `ppx` 一般のマクロ展開（`Extension` のうち `extension_constructor` のみを特別扱いし、`let%ext` や `[%%ext ...]` 等の既存拒否境界は維持する）。

## 型とデータ構造

`LowerCtx`（`languages/ocaml/src/lower.rs:1573-1608`）に第一級モジュール変数マップを追加し、`register_items` の重複定義収集（`defs`）へ `PrimitiveDecl` を含める。

```rust
// languages/ocaml/src/lower.rs
struct LowerCtx {
    // ... 既存フィールド ...
    /// 第一級モジュール束縛 `(module A)` のモジュール名 -> 実行時 ID 変数名
    local_mod_vars: BTreeMap<String, String>,
}
```

標準ライブラリの事前解析キャッシュは、外部依存ゼロで読込可能な静的データとして `stdlib.rs` に保持し、オンデマンド読込時のスレッド数上限を定める。

```rust
// languages/ocaml/src/stdlib.rs
const MAX_LOAD_WORKERS: usize = 4;

pub(crate) struct CachedStdlibMeta {
    pub(crate) interfaces: &'static [u8], // ModuleInterface + ExternInfo の事前符号化列
}
```

## 不変条件

- `I1`: 同一モジュール内で `external f` の後に `let f` でシャドウイングしてもシンボル名が衝突せず、`let f` 内から直前の `external f` を呼び出せる。
- `I2`: パターン位置に置かれた `true` と `false`（修飾付き `Bool.true` / `Stdlib.false` を含む）は `unresolved name` にならず、真偽値分岐として正しく一致する。
- `I3`: `open Printf` または `let open Printf in` / `Printf.(...)` のスコープ内で非修飾の `sprintf`、`bprintf`、`fprintf`、`printf`、`eprintf` を呼んだとき、最新の `open` に従って `Printf` の組込関数へ解決される。
- `I4`: `(module struct ... end)` による第一級モジュール生成、`((module A) : a t)` による束縛、`[%extension_constructor A.Id]`、および `match A.Id with B.Id -> ...` がコンパイルを通過し、同一の第一級モジュール値同士でのみ等価分岐へ進む。
- `I5`: `stdlib::load` が同時に起動するワーカースレッド数は `MAX_LOAD_WORKERS`（`4`）を超えず、標準ライブラリ単体コンパイル時に `ModuleInterface` 解決のためのフルパースを繰り返さない。
- `I6`: `languages/ocaml/lib/stdlib/*.ml` 全 `60` ファイルが `--emit obj` でエラーおよびタイムアウトなく通過し、既存の言語テスト（`adr0051`〜`adr0107`・`e2e`）の振る舞いを壊さない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `external f : int -> int = "%succint"` の後に `let f x = f x + 1` を定義し `f 1` を実行 | 衝突せず `3` を出力する | `I1` |
| `let to_float = function false -> 0. \| true -> 1.`（`bool.ml` 形式）を実行 | `false` で `0`、`true` で `1` を返す | `I2` |
| `open Printf` 後に `bprintf`・`sprintf`・`fprintf` を実行、`open Format` の後順序も切り替え | 各 `open` に応じた出力と `Buffer` 追記を行う | `I3` |
| `type.ml` 相当の `make ()`・`provably_equal a a`・`provably_equal a b` を実行 | `a == a` で `Some`、`a != b` で `None` を返す | `I4` |
| 依存標準ライブラリが `5` 件以上の入力をコンパイル | 起動ワーカーが `4` 以下に制限される | `I5` |
| `languages/ocaml/lib/stdlib/*.ml` 全 `60` ファイルを `max_workers=4`・`timeout=60` で `--emit obj` | `60/60` が通過する | `I6` |

## 受けいれ条件

- `A1`: `./languages/ocaml/target/release/mimoid-ocaml` を用いて `languages/ocaml/lib/stdlib/*.ml` 全 `60` ファイルを `ThreadPoolExecutor(max_workers=4)`・`timeout=60` で `--emit obj` コンパイルし、`60/60` が通過する。
- `A2`: `cargo test --manifest-path languages/ocaml/Cargo.toml --all-targets` が既存の `103` テストおよび新規追加の `adr0114_*` テストを含め、タイムアウトや失敗なく全件通過する。
- `A3`: `cargo clippy --manifest-path languages/ocaml/Cargo.toml --all-targets -- -D warnings` が警告ゼロで通過する。

## テスト設計

`languages/ocaml/tests/adr0114.rs` を新設し、既存のテストハーネス（`compile_program` および `assert_e2e_wasm_and_native`）を用いて Wasm とネイティブの両バックエンドで検証する。

- `adr0114_i1_external_shadowed_by_let_compiles_and_calls_prev`: `external` を後続の `let` でシャドウイングしたとき、`let` 内部から直前の `external` が呼ばれ、シンボル衝突しないことを確かめる。
- `adr0114_i2_bool_ctor_patterns_match_true_and_false`: `function false -> ... | true -> ...` および `Stdlib.false` / `Bool.true` パターンが正しく分岐することを確かめる。
- `adr0114_i3_open_printf_resolves_bprintf_sprintf_fprintf`: `open Printf` スコープでの `bprintf`（`Buffer` への追記）、`sprintf`、`fprintf`、および `open Format` との後勝ちシャドウイングを確かめる。
- `adr0114_i4_first_class_module_and_extension_constructor`: `Type.Id.make ()` 相当の第一級モジュール生成、`[%extension_constructor A.Id]` のコンパイル、および `provably_equal a a` と `provably_equal a b` の分岐を確かめる。
- `adr0114_a1_all_sixty_stdlib_files_compile_to_obj`: `languages/ocaml/lib/stdlib/*.ml` 全 `60` ファイルがエラーなくコンパイルできることを検証する（またはビルド済み `mimoid-ocaml` による `60/60` 検証スクリプトの再現手順を `A1` として確認する）。

## トレードオフ

標準ライブラリの事前解析キャッシュをリポジトリ内の生成データとして保持する方式は、標準ライブラリ更新時（`fetch-lang-libs.sh` による OCaml 版更新時）にキャッシュ再生成が必要になるという保守コストを伴う。しかし、毎回のコンパイルで `Stdlib` や `CamlinternalFormatBasics` を `libpeghs` で再パースする `35`–`60` 秒の固定コストを取り除けるため、単体 `--emit obj` の `60` 秒タイムアウト解消と `cargo test` 全件の高速化を同時に達成できる。代替案として `build.rs` での動的ビルド時生成も考えられるが、`languages/ocaml/build.rs` が `libpeghs` 実行や `mimoid-lang-common` に依存することになりクロスコンパイルやビルド時間が悪化するため採らない。

また、第一級モジュールの表現を汎用レコード化せず拡張コンストラクタ ID 中心の軽量表現に留める設計は、任意の関数を含む第一級モジュール（ファンクタ引数代替等）にはそのまま拡張できない制約がある。それでも `type.ml` が要求する型識別子と拡張コンストラクタ比較の意味論を最小の実装変更で正確に満たせるため、将来の汎用化は別 ADR に分離する。

## 参考文献

- [6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md)
- [ADR 0064: OCaml の標準のライブラリを OCaml のソースから下ろし、`external` を mimoid の組み込みの演算に置き換え、局所の `open` を下ろす](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [ADR 0107: OCaml の `PrimitiveDecl` と Koka の `ExternDecl` の組込マップおよび安全スタブによる遅延エラー下ろし](0107-ocaml-koka-external-decl-lowering.md)
- `languages/ocaml/src/lower.rs`、`languages/ocaml/src/stdlib.rs`、`languages/ocaml/grammar/OCaml.hpeg`
- `languages/ocaml/lib/stdlib/{arg,bool,obj,printexc,type,weak}.ml`
