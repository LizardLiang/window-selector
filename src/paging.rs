//! Pure paging arithmetic for the grid overlay (no window handles needed).

use crate::state::OverlayState;
use std::ops::Range;

/// Current page and page size of the grid overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pager {
    /// Zero-based index of the page currently shown.
    pub page: usize,
    /// Number of windows per page.
    pub page_size: usize,
}

impl Pager {
    pub fn new(page_size: usize) -> Self {
        Self { page: 0, page_size }
    }

    /// Back to page 1 (called when the overlay hides; `show` builds a fresh pager).
    pub fn reset(&mut self) {
        self.page = 0;
    }

    /// Number of pages needed for `n` windows (at least 1).
    pub fn page_count(&self, n: usize) -> usize {
        n.div_ceil(self.page_size.max(1)).max(1)
    }

    /// Global snapshot index range shown on the current page.
    pub fn page_range(&self, n: usize) -> Range<usize> {
        let size = self.page_size.max(1);
        let start = (self.page * size).min(n);
        start..(start + size).min(n)
    }

    /// Target page for Right arrow (wraps to the first); None when one page.
    pub fn next_target(&self, n: usize) -> Option<usize> {
        let count = self.page_count(n);
        (count > 1).then(|| (self.page + 1) % count)
    }

    /// Target page for Left arrow (wraps to the last); None when one page.
    pub fn prev_target(&self, n: usize) -> Option<usize> {
        let count = self.page_count(n);
        (count > 1).then(|| (self.page + count - 1) % count)
    }
}

/// Text of the quick-list page indicator: None for a single page.
pub fn page_indicator_text(page: usize, page_count: usize) -> Option<String> {
    (page_count > 1).then(|| format!("\u{2190} {} / {} \u{2192}", page + 1, page_count))
}

/// Overlay state after an arrow key: a real page change clears the selection.
pub fn state_after_page_change(changed: bool, state: &OverlayState) -> OverlayState {
    if changed {
        OverlayState::Active { selected: None }
    } else {
        state.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid_layout::{compute_grid_with_padding, page_capacity, QUICK_LIST_BAR_HEIGHT};

    fn pager_at(page: usize, page_size: usize) -> Pager {
        Pager { page, page_size }
    }

    #[test]
    fn page_count_is_ceiling_and_at_least_one() {
        let p = pager_at(0, 26);
        assert_eq!(p.page_count(0), 1);
        assert_eq!(p.page_count(1), 1);
        assert_eq!(p.page_count(26), 1);
        assert_eq!(p.page_count(27), 2);
        assert_eq!(p.page_count(128), 5);
    }

    #[test]
    fn page_range_partial_last_page_partial_last_page() {
        // Partial last page: 128 windows, page 5 (index 4) holds 24.
        assert_eq!(pager_at(0, 26).page_range(128), 0..26);
        assert_eq!(pager_at(1, 26).page_range(128), 26..52);
        assert_eq!(pager_at(4, 26).page_range(128), 104..128);
        assert_eq!(pager_at(4, 26).page_range(128).len(), 24);
        // Out-of-range page yields an empty range, never a panic.
        assert_eq!(pager_at(9, 26).page_range(128), 128..128);
    }

    #[test]
    fn next_page_wraps_next_page_wraps() {
        let p = pager_at(4, 26);
        assert_eq!(p.next_target(128), Some(0));
        assert_eq!(pager_at(1, 26).next_target(128), Some(2));
    }

    #[test]
    fn previous_page_wraps_previous_page_wraps() {
        let p = pager_at(0, 26);
        assert_eq!(p.prev_target(128), Some(4));
        assert_eq!(pager_at(3, 26).prev_target(128), Some(2));
    }

    #[test]
    fn few_windows_fit_one_page_arrows_do_nothing() {
        let p = pager_at(0, 26);
        assert_eq!(p.page_count(10), 1);
        assert_eq!(p.page_range(10), 0..10);
        assert_eq!(p.next_target(10), None);
        assert_eq!(p.prev_target(10), None);
    }

    #[test]
    fn reopen_after_paging_resets_to_page_one() {
        let mut p = pager_at(0, 26);
        p.page = p.next_target(128).unwrap();
        p.page = p.next_target(128).unwrap();
        assert_eq!(p.page, 2);
        p.reset();
        assert_eq!(p.page, 0);
        assert_eq!(p.page_range(128), 0..26);
    }

    #[test]
    fn select_then_page_clears_selection() {
        let selected = OverlayState::Active { selected: Some(3) };
        let after = state_after_page_change(true, &selected);
        assert!(matches!(after, OverlayState::Active { selected: None }));
    }

    #[test]
    fn select_then_page_keeps_selection_when_page_cannot_change() {
        let selected = OverlayState::Active { selected: Some(3) };
        let after = state_after_page_change(false, &selected);
        assert!(matches!(after, OverlayState::Active { selected: Some(3) }));
    }

    #[test]
    fn indicator_shown_on_page_two_of_five() {
        assert_eq!(
            page_indicator_text(1, 5).as_deref(),
            Some("\u{2190} 2 / 5 \u{2192}")
        );
    }

    #[test]
    fn no_indicator_for_one_page() {
        assert_eq!(page_indicator_text(0, 1), None);
    }

    #[test]
    fn many_windows_split_into_pages() {
        // 1920x1200 primary monitor: grid area is 1200 minus the quick-list bar.
        let area_h = 1200.0 - QUICK_LIST_BAR_HEIGHT;
        assert_eq!(area_h, 1164.0);
        let page_size = 26usize.min(page_capacity(1920.0, area_h, 16.0)).max(1);
        assert_eq!(page_size, 26);
        let pager = Pager::new(page_size);
        assert_eq!(pager.page_count(128), 5);
        assert_eq!(pager.page_range(128), 0..26);
    }

    #[test]
    fn partial_last_page_leaves_trailing_cells_empty() {
        // A full page's grid has page_size cells; the last page only fills the first ones.
        let full = compute_grid_with_padding(26, 1920.0, 1164.0, 16.0);
        assert_eq!(full.cells.len(), 26);
        let pager = pager_at(4, 26);
        assert_eq!(pager.page_range(128).len(), 24);
        // The last page's 24 windows occupy the first 24 of those 26 cells.
        assert!(pager.page_range(128).len() < full.cells.len());
    }
}
