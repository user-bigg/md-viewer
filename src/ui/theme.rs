use crate::core::{
    lines::{Gap, LineKind, Nesting},
    style::{Face, Look},
};

pub const COLUMN_WIDTH: f64 = 640.0;
pub const FULL_COLUMN: f64 = 100_000.0;
pub const GUTTER: f64 = 80.0;
pub const NARROW_GUTTER: f64 = 28.0;
pub const NARROW_COLUMN: f64 = 320.0;
pub const MATCH_PADDING: f64 = 1.5;
pub const MATCH_RADIUS: f64 = 4.0;
pub const VERTICAL_INSET: f64 = 48.0;
pub const TEXT_BASELINE: f64 = 21.0;
pub const TEXT_DESCENT: f64 = 3.0;
pub const REVEAL_MARGIN: f64 = 24.0;
pub const OVERDRAW: f64 = 240.0;
pub const ZOOMS: [f64; 9] = [0.75, 0.85, 1.0, 1.15, 1.3, 1.5, 1.75, 2.0, 2.5];

pub const WINDOW_WIDTH: f64 = 960.0;
pub const WINDOW_HEIGHT: f64 = 760.0;
pub const WINDOW_STEP: f64 = 24.0;

pub const TAB_BAR: f64 = 38.0;
pub const TAB_FONT: f64 = 13.0;
pub const TAB_PADDING: f64 = 16.0;
pub const TAB_MARK: f64 = 22.0;
pub const TAB_MARK_GAP: f64 = 10.0;
pub const TAB_DOT: f64 = 4.5;
pub const TAB_CROSS: f64 = 6.0;
pub const TAB_RULE: f64 = 22.0;
pub const TAB_RULE_ALPHA: f64 = 0.22;
pub const TAB_FOLDER_GAP: f64 = 5.0;
pub const TAB_NARROWEST: f64 = 160.0;
pub const TAB_FOLDER_NARROWEST: f64 = 16.0;
pub const TAB_LOCK: f64 = 9.0;
pub const TAB_LOCK_GAP: f64 = 6.0;
pub const TAB_HOVER_HEIGHT: f64 = 26.0;
pub const TAB_HOVER_INSET: f64 = 5.0;
pub const TAB_BESIDE_ALPHA: f64 = 0.86;
pub const TAB_RESTING_SHARE: f64 = 0.75;
pub const TAB_PUSH_TIME: f64 = 0.25;
pub const TAB_PULL: f64 = 4.0;
pub const GLIDE_TIME: f64 = 0.055;
pub const PAGE_BESIDE: f64 = 320.0;
pub const TAB_EDGE: f64 = 14.0;
pub const TAB_ARROW: f64 = 30.0;
pub const TAB_ARROW_SIZE: f64 = 4.0;
pub const TAB_WHEEL_STEP: f64 = 24.0;

pub const SIDEBAR_WIDTH: f64 = 240.0;
pub const SIDEBAR_NARROWEST: f64 = 160.0;
pub const SIDEBAR_WIDEST: f64 = 420.0;
pub const PAGE_NARROWEST: f64 = 320.0;
pub const SIDEBAR_ROW: f64 = 26.0;
pub const SIDEBAR_FONT: f64 = 13.0;

pub const SIDEBAR_HEADER_FONT: f64 = 12.0;
pub const SIDEBAR_HEADER_GAP: f64 = 14.0;
pub const ROW_INSET: f64 = 10.0;
pub const ROW_RADIUS: f64 = 6.0;

pub const PALETTE_WIDTH: f64 = 560.0;
pub const PALETTE_TOP: f64 = 56.0;
pub const PALETTE_SHARE: f64 = 0.5;
pub const PALETTE_FEWEST: usize = 3;
pub const PREVIEW_GAP: f64 = 12.0;
pub const SECTION_GAP: f64 = 24.0;
pub const FOUND_SHARE: f64 = 0.66;
pub const GLIMPSE_TIME: f64 = 0.9;
pub const GLIMPSE_FADE: f64 = 0.4;
pub const GLIMPSE_PADDING: f64 = 5.0;
pub const GLIMPSE_RADIUS: f64 = 6.0;
pub const PALETTE_FIELD: f64 = 52.0;
pub const PALETTE_ROWS: usize = 9;
pub const PALETTE_NAME_ROW: f64 = 32.0;
pub const PALETTE_TEXT_ROW: f64 = 46.0;
pub const PALETTE_LIST_EDGE: f64 = 10.0;
pub const PREVIEW_DELAY: f64 = 0.04;
pub const PALETTE_PADDING: f64 = 10.0;
pub const PALETTE_RADIUS: f64 = 12.0;
pub const PALETTE_QUERY_FONT: f64 = 18.0;
pub const PALETTE_FONT: f64 = 14.0;
pub const PALETTE_SMALL_FONT: f64 = 12.0;

