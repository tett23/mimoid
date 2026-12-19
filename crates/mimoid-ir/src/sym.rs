//! Dependency-free string interning (`SymTable`), dense symbol maps, and `BitSet`.

/// Dense 32-bit symbol identifier allocated sequentially by [`SymTable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SymId(pub u32);

impl SymId {
    /// Returns the zero-based index as `usize`.
    #[inline]
    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// Computes the 32-bit FNV-1a hash of `s`.
#[inline]
#[must_use]
pub fn fnv1a_32(s: &str) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for &b in s.as_bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[derive(Debug, Clone, Copy)]
struct SymSlot {
    hash: u32,
    id_plus_1: u32,
}

impl SymSlot {
    const EMPTY: Self = Self {
        hash: 0,
        id_plus_1: 0,
    };
}

/// Open-addressing FNV-1a string interner backed by a contiguous `Vec<String>` arena.
#[derive(Debug, Clone, Default)]
pub struct SymTable {
    names: Vec<String>,
    slots: Vec<SymSlot>,
}

impl SymTable {
    /// Creates an empty symbol table without initial allocation.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            names: Vec::new(),
            slots: Vec::new(),
        }
    }

    /// Creates a symbol table pre-sized for at least `cap` distinct symbols.
    #[must_use]
    pub fn with_capacity(cap: usize) -> Self {
        if cap == 0 {
            return Self::new();
        }
        let slot_cap = ((cap.saturating_mul(10) / 7) + 1)
            .max(16)
            .next_power_of_two();
        Self {
            names: Vec::with_capacity(cap),
            slots: vec![SymSlot::EMPTY; slot_cap],
        }
    }

    /// Returns the number of interned symbols.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Returns `true` if no symbols have been interned.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Iterates `(SymId, &str)` pairs in allocation order.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (SymId, &str)> {
        self.names
            .iter()
            .enumerate()
            .map(|(i, s)| (SymId(i as u32), s.as_str()))
    }

    /// Clears all interned symbols while retaining allocated backing buffers.
    pub fn clear(&mut self) {
        self.names.clear();
        self.slots.fill(SymSlot::EMPTY);
    }

    /// Returns the [`SymId`] for `s` if already interned.
    #[inline]
    #[must_use]
    pub fn get(&self, s: &str) -> Option<SymId> {
        if self.slots.is_empty() {
            return None;
        }
        let hash = fnv1a_32(s);
        self.probe(hash, s).ok()
    }

    /// Resolves `id` back to its interned string slice.
    #[inline]
    #[must_use]
    pub fn resolve(&self, id: SymId) -> &str {
        &self.names[id.0 as usize]
    }

    /// Interns `s`, allocating a fresh [`SymId`] if not already present.
    pub fn intern(&mut self, s: &str) -> SymId {
        let hash = fnv1a_32(s);
        if !self.slots.is_empty()
            && let Ok(id) = self.probe(hash, s)
        {
            return id;
        }
        self.insert_new(hash, s.to_owned())
    }

    /// Interns an owned `String`, avoiding a copy if `s` is not yet present.
    pub fn intern_owned(&mut self, s: String) -> SymId {
        let hash = fnv1a_32(&s);
        if !self.slots.is_empty()
            && let Ok(id) = self.probe(hash, &s)
        {
            return id;
        }
        self.insert_new(hash, s)
    }

    #[inline]
    fn probe(&self, hash: u32, s: &str) -> Result<SymId, usize> {
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let slot = self.slots[idx];
            if slot.id_plus_1 == 0 {
                return Err(idx);
            }
            if slot.hash == hash {
                let id = slot.id_plus_1 - 1;
                if self.names[id as usize] == s {
                    return Ok(SymId(id));
                }
            }
            idx = (idx + 1) & mask;
        }
    }

    fn insert_new(&mut self, hash: u32, s: String) -> SymId {
        self.ensure_capacity_for_one();
        let slot_idx = match self.probe(hash, &s) {
            Ok(id) => return id,
            Err(idx) => idx,
        };
        let raw_id = self.names.len();
        assert!(raw_id < (u32::MAX as usize), "SymTable overflow");
        let id = raw_id as u32;
        self.names.push(s);
        self.slots[slot_idx] = SymSlot {
            hash,
            id_plus_1: id + 1,
        };
        SymId(id)
    }

    fn ensure_capacity_for_one(&mut self) {
        if self.slots.is_empty() {
            self.slots = vec![SymSlot::EMPTY; 16];
            return;
        }
        if (self.names.len() + 1) * 10 > self.slots.len() * 7 {
            let new_cap = (self.slots.len() * 2).max(16);
            let mut new_slots = vec![SymSlot::EMPTY; new_cap];
            let mask = new_cap - 1;
            for (raw_id, name) in self.names.iter().enumerate() {
                let hash = fnv1a_32(name);
                let mut idx = (hash as usize) & mask;
                while new_slots[idx].id_plus_1 != 0 {
                    idx = (idx + 1) & mask;
                }
                new_slots[idx] = SymSlot {
                    hash,
                    id_plus_1: (raw_id as u32) + 1,
                };
            }
            self.slots = new_slots;
        }
    }
}

