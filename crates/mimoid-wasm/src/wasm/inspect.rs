use super::*;

use mimoid_ir::read_uleb128_u32_slice as read_u32_leb_slice;

fn read_str_slice<'a>(bytes: &'a [u8], pos: &mut usize) -> Option<&'a str> {
    let len = read_u32_leb_slice(bytes, pos)? as usize;
    let end = pos.checked_add(len)?;
    let slice = bytes.get(*pos..end)?;
    *pos = end;
    std::str::from_utf8(slice).ok()
}

fn skip_wasm_limits(bytes: &[u8], pos: &mut usize) -> Option<()> {
    let flags = *bytes.get(*pos)?;
    *pos += 1;
    let _min = read_u32_leb_slice(bytes, pos)?;
    if (flags & 0x01) != 0 {
        let _max = read_u32_leb_slice(bytes, pos)?;
    }
    Some(())
}

fn count_imported_funcs(payload: &[u8]) -> usize {
    let mut pos = 0usize;
    let Some(count) = read_u32_leb_slice(payload, &mut pos) else {
        return 0;
    };
    let mut imported_funcs = 0usize;
    for _ in 0..count {
        if read_str_slice(payload, &mut pos).is_none()
            || read_str_slice(payload, &mut pos).is_none()
        {
            break;
        }
        let Some(&kind) = payload.get(pos) else {
            break;
        };
        pos += 1;
        match kind {
            0x00 => {
                if read_u32_leb_slice(payload, &mut pos).is_none() {
                    break;
                }
                imported_funcs += 1;
            }
            0x01 => {
                if payload.get(pos).is_none() {
                    break;
                }
                pos += 1;
                if skip_wasm_limits(payload, &mut pos).is_none() {
                    break;
                }
            }
            0x02 => {
                if skip_wasm_limits(payload, &mut pos).is_none() {
                    break;
                }
            }
            0x03 => {
                if pos.checked_add(2).is_none_or(|end| end > payload.len()) {
                    break;
                }
                pos += 2;
            }
            _ => break,
        }
    }
    imported_funcs
}

/// Inspects an emitted WebAssembly module or component binary for section and `Code` function sizes.
#[must_use]
pub fn inspect_wasm_sizes(bytes: &[u8]) -> WasmSizeSummary {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
        return WasmSizeSummary::default();
    }
    let is_core_wasm = bytes[4..8] == [1, 0, 0, 0];
    let mut pos = 8usize;
    let mut sections = Vec::new();
    let mut imported_funcs = 0usize;
    let mut code_funcs = 0usize;
    let mut code_body_bytes = 0usize;
    let mut func_sizes = Vec::new();
    let mut abi_custom_section_bytes = 0usize;

    while pos < bytes.len() {
        let sec_start = pos;
        let id = bytes[pos];
        pos += 1;
        let Some(payload_len) = read_u32_leb_slice(bytes, &mut pos) else {
            break;
        };
        let Some(payload_end) = pos.checked_add(payload_len as usize) else {
            break;
        };
        if payload_end > bytes.len() {
            break;
        }
        let payload = &bytes[pos..payload_end];
        let sec_bytes = payload_end - sec_start;
        pos = payload_end;

        let name = if id == 0 {
            let mut p = 0usize;
            let custom_name = read_str_slice(payload, &mut p).unwrap_or("?");
            if custom_name == "mimoid.abi.v1" {
                abi_custom_section_bytes = abi_custom_section_bytes.saturating_add(sec_bytes);
            }
            format!("Custom({custom_name})")
        } else if is_core_wasm {
            match id {
                1 => "Type".to_owned(),
                2 => {
                    imported_funcs = count_imported_funcs(payload);
                    "Import".to_owned()
                }
                3 => "Function".to_owned(),
                4 => "Table".to_owned(),
                5 => "Memory".to_owned(),
                6 => "Global".to_owned(),
                7 => "Export".to_owned(),
                8 => "Start".to_owned(),
                9 => "Element".to_owned(),
                10 => {
                    let mut cp = 0usize;
                    if let Some(cnt) = read_u32_leb_slice(payload, &mut cp) {
                        code_funcs = cnt as usize;
                        for idx in 0..code_funcs {
                            let Some(body_len) = read_u32_leb_slice(payload, &mut cp) else {
                                break;
                            };
                            let b_len = body_len as usize;
                            code_body_bytes = code_body_bytes.saturating_add(b_len);
                            func_sizes.push(WasmFuncSize {
                                index: imported_funcs + idx,
                                bytes: b_len,
                            });
                            let Some(next_cp) = cp.checked_add(b_len) else {
                                break;
                            };
                            if next_cp > payload.len() {
                                break;
                            }
                            cp = next_cp;
                        }
                    }
                    "Code".to_owned()
                }
                11 => "Data".to_owned(),
                12 => "DataCount".to_owned(),
                _ => format!("Section({id})"),
            }
        } else {
            match id {
                1 => {
                    if code_funcs == 0 && payload.len() >= 8 && &payload[0..4] == b"\0asm" {
                        let inner = inspect_wasm_sizes(payload);
                        if inner.code_funcs > 0 {
                            code_funcs = inner.code_funcs;
                            code_body_bytes = inner.code_body_bytes;
                            func_sizes = inner.top_funcs;
                        }
                    }
                    "CoreModule".to_owned()
                }
                2 => "CoreInstance".to_owned(),
                3 => "CoreType".to_owned(),
                4 => "Component".to_owned(),
                5 => "Instance".to_owned(),
                6 => "Alias".to_owned(),
                7 => "Type".to_owned(),
                8 => "Canon".to_owned(),
                9 => "Start".to_owned(),
                10 => "Import".to_owned(),
                11 => "Export".to_owned(),
                _ => format!("Section({id})"),
            }
        };

        sections.push(WasmSectionSize {
            id,
            name,
            bytes: sec_bytes,
        });
    }

    func_sizes.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.index.cmp(&b.index)));
    func_sizes.truncate(10);

    WasmSizeSummary {
        sections,
        code_funcs,
        code_body_bytes,
        top_funcs: func_sizes,
        abi_custom_section_bytes,
    }
}
