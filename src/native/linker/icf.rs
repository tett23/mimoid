use std::collections::{BTreeMap, BTreeSet};

use super::symtab::{LinkState, SymbolKind};
use super::{LinkConfig, LinkOutputKind};

/// Pure Rust SipHash-1-3 (128-bit) for deterministic ICF hashing without external crates.
struct SipHash13 {
    v0: u64,
    v1: u64,
    v2: u64,
    v3: u64,
}

impl SipHash13 {
    fn new(k0: u64, k1: u64) -> Self {
        Self {
            v0: k0 ^ 0x736f_6d65_7073_6575,
            v1: k1 ^ 0x646f_7261_6e64_6f6d,
            v2: k0 ^ 0x6c79_6765_6e65_7261,
            v3: k1 ^ 0x7465_6462_7974_6573 ^ 0xee,
        }
    }

    #[inline]
    fn sip_round(&mut self) {
        self.v0 = self.v0.wrapping_add(self.v1);
        self.v1 = self.v1.rotate_left(13);
        self.v1 ^= self.v0;
        self.v0 = self.v0.rotate_left(32);
        self.v2 = self.v2.wrapping_add(self.v3);
        self.v3 = self.v3.rotate_left(16);
        self.v3 ^= self.v2;
        self.v0 = self.v0.wrapping_add(self.v3);
        self.v3 = self.v3.rotate_left(21);
        self.v3 ^= self.v0;
        self.v2 = self.v2.wrapping_add(self.v1);
        self.v1 = self.v1.rotate_left(17);
        self.v1 ^= self.v2;
        self.v2 = self.v2.rotate_left(32);
    }

    fn write_u64(&mut self, m: u64) {
        self.v3 ^= m;
        self.sip_round();
        self.v0 ^= m;
    }

    fn write_bytes(&mut self, data: &[u8]) {
        self.write_u64(data.len() as u64);
        let (chunks, rem) = data.as_chunks::<8>();
        for chunk in chunks {
            let m = u64::from_le_bytes(*chunk);
            self.write_u64(m);
        }
        if !rem.is_empty() {
            let mut tail = [0u8; 8];
            tail[..rem.len()].copy_from_slice(rem);
            self.write_u64(u64::from_le_bytes(tail));
        }
    }

    fn finish_128(mut self) -> u128 {
        self.v2 ^= 0xee;
        for _ in 0..3 {
            self.sip_round();
        }
        let lo = self.v0 ^ self.v1 ^ self.v2 ^ self.v3;
        self.v1 ^= 0xdd;
        for _ in 0..3 {
            self.sip_round();
        }
        let hi = self.v0 ^ self.v1 ^ self.v2 ^ self.v3;
        (u128::from(hi) << 64) | u128::from(lo)
    }
}

