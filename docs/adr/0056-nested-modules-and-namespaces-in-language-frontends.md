# ADR 0056: OCaml、F#、Idris 2、Scala 3 のフロントエンドで、入れ子のモジュールと名前空間を下ろす

Status: superseded [{"part":"入れ子のモジュールの名前の決まりを、型のフィールドにも当てはめること","by":["docs/adr/0287-use-ocaml-records-from-other-files.md"],"kind":"supplement"},{"part":"名前を探す順のうち、F# について。書いた位置を見る","by":["docs/adr/0325-run-fsharp-top-level-expressions-in-order.md"],"kind":"replace"}]

## 文脈

[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) は、記号をモジュールの完全な名前で修飾し、名前を全ての入力ファイルの公開の名前の表から解決する。
ただし、入れ子のモジュール（OCaml の `module M = struct ... end`、F# の `namespace` と入れ子の `module`、Idris 2 の `namespace`）の下ろしは足さず、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のエラーのまま残した。
[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) は、入れ子のモジュールを下ろすようになったときは、外のモジュールの完全な名前に入れ子の名前を足すとだけ決めている。

選んだ 60 個のライブラリでは、入れ子のモジュールと名前空間が、F# の 9 割、OCaml の 3 割、Idris 2 の 2 割のファイルで最初のエラーになる（調査した事項）。
F# のファイルの 7 割は `namespace` で始まるので、この ADR が無ければ F# のライブラリはどれも通らない。

この ADR は、OCaml、F#、Idris 2、Scala 3 のフロントエンドに、入れ子のモジュールと名前空間の下ろしと、その中の名前の解決を足す。

## 調査した事項

[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) を実装したコンパイラ（`impl/adr-0052` のブランチの `04c8b56`、PR 53 でマージ）で、選んだライブラリの各ファイルを一つずつコンパイルし、最初のエラーを数えた。
一つずつコンパイルするので、ほかのファイルへの参照は `unknown module` か `unresolved name` になる。
数は、最初のエラーがその規則だったファイルの数と、そのファイルを含むライブラリの数（10 個のうち）である。

| 言語 | ファイル | 入れ子のモジュールと名前空間に当たる最初のエラー | ほかの主な最初のエラー |
| --- | --- | --- | --- |
| OCaml | 1,141 | `ModuleBinding` 186（10）、`IncludeStmt` 172（9）、`RecModuleBindings` 1（1） | `unknown module` 455（10）、`unresolved name` 120（10）、通った 163 |
| F# | 1,334 | `Namespace` 1,206（10）、`ModuleDeclsAt` 4（3）、`ModuleDefn` 2（2） | `unknown module` 59（4）、`unresolved name` 32（6）、通った 0 |
| Idris 2 | 371 | `NamespaceDecl` 88（5） | `ImplDecl` 84（10）、`RecordDecl` 70（8）、通った 18 |
| Scala 3 | 3,206 | `ObjectDef`（`object` の中の `object`）40（9）、`Packaging`（`package a { ... }`）27（2） | `unknown module` 1,988（10）、`ClassDef` 727（10）、通った 202 |

ソースの最上位の構造を grep で数えた（行頭で始まるものだけ）。

| 言語 | 形 | ファイル |
| --- | --- | --- |
| OCaml | `module M = struct` | 387 |
| OCaml | `module M : S = struct` | 5 |
| OCaml | `module M = F(...)`（ファンクターの適用） | 52 |
| OCaml | `module type` | 333 |
| OCaml | `include` | 347 |
| OCaml | `module rec` | 4 |
| F# | `namespace` | 919 |
| F# | 字下げした入れ子の `module M =` | 48 |
| Idris 2 | `namespace` | 114 |

OCaml の `unknown module` の多くは、dune のライブラリが既定でモジュールをライブラリの名前で包む（`Dream_pure.Message`）ことによる。
167 個の `library` の節のうち、`(wrapped false)` を指定したものは 11 個である。
これはファイルの外の情報なので、この ADR では扱わない。

## 実装すること

### 入れ子のモジュールの完全な名前

入れ子のモジュールの完全な名前は、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) のとおり、外のモジュールの完全な名前に入れ子の名前を足したものにする。
入れ子の中の定義の記号、構築子のタグ、公開の名前の表は、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の決まりを入れ子のモジュールの完全な名前に当てはめて作る。
公開の名前の表は、入れ子のモジュールを一つのモジュールとして持つ。

