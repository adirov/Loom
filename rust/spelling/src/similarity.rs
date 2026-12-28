#[cfg(test)]
use std::collections::HashSet;

use crate::{
    dictionary::Dictionary,
    hash::Hash,
    letters::Letters,
    suggestions::WordPool,
    words::{LetterGroup, SUB_BUCKETS, Words, bigram_bit},
};

const MOST_ROOTS: usize = 80;
const MOST_FORMS: i32 = 6_000;
const EFFORT: i32 = 3_000_000;
pub(crate) const LONGEST: usize = 48;
const STACK_WIDTH: usize = 64;
const DELTAS: [isize; 12] = [0, -1, 1, -2, -3, 2, -4, -5, 3, -6, -7, -8];

pub(crate) trait Excluded {
    fn is_empty(&self) -> bool;
    fn contains_word(&self, word: &[u16], hash: Hash) -> bool;
}

impl Excluded for WordPool {
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn contains_word(&self, word: &[u16], hash: Hash) -> bool {
        self.contains(word, hash)
    }
}

#[cfg(test)]
impl Excluded for HashSet<Vec<u16>> {
    fn is_empty(&self) -> bool {
        HashSet::is_empty(self)
    }

    fn contains_word(&self, word: &[u16], _hash: Hash) -> bool {
        self.contains(word)
    }
}

pub(crate) fn nearest<U: Excluded>(
    dictionary: &Dictionary,
    wanted: &[u16],
    limit: usize,
    unlike: &U,
) -> Vec<Vec<u16>> {
    if limit == 0 || wanted.is_empty() {
        return Vec::new();
    }
    let reach = ((wanted.len() + 1) / 3).clamp(1, 4);
    let mut wanted_mask = 0u64;
    for &letter in wanted {
        wanted_mask |= 1u64 << (letter & 63);
    }
    let mut search = Search {
        dictionary,
        wanted,
        wanted_mask,
        limit,
        reach,
        unlike,
        best: Vec::with_capacity(limit.min(64)),
        seen: WordPool::default(),
        left: MOST_FORMS,
        rows: Vec::new(),
        lowered: Vec::new(),
        word_buf: [0; STACK_WIDTH],
        row_a: [0; STACK_WIDTH + 1],
        row_b: [0; STACK_WIDTH + 1],
        row_c: [0; STACK_WIDTH + 1],
    };
    search.run()
}

struct Search<'a, U> {
    dictionary: &'a Dictionary,
    wanted: &'a [u16],
    wanted_mask: u64,
    limit: usize,
    reach: usize,
    unlike: &'a U,
    best: Vec<(u32, i32)>,
    seen: WordPool,
    left: i32,
    rows: Vec<i32>,
    lowered: Vec<u16>,
    word_buf: [u16; STACK_WIDTH],
    row_a: [i32; STACK_WIDTH + 1],
    row_b: [i32; STACK_WIDTH + 1],
    row_c: [i32; STACK_WIDTH + 1],
}

impl<U: Excluded> Search<'_, U> {
    fn fits(&self, length: usize) -> bool {
        length.abs_diff(self.wanted.len()) <= self.reach
    }

    #[inline(always)]
    fn saturated(&self) -> bool {
        self.best.len() == self.limit && self.best.last().is_some_and(|&(_, cost)| cost == 0)
    }

    fn run(&mut self) -> Vec<Vec<u16>> {
        let rules = &self.dictionary.rules;
        let words = &self.dictionary.words;
        let flags = &self.dictionary.flags;
        let trees = [&rules.suffixes, &rules.prefixes];
        let mut work = EFFORT;
        let mut root_word = Vec::new();
        let mut form = Vec::new();
        let has_affixes =
            !rules.suffixes.affixes.is_empty() || !rules.prefixes.affixes.is_empty();
        'roots: for root in roots(self.dictionary, self.wanted) {
            words.copy_letters(root, &mut root_word);
            self.offer(&root_word);
            if self.left <= 0 || self.saturated() {
                break;
            }
            if !has_affixes {
                continue;
            }
            for &flag in flags.flags(words.flags(root)) {
                for tree in trees {
                    for &index in tree.of_flag(flag) {
                        work -= 1;
                        if work <= 0 {
                            break 'roots;
                        }
                        let strip = tree.stripped(index).len();
                        let add = tree.added(index).len();
                        if root_word.len() < strip
                            || !self.fits(root_word.len() - strip + add)
                            || !tree.append(index, &root_word, &mut form)
                        {
                            continue;
                        }
                        self.offer(&form);
                        if self.left <= 0 || self.saturated() {
                            break 'roots;
                        }
                    }
                }
            }
        }
        self.best
            .iter()
            .map(|&(id, _)| self.seen.get(id as usize).to_vec())
            .collect()
    }

    fn offer(&mut self, word: &[u16]) {
        self.left -= 1;
        if !self.fits(word.len()) {
            return;
        }
        let max_reach = (self.reach * 5) as i32;
        let most = if self.best.len() < self.limit {
            max_reach
        } else {
            let last = self.best.last().map_or(0, |&(_, cost)| cost);
            max_reach.min((last - 1) / 2)
        };
        if (word.len().abs_diff(self.wanted.len()) * 4) as i32 > most {
            return;
        }
        let Some(cost) = self.distance(word, most) else {
            return;
        };
        let place = self
            .best
            .iter()
            .position(|&(_, current)| current > cost)
            .unwrap_or(self.best.len());
        if place >= self.limit {
            return;
        }
        let hash = Hash::of(word);
        if !self.unlike.is_empty() && self.unlike.contains_word(word, hash) {
            return;
        }
        let Some(id) = self.seen.insert_id(word, hash) else {
            return;
        };
        self.best.insert(place, (id, cost));
        if self.best.len() > self.limit {
            self.best.pop();
        }
    }

    fn distance(&mut self, raw: &[u16], limit: i32) -> Option<i32> {
        let letters = self.dictionary.rules.letters;
        let count = raw.len();
        let wanted_len = self.wanted.len();
        if count <= STACK_WIDTH {
            let mut form_mask = 0u64;
            for (slot, &letter) in self.word_buf[..count].iter_mut().zip(raw) {
                let low = letters.lower(letter);
                *slot = low;
                form_mask |= 1u64 << (low & 63);
            }
            if !passes_mask_bound(wanted_len, count, self.wanted_mask, form_mask, limit) {
                return None;
            }
            let word = &self.word_buf[..count];
            let first_penalty = if word.first() == self.wanted.first() { 0 } else { 3 };
            let (wanted, word) = trim_common(self.wanted, word);
            if wanted.is_empty() || word.is_empty() {
                let cost = (wanted.len() + word.len()) as i32 * 4;
                return (cost <= limit).then_some(cost * 2 + first_penalty);
            }
            let width = word.len() + 1;
            let cost = distance_in(
                wanted,
                word,
                limit,
                &mut self.row_a[..width],
                &mut self.row_b[..width],
                &mut self.row_c[..width],
            )?;
            return Some(cost * 2 + first_penalty);
        }
        self.lowered.clear();
        self.lowered.reserve(count);
        let mut form_mask = 0u64;
        for &letter in raw {
            let low = letters.lower(letter);
            self.lowered.push(low);
            form_mask |= 1u64 << (low & 63);
        }
        if !passes_mask_bound(wanted_len, count, self.wanted_mask, form_mask, limit) {
            return None;
        }
        let first_penalty = if self.lowered.first() == self.wanted.first() {
            0
        } else {
            3
        };
        let (wanted, word) = trim_common(self.wanted, &self.lowered);
        if wanted.is_empty() || word.is_empty() {
            let cost = (wanted.len() + word.len()) as i32 * 4;
            return (cost <= limit).then_some(cost * 2 + first_penalty);
        }
        let width = word.len() + 1;
        if self.rows.len() < width * 3 {
            self.rows.resize(width * 3, 0);
        }
        let (curr, rest) = self.rows.split_at_mut(width);
        let (next, before) = rest.split_at_mut(width);
        let cost = distance_in(wanted, word, limit, &mut before[..width], curr, next)?;
        Some(cost * 2 + first_penalty)
    }
}

