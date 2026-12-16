# ADR 0084: Idris 2 の暗黙と自動のフィールドおよび前方宣言を持つ record と、演算子左辺と後置射影の節を下ろす

Status: accepted

## 文脈

[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) は、Idris 2 のフロントエンドに型の検査を導入し、明示のフィールドだけを持つ `record` を構築子が一つの `data` として下ろした。
しかし、暗黙のフィールドや `auto` のフィールド（`LBrace` を持つ `FieldDecl`）および `where` を持たない前方宣言の `record` は、`unsupported declaration RecordDecl` としてエラーに残した（[ADR 0062](0062-idris2-parameters-blocks-and-determining-parameters.md) も同じ理由で別 ADR に回した）。

また、これまでの宣言の抽出と下ろし（`languages/idris2/src/lower.rs` の `clause_head_and_arity`）は、節の左辺が `f p1 ... pn` の形のものだけを扱う。
そのため、中置演算子を左辺に置く節（`(x :: xs) ++ ys = ...` など）や後置射影を左辺に置く節（`_.shape = ...` など）は、`unsupported declaration Definition` としてエラーになる。
さらに、レコードのフィールドではなく関数として定義された後置射影 `(.f)` を呼ぶ式 `p.f` も、型でレコードを選べず `cannot determine the type for` のエラーになる。

選んだ 10 個の Idris 2 ライブラリを最新のコンパイラで実行すると、10 個すべてがこれらのどちらか（`RecordDecl` または `Definition`）で最初に止まる。
この ADR は、`record` の前方宣言と暗黙フィールドと `auto` フィールドを下ろし、中置演算子と後置射影を左辺に置く節とユーザー定義の後置射影関数を下ろす仕組みを定める。

## 調査した事項

選んだ 10 個のライブラリと依存のユニークな 947 個の `.idr` ファイルを `mimoid-idris2` で単体検査し、エラーの内訳と該当ソースを調べた。

`RecordDecl` のエラー（26 ファイル）は、次の四つの形に分かれる。

| 形 | 例と位置 | 振る舞いの要点 |
| --- | --- | --- |
| `where` 無しの前方宣言 | `record GenAlternatives ...`（`Test/DepTyCheck/Gen.idr:62`） | 後の本体の宣言が構築子と射影を作る |
| 多重度 `0` の暗黙フィールド | `{0 type : k}`（`Data/TArray.idr:47`）、`{auto 0 prf : val < n}`（`Data/Enum.idr:20`） | 実行時に消去され、構築子の実引数に含まれない |
| 非 `0` の暗黙フィールドと `auto` フィールド | `{lfv : Nat}`（`Language/Reflection/Unify/Interface.idr:258`）、`{auto eq : Eq k}`（`Data/List/Map.idr:12`） | 実行時の構築子に含まれ、省略時は辞書解決や既定扱いで補われる |
| 名前付き構築子引数と省略パターン | `MkST { v0 = ..., ... }`（`Data/Hashable/SipHashV2.idr:26`）、`MkListMap kv`（`Data/List/Map.idr:21`） | フィールド名で引数位置を決め、パターンの省略位置はワイルドカードにする |

また、後のフィールドの型が前のフィールドを参照するレコード（`IO/Async/Loop.idr:78` や `Data/Autodiff/Model.idr:234` の `{auto pMon : ComMonoid Params}` と `@{pMon}`）もある。
idris-lang/Idris2 の `src/Idris/Desugar.idr`（1270-1289 行）では、レコードのフィールドを順に並べて構築子を作り、暗黙フィールドと `auto` フィールドもその位置の引数として扱う。

`Definition` のエラー（14 ファイル）と関連の式（81 件の `cannot determine` のうち上位）は、次の形に分かれる。

| 形 | 例と位置 | 件数（947 ファイル） |
| --- | --- | --- |
| 二項中置演算子の左辺節 | `(x :: xs) ++ ys = ...`（`Data/List/Alternating.idr:111`）、`s .! (n,t) = ...`（`Language/Reflection/Syntax/Ops.idr:25`） | 12 |
| 括弧付き中置演算子に引数が続く節 | `(a \`cons\` (MkSeq1 tr)) t = ...`（`Data/Seq1/Unsized.idr:65`） | 1 |
| 後置射影の左辺節 | `_.shape = toVect shape`（`Data/Tensor/Tensor.idr:84`） | 78 行（全行検索） |
| ユーザー定義の後置射影関数の呼び出し | `p.applied`（`Derive/Abs.idr:14`、`Language/Reflection/Types.idr:270, 637`） | 22 ファイル（`applied` のみ） |

