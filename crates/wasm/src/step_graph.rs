// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::future::{Future, poll_fn};
use std::rc::Rc;
use std::task::{Poll, Waker};

use futures_util::future::{LocalBoxFuture, try_join_all};

pub(crate) struct StepGraph<'g, N, E> {
    steps: Vec<LocalBoxFuture<'g, Result<(), E>>>,
    watch: Rc<WaitWatch<'g, N>>,
}

/// Called with a step and the step it waits for when the wait starts, and with `None` when a
/// wait that it was called for ends.
type WaitWatch<'g, N> = dyn Fn(&N, Option<&N>) + 'g;

pub(crate) struct StepResult<N, T> {
    slot: Rc<ResultSlot<T>>,
    step: Rc<WaitingStep<N>>,
}

pub(crate) struct ResultsToFill<K, T>(BTreeMap<K, Rc<ResultSlot<T>>>);

struct ResultSlot<T> {
    value: OnceCell<T>,
    waiting: RefCell<Vec<Waker>>,
}

struct WaitingStep<N> {
    name: N,
    awaited: RefCell<Option<Wait<N>>>,
}

struct Wait<N> {
    step: Rc<WaitingStep<N>>,
    watched: bool,
}

pub(crate) struct Needs<'g, N> {
    step: Rc<WaitingStep<N>>,
    watch: Rc<WaitWatch<'g, N>>,
}

impl<'g, N: PartialEq + 'g, E: 'g> StepGraph<'g, N, E> {
    pub(crate) fn new(watch: impl Fn(&N, Option<&N>) + 'g) -> Self {
        Self {
            steps: Vec::new(),
            watch: Rc::new(watch),
        }
    }

    pub(crate) fn add<T: 'g, W: Future<Output = Result<T, E>> + 'g>(
        &mut self,
        name: N,
        work: impl FnOnce(Needs<'g, N>) -> W,
    ) -> StepResult<N, T> {
        let needs = self.needs_of_step(name);
        let result = StepResult::empty(&needs.step);
        let work = work(needs);
        let filled = result.clone();
        self.steps.push(Box::pin(async move {
            filled.slot.fill(work.await?);
            Ok(())
        }));
        result
    }

    pub(crate) fn add_each<K: Ord + Clone + 'g, T: 'g, W: Future<Output = Result<(), E>> + 'g>(
        &mut self,
        name: N,
        keys: impl IntoIterator<Item = K>,
        work: impl FnOnce(Needs<'g, N>, ResultsToFill<K, T>) -> W,
    ) -> BTreeMap<K, StepResult<N, T>> {
        let needs = self.needs_of_step(name);
        let results: BTreeMap<K, StepResult<N, T>> = keys
            .into_iter()
            .map(|key| (key, StepResult::empty(&needs.step)))
            .collect();
        let slots = results
            .iter()
            .map(|(key, result)| (key.clone(), Rc::clone(&result.slot)))
            .collect();
        let work = work(needs, ResultsToFill(slots));
        let filled = results.clone();
        self.steps.push(Box::pin(async move {
            work.await?;
            assert!(
                filled.values().all(StepResult::exists),
                "the work of a step fills every result that it was added for"
            );
            Ok(())
        }));
        results
    }

    pub(crate) async fn run(self) -> Result<(), E> {
        let _every_step_ended: Vec<()> = try_join_all(self.steps).await?;
        Ok(())
    }

    fn needs_of_step(&self, name: N) -> Needs<'g, N> {
        Needs {
            step: Rc::new(WaitingStep {
                name,
                awaited: RefCell::default(),
            }),
            watch: Rc::clone(&self.watch),
        }
    }
}

impl<N, T> StepResult<N, T> {
    fn empty(step: &Rc<WaitingStep<N>>) -> Self {
        Self {
            slot: Rc::new(ResultSlot {
                value: OnceCell::new(),
                waiting: RefCell::default(),
            }),
            step: Rc::clone(step),
        }
    }

    pub(crate) fn exists(&self) -> bool {
        self.slot.value.get().is_some()
    }
}

impl<N, T> Clone for StepResult<N, T> {
    fn clone(&self) -> Self {
        Self {
            slot: Rc::clone(&self.slot),
            step: Rc::clone(&self.step),
        }
    }
}

impl<K: Ord, T> ResultsToFill<K, T> {
    pub(crate) fn fill(&self, key: &K, value: T) {
        self.0[key].fill(value);
    }
}