/// Zero-copy open-addressing FNV-1a string interner borrowing `&'a str` slices.
#[derive(Debug, Clone, Default)]
pub struct RefSymTable<'a> {
    names: Vec<&'a str>,
    slots: Vec<SymSlot>,
}

impl<'a> RefSymTable<'a> {
    /// Creates an empty borrowed symbol table.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            names: Vec::new(),
            slots: Vec::new(),
        }
    }

    /// Creates a borrowed symbol table pre-sized for `cap` distinct symbols.
    #[must_use]
    pub fn with_capacity(cap: usize) -> Self {
        if cap == 0 {
            return Self::new();
        }
        let slot_cap = ((cap.saturating_mul(10) / 7) + 1)
            .max(16)
            .next_power_of_two();
        Self {
            names: Vec::with_capacity(cap),
            slots: vec![SymSlot::EMPTY; slot_cap],
        }
    }

    /// Returns the number of interned symbols.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Returns `true` if empty.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Returns the [`SymId`] for `s` if present.
    #[inline]
    #[must_use]
    pub fn get(&self, s: &str) -> Option<SymId> {
        if self.slots.is_empty() {
            return None;
        }
        let hash = fnv1a_32(s);
        self.probe(hash, s).ok()
    }

    /// Resolves `id` back to its string slice.
    #[inline]
    #[must_use]
    pub fn resolve(&self, id: SymId) -> &'a str {
        self.names[id.0 as usize]
    }

    /// Interns `s`, allocating a fresh [`SymId`] if not already present.
    pub fn intern(&mut self, s: &'a str) -> SymId {
        let hash = fnv1a_32(s);
        if !self.slots.is_empty()
            && let Ok(id) = self.probe(hash, s)
        {
            return id;
        }
        self.ensure_capacity_for_one();
        let slot_idx = match self.probe(hash, s) {
            Ok(id) => return id,
            Err(idx) => idx,
        };
        let raw_id = self.names.len();
        assert!(raw_id < (u32::MAX as usize), "RefSymTable overflow");
        let id = raw_id as u32;
        self.names.push(s);
        self.slots[slot_idx] = SymSlot {
            hash,
            id_plus_1: id + 1,
        };
        SymId(id)
    }

    #[inline]
    fn probe(&self, hash: u32, s: &str) -> Result<SymId, usize> {
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let slot = self.slots[idx];
            if slot.id_plus_1 == 0 {
                return Err(idx);
            }
            if slot.hash == hash {
                let id = slot.id_plus_1 - 1;
                if self.names[id as usize] == s {
                    return Ok(SymId(id));
                }
            }
            idx = (idx + 1) & mask;
        }
    }

    fn ensure_capacity_for_one(&mut self) {
        if self.slots.is_empty() {
            self.slots = vec![SymSlot::EMPTY; 16];
            return;
        }
        if (self.names.len() + 1) * 10 > self.slots.len() * 7 {
            let new_cap = (self.slots.len() * 2).max(16);
            let mut new_slots = vec![SymSlot::EMPTY; new_cap];
            let mask = new_cap - 1;
            for (raw_id, name) in self.names.iter().enumerate() {
                let hash = fnv1a_32(name);
                let mut idx = (hash as usize) & mask;
                while new_slots[idx].id_plus_1 != 0 {
                    idx = (idx + 1) & mask;
                }
                new_slots[idx] = SymSlot {
                    hash,
                    id_plus_1: (raw_id as u32) + 1,
                };
            }
            self.slots = new_slots;
        }
    }
}