| 言語 | 下ろす形 | 完全な名前 |
| --- | --- | --- |
| OCaml | `module M = struct ... end`、`module M : S = struct ... end`、入れ子の中の同じ形 | 外のモジュールに `M` を足す |
| F# | `namespace A.B`（一つのファイルに複数あってよい）、`namespace rec A.B`、`namespace global` | `A.B`。`global` は空の名前 |
| F# | `namespace` と `module` の中の `module M =` | 外に `M` を足す |
| F# | `namespace` も `module` の見出しも無いファイル | ファイル名の語幹の先頭を大文字にしたもの（F# の暗黙のモジュール） |
| Idris 2 | `namespace N` | 外のモジュールに `N` を足す |
| Scala 3 | `object` の中の `object O` | 外に `O` を足す |
| Scala 3 | `package a { ... }` | 外のパッケージに `a` を足す |

OCaml の `module M : S = struct ... end` のシグネチャ `S` は、公開の範囲を狭めるのに使わない。
入れ子の中の全ての定義を公開とする。
F# の `private` と Idris 2 の `export` の無い定義は、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) と同じく非公開とする。

### 入れ子の中の名前の解決

[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の解決の順の「同じモジュールの定義」の段を、内側のモジュールから外側のモジュールへ順に探す段に置き換える。
内側で見つかった名前は外側の同じ名前を隠す。
入れ子の中の `open` と `import` は、その入れ子の終わりまで効く。

修飾した参照 `N.f` の `N` は、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の順の前に、今いるモジュールから外側へ順に、入れ子のモジュール `N` を探す。
たとえば、OCaml の `module A = struct module B = struct let f x = x end let g = B.f end` の `B.f` は `A.B.f` に解決する。

Idris 2 では、同じファイルの `namespace` の中の名前を、修飾せずに使える。
今の下ろしは型で選べないので、同じファイルの二つの `namespace` が同じ名前を定義し、修飾せずに使うと、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の `ambiguous name` のエラーにする。

F# の `[<AutoOpen>]` を付けた `module` は、その外の `namespace` か `module` を `open` したときに、一緒に `open` する。
同じ `namespace` のほかのファイルからは、`open` せずに使える。

### OCaml の `include`

`include M` の `M` が入力か入れ子のモジュールなら、`M` の公開の名前を、今のモジュールの公開の名前として持ち込む。
持ち込んだ名前の記号は `M` の記号のままにし、コードを複製しない。
`include struct ... end` は、中の定義を今のモジュールに直接書いたものとして下ろす。
`M` が [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の標準のライブラリのモジュールなら読み飛ばし、入力にも標準のライブラリにも無ければ `unknown module` のエラーにする。

## 実装しないこと

- OCaml のファンクターの定義と適用（`module M = F(X)`、`functor`）、`module rec`、第一級のモジュール。[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のエラーのまま残す。
- OCaml のシグネチャによる公開の範囲の制限と、`.mli` ファイル。
- F# の `[<RequireQualifiedAccess>]` による修飾の強制。修飾しない参照も受け付ける。
- dune のライブラリの名前でモジュールを包むこと。
- Koka。Koka に入れ子のモジュールは無い。
- Haskell。[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) と同じ理由で対象にしない。
- 入れ子の中の、ほかの下ろせない宣言（Scala 3 の `class`、Idris 2 の `implementation` など）。[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のエラーのまま残す。

## 型とデータ構造

`languages/common` の `ModuleInterface`（`names.rs`）は、すでに一つのファイルが定義する複数のモジュールを `modules` に持てる。
入れ子のモジュールは、この `modules` に、完全な名前で一つずつ入れる。
モジュールごとの名前の列に、`include` と `[<AutoOpen>]` の情報を足すため、組を構造体に置き換える。

```rust
pub struct ModuleInterface {
    pub input_index: usize,
    pub modules: Vec<ModuleEntry>,
}

pub struct ModuleEntry {
    pub path: ModulePath,
    pub names: Vec<ExportedName>,
    /// OCaml の `include` で、公開の名前を持ち込むモジュール。
    pub includes: Vec<ModulePath>,
    /// F# の `[<AutoOpen>]`。外を `open` したときに一緒に `open` する。
    pub auto_open: bool,
}
```

`NameEnv` の `modules` は、`ModulePath` から `ModuleEntry` への表にする。
`include` で持ち込んだ名前は、`NameEnv` を作るときに、持ち込んだ側の名前の列に、元の記号のまま加える。

## 不変条件

- `I1`: 入れ子のモジュールの中の定義は、外のモジュールの完全な名前に入れ子の名前を足した名前で修飾した記号になる。
- `I2`: 入れ子の中の修飾しない参照は、内側のモジュールから外側のモジュールへ順に探し、内側の名前が外側の名前を隠す。
- `I3`: 修飾した参照 `N.f` は、今いるモジュールから外側へ順に入れ子のモジュール `N` を探し、見つからなければ [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の順で探す。
- `I4`: 入れ子の中の `open` と `import` の効き目は、その入れ子の終わりで切れる。
- `I5`: OCaml の `include M` の後は、`M` の公開の名前を今のモジュールの名前として、修飾しても修飾しなくても使え、記号は `M` のものになる。
- `I6`: F# の `[<AutoOpen>]` の `module` の名前は、外を `open` すると修飾せずに使える。
- `I7`: 解決の結果は、入口でない入力のファイルの順に依らない。
- `I8`: 既存の E2E のテストのプログラムは、プログラムを変えずに同じ出力を出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| OCaml の `module A = struct let f x = x + 1 end` と `A.f 41` | `42`、記号は `<モジュール>__A__f` | `I1` |
| OCaml の入れ子の `module A = struct module B = struct let f x = x end let g = B.f end` | `B.f` は `A.B.f` | `I3` |
| 入れ子の `f` と外の `f`、入れ子の中の `f` | 入れ子の `f` | `I2` |
| 入れ子の中の `open M` の後、入れ子の外の `f`（`M` だけが定義する） | `unresolved name` | `I4` |
| OCaml の `include M` の後の `f` と、ほかのファイルからの `Cur.f` | `M.f` の記号 | `I5` |
| OCaml の `module M = F(X)` | [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の `unsupported declaration` | `I1` |
| F# の `namespace A` の中の `module B = let f x = x + 1` と、ほかのファイルの `open A` の後の `B.f 41` | `42` | `I1`、`I3` |
| F# の `namespace` と `module` の見出しの無いファイル `util.fs` の `f` と、ほかのファイルの `Util.f` | 解決する | `I1` |
| F# の `[<AutoOpen>] module X` の `f` と、外の `namespace` を `open` した後の `f` | 解決する | `I6` |
| F# の一つのファイルに二つの `namespace` | 二つのモジュールの表 | `I1` |
| Idris 2 の `namespace N` の `f` と、同じファイルの `f` と `N.f` | どちらも解決する | `I1`、`I2` |
| Idris 2 の同じファイルの二つの `namespace` の同じ名前を修飾せずに使う | `ambiguous name` | `I2` |
| Scala 3 の `object A { object B { def f(x: Int) = x + 1 } }` と `A.B.f(41)` | `42` | `I1` |
| Scala 3 の `package a { object C { def f ... } }` と `a.C.f` | 解決する | `I1` |
| 入口でない二つのファイルの順を入れ替える | 同じ結果 | `I7` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。
- `A3`: 選んだライブラリの検査を回し直し、最初のエラーの数を `docs/research/` の新しい文書に記録する。`Namespace`、`ModuleBinding`、`IncludeStmt`、`NamespaceDecl`、入れ子の `ObjectDef`、`Packaging` が最初のエラーになるファイルが、ファンクターと `module rec` を除いて無くなることを確かめる。

## テスト設計

各言語の `languages/<言語>/tests/` に、境界の表の行ごとに一つのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0056_i1_nested_module_definitions_are_qualified` のように、ADR の番号と不変条件の番号で始める。
出力を確かめる行は、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) のテストと同じく、複数の入力を一つのプログラムとしてコンパイルし、ネイティブと Wasm の両方で動かす。
`A3` は手で動かして確かめる。

## トレードオフ

OCaml のシグネチャで公開の範囲を狭めない選択は、シグネチャが隠した名前を、ほかのモジュールから使えてしまう。
正しい OCaml のプログラムは隠した名前を使わないので、正しいプログラムの結果は変わらない。
代わりに、誤ったプログラムをエラーにできない。
シグネチャを読む作りは、`module type` と `.mli` の解決が要り、この ADR の範囲を大きく広げる。

F# の `[<RequireQualifiedAccess>]` を無視する選択も、同じく正しいプログラムの結果を変えず、誤ったプログラムを受け付ける。

OCaml の `include` で記号を複製しない選択は、`include` した側と元のモジュールで同じ関数を共有する。
OCaml の `include` は元の値をそのまま見せるので、意味は変わらない。

dune の包みを扱わない選択では、OCaml の `unknown module` の多くが残る。
包みを扱うには、ファイルとライブラリの対応を CLI に渡す方法を決める必要があり、別の ADR にする。

## 参考文献

- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0054](0054-ocaml-constructors-from-other-modules-without-qualification.md)
- [選んだライブラリの検査](../research/six-language-popular-library-compilation-trial.md)
- 一つずつのコンパイルの集計: 2026-12-14、`mimoid-<言語> <ファイル> -o <出力> --emit obj --no-opt` を各ファイルに 20 秒の上限で実行した。
