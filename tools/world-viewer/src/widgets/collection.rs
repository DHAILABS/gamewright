//! A filtered view with stable selection. Index only when data or filters
//! change. Drawing and hit testing visit at most one page.
use super::{Rect, Vec2};
use serde::Serialize;
use std::ops::Range;

#[derive(Serialize)]
pub struct Page<T> {
    pub total: usize,
    pub number: usize,
    pub pages: usize,
    pub rows: Vec<Entry<T>>,
}

#[derive(Serialize)]
pub struct Entry<T> {
    pub index: usize,
    pub selected: bool,
    pub bounds: [f32; 4],
    pub item: T,
}

pub struct Collection<T, const PAGE: usize> {
    rows: Vec<T>,
    visible: Vec<usize>,
    selected: usize,
}
impl<T, const PAGE: usize> Default for Collection<T, PAGE> {
    fn default() -> Self {
        assert!(PAGE > 0);
        Self {
            rows: vec![],
            visible: vec![],
            selected: 0,
        }
    }
}

impl<T, const PAGE: usize> Collection<T, PAGE> {
    /// Preserve a selected item's identity through reordering. On removal,
    /// choose the next item at its old position, clamped to the last row.
    /// Returns true only when the original selection survived.
    pub fn replace(
        &mut self,
        rows: Vec<T>,
        filter: impl Fn(&T) -> bool,
        same: impl Fn(&T, &T) -> bool,
    ) -> bool {
        let old = self.visible.get(self.selected).copied();
        let previous = std::mem::replace(&mut self.rows, rows);
        let position = self.selected;
        self.filter(filter);
        let found = old.and_then(|i| {
            self.visible
                .iter()
                .position(|j| same(&previous[i], &self.rows[*j]))
        });
        self.select(found.unwrap_or(position));
        found.is_some()
    }
    pub fn filter(&mut self, filter: impl Fn(&T) -> bool) {
        self.visible.clear();
        self.visible.extend(
            self.rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| filter(r).then_some(i)),
        );
        self.selected = 0;
    }
    /// Refilter a directory without losing a still-visible selection. If a
    /// filter hides the selected item, start at the first result.
    pub fn refilter(&mut self, filter: impl Fn(&T) -> bool) -> bool {
        let old = self.visible.get(self.selected).copied();
        self.filter(filter);
        let Some(index) = old.and_then(|id| self.visible.iter().position(|&i| i == id)) else {
            return false;
        };
        self.select(index);
        true
    }
    /// Sort only the visible index. Equal rows keep their input order.
    pub fn sort_visible(&mut self, compare: impl FnMut(&T, &T) -> std::cmp::Ordering) {
        let mut compare = compare;
        let old = self.visible.get(self.selected).copied();
        self.visible
            .sort_by(|&a, &b| compare(&self.rows[a], &self.rows[b]));
        if let Some(id) = old {
            self.selected = self.visible.iter().position(|&i| i == id).unwrap()
        }
    }
    pub fn move_by(&mut self, delta: isize) {
        self.select(self.selected.saturating_add_signed(delta))
    }
    pub fn len(&self) -> usize {
        self.visible.len()
    }
    pub fn is_empty(&self) -> bool {
        self.visible.is_empty()
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.len().saturating_sub(1));
    }
    /// Reveal a matching item even when it is on a different page.
    pub fn select_where(&mut self, matches: impl Fn(&T) -> bool) -> bool {
        if let Some(index) = self
            .visible
            .iter()
            .position(|&row| matches(&self.rows[row]))
        {
            self.selected = index;
            true
        } else {
            false
        }
    }
    pub fn current(&self) -> Option<&T> {
        self.get(self.selected)
    }
    pub fn get(&self, index: usize) -> Option<&T> {
        self.visible.get(index).map(|i| &self.rows[*i])
    }
    pub fn page(&self) -> usize {
        self.selected / PAGE
    }
    pub fn pages(&self) -> usize {
        self.len().div_ceil(PAGE)
    }
    pub fn range(&self) -> Range<usize> {
        let start = self.page() * PAGE;
        start..start.saturating_add(PAGE).min(self.len())
    }
    pub fn items(&self) -> impl Iterator<Item = (usize, &T)> {
        self.range().map(|i| (i, &self.rows[self.visible[i]]))
    }
    /// Describe only public row information. Bounds are logical x/y/width/height.
    /// Pages are numbered from one, or zero when the collection is empty.
    pub fn inspect<U>(&self, layout: Rows, describe: impl Fn(&T) -> U) -> Page<U> {
        Page {
            total: self.len(),
            number: if self.is_empty() { 0 } else { self.page() + 1 },
            pages: self.pages(),
            rows: self
                .items()
                .enumerate()
                .map(|(slot, (index, row))| {
                    let r = layout.bounds(slot);
                    Entry {
                        index,
                        selected: self.selected == index,
                        bounds: [r.at.x, r.at.y, r.size.x, r.size.y],
                        item: describe(row),
                    }
                })
                .collect(),
        }
    }
    pub fn hit(&self, layout: Rows, point: Vec2) -> Option<usize> {
        self.range()
            .enumerate()
            .find(|(i, _)| layout.bounds(*i).contains(point))
            .map(|(_, n)| n)
    }
}