#[inline(always)]
fn passes_mask_bound(
    wanted_len: usize,
    word_len: usize,
    wanted_mask: u64,
    form_mask: u64,
    limit: i32,
) -> bool {
    let strange = (form_mask & !wanted_mask).count_ones() as i32;
    let missing = (wanted_mask & !form_mask).count_ones() as i32;
    let lb = if wanted_len >= word_len {
        let diff = (wanted_len - word_len) as i32;
        (diff * 4 + strange * 5).max(diff * 4 + (missing - diff).max(0) * 5)
    } else {
        let diff = (word_len - wanted_len) as i32;
        (diff * 4 + missing * 5).max(diff * 4 + (strange - diff).max(0) * 5)
    };
    lb <= limit
}

#[inline(always)]
fn trim_common<'a>(wanted: &'a [u16], word: &'a [u16]) -> (&'a [u16], &'a [u16]) {
    let mut head = 0;
    let max_head = wanted.len().min(word.len());
    while head < max_head && wanted[head] == word[head] {
        head += 1;
    }
    let mut w_end = wanted.len();
    let mut o_end = word.len();
    while w_end > head && o_end > head && wanted[w_end - 1] == word[o_end - 1] {
        w_end -= 1;
        o_end -= 1;
    }
    (&wanted[head..w_end], &word[head..o_end])
}

fn distance_in<'a>(
    wanted: &[u16],
    word: &[u16],
    limit: i32,
    mut before: &'a mut [i32],
    mut curr: &'a mut [i32],
    mut next: &'a mut [i32],
) -> Option<i32> {
    let word_count = word.len();
    for (j, cell) in curr.iter_mut().enumerate().take(word_count + 1) {
        *cell = (j * 4) as i32;
    }
    let mut prev_wanted = 0u16;
    for (i, &letter) in wanted.iter().enumerate() {
        let mut least = ((i + 1) * 4) as i32;
        next[0] = least;
        let mut left = least;
        let mut prev_other = 0u16;
        for (j, &other) in word.iter().enumerate() {
            let sub = curr[j] + if letter == other { 0 } else { 5 };
            let del = curr[j + 1] + 4;
            let ins = left + 4;
            let mut cost = sub.min(del).min(ins);
            if i > 0 && j > 0 && letter == prev_other && prev_wanted == other {
                cost = cost.min(before[j - 1] + 4);
            }
            next[j + 1] = cost;
            left = cost;
            least = least.min(cost);
            prev_other = other;
        }
        if least > limit + 5 {
            return None;
        }
        prev_wanted = letter;
        std::mem::swap(&mut before, &mut curr);
        std::mem::swap(&mut curr, &mut next);
    }
    let cost = curr[word_count];
    if cost > limit {
        return None;
    }
    Some(cost)
}

struct Query<'a> {
    letters: &'a Letters,
    unique: Vec<u16>,
    slot_letter: [u16; 64],
    slot_place: [u32; 64],
    page_base: u16,
    page_fast: [u8; 128],
    page_wide: [u32; 128],
    page_byte: [u8; 256],
    follows_fast: [u64; 64],
    follows_wide: Vec<u64>,
    goal: Vec<u32>,
    mask: u64,
    wanted_bigrams: u64,
}

