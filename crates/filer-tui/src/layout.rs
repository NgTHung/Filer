//! # Layout
//!
//! Splits the terminal into the path line, the entry list, and the status
//! line. `update` needs the list height to keep the cursor on screen, and
//! `view` needs the same rows to draw, so both read the split from here and
//! cannot disagree about how many entries fit.
//!
//! ```
//! use filer_tui::layout::{body_height, split};
//! use ratatui::layout::Rect;
//!
//! let [_path, body, _status] = split(Rect::new(0, 0, 80, 24));
//! assert_eq!(usize::from(body.height), body_height(24));
//! ```

use ratatui::layout::{Constraint, Layout, Rect};

pub const PATH_ROWS: u16 = 1;
pub const STATUS_ROWS: u16 = 1;

/// Rows left for entries in a terminal of `height` rows.
pub fn body_height(height: u16) -> usize {
    usize::from(height.saturating_sub(PATH_ROWS + STATUS_ROWS))
}

/// The path line, entry list, and status line areas, top to bottom.
pub fn split(area: Rect) -> [Rect; 3] {
    area.layout(&Layout::vertical([
        Constraint::Length(PATH_ROWS),
        Constraint::Fill(1),
        Constraint::Length(STATUS_ROWS),
    ]))
}
