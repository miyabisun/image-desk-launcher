//! The parts of the window: a group with its heading, buttons, a choice among several, a bar of
//! progress, a box of log lines, and the lines that tell a failure. Each carries a debug
//! selector the window's tests find it by.

use gpui::{
    Div, FontWeight, InteractiveElement as _, ParentElement as _, Role, ScrollHandle, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, Toggled, div,
    prelude::FluentBuilder as _, relative,
};

use super::theme::{
    BUTTON_PAD_X, BUTTON_PAD_Y, FS_LABEL, FS_SM, FS_TITLE, LOG_HEIGHT, PROGRESS_HEIGHT, RADIUS_SM,
    SP_2, SP_3, Theme,
};

/// A piece of text that the window's tests can find (`text:<the text>`).
pub fn text(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    let selector = text.clone();
    div()
        .debug_selector(move || format!("text:{selector}"))
        .child(text)
}

/// A group of the page: its heading (title), then what is put in it.
pub fn group(theme: &Theme, id: &str, heading: &str) -> Stateful<Div> {
    let selector = format!("group-{id}");
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Group)
        .aria_label(heading.to_owned())
        .flex()
        .flex_col()
        .gap(SP_2)
        .child(
            div()
                .id(SharedString::from(format!("heading-{id}")))
                .role(Role::Heading)
                .text_size(FS_TITLE)
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(gpui::relative(1.3))
                .text_color(theme.on_surface)
                .child(text(heading.to_owned())),
        )
}

/// A button: the raised surface in a 1px border, the hover's wash under the pointer. A button
/// that cannot be used now is drawn at half strength, takes no focus and answers no click.
pub fn button(theme: &Theme, id: &str, label: &str, enabled: bool) -> Stateful<Div> {
    let selector = format!("button-{id}");
    let (hover, focused) = (theme.hover, theme.accent);
    let button = div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label.to_owned())
        .flex_none()
        .px(BUTTON_PAD_X)
        .py(BUTTON_PAD_Y)
        .border_1()
        .border_color(theme.border)
        .rounded(RADIUS_SM)
        .bg(theme.surface_raised)
        .text_color(theme.on_surface)
        .text_size(FS_LABEL)
        .font_weight(FontWeight::MEDIUM)
        .line_height(gpui::relative(1.2))
        .child(text(label.to_owned()));
    if enabled {
        button
            .tab_index(0)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .focus_visible(move |s| s.border_color(focused))
    } else {
        button.opacity(0.5)
    }
}

/// One of a group's choices, of which one is chosen: the chosen one on the accent's wash in the
/// accent's border.
pub fn choice(theme: &Theme, id: &str, label: &str, chosen: bool) -> Stateful<Div> {
    let selector = format!("choice-{id}");
    let (hover, focused) = (theme.hover, theme.accent);
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::RadioButton)
        .aria_label(label.to_owned())
        .aria_toggled(if chosen {
            Toggled::True
        } else {
            Toggled::False
        })
        .tab_index(0)
        .flex_none()
        .px(BUTTON_PAD_X)
        .py(BUTTON_PAD_Y)
        .border_1()
        .rounded(RADIUS_SM)
        .text_size(FS_LABEL)
        .font_weight(FontWeight::MEDIUM)
        .line_height(gpui::relative(1.2))
        .text_color(theme.on_surface)
        .cursor_pointer()
        .map(|c| {
            if chosen {
                c.bg(theme.accent_subtle).border_color(theme.accent)
            } else {
                c.bg(theme.surface_raised)
                    .border_color(theme.border)
                    .hover(move |s| s.bg(hover))
                    .focus_visible(move |s| s.border_color(focused))
            }
        })
        .child(text(label.to_owned()))
}

/// A failure, in the danger colour: what went wrong and with what.
pub fn trouble(theme: &Theme, id: &str, message: impl Into<SharedString>) -> Stateful<Div> {
    let message = message.into();
    let selector = format!("trouble-{id}");
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Alert)
        .aria_label(message.clone())
        .text_size(FS_SM)
        .line_height(gpui::relative(1.5))
        .text_color(theme.danger)
        .child(text(message))
}

/// A row of buttons or choices, wrapping where the window is narrower than they are.
pub fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(SP_3)
}

/// A quiet line under a heading: body-sm, muted.
pub fn note(theme: &Theme, message: &str) -> Div {
    div()
        .text_size(FS_SM)
        .line_height(gpui::relative(1.5))
        .text_color(theme.muted)
        .child(text(message.to_owned()))
}

/// How much of a task is done (from 0 to 1): the accent over a track in the border's colour.
pub fn progress(theme: &Theme, id: &str, done: f32) -> Stateful<Div> {
    let selector = format!("progress-{id}");
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::ProgressIndicator)
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(1.)
        .aria_numeric_value(f64::from(done))
        .w_full()
        .h(PROGRESS_HEIGHT)
        .rounded(RADIUS_SM)
        .bg(theme.border)
        .child(
            div()
                .h_full()
                .w(relative(done.clamp(0., 1.)))
                .rounded(RADIUS_SM)
                .bg(theme.accent),
        )
}

/// The last lines a program wrote out, oldest first, in a box that scrolls with `scroll`.
pub fn log<'a>(
    theme: &Theme,
    id: &str,
    lines: impl Iterator<Item = &'a str>,
    scroll: &ScrollHandle,
) -> Stateful<Div> {
    let selector = format!("log-{id}");
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Log)
        .track_scroll(scroll)
        .overflow_y_scroll()
        .max_h(LOG_HEIGHT)
        .px(SP_3)
        .py(SP_2)
        .border_1()
        .border_color(theme.border)
        .rounded(RADIUS_SM)
        .bg(theme.surface_raised)
        .text_size(FS_SM)
        .line_height(relative(1.5))
        .text_color(theme.muted)
        .children(lines.map(|line| text(line.to_owned())))
}