impl<'a> Query<'a> {
    fn new(letters: &'a Letters, wanted: &[u16], for_bytes: bool) -> Self {
        let wanted_count = wanted.len();
        let mut unique = Vec::with_capacity(wanted_count);
        let mut slot_letter = [0u16; 64];
        let mut slot_place = [0u32; 64];
        let mut goal = Vec::with_capacity(wanted_count);
        let mut mask = 0u64;
        let mut wanted_bigrams = 0u64;
        for (i, &letter) in wanted.iter().enumerate() {
            let bit = usize::from(letter & 63);
            mask |= 1u64 << bit;
            if i > 0 {
                wanted_bigrams |= bigram_bit(wanted[i - 1], letter);
            }
            let place = if let Some(found) = unique.iter().position(|&item| item == letter) {
                found + 1
            } else {
                unique.push(letter);
                let place = unique.len();
                if slot_place[bit] == 0 {
                    slot_letter[bit] = letter;
                    slot_place[bit] = place as u32;
                }
                place
            };
            goal.push(place as u32);
        }
        let fast = unique.len() < 64;
        let mut follows_fast = [0u64; 64];
        let mut follows_wide = if fast {
            Vec::new()
        } else {
            vec![0u64; unique.len() + 1]
        };
        for pair in goal.windows(2) {
            if let Some(bit) = 1u64.checked_shl(pair[1]) {
                if fast {
                    follows_fast[pair[0] as usize] |= bit;
                } else {
                    follows_wide[pair[0] as usize] |= bit;
                }
            }
        }
        let page_base = wanted[0] & 0xFF80;
        let mut query = Self {
            letters,
            unique,
            slot_letter,
            slot_place,
            page_base,
            page_fast: [0; 128],
            page_wide: [0; 128],
            page_byte: [0; 256],
            follows_fast,
            follows_wide,
            goal,
            mask,
            wanted_bigrams,
        };
        if for_bytes && fast {
            for byte in 0..256u16 {
                query.page_byte[usize::from(byte)] = query.slow_place_of(byte) as u8;
            }
        } else {
            for offset in 0..128u16 {
                let place = query.slow_place_of(page_base.wrapping_add(offset));
                if fast {
                    query.page_fast[usize::from(offset)] = place as u8;
                } else {
                    query.page_wide[usize::from(offset)] = place as u32;
                }
            }
        }
        query
    }

    #[inline(always)]
    fn slow_place_of(&self, raw: u16) -> usize {
        let letter = self.letters.lower(raw);
        let bit = usize::from(letter & 63);
        if self.mask & (1u64 << bit) == 0 {
            return 0;
        }
        if self.slot_letter[bit] == letter {
            return self.slot_place[bit] as usize;
        }
        self.unique
            .iter()
            .position(|&item| item == letter)
            .map_or(0, |index| index + 1)
    }

    #[inline(always)]
    fn place_of<const FAST: bool>(&self, raw: u16) -> usize {
        let delta = raw.wrapping_sub(self.page_base);
        if delta < 128 {
            if FAST {
                usize::from(self.page_fast[usize::from(delta)])
            } else {
                self.page_wide[usize::from(delta)] as usize
            }
        } else {
            self.slow_place_of(raw)
        }
    }

    #[inline(always)]
    fn score_bytes_no_prefix(&self, word: &[u8], pen: i32) -> i32 {
        let mut last = usize::from(self.page_byte[usize::from(word[0])]);
        let mut score = 0i32;
        for &raw in &word[1..] {
            let place = usize::from(self.page_byte[usize::from(raw)]);
            score += i32::from((self.follows_fast[last & 63] >> place) & 1 != 0) * 3;
            last = place;
        }
        score * 4 - pen
    }

    #[inline(always)]
    fn score_bytes(&self, word: &[u8], length: usize, pen: i32) -> i32 {
        let first_goal = self.goal[0] as usize;
        let mut last = usize::from(self.page_byte[usize::from(word[0])]);
        if last != first_goal {
            return self.score_bytes_no_prefix(word, pen);
        }
        let mut score = 1i32;
        let mut same = length.min(self.goal.len());
        for (offset, &raw) in word.iter().enumerate().skip(1) {
            let place = usize::from(self.page_byte[usize::from(raw)]);
            score += i32::from((self.follows_fast[last & 63] >> place) & 1 != 0) * 3;
            last = place;
            if offset < same {
                if place == self.goal[offset] as usize {
                    score += 1;
                } else {
                    same = 0;
                }
            }
        }
        score * 4 - pen
    }

    #[inline(always)]
    fn score_word_no_prefix<const FAST: bool>(&self, word: &[u16], pen: i32) -> i32 {
        let mut last = self.place_of::<FAST>(word[0]);
        let mut score = 0i32;
        for &raw in &word[1..] {
            let place = self.place_of::<FAST>(raw);
            let matched = if FAST {
                (self.follows_fast[last & 63] >> place) & 1 != 0
            } else {
                self.follows_wide[last]
                    .checked_shr(place as u32)
                    .is_some_and(|bits| bits & 1 != 0)
            };
            score += i32::from(matched) * 3;
            last = place;
        }
        score * 4 - pen
    }

    #[inline(always)]
    fn score_word<const FAST: bool>(&self, word: &[u16], length: usize, pen: i32) -> i32 {
        let first_goal = self.goal[0] as usize;
        let mut last = self.place_of::<FAST>(word[0]);
        if last != first_goal {
            return self.score_word_no_prefix::<FAST>(word, pen);
        }
        let mut score = 1i32;
        let mut same = length.min(self.goal.len());
        for (offset, &raw) in word.iter().enumerate().skip(1) {
            let place = self.place_of::<FAST>(raw);
            let matched = if FAST {
                (self.follows_fast[last & 63] >> place) & 1 != 0
            } else {
                self.follows_wide[last]
                    .checked_shr(place as u32)
                    .is_some_and(|bits| bits & 1 != 0)
            };
            score += i32::from(matched) * 3;
            last = place;
            if offset < same {
                if place == self.goal[offset] as usize {
                    score += 1;
                } else {
                    same = 0;
                }
            }
        }
        score * 4 - pen
    }
}

fn roots(dictionary: &Dictionary, wanted: &[u16]) -> Vec<u32> {
    if wanted.is_empty() {
        return Vec::new();
    }
    let first_sub = usize::from(wanted[0] & 31);
    let is_bytes = dictionary.words.is_bytes();
    let query = Query::new(dictionary.rules.letters, wanted, is_bytes);
    if query.unique.len() < 64 {
        if is_bytes {
            rank_roots::<true, true>(&dictionary.words, &query, first_sub)
        } else {
            rank_roots::<true, false>(&dictionary.words, &query, first_sub)
        }
    } else {
        rank_roots::<false, false>(&dictionary.words, &query, first_sub)
    }
}

struct RootHeap {
    ranked: [u64; MOST_ROOTS],
    count: usize,
    floor: i32,
    floor_word: u32,
}

impl RootHeap {
    fn new() -> Self {
        Self {
            ranked: [0; MOST_ROOTS],
            count: 0,
            floor: 0,
            floor_word: u32::MAX,
        }
    }

