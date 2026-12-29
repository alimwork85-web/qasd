//! Several results chosen together, as in Explorer: Ctrl+click adds one or takes it away, and
//! Shift takes every row from where the choice began. One row alone is never a choice of
//! several: then there is only the selected row, and nothing here.

use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub struct Picks {
    /// The rows chosen: none, or two and more.
    rows: BTreeSet<usize>,
    /// Where a range starts, if not at the selected row.
    anchor: Option<usize>,
}

impl Picks {
    pub fn clear(&mut self) {
        self.rows.clear();
        self.anchor = None;
    }

    pub fn has(&self, i: usize) -> bool {
        self.rows.contains(&i)
    }

    /// The rows chosen, from the top of the list down.
    pub fn rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows.iter().copied()
    }

    /// Ctrl+click on row `i` while `sel` is the selected row: the row selected after it.
    pub fn toggle(&mut self, i: usize, sel: usize) -> usize {
        if self.rows.is_empty() {
            self.rows.insert(sel);
        }
        let mut now = i;
        if !self.rows.insert(i) {
            if self.rows.len() == 1 {
                self.clear();
                return sel; // (the only one stays: a row is always selected)
            }
            self.rows.remove(&i);
            now = if i == sel { self.near(i) } else { sel };
        }
        self.anchor = Some(now);
        self.settle();
        now
    }

    /// The rows from where the choice began to `to` (Shift), those that `fit`.
    pub fn range(&mut self, sel: usize, to: usize, fit: impl Fn(usize) -> bool) {
        let from = self.anchor.unwrap_or(sel);
        self.rows = (from.min(to)..=from.max(to)).filter(|&i| fit(i)).collect();
        self.anchor = Some(from);
        self.settle();
    }

    /// Row `i` left the list: those below it moved up.
    pub fn removed(&mut self, i: usize) {
        self.rows = self.rows.iter().filter(|&&r| r != i).map(|&r| if r > i { r - 1 } else { r }).collect();
        self.anchor = None;
        self.settle();
    }

    fn settle(&mut self) {
        if self.rows.len() < 2 {
            self.clear();
        }
    }

    /// The chosen row nearest to `i`.
    fn near(&self, i: usize) -> usize {
        self.rows.iter().copied().min_by_key(|r| r.abs_diff(i)).unwrap_or(i)
    }
}

/// Where Shift and an arrow lead: `d` rows from `sel` in a list of `n`, on a row that `fit`s.
/// If the one there doesn't, the next that does, or else the last one before it.
pub fn step(sel: usize, d: isize, n: usize, fit: impl Fn(usize) -> bool) -> usize {
    let to = sel.saturating_add_signed(d).min(n.saturating_sub(1));
    let found = if to >= sel {
        (to..n).find(|&i| fit(i)).or_else(|| (sel..to).rev().find(|&i| fit(i)))
    } else {
        (0..=to).rev().find(|&i| fit(i)).or_else(|| (to..sel).find(|&i| fit(i)))
    };
    found.unwrap_or(sel)
}

/// Which of `paths` are not inside another one of them: those go wherever their folder goes.
pub fn outermost(paths: &[String]) -> Vec<usize> {
    let low: Vec<String> = paths.iter().map(|p| p.trim_end_matches('\\').to_lowercase()).collect();
    let inside = |p: &str| low.iter().any(|q| p.strip_prefix(q.as_str()).is_some_and(|r| r.starts_with('\\')));
    (0..low.len()).filter(|&i| !inside(&low[i])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(p: &Picks) -> Vec<usize> {
        p.rows().collect()
    }

    #[test]
    fn ctrl_click_adds_and_takes_away() {
        let mut p = Picks::default();
        assert_eq!(p.toggle(4, 2), 4);
        assert_eq!(rows(&p), [2, 4], "the row selected before is one of them");
        assert_eq!(p.toggle(7, 4), 7);
        assert_eq!(p.toggle(4, 7), 7, "taking another away keeps the selected row");
        assert_eq!(rows(&p), [2, 7]);
        assert_eq!(p.toggle(7, 7), 2, "taking the selected one away moves to the nearest left");
        assert!(rows(&p).is_empty(), "one row alone is no choice of several");
    }

    #[test]
    fn ctrl_click_on_the_only_row_changes_nothing() {
        let mut p = Picks::default();
        assert_eq!(p.toggle(3, 3), 3);
        assert!(rows(&p).is_empty());
    }

    #[test]
    fn a_range_turns_around_where_it_began() {
        let mut p = Picks::default();
        p.range(3, 5, |_| true);
        assert_eq!(rows(&p), [3, 4, 5]);
        p.range(5, 1, |_| true);
        assert_eq!(rows(&p), [1, 2, 3], "from 3, not from 5");
        p.range(1, 3, |_| true);
        assert!(rows(&p).is_empty(), "back where it began: one row");
        p.range(3, 4, |_| true);
        assert_eq!(rows(&p), [3, 4]);
    }

    #[test]
    fn a_range_starts_at_the_last_ctrl_click() {
        let mut p = Picks::default();
        p.toggle(6, 1);
        p.range(6, 8, |_| true);
        assert_eq!(rows(&p), [6, 7, 8]);
    }

    #[test]
    fn a_range_leaves_out_what_is_not_a_file() {
        let mut p = Picks::default();
        p.range(0, 4, |i| i != 0 && i != 2);
        assert_eq!(rows(&p), [1, 3, 4]);
    }

    #[test]
    fn rows_follow_what_leaves_the_list() {
        let mut p = Picks::default();
        p.range(2, 5, |_| true);
        p.removed(0);
        assert_eq!(rows(&p), [1, 2, 3, 4]);
        p.removed(2);
        assert_eq!(rows(&p), [1, 2, 3]);
        p.removed(1);
        p.removed(1);
        assert!(rows(&p).is_empty());
    }

    #[test]
    fn steps_stop_only_on_files() {
        let all = |_: usize| true;
        assert_eq!(step(2, 1, 5, all), 3);
        assert_eq!(step(4, 1, 5, all), 4);
        assert_eq!(step(0, -1, 5, all), 0);
        assert_eq!(step(1, 8, 5, all), 4);
        assert_eq!(step(3, isize::MIN, 5, all), 0);
        assert_eq!(step(0, isize::MAX, 5, all), 4);
        let odd = |i: usize| i % 2 == 1;
        assert_eq!(step(1, 1, 5, odd), 3, "over the row that isn't one");
        assert_eq!(step(3, 1, 5, odd), 3, "nothing past it");
        assert_eq!(step(3, -8, 5, odd), 1);
        assert_eq!(step(0, 1, 1, |_| false), 0);
    }

    #[test]
    fn what_is_inside_a_chosen_folder_goes_with_it() {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(outermost(&v(&[r"C:\a\b\x.txt", r"C:\A", r"C:\ab\y.txt", r"D:\a\z"])), [1, 2, 3]);
        assert_eq!(outermost(&v(&[r"C:\", r"C:\a", r"D:\b"])), [0, 2]);
        assert_eq!(outermost(&v(&[r"C:\a.txt", r"C:\a.txt.bak"])), [0, 1]);
    }
}
