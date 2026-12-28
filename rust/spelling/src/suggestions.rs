use std::{borrow::Cow, ops::Range};

use crate::{
    dictionary::Dictionary,
    hash::{FACTOR, Hash},
    letters::Shape,
    reader::{Answer, Reader},
    similarity,
};

const EFFORT: i64 = 1_500_000;
const RESERVE: i64 = 200_000;
const LONGEST: usize = 64;
const JOINED_WORDS: usize = 3;
const ALPHABET: usize = 80;
const MOST_PIECES: usize = 4;
const MOST_RELATIONS: usize = 8;
const MOST_TURNS: i32 = 2_000;

impl Dictionary {
    pub fn suggestions(&self, word: &str, limit: usize) -> Vec<String> {
        let units: Vec<u16> = word.encode_utf16().collect();
        self.suggestions_utf16(&units, limit)
            .into_iter()
            .map(|candidate| String::from_utf16_lossy(&candidate))
            .collect()
    }

    pub fn suggestions_utf16(&self, word: &[u16], limit: usize) -> Vec<Vec<u16>> {
        let mut reader = Reader::new(self);
        Suggester::new(&mut reader).suggestions(word, limit, false)
    }
}

pub(crate) struct WordPool {
    units: Vec<u16>,
    ends: Vec<u32>,
    table: Vec<u32>,
    marks: Vec<u8>,
    hashes: Vec<u64>,
    initial: usize,
}

impl Default for WordPool {
    fn default() -> Self {
        Self::new(256)
    }
}

impl WordPool {
    pub(crate) fn new(initial: usize) -> Self {
        Self {
            units: Vec::new(),
            ends: vec![0],
            table: Vec::new(),
            marks: Vec::new(),
            hashes: Vec::new(),
            initial,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.hashes.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.hashes.len()
    }

    pub(crate) fn get(&self, id: usize) -> &[u16] {
        &self.units[self.ends[id] as usize..self.ends[id + 1] as usize]
    }

    pub(crate) fn contains(&self, word: &[u16], hash: Hash) -> bool {
        if self.marks.is_empty() {
            return false;
        }
        let mark = hash.mark();
        let mask = self.marks.len() - 1;
        let mut slot = hash.slot() & mask;
        while self.marks[slot] != 0 {
            if self.marks[slot] == mark {
                let id = self.table[slot] as usize;
                if self.hashes[id] == hash.0 && self.get(id) == word {
                    return true;
                }
            }
            slot = (slot + 1) & mask;
        }
        false
    }

    pub(crate) fn insert(&mut self, word: &[u16], hash: Hash) -> bool {
        self.insert_id(word, hash).is_some()
    }

    pub(crate) fn insert_id(&mut self, word: &[u16], hash: Hash) -> Option<u32> {
        if self.marks.is_empty() {
            let size = self.initial;
            self.table.resize(size, 0);
            self.marks.resize(size, 0);
            self.hashes.reserve(size / 2);
            self.ends.reserve(size / 2);
            self.units.reserve(size * 3);
        }
        let mark = hash.mark();
        let mask = self.marks.len() - 1;
        let mut slot = hash.slot() & mask;
        while self.marks[slot] != 0 {
            if self.marks[slot] == mark {
                let id = self.table[slot] as usize;
                if self.hashes[id] == hash.0 && self.get(id) == word {
                    return None;
                }
            }
            slot = (slot + 1) & mask;
        }
        if self.hashes.len() * 2 >= self.marks.len() {
            self.grow();
            let mask = self.marks.len() - 1;
            slot = hash.slot() & mask;
            while self.marks[slot] != 0 {
                slot = (slot + 1) & mask;
            }
        }
        if self.hashes.len() >= u32::MAX as usize
            || self.units.len().saturating_add(word.len()) > u32::MAX as usize
        {
            return None;
        }
        let id = self.hashes.len() as u32;
        self.table[slot] = id;
        self.marks[slot] = mark;
        self.hashes.push(hash.0);
        self.units.extend_from_slice(word);
        self.ends.push(self.units.len() as u32);
        Some(id)
    }

    pub(crate) fn clear(&mut self) {
        self.units.clear();
        self.ends.truncate(1);
        self.hashes.clear();
        self.marks.fill(0);
    }

    fn grow(&mut self) {
        let size = self.marks.len() * 2;
        self.table.resize(size, 0);
        self.marks.clear();
        self.marks.resize(size, 0);
        let mask = size - 1;
        for (id, &value) in self.hashes.iter().enumerate() {
            let hash = Hash(value);
            let mut slot = hash.slot() & mask;
            while self.marks[slot] != 0 {
                slot = (slot + 1) & mask;
            }
            self.table[slot] = id as u32;
            self.marks[slot] = hash.mark();
        }
    }
}

struct Suggester<'a, 'b> {
    reader: &'b mut Reader<'a>,
    found: WordPool,
    tried: WordPool,
    joined: usize,
    reserve: i64,
    left: i64,
}

impl<'a, 'b> Suggester<'a, 'b> {
    fn new(reader: &'b mut Reader<'a>) -> Self {
        Self::with_budget(reader, EFFORT, RESERVE)
    }

    fn with_budget(reader: &'b mut Reader<'a>, left: i64, reserve: i64) -> Self {
        Self {
            reader,
            found: WordPool::new(64),
            tried: WordPool::new(2048),
            joined: 0,
            reserve,
            left,
        }
    }