    #[inline(always)]
    fn push(&mut self, score: i32, index: u32) -> bool {
        if score <= self.floor
            && (self.count < MOST_ROOTS || score < self.floor || index >= self.floor_word)
        {
            return false;
        }
        let key = pack(score, index);
        if self.count < MOST_ROOTS {
            self.ranked[self.count] = key;
            self.count += 1;
            if self.count < MOST_ROOTS {
                return false;
            }
            for start in (0..MOST_ROOTS / 2).rev() {
                sift_down(&mut self.ranked, start);
            }
        } else {
            self.ranked[0] = key;
            sift_down(&mut self.ranked, 0);
        }
        self.floor_word = unpack_word(self.ranked[0]);
        let next_floor = unpack_score(self.ranked[0]);
        if next_floor == self.floor {
            return false;
        }
        self.floor = next_floor;
        true
    }
}

fn rank_roots<const FAST: bool, const BYTES: bool>(
    words: &Words,
    query: &Query<'_>,
    first_sub: usize,
) -> Vec<u32> {
    let wanted_count = query.goal.len();
    let similar = &words.similar;
    let max_stored_len = (similar.buckets.len().saturating_sub(1) / SUB_BUCKETS).saturating_sub(1);
    let wanted_sub_mask = (query.mask | (query.mask >> 32)) as u32;
    let mut heap = RootHeap::new();
    for delta in DELTAS {
        let length = wanted_count as isize + delta;
        if length < 1 || length as usize > max_stored_len {
            continue;
        }
        let length = length as usize;
        let bucket = length * SUB_BUCKETS + first_sub;
        let pen = (delta.unsigned_abs() * 2 + delta.max(0) as usize * 2) as i32;
        scan_range::<FAST, BYTES, true, false>(words, query, length, pen, bucket, &mut heap);
    }
    for delta in DELTAS {
        let length = wanted_count as isize + delta;
        if length < 1 || length as usize > max_stored_len {
            continue;
        }
        let length = length as usize;
        let pen = (delta.unsigned_abs() * 2 + delta.max(0) as usize * 2) as i32;
        if needed_bigrams_no_prefix(heap.floor.max(1), pen) > length - 1 {
            continue;
        }
        let base = length * SUB_BUCKETS;
        let mut active = wanted_sub_mask & !(1u32 << first_sub);
        while active != 0 {
            let sub = active.trailing_zeros() as usize;
            active &= active - 1;
            scan_range::<FAST, BYTES, false, false>(
                words,
                query,
                length,
                pen,
                base + sub,
                &mut heap,
            );
        }
    }
    for delta in DELTAS {
        let length = wanted_count as isize + delta;
        if length < 2 || length as usize > max_stored_len {
            continue;
        }
        let length = length as usize;
        let pen = (delta.unsigned_abs() * 2 + delta.max(0) as usize * 2) as i32;
        let min_b = needed_bigrams_no_prefix(heap.floor.max(1), pen);
        if min_b > length - 2 {
            continue;
        }
        let base = length * SUB_BUCKETS;
        let mut strange = !wanted_sub_mask & !(1u32 << first_sub);
        while strange != 0 {
            let sub = strange.trailing_zeros() as usize;
            strange &= strange - 1;
            scan_range::<FAST, BYTES, false, true>(
                words,
                query,
                length,
                pen,
                base + sub,
                &mut heap,
            );
            if needed_bigrams_no_prefix(heap.floor.max(1), pen) > length - 2 {
                break;
            }
        }
    }
    heap.ranked[..heap.count].sort_unstable_by(|a, b| b.cmp(a));
    heap.ranked[..heap.count]
        .iter()
        .map(|&key| unpack_word(key))
        .collect()
}

struct BucketSlice<'a> {
    words: &'a Words,
    query: &'a Query<'a>,
    length: usize,
    pen: i32,
    letters_hi: &'a [u32],
    letters_lo: &'a [u32],
    bigrams: &'a [u64],
    ids: &'a [u32],
}

