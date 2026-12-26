//! A finger on the wave: a tap seeks where it lifts, a drag along the wave
//! shows each moment on its way and seeks where it lifts. A finger that
//! scrolls the page (the browser takes it back) seeks nothing.

/// A finger moved this far along the wave drags it.
const DRAG_PX: f64 = 6.0;

/// The wave's finger; places are px from the page's left edge.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Scrub {
    /// The pointer down on the wave, and where it came down.
    down: Option<(i32, f64)>,
    dragged: bool,
}

impl Scrub {
    /// A pointer came down at `x`. A second one is not heard.
    pub fn down(&mut self, id: i32, x: f64) {
        if self.down.is_none() {
            *self = Self {
                down: Some((id, x)),
                dragged: false,
            };
        }
    }

    /// The pointer went to `x`: the moment there to show, once it drags.
    pub fn moved(&mut self, id: i32, x: f64) -> Option<f64> {
        let (held, from) = self.down?;
        if held != id {
            return None;
        }
        self.dragged = self.dragged || (x - from).abs() >= DRAG_PX;
        self.dragged.then_some(x)
    }

    /// The pointer lifted at `x`: the place to seek.
    pub fn up(&mut self, id: i32, x: f64) -> Option<f64> {
        self.end(id).then_some(x)
    }

    /// The browser took the pointer: whether it was this one, so nothing is
    /// shown for it any more.
    pub fn end(&mut self, id: i32) -> bool {
        let mine = self.down.is_some_and(|(held, _)| held == id);
        if mine {
            self.down = None;
        }
        mine
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_seeks_where_it_lifts() {
        let mut scrub = Scrub::default();
        scrub.down(1, 100.0);
        assert_eq!(scrub.moved(1, 105.9), None);
        assert_eq!(scrub.up(1, 104.0), Some(104.0));
        assert_eq!(scrub.up(1, 104.0), None);
        assert_eq!(scrub.moved(1, 200.0), None);
    }

    #[test]
    fn a_drag_shows_its_way_both_ways_and_stays_one() {
        let mut scrub = Scrub::default();
        scrub.down(1, 100.0);
        assert_eq!(scrub.moved(1, 94.0), Some(94.0));
        assert_eq!(scrub.moved(1, 100.0), Some(100.0));
        assert_eq!(scrub.up(1, 101.0), Some(101.0));
        // The next touch is a tap again.
        scrub.down(1, 100.0);
        assert_eq!(scrub.moved(1, 101.0), None);
    }

    #[test]
    fn a_second_finger_is_not_heard() {
        let mut scrub = Scrub::default();
        scrub.down(1, 100.0);
        scrub.down(2, 300.0);
        assert_eq!(scrub.moved(2, 400.0), None);
        assert_eq!(scrub.up(2, 400.0), None);
        assert_eq!(scrub.moved(1, 106.0), Some(106.0));
    }

    #[test]
    fn a_finger_that_scrolls_the_page_seeks_nothing() {
        let mut scrub = Scrub::default();
        scrub.down(1, 100.0);
        assert!(!scrub.end(2));
        assert!(scrub.end(1));
        assert_eq!(scrub.up(1, 100.0), None);
        assert!(!scrub.end(1));
    }
}
