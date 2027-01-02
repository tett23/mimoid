# ADR 0485: Scala 3 の内部クラスが外側のクラスのメンバーへアクセスできるようにする

Status: accepted

## 文脈

Scala 3 では、`class`、`abstract class`、または `trait` の本体に別の `class`（内部クラス）を定義できる。
内部クラスは、外側のクラスと祖先が持つメソッド、`val`、`var`、および `lazy val` を非修飾名または `<外側クラス>.this.<メンバー>` で参照できる。

しかし現在の `mimoid-scala3`（`origin/main` コミット `664fd64d`）は、内部クラスに外側クラスのインスタンスへの参照を持たせず、外側のメンバーも名前解決環境へ入れない。
そのため、引き継ぎの最小再現プログラム `min/v4_flatabs.scala`（`abstract class Rep { def un(f: Int): Int = f + 1; class Law { def ok(f: Int): Int = un(f) }; def law: Law = new Law }; class Rep2 extends Rep; @main def run(): Unit = println(new Rep2().law.ok(3))`）を実行すると、`mimoid-scala3` は `1:85: unresolved name \`un\`` で停止する。

同じコードは参照実装 `mimoid-ref-scala3:local`（`scalac` と `scala`）ではコンパイルに成功し、`4` を出力する。
本 ADR は、クラスとトレイトの内部に定義された `class` と `trait` へ外側インスタンス参照（`_outer`）と外側メンバー解決を足し、継承やオーバーライドを含めて Scala 3 と整合させる設計を定める。

## 調査した事項

### 現在の実装での欠落箇所

`origin/main`（`664fd64d`）で `cargo run --manifest-path languages/scala3/Cargo.toml` をビルドして `./languages/scala3/target/debug/mimoid-scala3 /tmp/mimoid-min-extract/min/v4_flatabs.scala -o /tmp/v4_repro` を実行したところ、`scala3: /tmp/mimoid-min-extract/min/v4_flatabs.scala:1:85: unresolved name \`un\`` で終了コード `1` となった。

`languages/scala3/src/lower.rs:564-655` の `collect_tmpl` は、クラス内の `ClassDef` を `module.child(&name)` の名前空間へ登録し（`628-654` 行）、[ADR 0070](0070-scala3-classes-traits-and-patdef-lowering.md) の `ScalaClassMeta`（`languages/scala3/src/classes.rs:146-158`）を生成する。
しかし `collect_tmpl` も `build_class_meta`（`languages/scala3/src/lower.rs:1923-1955`）も、囲む宣言がパッケージや `object` ではなくインスタンスを持つ `class` や `trait` であるという情報を記録しない。

下ろし側の `lower_class_decl`（`languages/scala3/src/lower.rs:5025-5075`）は、`nested_classes` を外側クラスの `lower_template_impl` より先に `enter_module(nested_path, false)` の内側で下ろし（`5033-5048` 行）、`extra_env` に空スライス `&[]` を渡している（`5070` 行）。
各メソッドと初期化子の環境を作る `build_class_member_env`（`languages/scala3/src/lower.rs:4963-5023`）は自身の `this`、`_this_of_<Self>`、および自身の線形化祖先 `lin` のメンバーだけを登録し、外側クラスの `this` やメンバーを一切登録しない。

さらに、`Binding::InstanceField`（`languages/scala3/src/lower.rs:2132-2139`）と `Binding::InstanceMethod`（`2140-2143` 行）は、参照（`eval_binding`、`8910-8973` 行）、呼び出し（`lower_path_call_with_using`、`9303-9346` 行）、および代入（`lower_assign_place`、`7243-7277` 行）のすべてで常に `self.current_this` と `self.current_class` をレシーバに使う。
そのため、別インスタンスである外側クラスのフィールドやメソッドへ仮想メソッド表経由で委譲する経路が無い。

