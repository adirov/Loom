use super::*;
use crate::document::{Continuation, HostCall};
use std::collections::BTreeMap;

#[derive(Clone)]
struct Await {
    site: Continuation,
    deadline: f64,
    captured: Vec<Value>,
    replies: Vec<Option<Value>>,
    group: bool,
    race: bool,
    exclusive: Option<(ActionId, Option<crate::identity::InstanceId>)>,
}

#[derive(Clone, Default)]
pub(super) struct Pending {
    pub now: f64,
    sequence: u64,
    rate: Option<(f64, f64)>,
    calls: BTreeMap<u64, Await>,
}

impl Session<'_> {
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

    pub(super) fn deadline(&self) -> Option<f64> {
        self.calls
            .values()
            .map(|c| c.deadline)
            .filter(|d| d.is_finite())
            .min_by(f64::total_cmp)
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
            sequence: self.sequence,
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

    pub(super) fn is_active(&self, key: (ActionId, Option<crate::identity::InstanceId>)) -> bool {
        self.calls.values().any(|c| c.exclusive == Some(key))
    }
}

impl Turn<'_, '_> {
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
            self.action(action, &mut locals, depth + 1)?;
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
        let timeout = match site.timeout {
            None => Some(60.0),
            Some(expr) => {
                let v = self.eval(expr, locals)?;
                if v == Value::Null {
                    Some(60.0)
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
                    Err(Error::UnboundFunction(_)) => Some("unimplemented"),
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
        let deadline = self.hosts.deadline(pending.now, timeout.unwrap_or(60.0).min(max_timeout));
        if !deadline.is_finite() || deadline <= pending.now {
            return Err(Error::Limit("await deadline"));
        }
        pending.calls.insert(
            id,
            Await {
                site: *site,
                deadline,
                captured: locals.to_vec(),
                replies: vec![None; calls.len()],
                group,
                race,
                exclusive: self.exclusive,
            },
        );
        for (i, (function, args)) in calls.into_iter().enumerate() {
            self.state.effects.push(Effect::Await {
                request: id,
                branch: i as u8,
                function,
                args,
                deadline,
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

    pub(super) fn advance(&mut self, time: f64, mut remaining: Option<&mut usize>) -> Result<()> {
        if !time.is_finite() || time < self.state.pending.now {
            return Err(Error::InvalidReference);
        }
        loop {
            let due = self
                .state
                .pending
                .calls
                .iter()
                .filter(|(_, c)| c.deadline <= time)
                .min_by(|a, b| a.1.deadline.total_cmp(&b.1.deadline).then(a.0.cmp(b.0)))
                .map(|(&id, c)| (id, c.deadline));
            if let Some((id, when)) = self
                .state
                .timers
                .next()
                .filter(|(_, t)| *t <= time && due.is_none_or(|(_, d)| *t < d))
            {
                self.charge_clock_delivery(&mut remaining)?;
                self.state.pending.now = when;
                self.fire_timer(id)?;
                continue;
            }
            let Some((id, deadline)) = due else {
                break;
            };
            self.charge_clock_delivery(&mut remaining)?;
            self.state.pending.now = deadline;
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
