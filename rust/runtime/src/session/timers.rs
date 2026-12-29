use super::*;
use crate::document::TimerTarget;
use std::collections::BTreeMap;

#[derive(Clone)]
pub(super) struct Timer {
    kind: u8,
    hosted: bool,
    key: Option<String>,
    pub deadline: f64,
    #[cfg(feature = "probe")]
    clock_order: u64,
    interval: f64,
    target: TimerTarget,
    body: TableRange,
    locals: Vec<Value>,
}

impl Timer {
    fn order(&self) -> u64 {
        #[cfg(feature = "probe")]
        return self.clock_order;
        #[cfg(not(feature = "probe"))]
        0
    }
}

#[derive(Clone, Default)]
pub(super) struct Timers {
    sequence: u64,
    pub(super) hosted: bool,
    entries: BTreeMap<u64, Timer>,
}

impl Timers {
    pub(super) fn scheduled_as(&self, other: &Self) -> bool {
        self.sequence == other.sequence && self.entries.len() == other.entries.len()
    }
}

impl Session<'_> {
    pub fn timers(&self) -> impl ExactSizeIterator<Item = (u64, u8, Option<&str>)> {
        self.frame.timers.entries.iter().map(|(&id, t)| (id, t.kind, t.key.as_deref()))
    }
}

impl Timers {
    pub(super) fn accepts(&self, id: u64) -> bool {
        self.entries.get(&id).is_some_and(|timer| timer.hosted)
    }

