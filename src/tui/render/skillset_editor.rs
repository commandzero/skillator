//! Draw the staged Skillset member picker.

use super::*;

pub(super) fn render(
    frame: &mut Frame<'_>,
    model: &Model,
    editor: &crate::tui::skillsets::Editor,
    interactions: &mut InteractionMap,
) {
    let area = centered(frame.area(), 86, 78);
    frame.render_widget(Clear, area);
    let title = if editor.id.is_some() {
        "Edit Skillset"
    } else {
        "New Skillset"
    };
    frame.render_widget(
        modal_controls_block(title, &model.overlay, area, interactions),
        area,
    );
    let inner = area.inner(ratatui::layout::Margin {
        horizontal: 1,
        vertical: 1,
    });
    if inner.height < 4 {
        return;
    }
    render_field(frame, interactions, editor, (editor_line(inner, 0), true));
    render_field(frame, interactions, editor, (editor_line(inner, 1), false));
    frame.render_widget(
        Paragraph::new(format!(
            "{} selected · Tab name/find · ↑↓ browse · Space toggle",
            editor.count()
        ))
        .style(dim_style()),
        editor_line(inner, 2),
    );
    render_choices(frame, interactions, editor, inner);
}

fn editor_line(inner: Rect, offset: u16) -> Rect {
    Rect::new(inner.x, inner.y + offset, inner.width, 1)
}

fn render_field(
    frame: &mut Frame<'_>,
    interactions: &mut InteractionMap,
    editor: &crate::tui::skillsets::Editor,
    (area, name): (Rect, bool),
) {
    let (label, value, action) = if name {
        ("Name", &editor.name, Action::SkillsetFocusName)
    } else {
        ("Find", &editor.search, Action::SkillsetFocusSearch)
    };
    let cursor = if editor.name_focused == name {
        "▌"
    } else {
        ""
    };
    frame.render_widget(Paragraph::new(format!("{label}  {value}{cursor}")), area);
    interactions.add(area, action);
}

fn render_choices(
    frame: &mut Frame<'_>,
    interactions: &mut InteractionMap,
    editor: &crate::tui::skillsets::Editor,
    inner: Rect,
) {
    let count = usize::from(inner.height - 3);
    let first = editor.cursor.saturating_sub(count.saturating_sub(1));
    let list = Rect::new(inner.x, inner.y + 3, inner.width, inner.height - 3);
    interactions.add_scroll(list, Action::MoveUp, Action::MoveDown);
    for (position, index) in editor
        .visible()
        .into_iter()
        .enumerate()
        .skip(first)
        .take(count)
    {
        let entry = &editor.entries[index];
        let bounds = editor_line(inner, (3 + position - first) as u16);
        let checked = if editor.checked(index) { "[x]" } else { "[ ]" };
        let unavailable = if entry.available {
            ""
        } else {
            " (unavailable)"
        };
        let style = if position == editor.cursor {
            Style::default().fg(BONE).bg(SELECTED_BACKGROUND)
        } else if !entry.available {
            dim_style()
        } else {
            Style::default()
        };
        frame.render_widget(
            Paragraph::new(format!("{checked} {}{unavailable}", entry.label)).style(style),
            bounds,
        );
        interactions.add(bounds, Action::SkillsetPick(index));
    }
}
