# ADR 0074: Koka の型エイリアス（`alias`）の展開

Status: accepted

## 文脈

Koka のプログラムでは、長い関数型やコンテナ型、効果行に短い名前を付けるため、`alias` 宣言が多用される。
しかし mimoid の Koka フロントエンドは、型の検査（[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md)）において `alias` を記録せず展開もしないため、同義の型と展開後の型が単一化できず、既存の Koka ライブラリで型エラーになる。

たとえば `Eric-Song-Nop/kokaine` では、`html.kk`（37 行）が `pub alias callback = (ev : event) -> callback-effect ()` を定義し、`reactive/integration/event.kk`（25 行と 62 行）が `pub alias host-callback<e,a> = (value : a) -> <signal-read,signal-write,ui,pure|e> ()` を引数に取る `capture-event` を公開している。
`dom.kk`（847 行）で `capture-event(action)` を呼ぶと、引数の型 `callback` と仮引数の型 `host-callback<e, a>` が展開されないまま比較され、``no overload of `capture-event` for `(callback) -> _` `` でコンパイルが止まる。

同様に、`koka-community/reactives`（`reactives/reactives.kk` 281 行と 399 行）では、`alias subscriptions = list<(int, list<subscriptionx>)>` が展開されないため、要素 `f'` の型が `subscriptionx` と決まらず `f'.cancel` が ``ambiguous name `cancel` `` になる。
`syaiful6/yaml.kk`（`yaml/basic.kk` 41 行と 82 行）では、`pub alias anchor-map = list<(string, yaml-value)>` が展開されず、`doc.anchor-map.show()` が ``no overload of `show` for `(anchor-map) -> _` `` で落ちる。
標準のライブラリでも、`std/core/exn.kk`（63 行）の `pub alias error<a> = result<a,exception>` や `std/core/hnd.kk`（138 行）の `pub alias ev-index = ssize_t`、`std/time/utc.kk`（308 行）の `pub alias utc-timestamp = timestamp`（`std/time/timestamp.kk` 25 行の `timespan = ddouble` を含む）が `alias` で定義されている。

この ADR では、`alias` 宣言をモジュールの境界面の表と型検査器へ登録し、単一化と型の照合の前に別名を展開する仕組みを定める。

## 調査した事項

`tett23/mimoid`（`1a4fc78`）の Koka フロントエンドを調べた。
構文規則 `languages/koka/grammar/Koka.hpeg`（151-152 行）は、すでに `AliasDecl <- Visibility? Kw<'alias'> TypeId TypeKindParams(n)? SC<Eq>(n) PType(n)` を受理する。
下ろし `languages/koka/src/lower.rs`（849 行）は、`AliasDecl` をコードを出さない宣言として読み飛ばす。

一方、`languages/koka/src/typeck.rs` は `AliasDecl` をまったく解釈していない。
`top_fns`（119-193 行）と `type_names`（845-855 行）は関数、値、`extern`、アクセサと構築子だけを集め、`AliasDecl` の公開情報を `NameEnv` へ書き出さない。
また `read_type`（459-555 行）は、型変数（`is_type_var` が真の 1 文字小文字と数字）以外の型識別子 `TId` をそのまま `Ty::Con` として返すため、`callback`、`anchor-map`、`subscriptions` はそれぞれ別々の名目上の型として扱われ、対応する実体と単一化されない。

koka-lang/koka（`6ae3355`）の型システムでは、`Type.hs`（562 行）の `expandSyn` が型シノニムを展開したうえで単一化と型判定を行う。
別名の右辺が別の別名（たとえば `utc-timestamp = timestamp` や `callback` 内の `callback-effect`）や型引数（`host-callback<e, a>`）を参照する入れ子もあるため、公開範囲と型引数の代入を守りながら推移的に展開する必要がある。

## 実装すること

### 別名の収集と `NameEnv` への書き出し

`AliasDecl` を解析し、可視性（`pub` または `public` なら公開、それ以外はモジュール内限定）、別名の名前（`TypeId`）、型引数名の並び（`TypeKindParams` 内の `TBinders`）、および右辺の型（`PType`）を取り出す。
`type_names`（`collect_interface` の第 1 段階）は、公開の型エイリアスを `%alias:<名前>` の隠し名前として `NameEnv` へ書き出す。
非公開の型エイリアスは `NameEnv` の公開項目とせず、そのモジュール自身の検査だけで使う。

### 別名の解決と展開

型検査器は、現在のモジュール内のすべての `AliasDecl` に加えて、読み込んだモジュールと `pub import` で再公開されたモジュールの `%alias:` 項目から別名表を引く。
名前の解決順は、修飾付きの名前 `m/t` なら [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) のモジュール修飾順に従い、修飾無しの名前なら現在のモジュールを先に探し、無ければ `import` したモジュールの公開別名から探す。

別名展開は型項を再帰的に辿り、先頭の `Ty::Con` が別名に一致して必要な型引数以上の実引数を持っていれば、型引数名へ実引数を代入した右辺の型に置き換え、余った実引数はそのまま適用する。
`utc-timestamp` が `timestamp` を参照し `timestamp` が `timespan` を参照するような入れ子に対処するため、置き換え後の型に対しても上限 32 段まで再帰展開する。
循環する型エイリアスが上限を超えた場合は無限再帰を防ぎ、検査エラー ``cyclic type alias `<名前>` `` として止める。
第 1 段階の `collect_interface` では他モジュールの別名がまだ揃っていないため、他モジュール由来の別名展開は第 2 段階の型検査器が定義の型と式内の型注釈を取り込むときに行う。

