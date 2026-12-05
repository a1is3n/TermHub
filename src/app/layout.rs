//! Split-pane layout of a terminal tab: a tree of right/down splits.

/// How a tab's panes are arranged: a tree of right/down splits, leaves index `TermTab::panes`.
pub(super) enum Layout2 {
    Leaf(usize),
    /// `down` = top/bottom, otherwise left/right. `ratio` is the first child's share.
    Split { down: bool, ratio: f32, a: Box<Layout2>, b: Box<Layout2> },
}

impl Layout2 {
    /// Replace the leaf `k` with a split of `k` and `new`.
    pub(super) fn split_leaf(&mut self, k: usize, new: usize, down: bool) -> bool {
        match self {
            Layout2::Leaf(x) if *x == k => {
                *self = Layout2::Split { down, ratio: 0.5, a: Box::new(Layout2::Leaf(k)), b: Box::new(Layout2::Leaf(new)) };
                true
            }
            Layout2::Leaf(_) => false,
            Layout2::Split { a, b, .. } => a.split_leaf(k, new, down) || b.split_leaf(k, new, down),
        }
    }
    /// Remove leaf `k` (its sibling takes its place) and renumber the leaves after it.
    pub(super) fn remove_leaf(&mut self, k: usize) {
        self.cut(k);
        self.renumber(k);
    }
    pub(super) fn cut(&mut self, k: usize) {
        if let Layout2::Split { a, b, .. } = self {
            let a_is = matches!(**a, Layout2::Leaf(x) if x == k);
            let b_is = matches!(**b, Layout2::Leaf(x) if x == k);
            if a_is || b_is {
                let keep = if a_is { std::mem::replace(&mut **b, Layout2::Leaf(0)) } else { std::mem::replace(&mut **a, Layout2::Leaf(0)) };
                *self = keep;
            } else {
                a.cut(k);
                b.cut(k);
            }
        }
    }
    pub(super) fn renumber(&mut self, k: usize) {
        match self {
            Layout2::Leaf(x) => {
                if *x > k {
                    *x -= 1;
                }
            }
            Layout2::Split { a, b, .. } => {
                a.renumber(k);
                b.renumber(k);
            }
        }
    }
    /// Lay out the panes in `rect`; dividers are `(rect, down, path)` where path names the split node.
    pub(super) fn rects(&self, rect: egui::Rect, path: u64, out: &mut Vec<(usize, egui::Rect)>, dividers: &mut Vec<(egui::Rect, bool, u64)>) {
        match self {
            Layout2::Leaf(k) => out.push((*k, rect)),
            Layout2::Split { down, ratio, a, b } => {
                let g = 3.0;
                let (ra, rb, d) = if *down {
                    let y = rect.top() + rect.height() * ratio;
                    (
                        egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), y - g)),
                        egui::Rect::from_min_max(egui::pos2(rect.left(), y + g), rect.max),
                        egui::Rect::from_min_max(egui::pos2(rect.left(), y - g), egui::pos2(rect.right(), y + g)),
                    )
                } else {
                    let x = rect.left() + rect.width() * ratio;
                    (
                        egui::Rect::from_min_max(rect.min, egui::pos2(x - g, rect.bottom())),
                        egui::Rect::from_min_max(egui::pos2(x + g, rect.top()), rect.max),
                        egui::Rect::from_min_max(egui::pos2(x - g, rect.top()), egui::pos2(x + g, rect.bottom())),
                    )
                };
                dividers.push((d, *down, path));
                a.rects(ra, path * 2, out, dividers);
                b.rects(rb, path * 2 + 1, out, dividers);
            }
        }
    }
    /// The split node at `path` and the rect it covers, for dragging its divider.
    pub(super) fn node_mut(&mut self, rect: egui::Rect, path: u64, want: u64) -> Option<(&mut f32, bool, egui::Rect)> {
        if let Layout2::Split { down, ratio, a, b } = self {
            if path == want {
                return Some((ratio, *down, rect));
            }
            let (ra, rb) = if *down {
                let y = rect.top() + rect.height() * *ratio;
                (egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), y)), egui::Rect::from_min_max(egui::pos2(rect.left(), y), rect.max))
            } else {
                let x = rect.left() + rect.width() * *ratio;
                (egui::Rect::from_min_max(rect.min, egui::pos2(x, rect.bottom())), egui::Rect::from_min_max(egui::pos2(x, rect.top()), rect.max))
            };
            if let Some(r) = a.node_mut(ra, path * 2, want) {
                return Some(r);
            }
            return b.node_mut(rb, path * 2 + 1, want);
        }
        None
    }
}
