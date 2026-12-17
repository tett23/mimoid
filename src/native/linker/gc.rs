use std::collections::VecDeque;

use super::symtab::{LinkState, SymbolKind};
use super::{LinkConfig, LinkOutputKind};

pub fn mark_reachable_sections(state: &mut LinkState, config: &LinkConfig) {
    let mut worklist = VecDeque::new();

    for sec in &mut state.sections {
        if sec.keep {
            sec.alive = true;
            worklist.push_back(sec.id);
        }
    }

    if let Some(entry_id) = state.entry_symbol_id
        && let SymbolKind::Defined { section_id, .. } = state.symbols[entry_id].kind
        && !state.sections[section_id].alive
    {
        state.sections[section_id].alive = true;
        worklist.push_back(section_id);
    }

    if config.output_kind == LinkOutputKind::SharedLibrary {
        for sym in &state.symbols {
            if sym.is_global
                && let SymbolKind::Defined { section_id, .. } = sym.kind
                && !state.sections[section_id].alive
            {
                state.sections[section_id].alive = true;
                worklist.push_back(section_id);
            }
        }
    }

    while let Some(sec_id) = worklist.pop_front() {
        let targets: Vec<usize> = state.sections[sec_id]
            .relocs
            .iter()
            .filter_map(|r| {
                if let SymbolKind::Defined { section_id, .. } = state.symbols[r.symbol_id].kind {
                    Some(section_id)
                } else {
                    None
                }
            })
            .collect();

        for target_sec in targets {
            if !state.sections[target_sec].alive {
                state.sections[target_sec].alive = true;
                worklist.push_back(target_sec);
            }
        }
    }
}
