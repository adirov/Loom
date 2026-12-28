use super::*;
use crate::document::{Continuation, HostCall};
use std::collections::BTreeMap;

#[derive(Clone)]
struct Await {
    site: Continuation,
    deadline: f64,
    #[cfg(feature = "probe")]
    clock_order: u64,
    captured: Vec<Value>,
    replies: Vec<Option<Value>>,
    group: bool,
    race: bool,
    exclusive: Option<Exclusive>,
}

#[derive(Clone, Default)]
pub(super) struct Pending {
    pub now: f64,
    sequence: u64,
    #[cfg(feature = "probe")]
    clock_order: u64,
    rate: Option<(f64, f64)>,
    default_timeout: Option<f64>,
    calls: BTreeMap<u64, Await>,
}

impl Await {
    fn order(&self) -> u64 {
        #[cfg(feature = "probe")]
        return self.clock_order;
        #[cfg(not(feature = "probe"))]
        0
    }
}

pub(super) struct ClockDelivery {
    id: u64,
    pub(super) time: f64,
    pub(super) order: u64,
    timer: bool,
}

impl FrameState {
    pub(super) fn next_clock_delivery(&self) -> Option<ClockDelivery> {
        self.pending
            .next()
            .map(|(id, time, order)| ClockDelivery {
                id,
                time,
                order,
                timer: false,
            })
            .into_iter()
            .chain(self.timers.next().map(|(id, time, order)| ClockDelivery {
                id,
                time,
                order,
                timer: true,
            }))
            .min_by(|a, b| a.time.total_cmp(&b.time).then(a.order.cmp(&b.order)))
    }
}

impl Session<'_> {
    pub fn pending_awaits(&self) -> impl ExactSizeIterator<Item = (u64, bool, bool, &str)> + '_ {
        self.frame.pending.calls.iter().map(|(&id, call)| {
            let owner = call.exclusive.as_ref().and_then(|key| key.2.as_deref()).unwrap_or("");
            (id, call.exclusive.is_some(), call.deadline.is_finite(), owner)
        })
    }

    pub fn set_default_await_timeout(&mut self, seconds: f64) -> Result<()> {
        if !seconds.is_finite() || seconds <= 0.0 {
            return Err(Error::Limit("await deadline"));
        }
        self.frame.pending.default_timeout = Some(seconds);
        Ok(())
    }

    pub fn cancel_awaits(&mut self) {
        self.frame.pending.calls.clear();
    }

    pub fn waive_timeout(&mut self, id: u64) {
        if self.trust == Trust::App
            && let Some(call) = self.frame.pending.calls.get_mut(&id)
        {
            call.deadline = f64::INFINITY;
        }
    }
}

impl Pending {
    pub(super) fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }

    fn admit(&mut self, trust: Trust, count: usize) -> std::result::Result<(), &'static str> {
        let (maximum, rate, burst) = match trust {
            Trust::App => (256, 0.0, 0.0),
            Trust::User => (32, 30.0, 40.0),
            Trust::Untrusted => (8, 10.0, 16.0),
        };
        let used = self.calls.values().map(|a| a.replies.len()).sum::<usize>();
        if count == 0 || count > maximum || used > maximum - count {
            return Err("limit");
        }
        if trust == Trust::App {
            return Ok(());
        }
        let (last, balance) = self.rate.get_or_insert((self.now, burst));
        *balance = burst.min(*balance + (self.now - *last).max(0.0) * rate);
        *last = self.now;
        if *balance < count as f64 {
            return Err("rate");
        }
        *balance -= count as f64;
        Ok(())
    }

    fn next(&self) -> Option<(u64, f64, u64)> {
        self.calls
            .iter()
            .filter(|(_, c)| c.deadline.is_finite())
            .min_by(|a, b| a.1.deadline.total_cmp(&b.1.deadline))
            .map(|(&id, c)| (id, c.deadline, c.order()))
    }

    #[cfg(feature = "probe")]
    pub(super) fn issue_clock_order(&mut self, hosts: &Hosts<'_>) -> Result<u64> {
        if !hosts
            .environment
            .as_deref()
            .is_some_and(|env| env.ordered_test_clock)
        {
            return Ok(0);
        }
        self.clock_order = self
            .clock_order
            .checked_add(1)
            .ok_or(Error::Limit("clock order"))?;
        Ok(self.clock_order)
    }

    pub(super) fn waiting(&self, request: u64, branch: u8) -> bool {
        self.calls
            .get(&request)
            .and_then(|c| c.replies.get(branch as usize))
            .is_some_and(Option::is_none)
    }

    pub(super) fn transfer(&self, v: Values<'_>, arena: &mut Arena) -> Result<Self> {
        let mut calls = self.calls.clone();
        for call in calls.values_mut() {
            for val in &mut call.captured {
                *val = v.transfer(*val, arena, 0)?;
            }
            for val in call.replies.iter_mut().flatten() {
                *val = v.transfer(*val, arena, 0)?;
            }
        }
        Ok(Self {
            now: self.now,
            rate: self.rate,
            default_timeout: self.default_timeout,
            sequence: self.sequence,
            #[cfg(feature = "probe")]
            clock_order: self.clock_order,
            calls,
        })
    }

    pub(super) fn sweep(&mut self, sweep: &mut crate::values::Sweep<'_>) {
        for call in self.calls.values_mut() {
            sweep.values(&mut call.captured);
            for value in call.replies.iter_mut().flatten() {
                *value = sweep.value(*value);
            }
        }
    }

    pub(super) fn is_active(&self, key: &Exclusive) -> bool {
        self.calls.values().any(|c| c.exclusive.as_ref() == Some(key))
    }
}

