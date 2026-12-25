# ADR 0080: F# の型定義、メンバー、オブジェクト式、コンピュテーション式、.fsi シグネチャおよび構文不足の下ろし

Status: superseded [{"part":"最小の `seq` ビルダー","by":["docs/adr/0319-delay-fsharp-sequences.md"],"kind":"replace"},{"part":"型とメンバーを名前で引く表の鍵に、型引数の数を足すこと","by":["docs/adr/0324-tell-fsharp-types-apart-by-type-parameters.md"],"kind":"supplement"},{"part":"最上位の `do` を入口の始めに実行する部分と、`do` の無い式を誤りにする部分（I6 と、実装しないことの項目）","by":["docs/adr/0325-run-fsharp-top-level-expressions-in-order.md"],"kind":"replace"}]

## 文脈

F# のフロントエンドは、判別共用体、メンバーを持たないレコード、最上位と局所の `let` 関数、および能動パターンを下ろす（[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)、[ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md)、[ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md)）。
しかし、選んだ F# の 6 ライブラリは、クラスや構造体の型定義、メンバー、型拡張、オブジェクト式、コンピュテーション式、列挙型、`[<Literal>]`、`.fsi` シグネチャファイル、最上位の `do`、および [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) の後に残った構文を大量に使う。

[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) では、メンバーに本体を持つ型定義と最上位の `do` を暫定で `unsupported declaration` にした。
また、`FSharp.hpeg` には、6 ライブラリの構文解析で 37 ファイル（タイムアウト 1 件を含む）を止める構文の不足が残っている。
この ADR は、これらの型定義、メンバー、オブジェクト式、コンピュテーション式、`.fsi` シグネチャ、最上位の `do`、および残存する文法ギャップの下ろしを定義する。

## 調査した事項

2026-12-15 に、6 ライブラリの 338 ファイルに対して `mimoid-fsharp --dump-cst` と一括コンパイルを実行し、構文と機能の内訳を調べた。
338 ファイルのうち 301 ファイルは構文解析を通ったが、36 ファイルが構文エラー、1 ファイル（`Suave/Huffman/Table.fs`）が 30 秒超となった。
主な構文の不足と実例の箇所は次のとおりである。

| 構文の不足 | 最初に現れる実例 |
| --- | --- |
| `AutoProperty` 右辺の `let` 束縛を持つブロック | `FsCheck/Internals.DefaultArbs.fs:167-187`（`static member val NormalFloat = let ...`） |
| `inherit Base(...) with` の `with` 句 | `Deedle/FSharp.Data/Net/Http.fs:1122`（`inherit Stream() with`） |
| パターン定数の単項 `+` と `.` 始まり中置演算子 | `Deedle/Common/Ranges.fs:191,194`（`<=.`、`+1`）、`FsCheck/FSharp.Prop.fs:90`（`.&`） |
| `extern` 宣言の戻り値型と名前の間のアクセス修飾子 | `Suave/SocketActivation.fs:20`（`extern int private fcntl(...)`） |
| 型注釈内の null 許容参照型 `'T \| null` | `FSharpPlus/Extensions/Obj.fs:13`（`(source: 'T \| null)`） |
| 型パラメーター上の静的メンバー呼び出しと `?(expr)` | `FSharpPlus/Control/Converter.fs:133`（`'T.TryParse`）、`FSharp.Data/ConversionsGenerator.fs:111`（`?(name)`） |
| 式位置の IL インライン構文 `(# ... #)` | `FSharpPlus.TypeLevel/Internals.fs:5`（`(# "" x: 'U #)`） |
| 括弧内の複数行文字列に続く中置演算子の字下げ | `Suave/Combinators.fs:179-184`（`Encoding.UTF8.GetBytes("...\n..." + ...)`） |

下ろし側の不足について、338 ファイルでの出現数を正規表現で数えた結果は次のとおりである。