中置演算子の優先順位と結合性は、ファイル内の `FixDecl`（`languages/idris2/grammar/Idris2.hpeg:318`）と、Idris 2 の `libs/prelude/Prelude/Ops.idr`（4-31 行）および `libs/prelude/Builtin.idr`（77 行、129 行）に定義されている。
特に `::` と `++` は右結合の優先度 7、`<|>` は右結合の優先度 2、`<*>` は左結合の優先度 3、`.` は右結合の優先度 9 である。

また、`Language/Reflection/Types.idr` では `(.applied)` が `TypeInfo -> TTImp`（270 行）と `ParamTypeInfo -> TTImp`（637 行）の両方で定義されており、レシーバの型でどちらの関数かを選ぶ必要がある。

## 実装すること

### `record` の前方宣言と暗黙フィールド

`where` を持たない `RecordDecl`（`!body.has_token("where")`）は、宣言されていないエラーにせず、`DataDecl` の前方宣言と同じく型名だけを型テーブルに登録し、コードは出さない。

`FieldDecl` に `LBrace` がある場合、多重度と性質に応じて次のとおり扱う。

- 多重度 `0` のフィールド（`{0 x : T}` と `{auto 0 p : P}`）は、実行時に消去されるフィールドとする。
- 実行時の構築子の引数の数、構築子の値生成、構築子のパターン分解、レコード更新、射影関数の生成には、非 `0` のフィールドだけを含める。
- 構築子の型（`FnType`）には、すべてのフィールドを宣言順に `Ty::Pi`（`LBrace` ありなら `implicit: true`）または `Constraint`（非 `0` の `auto` フィールドで既知の `interface` の場合）として載せる。
- 後続のフィールドの型を読むときは、先行するフィールド名を束縛変数の集合へ加え、前のフィールドを参照する依存型を型変数と誤認しないようにする。

`record` の構築子の呼び出しでは、次の順で引数を揃える。

- `BraceArgs` に `f = e` 形式の名前付き引数（`MkST { v0 = ..., v1 = ... }`）が並ぶ場合は、非 `0` フィールドの名前に対応する位置へ各式を割り当てて渡す。
- 位置引数の呼び出しでは、非 `0` の `auto` フィールドが既知の `interface` 制約を持つなら、`@{d}` の明示渡しが無い限り制約解決で得た辞書を渡す。
- 明示的に書かれなかった通常の暗黙フィールド（非 `0` の `{x : T}`）には、名前付き引数 `{x = v}` で与えられた値、無ければ型検査の未定表現としての `unit()` を渡す。

`record` の構築子に対するパターン照合（`lower_pat_app` と `tc_pat`）では、実行時に残る非 `0` フィールドの順に引数を対応させる。
パターン上で暗黙フィールドや `auto` フィールドが省略されている場合は、その位置にワイルドカード `Pat::Wild`（型検査では期待型に対する無視）を補う。
`{f = pat}` や `@{pat}` の `BraceArgs` が指定されている場合は、そのフィールド位置（`0` フィールドでなければ）へ対応するパターンを割り当てる。

### 演算子左辺と後置射影の `Definition`

節の左辺から頭の名前、修飾名、および引数パターン列を取り出す処理を、`clause_head_and_arity` の代わりに共通の構造抽出関数へまとめる。
抽出は、`FixDecl`（モジュールの宣言とインポートされた結合性宣言）および `Prelude/Ops.idr` の既定表（`::` と `++` が優先度 7、`<*>` が 3、`<|>` が 2、`+` と `-` と `<+>` が 8、`*` と `/` と `div` と `mod` が 9、`===` と `==` 等が 6、`.` が 9、`$` が 0）を用いる。

