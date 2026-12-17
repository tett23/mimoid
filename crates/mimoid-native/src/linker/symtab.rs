use std::collections::{BTreeMap, BTreeSet};

use super::input::{ParsedArchive, ParsedObject, ParsedUnit, SymbolBinding};
use super::{LinkConfig, LinkError, LinkOutputKind, LinkReloc, LinkSection};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolKind {
    Defined { section_id: usize, offset: u64 },
    Dynamic { lib_index: usize },
    Common { size: u64 },
    Absolute(u64),
    Undefined,
}

#[derive(Debug, Clone)]
pub struct ResolvedSymbol {
    pub id: usize,
    pub name: String,
    pub kind: SymbolKind,
    pub is_global: bool,
    pub is_weak: bool,
}

pub struct LinkState {
    pub sections: Vec<LinkSection>,
    pub symbols: Vec<ResolvedSymbol>,
    pub global_sym_by_name: BTreeMap<String, usize>,
    pub shared_libs: Vec<String>,
    pub archive_members_loaded: Vec<String>,
    pub entry_symbol_id: Option<usize>,
}

pub fn resolve_symbols(
    units: Vec<ParsedUnit>,
    config: &LinkConfig,
) -> Result<LinkState, LinkError> {
    let mut state = LinkState {
        sections: Vec::new(),
        symbols: Vec::new(),
        global_sym_by_name: BTreeMap::new(),
        shared_libs: Vec::new(),
        archive_members_loaded: Vec::new(),
        entry_symbol_id: None,
    };

    let mut archives: Vec<ParsedArchive> = Vec::new();
    let mut dylib_exports: BTreeMap<String, usize> = BTreeMap::new();
    let mut unit_counter = 0usize;

    for unit in units {
        match unit {
            ParsedUnit::Object(obj) => {
                ingest_object(&mut state, unit_counter, &obj)?;
                unit_counter += 1;
            }
            ParsedUnit::SharedLib(lib) => {
                let lib_idx = state.shared_libs.len();
                state.shared_libs.push(lib.install_name);
                for sym in lib.symbols {
                    dylib_exports.entry(sym).or_insert(lib_idx);
                }
            }
            ParsedUnit::Archive(ar) => {
                archives.push(ar);
            }
        }
    }

    // Index archive member definitions for on-demand resolution.
    let mut ar_index: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for (ai, ar) in archives.iter().enumerate() {
        for (mi, member) in ar.members.iter().enumerate() {
            for sym in &member.symbols {
                if sym.binding != SymbolBinding::Local
                    && (sym.section_index.is_some() || sym.is_common || sym.is_abs)
                    && !sym.name.is_empty()
                {
                    ar_index.entry(sym.name.clone()).or_default().push((ai, mi));
                }
            }
        }
    }

    let mut loaded_members: BTreeSet<(usize, usize)> = BTreeSet::new();
    loop {
        let undef_names: Vec<String> = state
            .symbols
            .iter()
            .filter(|s| s.is_global && s.kind == SymbolKind::Undefined && !s.is_weak)
            .map(|s| s.name.clone())
            .collect();

        let mut progress = false;
        for name in undef_names {
            // Re-check if resolved by an earlier member in this pass.
            if let Some(&sid) = state.global_sym_by_name.get(&name)
                && state.symbols[sid].kind != SymbolKind::Undefined
            {
                continue;
            }
            if let Some(candidates) = ar_index.get(&name) {
                for &(ai, mi) in candidates {
                    if loaded_members.insert((ai, mi)) {
                        let member = &archives[ai].members[mi];
                        state.archive_members_loaded.push(member.name.clone());
                        ingest_object(&mut state, unit_counter, member)?;
                        unit_counter += 1;
                        progress = true;
                        break;
                    }
                }
            }
        }
        if !progress {
            break;
        }
    }

    // Bind remaining undefined global symbols to loaded shared libraries.
    for sym in &mut state.symbols {
        if sym.is_global
            && sym.kind == SymbolKind::Undefined
            && let Some(&lib_index) = dylib_exports.get(&sym.name)
        {
            sym.kind = SymbolKind::Dynamic { lib_index };
        }
    }

    // Allocate any remaining Common symbols into a synthetic .bss section.
    let mut common_size = 0u64;
    let mut common_syms = Vec::new();
    for sym in &state.symbols {
        if let SymbolKind::Common { size } = sym.kind {
            let off = (common_size + 7) & !7;
            common_syms.push((sym.id, off));
            common_size = off + size.max(8);
        }
    }
    if !common_syms.is_empty() {
        let bss_sec_id = state.sections.len();
        state.sections.push(LinkSection {
            id: bss_sec_id,
            unit_id: unit_counter,
            name: ".bss".to_owned(),
            segment: "__DATA".to_owned(),
            align: 8,
            flags: 0x3,
            data: vec![0u8; common_size as usize],
            relocs: Vec::new(),
            is_alloc: true,
            is_exec: false,
            is_write: true,
            keep: false,
            alive: false,
            folded_into: None,
        });
        for (sid, off) in common_syms {
            state.symbols[sid].kind = SymbolKind::Defined {
                section_id: bss_sec_id,
                offset: off,
            };
        }
    }

    // Check entry symbol for executables.
    if matches!(
        config.output_kind,
        LinkOutputKind::StaticExecutable | LinkOutputKind::DynamicExecutable
    ) {
        let entry_id = state
            .global_sym_by_name
            .get(&config.entry_symbol)
            .copied()
            .ok_or_else(|| {
                LinkError::new(format!("undefined entry symbol '{}'", config.entry_symbol))
            })?;
        if !matches!(state.symbols[entry_id].kind, SymbolKind::Defined { .. }) {
            return Err(LinkError::new(format!(
                "entry symbol '{}' is not defined",
                config.entry_symbol
            )));
        }
        state.entry_symbol_id = Some(entry_id);
    }

    // Verify no strong undefined symbols remain.
    let mut missing = Vec::new();
    for sym in &state.symbols {
        if sym.is_global && sym.kind == SymbolKind::Undefined && !sym.is_weak {
            missing.push(sym.name.clone());
        }
    }
    if !missing.is_empty() {
        missing.sort();
        missing.dedup();
        return Err(LinkError::new(format!(
            "undefined symbol(s): {}",
            missing.join(", ")
        )));
    }

    Ok(state)
}