一方、無名クラス（`new Trait { ... }`）を下ろす `lower_anon_new_body`（`languages/scala3/src/lower.rs:5712-5837`）は、`outer_env` のローカル束縛 `Binding::Val`（`_this_of_C` を含む）を隠しコンストラクタ引数 `_cap_<name>` として捕捉する仕組みを持っている（`5743-5781` 行、`languages/scala3/tests/e2e.rs:1563-1603`）。
しかし名前付きの内部 `ClassDef` では `new Law`（`lower_simple_expr0`、`languages/scala3/src/lower.rs:8508-8571`）が `make_instance`（`languages/scala3/src/lower/types.rs:333-347`）や `call_constructor`（`languages/scala3/src/lower.rs:5181-5230`）を通じて外側インスタンスを渡す処理を持たない。

型検査側の `languages/scala3/src/typeck/decls.rs:478-555` は、入れ子クラスの `statement` を走査する際に `Enum` のときだけ `self.ctx.enter_module` を呼び（`539-542` 行）、`Class` と `Trait` では `module_path` を進めない。
その結果、`typeck` の `decls.classes` は内部クラスを `<外側>__<内側>` ではなく直属モジュールの `<内側>` として登録する一方、`typeck/infer.rs:1209-1223`（`path`）と `2840-2852`（`this_type`）は `Frame::Class` のスタックを内側から外側へ辿る構造を既に持っている。

### 参照実装での挙動確認

`mimoid-ref-scala3:local`（`scalac` と `scala`）で `v4_flatabs.scala` および派生例をコンパイルして実行し、次の挙動を確認した。

- `v4_flatabs.scala` は `4` を出力した。
- `Rep2` が `override def un(f: Int): Int = f + 10` を定義すると `new Rep2().law.ok(3)` は `13` を出力し、内部クラスから呼ぶ外側メソッドは実行時の外側インスタンスで動的ディスパッチされた。
- 内部クラスで外側の `var` を更新すると外側インスタンスの状態が書き換わり、2 段階以上の入れ子（`class A { class B { class C } }`）からも最外層のメンバーへ到達できた。
- 内部クラスが同名の `def` を定義していても `Rep.this.un` は外側クラスの実装を呼び、外側インスタンスを介した `val r2 = new Rep2; new r2.Law` も動作した。

## 実装すること

### 1. 外側クラスメタデータと隠しフィールド `_outer`

`languages/scala3/src/classes.rs` の `ScalaClassMeta` に `pub outer_class: Option<String>` を追加し、メタデータのシリアライズとデシリアライズへ含める。
`collect_tmpl`（`languages/scala3/src/lower.rs:564-655`）は `ClassDef` 内の入れ子 `ClassDef` を収集するときだけ直近の囲むクラスまたはトレイトのシンボルを `outer_class` として設定し、パッケージや `object`（`ClassKind::Object`）の直下では `None` にする。

`outer_class` が `Some` である通常の `class`（`ClassKind::Class`）は、インスタンスの隠しフィールド `_outer` を保持する。
`build_inst_expr`（`languages/scala3/src/lower.rs:6359-6380`）は `lin` のうち `outer_class.is_some()` であるクラスごとに仮想メソッド表のフィールド読み書きキー（`vt_key_field_get(anc_sym, "_outer")` と `vt_key_field_set(anc_sym, "_outer")`）で扱う隠しセルを割り当てる。

生成する `<Inner>__new`（`lower_template_impl`、`5852-5908` 行）と `<Inner>__ctor_args`（`lower_ctor_args_fn`、`6064-6136` 行）は、ユーザー記述の `ctor_params` の先頭に隠し引数 `_outer` を受け取り、`parent_ctor_call`（`6139-6165` 行）の実行前にフィールド `_outer` へ格納する。
これにより、内部クラスのコンストラクタ引数に続く親クラスコンストラクタ引数やデフォルト引数、補助コンストラクタ（`def this(...)`）、および `val` 初期化子（`lower_body_init_fn`、`6251-6357` 行）のすべてから `_outer` を読める。

### 2. レシーバの深さ付きバインディングと環境構築