fn scan_range<const FAST: bool, const BYTES: bool, const WITH_PREFIX: bool, const STRANGE_FIRST: bool>(
    words: &Words,
    query: &Query<'_>,
    length: usize,
    pen: i32,
    bucket: usize,
    heap: &mut RootHeap,
) {
    let wanted_count = query.goal.len();
    let max_possible_bigrams = length - 1;
    let max_matchable = if STRANGE_FIRST {
        max_possible_bigrams.saturating_sub(1)
    } else {
        max_possible_bigrams
    };
    let similar = &words.similar;
    let range_start = similar.buckets[bucket] as usize;
    let range_end = similar.buckets[bucket + 1] as usize;
    if range_start == range_end {
        return;
    }
    let range = range_start..range_end;
    let total = range.len();
    let slice = BucketSlice {
        words,
        query,
        length,
        pen,
        letters_hi: similar.letters_hi.get(range.clone()).unwrap_or_default(),
        letters_lo: similar.letters_lo.get(range.clone()).unwrap_or_default(),
        bigrams: &similar.bigrams[range.clone()],
        ids: &similar.words[range],
    };
    let required = |floor: i32| {
        if WITH_PREFIX {
            needed_bigrams(floor.max(1), pen, wanted_count)
        } else {
            needed_bigrams_no_prefix(floor.max(1), pen)
        }
    };
    let mut min_bigrams = required(heap.floor);
    if !similar.groups.is_empty() {
        let mut absent = (!query.mask >> 32) as u32 & similar.used_letters;
        if STRANGE_FIRST {
            absent &= !(1 << (bucket % SUB_BUCKETS));
        }
        let first = range_start / LetterGroup::WIDTH;
        let end = range_end.div_ceil(LetterGroup::WIDTH);
        for (page, group) in similar.groups[first..end].iter().enumerate() {
            if min_bigrams > max_matchable {
                break;
            }
            let candidates = group.candidates::<STRANGE_FIRST>(absent);
            for (k, mut bits) in candidates.into_iter().enumerate() {
                let base = (first + page) * LetterGroup::WIDTH + k * 64;
                while bits != 0 {
                    let at = base + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    if at < range_start || at >= range_end {
                        continue;
                    }
                    let i = at - range_start;
                    if min_bigrams > 0
                        && !passes_bigrams(
                            slice.bigrams[i],
                            query.wanted_bigrams,
                            !query.wanted_bigrams,
                            max_possible_bigrams - min_bigrams,
                        )
                    {
                        continue;
                    }
                    let id = slice.ids[i];
                    let score = score_candidate::<FAST, BYTES, WITH_PREFIX>(&slice, id);
                    if heap.push(score, id) {
                        min_bigrams = required(heap.floor);
                        if min_bigrams > max_matchable {
                            return;
                        }
                    }
                }
            }
        }
        return;
    }
    let hi_only = slice.letters_lo.is_empty();
    let mut pos = 0usize;
    while pos < total {
        if min_bigrams > max_matchable {
            break;
        }
        let max_strange = if min_bigrams == 0 {
            2
        } else {
            2.min(max_possible_bigrams - min_bigrams)
        };
        if STRANGE_FIRST && max_strange == 0 {
            break;
        }
        let max_miss = max_possible_bigrams - min_bigrams;
        let changed = if hi_only {
            match (max_strange, min_bigrams > 0) {
                (0, true) => {
                    scan_loop_hi32::<FAST, BYTES, WITH_PREFIX, 0, true>(&slice, max_miss, &mut pos, heap)
                }
                (1, true) => {
                    scan_loop_hi32::<FAST, BYTES, WITH_PREFIX, 1, true>(&slice, max_miss, &mut pos, heap)
                }
                (_, true) => {
                    scan_loop_hi32::<FAST, BYTES, WITH_PREFIX, 2, true>(&slice, max_miss, &mut pos, heap)
                }
                (0, false) => {
                    scan_loop_hi32::<FAST, BYTES, WITH_PREFIX, 0, false>(&slice, max_miss, &mut pos, heap)
                }
                (1, false) => {
                    scan_loop_hi32::<FAST, BYTES, WITH_PREFIX, 1, false>(&slice, max_miss, &mut pos, heap)
                }
                (_, false) => {
                    scan_loop_hi32::<FAST, BYTES, WITH_PREFIX, 2, false>(&slice, max_miss, &mut pos, heap)
                }
            }
        } else {
            match (max_strange, min_bigrams > 0) {
                (0, true) => {
                    scan_loop_full::<FAST, BYTES, WITH_PREFIX, 0, true>(&slice, max_miss, &mut pos, heap)
                }
                (1, true) => {
                    scan_loop_full::<FAST, BYTES, WITH_PREFIX, 1, true>(&slice, max_miss, &mut pos, heap)
                }
                (_, true) => {
                    scan_loop_full::<FAST, BYTES, WITH_PREFIX, 2, true>(&slice, max_miss, &mut pos, heap)
                }
                (0, false) => {
                    scan_loop_full::<FAST, BYTES, WITH_PREFIX, 0, false>(&slice, max_miss, &mut pos, heap)
                }
                (1, false) => {
                    scan_loop_full::<FAST, BYTES, WITH_PREFIX, 1, false>(&slice, max_miss, &mut pos, heap)
                }
                (_, false) => {
                    scan_loop_full::<FAST, BYTES, WITH_PREFIX, 2, false>(&slice, max_miss, &mut pos, heap)
                }
            }
        };
        if !changed {
            break;
        }
        min_bigrams = required(heap.floor);
    }
}

#[inline(always)]
fn passes_strange_u32<const MAX_STRANGE: u8>(mask: u32, inv_mask: u32) -> bool {
    let diff = mask & inv_mask;
    if MAX_STRANGE == 0 {
        diff == 0
    } else if MAX_STRANGE == 1 {
        diff & diff.wrapping_sub(1) == 0
    } else {
        let once = diff & diff.wrapping_sub(1);
        once & once.wrapping_sub(1) == 0
    }
}

#[inline(always)]
fn passes_strange_u64<const MAX_STRANGE: u8>(mask: u64, inv_mask: u64) -> bool {
    let diff = mask & inv_mask;
    if MAX_STRANGE == 0 {
        diff == 0
    } else if MAX_STRANGE == 1 {
        diff & diff.wrapping_sub(1) == 0
    } else {
        let once = diff & diff.wrapping_sub(1);
        once & once.wrapping_sub(1) == 0
    }
}

#[inline(always)]
fn passes_bigrams(bm: u64, wanted_bigrams: u64, inv_bigrams: u64, max_miss: usize) -> bool {
    if bm & wanted_bigrams == 0 {
        return false;
    }
    let missed = bm & inv_bigrams;
    match max_miss {
        0 => missed == 0,
        1 => missed & missed.wrapping_sub(1) == 0,
        2 => {
            let once = missed & missed.wrapping_sub(1);
            once & once.wrapping_sub(1) == 0
        }
        3 => {
            let once = missed & missed.wrapping_sub(1);
            let twice = once & once.wrapping_sub(1);
            twice & twice.wrapping_sub(1) == 0
        }
        4 => {
            let a = missed & missed.wrapping_sub(1);
            let b = a & a.wrapping_sub(1);
            let c = b & b.wrapping_sub(1);
            c & c.wrapping_sub(1) == 0
        }
        _ => missed.count_ones() <= max_miss as u32,
    }
}

#[inline(always)]
fn score_candidate<const FAST: bool, const BYTES: bool, const WITH_PREFIX: bool>(
    slice: &BucketSlice<'_>,
    word_id: u32,
) -> i32 {
    if BYTES && FAST {
        let word = slice.words.word_bytes(word_id);
        if WITH_PREFIX {
            slice.query.score_bytes(word, slice.length, slice.pen)
        } else {
            slice.query.score_bytes_no_prefix(word, slice.pen)
        }
    } else {
        let word = slice.words.word_units(word_id);
        if WITH_PREFIX {
            slice.query.score_word::<FAST>(word, slice.length, slice.pen)
        } else {
            slice.query.score_word_no_prefix::<FAST>(word, slice.pen)
        }
    }
}

fn scan_loop_hi32<
    const FAST: bool,
    const BYTES: bool,
    const WITH_PREFIX: bool,
    const MAX_STRANGE: u8,
    const CHECK_BIGRAMS: bool,