- `OpExprBase` が `OpTail` を持つ場合は、演算子列の中で最も結合が弱い（最も外側の）演算子を見つけて頭の名前とし、その左側の部分木と右側の部分木を 2 個の引数パターンとする。
- `OpExprBase` に `OpTail` が無く、`AppExpr` の `SimpleExpr` が括弧で囲まれた中置演算子式 `(lhs op rhs)` であり後ろに `ArgExpr` が続く場合は、括弧の中の中置演算子 `op` を頭の名前とし、`lhs`、`rhs`、および後続の各 `ArgExpr` を順に引数パターンとする。
- `AppExpr` の `SimpleExpr` が `PostfixProj`（例：`_.shape`、`r.shape`）を持つ場合は、最後の後置射影名（`".shape"`）を頭の名前とし、そのベース部分（`_` や `r`）および後続の `ArgExpr` を引数パターンとする。

この共通抽出を、`check_top_decl`、グループ化（`lower.rs`）、名前収集（`collect_interface`）、型テーブル構築（`tables.rs`）、ブロック登録（`blocks.rs`）、実装メソッド抽出（`impl_defs`）、および型検査（`tc_clause`）のすべてで統一して使う。

### パターンとユーザー定義後置射影

左辺および `case` のパターンにおいて、次を扱う。

- 中置演算子のパターン `lhs op rhs` は、まず `op` をユーザー定義のデータ構築子（`resolve_pat_ctor`）として解決し、見つからなければ `::` は組み込み `Cons`、`#` と `,` は組み込みペアとして下ろす。
- 括弧付きパターン `(lhs op rhs)` も同様に中置構築子パターンとして下ろす。
- `SimplerExpr` が `StrLit` を持つ場合は `Pat::Str` として、また `@` の as パターン `v@pat` は中の変数 `v` を束縛するパターンとして下ろす。

式の後置射影 `e.f`（および射影節 `(.f)`）において、`f` がレコードのフィールドとして解決できない場合（対象の型がレコードでない場合、またはそのフィールドを持つレコード候補が無い場合）は、名前 `".f"`（`(.f)` の宣言に対応する名前）を持つ関数をスコープから探す。
`".f"` 関数が 1 個だけ見つかったときはその呼び出しとして下ろし、同じ名前の `".f"` 関数が複数のモジュールまたは名前空間に存在する場合は、レシーバ `e` の型と各候補の第一引数（消去引数を除く最初の明示引数）の型を単一化して一致する候補を 1 つ選ぶ。

## 実装しないこと

- タイトルおよび本文で扱う範囲外の `{default v x : T}` の既定値式の自動補完。別の ADR で扱う。
- 多重度 `0` の暗黙フィールドを実行時の値として読み出す式。Idris 2 でも許されない。
- 入れ子のレコード更新 `{ a.b := v }`。
- `%runElab` と `FromString` オーバーロード。別の ADR で扱う。

## 型とデータ構造

`RecordInfo`（`languages/idris2/src/lower/tables.rs`）に各フィールドの属性を表す `RecordField` を持たせ、モジュールの公開テーブル（`enc_record` と `dec_record`）でも引き継ぐ。

```rust
pub(super) struct RecordField {
    pub name: String,
    pub ty: Ty,
    pub implicit: bool,
    pub auto: bool,
    pub erased: bool,
    pub proj_sym: Option<String>,
}
```

実行時の構築子の引数は `fields.iter().filter(|f| !f.erased)` の順に並び、構築子のタグ付き値とレコード更新はこの並びを保つ。

## 不変条件