impl Turn<'_, '_> {
    #[cfg(feature = "probe")]
    pub(super) fn next_clock_order(&mut self) -> Result<u64> {
        self.state.pending.issue_clock_order(self.hosts)
    }

    fn resume(
        &mut self,
        site: &Continuation,
        success: bool,
        value: Value,
        mut locals: Vec<Value>,
        depth: usize,
    ) -> Result<()> {
        let (index, action) = if success {
            (site.result_local, site.resume)
        } else {
            (site.error_local, site.on_error)
        };
        if let Some(action) = action {
            if let Some(index) = index {
                let i = index as usize;
                if locals.len() <= i {
                    locals.resize(i + 1, Value::Null);
                }
                locals[i] = value;
            }
            match self.action(action, &mut locals, depth + 1) {
                Err(Error::Limit("action locals")) => return Ok(()),
                result => result?,
            }
        }
        Ok(())
    }

    pub(super) fn suspend(
        &mut self,
        branches: &[HostCall],
        group: bool,
        race: bool,
        site: &Continuation,
        locals: &[Value],
        depth: usize,
    ) -> Result<()> {
        let mut calls = Vec::new();
        for branch in branches {
            calls.push((branch.function, self.arguments(branch.arguments, locals)?));
        }
        if self.trust != Trust::App && !self.capture_fits(locals, 1 << 20)? {
            let error = self.state.arena.string("limit".into())?;
            return self.resume(site, false, error, locals.to_vec(), depth);
        }
        let default_timeout = self.state.pending.default_timeout.unwrap_or(60.0);
        let timeout = match site.timeout {
            None => Some(default_timeout),
            Some(expr) => {
                let v = self.eval(expr, locals)?;
                if v == Value::Null {
                    Some(default_timeout)
                } else {
                    self.values()
                        .double(v)
                        .filter(|n| n.is_finite() && *n > 0.0)
                }
            }
        };
        let mut fail = if timeout.is_none() {
            Some("timeout")
        } else {
            None
        };
        for (f, args) in &calls {
            if fail.is_none() {
                fail = match self.hosts.get(*f, Kind::Async, args.len(), self.trust) {
                    Ok(_) => None,
                    Err(Error::UnboundFunction(_)) if self.trust == Trust::App => Some("unimplemented"),
                    Err(_) => Some("denied"),
                };
            }
        }
        if fail.is_none() {
            fail = self.state.pending.admit(self.trust, branches.len()).err();
        }
        if let Some(message) = fail {
            let value = self.state.arena.string(message.into())?;
            return self.resume(site, false, value, locals.to_vec(), depth);
        }
        let pending = &mut self.state.pending;
        let id = pending
            .sequence
            .checked_add(1)
            .ok_or(Error::Limit("await id"))?;
        pending.sequence = id;
        let max_timeout = if self.trust == Trust::App {
            3600.0
        } else {
            60.0
        };
        let seconds = timeout.unwrap_or(default_timeout);
        let deadline = self.hosts.deadline(pending.now, seconds.min(max_timeout));
        if !deadline.is_finite() || deadline <= pending.now {
            return Err(Error::Limit("await deadline"));
        }
        #[cfg(feature = "probe")]
        let clock_order = pending.issue_clock_order(self.hosts)?;
        pending.calls.insert(
            id,
            Await {
                site: *site,
                deadline,
                #[cfg(feature = "probe")]
                clock_order,
                captured: locals.to_vec(),
                replies: vec![None; calls.len()],
                group,
                race,
                exclusive: self.exclusive.clone(),
            },
        );
        for (i, (function, args)) in calls.into_iter().enumerate() {
            #[cfg(feature = "probe")]
            let clock_order = self.next_clock_order()?;
            self.state.effects.push(Effect::Await {
                direct: false,
                request: id,
                branch: i as u8,
                function,
                args,
                deadline,
                #[cfg(feature = "probe")]
                clock_order,
            });
        }
        Ok(())
    }