pub const GHOST_ROOM: f64 = 24.0;
pub const QUESTION_PAUSE: f64 = 0.6;
pub const QUESTION_FONT: f64 = 13.0;
pub const QUESTION_EDGE: f64 = 20.0;
pub const QUESTION_TOP: f64 = 14.0;
pub const QUESTION_GAP: f64 = 4.0;
pub const QUESTION_BOTTOM: f64 = 14.0;
pub const QUESTION_BETWEEN: f64 = 6.0;
pub const QUESTION_TALLEST: f64 = 400.0;

pub const HIDDEN_SIZE: f64 = 0.01;
pub const HIDDEN_TAB_WIDTH: f64 = 0.05;
pub const TAB_WIDTH: f64 = 28.0;
pub const TAB_STOPS: u32 = 20;

pub const LIST_INDENT: f64 = 24.0;
pub const QUOTE_INDENT: f64 = 20.0;
pub const QUOTE_BAR: f64 = 2.0;
pub const QUOTE_MARK_OFFSET: f64 = 6.0;
pub const QUOTE_BAR_INSET: f64 = 4.0;
pub const BULLET_SIZE: f64 = 5.0;
pub const BULLET_OFFSET: f64 = 16.0;
pub const CHECKBOX_SIZE: f64 = 14.0;
pub const CHECKBOX_OFFSET: f64 = 22.0;

pub const CARD_PADDING: f64 = 16.0;
pub const INDENTED_CARD_PADDING: f64 = 12.0;
pub const CARD_RADIUS: f64 = 8.0;
pub const INLINE_CODE_PADDING: f64 = 3.0;
pub const INLINE_CODE_RADIUS: f64 = 4.0;
pub const INLINE_CODE_HEIGHT: f64 = 20.0;

pub const RESTORE_GAP: f64 = 12.0;
pub const RESTORE_SIZE: f64 = 24.0;
pub const RESTORE_ICON: f64 = 13.0;
pub const WAITING_PADDING: f64 = 4.0;
pub const WAITING_WIDTH: f64 = 28.0;
pub const WAITING_HEIGHT: f64 = 26.0;
pub const WAITING_CARET: f64 = 2.0;
pub const NOTE_SIZE: f64 = 13.0;
pub const WAITING_TINT: f64 = 0.12;

pub const RULER_BAND: f64 = 36.0;
pub const RULER_HEIGHT: f64 = 220.0;
pub const RULER_SHORT: f64 = 5.0;
pub const RULER_LONG: f64 = 9.0;
pub const RULER_EDGE: f64 = 20.0;
pub const RULER_AIR: f64 = 4.0;
pub const RULER_DOT: f64 = 3.0;
pub const RULER_FADE: f64 = 180.0;
pub const ABOUT_FONT: f64 = 11.0;
pub const RULER_FONT: f64 = 11.0;
pub const RULER_MAGNET: f64 = 10.0;
pub const RULER_DELAY: f64 = 0.15;

pub const LINK_LINE_ALPHA: f64 = 0.4;

pub const SPECIAL_SIZE: f64 = 12.0;
pub const SPECIAL_ICON: f64 = 14.0;
pub const SPECIAL_GAP: f64 = 4.0;
pub const SPECIAL_TINT: f64 = 0.18;
pub const SPECIAL_HEIGHT: f64 = 20.0;
pub const SPECIAL_PADDING: f64 = 5.0;
pub const SPECIAL_MARGIN: f64 = 1.0;

