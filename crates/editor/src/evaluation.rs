//! Builds the ship as the game would, to see what comes out and whether it works. That can take a second,
//! so it is done in parts, one in each frame. Browsers have no threads that could do it.

use sim::{Building, Floorplan, Layout};

/// After a change it waits for this many seconds, because often there is another one right after it.
const DELAY: f64 = 0.25;

/// The result of the floorplan and the seed that were asked for last.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Current,
    /// Or it will start by itself in a moment.
    Running,
    /// Something changed since the last time, or there was none.
    Outdated,
}

pub struct Evaluation {
    pub seed: u64,
    /// What it was asked for last, and since when.
    target: (Floorplan, u64),
    since: f64,
    running: Option<Building>,
    /// How often it has tried so far.
    tries: u32,
    /// Has it finished for `target`, and with which problem?
    done: Option<Option<String>>,
    /// The last ship that worked. It can be older.
    ship: Option<Layout>,
}

impl Default for Evaluation {
    fn default() -> Self {
        Self {
            // Like the game without `--ship-seed`.
            seed: 1,
            target: Default::default(),
            since: f64::NEG_INFINITY,
            running: None,
            tries: 0,
            done: None,
            ship: None,
        }
    }
}

impl Evaluation {
    /// Has to be called in each frame. `busy` is while someone drags something, which should stay smooth.
    pub fn update(&mut self, plan: &Floorplan, automatic: bool, busy: bool, now: f64) {
        if self.target.0 != *plan || self.target.1 != self.seed {
            self.target = (plan.clone(), self.seed);
            self.since = now;
            self.running = None;
            self.done = None;
        }
        // The first one has nothing to wait for.
        let waited = now - self.since >= DELAY || self.ship.is_none();
        if automatic && waited && self.state(false) == State::Outdated {
            self.start();
        }
        if busy {
            return;
        }
        let Some(result) = self.running.as_mut().map(Building::advance) else { return };
        self.tries += 1;
        if let Some(result) = result {
            self.running = None;
            self.done = Some(match result {
                Ok(ship) => {
                    self.ship = Some(ship);
                    None
                }
                Err(problem) => Some(problem),
            });
        }
    }

    pub fn start(&mut self) {
        self.running = Some(self.target.0.start_building(self.target.1));
        self.tries = 0;
        self.done = None;
    }

    pub fn state(&self, automatic: bool) -> State {
        match (&self.done, &self.running) {
            (Some(_), _) => State::Current,
            (None, None) if !automatic => State::Outdated,
            _ => State::Running,
        }
    }

    /// Why the game can't build it, if it was tried since the last change.
    pub fn problem(&self) -> Option<&str> {
        self.done.as_ref()?.as_deref()
    }

    pub fn ship(&self) -> Option<&Layout> {
        self.ship.as_ref()
    }

    /// Is it taking so long that the old ship should not look like the result any more?
    pub fn is_slow(&self) -> bool {
        self.running.is_some() && self.tries > 3
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::tests::small_ship;

    #[test]
    fn it_evaluates_by_itself_or_only_when_asked() {
        let plan = small_ship();
        let mut evaluation = Evaluation::default();
        let run = |evaluation: &mut Evaluation, plan: &Floorplan, automatic, now| {
            (0..40).for_each(|_| evaluation.update(plan, automatic, false, now));
            evaluation.state(automatic)
        };
        assert_eq!(run(&mut evaluation, &plan, true, 0.0), State::Current);
        assert_eq!(evaluation.ship(), plan.build(1).ok().as_ref());

        // Without a door, one of the rooms can't be reached.
        let mut broken = plan.clone();
        broken.decks[0].openings.remove(1);
        assert_eq!(run(&mut evaluation, &broken, true, 1.0), State::Running, "it waits a moment");
        assert_eq!(run(&mut evaluation, &broken, true, 1.3), State::Current);
        assert!(evaluation.problem().unwrap().contains("reached"));
        assert!(evaluation.ship().is_some(), "the last one that worked");

        assert_eq!(run(&mut evaluation, &plan, false, 9.0), State::Outdated);
        assert_eq!(evaluation.problem(), None);
        evaluation.start();
        assert_eq!(run(&mut evaluation, &plan, false, 9.0), State::Current);
        assert_eq!(evaluation.problem(), None);
        // Another seed is another ship.
        evaluation.seed = 5;
        assert_eq!(run(&mut evaluation, &plan, false, 9.0), State::Outdated);
        evaluation.start();
        run(&mut evaluation, &plan, false, 9.0);
        assert_eq!(evaluation.ship(), plan.build(5).ok().as_ref());
    }

    #[test]
    fn nothing_is_built_while_dragging() {
        let mut evaluation = Evaluation::default();
        (0..40).for_each(|_| evaluation.update(&small_ship(), true, true, 0.0));
        assert_eq!((evaluation.state(true), evaluation.ship()), (State::Running, None));
    }
}
