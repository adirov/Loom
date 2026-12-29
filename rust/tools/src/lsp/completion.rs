use super::{
    entries::{Entry, Kind, Parameter},
    index::{
        Index, Indexed, IndexedLibrary, Item, LIMIT, Pool, Search, cancel, pool, rank, ranked,
    },
    physics,
    server::Hints,
    symbols::{Scope, Symbols, is_comparison},
    units::{Tokens, Units, end, is_name, length, produced, start, trim},
};
use loom_compiler::{
    Builtin, EachOp, Options, Prelude, Token, TokenKind, Trust, TypeCompletion,
    libraries::Libraries,
};
use loom_strings::{canonical, equal};
use std::{
    collections::{BTreeMap, VecDeque},
    ops::Range,
    rc::Rc,
};

const COLOR_CALLS: &[&str] = &[
    "color",
    "fill",
    "background",
    "foreground",
    "tint",
    "pressColor",
    "hoverColor",
    "ripple",
    "hoverTint",
    "pressTint",
    "border",
    "borderColor",
    "offTint",
    "disabledTint",
];
const IMAGE_CALLS: &[&str] = &[
    "Image",
    "RowIcon",
    "ImageButton",
    "BarBack",
    "BarImageButton",
    "GlassButton",
    "hoverImage",
    "pressImage",
    "cancelIcon",
    "checkmark",
];
const ALIGNMENTS: &[&str] = &["leading", "center", "trailing", "top", "bottom", "stretch"];
const WEIGHTS: &[&str] = &["regular", "medium", "semibold", "bold", "heavy", "light"];
const ANCHORS: &[&str] = &[
    "center",
    "leading",
    "trailing",
    "top",
    "bottom",
    "topLeading",
    "topTrailing",
    "bottomLeading",
    "bottomTrailing",
];
const NODES_3D: &[&str] = &[
    "Mesh",
    "Light",
    "Voxels",
    "Terrain",
    "Model",
    "GlyphGrass",
    "NavGrid",
    "Particles3D",
    "Emitter3D",
    "Sprites3D",
    "Panel3D",
];

const CURSORS: &[&str] = &[
    "arrow",
    "pointingHand",
    "iBeam",
    "iBeamVertical",
    "crosshair",
    "openHand",
    "closedHand",
    "resizeLeftRight",
    "resizeUpDown",
    "resizeLeft",
    "resizeRight",
    "resizeUp",
    "resizeDown",
    "operationNotAllowed",
    "dragCopy",
    "dragLink",
    "contextualMenu",
];

#[derive(Clone, Copy, PartialEq)]
enum Context {
    Code,
    Text(usize),
    Comment,
}

struct Call {
    callee: String,
    start: usize,
    is_modifier: bool,
    argument: usize,
    label: Option<String>,
}

pub struct Help {
    pub entry: Rc<Entry>,
    pub active: i64,
}

pub type Resolve<'a> =
    &'a dyn Fn(&str, Option<&str>) -> Result<loom_compiler::ModuleSource, String>;

pub struct Data<'a> {
    pub source: &'a str,
    pub units: &'a Units,
    pub symbols: &'a Symbols,
    pub index: &'a Index,
    pub hints: &'a Hints,
    pub localized_keys: &'a dyn Fn() -> &'a [Search],
    pub trust: Trust,
    pub prelude: Option<&'a Prelude>,
    pub libraries: &'a Libraries,
    pub modules: &'a BTreeMap<String, String>,
    pub resolver: Resolve<'a>,
    pub has_modules: bool,
    pub source_id: Option<&'a str>,
    pub cursor: usize,
}

fn context(units: &Units, cursor: usize) -> Context {
    scan_context::<false>(units, cursor, |_| {})
}

fn scan_context<const SIGNATURE: bool>(
    units: &Units,
    cursor: usize,
    mut ignore: impl FnMut(Range<usize>),
) -> Context {
    enum Region {
        Code,
        Interpolation { depth: usize, start: usize },
        Quoted(usize),
        Raw(usize),
    }
    let source = units.slice(0..cursor);
    let mut stack = vec![Region::Code];
    let mut i = 0;
    while i < source.len() {
        let c = u8::try_from(source[i]).unwrap_or_default();
        if !matches!(c, b'\n' | b'"' | b'(' | b')' | b'/' | b'\\') {
            i += 1;
            continue;
        }
        if c == b'\n' {
            if !matches!(stack.last(), Some(Region::Raw(_)))
                && !(SIGNATURE && matches!(stack.last(), Some(Region::Interpolation { .. })))
            {
                stack.clear();
                stack.push(Region::Code);
            }
            i += 1;
            continue;
        }
        let next = source
            .get(i + 1)
            .and_then(|&u| u8::try_from(u).ok())
            .unwrap_or_default();
        let is_raw_quote = source[i..].starts_with(&[b'"' as u16; 3]);
        let mut region = stack.pop().unwrap_or(Region::Code);
        let mut opened = None;
        let mut step = 1;
        let mut is_closed = false;
        match &mut region {
            Region::Code | Region::Interpolation { .. } if c == b'/' && next == b'/' => {
                let Some(end) = source[i + 2..].iter().position(|&u| u == b'\n' as u16) else {
                    return Context::Comment;
                };
                step = 2 + end;
                ignore(i..i + step)
            }
            Region::Code | Region::Interpolation { .. } if c == b'/' && next == b'*' => {
                let Some(end) = source[i + 2..]
                    .windows(2)
                    .position(|w| w == [b'*' as u16, b'/' as u16])
                else {
                    return Context::Comment;
                };
                step = 2 + end + 2;
                ignore(i..i + step)
            }
            Region::Code | Region::Interpolation { .. } if is_raw_quote => {
                opened = Some(Region::Raw(i));
                step = 3
            }
            Region::Code | Region::Interpolation { .. } if c == b'"' => {
                opened = Some(Region::Quoted(i))
            }
            Region::Interpolation { depth, .. } if c == b'(' => *depth += 1,
            Region::Interpolation { depth, start } if c == b')' => {
                *depth -= 1;
                is_closed = *depth == 0;
                if is_closed {
                    ignore(*start..i + 1)
                }
            }
            Region::Quoted(_) if c == b'\\' && i + 1 < source.len() => {
                if next == b'(' {
                    opened = Some(Region::Interpolation { depth: 1, start: i })
                }
                step = if next == b'\n' { 1 } else { 2 }
            }
            Region::Quoted(_) => is_closed = c == b'"',
            Region::Raw(start) if is_raw_quote => {
                ignore(*start..i + 3);
                is_closed = true;
                step = 3
            }
            _ => {}
        }
        if !is_closed {
            stack.push(region)
        }
        stack.extend(opened);
        i += step
    }
    match stack.last() {
        Some(Region::Quoted(start) | Region::Raw(start)) => Context::Text(*start),
        _ => Context::Code,
    }
}

fn string_start(units: &Units, cursor: usize) -> usize {
    (0..cursor)
        .rev()
        .find(|&i| units.is(i, '"') && !units.is_escaped(i))
        .unwrap_or(0)
}

const CALL_WINDOW: usize = 4096;

fn signature_call(units: &Units, cursor: usize) -> Option<Call> {
    let mut ignored = VecDeque::<Range<usize>>::new();
    let context = scan_context::<true>(units, cursor, |range| {
        while ignored.back().is_some_and(|last| last.start >= range.start) {
            ignored.pop_back();
        }
        if ignored.len() == CALL_WINDOW {
            ignored.pop_front();
        }
        ignored.push_back(range)
    });
    let probe = match context {
        Context::Comment => return None,
        Context::Text(start) => start,
        Context::Code => cursor,
    };
    find_call(units, probe, false, Some(ignored.make_contiguous()))
}