| 項目 | 出現数（行またはファイル） | 実例 |
| --- | ---: | --- |
| メンバー定義（`member`、`override`、`abstract`、`static member`） | 9,749 行 | `Suave/Utils/Async.fs`、`Fabulous/Logger.fs` |
| 型拡張（`type T with ...`） | 228 行 | `Suave/Utils/Async.fs:8` |
| オブジェクト式（`{ new ... with ... }`） | 178 箇所 | `FSharpPlus`、`FsCheck`、`Deedle` |
| コンピュテーション式（`async {`、`seq {`、`task {` など） | 488 箇所 | `Suave/Utils/Async.fs:22`、`FSharp.Data/CsvRuntime.fs:85` |
| `.fsi` シグネチャファイル | 15 ファイル | `Suave`（6）、`Deedle`（7）、`ProvidedTypes.fsi`（2） |
| 最上位の `do ()` | あり | `FsCheck/AssemblyInfo.fs:14` |

また、15 個の `.fsi` ファイルのすべてが、同じファイル名語幹の `.fs` 実装ファイルと対になっていることを確かめた。
`Fabulous/Primitives.fs:64` の `| Code.Inline ->` は `[<Literal>]` 定数、`Fabulous/Logger.fs:6` の `LogLevel` は列挙型である。

## 実装すること

### 文法の追加（`languages/fsharp/grammar/FSharp.hpeg`）

[ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) の `I3`（既存 E2E ソースの構文木不変）を壊さないよう、既存の選択肢の後ろまたは明示のガード付きで次の規則を足す。

1. `AutoProperty` の右辺を `TypedExpr(m)` から `Block(m)` へ広げ、`let` 束縛を含む自動プロパティを読めるようにする。
2. `MemberCore` の `inherit` 節の末尾に `K<'with'>?` を許す。
3. `SConst` で `'+'` 接頭の数値リテラルを許す。
4. `OrOp`、`AndOp`、`CompareOp`、`HatOp`、`AddOp`、`MulOp`、`PowOp` で、`.` で始まる演算子（`.&`、`.|`、`<=.` など）を直後の演算子文字の優先順位で読む。
5. `ExternDecl` で `ExternType` の後ろに `Access?` を許す。
6. `AppType(m)` に `(Bar K<'null'>)?` を許し、丸括弧や戻り値型の位置で `'T | null` を読めるようにする。
7. `AtomCore` に `Typar`（`'T.Method` 用）と `'(#' (!'#)' .)* '#)' Sp` を足す。
8. `PostFix` の動的演算子 `?` の後ろで `IdentText` に加えて `'(' Sp BlockAt(_col) ')'` を許す。
9. `ParenBody` 内の式が改行をまたぐ複数行文字列の後で中置演算子を続けるときは、括弧の列（または 0 列）を基準に継続できるようにし、改行前の既存テストの CST を変えない形で `Combinators.fs` の形を読む。

### 列挙型と `[<Literal>]` 定数

`type E = | A = 0 | B = 1` の列挙型定義は、各要素の整数定数値を `E.A` と登録し、式では整数リテラル、パターンでは `Pat::Int` として下ろす。
`let [<Literal>] X = <定数>` は、整数、真偽、文字、文字列の定数値を登録し、式ではその定数リテラル、パターン（修飾の有無を問わず）では `Pat::Int` / `Pat::Bool` / `Pat::Str` として下ろす。

### クラス、構造体、メンバー、型拡張、オブジェクト式

`type T(params) = ...`（クラスまたは構造体の主コンストラクタ）、`new(...) = ...`（副コンストラクタ）、`static member`、インスタンスの `member` / `override` / `default`（メソッドおよびプロパティ）、および `type T with member ...`（型拡張）を下ろす。
型の本体内の `let` フィールドと `do` 初期化文はコンストラクタの実行時に評価し、主コンストラクタの引数と `let` フィールドは生成した構築子値（`MakeCon`）に保持する。
メソッドは `<モジュール>__<型>__<メンバー名>` の関数に下ろし、インスタンスメンバーは第 1 引数に `this` を受け取る。
呼び出し側では、変数の型注釈とコンストラクタの返り値型を記録し、`x.Method(args)`、`x.Prop`、`T.StaticMember(args)`、`T(args)` を対応する関数呼び出しまたはフィールド抽出へ下ろす。
インターフェース定義と抽象メンバーだけの型宣言は、今までどおりコードを出さない宣言にする。

