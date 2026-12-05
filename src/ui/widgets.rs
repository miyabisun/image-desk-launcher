//! The parts of the window: cards, tabs, four-tier buttons, choices, switches, text fields,
//! progress bars, status dots, log boxes (`Feed`), and failure lines. Each carries a debug
//! selector the window's tests find it by.

use std::{cell::Cell, rc::Rc};

use gpui::{
    Div, FontWeight, Hsla, InteractiveElement as _, ParentElement as _, Role, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Toggled, div,
    prelude::FluentBuilder as _, px, relative,
};

use super::scrollbar::{at_end, takes_wheel};
use super::theme::{
    BUTTON_PAD_X, BUTTON_PAD_Y, FS_LABEL, FS_SM, FS_TITLE, LOG_HEIGHT, PROGRESS_HEIGHT, RADIUS_SM,
    SP_1, SP_2, SP_3, SP_4, SWITCH_HEIGHT, SWITCH_WIDTH, Theme,
};
use crate::{
    child::lines::Tail,
    server::board::{Lamp, Tone},
};

/// Visual hierarchy for buttons: Primary (accent fill, at most one per view), Secondary (framed),
/// Quiet (borderless), and Destructive (danger subtle fill + danger border/text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Quiet,
    Destructive,
}

/// A piece of text that the window's tests can find (`text:<the text>`).
pub fn text(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    let selector = text.clone();
    div()
        .debug_selector(move || format!("text:{selector}"))
        .child(text)
}

/// A section container with its heading (title) above a raised card surface.
pub fn section(theme: &Theme, id: &str, heading: &str) -> Stateful<Div> {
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
                .text_size(FS_SM)
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(relative(1.4))
                .text_color(theme.muted)
                .child(text(heading.to_owned())),
        )
}

/// A raised card with 1px border, 6px radius, and 16px padding.
pub fn card(theme: &Theme, id: &str, aria_label: &str) -> Stateful<Div> {
    let selector = id.to_owned();
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Group)
        .aria_label(aria_label.to_owned())
        .flex()
        .flex_col()
        .gap(SP_3)
        .p(SP_4)
        .bg(theme.surface_raised)
        .border_1()
        .border_color(theme.border)
        .rounded(RADIUS_SM)
}

/// A 1px horizontal divider inside a card.
pub fn divider(theme: &Theme) -> Div {
    div().h(px(1.)).w_full().bg(theme.border)
}

/// A card title (17px semibold).
pub fn card_title(theme: &Theme, title: impl Into<SharedString>) -> Div {
    div()
        .text_size(FS_TITLE)
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(relative(1.3))
        .text_color(theme.on_surface)
        .child(text(title))
}

/// A button with explicit visual tier. Disabled buttons combine a recessed surface, muted border
/// and text, and non-interactivity instead of relying on opacity alone.
pub fn button_with(
    theme: &Theme,
    id: &str,
    label: &str,
    kind: ButtonKind,
    enabled: bool,
) -> Stateful<Div> {
    let selector = format!("button-{id}");
    let base = div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label.to_owned())
        .flex_none()
        .px(BUTTON_PAD_X)
        .py(BUTTON_PAD_Y)
        .border_1()
        .rounded(RADIUS_SM)
        .text_size(FS_LABEL)
        .font_weight(FontWeight::MEDIUM)
        .line_height(relative(1.2))
        .child(text(label.to_owned()));

    if !enabled {
        return base
            .bg(theme.surface)
            .border_color(theme.border)
            .text_color(theme.muted)
            .opacity(0.65);
    }

    let (hover_bg, hover_text, focus_border) = match kind {
        ButtonKind::Primary => (theme.accent_hover, theme.on_accent, theme.on_surface),
        ButtonKind::Secondary | ButtonKind::Quiet => (theme.hover, theme.on_surface, theme.accent),
        ButtonKind::Destructive => (theme.danger, theme.on_accent, theme.danger),
    };

    let styled = match kind {
        ButtonKind::Primary => base
            .bg(theme.accent)
            .border_color(theme.accent)
            .text_color(theme.on_accent),
        ButtonKind::Secondary => base
            .bg(theme.surface_raised)
            .border_color(theme.border)
            .text_color(theme.on_surface),
        ButtonKind::Quiet => base
            .bg(gpui::transparent_black())
            .border_color(gpui::transparent_black())
            .text_color(theme.muted),
        ButtonKind::Destructive => base
            .bg(theme.danger_subtle)
            .border_color(theme.danger)
            .text_color(theme.danger),
    };

    styled
        .tab_index(0)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_text))
        .focus_visible(move |s| s.border_color(focus_border))
}

