//! The process list model: filtering, sorting and the parent/child tree.
//!
//! Everything here is plain data with no UI dependency, so it is unit tested
//! directly. The table view renders [`ProcessTable::rows`].

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::filter::{Ancestry, Filter};
use crate::sampler::ProcInfo;

/// Columns the list can be sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SortKey {
    Name,
    Pid,
    User,
    Cpu,
    Mem,
    Threads,
    Read,
    Write,
    Gpu,
    GpuMem,
    State,
    Started,
    Command,
}

impl SortKey {
    /// Whether a fresh click on this column should sort largest-first.
    pub fn default_descending(self) -> bool {
        matches!(
            self,
            Self::Cpu
                | Self::Mem
                | Self::Threads
                | Self::Read
                | Self::Write
                | Self::Gpu
                | Self::GpuMem
                | Self::Started
        )
    }
}

/// One visible line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Index into [`ProcessTable::procs`].
    pub idx: usize,
    /// Depth in the tree; always 0 in flat mode.
    pub depth: u16,
    pub has_children: bool,
    pub collapsed: bool,
    /// When collapsed, how many visible descendants are folded away.
    pub hidden_descendants: u32,
    /// Shown only because a descendant matched the filter.
    pub context_only: bool,
    /// Bit `k` set: draw a vertical tree guide in indentation column `k`.
    pub guides: u64,
    /// Whether this is the last visible child of its parent.
    pub last_child: bool,
}

/// Totals for a process's descendants.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SubtreeTotals {
    pub descendants: usize,
    pub cpu: f32,
    pub mem: u64,
    pub threads: u64,
}

pub struct ProcessTable {
    procs: Arc<Vec<ProcInfo>>,
    index: HashMap<u32, usize>,
    /// Parent index → child indices, for parents that are in the list.
    children: HashMap<usize, Vec<usize>>,
    roots: Vec<usize>,
    pub rows: Vec<Row>,
    filter: Filter,
    pub sort: SortKey,
    pub descending: bool,
    pub tree: bool,
    pub show_kernel_threads: bool,
    collapsed: HashSet<u32>,
    /// Multiplier from per-core CPU % to the CPU % the user sees.
    pub cpu_scale: f32,
    /// Processes that match the filter (excluding tree context rows).
    pub matched: usize,
}

impl Default for ProcessTable {
    fn default() -> Self {
        Self {
            procs: Arc::new(Vec::new()),
            index: HashMap::new(),
            children: HashMap::new(),
            roots: Vec::new(),
            rows: Vec::new(),
            filter: Filter::default(),
            sort: SortKey::Cpu,
            descending: true,
            tree: false,
            show_kernel_threads: false,
            collapsed: HashSet::new(),
            cpu_scale: 1.0,
            matched: 0,
        }
    }
}

impl ProcessTable {
    pub fn procs(&self) -> &[ProcInfo] {
        &self.procs
    }

    pub fn total(&self) -> usize {
        self.procs.len()
    }

    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    pub fn proc_at_row(&self, row: usize) -> Option<&ProcInfo> {
        self.rows.get(row).map(|r| &self.procs[r.idx])
    }

    pub fn get(&self, pid: u32) -> Option<&ProcInfo> {
        self.index.get(&pid).map(|&i| &self.procs[i])
    }

    pub fn row_of(&self, pid: u32) -> Option<usize> {
        let idx = *self.index.get(&pid)?;
        self.rows.iter().position(|r| r.idx == idx)
    }

    /// Replaces the process list (a new sample) and rebuilds the rows.
    pub fn set_processes(&mut self, procs: Arc<Vec<ProcInfo>>) {
        self.procs = procs;
        self.index = self
            .procs
            .iter()
            .enumerate()
            .map(|(i, p)| (p.pid, i))
            .collect();
        self.children.clear();
        self.roots.clear();
        for (i, p) in self.procs.iter().enumerate() {
            match p.ppid.and_then(|pp| self.index.get(&pp).copied()) {
                Some(parent) if self.procs[parent].pid != p.pid => {
                    self.children.entry(parent).or_default().push(i)
                }
                _ => self.roots.push(i),
            }
        }
        // Forget collapse state for processes that have gone.
        if !self.collapsed.is_empty() {
            let index = &self.index;
            self.collapsed.retain(|pid| index.contains_key(pid));
        }
        self.rebuild();
    }