#[derive(Clone, Copy)]
pub struct Rows {
    pub first: Rect,
    pub gap: f32,
}
impl Rows {
    pub fn bounds(self, slot: usize) -> Rect {
        Rect {
            at: self.first.at + Vec2::Y * ((self.first.size.y + self.gap) * slot as f32),
            ..self.first
        }
    }
}

#[test]
fn filtered_pages_track_identity_and_ignore_empty_space() {
    let mut list = Collection::<usize, 10>::default();
    let layout = Rows {
        first: Rect::new(0., 0., 100., 20.),
        gap: 2.,
    };
    let even = |v: &usize| v.is_multiple_of(2);
    list.replace((0..100_000).collect(), even, usize::eq);
    list.select(40_003);
    assert_eq!(list.items().count(), 10);
    let page = list.inspect(layout, |v| *v);
    assert_eq!(page.number, 4001);
    for entry in page.rows {
        let [x, y, w, h] = entry.bounds;
        assert_eq!(
            list.hit(layout, Vec2::new(x + w / 2., y + h / 2.)),
            Some(entry.index)
        );
        assert_eq!(entry.selected, entry.item == 80_006);
    }
    assert_eq!(list.hit(layout, Vec2::new(0., 22.)), Some(40_001));
    assert_eq!(list.hit(layout, Vec2::new(0., 21.)), None);
    assert!(list.replace((0..100_000).rev().collect(), even, usize::eq));
    assert_eq!(list.current(), Some(&80_006));
    assert!(!list.replace(vec![2, 4, 6], even, usize::eq));
    assert_eq!(list.current(), Some(&6));
    assert_eq!(list.hit(layout, Vec2::new(0., 66.)), None);
    list.filter(|_| false);
    assert!(list.is_empty());
    assert_eq!(list.current(), None);
    assert_eq!(list.pages(), 0);
}

#[test]
fn filtered_directory_preserves_matching_selection_when_sorted() {
    let mut c = Collection::<_, 2>::default();
    c.replace(
        vec![("A", 1), ("C", 1), ("B", 2), ("D", 0)],
        |_| true,
        |a, b| a.0 == b.0,
    );
    c.move_by(1);
    c.sort_visible(|a, b| b.1.cmp(&a.1));
    assert_eq!(c.current(), Some(&("C", 1)));
    assert_eq!(c.page(), 1);
    assert!(c.refilter(|a| a.1 == 1));
    assert_eq!(c.selected(), 1);
    assert!(!c.refilter(|a| a.1 == 2));
    assert_eq!(c.current(), Some(&("B", 2)));
    assert!(!c.refilter(|_| false));
    c.move_by(isize::MAX);
    assert_eq!(c.current(), None);
}