fn enclosing_call(units: &Units, cursor: usize, through_list: bool) -> Option<Call> {
    find_call(units, cursor, through_list, None)
}

fn find_call(
    units: &Units,
    cursor: usize,
    through_list: bool,
    ignored: Option<&[Range<usize>]>,
) -> Option<Call> {
    let (mut parens, mut brackets, mut braces) = (0, 0, 0);
    let mut commas = 0;
    let mut argument = cursor;
    let mut in_string = false;
    let lower = cursor.saturating_sub(CALL_WINDOW);
    let code = units.masked(lower..cursor, ignored.unwrap_or_default());
    for (index, &unit) in code.iter().enumerate().rev() {
        let i = lower + index;
        let c = char::from_u32(unit.into()).unwrap_or(' ');
        if c == '"' {
            in_string ^= !units.is_escaped(i);
            continue;
        }
        if in_string {
            continue;
        }
        let is_outside = parens == 0 && brackets == 0 && braces == 0;
        match c {
            ')' => parens += 1,
            ']' => brackets += 1,
            '}' => braces += 1,
            '[' if brackets > 0 => brackets -= 1,
            '[' if !through_list => return None,
            '{' if braces > 0 => braces -= 1,
            '{' => return None,
            ',' if is_outside => {
                if commas == 0 {
                    argument = i + 1
                }
                commas += 1
            }
            '(' if is_outside => {
                if commas == 0 {
                    argument = i + 1
                }
                let end = units.callee_end(i, ignored);
                let chain = units.chain_before(end);
                if chain.is_empty() {
                    return None;
                }
                let callee = chain.join(".");
                let start = end - length(&callee);
                let segment = String::from_utf16_lossy(&code[argument - lower..]);
                let label = segment.trim().split_once(':').map(|(name, _)| {
                    if ignored.is_some() {
                        name.trim()
                    } else {
                        trim(name)
                    }
                });
                let is_label = |c: char| c.is_alphanumeric() || c == '_';
                let label = label.filter(|s| s.starts_with(is_label) && s.chars().all(is_name));
                return Some(Call {
                    is_modifier: chain.len() == 1 && start > 0 && units.is(start - 1, '.'),
                    callee,
                    start,
                    argument: commas,
                    label: label.map(str::to_owned),
                });
            }
            '(' if parens > 0 => parens -= 1,
            _ => {}
        }
    }
    None
}