`languages/scala3/src/lower.rs:2104-2149` の `Binding` に `OuterThis { class_sym: String, depth: usize }` を追加し、`Binding::InstanceField` と `Binding::InstanceMethod` にフィールド `outer_depth: usize`（自クラスは `0`、直近の外側クラスは `1`、以降入れ子ごとに `+1`）を持たせる。

`build_class_member_env`（`4963-5023` 行）は、自身の `lin` のメンバーを登録する前に、現在クラスの `outer_class` 連鎖（および各外側クラスの `lin` にある祖先クラス群）を外側の層から内側へ向かって順に `env` へ登録する。
外側層の登録では `outer_depth` を層数 `depth >= 1` とし、各層について `_this_of_<symbol_name(anc_sym)>` を `Binding::OuterThis { class_sym: anc_sym, depth }` として登録する。

続いて自クラスの `lin` を `outer_depth = 0` で上書き登録することで、内部クラスのメンバーが外側の同名メンバーを隠すシャドウイング規則を満たしつつ、`Outer.this.<メンバー>` による明示アクセスを残す。
`depth >= 1` のインスタンス式は `this` から `vt_key_field_get` で `_outer` を `depth` 回辿って構築し、`eval_binding`（`8910-8973` 行）、`lower_path_call_with_using`（`9303-9346` 行）、`lower_assign_place`（`7243-7277` 行）、および `qualified_this`（`8651-8661` 行）のすべてがこの共通のレシーバ解決を使う。

なお、内部クラスのメソッド内で無名クラス `new Trait { ... }` を生成する場合に備え、`lower_anon_new_body`（`5743-5763` 行）は `Binding::Val` と `Binding::MutCell` に加えて `Binding::OuterThis`（`_this_of_*`）も隠し引数として捕捉する。

### 3. 内部クラスの生成と継承、型検査の整合

`new` 式の解決（`lower_simple_expr0`、`8508-8571` 行）および継承呼び出し（`parent_ctor_call`、`6139-6165` 行）は、対象クラス `csym` の `meta.outer_class` が `Some(outer_sym)` のとき、必要な外側インスタンス式を先頭実引数として渡す。

外側インスタンス式は次の規則で決める。

- `new r.Inner(args)` のように先頭要素が値の束縛（`Binding`）またはフィールド式である修飾パスでは、そのプレフィックス式のクラス（およびその祖先 `lin`）から `Inner` を解決し、プレフィックス式の結果を外側インスタンスとして渡す。
- クラスまたはトレイトの本体内で修飾なしに `new Inner(args)` と書かれた場合、`resolve_class_by_parts`（`4406-4462` 行）は現在スコープに加えて現在クラスと各外側クラスの祖先 `lin` のネストモジュールも探索し、`outer_sym` を祖先に持つ最も内側の包囲クラス（`depth = 0` の `this` または `depth >= 1` の `_outer`）を渡す。
- `object` やトップレベル関数など `outer_sym` のインスタンスが環境に無い場所で `new Outer.Inner(args)` や孤立した `new Inner(args)` が書かれた場合は、外側インスタンスの欠落を示すコンパイルエラーを返す。
- 同じ外側クラス（またはそのサブクラス）の内部で別の内部クラスが `extends Inner(args)` を書く場合、`parent_ctor_call` は外側クラスの継承関係に沿って適切な外側インスタンスを `Inner__ctor_args` へ渡す。

型検査側では `languages/scala3/src/typeck/decls.rs:539-550` が `Class` と `Trait` の内部に定義された入れ子 `TmplDef` を辿るときも `self.ctx.enter_module(self.ctx.module_path.child(&own_name), false)` に入るよう揃え、`decls.classes` のキーを `lower.rs` と一致させる。
加えて `languages/scala3/src/typeck/infer.rs` の `SimpleType1` 解決は、`r.Inner` の先頭がローカルやフィールドの値でありその型がクラス `C` である場合に `C` とその祖先の入れ子クラス `Inner` を見つけられるようにする（[ADR 0305](0305-infer-types-in-the-scala-frontend.md)）。

## 実装しないこと

