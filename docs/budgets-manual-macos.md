# 手で計る macOS の予算

命令数を Apple Silicon の macOS で数える予算である。GitHub Actions の macOS は仮想マシンで、命令数を数えられないため、CI では計らない。割り当てと解放の実装、クロージャを通る末尾呼び出しの変換、Haskell の長い文字列の下ろしかたのどれかを変えたときに、実機で表の「計測のコマンド」を動かし、値を上限と比べて `docs/benchmarks/` に記録する。

命令数を数えられない機械では、計測のコマンドが失敗する。計れないことを、予算を満たしたとは数えない。

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| aarch64 macOS の 264 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 320 | `bin/alloc-insns 264` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
| aarch64 macOS の 528 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 350 | `bin/alloc-insns 528` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
| aarch64 macOS の 4000 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 850 | `bin/alloc-insns 4000` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
| aarch64 macOS の 16000 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 2500 | `bin/alloc-insns 16000` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
| aarch64 macOS の 64000 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 9000 | `bin/alloc-insns 64000` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
| aarch64 macOS の短い実行形式の命令数 | 解放を入れる前に対する割合の最大（%、5 回の中央値） | <= | 103 | `bin/exe-heap-cost short` | [ADR 0239 A2](adr/0239-reclaim-values-in-native-executables.md) |
| aarch64 macOS の長い実行形式の命令数 | 解放を入れる前に対する割合の最大（%、5 回の中央値） | <= | 180 | `bin/exe-heap-cost long` | [ADR 0239 A3](adr/0239-reclaim-values-in-native-executables.md) |
| aarch64 macOS の長い実行形式のメモリー | 最大の常駐量（MB、5 回の中央値） | <= | 30 | `bin/exe-heap-cost memory` | [ADR 0239 A3](adr/0239-reclaim-values-in-native-executables.md) |
| aarch64 macOS のサンクとセルを使う実行形式の命令数 | 解放を入れる前に対する割合の最大（%、5 回の中央値） | <= | 140 | `bin/exe-heap-cost cells` | [ADR 0239 A5](adr/0239-reclaim-values-in-native-executables.md) |
| ループでない `maybe` の命令数 | クロージャを通る末尾呼び出しの変換を入れる直前の版に対する、`benchmarks/closure-cycles/maybe.hs` を動かす Node.js の命令数の比（倍） | <= | 1.02 | `bin/adr0237-ratio maybe` | [ADR 0264 A3](adr/0264-stop-allocating-trampoline-cells.md) |
| `(.)` を重ねた関数の命令数 | クロージャを通る末尾呼び出しの変換を入れる直前の版に対する、`benchmarks/closure-cycles/compose.hs` を動かす Node.js の命令数の比（倍） | <= | 1.10 | `bin/adr0237-ratio compose` | [ADR 0264 A3](adr/0264-stop-allocating-trampoline-cells.md) |
| 300 回の `maybe` のループの命令数 | クロージャを通る末尾呼び出しの変換を入れる直前の版に対する、`benchmarks/closure-cycles/short-loops.hs` を動かす Node.js の命令数の比（倍） | <= | 1.10 | `bin/adr0237-ratio short-loops` | [ADR 0264 A3](adr/0264-stop-allocating-trampoline-cells.md) |
| ループでない `maybe` の Wasm の大きさ | クロージャを通る末尾呼び出しの変換を入れる直前の版に対する、`benchmarks/closure-cycles/maybe.hs` の Wasm の大きさの比（倍） | <= | 1.01 | `bin/adr0237-ratio size` | [ADR 0264 A3](adr/0264-stop-allocating-trampoline-cells.md) |
| ループでない `maybe` のコンパイルの命令数 | クロージャを通る末尾呼び出しの変換を入れる直前の版に対する、`benchmarks/closure-cycles/maybe.hs` を Wasm にするコンパイルの命令数の比（倍） | <= | 1.15 | `bin/adr0237-ratio compile` | [ADR 0264 A3](adr/0264-stop-allocating-trampoline-cells.md) |
| aarch64 macOS の Haskell の長い文字列を読む命令数 | 4000 字のリテラルを読む命令数の、入れ子の `Cons` の形に対する比（倍、5 回の最小値） | <= | 10 | `bin/haskell-string-cost` | [ADR 0219 A5](adr/0219-compile-long-haskell-literals.md) |