>(
    slice: &BucketSlice<'_>,
    max_miss: usize,
    pos: &mut usize,
    heap: &mut RootHeap,
) -> bool {
    let inv_hi = (!slice.query.mask >> 32) as u32;
    let wanted_bigrams = slice.query.wanted_bigrams;
    let inv_bigrams = !wanted_bigrams;
    let total = slice.letters_hi.len();
    let mut index_pos = *pos;
    while index_pos < total {
        if !passes_strange_u32::<MAX_STRANGE>(slice.letters_hi[index_pos], inv_hi) {
            index_pos += 1;
            continue;
        }
        if CHECK_BIGRAMS
            && !passes_bigrams(
                slice.bigrams[index_pos],
                wanted_bigrams,
                inv_bigrams,
                max_miss,
            )
        {
            index_pos += 1;
            continue;
        }
        let word_id = slice.ids[index_pos];
        let score = score_candidate::<FAST, BYTES, WITH_PREFIX>(slice, word_id);
        index_pos += 1;
        if heap.push(score, word_id) {
            *pos = index_pos;
            return true;
        }
    }
    *pos = index_pos;
    false
}

fn scan_loop_full<
    const FAST: bool,
    const BYTES: bool,
    const WITH_PREFIX: bool,
    const MAX_STRANGE: u8,
    const CHECK_BIGRAMS: bool,
>(
    slice: &BucketSlice<'_>,
    max_miss: usize,
    pos: &mut usize,
    heap: &mut RootHeap,
) -> bool {
    let inv_mask = !slice.query.mask;
    let wanted_bigrams = slice.query.wanted_bigrams;
    let inv_bigrams = !wanted_bigrams;
    let total = slice.letters_hi.len().min(slice.letters_lo.len());
    let mut index_pos = *pos;
    while index_pos < total {
        let mask = (u64::from(slice.letters_hi[index_pos]) << 32)
            | u64::from(slice.letters_lo[index_pos]);
        if !passes_strange_u64::<MAX_STRANGE>(mask, inv_mask) {
            index_pos += 1;
            continue;
        }
        if CHECK_BIGRAMS
            && !passes_bigrams(
                slice.bigrams[index_pos],
                wanted_bigrams,
                inv_bigrams,
                max_miss,
            )
        {
            index_pos += 1;
            continue;
        }
        let word_id = slice.ids[index_pos];
        let score = score_candidate::<FAST, BYTES, WITH_PREFIX>(slice, word_id);
        index_pos += 1;
        if heap.push(score, word_id) {
            *pos = index_pos;
            return true;
        }
    }
    *pos = index_pos;
    false
}

#[inline(always)]
fn needed_bigrams_no_prefix(need: i32, pen: i32) -> usize {
    ((need + pen + 11) / 12) as usize
}

#[inline(always)]
fn needed_bigrams(need: i32, pen: i32, wanted_count: usize) -> usize {
    let target = need + pen;
    if target <= 4 {
        return 0;
    }
    let req = ((target + 3) / 4) as usize;
    let bigrams = (req + 2) / 4;
    if bigrams < wanted_count {
        bigrams
    } else {
        (req - wanted_count + 2) / 3
    }
}

fn pack(score: i32, word: u32) -> u64 {
    ((score as u64) << 32) | u64::from(!word)
}

fn unpack_score(key: u64) -> i32 {
    (key >> 32) as i32
}

fn unpack_word(key: u64) -> u32 {
    !(key as u32)
}