impl<T> ResultSlot<T> {
    fn fill(&self, value: T) {
        assert!(
            self.value.set(value).is_ok(),
            "only the work of a step fills its result"
        );
        for waker in self.waiting.take() {
            waker.wake();
        }
    }

    fn wake_later(&self, waker: &Waker) {
        let mut waiting = self.waiting.borrow_mut();
        if !waiting.iter().any(|known| known.will_wake(waker)) {
            waiting.push(waker.clone());
        }
    }
}

impl<N: PartialEq> WaitingStep<N> {
    fn first_awaited_not_called(step: &Rc<Self>, name: &N) -> Option<Rc<Self>> {
        let mut step = Rc::clone(step);
        while step.name == *name {
            let awaited = Rc::clone(&step.awaited.borrow().as_ref()?.step);
            step = awaited;
        }
        Some(step)
    }
}

impl<N: PartialEq> Needs<'_, N> {
    pub(crate) async fn of<'r, T>(&self, result: &'r StepResult<N, T>) -> &'r T {
        let slot = &result.slot;
        let value = poll_fn(|context| {
            if let Some(value) = slot.value.get() {
                return Poll::Ready(value);
            }
            slot.wake_later(context.waker());
            self.start_waiting_for(&result.step);
            Poll::Pending
        })
        .await;
        if self.step.awaited.take().is_some_and(|wait| wait.watched) {
            (self.watch)(&self.step.name, None);
        }
        value
    }

    pub(crate) async fn wait_for<T>(&self, result: &StepResult<N, T>) {
        let _ended_with: &T = self.of(result).await;
    }

    fn start_waiting_for(&self, awaited: &Rc<WaitingStep<N>>) {
        let name = &self.step.name;
        let earlier = self.step.awaited.take();
        let watched = earlier.map_or_else(
            || {
                let other = WaitingStep::first_awaited_not_called(awaited, name);
                if let Some(other) = &other {
                    (self.watch)(name, Some(&other.name));
                }
                other.is_some()
            },
            |wait| wait.watched,
        );
        *self.step.awaited.borrow_mut() = Some(Wait {
            step: Rc::clone(awaited),
            watched,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::pin::pin;
    use std::task::Context;

    use super::*;

    #[derive(Clone, Default)]
    struct Condition(Rc<Cell<bool>>);

    impl Condition {
        async fn met(&self) {
            poll_fn(|_| {
                if self.0.get() {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            })
            .await;
        }
    }

    fn run_to_end<E>(
        run: impl Future<Output = Result<(), E>>,
        condition: &Condition,
    ) -> Result<(), E> {
        let mut run = pin!(run);
        let mut context = Context::from_waker(Waker::noop());
        if let Poll::Ready(ended) = run.as_mut().poll(&mut context) {
            return ended;
        }
        condition.0.set(true);
        let Poll::Ready(ended) = run.as_mut().poll(&mut context) else {
            panic!("the steps still wait after their condition was met");
        };
        ended
    }

    type Log = Rc<RefCell<Vec<&'static str>>>;

    fn note(log: &Log, event: &'static str) {
        log.borrow_mut().push(event);
    }

    fn graph_ignoring_waits<'g, E: 'g>() -> StepGraph<'g, &'static str, E> {
        StepGraph::new(|_, _| {})
    }

    #[test]
    fn a_step_that_needs_nothing_runs_while_another_step_waits() {
        let log = Log::default();
        let condition = Condition::default();
        let mut graph = graph_ignoring_waits::<()>();
        let downloaded = graph.add("download", |_| {
            let (log, condition) = (Rc::clone(&log), condition.clone());
            async move {
                condition.met().await;
                note(&log, "downloaded");
                Ok(4)
            }
        });
        let _unpacked = graph.add("unpack", |_| {
            let log = Rc::clone(&log);
            async move {
                note(&log, "unpacked");
                Ok(())
            }
        });
        let _built = graph.add("build", |needs| {
            let log = Rc::clone(&log);
            async move {
                let files = *needs.of(&downloaded).await;
                note(&log, "built");
                Ok(files)
            }
        });

        assert_eq!(run_to_end(graph.run(), &condition), Ok(()));
        assert_eq!(*log.borrow(), ["unpacked", "downloaded", "built"]);
    }

    #[test]
    fn a_step_gets_the_result_it_needs() {
        let built = Rc::new(Cell::new(0));
        let mut graph = graph_ignoring_waits::<()>();
        let downloaded = graph.add("download", |_| async { Ok(4) });
        let _built = graph.add("build", |needs| {
            let built = Rc::clone(&built);
            async move {
                built.set(*needs.of(&downloaded).await + 1);
                Ok(())
            }
        });

        assert_eq!(run_to_end(graph.run(), &Condition::default()), Ok(()));
        assert_eq!(built.get(), 5);
    }

    #[test]
    fn a_step_goes_on_with_one_result_of_a_step_that_fills_several() {
        let log = Log::default();
        let condition = Condition::default();
        let mut graph = graph_ignoring_waits::<()>();
        let picked = graph.add_each("pick", ["logical", "firmware"], |_, results| {
            let (log, condition) = (Rc::clone(&log), condition.clone());
            async move {
                results.fill(&"logical", ());
                condition.met().await;
                note(&log, "firmware picked");
                results.fill(&"firmware", ());
                Ok(())
            }
        });
        for (archive, opened) in [
            ("logical", "logical opened"),
            ("firmware", "firmware opened"),
        ] {
            let parts = picked[archive].clone();
            let _opened = graph.add(archive, |needs| {
                let log = Rc::clone(&log);
                async move {
                    needs.wait_for(&parts).await;
                    note(&log, opened);
                    Ok(())
                }
            });
        }

        assert_eq!(run_to_end(graph.run(), &condition), Ok(()));
        assert_eq!(
            *log.borrow(),
            ["logical opened", "firmware picked", "firmware opened"]
        );
    }

    #[test]
    fn the_run_ends_with_the_failure_of_a_step_and_the_steps_that_need_it_never_go_on() {
        let log = Log::default();
        let mut graph = graph_ignoring_waits::<&str>();
        let checked = graph.add("check", |_| async { Err::<(), _>("not the firmware") });
        let _read = graph.add("read", |needs| {
            let log = Rc::clone(&log);
            async move {
                needs.wait_for(&checked).await;
                note(&log, "read");
                Ok(())
            }
        });

        assert_eq!(
            run_to_end(graph.run(), &Condition::default()),
            Err("not the firmware")
        );
        assert!(log.borrow().is_empty());
    }

    type Waits = Rc<RefCell<Vec<(&'static str, Option<&'static str>)>>>;

    fn graph_noting_waits<'g>(waits: &Waits) -> StepGraph<'g, &'static str, ()> {
        let waits = Rc::clone(waits);
        StepGraph::new(move |step, awaited| waits.borrow_mut().push((*step, awaited.copied())))
    }

    #[test]
    fn a_step_that_waits_for_a_step_of_another_name_is_watched() {
        let waits = Waits::default();
        let condition = Condition::default();
        let mut graph = graph_noting_waits(&waits);
        let opened = graph.add("firmware", |_| {
            let condition = condition.clone();
            async move {
                condition.met().await;
                Ok(())
            }
        });
        let _read = graph.add("vendor", |needs| async move {
            needs.wait_for(&opened).await;
            Ok(())
        });

        assert_eq!(run_to_end(graph.run(), &condition), Ok(()));
        assert_eq!(
            *waits.borrow(),
            [("vendor", Some("firmware")), ("vendor", None)]
        );
    }

    #[test]
    fn a_step_that_waits_for_a_running_step_of_its_own_name_is_not_watched() {
        let waits = Waits::default();
        let condition = Condition::default();
        let mut graph = graph_noting_waits(&waits);
        let fetched = graph.add("vendor", |_| {
            let condition = condition.clone();
            async move {
                condition.met().await;
                Ok(())
            }
        });
        let _built = graph.add("vendor", |needs| async move {
            needs.wait_for(&fetched).await;
            Ok(())
        });

        assert_eq!(run_to_end(graph.run(), &condition), Ok(()));
        assert!(waits.borrow().is_empty());
    }

    #[test]
    fn a_step_that_waits_for_a_waiting_step_of_its_own_name_waits_for_what_that_step_waits_for() {
        let waits = Waits::default();
        let condition = Condition::default();
        let mut graph = graph_noting_waits(&waits);
        let opened = graph.add("firmware", |_| {
            let condition = condition.clone();
            async move {
                condition.met().await;
                Ok(())
            }
        });
        let read = graph.add("vendor", |needs| async move {
            needs.wait_for(&opened).await;
            Ok(())
        });
        let _built = graph.add("vendor", |needs| async move {
            needs.wait_for(&read).await;
            Ok(())
        });

        assert_eq!(run_to_end(graph.run(), &condition), Ok(()));
        assert_eq!(
            *waits.borrow(),
            [
                ("vendor", Some("firmware")),
                ("vendor", Some("firmware")),
                ("vendor", None),
                ("vendor", None)
            ]
        );
    }
}