    fn suggestions(&mut self, source: &[u16], limit: usize, is_part: bool) -> Vec<Vec<u16>> {
        if limit == 0 {
            return Vec::new();
        }
        let dict = self.reader.dictionary;
        let Some(word) = dict.rules.input.apply_for_suggest(source, LONGEST) else {
            return Vec::new();
        };
        if word.is_empty() {
            return Vec::new();
        }
        let parts: Vec<&[u16]> = if is_part {
            vec![word.as_slice()]
        } else {
            word.split(|&letter| letter == 0x2D).collect()
        };
        if parts.len() > 1 {
            let mut wrong = 0usize;
            for &part in &parts {
                if !part.is_empty() && !self.works(|reader| reader.accepts(part)) {
                    wrong += 1;
                }
            }
            if wrong > 1 {
                return self.pieces(&parts, limit);
            }
        }
        let shape = dict.rules.letters.shape(&word);
        let low = dict.rules.letters.lowered(&word);
        let (first_form, second_form): (&[u16], Option<&[u16]>) = match shape {
            Shape::Lower => (&word, None),
            Shape::Upper | Shape::Title => (&low, Some(&word)),
            Shape::Mixed | Shape::MixedTitle => (&word, Some(&low)),
        };
        let mut result = Vec::new();
        let mut candidate = Vec::new();
        self.edit(first_form, false);
        if let Some(form) = second_form {
            self.edit(form, false);
        }
        self.add_found(source, &word, shape, limit, &mut result, &mut candidate);
        if result.is_empty() && dict.rules.joins() {
            self.tried.clear();
            if self.joined < JOINED_WORDS {
                self.edit(first_form, true);
            }
            if let Some(form) = second_form
                && self.joined < JOINED_WORDS
            {
                self.edit(form, true);
            }
            self.add_found(source, &word, shape, limit, &mut result, &mut candidate);
        }
        if result.len() < limit
            && dict.rules.similar > 0
            && word.len() > 2
            && word.len() <= similarity::LONGEST
            && (result.is_empty() || word.len() > 4 && result.len() < 3)
        {
            self.left = self.left.max(self.reserve);
            let mut similar = similarity::nearest(dict, &low, dict.rules.similar, &self.found);
            similar.retain(|item| self.suits(item, Hash::of(item), false));
            for item in &similar {
                if result.len() >= limit {
                    break;
                }
                self.add_one(item, source, &word, shape, &mut result);
            }
        }
        if result.is_empty() {
            self.pieces(&parts, limit)
        } else {
            result
        }
    }

    fn add_found(
        &mut self,
        source: &[u16],
        word: &[u16],
        shape: Shape,
        limit: usize,
        result: &mut Vec<Vec<u16>>,
        candidate: &mut Vec<u16>,
    ) {
        for id in 0..self.found.len() {
            if result.len() >= limit {
                break;
            }
            candidate.clear();
            candidate.extend_from_slice(self.found.get(id));
            self.add_one(candidate, source, word, shape, result);
        }
    }

    fn add_one(
        &mut self,
        candidate: &[u16],
        source: &[u16],
        word: &[u16],
        shape: Shape,
        result: &mut Vec<Vec<u16>>,
    ) {
        let rules = &self.reader.dictionary.rules;
        let cased_word = cased(rules, candidate, shape);
        let shown = if rules.output.may_change(&cased_word) {
            rules.output.apply(&cased_word)
        } else {
            cased_word.into_owned()
        };
        if shown != source
            && shown != word
            && !result.contains(&shown)
            && (candidate.contains(&0x20) || self.works(|reader| reader.accepts(candidate)))
        {
            result.push(shown);
        }
    }

    fn pieces(&mut self, parts: &[&[u16]], limit: usize) -> Vec<Vec<u16>> {
        if parts.len() <= 1
            || parts.len() > MOST_PIECES
            || parts.iter().any(|part| part.is_empty())
        {
            return Vec::new();
        }
        let mut result: Vec<Vec<u16>> = vec![Vec::new()];
        for (index, &part) in parts.iter().enumerate() {
            let choices = if self.works(|reader| reader.accepts(part)) {
                vec![part.to_vec()]
            } else {
                let budget = self.left / (parts.len() - index) as i64;
                let own_reserve = self.reserve / parts.len() as i64;
                let mut own = Suggester::with_budget(self.reader, budget, own_reserve);
                let found = own.suggestions(part, 3, true);
                self.left -= budget - own.left;
                found
            };
            let mut next = Vec::with_capacity((result.len() * choices.len()).min(limit));
            'heads: for head in &result {
                for choice in &choices {
                    if next.len() >= limit {
                        break 'heads;
                    }
                    let mut combined =
                        Vec::with_capacity(head.len() + usize::from(index > 0) + choice.len());
                    combined.extend_from_slice(head);
                    if index > 0 {
                        combined.push(0x2D);
                    }
                    combined.extend_from_slice(choice);
                    next.push(combined);
                }
            }
            result = next;
        }
        result
    }