fn sift_down(heap: &mut [u64], mut parent: usize) {
    let count = heap.len();
    loop {
        let left = parent * 2 + 1;
        if left >= count {
            break;
        }
        let right = left + 1;
        let pick = if right < count && heap[right] < heap[left] {
            right
        } else {
            left
        };
        if heap[pick] >= heap[parent] {
            break;
        }
        heap.swap(parent, pick);
        parent = pick;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use crate::{dictionary::Dictionary, flags::HIDDEN, similarity::nearest};

    struct Simple<'a> {
        dictionary: &'a Dictionary,
        wanted: &'a [u16],
    }

    impl Simple<'_> {
        fn nearest(&self, limit: usize, unlike: &HashSet<Vec<u16>>) -> (Vec<Vec<u16>>, i32) {
            let reach = ((self.wanted.len() + 1) / 3).clamp(1, 4);
            let mut best: Vec<(Vec<u16>, i32)> = Vec::new();
            let mut seen = unlike.clone();
            let mut left = 6_000i32;
            let mut form = Vec::new();
            let fits = |length: usize| length.abs_diff(self.wanted.len()) <= reach;
            let mut offer = |word: &[u16], left: &mut i32| {
                *left -= 1;
                if !fits(word.len()) {
                    return;
                }
                let Some(cost) = self.distance(word, (reach * 5) as i32) else {
                    return;
                };
                if !seen.insert(word.to_vec()) {
                    return;
                }
                let place = best
                    .iter()
                    .position(|&(_, current)| current > cost)
                    .unwrap_or(best.len());
                if place >= limit {
                    return;
                }
                best.insert(place, (word.to_vec(), cost));
                if best.len() > limit {
                    best.pop();
                }
            };
            let rules = &self.dictionary.rules;
            let words = &self.dictionary.words;
            let flags = &self.dictionary.flags;
            let trees = [&rules.suffixes, &rules.prefixes];
            let mut word = Vec::new();
            for root in self.roots() {
                words.copy_letters(root, &mut word);
                offer(&word, &mut left);
                for &flag in flags.flags(words.flags(root)) {
                    for tree in trees {
                        for &index in tree.of_flag(flag) {
                            if left <= 0 {
                                break;
                            }
                            let strip = tree.stripped(index).len();
                            let add = tree.added(index).len();
                            if word.len() >= strip
                                && fits(word.len() - strip + add)
                                && tree.append(index, &word, &mut form)
                            {
                                offer(&form, &mut left);
                            }
                        }
                    }
                }
                if left <= 0 {
                    break;
                }
            }
            (best.into_iter().map(|(word, _)| word).collect(), left)
        }

        fn roots(&self) -> Vec<u32> {
            let rules = &self.dictionary.rules;
            let words = &self.dictionary.words;
            let flags = &self.dictionary.flags;
            let letters: HashSet<u16> = self.wanted.iter().map(|&c| c & 63).collect();
            let pairs: HashSet<[u16; 2]> = self.wanted.windows(2).map(|w| [w[0], w[1]]).collect();
            let mut ranked: Vec<(u32, i32)> = Vec::new();
            let mut floor = 0i32;
            let mut raw = Vec::new();
            for index in 0..words.len() as u32 {
                words.copy_letters(index, &mut raw);
                let word = rules.letters.lowered(&raw);
                if word.len() > self.wanted.len() + 3
                    || word.len() + 8 < self.wanted.len()
                    || flags.contains(words.flags(index), HIDDEN)
                {
                    continue;
                }
                let strange: HashSet<u16> = word
                    .iter()
                    .map(|&c| c & 63)
                    .filter(|c| !letters.contains(c))
                    .collect();
                if strange.len() > 2 {
                    continue;
                }
                let start = word
                    .iter()
                    .zip(self.wanted)
                    .take_while(|(a, b)| a == b)
                    .count() as i32;
                let shared = word
                    .windows(2)
                    .filter(|pair| pairs.contains(&[pair[0], pair[1]]))
                    .count() as i32;
                let diff = word.len() as i32 - self.wanted.len() as i32;
                let score = (shared * 3 + start) * 4 - diff.abs() * 2 - diff.max(0) * 2;
                if score <= floor {
                    continue;
                }
                ranked.push((index, score));
                if ranked.len() >= 320 {
                    sort_ranked(&mut ranked);
                    ranked.truncate(80);
                    floor = ranked.last().map_or(0, |&(_, s)| s);
                }
            }
            sort_ranked(&mut ranked);
            ranked.truncate(80);
            ranked.into_iter().map(|(word, _)| word).collect()
        }

        fn distance(&self, raw: &[u16], limit: i32) -> Option<i32> {
            let word = self.dictionary.rules.letters.lowered(raw);
            let mut rows = vec![(0..=word.len()).map(|j| (j * 4) as i32).collect::<Vec<_>>()];
            for (i, &letter) in self.wanted.iter().enumerate() {
                let mut next = vec![((i + 1) * 4) as i32];
                for (j, &other) in word.iter().enumerate() {
                    let mut cost = (rows[i][j] + if letter == other { 0 } else { 5 })
                        .min(rows[i][j + 1] + 4)
                        .min(next[j] + 4);
                    if i > 0 && j > 0 && letter == word[j - 1] && self.wanted[i - 1] == other {
                        cost = cost.min(rows[i - 1][j - 1] + 4);
                    }
                    next.push(cost);
                }
                rows.push(next);
            }
            let cost = *rows.last()?.last()?;
            if cost > limit {
                return None;
            }
            Some(cost * 2 + if word.first() == self.wanted.first() { 0 } else { 3 })
        }
    }

    fn sort_ranked(ranked: &mut [(u32, i32)]) {
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    }

    struct Dice {
        state: u64,
    }

    impl Dice {
        fn new() -> Self {
            Self { state: 0x5EED }
        }

        fn below(&mut self, count: usize) -> usize {
            self.state = self
                .state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.state >> 33) % count as u64) as usize
        }

        fn word(&mut self, letters: &[char], min_len: usize, max_len: usize) -> String {
            let len = min_len + self.below(max_len - min_len + 1);
            (0..len).map(|_| letters[self.below(letters.len())]).collect()
        }
    }

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn compare(
        dice: &mut Dice,
        head: &str,
        alphabet: &str,
        count: usize,
        typed: usize,
    ) -> usize {
        let letters: Vec<char> = alphabet.chars().collect();
        let endings: Vec<String> = (0..5)
            .map(|_| format!("SFX S 0 {} .", dice.word(&letters, 1, 3)))
            .collect();
        let list: Vec<String> = (0..count).map(|_| dice.word(&letters, 3, 9)).collect();
        let affixes = format!("SET UTF-8\n{head}SFX S Y 5\n{}\n", endings.join("\n"));
        let word_lines: Vec<String> = list
            .iter()
            .map(|w| {
                let flag = if dice.below(2) == 0 { "" } else { "/S" };
                format!("{w}{flag}")
            })
            .collect();
        let words = format!("{count}\n{}\n", word_lines.join("\n"));
        let dictionary = Dictionary::read(affixes.as_bytes(), words.as_bytes()).unwrap();
        let mut found = 0;
        for _ in 0..typed {
            let mut mistake: Vec<char> = list[dice.below(count)].chars().collect();
            mistake.extend(dice.word(&letters, 1, 2).chars());
            let a = dice.below(mistake.len());
            let b = dice.below(mistake.len());
            mistake.swap(a, b);
            let mistake_text: String = mistake.into_iter().collect();
            let wanted = dictionary.rules.letters.lowered(&utf16(&mistake_text));
            let limit = dice.below(6);
            let simple = Simple {
                dictionary: &dictionary,
                wanted: &wanted,
            };
            let empty = HashSet::new();
            let first = simple.nearest(limit, &empty).0;
            assert_eq!(nearest(&dictionary, &wanted, limit, &empty), first);
            let known: HashSet<Vec<u16>> = first.iter().take(2).cloned().collect();
            assert_eq!(
                nearest(&dictionary, &wanted, limit, &known),
                simple.nearest(limit, &known).0
            );
            found += first.len();
        }
        found
    }

    #[test]
    fn grouped_roots_match_simple_across_partial_groups() {
        let mut dice = Dice::new();
        let alphabet: Vec<_> = "abcdeFGhijklmno-'".chars().collect();
        let mut words = String::from("32777\n");
        for _ in 0..32_777 {
            words.push_str(&dice.word(&alphabet, 4, 10));
            words.push('\n');
        }
        let dictionary = Dictionary::read(b"SET UTF-8\n", words.as_bytes()).unwrap();
        assert!(!dictionary.words.similar.groups.is_empty());
        for typo in ["abcde", "ghijjkl", "n'o-a", "eeffgghh", "zyxabcda"] {
            let wanted = utf16(typo);
            let simple = Simple {
                dictionary: &dictionary,
                wanted: &wanted,
            };
            assert_eq!(super::roots(&dictionary, &wanted), simple.roots(), "{typo}");
        }
    }

    #[test]
    fn nearest_forms_and_order_match_simple() {
        let mut dice = Dice::new();
        for _ in 0..3 {
            assert!(compare(&mut dice, "", "abst", 700, 20) > 10);
            assert!(compare(&mut dice, "", "abcdefghijklmnopABCD-'", 700, 20) > 10);
            assert!(compare(&mut dice, "", "привет", 300, 20) > 10);
        }
    }

    #[test]
    fn turkish_sharp_s_and_uncommon_case_folding_match_simple() {
        let mut dice = Dice::new();
        for head in ["", "LANG tr_TR\n"] {
            for alphabet in [
                "iIıİs",
                "ßẞsSaA",
                "KkÅåſs",
                "ếẾệỆa",
                "აᲐბᲑ",
                "\u{5FF}\u{600}\u{601}a",
                "𐐀𐐨a",
            ] {
                assert!(
                    compare(&mut dice, head, alphabet, 400, 8) > 10,
                    "{head}{alphabet}"
                );
            }
        }
    }

    #[test]
    fn word_with_three_other_letters_is_not_offered() {
        let dictionary = Dictionary::read(b"SET UTF-8\n", b"1\nabcdefghijklm\n").unwrap();
        let empty = HashSet::new();
        assert_eq!(
            nearest(&dictionary, &utf16("xbcdefyhijklm"), 1, &empty),
            vec![utf16("abcdefghijklm")]
        );
        assert!(nearest(&dictionary, &utf16("xbcdefyhijkzm"), 1, &empty).is_empty());
    }

    #[test]
    fn limit_on_forms_is_reached_at_the_same_place() {
        let mut dice = Dice::new();
        let letters: Vec<char> = "abst".chars().collect();
        let endings: Vec<String> = (0..200)
            .map(|_| format!("SFX S 0 {} .", dice.word(&letters, 1, 3)))
            .collect();
        let list: Vec<String> = (0..200)
            .map(|_| format!("{}/S", dice.word(&letters, 4, 7)))
            .collect();
        let affixes = format!("SET UTF-8\nSFX S Y 200\n{}\n", endings.join("\n"));
        let words = format!("200\n{}\n", list.join("\n"));
        let dictionary = Dictionary::read(affixes.as_bytes(), words.as_bytes()).unwrap();
        let empty = HashSet::new();
        let mut reached = 0;
        for _ in 0..12 {
            let wanted = utf16(&dice.word(&letters, 7, 9));
            let simple = Simple {
                dictionary: &dictionary,
                wanted: &wanted,
            }
            .nearest(300, &empty);
            assert_eq!(nearest(&dictionary, &wanted, 300, &empty), simple.0);
            if simple.1 <= 0 {
                reached += 1;
            }
        }
        assert!(reached > 6);
    }

    #[test]
    fn repeated_bigrams_cross_length_ties_and_edge_lengths_match_simple() {
        let mut list = Vec::new();
        let bases = [
            "ababab", "bababa", "banana", "anana", "aaaaaa", "aaaaaaa", "aaabaa", "ababa",
            "baban", "nanana",
        ];
        for i in 0..220 {
            let base = bases[i % bases.len()];
            let tail = (if i % 2 == 0 { "a" } else { "b" }).repeat(i % 4);
            if i % 7 == 0 {
                list.push(format!("{}{tail}", base.to_uppercase()));
            } else {
                list.push(format!("{base}{tail}"));
            }
        }
        let words = format!("{}\n{}\n", list.len(), list.join("\n"));
        let dictionary = Dictionary::read(b"SET UTF-8\n", words.as_bytes()).unwrap();
        let long_query: String = (0..70)
            .map(|i| char::from_u32(0x61 + (i % 26)).unwrap())
            .collect();
        let empty = HashSet::new();
        for query in [
            "",
            "a",
            "ab",
            "ababab",
            "banana",
            "aaaaaa",
            "bababan",
            "abxaba",
            long_query.as_str(),
        ] {
            let wanted = dictionary.rules.letters.lowered(&utf16(query));
            let simple = Simple {
                dictionary: &dictionary,
                wanted: &wanted,
            };
            assert_eq!(
                nearest(&dictionary, &wanted, 8, &empty),
                simple.nearest(8, &empty).0,
                "{query}"
            );
        }
        let many: String = (0..70)
            .map(|i| char::from_u32(0x410 + i).unwrap())
            .collect();
        let many_short: String = many.chars().take(69).collect();
        let wide_words = format!("3\n{many}\n{many_short}\nAbCdEf\n");
        let wide_dict = Dictionary::read(b"SET UTF-8\n", wide_words.as_bytes()).unwrap();
        let wide_wanted = wide_dict.rules.letters.lowered(&utf16(&many));
        let simple = Simple {
            dictionary: &wide_dict,
            wanted: &wide_wanted,
        };
        assert_eq!(
            nearest(&wide_dict, &wide_wanted, 4, &empty),
            simple.nearest(4, &empty).0
        );
    }

    #[test]
    fn prefixes_and_long_unique_alphabet_match_reference() {
        let affixes = "SET UTF-8\nPFX U Y 1\nPFX U 0 un .\nSFX S Y 1\nSFX S 0 s .\n";
        let words = "3\ncreate/US\nplanet/S\nbridge/S\n";
        let dictionary = Dictionary::read(affixes.as_bytes(), words.as_bytes()).unwrap();
        let wanted = utf16("uncrates");
        let empty = HashSet::new();
        let simple = Simple {
            dictionary: &dictionary,
            wanted: &wanted,
        };
        assert_eq!(
            nearest(&dictionary, &wanted, 4, &empty),
            simple.nearest(4, &empty).0
        );
        let wide: String = (0..70)
            .map(|i| char::from_u32(0x3B1 + i).unwrap())
            .collect();
        let wide_dict = Dictionary::read(
            b"SET UTF-8\n",
            format!("2\n{wide}\n{}\n", &wide[..wide.len() - 2]).as_bytes(),
        )
        .unwrap();
        let wide_wanted = wide_dict.rules.letters.lowered(&utf16(&wide));
        assert!(!nearest(&wide_dict, &wide_wanted, 2, &empty).is_empty());
    }
}