/// A secondary button (framed, raised surface).
pub fn button(theme: &Theme, id: &str, label: &str, enabled: bool) -> Stateful<Div> {
    button_with(theme, id, label, ButtonKind::Secondary, enabled)
}

/// A primary button (accent fill, high-contrast text). At most one per screen.
pub fn primary_button(theme: &Theme, id: &str, label: &str, enabled: bool) -> Stateful<Div> {
    button_with(theme, id, label, ButtonKind::Primary, enabled)
}

/// A quiet button (borderless, muted text).
pub fn quiet_button(theme: &Theme, id: &str, label: &str, enabled: bool) -> Stateful<Div> {
    button_with(theme, id, label, ButtonKind::Quiet, enabled)
}

/// A destructive button (danger subtle fill, danger border and text).
pub fn destructive_button(theme: &Theme, id: &str, label: &str, enabled: bool) -> Stateful<Div> {
    button_with(theme, id, label, ButtonKind::Destructive, enabled)
}

/// A navigation tab in the fixed header: fixed medium weight (no bold shift) with accent text
/// and a 2px bottom indicator when active.
pub fn tab_button(theme: &Theme, id: &str, label: &str, active: bool) -> Stateful<Div> {
    let selector = format!("tab-{id}");
    let (hover_bg, on_surface, accent) = (theme.hover, theme.on_surface, theme.accent);
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Tab)
        .aria_label(label.to_owned())
        .aria_toggled(if active {
            Toggled::True
        } else {
            Toggled::False
        })
        .tab_index(0)
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .px(SP_3)
        .border_b_2()
        .text_size(FS_LABEL)
        .font_weight(FontWeight::MEDIUM)
        .line_height(relative(1.2))
        .cursor_pointer()
        .map(|tab| {
            if active {
                tab.text_color(accent).border_color(accent)
            } else {
                tab.text_color(theme.muted)
                    .border_color(gpui::transparent_black())
                    .hover(move |s| s.text_color(on_surface))
            }
        })
        .focus_visible(move |s| s.bg(hover_bg))
        .child(text(label.to_owned()))
}

/// A small circular status dot following `Lamp::look()` (colour + filled/ring).
pub fn status_dot(theme: &Theme, lamp: Lamp) -> Div {
    let look = lamp.look();
    let colour: Hsla = match look.tone {
        Tone::Ok => theme.ok,
        Tone::Accent => theme.accent,
        Tone::Danger => theme.danger,
        Tone::Muted => theme.muted,
    };
    div()
        .flex_none()
        .size(px(10.))
        .rounded_full()
        .border_2()
        .border_color(colour)
        .when(look.filled, |dot| dot.bg(colour))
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
        .line_height(relative(1.2))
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

/// A compact filter chip for switching list filters.
pub fn filter_chip(theme: &Theme, id: &str, label: &str, active: bool) -> Stateful<Div> {
    let selector = format!("filter-{id}");
    let (hover, focused) = (theme.hover, theme.accent);
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::RadioButton)
        .aria_label(label.to_owned())
        .aria_toggled(if active {
            Toggled::True
        } else {
            Toggled::False
        })
        .tab_index(0)
        .flex_none()
        .px(SP_3)
        .py(SP_1)
        .border_1()
        .rounded(RADIUS_SM)
        .text_size(FS_SM)
        .font_weight(FontWeight::MEDIUM)
        .line_height(relative(1.3))
        .cursor_pointer()
        .map(|chip| {
            if active {
                chip.bg(theme.accent_subtle)
                    .border_color(theme.accent)
                    .text_color(theme.on_surface)
            } else {
                chip.bg(theme.surface_raised)
                    .border_color(theme.border)
                    .text_color(theme.muted)
                    .hover(move |s| s.bg(hover).text_color(theme.on_surface))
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
            theme.on_accent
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
        .min_w(px(0.))
        .px(BUTTON_PAD_X)
        .py(BUTTON_PAD_Y)
        .border_1()
        .border_color(if focused { theme.accent } else { theme.border })
        .rounded(RADIUS_SM)
        .bg(theme.surface)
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
        .line_height(relative(1.5))
        .text_color(theme.danger)
        .child(text(message))
}

/// A row of buttons or choices, wrapping where the window is narrower than they are.
pub fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(SP_2)
}

/// A quiet line under a heading: body-sm, muted.
pub fn note(theme: &Theme, message: impl Into<SharedString>) -> Div {
    div()
        .text_size(FS_SM)
        .line_height(relative(1.5))
        .text_color(theme.muted)
        .child(text(message))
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
                .bg(theme.surface)
                .text_size(FS_SM)
                .line_height(relative(1.5))
                .text_color(theme.muted)
                .children(feed.lines.iter().map(|line| text(line.to_owned()))),
        )
}
