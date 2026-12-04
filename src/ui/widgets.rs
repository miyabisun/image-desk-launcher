//! The parts of the window: a group with its heading, buttons, a choice among several, a switch,
//! the frame of a text field, a bar of progress, a box of log lines with what it keeps (`Feed`), and the lines that tell a failure. Each carries a debug
//! selector the window's tests find it by.

use gpui::{
    Div, FontWeight, InteractiveElement as _, ParentElement as _, Role, ScrollHandle, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, Toggled, div,
    prelude::FluentBuilder as _, px, relative,
};

use std::{cell::Cell, rc::Rc};

use super::scrollbar::{at_end, takes_wheel};
use super::theme::{
    BUTTON_PAD_X, BUTTON_PAD_Y, FS_LABEL, FS_SM, FS_TITLE, LOG_HEIGHT, PROGRESS_HEIGHT, RADIUS_SM,
    SP_2, SP_3, SWITCH_HEIGHT, SWITCH_WIDTH, Theme,
};
use crate::child::lines::Tail;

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

/// A switch of a setting that is on or off: a track filled with the accent while on, its knob
/// at the end it stands at, and the state in words beside it.
pub fn switch(theme: &Theme, id: &str, label: &str, on: bool) -> Stateful<Div> {
    let selector = format!("switch-{id}");
    let (hover, focused) = (theme.hover, theme.accent);
    let track = div()
        .flex_none()
        .w(SWITCH_WIDTH)
        .h(SWITCH_HEIGHT)
        .p(px(2.))
        .rounded_full()
        .border_1()
        .flex()
        .items_center()
        .map(|track| {
            if on {
                track
                    .bg(theme.accent)
                    .border_color(theme.accent)
                    .justify_end()
            } else {
                track
                    .bg(theme.surface)
                    .border_color(theme.muted)
                    .justify_start()
            }
        })
        .child(div().size(SWITCH_HEIGHT - px(8.)).rounded_full().bg(if on {
            theme.surface_raised
        } else {
            theme.muted
        }));
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Switch)
        .aria_label(label.to_owned())
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .tab_index(0)
        .flex_none()
        .flex()
        .items_center()
        .gap(SP_2)
        .px(SP_2)
        .py(px(4.))
        .rounded(RADIUS_SM)
        .border_1()
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .focus_visible(move |s| s.border_color(focused))
        .child(track)
        .child(
            div()
                .text_size(FS_LABEL)
                .line_height(relative(1.2))
                .child(text(if on { "オン" } else { "オフ" })),
        )
}

/// The frame of a one-line text field `id`, its border the accent while it has the keyboard.
pub fn field(theme: &Theme, id: &str, focused: bool) -> Stateful<Div> {
    let selector = format!("{id}-field");
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .min_w(gpui::px(0.))
        .px(BUTTON_PAD_X)
        .py(BUTTON_PAD_Y)
        .border_1()
        .border_color(if focused { theme.accent } else { theme.border })
        .rounded(RADIUS_SM)
        .bg(theme.surface_raised)
        .text_size(FS_LABEL)
        .line_height(relative(1.2))
        .overflow_hidden()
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

/// The last lines a program wrote out, in a box that follows its end until the user scrolls it
/// up to read, and again once they scroll it back down to its end. While it is read, no line
/// is let go, so that what is read stays where it is.
pub struct Feed {
    lines: Tail,
    scroll: ScrollHandle,
    following: Rc<Cell<bool>>,
}

impl Feed {
    /// A feed keeping at most `most` lines while it follows its end.
    #[must_use]
    pub fn new(most: usize) -> Self {
        Self {
            lines: Tail::new(most),
            scroll: ScrollHandle::new(),
            following: Rc::new(Cell::new(true)),
        }
    }

    pub fn push(&mut self, line: String) {
        if self.following.get() {
            self.lines.push(line);
        } else {
            self.lines.hold(line);
        }
    }

    /// Lets every line go, for a program begun anew, and follows the end again.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.following.set(true);
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// The lines of `feed`, oldest first, in a box. A turn of the wheel over it scrolls the box
/// while it can move that way, and the page only once the box is at its end: GPUI hands the
/// turn to every box under the pointer, the inner first.
pub fn log(theme: &Theme, id: &str, feed: &Feed) -> Div {
    let selector = format!("log-{id}");
    if feed.following.get() {
        // at its end however its lines wrap, also once the window is narrowed or widened
        feed.scroll.scroll_to_bottom();
    }
    let (held, following) = (feed.scroll.clone(), Rc::clone(&feed.following));
    div()
        // the box has moved by the turn when this is told of it, its children first; how far it
        // can go is as it was last laid out
        .on_scroll(move |_, _, cx| {
            let (scrolled, hidden) = (-f32::from(held.offset().y), f32::from(held.max_offset().y));
            following.set(at_end(scrolled, hidden));
            if takes_wheel(scrolled, hidden) {
                cx.stop_propagation();
            }
        })
        .child(
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector.clone())
                .role(Role::Log)
                .track_scroll(&feed.scroll)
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
                .children(feed.lines.iter().map(|line| text(line.to_owned()))),
        )
}
