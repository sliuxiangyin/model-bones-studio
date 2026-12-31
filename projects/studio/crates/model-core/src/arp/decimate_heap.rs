// SPDX-License-Identifier: GPL-2.0-or-later
//! Blender 5.2.3 blenlib/intern/BLI_heap.cc, indexed by BMEdge index.
pub(super) struct Heap {
    tree: Vec<usize>,
    pos: Vec<usize>,
    cost: Vec<f32>,
}
impl Heap {
    pub fn new(n: usize) -> Self {
        Self {
            tree: Vec::with_capacity(n),
            pos: vec![usize::MAX; n],
            cost: vec![0.; n],
        }
    }
    fn swap(&mut self, i: usize, j: usize) {
        self.tree.swap(i, j);
        self.pos[self.tree[i]] = i;
        self.pos[self.tree[j]] = j;
    }
    fn down(&mut self, mut i: usize) {
        loop {
            let mut best = i;
            for c in [2 * i + 1, 2 * i + 2] {
                if c < self.tree.len() && self.cost[self.tree[c]] < self.cost[self.tree[best]] {
                    best = c;
                }
            }
            if best == i {
                break;
            }
            self.swap(i, best);
            i = best;
        }
    }
    pub fn set(&mut self, id: usize, cost: f32) {
        let old = std::mem::replace(&mut self.cost[id], cost);
        let mut i = self.pos[id];
        if i == usize::MAX {
            i = self.tree.len();
            self.pos[id] = i;
            self.tree.push(id);
        } else if cost >= old {
            if cost > old {
                self.down(i);
            }
            return;
        }
        while i > 0 {
            let parent = (i - 1) / 2;
            if self.cost[self.tree[parent]] < cost {
                break;
            }
            self.swap(parent, i);
            i = parent;
        }
    }
    pub fn remove(&mut self, id: usize) {
        let mut i = self.pos[id];
        if i == usize::MAX {
            return;
        }
        while i > 0 {
            self.swap((i - 1) / 2, i);
            i = (i - 1) / 2;
        }
        self.swap(0, self.tree.len() - 1);
        self.tree.pop();
        self.pos[id] = usize::MAX;
        self.down(0);
    }
    pub fn pop(&mut self) -> Option<usize> {
        let &id = self.tree.first()?;
        if self.cost[id] == f32::MAX {
            return None;
        }
        self.remove(id);
        Some(id)
    }
}
