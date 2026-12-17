use super::{SsaFunc, dce_ssa, for_each_inst_input, inst_dst, is_pure_dce_inst, term_inputs};

pub(super) fn use_counts(func: &SsaFunc) -> Vec<usize> {
    let mut uses = vec![0; func.num_vregs];
    for block in &func.blocks {
        for inst in &block.insts {
            for_each_inst_input(inst, |input| {
                if let Some(count) = uses.get_mut(input) {
                    *count += 1;
                }
            });
        }
        for input in term_inputs(&block.term) {
            if let Some(count) = uses.get_mut(input) {
                *count += 1;
            }
        }
    }
    uses
}

/// Removes the same unused pure instructions as iterative DCE, without rescanning all uses.
pub(super) fn eliminate_with_worklist(func: &mut SsaFunc) -> bool {
    let mut uses = use_counts(func);
    let mut pending = Vec::new();
    for block in &func.blocks {
        for inst in &block.insts {
            if is_pure_dce_inst(inst)
                && let Some(dst) = inst_dst(inst)
                && uses.get(dst) == Some(&0)
            {
                pending.push(dst);
            }
        }
    }
    if pending.is_empty() {
        return false;
    }

    let mut definitions = vec![None; func.num_vregs];
    for (block, body) in func.blocks.iter().enumerate() {
        for (index, inst) in body.insts.iter().enumerate() {
            if let Some(definition) = inst_dst(inst).and_then(|dst| definitions.get_mut(dst))
                && definition.replace((block, index)).is_some()
            {
                // The worklist indexes a unique defining instruction per value.
                return dce_ssa(func);
            }
        }
    }

    let mut removed = vec![false; func.num_vregs];
    while let Some(dst) = pending.pop() {
        let (block, index) = definitions[dst].expect("worklist values have a definition");
        let inst = &func.blocks[block].insts[index];
        if !is_pure_dce_inst(inst) {
            continue;
        }
        removed[dst] = true;
        for_each_inst_input(inst, |input| {
            if let Some(count) = uses.get_mut(input) {
                *count -= 1;
                if *count == 0 && definitions[input].is_some() {
                    pending.push(input);
                }
            }
        });
    }

    for block in &mut func.blocks {
        block
            .insts
            .retain(|inst| !inst_dst(inst).is_some_and(|dst| removed.get(dst) == Some(&true)));
    }
    true
}

#[cfg(test)]
mod tests;
