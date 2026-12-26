const PATTERN_LIMIT: usize = 128;
const INPUT_LIMIT: usize = 4_096;
const WORK_LIMIT: usize = 65_536;
const MAX_GROUPS: usize = 8;
const MAX_MATCHES: i64 = 64;

#[derive(Clone, Debug)]
enum Predicate {
    Scalar(u32),
    AnyExceptNewline,
    Digit(bool),
    Word(bool),
    Space(bool),
    Range(u32, u32, bool),
    Ranges(Vec<(u32, u32)>, bool),
}

impl Predicate {
    fn accepts(&self, scalar: u32) -> bool {
        match self {
            Predicate::Scalar(value) => scalar == *value,
            Predicate::AnyExceptNewline => scalar != 10 && scalar != 13,
            Predicate::Digit(inverted) => (48..=57).contains(&scalar) != *inverted,
            Predicate::Word(inverted) => {
                let word = (48..=57).contains(&scalar)
                    || (65..=90).contains(&scalar)
                    || scalar == 95
                    || (97..=122).contains(&scalar);
                word != *inverted
            }
            Predicate::Space(inverted) => (scalar == 32 || (9..=13).contains(&scalar)) != *inverted,
            Predicate::Range(lower, upper, inverted) => (*lower..=*upper).contains(&scalar) != *inverted,
            Predicate::Ranges(ranges, inverted) => {
                if ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&scalar)) {
                    !*inverted
                } else {
                    *inverted
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Repetition {
    Optional,
    ZeroOrMore,
    OneOrMore,
}

enum Node {
    Character(Predicate),
    Start,
    End,
    Sequence(Vec<Node>),
    Alternatives(Vec<Node>),
    Repeat(Box<Node>, Repetition),
    Group(usize, Box<Node>),
}

#[derive(Clone, Debug)]
enum Instruction {
    Accept,
    Character(Predicate, usize),
    Split(usize, usize),
    Start(usize),
    End(usize),
    Save(usize, usize),
}

struct Program {
    instructions: Vec<Instruction>,
    start: usize,
    slot_count: usize,
}

impl Program {
    fn new(tree: &Node, captured_groups: Option<usize>) -> Program {
        let mut program = vec![Instruction::Accept];
        let (start, slot_count) = if let Some(groups) = captured_groups {
            program.push(Instruction::Save(1, 0));
            let body = compile(tree, 1, &mut program, true);
            let start = program.len();
            program.push(Instruction::Save(0, body));
            (start, (groups.min(MAX_GROUPS) + 1) * 2)
        } else {
            (compile(tree, 0, &mut program, false), 0)
        };
        Program { instructions: program, start, slot_count }
    }
}

fn compile(node: &Node, next: usize, program: &mut Vec<Instruction>, captures: bool) -> usize {
    let instruction = match node {
        Node::Character(predicate) => Instruction::Character(predicate.clone(), next),
        Node::Start => Instruction::Start(next),
        Node::End => Instruction::End(next),
        Node::Sequence(nodes) => return nodes.iter().rev().fold(next, |n, node| compile(node, n, program, captures)),
        Node::Alternatives(nodes) => {
            let Some(last) = nodes.last() else { return next };
            let mut tail = compile(last, next, program, captures);
            for node in nodes[..nodes.len() - 1].iter().rev() {
                let branch = compile(node, next, program, captures);
                program.push(Instruction::Split(branch, tail));
                tail = program.len() - 1;
            }
            return tail;
        }
        Node::Repeat(body, repetition) => {
            if *repetition == Repetition::Optional {
                let branch = compile(body, next, program, captures);
                Instruction::Split(branch, next)
            } else {
                let looped = program.len();
                program.push(Instruction::Accept);
                let branch = compile(body, looped, program, captures);
                program[looped] = Instruction::Split(branch, next);
                return if *repetition == Repetition::OneOrMore { branch } else { looped };
            }
        }
        Node::Group(index, body) => {
            if captures && *index <= MAX_GROUPS {
                program.push(Instruction::Save(index * 2 + 1, next));
                let end_save = program.len() - 1;
                let inner = compile(body, end_save, program, captures);
                program.push(Instruction::Save(index * 2, inner));
                return program.len() - 1;
            }
            return compile(body, next, program, captures);
        }
    };
    program.push(instruction);
    program.len() - 1
}

enum ClassAtom {
    Single(u32),
    Digit,
    Word,
    Space,
}

impl ClassAtom {
    fn append(&self, ranges: &mut Vec<(u32, u32)>) {
        match self {
            ClassAtom::Single(value) => ranges.push((*value, *value)),
            ClassAtom::Digit => ranges.push((48, 57)),
            ClassAtom::Word => ranges.extend([(48, 57), (65, 90), (95, 95), (97, 122)]),
            ClassAtom::Space => ranges.extend([(9, 13), (32, 32)]),
        }
    }
}

struct Pattern {
    scalars: Vec<char>,
    index: usize,
    group_count: usize,
}

impl Pattern {
    fn new(pattern: &str) -> Pattern {
        Pattern { scalars: pattern.chars().collect(), index: 0, group_count: 0 }
    }

    fn current(&self) -> Option<char> {
        self.scalars.get(self.index).copied()
    }

    fn advance(&mut self) {
        self.index += 1;
    }

    fn expression(&mut self, depth: usize) -> Option<Node> {
        if depth > 16 {
            return None;
        }
        let mut alternatives = Vec::new();
        loop {
            let mut elements = Vec::new();
            while let Some(scalar) = self.current()
                && scalar != ')'
                && scalar != '|'
            {
                elements.push(self.atom(depth)?);
            }
            alternatives.push(Node::Sequence(elements));
            if self.current() != Some('|') {
                break;
            }
            self.advance();
        }
        Some(if alternatives.len() == 1 { alternatives.pop().unwrap() } else { Node::Alternatives(alternatives) })
    }

    fn atom(&mut self, depth: usize) -> Option<Node> {
        let scalar = self.current()?;
        self.advance();
        let node = match scalar {
            '^' => return Some(Node::Start),
            '$' => return Some(Node::End),
            '(' => {
                self.group_count += 1;
                let g = self.group_count;
                let group = self.expression(depth + 1)?;
                if self.current() != Some(')') {
                    return None;
                }
                self.advance();
                Node::Group(g, Box::new(group))
            }
            '.' => Node::Character(Predicate::AnyExceptNewline),
            '\\' => Node::Character(self.escape_predicate()?),
            '[' => {
                let inverted = self.current() == Some('^');
                if inverted {
                    self.advance();
                }
                Node::Character(self.character_class(inverted)?)
            }
            ']' | '{' | '}' | '*' | '+' | '?' => return None,
            _ => Node::Character(Predicate::Scalar(scalar as u32)),
        };
        let repetition = match self.current() {
            Some('?') => Repetition::Optional,
            Some('*') => Repetition::ZeroOrMore,
            Some('+') => Repetition::OneOrMore,
            _ => return Some(node),
        };
        self.advance();
        Some(Node::Repeat(Box::new(node), repetition))
    }

    fn character_class(&mut self, inverted: bool) -> Option<Predicate> {
        let mut ranges = Vec::new();
        while let Some(item) = self.current()
            && item != ']'
        {
            let start = self.class_item()?;
            if self.current() == Some('-') {
                let after_dash = self.index + 1;
                if after_dash < self.scalars.len() && self.scalars[after_dash] != ']' {
                    self.index = after_dash;
                    let ClassAtom::Single(low) = start else { return None };
                    let ClassAtom::Single(high) = self.class_item()? else { return None };
                    if low > high {
                        return None;
                    }
                    ranges.push((low, high));
                    continue;
                }
            }
            start.append(&mut ranges);
        }
        if self.current() != Some(']') || ranges.is_empty() {
            return None;
        }
        self.advance();
        if ranges.len() == 1 {
            let (lo, hi) = ranges[0];
            if !inverted && lo == hi {
                return Some(Predicate::Scalar(lo));
            }
            return Some(Predicate::Range(lo, hi, inverted));
        }
        Some(Predicate::Ranges(ranges, inverted))
    }

    fn class_item(&mut self) -> Option<ClassAtom> {
        let scalar = self.current()?;
        self.advance();
        if scalar == '\\' { self.escape_atom() } else { Some(ClassAtom::Single(scalar as u32)) }
    }

    fn escape_predicate(&mut self) -> Option<Predicate> {
        let scalar = self.current()?;
        match scalar {
            'D' => {
                self.advance();
                Some(Predicate::Digit(true))
            }
            'W' => {
                self.advance();
                Some(Predicate::Word(true))
            }
            'S' => {
                self.advance();
                Some(Predicate::Space(true))
            }
            _ => Some(match self.escape_atom()? {
                ClassAtom::Single(value) => Predicate::Scalar(value),
                ClassAtom::Digit => Predicate::Digit(false),
                ClassAtom::Word => Predicate::Word(false),
                ClassAtom::Space => Predicate::Space(false),
            }),
        }
    }

    fn escape_atom(&mut self) -> Option<ClassAtom> {
        let scalar = self.current()?;
        self.advance();
        match scalar {
            'd' => Some(ClassAtom::Digit),
            'w' => Some(ClassAtom::Word),
            's' => Some(ClassAtom::Space),
            'n' => Some(ClassAtom::Single(10)),
            'r' => Some(ClassAtom::Single(13)),
            't' => Some(ClassAtom::Single(9)),
            '\\' | '.' | '[' | ']' | '(' | ')' | '{' | '}' | '|' | '?' | '*' | '+' | '^' | '$' | '-' => {
                Some(ClassAtom::Single(scalar as u32))
            }
            _ => None,
        }
    }
}

fn program(pattern: &str, input: &str, captures: bool) -> Option<Program> {
    let (input_bytes, pattern_bytes) = (input.len(), pattern.len());
    if pattern_bytes > PATTERN_LIMIT
        || input_bytes > INPUT_LIMIT
        || (input_bytes + 1) * (pattern_bytes + 1) > WORK_LIMIT
    {
        return None;
    }
    let mut parser = Pattern::new(pattern);
    let tree = parser.expression(0)?;
    if parser.current().is_some() {
        return None;
    }
    let groups = parser.group_count;
    Some(Program::new(&tree, captures.then_some(groups)))
}

pub fn matches(input: &str, pattern: &str) -> Option<bool> {
    let program = program(pattern, input, false)?;
    Some(run_matches(input, &program))
}

fn run_matches(input: &str, program: &Program) -> bool {
    let start = program.start;
    let instructions = &program.instructions;
    let scalars: Vec<(usize, u32)> = input.char_indices().map(|(i, c)| (i, c as u32)).collect();
    let mut index = 0;
    if let Instruction::Character(Predicate::Scalar(value), _) = instructions[start]
        && value < 128
    {
        let Some(first) = input.bytes().position(|b| u32::from(b) == value) else { return false };
        index = scalars.partition_point(|&(offset, _)| offset < first);
    }
    let anchored = matches!(instructions[start], Instruction::Start(_));
    let mut visited = vec![usize::MAX; instructions.len()];
    let mut pending = vec![start];
    let mut next: Vec<usize> = Vec::new();
    let mut generation = 0;
    loop {
        let at_end = index == scalars.len();
        let scalar = if at_end { 0 } else { scalars[index].1 };
        while let Some(pc) = pending.pop() {
            if visited[pc] == generation {
                continue;
            }
            visited[pc] = generation;
            match &instructions[pc] {
                Instruction::Accept => return true,
                Instruction::Split(first, second) => {
                    pending.push(*first);
                    pending.push(*second);
                }
                Instruction::Start(continuation) => {
                    if index == 0 {
                        pending.push(*continuation);
                    }
                }
                Instruction::End(continuation) => {
                    if at_end {
                        pending.push(*continuation);
                    }
                }
                Instruction::Save(_, continuation) => pending.push(*continuation),
                Instruction::Character(predicate, continuation) => {
                    if !at_end && predicate.accepts(scalar) {
                        next.push(*continuation);
                    }
                }
            }
        }
        if at_end {
            break;
        }
        if anchored {
            if next.is_empty() {
                return false;
            }
        } else {
            next.push(start);
        }
        std::mem::swap(&mut pending, &mut next);
        index += 1;
        generation += 1;
    }
    false
}

pub fn extract(input: &str, pattern: &str, group: i64) -> Option<String> {
    find_all(input, pattern, 1, group)?.into_iter().next()
}

#[derive(Clone, Copy)]
struct Thread {
    pc: usize,
    slots: [i32; 4],
}

impl Thread {
    fn new(pc: usize) -> Thread {
        Thread { pc, slots: [-1; 4] }
    }
}

struct Scratch {
    current: Vec<Thread>,
    next: Vec<Thread>,
    stack: Vec<Thread>,
    visited: Vec<i64>,
    generation: i64,
    group_start_slot: usize,
}

pub fn find_all(input: &str, pattern: &str, limit: i64, group: i64) -> Option<Vec<String>> {
    if group < 0 || group as usize > MAX_GROUPS {
        return None;
    }
    let group = group as usize;
    let compiled = program(pattern, input, true)?;
    if group * 2 + 1 >= compiled.slot_count {
        return Some(Vec::new());
    }
    let scalars: Vec<char> = input.chars().collect();
    let cap = limit.clamp(1, MAX_MATCHES) as usize;
    let mut results = Vec::new();
    let mut work_remaining = WORK_LIMIT as i64;
    let mut search_from = 0;
    let result_slot = if group == 0 { 0 } else { 2 };
    let mut scratch = Scratch {
        current: Vec::new(),
        next: Vec::new(),
        stack: Vec::new(),
        visited: vec![-1; compiled.instructions.len()],
        generation: 0,
        group_start_slot: group * 2,
    };
    while search_from <= scalars.len() && results.len() < cap && work_remaining > 0 {
        let Some(matched) = search_next(&scalars, search_from, &compiled, &mut scratch, &mut work_remaining) else {
            break;
        };
        let (full_start, full_end) = (matched[0], matched[1]);
        let (g_start, g_end) = (matched[result_slot], matched[result_slot + 1]);
        let count = scalars.len() as i32;
        if g_start >= 0 && g_end >= g_start && g_end <= count {
            results.push(scalars[g_start as usize..g_end as usize].iter().collect());
        } else if group == 0 && full_start >= 0 && full_end >= full_start && full_end <= count {
            results.push(scalars[full_start as usize..full_end as usize].iter().collect());
        }
        search_from =
            if full_end > full_start { full_end as usize } else { search_from.max(full_start.max(0) as usize) + 1 };
    }
    Some(results)
}

struct Walk<'a> {
    position: usize,
    count: usize,
    program: &'a [Instruction],
    group_start_slot: usize,
    generation: i64,
}

fn add_thread(
    thread: Thread,
    walk: &Walk,
    list: &mut Vec<Thread>,
    stack: &mut Vec<Thread>,
    visited: &mut [i64],
    work_remaining: &mut i64,
) {
    stack.clear();
    stack.push(thread);
    while let Some(mut t) = stack.pop() {
        *work_remaining -= 1;
        if *work_remaining <= 0 {
            return;
        }
        if visited[t.pc] == walk.generation {
            continue;
        }
        visited[t.pc] = walk.generation;
        match &walk.program[t.pc] {
            Instruction::Split(first, second) => {
                stack.push(Thread { pc: *second, slots: t.slots });
                stack.push(Thread { pc: *first, slots: t.slots });
            }
            Instruction::Start(continuation) => {
                if walk.position == 0 {
                    t.pc = *continuation;
                    stack.push(t);
                }
            }
            Instruction::End(continuation) => {
                if walk.position == walk.count {
                    t.pc = *continuation;
                    stack.push(t);
                }
            }
            Instruction::Save(slot, continuation) => {
                let position = walk.position as i32;
                if *slot < 2 {
                    t.slots[*slot] = position;
                } else if *slot == walk.group_start_slot {
                    t.slots[2] = position;
                } else if *slot == walk.group_start_slot + 1 {
                    t.slots[3] = position;
                }
                t.pc = *continuation;
                stack.push(t);
            }
            Instruction::Accept | Instruction::Character(..) => list.push(t),
        }
    }
}

fn search_next(
    scalars: &[char],
    origin: usize,
    compiled: &Program,
    scratch: &mut Scratch,
    work_remaining: &mut i64,
) -> Option<[i32; 4]> {
    let program = &compiled.instructions;
    scratch.current.clear();
    let mut best: Option<[i32; 4]> = None;
    let count = scalars.len();
    let mut position = origin;
    while position <= count && *work_remaining > 0 {
        let start_generation = scratch.generation;
        scratch.generation += 1;
        for thread in &scratch.current {
            scratch.visited[thread.pc] = start_generation;
        }
        if best.is_none() {
            let walk = Walk {
                position,
                count,
                program,
                group_start_slot: scratch.group_start_slot,
                generation: start_generation,
            };
            add_thread(
                Thread::new(compiled.start),
                &walk,
                &mut scratch.current,
                &mut scratch.stack,
                &mut scratch.visited,
                work_remaining,
            );
        }
        if scratch.current.is_empty() {
            if position == count {
                break;
            }
            position = count;
            continue;
        }
        scratch.next.clear();
        let next_generation = scratch.generation;
        scratch.generation += 1;
        let scalar = if position < count { scalars[position] as u32 } else { 0 };
        let walk = Walk {
            position: position + 1,
            count,
            program,
            group_start_slot: scratch.group_start_slot,
            generation: next_generation,
        };
        for index in 0..scratch.current.len() {
            if *work_remaining <= 0 {
                break;
            }
            let thread = scratch.current[index];
            match &program[thread.pc] {
                Instruction::Accept => {
                    best = Some(thread.slots);
                    break;
                }
                Instruction::Character(predicate, continuation) if position < count && predicate.accepts(scalar) => {
                    add_thread(
                        Thread { pc: *continuation, slots: thread.slots },
                        &walk,
                        &mut scratch.next,
                        &mut scratch.stack,
                        &mut scratch.visited,
                        work_remaining,
                    );
                }
                _ => {}
            }
        }
        std::mem::swap(&mut scratch.current, &mut scratch.next);
        if scratch.current.is_empty() && best.is_some() {
            break;
        }
        position += 1;
    }
    best
}