- `I1`: `where` の無い `record` の前方宣言を持つプログラムはエラーにならず、同じファイルの実体定義と合わせて構築子と射影が動く。
- `I2`: 多重度 `0` の暗黙または `auto` フィールドを持つ `record` は、実行時の構築子の引数の数に `0` フィールドを含めず、構築、分解、更新ができる。
- `I3`: 非 `0` の `auto` フィールドを持つ `record` を構築すると対応する `interface` の辞書が自動で渡され、`@{d}` で明示したときは `d` が渡される。
- `I4`: 名前付き引数 `MkR { b = 2, a = 1 }` で構築した `record` は、宣言順にかかわらず正しいフィールドに値が収まる。
- `I5`: 中置演算子を左辺に置く節（`(x :: xs) ++ ys = ...` と `(a \`op\` b) c = ...`）は、通常の節と同じ関数として定義と呼び出しができ、既存演算子優先順位と `FixDecl` に従って最も外側の演算子が選ばれる。
- `I6`: 後置射影を左辺に置く節（`_.f = ...`）および `(.f)` 宣言で定義した関数は、`r.f` の後置射影式で呼び出せ、複数の型で同名定義があるときはレシーバの型で選ばれる。
- `I7`: パターン内のユーザー定義中置構築子（`.-` など）とユーザー定義 `(::)` は、それぞれの構築子として分解され、組み込みリストと混同されない。
- `I8`: 既存のテストはプログラムを変えずにすべて通り、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のテストのうち暗黙フィールド付き `RecordDecl` を下ろせない宣言の例にしているものは、依然として下ろせない形式へ差し替える。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 前方宣言 `record Box a` と後の `record Box a where constructor MkBox; val : a`、`MkBox 42` の `.val` | `42` | `I1` |
| `record Ix where constructor MkIx; val : Int; {0 prf : val = val}`、`MkIx 42` の構築子の実行時引数は 1 個で `.val` が `42` | `42` | `I2` |
| `record Box k where constructor MkB; {auto sh : Sh k}; v : k` と `MkB 7`、`show` 呼び出し | 辞書が渡り `"7"` | `I3` |
| `record P where constructor MkP; x, y : Int` と `MkP { y = 2, x = 40 }` | `x = 40, y = 2` | `I4` |
| `(++)` 定義 `(x :: xs) ++ ys = ...` と `[] ++ ys = ys` の `[1] ++ [2, 3]` | `[1, 2, 3]` | `I5` |
| `infixl 5 \`comb\`` の `(a \`comb\` b) c = a + b + c` と `(10 \`comb\` 20) 12` | `42` | `I5` |
| `(.twice) : Int -> Int; _.twice = 42`（または `n.twice = n + n`）と `21.twice` | `42` | `I6` |
| 同名の `(.tag)` を `A -> Int` と `B -> Int` に定義し `a.tag + b.tag` | それぞれの関数が呼ばれる | `I6` |
| `data PairOp = Mk \| (.-) Int Int` の `(a .- b)` パターンマッチ | `a` と `b` が取り出される | `I7` |

## 受けいれ条件

- `A1`: 境界の表の各行の自動テストを `languages/idris2/tests/adr0084.rs` に書き、ネイティブと Wasm の両方で通る。
- `A2`: 既存の `languages/idris2` のテストと `cargo clippy --all-targets -- -D warnings` がすべて通る。
- `A3`: 10 個の Idris 2 ライブラリを再実行し、`RecordDecl` および演算子左辺と後置射影の `Definition` で止まるライブラリが無くなったことを確かめる。

## テスト設計

`languages/idris2/tests/adr0084.rs` に、不変条件の境界表の各行に対応するテストを `adr0084_i1_...` の名前で先に書き、失敗することを確かめてから実装する。
値を出力するテストは `assert_e2e_wasm_and_native` を用いてネイティブと Wasm の両方で検証する。
`languages/idris2/tests/e2e.rs` の `adr0051_i1_record_is_reported` と `adr0051_i1_unsupported_after_lowered_is_reported` は、本 ADR により `{x : Int}` を持つ `RecordDecl` が通るようになるため、下ろせないまま残る宣言の例（`%runElab foo` や解析不能な `Definition` 等）へ差し替える。

## トレードオフ

`0` 多重度フィールドを実行時の構築子から完全に省く設計は、Idris 2 の消去規則と一致し、証明引数を持たない軽量なデータ表現になる。
代わりに、古い実装のように `FieldDecl` を単純に数えるのではなく構築子の実引数とパターン引数の位置を `RecordField` 経由で対応付ける必要がある。

演算子左辺の解析を `FixDecl` と `Prelude` 既定優先順位に依存させる選択は、他のモジュールからインポートした演算子の `FixDecl` が未読込の場合に既定優先順位（左結合で優先度 6）へフォールバックするリスクを伴う。
ただし、`FixDecl` をクロスモジュールの公開名表に乗せて共有すれば、インポートされた演算子の優先順位も正確に解決できる。

## 参考文献

- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md)
- [ADR 0062](0062-idris2-parameters-blocks-and-determining-parameters.md)
- idris-lang/Idris2 (`3c872b8`) の `src/Idris/Desugar.idr` 1270-1289 行、`libs/prelude/Prelude/Ops.idr` 4-31 行
- 調べた版: tett23/mimoid `ed06255` の `languages/idris2/`