オブジェクト式 `{ new T with member _.M(x) = ... }` は、実装する各メンバーのクロージャ（自由変数を捕捉）を並べた構築子値（仮想メソッド表のレコード）として下ろす。
オブジェクト式の値に対する `.M(args)` 呼び出しは、表の対応するスロットからクロージャを取り出して呼ぶ。

### コンピュテーション式

`builder { stmts }`（`AppExpr` でビルダー式に `{ BlockAt }` が続く形）を、F# の構文変換に従ってビルダーのメンバー呼び出しへ脱糖する。
扱う構文は `let! pat = e in rest`（`builder.Bind(e, fun pat -> rest)`）、`use! pat = e in rest`（`Bind` と同様）、`do! e in rest`（`builder.Bind(e, fun () -> rest)`）、`return e`（`builder.Return(e)`）、`return! e`（`builder.ReturnFrom(e)`）、`yield e`（`builder.Yield(e)`）、`yield! e`（`builder.YieldFrom(e)`）、連続する文の `Combine` と `Delay`、および空分岐の `Zero` である。
さらに、[ADR 0079](0079-fsharp-core-stdlib-and-dotnet-boundary.md) の `FSharpCore.fs` に最小の `seq` ビルダーと `async` ビルダー（`Async.RunSynchronously` を含む）を備え、`seq { yield ... }` と `async { let! ...; return ... }` がそのまま動くようにする。

### `.fsi` シグネチャファイルと最上位の `do`

入力に同名のペア `<ディレクトリ>/<語幹>.fsi` と `<ディレクトリ>/<語幹>.fs` があるとき、`.fsi` はコードや構築子タグを生成せず、対になる `.fs` モジュールの公開インタフェースを `.fsi` が宣言する名前（`val`、`type`、`exception`、入れ子の `module`）に絞り込む契約として扱う。
対になる `.fs` が無い単独の `.fsi` は、従来どおりコードを出さない宣言として扱う。