- メソッドやブロックの内部（`def f() = { class Local { ... } }`）に定義するローカルクラスのサポート。
- `class` または `trait` の内部に定義した `case class` や `enum` が外側インスタンスのメンバーを参照する機能（`object` 内の `class` と `case class` は従来どおりモジュールスコープとして扱う）。
- パス依存型（`val r: Rep2 = ...; val l: r.Law = ...`）におけるシングルトン型等価性の精密な型検査（値としての生成とメソッド呼び出しのみ扱う）。

## 型とデータ構造

`languages/scala3/src/classes.rs` の `ScalaClassMeta` と `languages/scala3/src/lower.rs` の `Binding` を次のように拡張する。

```rust
// languages/scala3/src/classes.rs
pub struct ScalaClassMeta {
    pub symbol: String,
    pub module_path: ModulePath,
    pub kind: ClassKind,
    pub parent_refs: Vec<Vec<String>>,
    pub ctor_params: Vec<ClassFieldMeta>,
    pub auxiliary: Vec<Vec<mimoid_lang_common::types::Ty>>,
    pub body_fields: Vec<ClassFieldMeta>,
    pub methods: Vec<ClassMethodMeta>,
    pub enum_cases: Vec<(String, u32, usize)>,
    pub has_body_defs: bool,
    /// Immediate enclosing class/trait symbol when nested inside a class or trait (ADR 0485).
    pub outer_class: Option<String>,
}

// languages/scala3/src/lower.rs
pub(crate) const OUTER_FIELD: &str = "_outer";

enum Binding {
    // 既存バリアントのうち以下を拡張および追加
    InstanceField {
        owner_sym: String,
        name: String,
        is_var: bool,
        is_float: bool,
        is_array: bool,
        is_str: bool,
        outer_depth: usize,
    },
    InstanceMethod {
        name: String,
        ret_float: bool,
        outer_depth: usize,
    },
    OuterThis {
        class_sym: String,
        depth: usize,
    },
    // その他の既存バリアントは変更しない
}
```

## 不変条件

- `I1`: `class` または `trait` の内部に定義された `class` と `trait` は、囲むクラスおよびその祖先（`abstract class` を含む）のメソッド、`val`、`var`、および `lazy val` を非修飾名と `<外側クラス>.this.<メンバー>` の双方から読み書きおよび呼び出しでき、参照実装 `scalac` と同じ実行出力を返す。
- `I2`: 外側クラスのメソッドがサブクラスで `override` された場合、サブクラスのインスタンス経由で生成した内部クラスからそのメソッドを呼ぶと、実行時の外側インスタンスの実装が動的ディスパッチで呼ばれる。
- `I3`: 内部クラスが外側クラスと同名のメンバーまたはローカル変数を持つ場合は内部の束縛が優先され、外側のメンバーへは `<外側クラス>.this.<メンバー>` でアクセスできる。
- `I4`: `new <外側式>.<内部クラス>(...)` はその外側式を `_outer` として内部クラスを生成し、外側インスタンスが存在しない文脈での `new <外側クラス名>.<内部クラス>(...)` または孤立した `new <内部クラス>(...)` はコンパイルエラーになる。
- `I5`: `object` 内に定義された `class` や `case class`、および無名クラス（`new Trait { ... }`）の `C.this` を含む既存 E2E 動作は変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `abstract class Rep { def un(f: Int): Int = f + 1; class Law { def ok(f: Int): Int = un(f) }; def law: Law = new Law }; class Rep2 extends Rep; println(new Rep2().law.ok(3))` | `4` | `I1` |
| `Rep2` に `override def un(f: Int): Int = f + 10` を足して `new Rep2().law.ok(3)` を呼ぶ | `13` | `I1`, `I2` |
| `class A { var x = 1; class B { val y = 2; class C { def inc(): Int = { x += y; x } }; def c = new C }; def b = new B }; val a = new A; println(a.b.c.inc()); println(a.x)` | `3`、`3` | `I1` |
| `class O { def v: Int = 10; class I { def v: Int = 1; def sum: Int = v + O.this.v }; def i = new I }; println(new O().i.sum)` | `11` | `I3` |
| `val r = new Rep2; val l = new r.Law; println(l.ok(3))` と、孤立した `class O { class I }; val x = new O.I` | 前者は `4`、後者はコンパイルエラー | `I4` |
| `object O { def f(x: Int): Int = x + 1; class C { def g: Int = f(2) } }; println(new O.C().g)` | `3` | `I5` |

