use ratatui::{layout::{Constraint, Layout}, text::Span, widgets::List};
use ratatui::text::Line;

pub(crate) fn draw(model: &crate::model::Model, f: &mut ratatui::prelude::Frame<'_>) {
    let layout = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).spacing(1);
    let [top, main] = f.area().layout(&layout);
    let title = Line::from("Filer TUI").centered();
    f.render_widget(title, top);
    match &model.listing {
        crate::model::DirectoryListing::Loading => f.render_widget(Span::from("LOADING"), main),
        crate::model::DirectoryListing::Loaded { entries,.. } => f.render_widget(List::new(entries.iter().map(|entry| entry.name.as_str())), main),
        crate::model::DirectoryListing::Failed(_) => f.render_widget(Span::from("ERROR"), main),
    }
}