    pub fn set_filter(&mut self, query: &str) {
        self.filter = Filter::parse(query);
        self.rebuild();
    }

    pub fn set_sort(&mut self, key: SortKey, descending: bool) {
        self.sort = key;
        self.descending = descending;
        self.rebuild();
    }

    pub fn set_tree(&mut self, tree: bool) {
        self.tree = tree;
        self.rebuild();
    }

    pub fn set_show_kernel_threads(&mut self, show: bool) {
        self.show_kernel_threads = show;
        self.rebuild();
    }

    pub fn set_cpu_scale(&mut self, scale: f32) {
        self.cpu_scale = scale;
        self.rebuild();
    }

    pub fn is_collapsed(&self, pid: u32) -> bool {
        self.collapsed.contains(&pid)
    }

    pub fn set_collapsed(&mut self, pid: u32, collapsed: bool) {
        let changed = if collapsed {
            self.collapsed.insert(pid)
        } else {
            self.collapsed.remove(&pid)
        };
        if changed {
            self.rebuild();
        }
    }

    pub fn toggle_collapsed(&mut self, pid: u32) {
        let collapsed = self.is_collapsed(pid);
        self.set_collapsed(pid, !collapsed);
    }

    /// Collapses every process that has children, leaving only the roots.
    pub fn collapse_all(&mut self) {
        self.collapsed = self
            .children
            .keys()
            .map(|&i| self.procs[i].pid)
            .collect();
        self.rebuild();
    }

    pub fn expand_all(&mut self) {
        self.collapsed.clear();
        self.rebuild();
    }

    /// Expands every ancestor of `pid` so it becomes visible in tree mode.
    pub fn reveal(&mut self, pid: u32) {
        let mut changed = false;
        for ancestor in self.ancestors(pid).iter().map(|p| p.pid).collect::<Vec<_>>() {
            changed |= self.collapsed.remove(&ancestor);
        }
        if changed {
            self.rebuild();
        }
    }

    /// The chain of parents of `pid`, root first, not including `pid` itself.
    pub fn ancestors(&self, pid: u32) -> Vec<&ProcInfo> {
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        let mut current = self.get(pid).and_then(|p| p.ppid);
        while let Some(ppid) = current {
            if ppid == pid || !seen.insert(ppid) {
                break;
            }
            let Some(parent) = self.get(ppid) else { break };
            chain.push(parent);
            current = parent.ppid;
        }
        chain.reverse();
        chain
    }

    /// Direct children of `pid`, in the current sort order.
    pub fn children_of(&self, pid: u32) -> Vec<&ProcInfo> {
        let Some(&idx) = self.index.get(&pid) else {
            return Vec::new();
        };
        let mut kids: Vec<usize> = self.children.get(&idx).cloned().unwrap_or_default();
        kids.sort_by(|&a, &b| self.compare(a, b));
        kids.into_iter().map(|i| &self.procs[i]).collect()
    }

    /// Totals over every descendant of `pid` (not including `pid`).
    pub fn subtree_totals(&self, pid: u32) -> SubtreeTotals {
        let mut totals = SubtreeTotals::default();
        let Some(&root) = self.index.get(&pid) else {
            return totals;
        };
        let mut stack: Vec<usize> = self.children.get(&root).cloned().unwrap_or_default();
        let mut seen = HashSet::new();
        while let Some(i) = stack.pop() {
            if !seen.insert(i) {
                continue;
            }
            let p = &self.procs[i];
            totals.descendants += 1;
            totals.cpu += p.cpu;
            totals.mem += p.mem;
            totals.threads += p.threads as u64;
            if let Some(kids) = self.children.get(&i) {
                stack.extend(kids);
            }
        }
        totals
    }

