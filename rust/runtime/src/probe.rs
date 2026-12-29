#[cfg(feature = "probe")]
mod counting {
    use crate::model::ExprId;
    use std::{cell::RefCell, time::Instant};

    #[derive(Clone, Copy, Debug, Default)]
    pub struct Count {
        pub calls: u64,
        pub evaluations: u64,
        pub own_nanos: u64,
        pub total_nanos: u64,
        active: u32,
    }

    #[derive(Debug, Default)]
    pub struct Counts {
        pub expressions: Vec<Count>,
        pub evaluations: u64,
        pub nanos: u64,
    }

    struct Frame {
        expression: usize,
        start: Instant,
        inner: u64,
    }

    #[derive(Default)]
    struct State {
        counts: Counts,
        frames: Vec<Frame>,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    pub struct Probe(Option<State>);

    pub(crate) fn active() -> bool {
        STATE.with_borrow(Option::is_some)
    }

    impl Probe {
        pub fn start() -> Self {
            STATE.with_borrow_mut(|state| Self(state.replace(State::default())))
        }

        pub fn take(&self) -> Counts {
            STATE.with_borrow_mut(|state| state.as_mut().map(|s| std::mem::take(&mut s.counts)).unwrap_or_default())
        }
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            STATE.with_borrow_mut(|state| *state = self.0.take());
        }
    }

    pub(crate) struct Span(bool);

    fn enter(expr: ExprId, calls: u64, evaluations: u64) -> Span {
        STATE.with_borrow_mut(|state| {
            let Some(state) = state else { return Span(false) };
            let expression = expr.0 as usize;
            if state.counts.expressions.len() <= expression {
                state.counts.expressions.resize(expression + 1, Count::default());
            }
            let count = &mut state.counts.expressions[expression];
            count.calls += calls;
            count.evaluations += evaluations;
            count.active += 1;
            state.counts.evaluations += evaluations;
            state.frames.push(Frame { expression, start: Instant::now(), inner: 0 });
            Span(true)
        })
    }

    pub(crate) fn evaluation(expr: ExprId) -> Span {
        enter(expr, 1, 1)
    }

    pub(crate) fn call(expr: ExprId) -> Span {
        enter(expr, 1, 0)
    }

    pub(crate) fn resumed(expr: ExprId) -> Span {
        enter(expr, 0, 0)
    }

    impl Drop for Span {
        fn drop(&mut self) {
            if !self.0 {
                return;
            }
            STATE.with_borrow_mut(|state| {
                let Some(state) = state else { return };
                let Some(frame) = state.frames.pop() else { return };
                let spent = frame.start.elapsed().as_nanos() as u64;
                match state.frames.last_mut() {
                    Some(outer) => outer.inner += spent,
                    None => state.counts.nanos += spent,
                }
                let Some(count) = state.counts.expressions.get_mut(frame.expression) else { return };
                count.own_nanos += spent.saturating_sub(frame.inner);
                count.active = count.active.saturating_sub(1);
                if count.active == 0 {
                    count.total_nanos += spent;
                }
            });
        }
    }

    #[derive(Default)]
    pub(crate) struct Tail(Option<Span>);

    impl Tail {
        pub(crate) fn call(&mut self, expr: ExprId) {
            self.0 = None;
            self.0 = Some(call(expr));
        }
    }
}

#[cfg(not(feature = "probe"))]
mod counting {
    use crate::model::ExprId;

    pub(crate) struct Span;

    pub(crate) fn active() -> bool { false }

    #[inline(always)]
    pub(crate) fn evaluation(_: ExprId) -> Span {
        Span
    }

    #[inline(always)]
    pub(crate) fn call(_: ExprId) -> Span {
        Span
    }

    #[inline(always)]
    pub(crate) fn resumed(_: ExprId) -> Span {
        Span
    }

    #[derive(Default)]
    pub(crate) struct Tail;

    impl Tail {
        #[inline(always)]
        pub(crate) fn call(&mut self, _: ExprId) {}
    }
}

pub(crate) use counting::{Tail, active, call, evaluation, resumed};
#[cfg(feature = "probe")]
pub use counting::{Count, Counts, Probe};
