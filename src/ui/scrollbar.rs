//! The bar that shows where in the page the window is, when the page is taller than the window:
//! a thumb as long as the share of the page in view, as far down as the page is scrolled, which
//! is dragged to scroll the page. And which of a box and the page around it a turn of the wheel
//! scrolls.

/// The shortest a thumb is, so that it can still be taken hold of.
const SHORTEST: f32 = 24.;

/// The thumb of a page `content` high in a view `view` high, scrolled `scrolled` down from the
/// top: where it begins and how long it is, along the view. None when the page fits.
#[must_use]
pub fn thumb(view: f32, content: f32, scrolled: f32) -> Option<(f32, f32)> {
    let hidden = content - view;
    if hidden <= 0. || view <= 0. {
        return None;
    }
    let length = (view * view / content).max(SHORTEST.min(view));
    let share = (scrolled / hidden).clamp(0., 1.);
    Some((share * (view - length), length))
}

/// How far down the page is scrolled once the thumb is dragged `moved` along the view, from
/// where it was when the page was scrolled `from` down.
#[must_use]
pub fn dragged(view: f32, content: f32, from: f32, moved: f32) -> f32 {
    let Some((_, length)) = thumb(view, content, from) else {
        return 0.;
    };
    let hidden = content - view;
    // the thumb runs along what of the view it does not cover, the page along what is hidden
    let along = view - length;
    if along <= 0. {
        return from.clamp(0., hidden);
    }
    (from + moved * hidden / along).clamp(0., hidden)
}

/// Whether a box takes a turn of the wheel that has moved it to `scrolled` down, of the
/// `hidden` it can be: it does while the turn leaves it within its ends. A turn that pushed it
/// past an end, where it stood already, is the page's around it.
#[must_use]
pub fn takes_wheel(scrolled: f32, hidden: f32) -> bool {
    // within half a pixel of an end is at it, as where a box stands is rounded
    (-0.5..=hidden + 0.5).contains(&scrolled) && hidden > 0.
}

/// Whether a box scrolled `scrolled` down, of the `hidden` it can be, is at its end: within a
/// pixel of it, or with nothing hidden.
#[must_use]
pub fn at_end(scrolled: f32, hidden: f32) -> bool {
    hidden <= 0. || scrolled >= hidden - 1.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_at_its_end_within_a_pixel_of_it_or_with_nothing_hidden() {
        assert!(at_end(0., 0.) && at_end(-20., 0.));
        assert!(at_end(300., 300.) && at_end(299.2, 300.) && at_end(320., 300.));
        assert!(!at_end(298.8, 300.) && !at_end(0., 300.));
    }

    #[test]
    fn a_box_takes_the_wheel_while_it_moves_within_its_ends() {
        assert!(
            !takes_wheel(20., 0.) && !takes_wheel(-20., 0.),
            "nothing hidden"
        );
        assert!(!takes_wheel(-21., 300.), "pushed up past its top");
        assert!(!takes_wheel(321., 300.), "pushed down past its end");
        for scrolled in [0., 150., 300., -0.4, 300.4] {
            assert!(takes_wheel(scrolled, 300.), "moved to {scrolled}");
        }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_page_that_fits_has_no_thumb() {
        assert_eq!(thumb(400., 400., 0.), None);
        assert_eq!(thumb(400., 300., 0.), None);
    }

    #[test]
    fn the_thumb_is_as_long_as_the_share_in_view_and_as_far_down_as_the_page() {
        let (top, length) = thumb(400., 800., 0.).unwrap();
        assert!(near(top, 0.) && near(length, 200.), "{top} {length}");
        let (top, length) = thumb(400., 800., 400.).unwrap();
        assert!(near(top + length, 400.), "at the bottom: {top} {length}");
        let (top, _) = thumb(400., 800., 200.).unwrap();
        assert!(near(top, 100.), "halfway: {top}");
    }

    #[test]
    fn a_thumb_of_a_very_long_page_can_still_be_taken_hold_of() {
        let (top, length) = thumb(400., 100_000., 99_600.).unwrap();
        assert!(near(length, SHORTEST), "{length}");
        assert!(near(top + length, 400.), "{top}");
    }

    #[test]
    fn a_page_scrolled_past_its_ends_keeps_the_thumb_in_the_view() {
        let (top, _) = thumb(400., 800., -50.).unwrap();
        assert!(near(top, 0.));
        let (top, length) = thumb(400., 800., 900.).unwrap();
        assert!(near(top + length, 400.));
    }

    #[test]
    fn dragging_the_thumb_scrolls_the_page_as_much_more_as_it_is_longer() {
        assert!(near(dragged(400., 800., 0., 100.), 200.));
        assert!(near(dragged(400., 800., 200., -100.), 0.));
        assert!(
            near(dragged(400., 800., 0., 1_000.), 400.),
            "to the bottom alone"
        );
        assert!(
            near(dragged(400., 800., 100., -1_000.), 0.),
            "to the top alone"
        );
        assert!(
            near(dragged(400., 400., 0., 50.), 0.),
            "a page that fits stays"
        );
    }
}
