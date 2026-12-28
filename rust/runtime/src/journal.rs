use crate::{
    model::{SlotId, Value},
    values::Values,
};

#[derive(Clone, Copy)]
pub enum Moment<'a> {
    State { slot: SlotId, value: Value, previous: Value },
    Handled { name: &'a str, arguments: &'a [Value] },
    Emitted { name: &'a str, arguments: &'a [Value] },
    Asked { name: &'a str, arguments: &'a [Value], value: Value, nanos: u64 },
    Called { name: &'a str, arguments: &'a [Value] },
    Subscribed { slot: SlotId, name: &'a str, arguments: &'a [Value] },
    Delivered { slot: SlotId, value: Value },
}

/// Watches the actions a page performs: its handlers and the actions of the elements that were activated.
#[cfg(feature = "probe")]
pub trait Trace {
    fn performed(&self, values: Values<'_>, action: u32, element: Value, arguments: &[Value]);
    fn delivered(&self, values: Values<'_>, slot: u32, value: Value);
}

#[cfg(feature = "probe")]
mod tracing {
    use super::{Trace, Value, Values};
    use std::{cell::RefCell, rc::Rc};

    thread_local! {
        static TRACE: RefCell<Option<Rc<dyn Trace>>> = const { RefCell::new(None) };
    }

    pub struct Tracing(());

    impl Tracing {
        pub fn start(trace: Rc<dyn Trace>) -> Self {
            TRACE.set(Some(trace));
            Self(())
        }
    }

    impl Drop for Tracing {
        fn drop(&mut self) {
            TRACE.set(None);
        }
    }

    pub(crate) fn watching() -> bool {
        TRACE.with_borrow(Option::is_some)
    }

    pub(crate) fn delivered(values: Values<'_>, slot: u32, value: Value) {
        if let Some(trace) = TRACE.with_borrow(Clone::clone) {
            trace.delivered(values, slot, value)
        }
    }

    pub(crate) fn performed(values: Values<'_>, action: u32, element: Value, arguments: &[Value]) {
        if let Some(trace) = TRACE.with_borrow(Clone::clone) {
            trace.performed(values, action, element, arguments)
        }
    }
}
#[cfg(not(feature = "probe"))]
mod tracing {
    use super::{Value, Values};

    #[inline(always)]
    pub(crate) fn performed(_: Values<'_>, _: u32, _: Value, _: &[Value]) {}

    #[inline(always)]
    pub(crate) fn watching() -> bool {
        false
    }

    #[inline(always)]
    pub(crate) fn delivered(_: Values<'_>, _: u32, _: Value) {}
}
#[cfg(feature = "probe")]
pub use tracing::Tracing;
pub(crate) use tracing::{delivered, performed, watching};

#[cfg(feature = "probe")]
mod recording {
    use super::{Moment, Value, Values};
    use crate::values::{Arena, Result};
    use std::{cell::RefCell, rc::Rc, time::Instant};

    pub trait Journal {
        fn record(&self, values: Values<'_>, slots: &[Value], moment: Moment<'_>);
        fn count(&self) -> usize;
        fn keep(&self, count: usize);
    }

    thread_local! {
        static JOURNAL: RefCell<Option<Rc<dyn Journal>>> = const { RefCell::new(None) };
    }

    pub struct Recording(());

    impl Recording {
        pub fn start(journal: Rc<dyn Journal>) -> Self {
            JOURNAL.set(Some(journal));
            Self(())
        }
    }

    pub fn runs<T>(values: Values<'_>, value: Value, read: impl FnOnce(Values<'_>, Value) -> T) -> Result<T> {
        let mut arena = Arena::default();
        let mut list = values.transfer(value, &mut arena, 0)?;
        if let Value::Spans(id) = list {
            list = crate::builtins::spans::rich::as_list(values.constants, &mut arena, id)?;
        }
        Ok(read(Values { constants: values.constants, arena: &arena }, list))
    }

    impl Drop for Recording {
        fn drop(&mut self) {
            JOURNAL.set(None);
        }
    }

    pub(crate) fn active() -> bool {
        JOURNAL.with_borrow(Option::is_some)
    }

    pub(crate) fn started() -> Option<Instant> {
        active().then(Instant::now)
    }

    pub(crate) fn record(values: Values<'_>, slots: &[Value], moment: Moment<'_>) {
        if let Some(journal) = JOURNAL.with_borrow(Clone::clone) {
            journal.record(values, slots, moment)
        }
    }

    pub(crate) fn count() -> usize {
        JOURNAL.with_borrow(|journal| journal.as_ref().map_or(0, |journal| journal.count()))
    }

    pub(crate) fn keep(count: usize) {
        if let Some(journal) = JOURNAL.with_borrow(Clone::clone) {
            journal.keep(count)
        }
    }
}

#[cfg(not(feature = "probe"))]
mod recording {
    use super::{Moment, Value, Values};
    use std::time::Instant;

    #[inline(always)]
    pub(crate) fn active() -> bool {
        false
    }

    #[inline(always)]
    pub(crate) fn started() -> Option<Instant> {
        None
    }

    #[inline(always)]
    pub(crate) fn record(_: Values<'_>, _: &[Value], _: Moment<'_>) {}

    #[inline(always)]
    pub(crate) fn count() -> usize {
        0
    }

    #[inline(always)]
    pub(crate) fn keep(_: usize) {}
}

#[cfg(feature = "probe")]
pub use recording::{Journal, Recording, runs};
pub(crate) use recording::{active, count, keep, record, started};
