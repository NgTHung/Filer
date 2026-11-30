use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::List;

use crate::model::{DirectoryListing, Model};

pub fn draw(model: &Model, frame: &mut Frame<'_>) {
    let layout = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ]);
    let [title, body, status] = frame.area().layout(&layout);

    frame.render_widget(Line::from("Filer TUI").centered(), title);
    match &model.listing {
        DirectoryListing::Loading => frame.render_widget(Line::from("LOADING"), body),
        DirectoryListing::Loaded { entries, .. } => frame.render_widget(
            List::new(entries.iter().map(|entry| entry.name.as_str())),
            body,
        ),
        DirectoryListing::Failed(message) => {
            frame.render_widget(Line::styled(message.as_str(), Style::new().red()), body);
        }
    }
    if let Some(notice) = model.notices.current() {
        frame.render_widget(
            Line::styled(notice.message.as_str(), Style::new().yellow()),
            status,
        );
    }
}