## 受けいれ条件

- `A1`: 境界の表の各入力に対するテストがネイティブと Wasm の両方で通る。
- `A2`: `languages/scala3` の既存テスト（`e2e.rs` の `C.this` テストを含む）、Clippy（`-D warnings`）、および `cargo fmt --check` がすべて通る。

## テスト設計

`languages/scala3/tests/adr0485.rs` を作成し、境界の表の各行を検証する次のテストを追加する。

- `adr0485_i1_inner_class_calls_enclosing_abstract_method`: `v4_flatabs.scala` の最小再現プログラムがネイティブと Wasm で `4` を出力することを検証する。
- `adr0485_i1_i2_inherited_override_and_nested_var_mutation`: サブクラスによる `override` 動的ディスパッチと複数段階の入れ子からの外側 `var` 更新を検証する。
- `adr0485_i3_shadowing_and_qualified_outer_this`: 内部メンバーによるシャドウイングと `<外側クラス>.this` による明示参照、および内部メソッド内の無名クラスからの `<外側クラス>.this` 捕捉を検証する。
- `adr0485_i4_path_dependent_new_and_missing_outer_error`: `new r.Law` の成功と `new O.I` のコンパイル時拒否を検証する。
- `adr0485_i5_object_nested_class_unchanged`: `object` 内の入れ子 `class` と既存の `C.this` テストに回帰が無いことを検証する。

## トレードオフ

内部クラスに単一の直近外側参照 `_outer` を持たせ、複数段の入れ子は `_outer` を段階的に辿って解決する方式は、外側階層ごとに複数の隠し引数を引き回す方式よりコンストラクタ署名とサブクラス継承（`class Sub extends Inner`）を単純に保てる。
一方で、`k` 段外側のメンバー参照には実行時に `k` 回のフィールド読み出しが生じるため、多段の熱いループでは呼び出しコストがわずかに増えるが、既存の仮想メソッド表機構だけで完結し後方互換を保てる利点が上回る。

別案として、内部クラス内の非修飾参照をコンパイル時に静的展開し `_outer` を持たせない案も考えられる。
しかしその案では `Rep2` が `override def un` を定義したときの動的ディスパッチと外側 `var` の共有更新を実現できないため、明示的な `_outer` 参照と仮想メソッド表経由のディスパッチを採る。

## 参考文献

- [ADR 0070: Scala 3 のフロントエンドで、`class`、`trait`、`val` と `var` の定義、および本体付き `enum` を下ろす](0070-scala3-classes-traits-and-patdef-lowering.md)
- [ADR 0305: Scala フロントエンドの型推論](0305-infer-types-in-the-scala-frontend.md)
- [ADR 0359: Scala 3 のオーバーロード解決と System.arraycopy の下ろし](0359-distinguish-scala-overloads-and-lower-arraycopy.md)
- Scala 3 Reference / Scala Language Specification: "Class Definitions", "Inner Classes", and "This and Super"
- 調べた版: `tett23/mimoid` `origin/main`（`664fd64d`）の `languages/scala3/src/lower.rs:564-655,1923-1955,2132-2143,4406-4462,4963-5075,5712-6380,7243-7277,8508-8661,8910-8973,9303-9346`、`languages/scala3/src/classes.rs:146-275`、`languages/scala3/src/typeck/decls.rs:478-555`、`languages/scala3/src/typeck/infer.rs:1209-1223,2840-2852`、`languages/scala3/tests/e2e.rs:1563-1614`、`min/v4_flatabs.scala`、および Docker イメージ `mimoid-ref-scala3:local`
