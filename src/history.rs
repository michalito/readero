//! Back and Forward: the places a reader left on purpose.

/// More steps than anyone goes back, and still nothing to hold in memory.
const LIMIT: usize = 100;

/// A step can still fail after it was taken, when it leads to a file that is
/// gone. Take it on a clone, and keep the clone once the place is shown.
#[derive(Clone, Debug)]
pub struct History<T> {
    back: Vec<T>,
    forward: Vec<T>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            back: Vec::new(),
            forward: Vec::new(),
        }
    }
}

impl<T: PartialEq> History<T> {
    /// The reader jumps away from here. What was ahead is not reached any more.
    pub fn leave(&mut self, here: T) {
        self.forward.clear();
        if self.back.last() != Some(&here) {
            push(&mut self.back, here);
        }
    }

    /// Goes back, or forward again, and keeps the place it left on the other
    /// side. Without a place to go to, nothing changes.
    pub fn step(&mut self, forward: bool, here: Option<T>) -> Option<T> {
        let (ahead, behind) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        let place = ahead.pop()?;
        if let Some(here) = here {
            push(behind, here);
        }
        Some(place)
    }

    pub fn can_step(&self, forward: bool) -> bool {
        self.steps(forward) > 0
    }

    pub fn steps(&self, forward: bool) -> usize {
        if forward {
            self.forward.len()
        } else {
            self.back.len()
        }
    }
}

fn push<T>(places: &mut Vec<T>, place: T) {
    if places.len() == LIMIT {
        places.remove(0);
    }
    places.push(place);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_back_and_forward_returns_to_every_place() {
        let mut history = History::default();
        history.leave("a");
        history.leave("b");
        assert_eq!(history.step(false, Some("c")), Some("b"));
        assert_eq!(history.step(false, Some("b")), Some("a"));
        assert!(!history.can_step(false));
        assert_eq!(history.step(true, Some("a")), Some("b"));
        assert_eq!(history.step(true, Some("b")), Some("c"));
        assert!(!history.can_step(true));
    }

    #[test]
    fn a_jump_gives_up_what_was_ahead() {
        let mut history = History::default();
        history.leave("a");
        history.step(false, Some("b"));
        assert!(history.can_step(true));
        history.leave("a");
        assert!(!history.can_step(true) && history.can_step(false));
    }

    #[test]
    fn leaving_the_same_place_twice_is_one_step() {
        let mut history = History::default();
        history.leave("a");
        history.leave("a");
        assert_eq!(history.steps(false), 1);
    }

    #[test]
    fn a_step_with_nowhere_to_go_changes_nothing() {
        let mut history = History::default();
        history.leave("a");
        assert_eq!(history.step(true, Some("b")), None);
        assert_eq!((history.steps(false), history.steps(true)), (1, 0));
        // A reader without a position has no place to come back to.
        assert_eq!(history.step(false, None), Some("a"));
        assert_eq!((history.steps(false), history.steps(true)), (0, 0));
    }

    #[test]
    fn both_directions_stay_within_the_limit() {
        let mut history = History::default();
        for place in 0..LIMIT + 5 {
            history.leave(place);
        }
        assert_eq!(history.steps(false), LIMIT);
        assert_eq!(history.step(false, Some(LIMIT + 5)), Some(LIMIT + 4));
        for _ in 0..LIMIT {
            history.step(false, Some(0));
        }
        assert_eq!(history.steps(true), LIMIT);
        while history.step(true, Some(1)).is_some() {}
        assert_eq!(history.steps(false), LIMIT);
    }
}