### 効果行と結果型の扱い

`pub alias callback-effect = <...>` のような効果行の別名は、`read_type` の既存方針（`TEffect` は `Ty::Undetermined`）に従い、効果の単一化対象にはせず、関数型 `(args) -> eff res` の `TResult` が持つ最後の型原子（`res`）が正しく取り出されるように保つ。

## 実装しないこと

- 自己再帰するデータ型ではない、無限に展開される循環型エイリアスの許可。循環した場合はエラーにして止める。
- 効果行の型検査および効果多相の制約解決（[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md) のスコープ外のまま維持する）。
- カインド注釈 `::` による高階カインドの検査。型引数の数に応じて代入するだけにとどめる。

## 不変条件

- `I1`: 同じモジュールで定義した `alias` とその右辺の型は等価として単一化され、多重定義と暗黙の引数の選択に展開後の型が使われる。
- `I2`: `pub alias` は `import` 先および `pub import` による再公開を経由して他モジュールから参照でき、展開される。
- `I3`: 非公開の `alias` は、そのモジュール外からは見えない。
- `I4`: 型引数を取る `alias` と他の `alias` を参照する入れ子の `alias` は、型引数を代入して推移的に展開される。
- `I5`: 循環する `alias` 定義に到達した場合は無限ループせず、`cyclic type alias` のコンパイルエラーになる。
- `I6`: 既存のテストはプログラムを変えずにすべて通る。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `alias my-list = list<int>` と `fun len(xs : my-list) : int { xs.length }` で `len([1, 2, 3])` を出力 | `3` | `I1` |
| モジュール `a` の `pub alias box<a> = (int, a)` を `main` が `import` し、`fun first(p : box<string>) : int { p.fst }` で `first((7, "ok"))` を出力 | `7` | `I2`, `I4` |
| モジュール `a` の非公開 `alias hidden = int` を `import` した `main` が `fun f(x : hidden) : int { x + 1 }` で `f(1)` を呼ぶ | `hidden` は展開されず、加算等の型検査エラーになる | `I3` |
| `alias inner<a> = list<a>` と `alias outer<a> = inner<(string, a)>` に対し、`fun head-key(xs : outer<int>) : string` で `head-key([("k", 1)])` を出力 | `k` | `I4` |
| `alias loop-a = loop-b` と `alias loop-b = loop-a` を定義し `fun f(x : loop-a) : int { 1 }` | `cyclic type alias` エラー | `I5` |

## 受けいれ条件

- `A1`: 境界の表の各行に対するテストがすべて通る。
- `A2`: 既存の `languages/koka` 全テストと Clippy（`-D warnings`）がエラーなく通る。
- `A3`: `Eric-Song-Nop/kokaine`、`koka-community/reactives`、`syaiful6/yaml.kk` を再実行し、いずれも型エイリアス未展開によるエラーが解消されていることを確かめる。

## テスト設計

`languages/koka/tests/adr0074.rs` に、境界の表の各行に対応するテスト `adr0074_i1_...` から `adr0074_i5_...` を先に書き、失敗することを確かめてから実装する。
値を出力するテストは `assert_e2e_wasm_and_native` を使ってネイティブと Wasm の両方で検証する。
`A3` は 10 ライブラリの再実行で確かめる。

## トレードオフ

別名展開を第 1 段階（`collect_interface`）ではなく第 2 段階（`Checker`）で行う設計にすると、`NameEnv` に保存される未展開型のシンボルは少し長くなるが、ファイルの入力順序や相互依存する別名宣言に依存せず確実にすべての別名を展開できる。
逆に第 1 段階で部分展開しようとすると、まだ解析されていないファイルの `pub alias` を解決できず、入力順によって結果が変わる欠点が出る。
[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の「順序不変性（`I4`）」を守るため、第 2 段階で一括展開するほうが素直である。

別名解決にモジュール修飾を許可する点は Koka 本体の仕様に沿う。
Koka では型名と関数名が同じ名前空間規約に従うため、既存の `resolve_qualified` と揃えることで追加の特殊規則を減らせる。

## 参考文献

- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md)
- koka-lang/koka `6ae3355` の `src/Type/Type.hs` 562 行、`lib/std/core/exn.kk` 63 行、`lib/std/core/hnd.kk` 138 行、`lib/std/time/timestamp.kk` 25 行、`lib/std/time/utc.kk` 308 行
- 調べた版: tett23/mimoid `1a4fc78` の `languages/koka/grammar/Koka.hpeg` 151-152 行、`languages/koka/src/lower.rs` 224 行と 849 行、`languages/koka/src/typeck.rs` 119-193 行、459-555 行、845-855 行
- 調べたライブラリ: `Eric-Song-Nop/kokaine`（`html.kk:37`, `event.kk:25,62`, `dom.kk:847`）、`koka-community/reactives`（`reactives.kk:281,399`）、`syaiful6/yaml.kk`（`yaml/basic.kk:41,82`）