    fn works(&mut self, question: impl FnOnce(&mut Reader<'a>) -> bool) -> bool {
        if self.left <= 0 {
            return false;
        }
        self.reader.rest();
        let before = self.reader.left;
        let answer = question(self.reader);
        self.left -= 4 + (before - self.reader.left) as i64;
        answer
    }

    fn suits(&mut self, word: &[u16], hash: Hash, joins: bool) -> bool {
        word.first() != Some(&0x2D)
            && self.works(|reader| {
                let rules = &reader.dictionary.rules;
                let (answer, reading) = reader.look(word, hash, false);
                if let Some(reading) = reading {
                    let set = reader.stem(reading);
                    return !reader.has(set, rules.no_suggest)
                        && !(rules.substandard != 0 && reader.has(set, rules.substandard));
                }
                joins && answer == Answer::Unknown && reader.joins(word, false)
            })
    }

    fn offer(&mut self, word: &[u16], hash: Hash, joins: bool) {
        if self.left <= 0
            || word.is_empty()
            || (joins && self.joined >= JOINED_WORDS)
            || !self.tried.insert(word, hash)
            || !self.suits(word, hash, joins)
        {
            return;
        }
        if !self.found.insert(word, hash) {
            return;
        }
        if joins {
            self.joined += 1;
        }
    }

    fn offer_pair(&mut self, pair: &[u16], hash: Hash) {
        if self.left <= 0 || !self.tried.insert(pair, hash) {
            return;
        }
        let known = self.reader.dictionary.words.contains(pair)
            || pair
                .split(|&letter| letter == 0x20)
                .filter(|part| !part.is_empty())
                .all(|part| self.suits(part, Hash::of(part), false));
        if known {
            self.found.insert(pair, hash);
        }
    }

    fn charge(&mut self, steps: i64) -> bool {
        self.left -= steps;
        self.left > 0
    }

    fn done(&self, joins: bool) -> bool {
        self.left <= 0 || (joins && self.joined >= JOINED_WORDS)
    }

    fn edit(&mut self, word: &[u16], joins: bool) {
        let count = word.len();
        if count == 0 || count > LONGEST {
            return;
        }
        let dict = self.reader.dictionary;
        let rules = &dict.rules;
        let mut fallback_letters = [0u16; LONGEST];
        let letters: &[u16] = if !rules.tried.is_empty() {
            &rules.tried[..rules.tried.len().min(ALPHABET)]
        } else {
            let slice = &mut fallback_letters[..count];
            slice.copy_from_slice(word);
            slice.sort_unstable();
            let unique = dedup_in_place(slice);
            &fallback_letters[..unique]
        };

        let mut pow = [1u64; LONGEST + 2];
        for i in 0..=count {
            pow[i + 1] = pow[i].wrapping_mul(FACTOR);
        }
        let mut prefix = [0u64; LONGEST + 1];
        for i in 0..count {
            prefix[i + 1] = prefix[i]
                .wrapping_add(u64::from(word[i]) + 1)
                .wrapping_mul(FACTOR);
        }
        let mut suffix = [0u64; LONGEST + 1];
        for i in (0..count).rev() {
            suffix[i] = (u64::from(word[i]) + 1)
                .wrapping_mul(pow[count - i])
                .wrapping_add(suffix[i + 1]);
        }
        let mut ins_base = [0u64; LONGEST + 1];
        for at in 0..=count {
            ins_base[at] = prefix[at]
                .wrapping_mul(pow[count + 1 - at])
                .wrapping_add(suffix[at]);
        }
        let base_hash = Hash(prefix[count]);

        let mut probe_buf = [0u16; LONGEST];
        let probe = &mut probe_buf[..count];
        probe.copy_from_slice(word);

        let first_upper = rules.letters.upper(word[0]);
        if first_upper != word[0] {
            probe[0] = first_upper;
            let hash = sub_hash(base_hash, word[0], first_upper, pow[count]);
            self.offer(probe, hash, joins);
            probe[0] = word[0];
        }
        let mut upper_buf = [0u16; LONGEST];
        let upper = &mut upper_buf[..count];
        for (slot, &letter) in upper.iter_mut().zip(word) {
            *slot = rules.letters.upper(letter);
        }
        if upper != word {
            self.offer(upper, Hash::of(upper), joins);
        }

        let mut scratch = Vec::new();
        if rules.replacements.len() != 0 {
            let matches = rules.replacements.matches(word, |steps| self.charge(steps));
            for (entry, start) in matches {
                scratch.clear();
                scratch.extend_from_slice(&word[..start]);
                scratch.extend_from_slice(&entry.to);
                scratch.extend_from_slice(&word[start + entry.from.len()..]);
                let hash = Hash::of(&scratch);
                if scratch.contains(&0x20) {
                    self.offer_pair(&scratch, hash);
                } else {
                    self.offer(&scratch, hash, joins);
                }
            }
        }

        let mut inserted_buf = [0u16; LONGEST + 1];
        if rules.splits && !joins && count > 2 {
            let pair = &mut inserted_buf[..=count];
            pair[0] = 0x20;
            pair[1..].copy_from_slice(word);
            for at in 1..count {
                pair.swap(at - 1, at);
                let hash = Hash(
                    ins_base[at].wrapping_add(0x21u64.wrapping_mul(pow[count + 1 - at])),
                );
                if dict.words.next(hash, &mut 0, pair, &[]).is_some() {
                    self.offer_pair(pair, hash);
                }
            }
        }

        if rules.related.len() != 0 {
            scratch.clear();
            scratch.extend_from_slice(word);
            let mut turns = MOST_TURNS;
            self.relate(&mut scratch, 0..count, 0, 0, joins, &mut turns);
        }

        for at in 0..count.saturating_sub(1) {
            if self.done(joins) {
                break;
            }
            if word[at] == word[at + 1] {
                continue;
            }
            probe.swap(at, at + 1);
            let hash = swap_hash(
                base_hash,
                word[at],
                word[at + 1],
                pow[count - at],
                pow[count - at - 1],
            );
            self.offer(probe, hash, joins);
            if (4..=5).contains(&count) && at + 3 < count {
                probe.swap(at + 2, at + 3);
                let second = swap_hash(
                    hash,
                    word[at + 2],
                    word[at + 3],
                    pow[count - at - 2],
                    pow[count - at - 3],
                );
                self.offer(probe, second, joins);
                probe.swap(at + 2, at + 3);
            }
            probe.swap(at, at + 1);
        }

        for at in 0..count {
            if self.done(joins) {
                break;
            }
            for other in (at + 2)..count.min(at + 5) {
                if word[at] == word[other] {
                    continue;
                }
                probe.swap(at, other);
                let hash = swap_hash(
                    base_hash,
                    word[at],
                    word[other],
                    pow[count - at],
                    pow[count - other],
                );
                self.offer(probe, hash, joins);
                probe.swap(at, other);
            }
        }

        if !rules.keys.is_empty() {
            let keys = &rules.keys;
            for at in 0..count {
                if self.done(joins) {
                    break;
                }
                let saved = word[at];
                let weight = pow[count - at];
                for (key, &letter) in keys.iter().enumerate() {
                    if letter != saved {
                        continue;
                    }
                    if key > 0 {
                        let near = keys[key - 1];
                        if near != 0x7C {
                            probe[at] = near;
                            self.offer(probe, sub_hash(base_hash, saved, near, weight), joins);
                        }
                    }
                    if key + 1 < keys.len() {
                        let near = keys[key + 1];
                        if near != 0x7C {
                            probe[at] = near;
                            self.offer(probe, sub_hash(base_hash, saved, near, weight), joins);
                        }
                    }
                }
                probe[at] = saved;
            }
        }

        let mut short_buf = [0u16; LONGEST];
        if count > 1 && !self.done(joins) {
            let short = &mut short_buf[..count - 1];
            short.copy_from_slice(&word[1..]);
            for at in 0..count {
                if at > 0 {
                    if word[at] == word[at - 1] {
                        continue;
                    }
                    short[at - 1] = word[at - 1];
                }
                let hash = Hash(
                    prefix[at]
                        .wrapping_mul(pow[count - 1 - at])
                        .wrapping_add(suffix[at + 1]),
                );
                self.offer(short, hash, joins);
            }
        }

        let inserted = &mut inserted_buf[..=count];
        for &letter in letters {
            if self.done(joins) {
                break;
            }
            inserted[..count].copy_from_slice(word);
            inserted[count] = letter;
            let term = u64::from(letter) + 1;
            for at in (0..=count).rev() {
                if self.done(joins) {
                    break;
                }
                if at < count {
                    if word[at] == letter {
                        continue;
                    }
                    inserted[at + 1] = word[at];
                    inserted[at] = letter;
                }
                let hash = Hash(ins_base[at].wrapping_add(term.wrapping_mul(pow[count + 1 - at])));
                self.offer(inserted, hash, joins);
            }
        }

        for at in 0..count {
            if self.done(joins) {
                break;
            }
            let moved = word[at];
            if at >= 2 {
                probe[0] = moved;
                probe[1..=at].copy_from_slice(&word[..at]);
                let mut hash = Hash(
                    (u64::from(moved) + 1)
                        .wrapping_mul(pow[count])
                        .wrapping_add(prefix[at].wrapping_mul(pow[count - 1 - at]))
                        .wrapping_add(suffix[at + 1]),
                );
                for target in 0..at - 1 {
                    if self.done(joins) {
                        break;
                    }
                    self.offer(probe, hash, joins);
                    if target + 1 < at - 1 {
                        let next_letter = probe[target + 1];
                        probe.swap(target, target + 1);
                        hash = swap_hash(
                            hash,
                            moved,
                            next_letter,
                            pow[count - target],
                            pow[count - target - 1],
                        );
                    }
                }
                probe[..=at].copy_from_slice(&word[..=at]);
            }
            if at + 2 < count && !self.done(joins) {
                probe[at] = word[at + 1];
                probe[at + 1] = word[at + 2];
                probe[at + 2] = moved;
                let mut hash = sub_hash(base_hash, moved, word[at + 1], pow[count - at]);
                hash = sub_hash(hash, word[at + 1], word[at + 2], pow[count - at - 1]);
                hash = sub_hash(hash, word[at + 2], moved, pow[count - at - 2]);
                for target in (at + 2)..count {
                    if self.done(joins) {
                        break;
                    }
                    self.offer(probe, hash, joins);
                    if target + 1 < count {
                        let next_letter = probe[target + 1];
                        probe.swap(target, target + 1);
                        hash = swap_hash(
                            hash,
                            moved,
                            next_letter,
                            pow[count - target],
                            pow[count - target - 1],
                        );
                    }
                }
                probe[at..].copy_from_slice(&word[at..]);
            }
        }

        for &letter in letters {
            if self.done(joins) {
                break;
            }
            for at in (0..count).rev() {
                if self.done(joins) {
                    break;
                }
                if word[at] == letter {
                    continue;
                }
                probe[at] = letter;
                let hash = sub_hash(base_hash, word[at], letter, pow[count - at]);
                self.offer(probe, hash, joins);
                probe[at] = word[at];
            }
        }

        for at in 0..count.saturating_sub(4) {
            if self.done(joins) {
                break;
            }
            if word[at] == word[at + 2] && word[at + 1] == word[at + 3] {
                let short = &mut short_buf[..count - 2];
                short[..at].copy_from_slice(&word[..at]);
                short[at..].copy_from_slice(&word[at + 2..]);
                let hash = Hash(
                    prefix[at]
                        .wrapping_mul(pow[count - 2 - at])
                        .wrapping_add(suffix[at + 2]),
                );
                self.offer(short, hash, joins);
            }
        }

        if !rules.splits || joins || count <= 2 || !self.found.is_empty() {
            return;
        }
        let pair = &mut inserted_buf[..=count];
        for at in 1..count {
            let (head, tail) = word.split_at(at);
            if head.len().min(tail.len()) <= 1 && count >= 5 {
                continue;
            }
            if !self.suits(head, Hash(prefix[at]), false)
                || !self.suits(tail, Hash(suffix[at]), false)
            {
                continue;
            }
            pair[..at].copy_from_slice(head);
            pair[at] = 0x20;
            pair[at + 1..].copy_from_slice(tail);
            let hash = Hash(ins_base[at].wrapping_add(0x21u64.wrapping_mul(pow[count + 1 - at])));
            self.offer_pair(pair, hash);
        }
    }

    fn relate(
        &mut self,
        buf: &mut Vec<u16>,
        range: Range<usize>,
        from: usize,
        depth: usize,
        joins: bool,
        turns: &mut i32,
    ) {
        *turns -= 1;
        if depth >= MOST_RELATIONS {
            return;
        }
        let len = range.len();
        let dict = self.reader.dictionary;
        for at in from..len {
            for (length, other) in dict.rules.related.others(&buf[range.start + at..range.end]) {
                if *turns <= 0 || self.left <= 0 {
                    return;
                }
                let base = buf.len();
                buf.extend_from_within(range.start..range.start + at);
                buf.extend_from_slice(other);
                buf.extend_from_within(range.start + at + length..range.end);
                let made = base..buf.len();
                let hash = Hash::of(&buf[made.clone()]);
                self.offer(&buf[made.clone()], hash, joins);
                self.relate(buf, made, at + other.len(), depth + 1, joins, turns);
                buf.truncate(base);
            }
        }
    }
}

fn cased<'a>(rules: &crate::rules::Rules, word: &'a [u16], shape: Shape) -> Cow<'a, [u16]> {
    match shape {
        Shape::Title | Shape::MixedTitle => Cow::Owned(rules.letters.title(word)),
        Shape::Upper => {
            let mut result = Vec::with_capacity(word.len());
            for &letter in word {
                if rules.checks_sharps && letter == 0xDF {
                    result.push(rules.letters.upper(0x73));
                    result.push(rules.letters.upper(0x73));
                } else {
                    result.push(rules.letters.upper(letter));
                }
            }
            Cow::Owned(result)
        }
        Shape::Lower | Shape::Mixed => Cow::Borrowed(word),
    }
}