/// String-keyed dense map backed by [`SymTable`] and `Vec<V>`.
#[derive(Debug, Clone, Default)]
pub struct SymMap<V> {
    syms: SymTable,
    values: Vec<V>,
}

impl<V> SymMap<V> {
    /// Creates an empty map.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            syms: SymTable::new(),
            values: Vec::new(),
        }
    }

    /// Creates a map pre-sized for `cap` entries.
    #[must_use]
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            syms: SymTable::with_capacity(cap),
            values: Vec::with_capacity(cap),
        }
    }

    /// Inserts or updates `key` with `val`, returning the previous value if overwritten.
    pub fn insert(&mut self, key: &str, val: V) -> Option<V> {
        let id = self.syms.intern(key);
        let idx = id.as_usize();
        if idx < self.values.len() {
            Some(std::mem::replace(&mut self.values[idx], val))
        } else {
            debug_assert_eq!(idx, self.values.len());
            self.values.push(val);
            None
        }
    }

    /// Returns a reference to the value for `key`.
    #[inline]
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&V> {
        self.syms.get(key).map(|id| &self.values[id.as_usize()])
    }

    /// Returns a mutable reference to the value for `key`.
    #[inline]
    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.syms.get(key).map(|id| &mut self.values[id.as_usize()])
    }

    /// Returns `true` if `key` is present.
    #[inline]
    #[must_use]
    pub fn contains_key(&self, key: &str) -> bool {
        self.syms.get(key).is_some()
    }

    /// Returns the number of entries.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Returns `true` if empty.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// Dense [`SymId`]-indexed side table providing O(1) array lookups without hashing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymIdMap<V> {
    slots: Vec<Option<V>>,
}

impl<V> Default for SymIdMap<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> SymIdMap<V> {
    /// Creates an empty map without initial allocation.
    #[must_use]
    pub const fn new() -> Self {
        Self { slots: Vec::new() }
    }

    /// Creates a map pre-allocated for at least `cap` symbol indices.
    #[must_use]
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            slots: Vec::with_capacity(cap),
        }
    }

    /// Inserts or replaces the value stored at `id`, returning the previous value.
    pub fn insert(&mut self, id: SymId, val: V) -> Option<V> {
        let idx = id.as_usize();
        if idx >= self.slots.len() {
            self.slots.resize_with(idx + 1, || None);
        }
        self.slots[idx].replace(val)
    }

    /// Returns a reference to the value stored at `id`.
    #[inline]
    #[must_use]
    pub fn get(&self, id: SymId) -> Option<&V> {
        self.slots.get(id.as_usize()).and_then(Option::as_ref)
    }

    /// Returns a mutable reference to the value stored at `id`.
    #[inline]
    pub fn get_mut(&mut self, id: SymId) -> Option<&mut V> {
        self.slots.get_mut(id.as_usize()).and_then(Option::as_mut)
    }

    /// Removes and returns the value stored at `id`.
    pub fn remove(&mut self, id: SymId) -> Option<V> {
        self.slots.get_mut(id.as_usize()).and_then(Option::take)
    }

    /// Returns `true` if `id` has a value stored.
    #[inline]
    #[must_use]
    pub fn contains_key(&self, id: SymId) -> bool {
        self.get(id).is_some()
    }

    /// Clears all stored values while retaining allocated backing storage.
    pub fn clear(&mut self) {
        self.slots.clear();
    }

    /// Returns the number of populated entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    /// Returns `true` if no entries are populated.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Iterates `(SymId, &V)` over all populated entries in ascending `SymId` order.
    pub fn iter(&self) -> impl Iterator<Item = (SymId, &V)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.as_ref().map(|val| (SymId(i as u32), val)))
    }

    /// Iterates `&V` over all populated entries.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.slots.iter().filter_map(Option::as_ref)
    }

    /// Iterates `SymId` over all populated entries.
    pub fn keys(&self) -> impl Iterator<Item = SymId> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.is_some().then_some(SymId(i as u32)))
    }
}