fn ingest_object(
    state: &mut LinkState,
    unit_id: usize,
    obj: &ParsedObject,
) -> Result<(), LinkError> {
    let base_sec_id = state.sections.len();
    for (local_idx, sec) in obj.sections.iter().enumerate() {
        let id = base_sec_id + local_idx;
        state.sections.push(LinkSection {
            id,
            unit_id,
            name: sec.name.clone(),
            segment: sec.segment.clone(),
            align: sec.align,
            flags: sec.flags,
            data: sec.data.clone(),
            relocs: Vec::new(),
            is_alloc: sec.is_alloc,
            is_exec: sec.is_exec,
            is_write: sec.is_write,
            keep: sec.keep,
            alive: false,
            folded_into: None,
        });
    }

    // Map obj.symbols[i] -> global/local ResolvedSymbol id
    let mut sym_map: Vec<usize> = Vec::with_capacity(obj.symbols.len());
    for ps in &obj.symbols {
        let def_kind = if let Some(sec_idx) = ps.section_index {
            SymbolKind::Defined {
                section_id: base_sec_id + sec_idx,
                offset: ps.offset,
            }
        } else if ps.is_common {
            SymbolKind::Common { size: ps.size }
        } else if ps.is_abs {
            SymbolKind::Absolute(ps.offset)
        } else {
            SymbolKind::Undefined
        };

        if ps.binding == SymbolBinding::Local || ps.name.is_empty() {
            let id = state.symbols.len();
            state.symbols.push(ResolvedSymbol {
                id,
                name: ps.name.clone(),
                kind: def_kind,
                is_global: false,
                is_weak: false,
            });
            sym_map.push(id);
            continue;
        }

        let is_weak = ps.binding == SymbolBinding::Weak;
        if let Some(&existing_id) = state.global_sym_by_name.get(&ps.name) {
            let existing = &mut state.symbols[existing_id];
            match (&existing.kind, &def_kind) {
                (SymbolKind::Undefined, _) => {
                    existing.kind = def_kind;
                    existing.is_weak = is_weak;
                }
                (_, SymbolKind::Undefined) => {}
                (SymbolKind::Common { .. }, SymbolKind::Defined { .. }) => {
                    existing.kind = def_kind;
                    existing.is_weak = is_weak;
                }
                (SymbolKind::Defined { .. }, SymbolKind::Common { .. }) => {}
                (SymbolKind::Defined { .. }, SymbolKind::Defined { .. }) => {
                    if existing.is_weak && !is_weak {
                        existing.kind = def_kind;
                        existing.is_weak = false;
                    } else if !existing.is_weak && !is_weak {
                        return Err(LinkError::new(format!(
                            "duplicate symbol '{}' in '{}'",
                            ps.name, obj.name
                        )));
                    }
                }
                _ => {}
            }
            sym_map.push(existing_id);
        } else {
            let id = state.symbols.len();
            state.symbols.push(ResolvedSymbol {
                id,
                name: ps.name.clone(),
                kind: def_kind,
                is_global: true,
                is_weak,
            });
            state.global_sym_by_name.insert(ps.name.clone(), id);
            sym_map.push(id);
        }
    }

    // Wire up relocations
    for (local_idx, sec) in obj.sections.iter().enumerate() {
        let sec_id = base_sec_id + local_idx;
        for r in &sec.relocs {
            let symbol_id = if let Some(target_sec_local) = r.target_section_index {
                let id = state.symbols.len();
                state.symbols.push(ResolvedSymbol {
                    id,
                    name: format!("__sec_{}_{}", unit_id, target_sec_local),
                    kind: SymbolKind::Defined {
                        section_id: base_sec_id + target_sec_local,
                        offset: 0,
                    },
                    is_global: false,
                    is_weak: false,
                });
                id
            } else if let Some(&sid) = sym_map.get(r.sym_index) {
                sid
            } else {
                return Err(LinkError::new(format!(
                    "relocation in '{}' references invalid symbol index {}",
                    obj.name, r.sym_index
                )));
            };
            state.sections[sec_id].relocs.push(LinkReloc {
                offset: r.offset,
                kind: r.kind,
                symbol_id,
                addend: r.addend,
            });
        }
    }

    Ok(())
}