pub fn fold_identical_sections(state: &mut LinkState, config: &LinkConfig) -> usize {
    let mut address_taken: BTreeSet<usize> = BTreeSet::new();

    if let Some(entry_id) = state.entry_symbol_id
        && let SymbolKind::Defined { section_id, .. } = state.symbols[entry_id].kind
    {
        address_taken.insert(section_id);
    }

    if config.output_kind == LinkOutputKind::SharedLibrary {
        for sym in &state.symbols {
            if sym.is_global
                && let SymbolKind::Defined { section_id, .. } = sym.kind
            {
                address_taken.insert(section_id);
            }
        }
    }

    for sec in &state.sections {
        if !sec.alive {
            continue;
        }
        for r in &sec.relocs {
            if !r.kind.is_call_or_branch()
                && let SymbolKind::Defined { section_id, .. } = state.symbols[r.symbol_id].kind
            {
                address_taken.insert(section_id);
            }
        }
    }

    let candidates: Vec<usize> = state
        .sections
        .iter()
        .filter(|s| {
            s.alive
                && s.is_alloc
                && s.is_exec
                && !s.is_write
                && !s.data.is_empty()
                && !address_taken.contains(&s.id)
        })
        .map(|s| s.id)
        .collect();

    if candidates.len() < 2 {
        return 0;
    }

    let candidate_set: BTreeSet<usize> = candidates.iter().copied().collect();
    let mut hashes: Vec<u128> = vec![0; state.sections.len()];

    for &sid in &candidates {
        let sec = &state.sections[sid];
        let mut h = SipHash13::new(0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210);
        h.write_u64(sec.flags);
        h.write_u64(sec.align);
        h.write_bytes(&sec.data);
        h.write_u64(sec.relocs.len() as u64);
        for r in &sec.relocs {
            h.write_u64(r.offset);
            h.write_u64(r.kind as u64);
            h.write_u64(r.addend as u64);
            match &state.symbols[r.symbol_id].kind {
                SymbolKind::Defined { section_id, offset } => {
                    if !candidate_set.contains(section_id) {
                        h.write_u64(1);
                        h.write_u64(*section_id as u64);
                        h.write_u64(*offset);
                    } else {
                        h.write_u64(2);
                        h.write_u64(*offset);
                    }
                }
                SymbolKind::Dynamic { lib_index } => {
                    h.write_u64(3);
                    h.write_u64(*lib_index as u64);
                    h.write_bytes(state.symbols[r.symbol_id].name.as_bytes());
                }
                _ => {
                    h.write_u64(4);
                    h.write_bytes(state.symbols[r.symbol_id].name.as_bytes());
                }
            }
        }
        hashes[sid] = h.finish_128();
    }

    // Iterative hash propagation until unique hash count stabilizes.
    let mut prev_unique = 0usize;
    for _ in 0..8 {
        let mut next_hashes = hashes.clone();
        for &sid in &candidates {
            let sec = &state.sections[sid];
            let mut h = SipHash13::new(hashes[sid] as u64, (hashes[sid] >> 64) as u64);
            for r in &sec.relocs {
                if let SymbolKind::Defined { section_id, .. } = state.symbols[r.symbol_id].kind
                    && candidate_set.contains(&section_id)
                {
                    let th = hashes[section_id];
                    h.write_u64(th as u64);
                    h.write_u64((th >> 64) as u64);
                }
            }
            next_hashes[sid] = h.finish_128();
        }
        hashes = next_hashes;
        let unique: BTreeSet<u128> = candidates.iter().map(|&id| hashes[id]).collect();
        if unique.len() == prev_unique {
            break;
        }
        prev_unique = unique.len();
    }

    let mut groups: BTreeMap<u128, Vec<usize>> = BTreeMap::new();
    for &sid in &candidates {
        groups.entry(hashes[sid]).or_default().push(sid);
    }

    let mut folded_count = 0usize;
    let mut remap: BTreeMap<usize, usize> = BTreeMap::new();

    for (_, ids) in groups {
        if ids.len() < 2 {
            continue;
        }
        let canon = ids[0];
        for &dup in &ids[1..] {
            if sections_structurally_equal(state, canon, dup, &candidate_set) {
                state.sections[dup].folded_into = Some(canon);
                remap.insert(dup, canon);
                folded_count += 1;
            }
        }
    }

    if !remap.is_empty() {
        for sym in &mut state.symbols {
            if let SymbolKind::Defined { section_id, .. } = &mut sym.kind
                && let Some(&canon) = remap.get(section_id)
            {
                *section_id = canon;
            }
        }
    }

    folded_count
}

fn sections_structurally_equal(
    state: &LinkState,
    a: usize,
    b: usize,
    candidate_set: &BTreeSet<usize>,
) -> bool {
    let sa = &state.sections[a];
    let sb = &state.sections[b];
    if sa.data != sb.data || sa.relocs.len() != sb.relocs.len() {
        return false;
    }
    for (ra, rb) in sa.relocs.iter().zip(sb.relocs.iter()) {
        if ra.offset != rb.offset || ra.kind != rb.kind || ra.addend != rb.addend {
            return false;
        }
        match (
            &state.symbols[ra.symbol_id].kind,
            &state.symbols[rb.symbol_id].kind,
        ) {
            (
                SymbolKind::Defined {
                    section_id: sa_id,
                    offset: oa,
                },
                SymbolKind::Defined {
                    section_id: sb_id,
                    offset: ob,
                },
            ) => {
                if oa != ob {
                    return false;
                }
                if !(candidate_set.contains(sa_id) && candidate_set.contains(sb_id))
                    && sa_id != sb_id
                {
                    return false;
                }
            }
            (SymbolKind::Dynamic { lib_index: la }, SymbolKind::Dynamic { lib_index: lb }) => {
                if la != lb || state.symbols[ra.symbol_id].name != state.symbols[rb.symbol_id].name
                {
                    return false;
                }
            }
            _ => {
                if state.symbols[ra.symbol_id].name != state.symbols[rb.symbol_id].name {
                    return false;
                }
            }
        }
    }
    true
}