pub const TABLE_LINE: f64 = 24.0;
pub const TABLE_ABOVE: f64 = 4.0;
pub const TABLE_DRAWN_SHIFT: f64 = 1.0;
pub const TABLE_BELOW: f64 = 8.0;
pub const TABLE_GAP: f64 = 28.0;
pub const TABLE_MIN_COLUMN: f64 = 24.0;
pub const TABLE_RULE: f64 = 1.0;

pub const STRIP_REACH: f64 = 10.0;
pub const STRIP_FADE: f64 = 40.0;
pub const STRIP_TOP: f64 = 12.0;
pub const STRIP_LONG: f64 = 24.0;
pub const STRIP_SHORT: f64 = 9.0;
pub const STRIP_GAP: f64 = 10.0;
pub const STRIP_LINE: f64 = 18.0;
pub const STRIP_DATE: f64 = 150.0;
pub const STRIP_ASIDE: f64 = 16.0;
pub const STRIP_FONT: f64 = 13.0;
pub const STRIP_HEIGHT: f64 = 104.0;
pub const PAST_PLACE: f64 = 180.0;
pub const MARK_PLACE: f64 = 44.0;
pub const MARK_WIDTH: f64 = 4.0;
pub const MARK_GONE: f64 = 14.0;
pub const MARK_ROOM: f64 = 8.0;
pub const MARK_EDGE: f64 = 4.0;

pub const EXHIBIT_MARGIN: f64 = 48.0;
pub const EXHIBIT_GAP: f64 = 12.0;
pub const EXHIBIT_LINE: f64 = 18.0;
pub const EXHIBIT_TITLE: f64 = 16.0;
pub const EXHIBIT_FONT: f64 = 12.0;

pub const IMAGE_MAX_HEIGHT: f64 = 420.0;
pub const IMAGE_RADIUS: f64 = 8.0;
pub const IMAGE_GAP: f64 = 12.0;

pub fn font_size(face: Face) -> f64 {
    match face {
        Face::Heading(1) => 28.0,
        Face::Heading(2) => 22.0,
        Face::Heading(3) => 18.0,
        Face::Heading(_) | Face::Body => 16.0,
        Face::Code => 14.0,
        Face::Fence => 11.0,
    }
}

pub fn line_height(kind: &LineKind) -> f64 {
    match kind {
        LineKind::Heading(1) => 36.0,
        LineKind::Heading(2) => 28.0,
        LineKind::Code => 20.0,
        LineKind::Fence => CARD_PADDING,
        LineKind::Underline => 12.0,
        LineKind::Blank => 12.0,
        _ => 24.0,
    }
}

pub fn line_height_of(look: &Look) -> f64 {
    match look.is_open {
        true => line_height(&LineKind::Text),
        false => line_height(&look.kind),
    }
}

pub fn gap(gap: Gap) -> f64 {
    match gap {
        Gap::None => 0.0,
        Gap::Item => 6.0,
        Gap::Block => 12.0,
        Gap::Section => 24.0,
        Gap::SectionAfterText => 36.0,
    }
}

pub fn text_middle(kind: &LineKind) -> f64 {
    match kind {
        LineKind::Heading(level) => font_size(Face::Heading(*level)) * 0.35,
        LineKind::Code => 4.5,
        _ => 5.5,
    }
}

pub fn marker_indent(nesting: &[Nesting]) -> f64 {
    let item = nesting.iter().rposition(|nesting| *nesting == Nesting::Item);
    indent(&nesting[..item.map_or(nesting.len(), |item| item + 1)])
}

pub fn indent(nesting: &[Nesting]) -> f64 {
    nesting
        .iter()
        .enumerate()
        .map(|(index, nesting)| match nesting {
            Nesting::Quote => QUOTE_INDENT,
            Nesting::Item if index == 0 => 0.0,
            Nesting::Item => LIST_INDENT,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_markers_before_quotes_in_an_item() {
        let (item, quote) = (Nesting::Item, Nesting::Quote);
        assert_eq!(marker_indent(&[item, quote, quote]), 0.0);
        assert_eq!(marker_indent(&[item, item, quote]), LIST_INDENT);
        assert_eq!(marker_indent(&[quote, item]), indent(&[quote, item]));
    }
}
