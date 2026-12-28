//! `EditorTreeModel` of `EditorTree.swift`, over a small element tree with the identity and the weak parent the Swift class has.
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

/// An element of the preview's tree: what the editor's outline reads of the runtime's `Element`.
pub struct Element {
    pub kind: String,
    pub id: String,
    pub hidden: bool,
    pub lazy_rows: Option<i64>,
    rendered: Cell<bool>,
    parent: RefCell<Weak<Element>>,
    children: RefCell<Vec<Rc<Element>>>,
}

impl Element {
    pub fn new(kind: &str, id: &str) -> Rc<Self> {
        Self::with(kind, id, false, true, None)
    }

    pub fn with(
        kind: &str,
        id: &str,
        hidden: bool,
        rendered: bool,
        lazy_rows: Option<i64>,
    ) -> Rc<Self> {
        Rc::new(Self {
            kind: kind.into(),
            id: id.into(),
            hidden,
            lazy_rows,
            rendered: Cell::new(rendered),
            parent: RefCell::new(Weak::new()),
            children: RefCell::new(vec![]),
        })
    }

    pub fn rendered(&self) -> bool {
        self.rendered.get()
    }

    pub fn set_rendered(&self, rendered: bool) {
        self.rendered.set(rendered);
    }

    pub fn parent(&self) -> Option<Rc<Element>> {
        self.parent.borrow().upgrade()
    }

    pub fn children(&self) -> Vec<Rc<Element>> {
        self.children.borrow().clone()
    }

    pub fn add_child(parent: &Rc<Element>, child: &Rc<Element>) {
        *child.parent.borrow_mut() = Rc::downgrade(parent);
        parent.children.borrow_mut().push(child.clone());
    }

    /// Takes the element out of its parent, as the runtime does when a branch is replaced.
    pub fn detach(child: &Rc<Element>) {
        if let Some(parent) = child.parent() {
            parent
                .children
                .borrow_mut()
                .retain(|other| !Rc::ptr_eq(other, child));
        }
        *child.parent.borrow_mut() = Weak::new();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reload {
    Cells,
    Hierarchy,
}

#[derive(Default)]
pub struct EditorTreeModel {
    expanded_root: Option<Weak<Element>>,
    loaded_generation: Option<i64>,
}

fn same(a: Option<&Rc<Element>>, b: Option<&Rc<Element>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        _ => false,
    }
}

impl EditorTreeModel {
    pub fn new() -> Self {
        Self::default()
    }

    fn expanded(&self) -> Option<Rc<Element>> {
        self.expanded_root.as_ref().and_then(Weak::upgrade)
    }

    /// Whether the cells alone are refreshed (the same root and generation and rows outside the viewport) or the whole hierarchy.
    pub fn reload(
        &mut self,
        root: Option<&Rc<Element>>,
        generation: Option<i64>,
        has_offscreen_rows: impl FnOnce() -> bool,
    ) -> Reload {
        if let Some(generation) = generation
            && same(root, self.expanded().as_ref())
            && self.loaded_generation == Some(generation)
            && has_offscreen_rows()
        {
            return Reload::Cells;
        }
        self.loaded_generation = generation;
        Reload::Hierarchy
    }

    /// The root to expand when it is not the one expanded before.
    pub fn initial_expansion(&mut self, root: Option<&Rc<Element>>) -> Option<Rc<Element>> {
        let root = root?;
        if same(Some(root), self.expanded().as_ref()) {
            return None;
        }
        self.expanded_root = Some(Rc::downgrade(root));
        Some(root.clone())
    }
}

pub fn retained_selection(
    selected: Option<&Rc<Element>>,
    root: Option<&Rc<Element>>,
) -> Option<Rc<Element>> {
    let selected = selected?;
    (selected.parent().is_some() || same(Some(selected), root)).then(|| selected.clone())
}

/// The parents of an element, the root first.
pub fn ancestors(element: &Rc<Element>) -> Vec<Rc<Element>> {
    let mut parents = vec![];
    let mut parent = element.parent();
    while let Some(current) = parent {
        parent = current.parent();
        parents.push(current);
    }
    parents.reverse();
    parents
}

pub fn label(element: &Element) -> String {
    if element.id.is_empty() {
        element.kind.clone()
    } else {
        format!("{} #{}", element.kind, element.id)
    }
}

pub fn flags(element: &Element) -> String {
    let mut flags = vec![];
    if element.hidden {
        flags.push("hidden".to_string());
    } else if !element.rendered() {
        flags.push("culled".to_string());
    }
    if let Some(rows) = element.lazy_rows {
        flags.push(format!("lazy {rows}"));
    }
    flags.join(" ")
}

fn visit<Row>(
    element: &Rc<Element>,
    depth: usize,
    limit: i64,
    rows: &mut Vec<Row>,
    make_row: &mut impl FnMut(&Rc<Element>, usize, usize) -> Row,
) {
    if rows.len() as i64 >= limit {
        return;
    }
    let row = make_row(element, rows.len(), depth);
    rows.push(row);
    for child in element.children() {
        visit(&child, depth + 1, limit, rows, make_row);
    }
}

/// The rows of the tree in preorder, `limit` at most, made by `make_row(element, index, depth)`.
pub fn rows<Row>(
    root: &Rc<Element>,
    limit: i64,
    mut make_row: impl FnMut(&Rc<Element>, usize, usize) -> Row,
) -> Vec<Row> {
    let mut rows = vec![];
    visit(root, 0, limit, &mut rows, &mut make_row);
    rows
}
