use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Span {
    low: Option<i64>,
    high: Option<i64>,
}

impl Span {
    fn exact(n: i64) -> Self {
        Self { low: Some(n), high: Some(n) }
    }
    fn fitting(self) -> Self {
        if [self.low, self.high].into_iter().flatten().any(|n| i32::try_from(n).is_err()) {
            Self::default()
        } else {
            self
        }
    }
    fn neg(self) -> Self {
        Self { low: self.high.and_then(i64::checked_neg), high: self.low.and_then(i64::checked_neg) }
    }
    fn cap(self, b: Self) -> Self {
        Self { low: self.low.zip(b.low).map(|(a, b)| a.min(b)), high: self.high.into_iter().chain(b.high).min() }
    }
    fn raise(self, b: Self) -> Self {
        Self { low: self.low.into_iter().chain(b.low).max(), high: self.high.zip(b.high).map(|(a, b)| a.max(b)) }
    }
}

impl<'t, 'a> Checker<'t, 'a> {
    pub(super) fn const_int(&self, id: Id) -> Option<i64> {
        self.constant_at(id, 0)
    }
    fn constant_at(&self, id: Id, depth: usize) -> Option<i64> {
        if depth > limits::DEPTH {
            return None;
        }
        let sub = |id| self.constant_at(id, depth + 1);
        match self.tree.expressions[id].kind {
            Expr::Int(v, _) => Some(i64::from(v)),
            Expr::Name(n) => match self.lookup(n)? {
                Binding::Local(_, _, _, constant) | Binding::Global(_, _, constant) => constant,
                _ => None,
            },
            Expr::Unary("-", a) => sub(a)?.checked_neg(),
            Expr::Binary(op, a, b) => {
                let (x, y) = (sub(a)?, sub(b)?);
                if x.unsigned_abs() >= 1 << 31 || y.unsigned_abs() >= 1 << 31 {
                    return None;
                }
                match op {
                    "+" => Some(x + y),
                    "-" => Some(x - y),
                    "*" => Some(x * y),
                    "/" => x.checked_div(y),
                    "%" => x.checked_rem(y),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    pub(super) fn range(&self, id: Id) -> Option<Span> {
        self.range_at(id, 0)
    }
    fn range_at(&self, id: Id, depth: usize) -> Option<Span> {
        if depth > limits::DEPTH {
            return None;
        }
        let sub = |x| self.range_at(x, depth + 1);
        Some(match &self.tree.expressions[id].kind {
            Expr::Int(n, false) if i32::try_from(*n).is_ok() => Span::exact(i64::from(*n)),
            Expr::Name(n) => match self.lookup(n)? {
                Binding::Local(i, Type::INT, _, c) => {
                    c.map(Span::exact).or_else(|| self.ranges.get(&i).copied()).unwrap_or_default()
                }
                Binding::Global(_, Type::INT, c) => Span { low: c, high: c },
                _ => return None,
            },
            Expr::Unary("-", a) => sub(*a)?.neg().fitting(),
            Expr::Binary(op @ ("+" | "-"), a, b) => {
                let (a, b) = (sub(*a)?, sub(*b)?);
                let b = if *op == "-" { b.neg() } else { b };
                let add = |(x, y): (i64, i64)| x.checked_add(y);
                Span { low: a.low.zip(b.low).and_then(add), high: a.high.zip(b.high).and_then(add) }.fitting()
            }
            Expr::Binary(op @ ("*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>"), a, b) => {
                let (a, b) = (sub(*a)?, sub(*b)?);
                if *op == "*"
                    && a.low == a.high
                    && b.low == b.high
                    && let (Some(x), Some(y)) = (a.low, b.low)
                {
                    Span::exact(x.checked_mul(y)?).fitting()
                } else {
                    Span::default()
                }
            }
            Expr::Ternary(_, a, b) => {
                let (a, b) = (sub(*a)?, sub(*b)?);
                Span { low: a.low.zip(b.low).map(|(x, y)| x.min(y)), high: a.high.zip(b.high).map(|(x, y)| x.max(y)) }
            }
            Expr::Call("int", args) if args.len() == 1 => Span::default(),
            Expr::Call("min", args) if args.len() == 2 => sub(args[0])?.cap(sub(args[1])?),
            Expr::Call("max", args) if args.len() == 2 => sub(args[0])?.raise(sub(args[1])?),
            Expr::Call("clamp", args) if args.len() == 3 => sub(args[0])?.raise(sub(args[1])?).cap(sub(args[2])?),
            _ => return None,
        })
    }
    fn mentions(&self, id: Id, name: &str) -> bool {
        let mut pending = vec![id];
        while let Some(n) = pending.pop() {
            match &self.tree.expressions[n].kind {
                Expr::Name(s) if *s == name => return true,
                Expr::Member(a, _) | Expr::Unary(_, a) => pending.push(*a),
                Expr::Index(a, b) | Expr::Binary(_, a, b) => pending.extend([*a, *b]),
                Expr::Ternary(a, b, c) => pending.extend([*a, *b, *c]),
                Expr::Call(_, args) | Expr::List(args) => pending.extend(args),
                Expr::Method(a, _, args) => {
                    pending.push(*a);
                    pending.extend(args);
                }
                _ => {}
            }
        }
        false
    }

    fn comparison(&self, cond: Id, name: &str) -> Option<(&'a str, Id)> {
        let Expr::Binary(op, a, b) = self.tree.expressions[cond].kind else { return None };
        let reverse = match op {
            "<" => ">",
            "<=" => ">=",
            ">" => "<",
            ">=" => "<=",
            "!=" => "!=",
            _ => return None,
        };
        let named = |i: Id| matches!(self.tree.expressions[i].kind,Expr::Name(n) if n==name);
        if named(a) && !self.mentions(b, name) {
            Some((op, b))
        } else if named(b) && !self.mentions(a, name) {
            Some((reverse, a))
        } else {
            None
        }
    }

    fn most(&self, cond: Id, name: &str, start: i64, step: i64) -> Option<i64> {
        let mut result = None;
        let mut pending = vec![cond];
        while let Some(id) = pending.pop() {
            if let Expr::Binary("&&", a, b) = self.tree.expressions[id].kind {
                pending.extend([a, b]);
                continue;
            }
            if let Some((op, limit)) = self.comparison(id, name)
                && let Some(range) = self.range(limit)
                && let Some(bound) = if step > 0 { range.high } else { range.low }
                && op != "!="
                && let Some(count) = count(op, start, bound, step)
            {
                result = Some(result.map_or(count, |old: i64| old.min(count)));
            }
        }
        result
    }
    pub(super) fn for_loop(&mut self, initial: Id, cond: Id, step: Id, body: Id, loc: Location) -> Result<Vec<S>> {
        let shape =
            || loc.error("a for loop declares its counter and moves it by a constant: for (int i = 0; i < n; i++)");
        let Stmt::Declare(ty, _, decls) = &self.tree.statements[initial].kind else { return Err(shape()) };
        let ty = type_name(ty).filter(|t| matches!(*t, Type::INT | Type::UINT)).ok_or_else(shape)?;
        let [d] = decls.as_slice() else { return Err(shape()) };
        let init = d.value.filter(|_| d.size.is_none()).ok_or_else(shape)?;
        let target = |id: Id| matches!(self.tree.expressions[id].kind,Expr::Name(n) if n==d.name);
        let delta = match self.tree.statements[step].kind {
            Stmt::Step(i, n) if target(i) => i64::from(n),
            Stmt::Assign(i, op @ ("+=" | "-="), v) if target(i) => {
                let n = self.const_int(v).filter(|&n| n != 0).ok_or_else(shape)?;
                if op == "+=" { n } else { -n }
            }
            _ => return Err(shape()),
        };
        let bounds = || loc.error("loop bounds are out of range");
        let mut out = vec![];
        let mut inner = vec![];
        let (slot, counter, start, step, count) = if let Some(start) = self.const_int(init)
            && let Some((op, limit)) = self.comparison(cond, d.name)
            && let Some(bound) = self.const_int(limit)
        {
            let n = count(op, start, bound, delta).ok_or_else(|| {
                self.at(cond).error("this for loop never ends or never runs; count towards its bound")
            })?;
            if ty == Type::UINT && start < 0 {
                return Err(self.at(init).error("a uint counter starts at 0 or more"));
            }
            if n > limits::LOOP_ITERATIONS as i64 {
                return Err(loc.error(format!("a for loop runs at most 1024 times; this one runs {n}")));
            }
            if self.iterations * n.max(1) as usize > limits::NESTED_ITERATIONS {
                return Err(loc.error("nested for loops run at most 65536 times in all"));
            }
            let begin = i32::try_from(start).map_err(|_| bounds())?;
            let step = i32::try_from(delta).map_err(|_| bounds())?;
            i32::try_from(start + n * delta).map_err(|_| bounds())?;
            let slot = self.allocate(ty, d.loc)?;
            let last = start + (n - 1).max(0) * delta;
            if ty == Type::INT {
                self.ranges.insert(slot, Span { low: Some(start.min(last)), high: Some(start.max(last)) });
            }
            (slot, slot, begin, step, n as usize)
        } else {
            let known = if ty == Type::INT {
                self.range(init)
                    .and_then(|s| if delta > 0 { s.low } else { s.high })
                    .and_then(|x| self.most(cond, d.name, x, delta))
            } else {
                None
            };
            let n = known.unwrap_or(limits::LOOP_ITERATIONS as i64);
            if n > limits::LOOP_ITERATIONS as i64 {
                return Err(loc.error(format!("a for loop runs at most 1024 times; this one can run {n}")));
            }
            if n as usize > limits::NESTED_ITERATIONS / self.iterations {
                return Err(loc.error("nested for loops run at most 65536 times in all; give this one a smaller bound, as in int n = min(count, 8)"));
            }
            if delta.unsigned_abs() > i32::MAX as u64 / limits::LOOP_ITERATIONS as u64 {
                return Err(bounds());
            }
            let first = self.allocate(ty, d.loc)?;
            let counter = self.allocate(Type::INT, d.loc)?;
            let slot = self.allocate(ty, d.loc)?;
            let value = self.convert(init, ty)?;
            out.append(&mut self.held);
            out.push(S::Assign(first, vec![], value));
            let moved = E::Binary(Binary::Multiply, Box::new(E::Local(counter)), Box::new(E::Int(delta as i32)));
            let moved = if ty == Type::UINT { E::Convert(Scalar::Uint, Box::new(moved)) } else { moved };
            inner.push(S::Assign(slot, vec![], E::Binary(Binary::Add, Box::new(E::Local(first)), Box::new(moved))));
            (slot, counter, 0, 1, n.max(1) as usize)
        };
        self.scopes.push(HashMap::new());
        self.loop_slots.insert(slot);
        self.iterations *= count.max(1);
        self.bind(d.name, Binding::Local(slot, ty, true, None), d.loc)?;
        if slot != counter {
            let test = self.condition(cond)?;
            inner.append(&mut self.held);
            inner.push(S::Branch(test, Vec::new(), vec![S::Exit]));
        }
        self.level += 1;
        self.measure(&inner, loc);
        self.level -= 1;
        inner.extend(self.nested(body)?);
        self.iterations /= count.max(1);
        self.loop_slots.remove(&slot);
        self.scopes.pop();
        out.push(S::Loop { slot: counter, start, count, step, body: inner });
        Ok(out)
    }
}

fn count(op: &str, start: i64, bound: i64, step: i64) -> Option<i64> {
    let distance = i128::from(bound) - i128::from(start);
    let delta = i128::from(step);
    let span = distance * delta.signum();
    let by = delta.abs();
    let n = match op {
        "<" if delta > 0 => (span.max(0) + by - 1) / by,
        ">" if delta < 0 => (span.max(0) + by - 1) / by,
        "<=" if delta > 0 => {
            if span < 0 {
                0
            } else {
                span / by + 1
            }
        }
        ">=" if delta < 0 => {
            if span < 0 {
                0
            } else {
                span / by + 1
            }
        }
        "!=" if span >= 0 && span % by == 0 => span / by,
        _ => return None,
    };
    i64::try_from(n).ok()
}