    pub(super) fn complete(
        &mut self,
        request: u64,
        branch: u8,
        reply: std::result::Result<Input<'_>, Input<'_>>,
    ) -> Result<()> {
        let Some(call) = self.state.pending.calls.get_mut(&request) else {
            return Ok(());
        };
        let Some(slot) = call.replies.get_mut(branch as usize) else {
            return Ok(());
        };
        if slot.is_some() {
            return Ok(());
        }
        let mut success = reply.is_ok();
        let answer = reply
            .unwrap_or_else(|error| error)
            .value(&self.doc.constants, &mut self.state.arena)?;
        *slot = Some(answer);
        if success && !call.race && call.replies.iter().any(Option::is_none) {
            return Ok(());
        }
        let call = self
            .state
            .pending
            .calls
            .remove(&request)
            .ok_or(Error::InvalidReference)?;
        self.cancel_branches(request, &call);
        let mut value = if success && call.group && !call.race {
            self.state
                .arena
                .list(&call.replies.iter().flatten().copied().collect::<Vec<_>>())?
        } else {
            answer
        };
        if self.trust != Trust::App {
            let mut remaining = 1 << 20;
            match self.values().charge_state(value, &mut remaining, 0) {
                Err(Error::Limit(_)) => {
                    success = false;
                    value = self.state.arena.string("limit".into())?;
                }
                checked => checked?,
            }
        }
        let previous = std::mem::replace(&mut self.exclusive, call.exclusive);
        let result = self.resume(&call.site, success, value, call.captured, 0);
        self.exclusive = previous;
        result
    }

    pub(super) fn cancel_awaits(&mut self) {
        let calls = std::mem::take(&mut self.state.pending.calls);
        for (request, call) in &calls {
            self.cancel_branches(*request, call);
        }
    }

    fn cancel_branches(&mut self, request: u64, call: &Await) {
        for (branch, reply) in call.replies.iter().enumerate() {
            if reply.is_none() {
                self.state.effects.push(Effect::CancelAwait {
                    request,
                    branch: branch as u8,
                });
            }
        }
    }

    fn charge_clock_delivery(&mut self, remaining: &mut Option<&mut usize>) -> Result<()> {
        if let Some(remaining) = remaining.as_deref_mut() {
            *remaining = remaining
                .checked_sub(1)
                .ok_or(Error::Limit("clock deliveries"))?;
        }
        self.budget.charge(1)
    }

    pub(super) fn advance(
        &mut self,
        time: f64,
        before_order: Option<u64>,
        mut remaining: Option<&mut usize>,
        window: bool,
    ) -> Result<()> {
        if !time.is_finite() || time < self.state.pending.now {
            return Err(Error::InvalidReference);
        }
        while let Some(delivery) = self.state.next_clock_delivery() {
            if delivery.time > time
                || delivery.time == time && before_order.is_some_and(|order| delivery.order >= order)
            {
                break;
            }
            self.charge_clock_delivery(&mut remaining)?;
            self.state.pending.now = if window { time } else { delivery.time };
            let id = delivery.id;
            if delivery.timer {
                self.fire_timer(id)?;
                continue;
            }
            let call = self
                .state
                .pending
                .calls
                .remove(&id)
                .ok_or(Error::InvalidReference)?;
            self.cancel_branches(id, &call);
            let error = self.state.arena.string("timeout".into())?;
            let previous = std::mem::replace(&mut self.exclusive, call.exclusive);
            let result = self.resume(&call.site, false, error, call.captured, 0);
            self.exclusive = previous;
            result?;
        }
        self.state.pending.now = time;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_calls_take_one_token_per_branch_and_refill_on_the_page_clock() {
        for (trust, cap, burst, rate) in [(Trust::User, 32, 40, 30), (Trust::Untrusted, 8, 16, 10)]
        {
            let mut p = Pending::default();
            assert_eq!(p.admit(trust, 0), Err("limit"));
            assert_eq!(p.admit(trust, cap + 1), Err("limit"));
            assert_eq!(p.admit(trust, cap), Ok(()));
            assert_eq!(p.admit(trust, burst - cap), Ok(()));
            assert_eq!(p.admit(trust, 1), Err("rate"));
            p.now = 0.5;
            assert_eq!(p.admit(trust, rate / 2 + 1), Err("rate"));
            assert_eq!(p.admit(trust, rate / 2), Ok(()));
            p.now = 10000.0;
            assert_eq!(p.admit(trust, cap), Ok(()));
            assert_eq!(p.admit(trust, cap + 1), Err("limit"));
            assert_eq!(p.admit(trust, burst - cap), Ok(()));
            assert_eq!(p.admit(trust, 1), Err("rate"));
        }
        let mut p = Pending::default();
        assert_eq!(p.admit(Trust::App, 257), Err("limit"));
        for _ in 0..10 {
            assert_eq!(p.admit(Trust::App, 256), Ok(()));
        }
    }
}
