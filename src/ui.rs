use ratatui::{
    layout::{Constraint, Layout, Rect},
    widgets::{Block, Borders, Clear, Paragraph, Widget},
    Frame,
};
use tui_input::Input;

pub struct Ui {}

impl Ui {
    /// Center a popup of `width_pct` percent of the area width and
    /// `height_rows` absolute rows (not a percentage) inside `r`.
    pub fn create_rect_area(width_pct: u16, height_rows: u16, r: Rect) -> Rect {
        let width_pct = width_pct.min(100);
        let content_height = height_rows.min(r.height.saturating_sub(2));
        let vertical_margin = (r.height.saturating_sub(content_height)) / 2;

        let popup_layout = Layout::vertical([
            Constraint::Length(vertical_margin),
            Constraint::Length(content_height),
            Constraint::Min(vertical_margin),
        ])
        .split(r);

        Layout::horizontal([
            Constraint::Percentage((100 - width_pct) / 2),
            Constraint::Min(width_pct),
            Constraint::Percentage((100 - width_pct) / 2),
        ])
        .split(popup_layout[1])[1]
    }

    pub fn create_modal<W: Widget>(
        f: &mut Frame,
        width_pct: u16,
        height_rows: u16,
        area: Rect,
        widget: W,
    ) {
        let area = Ui::create_rect_area(width_pct, height_rows, area);
        f.render_widget(Clear, area); //this clears out the background
        f.render_widget(widget, area);
    }

    pub fn create_input_modal(title: &str, f: &mut Frame, area: Rect, input: &Input) {
        let area = Ui::create_rect_area(50, 3, area);

        let width = area.width.max(3) - 3;
        let scroll = input.visual_scroll(width as usize);

        let input_widget = Paragraph::new(input.value())
            .block(Block::default().borders(Borders::ALL).title(title))
            .scroll((0, scroll as u16));

        f.render_widget(Clear, area); //this clears out the background
        f.render_widget(input_widget, area);

        f.set_cursor(
            // Put cursor past the end of the input text
            area.x + ((input.visual_cursor()).max(scroll) - scroll) as u16 + 1,
            // Move one line down, from the border to the input line
            area.y + 1,
        )
    }
}
