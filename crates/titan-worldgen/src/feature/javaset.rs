//! A set of block positions that iterates in exactly the order Java's
//! `HashSet` does. The game walks such sets when it decorates (leaves to
//! update, patches of moss to plant), so the order decides what goes where.
//!
//! This follows `java.util.HashMap` step for step: the table doubles as it
//! fills, a crowded bucket turns into a red-black tree once the table is
//! large enough, and tree buckets are walked in the order of their own links,
//! which is not the order things were added in.

type Pos = (i32, i32, i32);

const TREEIFY_THRESHOLD: usize = 8;
const UNTREEIFY_THRESHOLD: usize = 6;
const MIN_TREEIFY_CAPACITY: usize = 64;

#[derive(Clone)]
struct Node {
    key: Pos,
    hash: i32,
    next: Option<usize>,
    // Only meaningful while the node is part of a tree bucket.
    tree: bool,
    parent: Option<usize>,
    left: Option<usize>,
    right: Option<usize>,
    prev: Option<usize>,
    red: bool,
}

#[derive(Default)]
pub(super) struct JavaSet {
    nodes: Vec<Node>,
    table: Vec<Option<usize>>,
    size: usize,
    threshold: usize,
}

/// `BlockPos.hashCode`, spread the way `HashMap.hash` does.
fn hash_of(&(x, y, z): &Pos) -> i32 {
    let h = y.wrapping_add(z.wrapping_mul(31)).wrapping_mul(31).wrapping_add(x);
    h ^ ((h as u32) >> 16) as i32
}

impl JavaSet {
    fn new_node(&mut self, key: Pos, hash: i32, next: Option<usize>) -> usize {
        self.nodes.push(Node { key, hash, next, tree: false, parent: None, left: None, right: None, prev: None, red: false });
        self.nodes.len() - 1
    }

    fn index(&self, hash: i32) -> usize {
        (hash as u32 as usize) & (self.table.len() - 1)
    }

    /// Adds a position. False if it was there already.
    pub(super) fn insert(&mut self, key: Pos) -> bool {
        let hash = hash_of(&key);
        if self.table.is_empty() {
            self.resize();
        }
        let i = self.index(hash);
        match self.table[i] {
            None => {
                let node = self.new_node(key, hash, None);
                self.table[i] = Some(node);
            }
            Some(head) => {
                if self.nodes[head].key == key {
                    return false;
                }
                if self.nodes[head].tree {
                    if !self.put_tree(head, hash, key) {
                        return false;
                    }
                } else {
                    let mut p = head;
                    let mut count = 0;
                    loop {
                        match self.nodes[p].next {
                            None => {
                                let node = self.new_node(key, hash, None);
                                self.nodes[p].next = Some(node);
                                if count >= TREEIFY_THRESHOLD - 1 {
                                    self.treeify_bin(hash);
                                }
                                break;
                            }
                            Some(e) => {
                                if self.nodes[e].key == key {
                                    return false;
                                }
                                p = e;
                            }
                        }
                        count += 1;
                    }
                }
            }
        }
        self.size += 1;
        if self.size > self.threshold {
            self.resize();
        }
        true
    }

    /// Every position, in the order Java would give them.
    pub(super) fn in_order(&self) -> Vec<Pos> {
        let mut out = Vec::with_capacity(self.size);
        for head in &self.table {
            let mut at = *head;
            while let Some(n) = at {
                out.push(self.nodes[n].key);
                at = self.nodes[n].next;
            }
        }
        out
    }

    fn resize(&mut self) {
        let old = std::mem::take(&mut self.table);
        let old_cap = old.len();
        let new_cap = if old_cap == 0 { 16 } else { old_cap * 2 };
        self.threshold = new_cap * 3 / 4;
        self.table = vec![None; new_cap];
        for (j, head) in old.into_iter().enumerate() {
            let Some(e) = head else { continue };
            if self.nodes[e].next.is_none() {
                let i = (self.nodes[e].hash as u32 as usize) & (new_cap - 1);
                self.table[i] = Some(e);
            } else if self.nodes[e].tree {
                self.split(e, j, old_cap);
            } else {
                // Two lists, each keeping the order the bucket had.
                let (mut lo, mut hi): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
                let mut at = Some(e);
                while let Some(n) = at {
                    at = self.nodes[n].next;
                    if (self.nodes[n].hash as u32 as usize) & old_cap == 0 { lo.push(n) } else { hi.push(n) }
                }
                for (list, index) in [(lo, j), (hi, j + old_cap)] {
                    for pair in list.windows(2) {
                        self.nodes[pair[0]].next = Some(pair[1]);
                    }
                    if let Some(&last) = list.last() {
                        self.nodes[last].next = None;
                        self.table[index] = Some(list[0]);
                    }
                }
            }
        }
    }

