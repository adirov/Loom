#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Deck {
    pub active: bool,
    pub looping: bool,
    pub began: f64,
    pub ends: f64,
    pub volume: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Decks {
    pub decks: [Deck; 2],
    pub current: u32,
    pub named: bool,
    pub looping: bool,
    pub fading: bool,
    pub fade_start: f64,
    pub fade_length: f64,
    pub from: [f32; 2],
    pub to: [f32; 2],
}

impl Decks {
    fn now_playing(&self) -> usize {
        usize::from(self.current != 0)
    }

    pub fn again(&mut self, volume: f32) {
        let current = self.now_playing();
        if self.fading {
            self.to[current] = volume;
        } else {
            self.decks[current].volume = volume;
        }
    }

    pub fn play(
        &mut self,
        now: f64,
        fade: f64,
        volume: f32,
        looping: bool,
        duration: f64,
    ) -> usize {
        let current = self.now_playing();
        let next = if self.decks[current].active {
            1 - current
        } else {
            current
        };
        let deck = &mut self.decks[next];
        deck.active = true;
        deck.looping = looping;
        deck.began = now;
        deck.ends = if looping {
            f64::INFINITY
        } else {
            now + duration + 0.05
        };
        self.from = [self.decks[0].volume, self.decks[1].volume];
        self.from[next] = 0.0;
        self.to = [0.0; 2];
        self.to[next] = volume;
        self.current = next as u32;
        self.named = true;
        self.looping = looping;
        if fade <= 0.0 {
            for (index, deck) in self.decks.iter_mut().enumerate() {
                deck.volume = self.to[index];
                deck.active &= index == next;
            }
            self.fading = false;
        } else {
            self.decks[next].volume = 0.0;
            (self.fading, self.fade_start, self.fade_length) = (true, now, fade);
        }
        next
    }

    pub fn set_looping(&mut self, looping: bool, now: f64, duration: f64) -> Option<f64> {
        let current = self.now_playing();
        if looping == self.looping
            || !self.named
            || !self.decks[current].active
            || duration.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
        {
            return None;
        }
        let deck = &mut self.decks[current];
        let offset = (now - deck.began).max(0.0) % duration;
        self.looping = looping;
        deck.looping = looping;
        deck.began = now - offset;
        deck.ends = if looping {
            f64::INFINITY
        } else {
            now + duration - offset + 0.05
        };
        Some(offset)
    }

    pub fn stop(&mut self, fade: f64, now: f64, paused: bool) {
        if !self.decks.iter().any(|deck| deck.active) {
            return;
        }
        if fade > 0.0
            && !self.named
            && self.fading
            && self.fade_start + self.fade_length <= now + fade
        {
            return;
        }
        self.named = false;
        if fade <= 0.0 || paused {
            for deck in &mut self.decks {
                deck.active = false;
                deck.volume = 0.0;
            }
            self.fading = false;
            return;
        }
        (self.fading, self.fade_start, self.fade_length) = (true, now, fade);
        self.from = [self.decks[0].volume, self.decks[1].volume];
        self.to = [0.0; 2];
    }

    pub fn step(&mut self, now: f64, paused: bool) {
        if self.fading {
            let passed = (now - self.fade_start) / self.fade_length.max(0.001);
            let passed = (passed as f32).clamp(0.0, 1.0);
            let smooth = passed * passed * (3.0 - 2.0 * passed);
            for (index, deck) in self.decks.iter_mut().enumerate() {
                deck.volume = self.from[index] + (self.to[index] - self.from[index]) * smooth;
            }
            if passed >= 1.0 {
                self.fading = false;
                let current = self.now_playing();
                for (index, deck) in self.decks.iter_mut().enumerate() {
                    if self.to[index] == 0.0 && (index != current || !self.named) {
                        deck.active = false;
                    }
                }
            }
        }
        self.end_finished(now, paused);
    }

    pub fn end_finished(&mut self, now: f64, paused: bool) {
        if paused {
            return;
        }
        let current = self.now_playing();
        for (index, deck) in self.decks.iter_mut().enumerate() {
            if deck.active && deck.ends <= now {
                deck.active = false;
                self.named &= index != current;
            }
        }
        if self.fading && !self.decks.iter().any(|deck| deck.active) {
            for (index, deck) in self.decks.iter_mut().enumerate() {
                deck.volume = self.to[index];
            }
            self.fading = false;
        }
    }

    pub fn is_playing(&self, now: f64, paused: bool) -> bool {
        let deck = &self.decks[self.now_playing()];
        self.named && deck.active && (deck.looping || paused || deck.ends > now)
    }

    pub fn delay(&mut self, index: usize, by: f64) {
        if let Some(deck) = self.decks.get_mut(index) {
            deck.began += by;
            deck.ends += by;
        }
    }

    pub fn resume(&mut self, by: f64) {
        for index in 0..2 {
            if self.decks[index].active {
                self.delay(index, by);
            }
        }
        if self.fading {
            self.fade_start += by;
        }
    }

    pub fn restart(&mut self, now: f64, duration: f64) {
        let looping = self.looping;
        let deck = &mut self.decks[usize::from(self.current != 0)];
        deck.began = now;
        deck.ends = if looping {
            f64::INFINITY
        } else {
            now + duration
        };
    }
}