    fn compare(&self, a: usize, b: usize) -> Ordering {
        let (pa, pb) = (&self.procs[a], &self.procs[b]);
        let ord = match self.sort {
            SortKey::Name => cmp_ci(&pa.name, &pb.name),
            SortKey::Pid => pa.pid.cmp(&pb.pid),
            SortKey::User => cmp_ci(&pa.user, &pb.user),
            SortKey::Cpu => pa.cpu.total_cmp(&pb.cpu),
            SortKey::Mem => pa.mem.cmp(&pb.mem),
            SortKey::Threads => pa.threads.cmp(&pb.threads),
            SortKey::Read => pa.disk_read.cmp(&pb.disk_read),
            SortKey::Write => pa.disk_write.cmp(&pb.disk_write),
            SortKey::Gpu => pa.gpu.total_cmp(&pb.gpu),
            SortKey::GpuMem => pa.gpu_mem.cmp(&pb.gpu_mem),
            SortKey::State => pa.state.cmp(&pb.state),
            SortKey::Started => pa.start_time.cmp(&pb.start_time),
            SortKey::Command => cmp_ci(&pa.cmd, &pb.cmd),
        };
        let ord = if self.descending { ord.reverse() } else { ord };
        // Ties fall back to pid so rows never shuffle between samples.
        ord.then(pa.pid.cmp(&pb.pid))
    }

    fn rebuild(&mut self) {
        let n = self.procs.len();
        let mut included = vec![false; n];
        let mut matched = 0;
        for (i, p) in self.procs.iter().enumerate() {
            if (!p.kernel_thread || self.show_kernel_threads)
                && self.filter.matches(p, self.cpu_scale, self)
            {
                included[i] = true;
                matched += 1;
            }
        }
        self.matched = matched;
        self.rows.clear();

        if !self.tree {
            let mut idxs: Vec<usize> = (0..n).filter(|&i| included[i]).collect();
            idxs.sort_by(|&a, &b| self.compare(a, b));
            self.rows.extend(idxs.into_iter().map(|idx| Row {
                idx,
                depth: 0,
                has_children: false,
                collapsed: false,
                hidden_descendants: 0,
                context_only: false,
                guides: 0,
                last_child: true,
            }));
            return;
        }

        // In tree mode, ancestors of a match stay visible (dimmed) for context.
        let mut keep = included.clone();
        if !self.filter.is_empty() {
            let parent_of: HashMap<usize, usize> = self
                .children
                .iter()
                .flat_map(|(&parent, kids)| kids.iter().map(move |&k| (k, parent)))
                .collect();
            for (i, _) in included.iter().enumerate().filter(|(_, inc)| **inc) {
                let mut current = parent_of.get(&i).copied();
                let mut hops = 0;
                while let Some(p) = current {
                    if keep[p] || hops > n {
                        break;
                    }
                    keep[p] = true;
                    hops += 1;
                    current = parent_of.get(&p).copied();
                }
            }
        }
        // While filtering, ignore collapse state so every match is reachable.
        let honour_collapse = self.filter.is_empty();

        let mut roots: Vec<usize> = self.roots.iter().copied().filter(|&i| keep[i]).collect();
        roots.sort_by(|&a, &b| self.compare(a, b));
        let mut visited = vec![false; n];
        let mut rows = Vec::with_capacity(n);
        let root_count = roots.len();
        for (pos, root) in roots.into_iter().enumerate() {
            self.visit(
                root,
                0,
                0,
                pos + 1 == root_count,
                &keep,
                &included,
                honour_collapse,
                &mut visited,
                &mut rows,
            );
        }
        self.rows = rows;
    }

    #[allow(clippy::too_many_arguments)]
    fn visit(
        &self,
        idx: usize,
        depth: u16,
        guides: u64,
        last_child: bool,
        keep: &[bool],
        included: &[bool],
        honour_collapse: bool,
        visited: &mut [bool],
        rows: &mut Vec<Row>,
    ) {
        if visited[idx] {
            return;
        }
        visited[idx] = true;
        let mut kids: Vec<usize> = self
            .children
            .get(&idx)
            .map(|k| k.iter().copied().filter(|&c| keep[c]).collect())
            .unwrap_or_default();
        let pid = self.procs[idx].pid;
        let collapsed = honour_collapse && !kids.is_empty() && self.collapsed.contains(&pid);
        let hidden = if collapsed {
            self.count_kept_descendants(idx, keep)
        } else {
            0
        };
        rows.push(Row {
            idx,
            depth,
            has_children: !kids.is_empty(),
            collapsed,
            hidden_descendants: hidden,
            context_only: !included[idx],
            guides,
            last_child,
        });
        if collapsed {
            return;
        }
        kids.sort_by(|&a, &b| self.compare(a, b));
        let child_guides = if (1..=64).contains(&depth) && !last_child {
            guides | (1u64 << (depth - 1))
        } else {
            guides
        };
        let count = kids.len();
        for (pos, kid) in kids.into_iter().enumerate() {
            self.visit(
                kid,
                depth.saturating_add(1),
                child_guides,
                pos + 1 == count,
                keep,
                included,
                honour_collapse,
                visited,
                rows,
            );
        }
    }

