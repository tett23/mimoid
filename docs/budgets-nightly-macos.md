# macOS の夜間予算

命令数を Apple Silicon の macOS で数える予算である。ほかの予算は Linux で測るため、表を分ける。

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| aarch64 macOS の 264 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 320 | `bin/alloc-insns 264` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
| aarch64 macOS の 528 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 350 | `bin/alloc-insns 528` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
| aarch64 macOS の 4000 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 850 | `bin/alloc-insns 4000` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
| aarch64 macOS の 16000 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 2500 | `bin/alloc-insns 16000` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
| aarch64 macOS の 64000 バイトの割り当てと解放 | `__mimoid_alloc` と `__mimoid_drop` の 1 組の命令数（本、5 回の中央値） | <= | 9000 | `bin/alloc-insns 64000` | [ADR 0222 A3](adr/0222-allocate-large-blocks-from-spans.md) |