fn sub_hash(base: Hash, old: u16, new: u16, weight: u64) -> Hash {
    Hash(
        base.0.wrapping_add(
            u64::from(new)
                .wrapping_sub(u64::from(old))
                .wrapping_mul(weight),
        ),
    )
}

fn swap_hash(base: Hash, a: u16, b: u16, pow_a: u64, pow_b: u64) -> Hash {
    Hash(
        base.0.wrapping_add(
            u64::from(b)
                .wrapping_sub(u64::from(a))
                .wrapping_mul(pow_a.wrapping_sub(pow_b)),
        ),
    )
}

fn dedup_in_place(slice: &mut [u16]) -> usize {
    if slice.is_empty() {
        return 0;
    }
    let mut write = 1usize;
    for read in 1..slice.len() {
        if slice[read] != slice[write - 1] {
            slice[write] = slice[read];
            write += 1;
        }
    }
    write
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{
        ALPHABET, EFFORT, JOINED_WORDS, LONGEST, MOST_PIECES, MOST_RELATIONS, MOST_TURNS, RESERVE,
        Suggester, WordPool, cased, sub_hash, swap_hash,
    };
    use crate::{
        dictionary::Dictionary,
        hash::{FACTOR, Hash},
        letters::Shape,
        reader::{Answer, Reader},
        similarity,
    };

    struct NaiveSuggester<'a, 'b> {
        reader: &'b mut Reader<'a>,
        found: Vec<Vec<u16>>,
        seen: HashSet<Vec<u16>>,
        tried: HashSet<Vec<u16>>,
        joined: usize,
        reserve: i64,
        left: i64,
    }

    impl<'a, 'b> NaiveSuggester<'a, 'b> {
        fn with_budget(reader: &'b mut Reader<'a>, left: i64, reserve: i64) -> Self {
            Self {
                reader,
                found: Vec::new(),
                seen: HashSet::new(),
                tried: HashSet::new(),
                joined: 0,
                reserve,
                left,
            }
        }

        fn suggestions(&mut self, source: &[u16], limit: usize, is_part: bool) -> Vec<Vec<u16>> {
            let dict = self.reader.dictionary;
            let mut word = dict.rules.input.apply(source);
            while word.last() == Some(&0x2E) {
                word.pop();
            }
            if limit == 0 || word.is_empty() || word.len() > LONGEST {
                return Vec::new();
            }
            let parts: Vec<Vec<u16>> = if is_part {
                vec![word.clone()]
            } else {
                word.split(|&c| c == 0x2D).map(ToOwned::to_owned).collect()
            };
            if parts.len() > 1 {
                let wrong = parts
                    .iter()
                    .filter(|part| !part.is_empty() && !self.works(|r| r.accepts(part)))
                    .count();
                if wrong > 1 {
                    return self.pieces(&parts, limit);
                }
            }
            let shape = dict.rules.letters.shape(&word);
            let low = dict.rules.letters.lowered(&word);
            let forms: Vec<Vec<u16>> = match shape {
                Shape::Lower => vec![word.clone()],
                Shape::Upper | Shape::Title => vec![low.clone(), word.clone()],
                Shape::Mixed | Shape::MixedTitle => vec![word.clone(), low.clone()],
            };
            let mut result: Vec<Vec<u16>> = Vec::new();
            for form in &forms {
                self.edit(form, false);
            }
            let found_copy = self.found.clone();
            self.add(&found_copy, source, &word, shape, limit, &mut result);
            if result.is_empty() && dict.rules.joins() {
                self.tried.clear();
                for form in &forms {
                    if self.joined < JOINED_WORDS {
                        self.edit(form, true);
                    }
                }
                let found_copy = self.found.clone();
                self.add(&found_copy, source, &word, shape, limit, &mut result);
            }
            if result.len() < limit
                && dict.rules.similar > 0
                && word.len() > 2
                && word.len() <= similarity::LONGEST
                && (result.is_empty() || word.len() > 4 && result.len() < 3)
            {
                self.left = self.left.max(self.reserve);
                let mut sim = similarity::nearest(dict, &low, dict.rules.similar, &self.seen);
                sim.retain(|item| self.suits(item, Hash::of(item), false));
                self.add(&sim, source, &word, shape, limit, &mut result);
            }
            if result.is_empty() {
                self.pieces(&parts, limit)
            } else {
                result
            }
        }

        fn add(
            &mut self,
            candidates: &[Vec<u16>],
            source: &[u16],
            word: &[u16],
            shape: Shape,
            limit: usize,
            result: &mut Vec<Vec<u16>>,
        ) {
            let rules = &self.reader.dictionary.rules;
            for candidate in candidates {
                if result.len() >= limit {
                    break;
                }
                let shown = rules.output.apply(&cased(rules, candidate, shape));
                if shown != source
                    && shown != word
                    && !result.contains(&shown)
                    && (candidate.contains(&0x20) || self.works(|r| r.accepts(candidate)))
                {
                    result.push(shown);
                }
            }
        }

        fn pieces(&mut self, parts: &[Vec<u16>], limit: usize) -> Vec<Vec<u16>> {
            if parts.len() <= 1 || parts.len() > MOST_PIECES || parts.iter().any(Vec::is_empty) {
                return Vec::new();
            }
            let mut result: Vec<Vec<u16>> = vec![Vec::new()];
            for (index, part) in parts.iter().enumerate() {
                let mut choices = vec![part.clone()];
                if !self.works(|r| r.accepts(part)) {
                    let budget = self.left / (parts.len() - index) as i64;
                    let mut own = NaiveSuggester::with_budget(
                        self.reader,
                        budget,
                        self.reserve / parts.len() as i64,
                    );
                    choices = own.suggestions(part, 3, true);
                    self.left -= budget - own.left;
                }
                let mut next = Vec::new();
                for head in &result {
                    for choice in &choices {
                        let mut combined = head.clone();
                        if index > 0 {
                            combined.push(0x2D);
                        }
                        combined.extend_from_slice(choice);
                        next.push(combined);
                    }
                }
                next.truncate(limit);
                result = next;
            }
            result
        }

        fn works(&mut self, question: impl FnOnce(&mut Reader<'a>) -> bool) -> bool {
            if self.left <= 0 {
                return false;
            }
            self.reader.rest();
            let before = self.reader.left;
            let answer = question(self.reader);
            self.left -= 4 + (before - self.reader.left) as i64;
            answer
        }

        fn suits(&mut self, word: &[u16], hash: Hash, joins: bool) -> bool {
            word.first() != Some(&0x2D)
                && self.works(|reader| {
                    let rules = &reader.dictionary.rules;
                    let (answer, reading) = reader.look(word, hash, false);
                    if let Some(reading) = reading {
                        let set = reader.stem(reading);
                        return !reader.has(set, rules.no_suggest)
                            && !(rules.substandard != 0 && reader.has(set, rules.substandard));
                    }
                    joins && answer == Answer::Unknown && reader.joins(word, false)
                })
        }

        fn offer(&mut self, word: Vec<u16>, joins: bool) {
            let hash = Hash::of(&word);
            if self.left <= 0
                || word.is_empty()
                || (joins && self.joined >= JOINED_WORDS)
                || !self.tried.insert(word.clone())
                || !self.suits(&word, hash, joins)
            {
                return;
            }
            if !self.seen.insert(word.clone()) {
                return;
            }
            if joins {
                self.joined += 1;
            }
            self.found.push(word);
        }

        fn offer_pair(&mut self, pair: Vec<u16>) {
            if self.left <= 0 || !self.tried.insert(pair.clone()) {
                return;
            }
            let known = self.reader.dictionary.words.contains(&pair)
                || pair
                    .split(|&c| c == 0x20)
                    .filter(|p| !p.is_empty())
                    .all(|p| self.suits(p, Hash::of(p), false));
            if known && self.seen.insert(pair.clone()) {
                self.found.push(pair);
            }
        }

        fn edit(&mut self, word: &[u16], joins: bool) {
            let count = word.len();
            let dict = self.reader.dictionary;
            let rules = &dict.rules;
            let mut letters: Vec<u16> = rules.tried.iter().copied().take(ALPHABET).collect();
            if letters.is_empty() {
                letters = word.to_vec();
                letters.sort_unstable();
                letters.dedup();
            }
            let title = rules.letters.title(word);
            let upper: Vec<u16> = word.iter().map(|&c| rules.letters.upper(c)).collect();
            for form in [title, upper] {
                if form != word {
                    self.offer(form, joins);
                }
            }
            for (entry, start) in rules.replacements.matches(word, |steps| {
                self.left -= steps;
                self.left > 0
            }) {
                let made = [
                    &word[..start],
                    &entry.to,
                    &word[start + entry.from.len()..],
                ]
                .concat();
                if made.contains(&0x20) {
                    self.offer_pair(made);
                } else {
                    self.offer(made, joins);
                }
            }
            if rules.splits && !joins && count > 2 {
                let mut pair = vec![0x20];
                pair.extend_from_slice(word);
                for at in 1..count {
                    pair.swap(at - 1, at);
                    if dict.words.contains(&pair) {
                        self.offer_pair(pair.clone());
                    }
                }
            }
            let mut turns = MOST_TURNS;
            self.relate(word, 0, 0, joins, &mut turns);
            let mut probe = word.to_vec();
            for at in 0..count.saturating_sub(1) {
                if word[at] != word[at + 1] {
                    probe.swap(at, at + 1);
                    self.offer(probe.clone(), joins);
                    if (4..=5).contains(&count) && at + 3 < count {
                        probe.swap(at + 2, at + 3);
                        self.offer(probe.clone(), joins);
                        probe.swap(at + 2, at + 3);
                    }
                    probe.swap(at, at + 1);
                }
            }
            for at in 0..count {
                for other in (at + 2)..count.min(at + 5) {
                    if word[at] != word[other] {
                        probe.swap(at, other);
                        self.offer(probe.clone(), joins);
                        probe.swap(at, other);
                    }
                }
            }
            for at in 0..count {
                let saved = probe[at];
                for (key, &ch) in rules.keys.iter().enumerate() {
                    if ch == saved {
                        if key > 0 && rules.keys[key - 1] != 0x7C {
                            probe[at] = rules.keys[key - 1];
                            self.offer(probe.clone(), joins);
                        }
                        if key + 1 < rules.keys.len() && rules.keys[key + 1] != 0x7C {
                            probe[at] = rules.keys[key + 1];
                            self.offer(probe.clone(), joins);
                        }
                    }
                }
                probe[at] = saved;
            }
            if count > 1 {
                let mut short = word[1..].to_vec();
                for at in 0..count {
                    if at > 0 {
                        short[at - 1] = word[at - 1];
                    }
                    self.offer(short.clone(), joins);
                }
            }
            for &letter in &letters {
                if self.left <= 0 {
                    break;
                }
                for at in (0..=count).rev() {
                    if self.left <= 0 {
                        break;
                    }
                    let mut inserted = word.to_vec();
                    inserted.insert(at, letter);
                    self.offer(inserted, joins);
                }
            }
            for at in 0..count {
                for target in 0..count {
                    if target.abs_diff(at) > 1 && self.left > 0 {
                        let moved = probe.remove(at);
                        probe.insert(target, moved);
                        self.offer(probe.clone(), joins);
                        let back = probe.remove(target);
                        probe.insert(at, back);
                    }
                }
            }
            for &letter in &letters {
                if self.left <= 0 {
                    break;
                }
                for at in (0..count).rev() {
                    if word[at] != letter && self.left > 0 {
                        probe[at] = letter;
                        self.offer(probe.clone(), joins);
                        probe[at] = word[at];
                    }
                }
            }
            for at in 0..count.saturating_sub(4) {
                if word[at] == word[at + 2] && word[at + 1] == word[at + 3] {
                    let mut made = word[..at].to_vec();
                    made.extend_from_slice(&word[at + 2..]);
                    self.offer(made, joins);
                }
            }
            if !rules.splits || joins || count <= 2 || !self.found.is_empty() {
                return;
            }
            for at in 1..count {
                let head = &word[..at];
                let tail = &word[at..];
                if (head.len().min(tail.len()) > 1 || count < 5)
                    && self.suits(head, Hash::of(head), false)
                    && self.suits(tail, Hash::of(tail), false)
                {
                    let mut pair = head.to_vec();
                    pair.push(0x20);
                    pair.extend_from_slice(tail);
                    self.offer_pair(pair);
                }
            }
        }

        fn relate(
            &mut self,
            word: &[u16],
            start: usize,
            depth: usize,
            joins: bool,
            turns: &mut i32,
        ) {
            *turns -= 1;
            if depth >= MOST_RELATIONS {
                return;
            }
            let dict = self.reader.dictionary;
            for at in start..word.len() {
                for (length, other) in dict.rules.related.others(&word[at..]) {
                    if *turns <= 0 || self.left <= 0 {
                        return;
                    }
                    let mut made = word[..at].to_vec();
                    made.extend_from_slice(other);
                    made.extend_from_slice(&word[at + length..]);
                    self.offer(made.clone(), joins);
                    self.relate(&made, at + other.len(), depth + 1, joins, turns);
                }
            }
        }
    }

    #[test]
    fn too_many_hyphen_parts_leave_effort_remaining() {
        let dictionary = Dictionary::read(
            b"SET UTF-8\nTRY esianrtolcdugmphbyfvkwz'\n",
            b"2\nhello\nworld\n",
        )
        .unwrap();
        let word: Vec<u16> = vec!["wrold"; 20].join("-").encode_utf16().collect();
        let mut reader = Reader::new(&dictionary);
        let mut suggester = Suggester::new(&mut reader);
        assert!(suggester.suggestions(&word, 8, false).is_empty());
        assert!(suggester.left > 0);
    }

    #[test]
    fn optimized_suggester_matches_naive_results_and_effort_exact() {
        let affixes = "SET UTF-8
TRY abcdetfghijklmnopqrsuvwxyz'
KEY qwertyuiop|asdfghjkl|zxcvbnm
NOSUGGEST !
SUBSTANDARD X
FORBIDDENWORD F
CHECKSHARPS
ICONV 1
ICONV ’ '
OCONV 1
OCONV ' ’
REP 4
REP f ph
REP ^alot$ a_lot
REP shun$ tion
REP zz _
MAP 2
MAP aáà
MAP eé
";
        let words = "30
a
lot
cat
bat
hat
hello
world
phone
station
planet
bridge
garden
café
groß
bacd
ebacd
abx
ice cream
can't
London
NASA
OpenOffice
damn/!
slang/X
forbidden/F
ab
cd
ef
aaaaab
ababab
";
        let dictionary = Dictionary::read(affixes.as_bytes(), words.as_bytes()).unwrap();
        let compound_affixes = format!("{affixes}COMPOUNDFLAG C\n");
        let compound_dict =
            Dictionary::read(compound_affixes.as_bytes(), words.as_bytes()).unwrap();
        let no_try_dict =
            Dictionary::read(b"SET UTF-8\nMAXNGRAMSUGS 0\nNOSPLITSUGS\n", words.as_bytes())
                .unwrap();
        let long64 = "a".repeat(63) + "b";
        let queries: Vec<Vec<u16>> = [
            "wrold",
            "WROLD",
            "Wrold",
            "OpenOffcie",
            "pHone",
            "alot",
            "helloworld",
            "icecream",
            "cafe",
            "GROZ",
            "abdc",
            "abecd",
            "ababx",
            "aabbccdd",
            "zz",
            "cat-wrold",
            "wrold-helllo",
            "wrold-helllo-plnet",
            "wrold--helllo",
            "stashun...",
            "damm",
            "slangx",
            "forbiddenn",
            "can’x",
            "abcdefghijabcdefghijabcdefghij",
            "zzzzzzzzzz",
            long64.as_str(),
        ]
        .into_iter()
        .map(|s| s.encode_utf16().collect())
        .chain(std::iter::once(vec![0xD800, 0x0061, 0x0062]))
        .collect();

        for dict in [&dictionary, &compound_dict, &no_try_dict] {
            for budget in [EFFORT, 4_000, 600, 120, 20] {
                for query in &queries {
                    let mut reader_fast = Reader::new(dict);
                    let mut fast =
                        Suggester::with_budget(&mut reader_fast, budget, RESERVE.min(budget));
                    let fast_out = fast.suggestions(query, 8, false);

                    let mut reader_naive = Reader::new(dict);
                    let mut naive =
                        NaiveSuggester::with_budget(&mut reader_naive, budget, RESERVE.min(budget));
                    let naive_out = naive.suggestions(query, 8, false);

                    assert_eq!(fast_out, naive_out, "budget={budget} query={query:?}");
                    assert_eq!(fast.left, naive.left, "budget={budget} query={query:?}");
                }
            }
        }
    }

    #[test]
    fn incremental_hashes_match_full_hash() {
        let word: Vec<u16> = "abcdefgh".encode_utf16().collect();
        let count = word.len();
        let mut pow = vec![1u64; count + 2];
        for i in 0..=count {
            pow[i + 1] = pow[i].wrapping_mul(FACTOR);
        }
        let mut prefix = vec![0u64; count + 1];
        for i in 0..count {
            prefix[i + 1] = prefix[i]
                .wrapping_add(u64::from(word[i]) + 1)
                .wrapping_mul(FACTOR);
        }
        let mut suffix = vec![0u64; count + 1];
        for i in (0..count).rev() {
            suffix[i] = (u64::from(word[i]) + 1)
                .wrapping_mul(pow[count - i])
                .wrapping_add(suffix[i + 1]);
        }
        let base = Hash(prefix[count]);
        assert_eq!(base.0, Hash::of(&word).0);

        for at in 0..count {
            let mut probe = word.clone();
            probe[at] = u16::from(b'z');
            assert_eq!(
                sub_hash(base, word[at], u16::from(b'z'), pow[count - at]).0,
                Hash::of(&probe).0
            );

            let mut deleted = word.clone();
            deleted.remove(at);
            let del_hash = prefix[at]
                .wrapping_mul(pow[count - 1 - at])
                .wrapping_add(suffix[at + 1]);
            assert_eq!(del_hash, Hash::of(&deleted).0);

            for other in (at + 1)..count {
                let mut swapped = word.clone();
                swapped.swap(at, other);
                assert_eq!(
                    swap_hash(base, word[at], word[other], pow[count - at], pow[count - other]).0,
                    Hash::of(&swapped).0
                );
            }
        }

        for at in 0..=count {
            let mut inserted = word.clone();
            inserted.insert(at, u16::from(b'x'));
            let ins_base = prefix[at]
                .wrapping_mul(pow[count + 1 - at])
                .wrapping_add(suffix[at]);
            let ins_hash =
                ins_base.wrapping_add((u64::from(b'x') + 1).wrapping_mul(pow[count + 1 - at]));
            assert_eq!(ins_hash, Hash::of(&inserted).0);
        }

        for at in 0..count {
            let moved = word[at];
            if at >= 2 {
                let mut probe = word.clone();
                probe[0] = moved;
                probe[1..=at].copy_from_slice(&word[..at]);
                let mut hash = Hash(
                    (u64::from(moved) + 1)
                        .wrapping_mul(pow[count])
                        .wrapping_add(prefix[at].wrapping_mul(pow[count - 1 - at]))
                        .wrapping_add(suffix[at + 1]),
                );
                for target in 0..at - 1 {
                    let mut expected = word.clone();
                    let ch = expected.remove(at);
                    expected.insert(target, ch);
                    assert_eq!(probe, expected);
                    assert_eq!(hash.0, Hash::of(&expected).0);
                    if target + 1 < at - 1 {
                        let next_letter = probe[target + 1];
                        probe.swap(target, target + 1);
                        hash = swap_hash(
                            hash,
                            moved,
                            next_letter,
                            pow[count - target],
                            pow[count - target - 1],
                        );
                    }
                }
            }
            if at + 2 < count {
                let mut probe = word.clone();
                probe[at] = word[at + 1];
                probe[at + 1] = word[at + 2];
                probe[at + 2] = moved;
                let mut hash = sub_hash(base, moved, word[at + 1], pow[count - at]);
                hash = sub_hash(hash, word[at + 1], word[at + 2], pow[count - at - 1]);
                hash = sub_hash(hash, word[at + 2], moved, pow[count - at - 2]);
                for target in (at + 2)..count {
                    let mut expected = word.clone();
                    let ch = expected.remove(at);
                    expected.insert(target, ch);
                    assert_eq!(probe, expected);
                    assert_eq!(hash.0, Hash::of(&expected).0);
                    if target + 1 < count {
                        let next_letter = probe[target + 1];
                        probe.swap(target, target + 1);
                        hash = swap_hash(
                            hash,
                            moved,
                            next_letter,
                            pow[count - target],
                            pow[count - target - 1],
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn word_pool_grows_and_clears() {
        let mut pool = WordPool::default();
        for i in 0..400u16 {
            let word = [0x61 + (i % 26), 0x61 + ((i / 26) % 26)];
            let hash = Hash::of(&word);
            assert!(pool.insert(&word, hash));
            assert!(!pool.insert(&word, hash));
        }
        assert_eq!(pool.len(), 400);
        pool.clear();
        assert!(pool.is_empty());
        let word = [0x61, 0x61];
        let hash = Hash::of(&word);
        assert!(pool.insert(&word, hash));
    }

    #[test]
    fn repeated_endings_suggester_effort_stays_bounded() {
        let rules = (0..6_000)
            .map(|i| format!("SFX A 0 a/AB [a{i}]"))
            .collect::<Vec<_>>()
            .join("\n");
        let more = (0..6_000)
            .map(|i| format!("SFX B 0 a/BA [a{i}]"))
            .collect::<Vec<_>>()
            .join("\n");
        let pairs = (0..4_000)
            .map(|i| format!("REP a {i}a"))
            .collect::<Vec<_>>()
            .join("\n");
        let affixes = format!(
            "SET UTF-8\nTRY ab\nCHECKCOMPOUNDREP\nCOMPOUNDFLAG C\nCOMPOUNDMIN 1\n\
             REP 4000\n{pairs}\nSFX A Y 6000\n{rules}\nSFX B Y 6000\n{more}\n"
        );
        let dict = Dictionary::read(affixes.as_bytes(), b"3\na/ABC\naa/ABC\naab/BC\n")
            .expect("valid dictionary");
        let mut word = vec![b'a' as u16; 60];
        word.push(0x78);
        let mut reader = Reader::new(&dict);
        let mut suggester = Suggester::new(&mut reader);
        let _ = suggester.suggestions(&word, 8, false);
        assert!(suggester.left >= -(crate::reader::EFFORT as i64) - 4);
    }
}