    fn cancel(&mut self, id: u64, effects: &mut Vec<Effect>) {
        if self.entries.remove(&id).is_some_and(|timer| timer.hosted) {
            effects.push(Effect::Timer { id, schedule: None });
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn transfer(&self, v: Values<'_>, arena: &mut Arena) -> Result<Self> {
        let mut entries = self.entries.clone();
        for timer in entries.values_mut() {
            for local in &mut timer.locals {
                *local = v.transfer(*local, arena, 0)?;
            }
        }
        Ok(Self {
            entries,
            sequence: self.sequence,
            hosted: self.hosted,
        })
    }
    pub(super) fn sweep(&mut self, sweep: &mut crate::values::Sweep<'_>) {
        for timer in self.entries.values_mut() {
            sweep.values(&mut timer.locals);
        }
    }
    pub(super) fn next(&self) -> Option<(u64, f64, u64)> {
        self.entries
            .iter()
            .filter(|(_, timer)| !timer.hosted)
            .min_by(|a, b| {
                a.1.deadline
                    .total_cmp(&b.1.deadline)
                    .then_with(|| a.1.order().cmp(&b.1.order()))
            })
            .map(|(&id, t)| (id, t.deadline, t.order()))
    }
}

fn target_local(target: TimerTarget, handle: Value, locals: &mut Vec<Value>) {
    match target {
        TimerTarget::Bind => locals.push(handle),
        TimerTarget::Local(n) => {
            if let Some(v) = locals.get_mut(n as usize) {
                *v = handle;
            }
        }
        _ => (),
    }
}

impl Turn<'_, '_> {
    pub(super) fn cancel_timer(&mut self, value: Value) -> Result<()> {
        if let Value::String(id) = value {
            let id = self
                .values()
                .string(id)?
                .strip_prefix("loom-timer:")
                .and_then(|s| s.parse::<u64>().ok());
            if let Some(id) = id {
                self.state.timers.cancel(id, &mut self.state.effects);
            }
        }
        Ok(())
    }

    pub(super) fn schedule(
        &mut self,
        kind: u8,
        delay: ExprId,
        key: Option<ExprId>,
        target: TimerTarget,
        body: TableRange,
        locals: &mut Vec<Value>,
        depth: usize,
    ) -> Result<()> {
        let duration = self.eval(delay, locals)?;
        let seconds = self.values().double(duration);
        let name = match key {
            None => None,
            Some(expr) => match self.eval(expr, locals)? {
                Value::String(id) if self.values().string(id)?.len() <= 128 => {
                    Some(self.values().string(id)?.to_owned())
                }
                _ => None,
            },
        };
        let max_seconds = if self.trust == Trust::App {
            3600.0
        } else {
            300.0
        };
        let valid = (self.trust == Trust::App
            || self.capture_fits(locals, crate::values::STATE_BYTES)?)
            && seconds.is_some_and(|n| (0.0..=max_seconds).contains(&n))
            && (key.is_none() || name.is_some());
        let limit = match self.trust {
            Trust::App => 256,
            Trust::User => 32,
            Trust::Untrusted => 8,
        };
        let mut handle = Value::Null;
        if valid {
            let timers = &mut self.state.timers;
            if let Some(existing) = name.as_ref().and_then(|k| {
                timers
                    .entries
                    .iter()
                    .find(|(_, t)| t.kind == kind && t.key.as_ref() == Some(k))
                    .map(|(&id, _)| id)
            }) {
                if kind == 3 {
                    if matches!(target, TimerTarget::Bind) {
                        locals.push(Value::Null);
                    }
                    return Ok(());
                }
                timers.cancel(existing, &mut self.state.effects);
            }
            if timers.entries.len() < limit {
                let min = match (kind, self.trust) {
                    (0 | 2, Trust::App) => 0.001,
                    (0 | 2, _) | (_, Trust::App) => 0.01,
                    _ => 0.1,
                };
                let interval = seconds.unwrap_or(min).max(min);
                let id = timers
                    .sequence
                    .checked_add(1)
                    .ok_or(Error::Limit("timer id"))?;
                timers.sequence = id;
                let deadline = self.hosts.deadline(self.state.pending.now, interval);
                if !deadline.is_finite() || deadline <= self.state.pending.now {
                    return Err(Error::Limit("timer precision"));
                }
                #[cfg(feature = "probe")]
                let clock_order = self.state.pending.issue_clock_order(self.hosts)?;
                if timers.hosted {
                    self.state.effects.push(Effect::Timer { id, schedule: Some((kind, interval)) });
                }
                timers.entries.insert(
                    id,
                    Timer {
                        kind,
                        hosted: timers.hosted,
                        key: name,
                        deadline,
                        #[cfg(feature = "probe")]
                        clock_order,
                        interval,
                        target,
                        body,
                        locals: locals.clone(),
                    },
                );
                handle = self.state.arena.string(format!("loom-timer:{id}"))?;
            }
        }
        if handle == Value::Null && self.trust != Trust::App {
            return Err(Error::Limit("timer limit"));
        }
        if let TimerTarget::State(s) = target {
            self.assign(s, handle)?;
        }
        target_local(target, handle, locals);
        if kind == 3 && handle != Value::Null {
            self.ops(body, locals, depth + 1)?;
        }
        Ok(())
    }

    pub(super) fn fire_timer(&mut self, id: u64) -> Result<()> {
        let mut timer = self
            .state
            .timers
            .entries
            .remove(&id)
            .ok_or(Error::InvalidReference)?;
        if timer.hosted && timer.kind != 1 {
            self.state.effects.push(Effect::Timer { id, schedule: None });
        }
        if timer.kind == 3 {
            return Ok(());
        }
        if timer.kind == 1 {
            let late = self.state.pending.now - timer.deadline;
            let beats = if !timer.hosted && late > 0.1 {
                (late / timer.interval).floor() + 1.
            } else {
                1.
            };
            let next = self.hosts.deadline(timer.deadline, beats * timer.interval);
            if !next.is_finite() || next <= timer.deadline {
                return Err(Error::Limit("timer precision"));
            }
            timer.deadline = next;
            #[cfg(feature = "probe")]
            {
                timer.clock_order = self.next_clock_order()?;
            }
            self.state.timers.entries.insert(id, timer.clone());
        }
        let handle = self.state.arena.string(format!("loom-timer:{id}"))?;
        target_local(timer.target, handle, &mut timer.locals);
        self.ops(timer.body, &mut timer.locals, 0)
    }
}