    /// `TreeNode.split`: a tree bucket divided between two buckets of the larger table.
    fn split(&mut self, head: usize, index: usize, bit: usize) {
        let (mut lo, mut hi): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
        let mut at = Some(head);
        while let Some(n) = at {
            at = self.nodes[n].next;
            self.nodes[n].next = None;
            if (self.nodes[n].hash as u32 as usize) & bit == 0 { lo.push(n) } else { hi.push(n) }
        }
        let other_empty = [hi.is_empty(), lo.is_empty()];
        for (k, (list, at)) in [(lo, index), (hi, index + bit)].into_iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            for (i, &n) in list.iter().enumerate() {
                self.nodes[n].prev = if i == 0 { None } else { Some(list[i - 1]) };
                self.nodes[n].next = list.get(i + 1).copied();
            }
            if list.len() <= UNTREEIFY_THRESHOLD {
                for &n in &list {
                    let node = &mut self.nodes[n];
                    node.tree = false;
                    node.parent = None;
                    node.left = None;
                    node.right = None;
                    node.prev = None;
                    node.red = false;
                }
                self.table[at] = Some(list[0]);
            } else {
                self.table[at] = Some(list[0]);
                // If the other half is empty the tree is already as it was.
                if !other_empty[k] {
                    self.treeify(list[0]);
                }
            }
        }
    }

    /// `HashMap.treeifyBin`: grows the table if it is still small, or turns the bucket into a tree.
    fn treeify_bin(&mut self, hash: i32) {
        if self.table.len() < MIN_TREEIFY_CAPACITY {
            self.resize();
            return;
        }
        let i = self.index(hash);
        let Some(head) = self.table[i] else { return };
        let mut prev = None;
        let mut at = Some(head);
        while let Some(n) = at {
            let node = &mut self.nodes[n];
            node.tree = true;
            node.prev = prev;
            node.parent = None;
            node.left = None;
            node.right = None;
            node.red = false;
            prev = Some(n);
            at = node.next;
        }
        self.treeify(head);
    }

    /// Which side of `p` the key with `hash` goes: -1 left, 1 right.
    fn side(&self, p: usize, hash: i32) -> i32 {
        // Equal hashes fall to a tie-break Java makes on object identity; positions
        // close enough to share a patch never have equal hashes.
        if self.nodes[p].hash > hash { -1 } else if self.nodes[p].hash < hash { 1 } else { -1 }
    }

    /// `TreeNode.treeify`: builds the tree from the bucket's list, in list order.
    fn treeify(&mut self, head: usize) {
        let mut root: Option<usize> = None;
        let mut at = Some(head);
        while let Some(x) = at {
            let next = self.nodes[x].next;
            self.nodes[x].left = None;
            self.nodes[x].right = None;
            match root {
                None => {
                    self.nodes[x].parent = None;
                    self.nodes[x].red = false;
                    root = Some(x);
                }
                Some(r) => {
                    let hash = self.nodes[x].hash;
                    let mut p = r;
                    loop {
                        let dir = self.side(p, hash);
                        let child = if dir <= 0 { self.nodes[p].left } else { self.nodes[p].right };
                        match child {
                            Some(c) => p = c,
                            None => {
                                self.nodes[x].parent = Some(p);
                                if dir <= 0 { self.nodes[p].left = Some(x) } else { self.nodes[p].right = Some(x) }
                                root = Some(self.balance_insertion(r, x));
                                break;
                            }
                        }
                    }
                }
            }
            at = next;
        }
        if let Some(root) = root {
            self.move_root_to_front(root);
        }
    }

    /// `TreeNode.putTreeVal`. False if the key was there already.
    fn put_tree(&mut self, head: usize, hash: i32, key: Pos) -> bool {
        let mut root = head;
        while let Some(parent) = self.nodes[root].parent {
            root = parent;
        }
        let mut p = root;
        loop {
            if self.nodes[p].key == key {
                return false;
            }
            let dir = self.side(p, hash);
            let child = if dir <= 0 { self.nodes[p].left } else { self.nodes[p].right };
            match child {
                Some(c) => p = c,
                None => {
                    // The new node goes into the list right after its parent in the tree.
                    let after = self.nodes[p].next;
                    let x = self.new_node(key, hash, after);
                    self.nodes[x].tree = true;
                    if dir <= 0 { self.nodes[p].left = Some(x) } else { self.nodes[p].right = Some(x) }
                    self.nodes[p].next = Some(x);
                    self.nodes[x].parent = Some(p);
                    self.nodes[x].prev = Some(p);
                    if let Some(a) = after {
                        self.nodes[a].prev = Some(x);
                    }
                    let new_root = self.balance_insertion(root, x);
                    self.move_root_to_front(new_root);
                    return true;
                }
            }
        }
    }

    /// `TreeNode.moveRootToFront`: the tree's root is made the first node of the bucket's list.
    fn move_root_to_front(&mut self, root: usize) {
        let i = self.index(self.nodes[root].hash);
        let first = self.table[i];
        if first == Some(root) {
            return;
        }
        self.table[i] = Some(root);
        let (rp, rn) = (self.nodes[root].prev, self.nodes[root].next);
        if let Some(rn) = rn {
            self.nodes[rn].prev = rp;
        }
        if let Some(rp) = rp {
            self.nodes[rp].next = rn;
        }
        if let Some(first) = first {
            self.nodes[first].prev = Some(root);
        }
        self.nodes[root].next = first;
        self.nodes[root].prev = None;
    }

    fn rotate_left(&mut self, mut root: usize, p: usize) -> usize {
        if let Some(r) = self.nodes[p].right {
            let rl = self.nodes[r].left;
            self.nodes[p].right = rl;
            if let Some(rl) = rl {
                self.nodes[rl].parent = Some(p);
            }
            let pp = self.nodes[p].parent;
            self.nodes[r].parent = pp;
            match pp {
                None => {
                    root = r;
                    self.nodes[r].red = false;
                }
                Some(pp) => {
                    if self.nodes[pp].left == Some(p) { self.nodes[pp].left = Some(r) } else { self.nodes[pp].right = Some(r) }
                }
            }
            self.nodes[r].left = Some(p);
            self.nodes[p].parent = Some(r);
        }
        root
    }

    fn rotate_right(&mut self, mut root: usize, p: usize) -> usize {
        if let Some(l) = self.nodes[p].left {
            let lr = self.nodes[l].right;
            self.nodes[p].left = lr;
            if let Some(lr) = lr {
                self.nodes[lr].parent = Some(p);
            }
            let pp = self.nodes[p].parent;
            self.nodes[l].parent = pp;
            match pp {
                None => {
                    root = l;
                    self.nodes[l].red = false;
                }
                Some(pp) => {
                    if self.nodes[pp].right == Some(p) { self.nodes[pp].right = Some(l) } else { self.nodes[pp].left = Some(l) }
                }
            }
            self.nodes[l].right = Some(p);
            self.nodes[p].parent = Some(l);
        }
        root
    }

    /// `TreeNode.balanceInsertion`, the usual red-black repair, written the way Java writes it.
    fn balance_insertion(&mut self, mut root: usize, mut x: usize) -> usize {
        self.nodes[x].red = true;
        loop {
            let Some(mut xp) = self.nodes[x].parent else {
                self.nodes[x].red = false;
                return x;
            };
            let Some(mut xpp) = self.nodes[xp].parent.filter(|_| self.nodes[xp].red) else { return root };
            let xppl = self.nodes[xpp].left;
            if Some(xp) == xppl {
                let xppr = self.nodes[xpp].right;
                if let Some(uncle) = xppr.filter(|u| self.nodes[*u].red) {
                    self.nodes[uncle].red = false;
                    self.nodes[xp].red = false;
                    self.nodes[xpp].red = true;
                    x = xpp;
                } else {
                    if Some(x) == self.nodes[xp].right {
                        x = xp;
                        root = self.rotate_left(root, x);
                        match self.nodes[x].parent {
                            Some(p) => {
                                xp = p;
                                match self.nodes[xp].parent {
                                    Some(g) => xpp = g,
                                    None => {
                                        self.nodes[xp].red = false;
                                        continue;
                                    }
                                }
                            }
                            None => continue,
                        }
                    }
                    self.nodes[xp].red = false;
                    self.nodes[xpp].red = true;
                    root = self.rotate_right(root, xpp);
                }
            } else {
                if let Some(uncle) = xppl.filter(|u| self.nodes[*u].red) {
                    self.nodes[uncle].red = false;
                    self.nodes[xp].red = false;
                    self.nodes[xpp].red = true;
                    x = xpp;
                } else {
                    if Some(x) == self.nodes[xp].left {
                        x = xp;
                        root = self.rotate_right(root, x);
                        match self.nodes[x].parent {
                            Some(p) => {
                                xp = p;
                                match self.nodes[xp].parent {
                                    Some(g) => xpp = g,
                                    None => {
                                        self.nodes[xp].red = false;
                                        continue;
                                    }
                                }
                            }
                            None => continue,
                        }
                    }
                    self.nodes[xp].red = false;
                    self.nodes[xpp].red = true;
                    root = self.rotate_left(root, xpp);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each case in the file is a list of positions as they were added, then the
    /// order a real Java `HashSet<BlockPos>` gave them back in.
    #[test]
    fn positions_come_back_in_javas_order() {
        let text = include_str!("../../tests/hashset_fixtures.txt");
        let parse = |line: &str| -> Vec<Pos> {
            line.split(';').filter(|p| !p.is_empty()).map(|p| {
                let mut n = p.split(',').map(|v| v.parse::<i32>().unwrap());
                (n.next().unwrap(), n.next().unwrap(), n.next().unwrap())
            }).collect()
        };
        let mut cases = 0;
        let mut lines = text.lines();
        while let (Some(added), Some(order)) = (lines.next(), lines.next()) {
            let mut set = JavaSet::default();
            for pos in parse(added) {
                set.insert(pos);
            }
            assert_eq!(set.in_order(), parse(order), "case {cases} of {} positions", parse(added).len());
            cases += 1;
        }
        assert!(cases >= 20);
    }
}
