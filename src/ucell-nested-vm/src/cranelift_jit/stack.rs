//! Bound native frames before running any user code. Calls through the other
//! Cranelift backend keep their language frames on the heap.

use std::collections::HashMap;

pub(super) struct StackPlan {
    largest_frame: usize,
    acyclic_bytes: Option<usize>,
}

impl StackPlan {
    pub(super) fn for_entries<'a>(
        edges: &HashMap<&'a str, Vec<String>>,
        frames: &HashMap<&'a str, usize>,
    ) -> HashMap<&'a str, Self> {
        // Drain leaves iteratively. A leaf or acyclic subtree has a finite
        // stack bound even if it was compiled alongside a recursive caller.
        let mut parents = HashMap::<&str, Vec<&str>>::new();
        let mut pending = HashMap::new();
        let mut chain = HashMap::<&str, usize>::new();
        let mut leaves = Vec::new();
        for (&caller, callees) in edges {
            pending.insert(caller, callees.len());
            for callee in callees {
                parents.entry(callee).or_default().push(caller);
            }
            if callees.is_empty() {
                leaves.push(caller);
            }
        }
        // Propagate in descending order. The first visit gives each caller
        // its largest reachable frame, independent of which entry compiled first.
        let mut ranked: Vec<_> = frames.iter().map(|(&name, &bytes)| (name, bytes)).collect();
        ranked.sort_unstable_by_key(|&(_, bytes)| std::cmp::Reverse(bytes));
        let mut largest = HashMap::new();
        for (name, bytes) in ranked {
            let mut visit = vec![name];
            while let Some(node) = visit.pop() {
                if let std::collections::hash_map::Entry::Vacant(entry) = largest.entry(node) {
                    entry.insert(bytes);
                    visit.extend(parents.get(node).into_iter().flatten().copied());
                }
            }
        }
        let mut plans = HashMap::new();
        while let Some(leaf) = leaves.pop() {
            let bytes = frames[leaf].saturating_add(chain.get(leaf).copied().unwrap_or(0));
            plans.insert(
                leaf,
                Self {
                    largest_frame: largest[leaf],
                    acyclic_bytes: Some(bytes),
                },
            );
            for &parent in parents.get(leaf).into_iter().flatten() {
                chain
                    .entry(parent)
                    .and_modify(|peak| *peak = (*peak).max(bytes))
                    .or_insert(bytes);
                let left = pending.get_mut(parent).unwrap();
                *left -= 1;
                if *left == 0 {
                    leaves.push(parent);
                }
            }
        }
        for &root in frames.keys() {
            plans.entry(root).or_insert(Self {
                largest_frame: largest[root],
                acyclic_bytes: None,
            });
        }
        plans
    }

    pub(super) fn fits(&self, depth: usize) -> bool {
        // One extra callee may enter its prologue to report DepthExceeded.
        let frames = self.largest_frame.saturating_mul(depth.saturating_add(1));
        let bytes = frames.min(self.acyclic_bytes.unwrap_or(usize::MAX));
        // Leave space for the C trampoline, Rust runtime helpers and OS guard.
        let bytes = bytes.saturating_add(128 * 1024);
        stacker::remaining_stack().is_some_and(|remaining| bytes <= remaining)
    }
}
