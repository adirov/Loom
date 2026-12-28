#[derive(Clone, Debug)]
struct Subscriber {
    id: usize,
    interval: f64,
    fast: bool,
    last: Option<f64>,
    paused: f64,
    removed: bool,
}

impl Subscriber {
    fn wait(&self, now: f64) -> f64 {
        match self.last {
            Some(last) if self.interval > 0.0 => self.interval * 0.9 - (now - last),
            _ => 0.0,
        }
    }

    fn set_last(&mut self, last: Option<f64>) {
        self.last = last;
        self.paused = 0.0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Due {
    pub dt: f64,
    pub fast: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FrameClockRegistry {
    subscribers: Vec<Subscriber>,
    next_id: usize,
    deliveries: usize,
}

impl FrameClockRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn live(&self) -> impl Iterator<Item = &Subscriber> {
        self.subscribers.iter().filter(|subscriber| !subscriber.removed)
    }

    fn live_mut(&mut self) -> impl Iterator<Item = &mut Subscriber> {
        self.subscribers.iter_mut().filter(|subscriber| !subscriber.removed)
    }

    pub fn count(&self) -> usize {
        self.live().count()
    }

    pub fn is_empty(&self) -> bool {
        self.live().next().is_none()
    }

    pub fn max_rate(&self) -> f32 {
        let mut shortest: Option<f64> = None;
        for subscriber in self.live() {
            if subscriber.interval == 0.0 {
                return 0.0;
            }
            if shortest.is_none_or(|interval| subscriber.interval < interval) {
                shortest = Some(subscriber.interval);
            }
        }
        (1.0 / shortest.unwrap_or(1.0 / 60.0)) as f32
    }

    pub fn wants_fast(&self) -> bool {
        self.live().any(|subscriber| subscriber.fast)
    }

    pub fn requested_rate(&self, screen_rate: f32) -> f32 {
        if self.wants_fast() {
            return screen_rate;
        }
        let rate = self.max_rate();
        if rate > 0.0 { rate } else { screen_rate }
    }

    pub fn next_tick(&self, now: f64) -> Option<f64> {
        let mut earliest: Option<f64> = None;
        for subscriber in self.live() {
            let due = now + subscriber.wait(now);
            if earliest.is_none_or(|time| due < time) {
                earliest = Some(due);
            }
        }
        earliest
    }

    pub fn add(&mut self, max_fps: f64, fast: bool, initial_timestamp: Option<f64>) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let interval = if max_fps > 0.0 { 1.0 / max_fps } else { 0.0 };
        self.subscribers.push(Subscriber { id, interval, fast, last: initial_timestamp, paused: 0.0, removed: false });
        id
    }

    pub fn remove(&mut self, id: usize) {
        let Ok(at) = self.subscribers.binary_search_by_key(&id, |subscriber| subscriber.id) else { return };
        if self.deliveries > 0 {
            self.subscribers[at].removed = true;
        } else {
            self.subscribers.remove(at);
        }
    }

    pub fn reset_last_timestamps(&mut self, timestamp: Option<f64>) {
        for subscriber in self.live_mut() {
            subscriber.set_last(timestamp);
        }
    }

    pub fn pause(&mut self, seconds: f64) {
        for subscriber in self.live_mut() {
            subscriber.paused += seconds;
        }
    }

    pub fn begin_delivery(&mut self) -> Vec<usize> {
        self.deliveries += 1;
        let mut ids = Vec::with_capacity(self.subscribers.len());
        ids.extend(self.live().map(|subscriber| subscriber.id));
        ids
    }

    pub fn notify(&mut self, id: usize, now: f64) -> Option<Due> {
        let offset = id.checked_sub(self.subscribers.first()?.id)?;
        let at = if self.subscribers.get(offset).is_some_and(|subscriber| subscriber.id == id) {
            offset
        } else {
            self.subscribers.binary_search_by_key(&id, |subscriber| subscriber.id).ok()?
        };
        let subscriber = &mut self.subscribers[at];
        let ok = subscriber.wait(now) <= 0.0;
        if !ok {
            return None;
        }
        let dt = subscriber.last.map_or(0.0, |last| now - last - subscriber.paused);
        subscriber.set_last(Some(now));
        Some(Due { dt, fast: subscriber.fast })
    }

    pub fn end_delivery(&mut self) {
        self.deliveries -= 1;
        if self.deliveries == 0 {
            self.subscribers.retain(|subscriber| !subscriber.removed);
        }
    }
}