impl<V> std::ops::Index<SymId> for SymIdMap<V> {
    type Output = V;

    #[inline]
    fn index(&self, id: SymId) -> &Self::Output {
        self.get(id).expect("no entry found for SymId")
    }
}

/// Compact growable bitset indexed by `usize`.
#[derive(Debug, Clone, Default)]
pub struct BitSet {
    words: Vec<u64>,
}

impl PartialEq for BitSet {
    fn eq(&self, other: &Self) -> bool {
        let common = self.words.len().min(other.words.len());
        if self.words[..common] != other.words[..common] {
            return false;
        }
        self.words[common..].iter().all(|&w| w == 0)
            && other.words[common..].iter().all(|&w| w == 0)
    }
}

impl Eq for BitSet {}

impl BitSet {
    /// Creates an empty bitset.
    #[must_use]
    pub const fn new() -> Self {
        Self { words: Vec::new() }
    }

    /// Creates a zeroed bitset pre-allocated for `nbits` bits.
    #[must_use]
    pub fn with_bits(nbits: usize) -> Self {
        let nwords = nbits.div_ceil(64);
        Self {
            words: vec![0; nwords],
        }
    }

    /// Ensures space for at least `nbits` bits without clearing existing bits.
    pub fn ensure_bits(&mut self, nbits: usize) {
        let nwords = nbits.div_ceil(64);
        if self.words.len() < nwords {
            self.words.resize(nwords, 0);
        }
    }

    /// Clears all bits while keeping capacity.
    pub fn clear(&mut self) {
        self.words.fill(0);
    }

    /// Replaces all bits in `self` with `other`, reusing capacity.
    pub fn copy_from(&mut self, other: &Self) {
        self.words.clear();
        self.words.extend_from_slice(&other.words);
    }

    /// Intersects `self` with `other` in place.
    pub fn intersect_with(&mut self, other: &Self) {
        let common = self.words.len().min(other.words.len());
        for i in 0..common {
            self.words[i] &= other.words[i];
        }
        if self.words.len() > common {
            self.words[common..].fill(0);
        }
    }

    /// Sets bit `idx`, returning `true` if it was previously unset.
    #[inline]
    pub fn insert(&mut self, idx: usize) -> bool {
        let word = idx >> 6;
        let mask = 1u64 << (idx & 63);
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        let prev = self.words[word];
        self.words[word] = prev | mask;
        (prev & mask) == 0
    }

    /// Clears bit `idx`, returning `true` if it was previously set.
    #[inline]
    pub fn remove(&mut self, idx: usize) -> bool {
        let word = idx >> 6;
        if word >= self.words.len() {
            return false;
        }
        let mask = 1u64 << (idx & 63);
        let prev = self.words[word];
        self.words[word] = prev & !mask;
        (prev & mask) != 0
    }

    /// Returns `true` if bit `idx` is set.
    #[inline]
    #[must_use]
    pub fn contains(&self, idx: usize) -> bool {
        let word = idx >> 6;
        word < self.words.len() && (self.words[word] & (1u64 << (idx & 63))) != 0
    }

    /// Unions `other` into `self`, returning `true` if any bit changed.
    pub fn union_with(&mut self, other: &Self) -> bool {
        let mut changed = false;
        for (i, &ow) in other.words.iter().enumerate() {
            if ow == 0 {
                continue;
            }
            if i >= self.words.len() {
                self.words.resize(i + 1, 0);
            }
            let old = self.words[i];
            let merged = old | ow;
            if merged != old {
                self.words[i] = merged;
                changed = true;
            }
        }
        changed
    }

    /// Clears every bit in `self` that is set in `other`, returning `true` if any bit changed.
    pub fn difference_with(&mut self, other: &Self) -> bool {
        let common = self.words.len().min(other.words.len());
        let mut changed = false;
        for i in 0..common {
            let old = self.words[i];
            let next = old & !other.words[i];
            if next != old {
                self.words[i] = next;
                changed = true;
            }
        }
        changed
    }

