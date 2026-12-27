use crate::*;

pub(super) fn is_settled(p: &Program) -> bool {
    let Some((entry, functions)) = p.functions.split_last() else {
        return false;
    };
    functions.iter().all(|f| is_plain(&f.body))
        && is_plain(&entry.body)
        && returns(&entry.body, &mut vec![false; entry.locals.len()]) == Some(true)
}

fn is_plain(body: &[Stmt]) -> bool {
    body.iter().all(|s| match s {
        Stmt::Assign(_, path, e) => indices(path).all(|i| reads(i, None)) && reads(e, None),
        Stmt::Branch(c, a, b) => reads(c, None) && is_plain(a) && is_plain(b),
        Stmt::Loop { body, .. } => is_plain(body),
        Stmt::Result(e) => e.as_ref().is_none_or(|e| reads(e, None)),
        Stmt::Exit | Stmt::Skip => true,
    })
}

fn indices(path: &[PathStep]) -> impl Iterator<Item = &Expr> {
    path.iter().filter_map(|step| match step {
        PathStep::Index(i) => Some(i),
        PathStep::Swizzle(_) => None,
    })
}

fn returns(body: &[Stmt], known: &mut Vec<bool>) -> Option<bool> {
    for s in body {
        match s {
            Stmt::Assign(slot, path, e) => {
                if !indices(path).all(|i| reads(i, Some(known))) || !reads(e, Some(known)) {
                    return None;
                }
                known[*slot] |= path.is_empty();
            }
            Stmt::Branch(c, a, b) => {
                if !reads(c, Some(known)) {
                    return None;
                }
                let mut other = known.clone();
                match (returns(a, known)?, returns(b, &mut other)?) {
                    (true, true) => return Some(true),
                    (true, false) => *known = other,
                    (false, true) => {}
                    (false, false) => known.iter_mut().zip(other).for_each(|(k, o)| *k &= o),
                }
            }
            Stmt::Loop { slot, count, body, .. } => {
                known[*slot] |= *count != 0;
                returns(body, &mut known.clone())?;
            }
            Stmt::Result(e) => return e.as_ref().filter(|e| reads(e, Some(known))).map(|_| true),
            Stmt::Exit | Stmt::Skip => return Some(true),
        }
    }
    Some(false)
}

fn reads(e: &Expr, known: Option<&[bool]>) -> bool {
    match e {
        Expr::Local(i) => known.is_none_or(|known| known[*i]),
        Expr::Float(_) | Expr::Int(_) | Expr::Uint(_) | Expr::Bool(_) | Expr::Global(_) | Expr::Input(_) => true,
        Expr::Argument(a) | Expr::Unary(_, a) | Expr::Convert(_, a) | Expr::Swizzle(a, _) => reads(a, known),
        Expr::Binary(_, a, b) | Expr::Index(a, b) => reads(a, known) && reads(b, known),
        Expr::Select(c, a, b) => reads(c, known) && reads(a, known) && reads(b, known),
        Expr::Intrinsic(Intrinsic::Dfdx | Intrinsic::Dfdy | Intrinsic::Fwidth, _) => false,
        Expr::Sample(_, uv, level) => reads(uv, known) && level.as_ref().is_none_or(|e| reads(e, known)),
        Expr::Call(_, args) | Expr::Intrinsic(_, args) | Expr::Construct(_, args) => {
            args.iter().all(|a| reads(a, known))
        }
    }
}
