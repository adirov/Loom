use super::{
    Error, Snapshot, desktop_rows, packed,
    resources::{Face, Paragraphs, ShapedText},
};
use loom_render::{
    edit_menu::{EditMenu, EditMenuColors, EditMenuDrawing, EditOffer, Pose, SIDE, ShownEditMenu, WIDEST},
    runtime::{Align, Page, Point},
    tooltip::Ink,
};

struct Drawn {
    menu: EditMenu,
    pose: Pose,
    _titles: Vec<ShapedText>,
}

#[derive(Default)]
pub(super) struct EditMenus {
    drawn: Vec<Drawn>,
    look: Option<(EditMenuColors, (u64, u64))>,
    generation: u64,
}

fn face(color: u32) -> Face<'static> {
    Face { family: super::family(400.), size: 13., weight: 400., flags: 0, color }
}

fn look(snapshot: &Snapshot<'_, '_>) -> (EditMenuColors, (u64, u64)) {
    let theme = &snapshot.layout.theme;
    let color = |token, opacity| packed(theme.color(Ink::NONE, token), opacity);
    let colors = EditMenuColors {
        text: color("text", 1.),
        disabled: color("text", 0.35),
        card: color("card", 1.),
        separator: color("separator", 1.),
        accent: color("accent", 1.),
    };
    (colors, (snapshot.session_id, snapshot.resources))
}

impl EditMenus {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_current(&self, snapshot: &Snapshot<'_, '_>) -> bool {
        let mut shown = snapshot.edit_menus.iter().flatten().peekable();
        if shown.peek().is_none() && self.drawn.is_empty() {
            return true;
        }
        self.look == Some(look(snapshot))
            && self.drawn.iter().map(|drawn| (&drawn.menu, drawn.pose)).eq(shown.map(|shown| (shown.menu, shown.pose)))
    }

    pub fn open(paragraphs: &mut Paragraphs, page: &mut Page<'_>, click: Point, offer: EditOffer) -> Result<(), Error> {
        let mut widest: f64 = 0.;
        for offered in &offer.commands {
            let laid = desktop_rows::plain(paragraphs, &offered.title, face(0), WIDEST, 1)?;
            widest = widest.max(laid.measured(&mut Vec::new(), WIDEST)?.size.width);
        }
        page.show_edit_menu(click, offer, widest);
        Ok(())
    }

    pub fn prepare(
        &mut self,
        drawings: &mut Vec<EditMenuDrawing>,
        paragraphs: &mut Paragraphs,
        snapshot: &Snapshot<'_, '_>,
    ) -> Result<(), Error> {
        if self.is_current(snapshot) {
            return Ok(());
        }
        self.generation += 1;
        let look = look(snapshot);
        let keeps = self.look.replace(look) == Some(look);
        let mut former: Vec<_> = self.drawn.drain(..).zip(drawings.drain(..)).filter(|_| keeps).collect();
        for &ShownEditMenu { menu, pose } in snapshot.edit_menus.iter().flatten() {
            let (drawn, drawing) = match former.iter().position(|(drawn, _)| drawn.menu == *menu) {
                Some(index) => {
                    let (drawn, mut drawing) = former.swap_remove(index);
                    drawing.pose(menu, pose);
                    (Drawn { pose, ..drawn }, drawing)
                }
                None => draw(paragraphs, &look.0, menu, pose)?,
            };
            self.drawn.push(drawn);
            drawings.push(drawing);
        }
        Ok(())
    }
}

fn draw(paragraphs: &mut Paragraphs, colors: &EditMenuColors, menu: &EditMenu, pose: Pose) -> Result<(Drawn, EditMenuDrawing), Error> {
    let mut lines = Vec::new();
    let mut titles = Vec::new();
    let mut widths = Vec::new();
    for (index, row) in menu.rows.iter().enumerate() {
        let room = (row.frame.width - SIDE * 2.).max(0.);
        let laid = desktop_rows::plain(paragraphs, &row.title, face(colors.title(menu, index)), room, 1)?;
        let measured = laid.measured(&mut widths, room)?;
        let (align, shift) = if menu.right_to_left { (Align::End, room - measured.size.width) } else { (Align::Start, 0.) };
        let y = row.frame.y + (row.frame.height - measured.size.height) / 2.;
        measured.place([row.frame.x + SIDE + shift, y], align, false, &mut lines)?;
        titles.push(laid.block);
    }
    let drawing = EditMenuDrawing::new(menu, colors, lines, pose);
    Ok((Drawn { menu: menu.clone(), pose, _titles: titles }, drawing))
}