最上位の `do <式>`（`ModuleDeclCore` の `SeqItem` が `do` トークンで始まるもの）は、各入力のモジュール初期化関数へ下ろし、エントリーポイントの実行開始時に宣言順に実行する。
`do` キーワードの無い裸の最上位の式は、これまでどおり [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の `unsupported declaration SeqItem` を維持する。

これらにより、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のうちメンバーに本体を持つ `TypeDefn` と最上位の `do` を下ろせない宣言とする決まりを置き換える。

## 実装しないこと

- 同一型内の同名の多重定義（引数型や個数が異なる `member` のオーバーロード解決）。異なる名前を前提とし、同名のメンバー定義は後の定義または最初の一致を使う。
- 実行時の動的ディスパッチを伴う深い継承階層の仮想呼び出し（単一型の `override` とインターフェースのオブジェクト式、および `inherit` 時の基底コンストラクタのフィールド引き継ぎまでを対象とする）。
- IL インライン構文 `(# "..." #)` の一般の実行。構文解析は通すが、利用者のコードでの評価は未サポートまたは組み込み変換のみとする。
- 最上位の式の暗黙の実行（`do` を付けない最上位の式）。

## 型とデータ構造

`languages/fsharp/src/lower.rs` の `LowerCtx` と `NameEnv` 連携に次の管理表を追加する。

```rust
struct TypeMemberInfo {
    ctor_sym: Option<String>,
    ctor_tag: Option<u32>,
    ctor_fields: Vec<String>,
    methods: BTreeMap<String, (String, usize)>, // member_name -> (fn_sym, arity)
    is_static: BTreeSet<String>,
}

struct ObjectVtableSlot {
    type_name: String,
    methods: Vec<String>, // 仮想メソッド表におけるメンバー名の順序
}
```

変数の型名マップ `var_types: BTreeMap<String, String>` を `LowerCtx` に置き、型注釈 `(x: MyType)` やコンストラクタ束縛 `let x = MyType(...)` から受け手の型名を追跡する。
`.fsi` ペアの検出には、入力のファイルパス一覧から `(parent_dir, file_stem)` で `.fsi` と `.fs` を対応づける前処理を用いる。

## 不変条件

- `I1`: 列挙型の値と `[<Literal>]` 定数は、式でも `match` パターンでも同じ定数値として評価され照合される。
- `I2`: 主コンストラクタ、インスタンスメンバー、静的メンバー、および型拡張 `type T with member ...` は構築、メソッド呼び出し、プロパティ参照が正しい値を返す。
- `I3`: オブジェクト式 `{ new I with member _.M ... }` は、関数に渡してインターフェースのメンバーを呼び出したときに捕捉した変数を含めて正しい値を返す。
- `I4`: カスタムビルダー、および組み込みの `seq` / `async` を用いたコンピュテーション式（`let!`、`do!`、`return`、`return!`、`yield`、`yield!`）が脱糖されて正しい値を返す。
- `I5`: `.fsi` と `.fs` が対になった入力では、`.fsi` で公開していない実装側の `let` 関数は他モジュールから見えず、`unresolved name` になる。公開した関数と構築子は重複エラー無しで利用できる。
- `I6`: 最上位の `do <式>` は、エントリーポイントの実行時に宣言順に実行される。`do` を伴わない裸の最上位の式は引き続き `unsupported declaration SeqItem` になる。
- `I7`: 文法ギャップ 9 項目の最小ソースが構文解析を通り、かつ既存の `e2e.rs` の CST スナップショット（[ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) `I3`）が変化しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `type E = \| A = 1 \| B = 2` と `[<Literal>] let K = 40` を使う `match` | `42` | `I1` |
| `type Counter(init: int) = ... member this.Add(d) = init + d` と `type Counter with member this.Mul(k) = this.Add(0) * k` | `42` | `I2` |
| `let run (f: IFoo) = f.Apply 41` に `{ new IFoo with member _.Apply x = x + 1 }` | `42` | `I3` |
| カスタムビルダーの `let! a = ...; return a + 1` および `seq { yield 10; yield 32 }` / `async { return 42 }` | `42`、`[10; 32]`、`42` | `I4` |
| `Mod.fsi`（`val pubFn : int -> int` のみ）と `Mod.fs`（`pubFn` と `hiddenFn`）をリンクし、他ファイルから `Mod.hiddenFn` を呼ぶ | `pubFn` は成功、`hiddenFn` は `unresolved name` | `I5` |
| `do printfn "init"` を持つモジュールと `Main` | `"init"` が出力される | `I6` |
| `static member val X = let a = 1 in a with get`、`+1` パターン、`l .& r`、`extern int private f(int x)`、`'T \| null`、`'T.M()`、`x?(k)`、`(# "" x #)`、`inherit B() with`、複数行文字列後の `+` | すべて構文解析成功（終了コード 0） | `I7` |

## 受けいれ条件

- `A1`: 境界の表の各行を確かめるテストが、ネイティブと Wasm の両方で通る。
- `A2`: `adr0060_i3_fsharp_existing_e2e_sources_keep_their_cst` を含む既存の全テストと `cargo clippy --all-targets -- -D warnings` が通る。
- `A3`: `docs/specifications.md` と `README.md` に新仕様を反映し、`adr-guard` の検査が通る。

## テスト設計

`languages/fsharp/tests/adr0080.rs` に、境界の表の項目ごとのテスト（`adr0080_i1_...` から `adr0080_i7_...`）を実装前に書いて失敗を確かめてから実装する。
[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の既存テストのうちメンバー定義と最上位 `do` を拒否していたテストは、この ADR の採択による変更として更新する。

## トレードオフ

型推論の完全な実装を待たずに、`let` 束縛やパラメーターの型注釈と構築子結果の型伝播でメンバー解決を行う選択は、型注釈の無い汎用ジェネリックコードのオーバーロード解決は扱えない。
しかし、F# のライブラリコードではクラスのパラメーターやメンバー署名に型注釈が付く場合が多く、まず実用上の型定義、メンバー、オブジェクト式、コンピュテーション式を一貫して下ろせる利点が大きい。

## 参考文献

- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md)
- [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md)
- [ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md)
- F# 10.0 文法定義 `languages/fsharp/grammar/FSharp.hpeg`
- `/private/tmp/claude-501/s/969936789140/scratchpad/manifest/fsharp/` の 6 ライブラリの実行ログ