    fn count_kept_descendants(&self, idx: usize, keep: &[bool]) -> u32 {
        let mut count = 0;
        let mut stack = vec![idx];
        let mut seen = HashSet::new();
        while let Some(i) = stack.pop() {
            if !seen.insert(i) {
                continue;
            }
            if let Some(kids) = self.children.get(&i) {
                for &k in kids {
                    if keep[k] {
                        count += 1;
                        stack.push(k);
                    }
                }
            }
        }
        count
    }
}

impl Ancestry for ProcessTable {
    fn is_within(&self, pid: u32, ancestor: u32) -> bool {
        let mut current = Some(pid);
        let mut hops = 0;
        while let Some(p) = current {
            if p == ancestor {
                return true;
            }
            hops += 1;
            if hops > 4096 {
                return false;
            }
            current = self.get(p).and_then(|info| info.ppid).filter(|&pp| pp != p);
        }
        false
    }
}

/// ASCII case-insensitive ordering without allocating.
fn cmp_ci(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::test_support::proc_info;

    /// 1 init
    /// ├─ 10 shell
    /// │  ├─ 100 vim
    /// │  └─ 101 cargo
    /// │     └─ 1000 rustc
    /// └─ 20 daemon
    /// 2 kthreadd (kernel)
    /// └─ 30 kworker (kernel)
    fn sample() -> Arc<Vec<ProcInfo>> {
        let mut procs = vec![
            proc_info(1, None, "init"),
            proc_info(10, Some(1), "shell"),
            proc_info(100, Some(10), "vim"),
            proc_info(101, Some(10), "cargo"),
            proc_info(1000, Some(101), "rustc"),
            proc_info(20, Some(1), "daemon"),
            proc_info(2, None, "kthreadd"),
            proc_info(30, Some(2), "kworker"),
        ];
        procs[6].kernel_thread = true;
        procs[7].kernel_thread = true;
        procs[4].cpu = 90.0;
        procs[2].cpu = 5.0;
        procs[5].cpu = 1.0;
        procs[4].mem = 500;
        Arc::new(procs)
    }

    fn table(tree: bool) -> ProcessTable {
        let mut t = ProcessTable {
            tree,
            ..Default::default()
        };
        t.set_processes(sample());
        t
    }

    fn pids(t: &ProcessTable) -> Vec<u32> {
        t.rows.iter().map(|r| t.procs[r.idx].pid).collect()
    }

    #[test]
    fn flat_mode_sorts_by_cpu_descending_and_hides_kernel_threads() {
        let t = table(false);
        assert_eq!(pids(&t), vec![1000, 100, 20, 1, 10, 101]);
        assert_eq!(t.matched, 6);
        assert_eq!(t.total(), 8);
    }

    #[test]
    fn kernel_threads_can_be_shown() {
        let mut t = table(false);
        t.set_show_kernel_threads(true);
        assert_eq!(t.rows.len(), 8);
    }

    #[test]
    fn sort_by_name_ascending_is_case_insensitive_and_stable() {
        let mut t = table(false);
        t.set_sort(SortKey::Name, false);
        assert_eq!(pids(&t), vec![101, 20, 1, 1000, 10, 100]);
    }

    #[test]
    fn tree_mode_orders_depth_first_with_depths() {
        let mut t = table(true);
        t.set_sort(SortKey::Pid, false);
        assert_eq!(pids(&t), vec![1, 10, 100, 101, 1000, 20]);
        let depths: Vec<u16> = t.rows.iter().map(|r| r.depth).collect();
        assert_eq!(depths, vec![0, 1, 2, 2, 3, 1]);
        assert!(t.rows[0].has_children);
        assert!(!t.rows[2].has_children);
    }

    #[test]
    fn tree_guides_mark_continuing_ancestors() {
        let mut t = table(true);
        t.set_sort(SortKey::Pid, false);
        // shell (10) is not the last child of init, so rows under it carry a
        // guide in column 0; cargo (101) is last, so rustc has none in column 1.
        let rustc = t.rows[4];
        assert_eq!(rustc.guides & 1, 1);
        assert_eq!(rustc.guides & 2, 0);
        assert!(rustc.last_child);
        let vim = t.rows[2];
        assert!(!vim.last_child);
        let daemon = t.rows[5];
        assert!(daemon.last_child);
        assert_eq!(daemon.guides, 0);
    }

    #[test]
    fn collapsing_hides_descendants_and_counts_them() {
        let mut t = table(true);
        t.set_sort(SortKey::Pid, false);
        t.toggle_collapsed(10);
        assert_eq!(pids(&t), vec![1, 10, 20]);
        let shell = t.rows[1];
        assert!(shell.collapsed);
        assert_eq!(shell.hidden_descendants, 3);
        t.reveal(1000);
        assert_eq!(t.rows.len(), 6);
        t.collapse_all();
        assert_eq!(pids(&t), vec![1]);
        t.expand_all();
        assert_eq!(t.rows.len(), 6);
    }

    #[test]
    fn tree_filter_keeps_ancestors_as_context() {
        let mut t = table(true);
        t.set_filter("rustc");
        assert_eq!(pids(&t), vec![1, 10, 101, 1000]);
        let context: Vec<bool> = t.rows.iter().map(|r| r.context_only).collect();
        assert_eq!(context, vec![true, true, true, false]);
        assert_eq!(t.matched, 1);
    }

    #[test]
    fn filter_ignores_collapse_so_matches_are_visible() {
        let mut t = table(true);
        t.toggle_collapsed(10);
        t.set_filter("vim");
        assert!(pids(&t).contains(&100));
    }

    #[test]
    fn under_filter_selects_a_subtree() {
        let mut t = table(false);
        t.set_sort(SortKey::Pid, false);
        t.set_filter("under:10");
        assert_eq!(pids(&t), vec![10, 100, 101, 1000]);
        t.set_filter("-under:10");
        assert_eq!(pids(&t), vec![1, 20]);
    }

    #[test]
    fn ancestry_and_children() {
        let t = table(true);
        let chain: Vec<u32> = t.ancestors(1000).iter().map(|p| p.pid).collect();
        assert_eq!(chain, vec![1, 10, 101]);
        assert!(t.ancestors(1).is_empty());
        let kids: Vec<u32> = t.children_of(10).iter().map(|p| p.pid).collect();
        assert_eq!(kids, vec![100, 101], "children follow the cpu sort");
        let totals = t.subtree_totals(10);
        assert_eq!(totals.descendants, 3);
        assert_eq!(totals.cpu, 95.0);
    }

    #[test]
    fn orphans_and_self_parents_become_roots_without_looping() {
        let procs = vec![
            proc_info(5, Some(999), "orphan"),
            proc_info(6, Some(6), "selfish"),
        ];
        let mut t = ProcessTable {
            tree: true,
            ..Default::default()
        };
        t.set_processes(Arc::new(procs));
        assert_eq!(t.rows.len(), 2);
        assert!(t.rows.iter().all(|r| r.depth == 0));
        assert!(t.ancestors(6).is_empty());
        // The orphan still descends from its (unlisted) parent pid...
        assert!(t.is_within(5, 999));
        // ...and a self-parented process terminates the walk instead of looping.
        assert!(!t.is_within(6, 1));
    }

    #[test]
    fn row_lookup_tracks_pid_across_samples() {
        let mut t = table(false);
        let before = t.row_of(20).unwrap();
        let mut next = (*sample()).clone();
        next[5].cpu = 500.0; // daemon jumps to the top
        t.set_processes(Arc::new(next));
        assert_ne!(t.row_of(20), Some(before));
        assert_eq!(t.row_of(20), Some(0));
        assert_eq!(t.proc_at_row(0).unwrap().pid, 20);
    }

    #[test]
    fn collapse_state_is_forgotten_when_the_process_exits() {
        let mut t = table(true);
        t.toggle_collapsed(10);
        let remaining: Vec<ProcInfo> =
            sample().iter().filter(|p| p.pid != 10).cloned().collect();
        t.set_processes(Arc::new(remaining));
        assert!(!t.is_collapsed(10));
    }
}