fn receiver_call(units: &Units, closing: usize) -> Option<String> {
    let skip = |mut at: usize, letters: &[char]| {
        while at > 0 && letters.iter().any(|&c| units.is(at - 1, c)) {
            at -= 1
        }
        at
    };
    let opening = |mut at: usize, open: char, close: char| {
        let mut depth = 0;
        while at > 0 {
            at -= 1;
            if units.is(at, close) {
                depth += 1
            } else if units.is(at, open) {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
        }
        None
    };
    let after = skip(closing + 1, &[' ', '\t']);
    let last = after.checked_sub(1)?;
    let word = |at| Some(units.word_before(at)).filter(|s| !s.is_empty());
    if units.is(last, ')') {
        return word(opening(after, '(', ')')?);
    }
    if !units.is(last, '}') {
        return None;
    }
    let before = skip(opening(after, '{', '}').unwrap_or(0), &[' ', '\t', '\n']);
    if before > 0 && units.is(before - 1, ')') {
        return receiver_call(units, before - 1);
    }
    let line = units.line_before(before);
    if ["for ", "ForEach "]
        .iter()
        .any(|s| trim(&line).starts_with(s))
    {
        return Some("for".into());
    }
    word(before)
}

fn plain(name: &str, category: &str, detail: &str, signature: String, summary: String) -> Item {
    let entry = Entry::new(name, "value", category, signature, summary);
    Item::new(entry, "value", name).detailed(detail)
}

fn values<T: AsRef<str>>(values: &[T], detail: &str, partial: &str) -> Vec<Item> {
    let title = loom_strings::capitalized(detail);
    let items = values.iter().map(|v| {
        let name = v.as_ref();
        let summary = format!("{title} option {name}.");
        plain(name, &title, detail, format!(".{name}"), summary)
    });
    rank(&pool(items), partial)
}

fn entry_item(entry: Entry, kind: &'static str) -> Item {
    let insert = entry.insert.clone().unwrap_or_else(|| entry.name.clone());
    Item::new(entry, kind, insert)
}

fn is_builtin(name: &str) -> bool {
    Builtin::named(name).is_some() || EachOp::named(name).is_some()
}

fn unique_items(pool: &mut Pool, partial: &str) -> Vec<Item> {
    let mut seen = std::collections::HashSet::with_capacity(pool.len());
    pool.retain_mut(|candidate| {
        let name = canonical(&candidate.item.label).into_owned();
        if name != candidate.item.label {
            *candidate = Rc::new(Indexed {
                item: candidate.item.clone(),
                search: Search::new(&name),
            });
        }
        seen.insert(name)
    });
    rank(pool, &canonical(partial))
}

impl Data<'_> {
    pub fn complete(&self) -> (Range<usize>, Vec<Item>) {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let context = context(units, self.cursor);
        let is_text = matches!(context, Context::Text(_));
        let mut from = units.name_start(self.cursor);
        while is_text && from > 0 && units.is(from - 1, '.') {
            from = units.name_start(from - 1)
        }
        let partial = units.text(from..self.cursor);
        let range = from..self.cursor;
        let items = match context {
            Context::Comment => vec![],
            Context::Text(_) => self.text_completions(&partial),
            Context::Code => {
                let is_after = |c| from > 0 && units.is(from - 1, c);
                let line = units.line_before(from);
                if is_after('$') {
                    let items = symbols.states.iter().map(Symbols::state_entry);
                    rank(&pool(items.map(|e| entry_item(e, "state"))), &partial)
                } else if trim(&line) == "import" {
                    self.import_completions(&partial)
                } else if units.word_before(from - usize::from(is_after(' '))) == "slot" {
                    rank(&pool(self.slots()), &partial)
                } else {
                    let scope = symbols.scope(from, units);
                    let has_dot = is_after('.');
                    let after_await = symbols.is_after_await(from, has_dot, units);
                    if has_dot {
                        self.dot_completions(&range, &partial, scope, after_await)
                    } else if after_await {
                        self.await_completions(&partial, scope)
                    } else if scope == Scope::TypeAnnotation {
                        let types = symbols.types.keys().filter_map(|n| symbols.type_entry(n));
                        let enums = symbols.enums.keys().filter_map(|n| symbols.enum_entry(n));
                        let mut found = index.types.clone();
                        found.extend(pool(types.chain(enums).map(|e| entry_item(e, "type"))));
                        rank(&found, &partial)
                    } else if scope == Scope::Source {
                        let found = self.imported(|kind| kind == Kind::Source);
                        rank(&found.map(|l| l.bare.clone()).collect::<Vec<_>>(), &partial)
                    } else {
                        self.label_completions(from, &partial)
                            .unwrap_or_else(|| self.bare_completions(from, &partial, scope))
                    }
                }
            }
        };
        (range, items)
    }

    fn imported(&self, kinds: impl Fn(Kind) -> bool) -> impl Iterator<Item = &IndexedLibrary> {
        let names = self.symbols.libraries.iter();
        names
            .filter_map(|name| self.index.libraries.get(name))
            .filter(move |l| l.offers(self.trust, &kinds))
    }

    fn import_completions(&self, partial: &str) -> Vec<Item> {
        let rank = |name: &String| {
            let at = self.hints.libraries.iter().position(|l| l == name);
            at.unwrap_or(100)
        };
        let mut found: Vec<_> = self
            .index
            .libraries
            .values()
            .filter(|l| l.offers(self.trust, |_| true))
            .collect();
        found.sort_by_key(|l| (self.symbols.libraries.contains(&l.name), rank(&l.name)));
        let found = ranked(&found, partial, LIMIT, |l| &l.import.search);
        found.into_iter().map(|l| l.import.item.clone()).collect()
    }

    fn label_completions(&self, from: usize, partial: &str) -> Option<Vec<Item>> {
        let call = enclosing_call(self.units, from, false).filter(|c| c.label.is_none())?;
        let labels = physics::labels(&call.callee);
        if labels.is_empty() || !matches!(self.units.previous(from), Some('(' | ',')) {
            return None;
        }
        let items = labels.iter().filter_map(|label| {
            let entry = physics::label(&call.callee, label)?;
            Some(Item::new(entry, "field", format!("{label}: ")))
        });
        Some(rank(&pool(items), partial))
    }

    fn text_completions(&self, partial: &str) -> Vec<Item> {
        let start = string_start(self.units, self.cursor);
        let line = self.units.line_before(start);
        let head = line.trim_end();
        if let Some(head) = head.strip_suffix("==").or_else(|| head.strip_suffix("!=")) {
            let head = head.trim_end();
            let owner = ["context.point", "input.point"]
                .iter()
                .find_map(|word| head.strip_suffix(word));
            if owner.is_some_and(|s| !s.ends_with(is_name)) {
                return vec![];
            }
        }
        let Some(call) = enclosing_call(self.units, start, false) else {
            return vec![];
        };
        let callee = call.callee.as_str();
        let library = self.index.libraries.values().rev();
        let mut library = library.filter(|l| {
            callee
                .strip_prefix(l.name.as_str())
                .is_some_and(|s| s.starts_with('.'))
        });
        if let Some(library) = library.next()
            && let Some(found) = library
                .functions
                .iter()
                .find(|f| f.function.name == callee && f.function.access <= self.trust)
            && let Some(parameter) = found
                .function
                .parameter(call.label.as_deref(), call.argument)
        {
            let options = parameter.ty.as_deref().unwrap_or_default().split(" | ");
            let options: Vec<_> = options
                .filter_map(|s| s.strip_prefix('"')?.strip_suffix('"'))
                .collect();
            if !options.is_empty() {
                return values(&options, &parameter.name, partial);
            }
        }
        match callee {
            "l10n" | "tr" | "l10nPlural" => {
                let found = ranked((self.localized_keys)(), partial, LIMIT, |s| s);
                let items = found.into_iter().map(|search| {
                    let name = &search.name;
                    let call = format!("l10n(\"{name}\")");
                    let entry = Entry {
                        example: Some(call.clone()),
                        ..Entry::new(
                            name,
                            "string",
                            "Localization",
                            call,
                            "Localized string key.",
                        )
                    };
                    Item::new(entry, "string", name.clone()).detailed("l10n key")
                });
                items.collect()
            }
            "formatDate" => values(
                &[
                    "short",
                    "medium",
                    "long",
                    "full",
                    "time",
                    "dateTime",
                    "shortDateTime",
                    "longDateTime",
                    "mediumDateTime",
                    "dateTimeSeconds",
                    "d MMM yyyy",
                    "MMMM d",
                ],
                "date style or template",
                partial,
            ),
            "cursor" => values(CURSORS, "cursor", partial),
            "accessibility" => values(
                &[
                    "button",
                    "checkBox",
                    "radioButton",
                    "staticText",
                    "link",
                    "image",
                    "slider",
                    "levelIndicator",
                    "progressIndicator",
                    "group",
                    "sensitive",
                    "none",
                ],
                "accessibility role",
                partial,
            ),
            "contentTransition" => values(
                &[
                    "push",
                    "pushUp",
                    "pushNumeric",
                    "fade",
                    "textMorph",
                    "stream",
                    "pushFromLeft",
                    "pushFromRight",
                    "moveInFromTop",
                    "flip",
                ],
                "content transition",
                partial,
            ),
            _ if IMAGE_CALLS.contains(&callee) => vec![],
            _ => match self.hints.choices.get(callee) {
                Some((choices, detail)) => values(choices, detail, partial),
                None => vec![],
            },
        }
    }

    fn dot_completions(
        &self,
        range: &Range<usize>,
        partial: &str,
        scope: Scope,
        after_await: bool,
    ) -> Vec<Item> {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let dot = range.start - 1;
        let is_optional = dot >= 2
            && units.is(dot - 1, '?')
            && (units.is_name(dot - 2) || units.is(dot - 2, ')') || units.is(dot - 2, ']'));
        let receiver = if is_optional { dot - 1 } else { dot };
        let chain = units.chain_before(receiver);
        let single = chain.first().filter(|_| chain.len() == 1);
        if let Some(root) = chain.first()
            && let Some(library) = index.libraries.get(root)
        {
            let is_shadowed = single.is_some()
                && (symbols.has_value(root, dot)
                    || symbols.enums.contains_key(root)
                    || symbols.aliases.contains_key(root));
            if !is_shadowed {
                if !symbols.libraries.contains(root) {
                    return vec![];
                }
                return self.library_completions(library, &chain, partial, scope, after_await);
            }
        }
        if let Some(root) = single {
            if let Some(items) = self.module_members(root) {
                return rank(&pool(items), partial);
            }
            if let Some(cases) = symbols.enums.get(root)
                && !symbols.has_value(root, dot)
            {
                return rank(&pool(cases.iter().map(|c| enum_case(root, c))), partial);
            }
            if let Some(ty) = symbols.variable_type(root, dot)
                && let Some(fields) = symbols.record_fields(ty)
            {
                let items = fields.iter().map(|(name, field)| {
                    let summary = format!("Field {name} of {ty}.");
                    Item::new(
                        record_field(ty, name, field, summary),
                        "field",
                        name.clone(),
                    )
                    .detailed(field)
                });
                return rank(&pool(items), partial);
            }
        }
        let previous = units.previous(receiver);
        if matches!(previous, Some('(' | ':' | ',' | '=' | '?' | '[' | '{')) {
            return self.leading_dot(range, partial);
        }
        if let Some(items) = self.typed_members(range) {
            return rank(&pool(items), partial);
        }
        let modifiers = if scope == Scope::Scene3D {
            &index.modifiers_3d
        } else {
            &index.modifiers
        };
        if let Some(root) = single {
            if !symbols.has_value(root, dot) && root.starts_with(char::is_uppercase) {
                return rank(modifiers, partial);
            }
            return self.value_completions(partial, scope);
        }
        if !matches!(previous, Some('}' | ')')) {
            return rank(&index.modifiers, partial);
        }
        match receiver_call(units, receiver - 1).as_deref() {
            Some("for" | "ForEach") => {
                let mut found = index.modifiers.clone();
                found.retain(|i| i.item.label == "onMove");
                rank(&found, partial)
            }
            Some("Span") => rank(&index.span_modifiers, partial),
            Some(name) if NODES_3D.contains(&name) || scope == Scope::Scene3D => {
                rank(&index.modifiers_3d, partial)
            }
            Some(name)
                if name.starts_with(char::is_lowercase)
                    && !index.modifier_docs.contains_key(name)
                    && is_builtin(name) =>
            {
                self.value_completions(partial, scope)
            }
            _ => rank(modifiers, partial),
        }
    }

    fn library_completions(
        &self,
        library: &IndexedLibrary,
        chain: &[String],
        partial: &str,
        scope: Scope,
        after_await: bool,
    ) -> Vec<Item> {
        if after_await && scope != Scope::Action {
            return vec![];
        }
        let allows = |kind: Kind| match (after_await, scope) {
            (true, _) => kind == Kind::Async,
            (_, Scope::Source) => kind == Kind::Source,
            (_, Scope::Action) => kind != Kind::Source,
            (_, Scope::TopLevel) => matches!(kind, Kind::Pure | Kind::Source),
            _ => kind == Kind::Pure,
        };
        let is_offered = |f: &super::index::IndexedFunction| {
            allows(f.function.kind) && f.function.access <= self.trust
        };
        if chain.len() > 1 {
            let Some(group) = library.groups.get(&chain[1..].join(".")) else {
                return vec![];
            };
            let functions = group.functions.iter().filter(|f| is_offered(f));
            let functions: Vec<_> = functions.collect();
            let found = ranked(&functions, partial, LIMIT, |f| &f.leaf);
            return found.into_iter().map(|f| f.item(&f.leaf.name)).collect();
        }
        enum Candidate<'a> {
            Group(&'a super::index::Group),
            Function(&'a super::index::IndexedFunction, &'a Search),
        }
        let mut found: Vec<_> = library
            .groups
            .values()
            .filter(|g| g.functions.iter().any(|f| is_offered(f)))
            .map(Candidate::Group)
            .collect();
        for function in library.functions.iter().filter(|f| is_offered(f)) {
            if function.group.is_none() || !partial.is_empty() {
                let search = if library.groups.is_empty() {
                    &function.leaf
                } else {
                    &function.short
                };
                found.push(Candidate::Function(function, search))
            }
        }
        let found = ranked(&found, partial, LIMIT, |c| match c {
            Candidate::Group(group) => &group.item.search,
            Candidate::Function(_, search) => search,
        });
        let items = found.into_iter().map(|c| match c {
            Candidate::Group(group) => group.item.item.clone(),
            Candidate::Function(function, search) => function.item(&search.name),
        });
        items.collect()
    }

    fn await_completions(&self, partial: &str, scope: Scope) -> Vec<Item> {
        if scope != Scope::Action {
            return vec![];
        }
        let functions = self.symbols.functions.iter().filter(|f| f.is_async);
        let mut items: Vec<_> = functions
            .map(|f| entry_item(Symbols::function_entry(f), "async"))
            .collect();
        for library in self.imported(|kind| kind == Kind::Async) {
            let functions = library
                .functions
                .iter()
                .filter(|f| f.function.kind == Kind::Async && f.function.access <= self.trust);
            items.extend(functions.map(|f| f.item(&f.function.name)))
        }
        rank(&pool(items), partial)
    }

    fn leading_dot(&self, range: &Range<usize>, partial: &str) -> Vec<Item> {
        let (units, symbols) = (self.units, self.symbols);
        let dot = range.start - 1;
        if let Some(name) = symbols.expected_enum(dot, units) {
            let typed = self.typed_members(range);
            let cases = symbols.enums[name].iter().filter(|case| {
                typed
                    .as_ref()
                    .is_none_or(|items| items.iter().any(|i| i.label == **case))
            });
            let items = cases.map(|case| {
                let entry = Entry::new(
                    case,
                    "enumCase",
                    format!("Enum · {name}"),
                    format!(".{case}"),
                    format!("Case .{case} of enum {name}."),
                );
                Item::new(entry, "enumCase", case.clone()).detailed(name)
            });
            return rank(&pool(items), partial);
        }
        let is_comparison = is_comparison(dot, units);
        if is_comparison && let Some(items) = self.typed_members(range) {
            return rank(&pool(items), partial);
        }
        let context = enclosing_call(units, dot, false);
        let field = match context {
            None => enclosing_call(units, dot, true).map(|c| c.callee),
            Some(_) => None,
        };
        let call = context.as_ref().map_or("", |c| c.callee.as_str());
        let label = context.as_ref().and_then(|c| c.label.as_deref());
        if call == "joint" && label == Some("color") {
            return vec![];
        }
        if matches!(call, "body" | "body3d" | "joint" | "joint3d") {
            let kind = if label == Some("material") {
                "material"
            } else {
                call
            };
            return self.physics_kinds(kind, call, label, partial);
        }
        if matches!(field.as_deref(), Some("Physics" | "Scene3D")) {
            return self.physics_kinds("fields", "fields", None, partial);
        }
        if COLOR_CALLS.contains(&call) {
            return vec![];
        }
        let named = |names: &[&str], category: &str, detail: &str, noun: &str| {
            let items = names.iter().map(|name| {
                let summary = format!("3D {noun} .{name}.");
                let item = plain(name, category, detail, format!(".{name}(...)"), summary);
                Item {
                    insert: format!("{name}("),
                    ..item
                }
            });
            rank(&pool(items), partial)
        };
        let list = |names: &[&str], detail| values(names, detail, partial);
        match (call, label) {
            ("font", _) => {
                let items = WEIGHTS.iter().map(|name| {
                    let summary = format!("Font weight .{name}.");
                    let entry =
                        Entry::new(name, "token", "Font Weight", format!(".{name}"), summary);
                    Item::new(entry, "token", *name).detailed("font weight")
                });
                return rank(&pool(items), partial);
            }
            ("weight" | "fontWeight", _) | ("symbol", Some("weight")) => {
                return list(WEIGHTS, "font weight");
            }
            ("frame", Some("maxWidth" | "maxHeight")) => return list(&["infinity"], "size"),
            ("layoutDirection", _) => {
                return list(&["leftToRight", "rightToLeft"], "layout direction");
            }
            ("ZStack", _) => return list(ANCHORS, "alignment"),
            ("ScrollView", Some("anchor")) => return list(&["bottom"], "scroll anchor"),
            ("fontDesign", _) => {
                let names = &["default", "rounded", "serif", "monospaced", "app"];
                return list(names, "font design");
            }
            ("justify", _) => {
                return list(&["start", "center", "end", "spaceBetween"], "justify");
            }
            ("transition", _) => {
                let names = &[
                    "fade",
                    "pop",
                    "slide",
                    "bounce",
                    "slideLeading",
                    "grow",
                    "springGrow",
                    "grow|shrink",
                    "springGrow|springShrink",
                    "softGrow|softShrink",
                ];
                return list(names, "transition");
            }
            ("animation" | "colorAnimation", _) => {
                let names = &[
                    "spring",
                    "bouncy",
                    "smooth",
                    "snappy",
                    "interactive",
                    "easeIn",
                    "easeOut",
                    "easeInOut",
                    "linear",
                ];
                return list(names, "animation curve");
            }
            ("markdown", _) => return list(&["rich", "links", "medium"], "markdown mode"),
            ("anchor", _) => return list(ANCHORS, "anchor point"),
            ("Terrain", Some("style")) => return list(&["smooth", "blocks"], "terrain style"),
            ("Terrain", Some("height")) => {
                let sources = [
                    ("noise", "seed:, amplitude:, scale:, octaves:"),
                    ("flat", "height"),
                    ("grid", "rows"),
                ];
                let detail = "terrain height source";
                let items = sources.map(|(name, arguments)| Item {
                    insert: format!("{name}("),
                    is_plain: true,
                    ..plain(
                        name,
                        "",
                        detail,
                        format!(".{name}({arguments})"),
                        detail.into(),
                    )
                });
                return rank(&pool(items), partial);
            }
            ("Mesh", _) => return list(&["box", "sphere", "plane", "cylinder"], "mesh shape"),
            ("Light", _) => return list(&["directional", "ambient", "point"], "light kind"),
            ("material", _) => {
                let names = &["lambert", "unlit", "pbr", "glyphs", "water"];
                return named(names, "3D Material", "material", "shading material");
            }
            ("Panel3D", _) => {
                let names = &["layers", "texture", "auto", "front", "back"];
                return list(names, "panel option");
            }
            ("Scene3D", _) => {
                let names = &["perspective", "ortho", "follow"];
                return named(names, "3D Camera", "camera", "camera projection");
            }
            ("truncation" | "lineBreak", _) => {
                return list(&["tail", "middle", "head", "balance", "clip"], "truncation");
            }
            ("ScrollView" | "Scroll" | "List", _) => {
                return list(&["horizontal", "vertical"], "axis");
            }
            ("Chart" | "ChartPreview" | "ChartLegend", _) => {
                let names = &[
                    "line",
                    "area",
                    "stackedArea",
                    "bars",
                    "stackedBars",
                    "percent",
                    "step",
                    "pie",
                    "glass",
                    "classic",
                    "glassFill",
                    "auto",
                    "day",
                    "hour",
                    "minutes5",
                    "timeOfDay",
                ];
                return list(names, "chart");
            }
            ("align" | "alignment" | "alignSelf" | "textAlign" | "VStack" | "HStack", _) => {
                let mut names = ALIGNMENTS.to_vec();
                if call == "textAlign" {
                    names.push("natural")
                }
                if matches!(call, "HStack" | "align" | "alignment") {
                    names.push("firstBaseline")
                }
                return list(&names, "alignment");
            }
            _ => {}
        }
        if !is_comparison && let Some(items) = self.typed_members(range) {
            return rank(&pool(items), partial);
        }
        let items = ALIGNMENTS.iter().map(|name| {
            let summary = format!("Alignment value .{name}.");
            plain(name, "Alignment", "value", format!(".{name}"), summary)
        });
        rank(&pool(items), partial)
    }

    fn physics_kinds(
        &self,
        kind: &str,
        call: &str,
        label: Option<&str>,
        partial: &str,
    ) -> Vec<Item> {
        let names = physics::kinds(kind, None).iter();
        let items = names.filter_map(|name| {
            let entry = physics::kind(call, label, name)?;
            let open = if call == "fields" { "(" } else { "" };
            Some(Item::new(entry, "enumCase", format!("{name}{open}")))
        });
        rank(&pool(items), partial)
    }

    fn value_completions(&self, partial: &str, scope: Scope) -> Vec<Item> {
        let mut items = Vec::new();
        if scope == Scope::Action {
            items.push(Item::new(cancel(), "timer", "cancel()"));
            for (name, insert, summary) in [
                (
                    "toggle",
                    "toggle()",
                    "Flips a boolean state slot or mutable variable.",
                ),
                (
                    "append",
                    "append()",
                    "Appends an item to a list state slot or variable.",
                ),
                (
                    "remove",
                    "remove(at: )",
                    "Removes the element at index from a list.",
                ),
            ] {
                let entry = Entry::new(name, "action", "Actions", format!(".{insert}"), summary);
                items.push(Item::new(entry, "action", insert))
            }
        }
        for (name, ty, summary) in [
            (
                "count",
                "int",
                "Number of items in a list or characters in a string.",
            ),
            ("isEmpty", "bool", "True when the list or string is empty."),
            ("first", "any?", "First element of a list, or nil."),
            ("last", "any?", "Last element of a list, or nil."),
            ("upper", "string", "Uppercase copy of a string."),
            ("lower", "string", "Lowercase copy of a string."),
        ] {
            let entry = Entry {
                returns: Some(ty.into()),
                ..Entry::new(
                    name,
                    "field",
                    "Properties",
                    format!(".{name} -> {ty}"),
                    summary,
                )
            };
            items.push(Item::new(entry, "field", name).detailed(ty))
        }
        let mut found = pool(items);
        found.extend(self.index.methods.iter().cloned());
        unique_items(&mut found, partial)
    }

    fn bare_completions(&self, from: usize, partial: &str, scope: Scope) -> Vec<Item> {
        let (symbols, index) = (self.symbols, self.index);
        let is_action = scope == Scope::Action;
        let locals = symbols.locals_at(from).into_iter();
        let mut items: Vec<_> = locals
            .map(Symbols::local_entry)
            .chain(symbols.states.iter().map(Symbols::state_entry))
            .map(|e| entry_item(e, "state"))
            .collect();
        for function in symbols.functions.iter().filter(|f| !f.is_async) {
            let insert = format!("{}()", function.name);
            items.push(Item::new(Symbols::function_entry(function), "pure", insert))
        }
        let modules = self.module_items();
        let mut found;
        if is_action {
            found = pool(items);
            found.extend(index.timers.iter().cloned())
        } else {
            let components = symbols.components.iter().map(Symbols::component_entry);
            items.extend(components.map(|e| entry_item(e, "component")));
            items.extend(modules.iter().cloned());
            found = pool(items);
            found.extend(index.components.iter().cloned());
            let views = if scope == Scope::Scene3D {
                &index.views_3d
            } else {
                &index.views
            };
            found.extend(views.iter().cloned())
        }
        let libraries = self.imported(|kind| match scope {
            Scope::Action => kind != Kind::Source,
            Scope::TopLevel => true,
            _ => kind == Kind::Pure,
        });
        found.extend(libraries.map(|l| l.bare.clone()));
        let aliases = symbols.aliases.iter().map(|(alias, path)| {
            let signature = format!("import {alias} from \"{path}\"");
            let summary = format!("Imported module {alias}.");
            let entry = Entry::new(alias, "library", "Module", signature, summary);
            Item {
                retriggers: true,
                ..Item::new(entry, "library", format!("{alias}."))
            }
        });
        let enums = symbols.enums.keys().filter_map(|n| symbols.enum_entry(n));
        found.extend(pool(aliases.chain(enums.map(|e| entry_item(e, "type")))));
        let keywords = if is_action {
            &index.action_keywords
        } else {
            &index.keywords
        };
        found.extend(keywords.iter().cloned());
        if is_action {
            let values = modules.into_iter().filter(|i| i.kind != "component");
            found.extend(pool(values))
        }
        found.extend(index.functions.iter().cloned());
        unique_items(&mut found, partial)
    }

    fn slots(&self) -> Vec<Item> {
        let tokens = &produced(self.source)[..];
        let mut names = std::collections::BTreeSet::from(["content"]);
        names.extend(
            (1..tokens.len())
                .filter(|&i| tokens.is_ident(i - 1, "slot"))
                .filter_map(|i| tokens.ident(i)),
        );
        let items = names.into_iter().map(|name| {
            let summary = "Named component content slot.";
            let entry = Entry::new(name, "keyword", "Slots", format!("slot {name}"), summary);
            Item::new(entry, "keyword", name).detailed("content slot")
        });
        items.collect()
    }

    fn import_tokens(&self) -> std::borrow::Cow<'_, [Token]> {
        let tokens = &self.symbols.tokens;
        if tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
            tokens.into()
        } else if self.source.contains("import") {
            produced(self.source).into()
        } else {
            vec![].into()
        }
    }

    fn module_path<'p>(&self, path: &'p str) -> Option<&'p str> {
        let is_file =
            path.ends_with(".loom") && (path.starts_with("./") || path.starts_with("../"));
        let is_known = path.starts_with("loom:") || self.modules.contains_key(path);
        (path.len() <= 512 && (is_file || is_known)).then_some(path)
    }

    fn module_members(&self, alias: &str) -> Option<Vec<Item>> {
        let tokens = &self.import_tokens()[..];
        let found = (0..tokens.len().saturating_sub(3)).find_map(|i| {
            let is_import = tokens.is_ident(i, "import")
                && tokens.ident(i + 1).is_some_and(|name| equal(name, alias))
                && tokens.is_ident(i + 2, "from");
            self.module_path(tokens.string(i + 3).filter(|_| is_import)?)
        });
        Some(self.load(found?, Some(alias)))
    }

    fn module_items(&self) -> Vec<Item> {
        let tokens = &self.import_tokens()[..];
        let paths = (1..tokens.len())
            .filter(|&i| tokens.is_ident(i - 1, "import"))
            .filter_map(|i| self.module_path(tokens.string(i)?));
        paths.flat_map(|path| self.load(path, None)).collect()
    }

    fn load(&self, path: &str, alias: Option<&str>) -> Vec<Item> {
        const MODULE_LIMIT: usize = 1 << 20;
        let text = loom_compiler::builtin_module(path)
            .map(str::to_owned)
            .or_else(|| {
                if !self.has_modules && !self.modules.contains_key(path) {
                    return None;
                }
                let module = (self.resolver)(path, self.source_id).ok()?;
                (module.text.len() <= MODULE_LIMIT).then_some(module.text)
            });
        let Some(file) = text.and_then(|text| crate::files::parse_module(&text)) else {
            return vec![];
        };
        let prefix = alias.map_or_else(String::new, |alias| format!("{alias}."));
        let category = format!("Module · {path}");
        let mut items = Vec::new();
        for component in file.components.values() {
            let name = &component.name;
            let parameters: Vec<_> = component
                .params
                .iter()
                .map(|(parameter, default)| Parameter {
                    ty: component.param_types.get(parameter).map(|t| t.to_string()),
                    is_optional: default.is_some(),
                    ..Parameter::new(parameter)
                })
                .collect();
            let signature = format!("{prefix}{name}({})", Parameter::labels(&parameters));
            let insert = Parameter::call(name, &parameters);
            let summary = format!("Component exported from {path}.");
            let entry = Entry {
                parameters,
                ..Entry::new(name, "component", &category, signature, summary)
            };
            items.push(Item::new(entry, "component", insert).detailed("component"))
        }
        for function in &file.functions {
            let name = &function.name;
            let types = file.function_types.get(name);
            let parameters: Vec<_> = function
                .params
                .iter()
                .map(|parameter| Parameter {
                    ty: types
                        .and_then(|t| t.parameters.get(parameter))
                        .map(|t| t.to_string()),
                    ..Parameter::new(parameter)
                })
                .collect();
            let returns = types.and_then(|t| t.result.as_ref()).map(|t| t.to_string());
            let mut signature = format!("{prefix}{name}({})", Parameter::labels(&parameters));
            if let Some(ty) = &returns {
                signature.push_str(&format!(" -> {ty}"))
            }
            let insert = Parameter::call(name, &parameters);
            let summary = format!("Function exported from {path}.");
            let entry = Entry {
                parameters,
                returns,
                ..Entry::new(name, "pure", &category, signature.clone(), summary)
            };
            items.push(Item::new(entry, "pure", insert).detailed(&signature))
        }
        for name in &file.constant_names {
            let summary = format!("Constant exported from {path}.");
            let entry = Entry::new(
                name,
                "value",
                &category,
                format!("let {prefix}{name}"),
                summary,
            );
            items.push(Item::new(entry, "value", name.clone()).detailed("constant"))
        }
        items.sort_by(|a, b| loom_strings::order(&a.label, &b.label));
        items
    }

    fn typed_members(&self, range: &Range<usize>) -> Option<Vec<Item>> {
        if !self.source.contains("type") && !self.source.contains("enum") {
            return None;
        }
        if !self.has_modules && self.prelude.is_none() && !has_types(&self.symbols.tokens) {
            return None;
        }
        let name_end = self.units.name_end(range.end);
        let marker = TypeCompletion::MARKER;
        let head = self.units.text(0..range.start) + marker;
        let found = self
            .members(&(head.clone() + &self.units.text(name_end..self.units.len())))
            .or_else(|| self.members_of_prefix(head))?;
        let items = found.fields.into_iter().map(|(name, detail)| {
            let entry = if found.is_enum {
                let summary = format!("Case {name} of {detail}.");
                Entry::new(&name, "enumCase", "Enum", format!(".{name}"), summary)
            } else {
                let signature = format!("{name}: {detail}");
                let summary = format!("Field {signature}.");
                Entry {
                    returns: Some(detail.clone()),
                    ..Entry::new(&name, "field", "Record Field", signature, summary)
                }
            };
            Item::new(
                entry,
                if found.is_enum { "enumCase" } else { "field" },
                name,
            )
            .detailed(&detail)
        });
        Some(items.collect())
    }

    fn members(&self, probe: &str) -> Option<TypeCompletion> {
        let options = Options {
            trust: self.trust,
            prelude: self.prelude,
            libraries: self.libraries,
            resolver: self.has_modules.then_some(self.resolver),
            source_id: self.source_id,
            lints: false,
            pixels: false,
        };
        let error = loom_compiler::compile(probe, &options).err()?;
        error.completion.map(|m| *m)
    }

    fn members_of_prefix(&self, prefix: String) -> Option<TypeCompletion> {
        let tokens = loom_compiler::Lexer::new(&prefix, 0, 1).tokens().ok()?;
        let mut closers = Vec::new();
        let mut conditionals = vec![0usize];
        for (i, token) in tokens.iter().enumerate() {
            match token.kind {
                TokenKind::Symbol(open @ ("(" | "[" | "{")) => {
                    closers.push(match open {
                        "(" => ')',
                        "[" => ']',
                        _ => '}',
                    });
                    conditionals.push(0)
                }
                TokenKind::Symbol(")" | "]" | "}") => {
                    if closers.pop().is_some() {
                        conditionals.pop();
                    }
                }
                TokenKind::Symbol("?")
                    if tokens
                        .get(i + 1)
                        .is_some_and(|next| starts_value(next, token)) =>
                {
                    *conditionals.last_mut()? += 1
                }
                TokenKind::Symbol(":") => {
                    let open = conditionals.last_mut()?;
                    *open = open.saturating_sub(1)
                }
                _ => {}
            }
        }
        let end: String = closers.iter().rev().collect();
        self.members(&(prefix.clone() + &end)).or_else(|| {
            let open = *conditionals.last()?;
            if open == 0 {
                return None;
            }
            self.members(&(prefix + &" : nil".repeat(open) + &end))
        })
    }

    pub fn edit(&self, item: &Item, prefix: &Range<usize>) -> (Range<usize>, String) {
        self.whole_name(item, prefix)
            .unwrap_or_else(|| (prefix.clone(), item.insert.clone()))
    }

    fn whole_name(&self, item: &Item, prefix: &Range<usize>) -> Option<(Range<usize>, String)> {
        let units = self.units;
        let cursor = prefix.end;
        if cursor >= units.len() {
            return None;
        }
        if prefix.is_empty()
            && !(cursor > 0 && ['$', '.', '('].iter().any(|&c| units.is(cursor - 1, c)))
        {
            return None;
        }
        let mut tokens = self.edit_tokens();
        let mut at = tokens.partition_point(|t| end(t) <= prefix.start);
        if let Some(text) = tokens.string(at)
            && let Some(i) = tokens[at]
                .interpolations
                .iter()
                .rposition(|l| l.offset as usize <= prefix.start)
        {
            let part = text.split('\u{1}').nth(i + 1)?;
            let expression = part.split('\u{2}').next().unwrap_or_default();
            let base = tokens[at].interpolations[i].offset;
            let inner = loom_compiler::Lexer::new(expression, base, 1).tokens_before_error();
            at = inner.partition_point(|t| end(t) <= prefix.start);
            tokens = inner.into()
        }
        let identifier = tokens.ident(at)?;
        let name = start(&tokens[at])..end(&tokens[at]);
        if name.start != prefix.start || name.end < cursor {
            return None;
        }
        let next = tokens.symbol(at + 1);
        let (label, insert) = (&item.label, &item.insert);
        let short = || Some((name.clone(), label.clone()));
        let whole = || Some((name.clone(), insert.clone()));
        if insert == label {
            return whole();
        }
        let block = " {  }";
        let has_block = next == Some("{")
            && matches!(
                item.kind,
                "view" | "component" | "modifier" | "timer" | "keyword"
            );
        if has_block && identifier == label {
            return short();
        }
        let rest = insert.strip_prefix(label.as_str());
        if rest.is_some_and(|s| s.starts_with('(') || s.starts_with(block)) {
            if next == Some("(") {
                return short();
            }
            return Some((
                name,
                insert
                    .strip_suffix(block)
                    .filter(|_| has_block)
                    .unwrap_or(insert)
                    .into(),
            ));
        }
        if rest == Some(" ") {
            return if units.is(name.end, ' ') {
                short()
            } else {
                whole()
            };
        }
        if rest == Some(": ") && next == Some(":") {
            return short();
        }
        if item.retriggers
            && rest == Some(".")
            && identifier == label
            && next == Some(".")
            && start(&tokens[at + 1]) == name.end
        {
            return Some((prefix.start..name.end + 1, insert.clone()));
        }
        None
    }

    fn edit_tokens(&self) -> std::borrow::Cow<'_, [Token]> {
        let tokens = &self.symbols.tokens;
        if tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
            tokens.into()
        } else {
            produced(self.source).into()
        }
    }

    pub fn help(&self, cursor: usize) -> Option<Help> {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let call = signature_call(units, cursor)?;
        let name = call.callee.as_str();
        let owner = name.split_once('.').map(|(owner, _)| owner);
        let is_field = || {
            call.is_modifier
                && physics::kinds("fields", None).contains(&name)
                && enclosing_call(units, call.start - 1, true)
                    .is_some_and(|c| matches!(&*c.callee, "Physics" | "Scene3D"))
        };
        let local = owner.is_none().then(|| {
            let components = &mut symbols.components.iter();
            let component = components.find(|c| equal(&c.name, name));
            component.map(Symbols::component_entry).or_else(|| {
                let function = symbols.functions.iter().find(|f| equal(&f.name, name));
                function.map(Symbols::function_entry)
            })
        });
        let modifier = index.modifier_docs.get(name);
        let entry: Rc<Entry> = if let Some(entry) = local.flatten() {
            entry.into()
        } else if is_field() {
            let parameters = physics::parameters(name);
            let summary =
                physics::kind("fields", None, name).map_or_else(String::new, |e| e.summary);
            let signature = format!(".{name}({})", Parameter::labels(&parameters));
            Rc::new(Entry {
                parameters,
                ..Entry::new(name, "enumCase", "Physics", signature, summary)
            })
        } else if let Some(entry) = modifier.filter(|_| call.is_modifier) {
            entry.clone()
        } else if let Some(library) = owner
            .filter(|owner| !symbols.aliases.contains_key(*owner))
            .and_then(|owner| index.libraries.get(owner))
        {
            let after_await = symbols.is_after_await(call.start, false, units);
            self.library_entry(library, name, after_await)?.into()
        } else if let Some(entry) = index.doc(name) {
            if entry.access.is_some_and(|a| a > self.trust) {
                return None;
            }
            entry
        } else if let Some(entry) = modifier {
            entry.clone()
        } else if let Some((owner, member)) = name.split_once('.') {
            let mut members = self.module_members(owner)?.into_iter();
            members.find(|i| equal(&i.label, member))?.doc
        } else {
            let mut items = self.module_items().into_iter();
            items.find(|i| equal(&i.label, name))?.doc
        };
        let count = entry.parameters.len();
        let labelled = call
            .label
            .as_ref()
            .and_then(|label| entry.parameters.iter().position(|p| equal(&p.name, label)));
        let active = match (labelled, count) {
            (_, 0) => -1,
            (Some(at), _) => at as i64,
            (None, _) => call.argument.min(count - 1) as i64,
        };
        Some(Help { entry, active })
    }

    fn library_entry(
        &self,
        library: &IndexedLibrary,
        name: &str,
        after_await: bool,
    ) -> Option<Entry> {
        let mut matches = library
            .functions
            .iter()
            .filter(|f| f.function.name == name && f.function.access <= self.trust);
        let first = matches.clone().next();
        let exact = matches.find(|f| (f.function.kind == Kind::Async) == after_await);
        Some(exact.or(first.filter(|_| !after_await))?.entry())
    }

    pub fn documentation(&self) -> Option<(Range<usize>, Rc<Entry>)> {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let position = self.cursor.min(units.len().checked_sub(1)?);
        match context(units, position) {
            Context::Comment => return None,
            Context::Text(_) => return self.text_documentation(position),
            Context::Code => {}
        }
        let range = units.name_start(position)..units.name_end(position);
        if range.is_empty() {
            return None;
        }
        let word = units.text(range.clone());
        let found = |entry: Entry| Some((range.clone(), Rc::new(entry)));
        let has_dot = range.start > 0 && units.is(range.start - 1, '.');
        let rest = (range.end..units.len())
            .map(|i| units.text(i..i + 1))
            .find(|s| trim(s) != "");
        if !has_dot
            && rest.as_deref() == Some(":")
            && let Some(call) = enclosing_call(units, range.start, false)
            && let Some(entry) = physics::label(&call.callee, &word)
        {
            return found(entry);
        }
        if has_dot {
            return self.member_documentation(range, &word);
        }
        if let Some(local) = symbols.locals.iter().find(|l| l.range == range) {
            return found(Symbols::local_entry(local));
        }
        if self.is_label(&range) {
            let help = self.help(range.start)?;
            let entry = &help.entry;
            let Some(parameter) = entry.parameters.iter().find(|p| equal(&p.name, &word)) else {
                return index.doc(&word).map(|e| (range, e));
            };
            let callee = enclosing_call(units, range.start, false)?.callee;
            let is_modifier = entry.kind == "modifier";
            let owner = format!("{}{callee}", if is_modifier { "." } else { "" });
            let summary = parameter
                .summary
                .clone()
                .unwrap_or_else(|| format!("Parameter {word} of {owner}."));
            return found(Entry {
                returns: parameter.ty.clone(),
                ..Entry::new(&word, "field", owner, parameter.label(), summary)
            });
        }
        if let Some(component) = symbols.components.iter().find(|c| equal(&c.name, &word)) {
            return found(Symbols::component_entry(component));
        }
        if let Some(function) = symbols.functions.iter().find(|f| equal(&f.name, &word)) {
            return found(Symbols::function_entry(function));
        }
        let ty = symbols
            .type_entry(&word)
            .or_else(|| symbols.enum_entry(&word));
        let in_type = || symbols.scope(range.start, units) == Scope::TypeAnnotation;
        if ty.is_none() || !in_type() {
            if let Some(local) = symbols.documented_local(&word, range.start) {
                return found(Symbols::local_entry(local));
            }
            if let Some(state) = symbols.states.iter().find(|s| equal(&s.name, &word)) {
                return found(Symbols::state_entry(state));
            }
        }
        if let Some(entry) = ty {
            return found(entry);
        }
        if let Some(handler) = symbols.handlers.iter().find(|h| equal(&h.name, &word)) {
            return found(Symbols::handler_entry(handler));
        }
        if let Some(library) = index.libraries.get(&word)
            && library.access <= self.trust
        {
            return Some((range, library.entry.clone()));
        }
        let mut modules = self.module_items().into_iter();
        if let Some(item) = modules.find(|i| equal(&i.label, &word)) {
            return Some((range, item.doc));
        }
        let entry = index.doc(&word)?;
        let is_allowed = entry.access.is_none_or(|a| a <= self.trust);
        is_allowed.then_some((range, entry))
    }

    fn text_documentation(&self, position: usize) -> Option<(Range<usize>, Rc<Entry>)> {
        let units = self.units;
        let start = string_start(units, position);
        let end = (position..units.len())
            .find(|&i| units.is(i, '"') || units.is(i, '\n'))
            .unwrap_or(units.len());
        let range = start + 1..end.max(start + 1);
        let key = units.text(range.clone());
        let call = enclosing_call(units, start, false)?.callee;
        let entry = if matches!(&*call, "l10n" | "tr" | "l10nPlural") {
            Entry {
                returns: Some("string".into()),
                ..Entry::new(
                    &key,
                    "string",
                    "Localization",
                    format!("l10n(\"{key}\") -> string"),
                    format!("Localized string key \"{key}\"."),
                )
            }
        } else if IMAGE_CALLS.contains(&&*call) {
            Entry::new(
                &key,
                "string",
                "Images",
                format!("Image(\"{key}\")"),
                format!("Theme image, SF Symbol, or host image source \"{key}\"."),
            )
        } else {
            return None;
        };
        Some((range, entry.into()))
    }

    fn member_documentation(
        &self,
        range: Range<usize>,
        word: &str,
    ) -> Option<(Range<usize>, Rc<Entry>)> {
        let (units, symbols, index) = (self.units, self.symbols, self.index);
        let dot = range.start - 1;
        let found = |entry: Entry| Some((range.clone(), Rc::new(entry)));
        if let Some(call) = enclosing_call(units, dot, false)
            && let Some(entry) = physics::kind(&call.callee, call.label.as_deref(), word)
        {
            return found(entry);
        }
        if let Some(call) = enclosing_call(units, dot, true)
            && matches!(&*call.callee, "Physics" | "Scene3D")
            && let Some(entry) = physics::kind("fields", None, word)
        {
            return found(entry);
        }
        let chain = units.chain_before(dot);
        if let Some(root) = chain.first() {
            let name = format!("{}.{word}", chain.join("."));
            let whole = range.end.saturating_sub(length(&name))..range.end;
            if !symbols.aliases.contains_key(root)
                && let Some(library) = index.libraries.get(root)
            {
                let after_await = symbols.is_after_await(whole.start, false, units);
                if let Some(entry) = self.library_entry(library, &name, after_await) {
                    return Some((whole, entry.into()));
                }
                if let Some(group) = library.groups.get(&name[root.len() + 1..])
                    && group.access <= self.trust
                {
                    return Some((whole, group.entry.clone()));
                }
            }
            if chain.len() == 1 {
                if let Some(items) = self.module_members(root)
                    && let Some(item) = items.into_iter().find(|i| equal(&i.label, word))
                {
                    return Some((range, item.doc));
                }
                if let Some(cases) = symbols.enums.get(root)
                    && cases.iter().any(|c| c == word)
                {
                    return Some((range, enum_case(root, word).doc));
                }
                if let Some(ty) = symbols.variable_type(root, range.start)
                    && let Some(fields) = symbols.record_fields(ty)
                    && let Some((_, field)) = fields.iter().find(|(name, _)| name == word)
                {
                    let summary = format!("Field {word} of record type {ty}.");
                    return found(record_field(ty, word, field, summary));
                }
            }
        }
        let typed = || {
            let mut items = self.typed_members(&range)?.into_iter();
            items.find(|i| i.label == word).map(|i| i.doc)
        };
        let function = || index.doc(word).filter(|e| e.kind == "stdlib");
        let entry = if self.reads_value(dot, &chain) {
            typed().or_else(|| {
                if word == "cancel" {
                    Some(cancel().into())
                } else {
                    function()
                }
            })
        } else if word == "cancel" {
            Some(cancel().into())
        } else {
            let modifier = index.modifier_docs.get(word).cloned();
            modifier.or_else(function).or_else(typed)
        };
        Some((range.clone(), entry?))
    }

    fn reads_value(&self, dot: usize, chain: &[String]) -> bool {
        if let Some(root) = chain.first() {
            return !root.starts_with(char::is_uppercase);
        }
        let Some(last) = dot.checked_sub(1) else {
            return false;
        };
        if self.units.is(last, '?') || self.units.is(last, ']') {
            return true;
        }
        self.units.is(last, ')')
            && receiver_call(self.units, last).is_some_and(|call| {
                !self.index.modifier_docs.contains_key(&call)
                    && (is_builtin(&call) || self.symbols.functions.iter().any(|f| f.name == call))
            })
    }

    fn is_label(&self, word: &Range<usize>) -> bool {
        let next = (word.end..self.units.len()).find(|&i| !self.units.is(i, ' '));
        next.is_some_and(|i| self.units.is(i, ':'))
            && matches!(self.units.previous(word.start), Some('(' | ',' | '[' | '{'))
    }
}