    /// Returns `true` if every bit set in `self` is also set in `other`.
    #[must_use]
    pub fn is_subset(&self, other: &Self) -> bool {
        for (i, &w) in self.words.iter().enumerate() {
            if w == 0 {
                continue;
            }
            let ow = other.words.get(i).copied().unwrap_or(0);
            if (w & !ow) != 0 {
                return false;
            }
        }
        true
    }

    /// Returns `true` if `self` and `other` share no set bits.
    #[must_use]
    pub fn is_disjoint(&self, other: &Self) -> bool {
        let common = self.words.len().min(other.words.len());
        (0..common).all(|i| (self.words[i] & other.words[i]) == 0)
    }

    /// Returns `true` if no bits are set.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&w| w == 0)
    }

    /// Iterates set bit indices in ascending order.
    #[must_use]
    pub fn iter(&self) -> BitSetIter<'_> {
        BitSetIter {
            words: &self.words,
            word_idx: 0,
            current: self.words.first().copied().unwrap_or(0),
        }
    }
}

/// Iterator over set bit indices in a [`BitSet`].
pub struct BitSetIter<'a> {
    words: &'a [u64],
    word_idx: usize,
    current: u64,
}

impl Iterator for BitSetIter<'_> {
    type Item = usize;

    #[inline]
    fn next(&mut self) -> Option<usize> {
        while self.current == 0 {
            self.word_idx += 1;
            if self.word_idx >= self.words.len() {
                return None;
            }
            self.current = self.words[self.word_idx];
        }
        let bit = self.current.trailing_zeros() as usize;
        self.current &= self.current - 1;
        Some((self.word_idx << 6) + bit)
    }
}

/// Computes strongly connected components of a directed graph using Tarjan's algorithm.
///
/// Each returned component is in reverse topological order of the condensation DAG
/// (sinks appear first). Self-loops appear as single-element components whose node
/// satisfies `adj[v].contains(&v)`.
#[must_use]
pub fn tarjan_sccs(adj: &[Vec<usize>]) -> Vec<Vec<usize>> {
    struct State {
        index: usize,
        indices: Vec<Option<usize>>,
        lowlink: Vec<usize>,
        on_stack: Vec<bool>,
        stack: Vec<usize>,
        sccs: Vec<Vec<usize>>,
    }
    fn strongconnect(v: usize, adj: &[Vec<usize>], st: &mut State) {
        st.indices[v] = Some(st.index);
        st.lowlink[v] = st.index;
        st.index += 1;
        st.stack.push(v);
        st.on_stack[v] = true;
        for &w in &adj[v] {
            if st.indices[w].is_none() {
                strongconnect(w, adj, st);
                if st.lowlink[w] < st.lowlink[v] {
                    st.lowlink[v] = st.lowlink[w];
                }
            } else if st.on_stack[w]
                && let Some(idx_w) = st.indices[w]
                && idx_w < st.lowlink[v]
            {
                st.lowlink[v] = idx_w;
            }
        }
        if Some(st.lowlink[v]) == st.indices[v] {
            let mut scc = Vec::new();
            while let Some(w) = st.stack.pop() {
                st.on_stack[w] = false;
                scc.push(w);
                if w == v {
                    break;
                }
            }
            st.sccs.push(scc);
        }
    }
    let n = adj.len();
    let mut st = State {
        index: 0,
        indices: vec![None; n],
        lowlink: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        sccs: Vec::new(),
    };
    for v in 0..n {
        if st.indices[v].is_none() {
            strongconnect(v, adj, &mut st);
        }
    }
    st.sccs
}

/// Decodes an unsigned LEB128-encoded `u32` from `bytes` starting at `*pos`.
///
/// Advances `*pos` past the consumed bytes on success. Returns `None` on
/// premature EOF, values exceeding `u32::MAX` (including a 5th byte above `0x0F`),
/// or encodings spanning more than 5 bytes.
#[must_use]
pub fn read_uleb128_u32_slice(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let mut res = 0u32;
    let mut shift = 0u32;
    loop {
        let b = *bytes.get(*pos)?;
        *pos += 1;
        if shift >= 35 || (shift == 28 && b > 0x0f) {
            return None;
        }
        res |= u32::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Some(res);
        }
        shift += 7;
    }
}
