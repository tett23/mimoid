use super::{
    BlockId, SsaFunc, SsaProgram, SsaTerm, VReg, compute_reachable_blocks, for_each_inst_input,
    rewrite_inst_uses_with, rewrite_term_uses_with, term_inputs,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Forward {
    Keep,
    Pending(BlockId),
    Visiting,
    Cycle,
    Redirect(BlockId),
}

pub fn compact_cfg(program: &mut SsaProgram) {
    for func in &mut program.funcs {
        compact_func(func);
    }
}

pub(crate) fn compact_func(func: &mut SsaFunc) {
    if func.blocks.len() < 2 {
        return;
    }

    let mut live = compute_reachable_blocks(&func.blocks);
    let forwards = forwarding_targets(func, &live);
    let mut incoming = vec![0; func.blocks.len()];
    for (id, block) in func.blocks.iter_mut().enumerate() {
        if matches!(forwards[id], Forward::Redirect(_)) {
            live[id] = false;
        }
        if live[id] {
            visit_targets_mut(&mut block.term, |target| {
                if let Forward::Redirect(dest) = forwards[*target] {
                    *target = dest;
                }
                incoming[*target] += 1;
            });
        }
    }

    let mut merge_next = vec![None; func.blocks.len()];
    let mut changed = live.iter().any(|&keep| !keep);
    for (id, block) in func.blocks.iter().enumerate() {
        let SsaTerm::Br { target, args } = &block.term else {
            continue;
        };
        let dest = &func.blocks[*target];
        if live[id]
            && *target > id
            && incoming[*target] == 1
            && forwards[id] != Forward::Cycle
            && forwards[*target] != Forward::Cycle
            && args.len() == dest.params.len()
            && args
                .iter()
                .zip(&dest.params)
                .all(|(&arg, &param)| func.vreg_types[arg] == func.vreg_types[param])
        {
            merge_next[id] = Some(*target);
            changed = true;
        }
    }
    if !changed {
        return;
    }

    let mut old_blocks: Vec<_> = std::mem::take(&mut func.blocks)
        .into_iter()
        .map(Some)
        .collect();
    let mut new_ids = vec![0; old_blocks.len()];
    let mut aliases = None;
    for id in 0..old_blocks.len() {
        if !live[id] {
            continue;
        }
        let Some(mut block) = old_blocks[id].take() else {
            continue;
        };
        let mut end = id;
        while let Some(target) = merge_next[end] {
            // A merge target is later than its source and has only this incoming edge.
            let mut dest = old_blocks[target]
                .take()
                .expect("single incoming merge edge");
            if !dest.params.is_empty() {
                let SsaTerm::Br { args, .. } = &block.term else {
                    unreachable!("merge source is an unconditional branch");
                };
                let aliases =
                    aliases.get_or_insert_with(|| (0..func.num_vregs).collect::<Vec<_>>());
                for (&param, &arg) in dest.params.iter().zip(args) {
                    aliases[param] = arg;
                }
            }
            block.insts.append(&mut dest.insts);
            block.term = dest.term;
            end = target;
        }
        new_ids[id] = func.blocks.len();
        block.id = new_ids[id];
        func.blocks.push(block);
    }

    if let Some(aliases) = &mut aliases {
        for reg in 0..aliases.len() {
            resolve_alias(aliases, reg);
        }
    }
    for block in &mut func.blocks {
        visit_targets_mut(&mut block.term, |target| *target = new_ids[*target]);
        if let Some(aliases) = &aliases {
            for inst in &mut block.insts {
                rewrite_inst_uses_with(inst, |reg| *reg = aliases[*reg]);
            }
            rewrite_term_uses_with(&mut block.term, |reg| *reg = aliases[*reg]);
        }
    }
}

fn visit_targets_mut(term: &mut SsaTerm, mut visit: impl FnMut(&mut BlockId)) {
    match term {
        SsaTerm::Br { target, .. } => visit(target),
        SsaTerm::CondBr {
            then_target,
            else_target,
            ..
        } => {
            visit(then_target);
            visit(else_target);
        }
        _ => {}
    }
}

fn forwarding_targets(func: &SsaFunc, live: &[bool]) -> Vec<Forward> {
    let mut forwards = vec![Forward::Keep; func.blocks.len()];
    let mut param_owner = None;
    for (id, block) in func.blocks.iter().enumerate().skip(1) {
        let SsaTerm::Br { target, args } = &block.term else {
            continue;
        };
        if live[id] && block.insts.is_empty() && args == &block.params {
            forwards[id] = Forward::Pending(*target);
            if !block.params.is_empty() {
                let owners = param_owner.get_or_insert_with(|| vec![None; func.num_vregs]);
                for &param in &block.params {
                    owners[param] = Some(id);
                }
            }
        }
    }

    if let Some(owners) = param_owner {
        for (id, block) in func.blocks.iter().enumerate() {
            if !live[id] {
                continue;
            }
            for inst in &block.insts {
                for_each_inst_input(inst, |input| {
                    if let Some(owner) = owners[input] {
                        forwards[owner] = Forward::Keep;
                    }
                });
            }
            for input in term_inputs(&block.term) {
                if let Some(owner) = owners[input]
                    && owner != id
                {
                    forwards[owner] = Forward::Keep;
                }
            }
        }
    }

    let mut path = Vec::new();
    for id in 1..forwards.len() {
        if !matches!(forwards[id], Forward::Pending(_)) {
            continue;
        }
        let mut dest = id;
        while let Forward::Pending(next) = forwards[dest] {
            path.push(dest);
            forwards[dest] = Forward::Visiting;
            dest = next;
        }

        if forwards[dest] == Forward::Visiting {
            // The back of the current path is the cycle. Keep it and redirect
            // only the prefix that reaches its entry.
            while let Some(member) = path.pop() {
                forwards[member] = Forward::Cycle;
                if member == dest {
                    break;
                }
            }
        }
        if let Forward::Redirect(final_dest) = forwards[dest] {
            dest = final_dest;
        }
        for member in path.drain(..) {
            forwards[member] = Forward::Redirect(dest);
        }
    }
    forwards
}

fn resolve_alias(aliases: &mut [VReg], reg: VReg) {
    let mut root = reg;
    while aliases[root] != root {
        root = aliases[root];
    }
    let mut current = reg;
    while aliases[current] != root {
        let next = aliases[current];
        aliases[current] = root;
        current = next;
    }
}

#[cfg(test)]
mod tests;
