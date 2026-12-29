pub const BODY_SIZE: f64 = 16.0;
pub const CODE_SIZE: f64 = 14.0;
pub const LINE_HEIGHT_MULTIPLE: f64 = 1.34;
pub const COLUMN_WIDTH: f64 = 700.0;
pub const GUTTER: f64 = 80.0;
pub const VERTICAL_INSET: f64 = 40.0;
pub const HEADING_SPACE_ABOVE: f64 = 12.0;
pub const HIDDEN_SIZE: f64 = 0.01;

pub fn heading_size(level: u8) -> f64 {
    match level {
        1 => 28.0,
        2 => 22.0,
        _ => 18.0,
    }
}