fn enum_case(name: &str, case: &str) -> Item {
    let entry = Entry::new(
        case,
        "enumCase",
        format!("Enum · {name}"),
        format!("{name}.{case}"),
        format!("Case {case} of enum {name}."),
    );
    Item::new(entry, "enumCase", case).detailed(name)
}

fn record_field(ty: &str, name: &str, field: &str, summary: String) -> Entry {
    let category = format!("Type · {ty}");
    Entry {
        returns: Some(field.into()),
        ..Entry::new(name, "field", category, format!("{name}: {field}"), summary)
    }
}

fn starts_value(token: &Token, question: &Token) -> bool {
    match token.kind {
        TokenKind::Ident(_) => token.loc.line == question.loc.line,
        TokenKind::Number(..) | TokenKind::Pixels(_) | TokenKind::String(_) => true,
        TokenKind::Symbol(symbol) => matches!(symbol, "." | "(" | "[" | "-" | "!"),
        TokenKind::Eof => false,
    }
}

fn has_types(tokens: &[Token]) -> bool {
    if tokens.last().is_none_or(|t| t.kind != TokenKind::Eof) {
        return true;
    }
    let mut in_header = false;
    for i in 0..tokens.len() - 1 {
        match &tokens[i].kind {
            TokenKind::Ident(word) => match word.as_str() {
                "type" | "enum" if tokens.ident(i + 1).is_some() => return true,
                "import" | "from" if tokens.string(i + 1).is_some() => return true,
                "state" | "var" | "let" if tokens.is_symbol(i + 2, ":") => return true,
                "func" => in_header = true,
                _ => {}
            },
            TokenKind::Symbol(")") => in_header = false,
            TokenKind::Symbol(":" | "<") if in_header => return true,
            TokenKind::Symbol("->") => return true,
            _ => {}
        }
    }
    false
}
