use crate::{
    Frame,
    list::{BoxShape, Error, Picture},
    page_images::ImageAsset,
    page_paint::ImageRequest,
    page_text::TextRequest,
    runtime::{Align, DisplayLayer, Snapshot, packed},
    search_icon::{IconMark, SearchIcon},
};
use loom_runtime::{
    controls::{
        Point,
        search::{Layout, Search},
    },
    identity::InstanceId,
    layout::{
        style::flag,
        tree::{Kind, bit},
    },
    model::Value,
};

pub struct SearchField {
    identity: InstanceId,
    frame: Frame,
    rtl: bool,
    model: Search,
    tint: Option<u32>,
    gray: u32,
}

impl SearchField {
    pub fn read(
        s: &Snapshot<'_, '_>,
        layer: &DisplayLayer,
        request: &TextRequest<'_>,
    ) -> Result<Option<Self>, Error> {
        let node = s.layout.layout.tree.n(layer.element);
        if node.kind != Kind::SearchField
            || s.layout
                .layout
                .tree
                .style(layer.element)
                .has(flag::BARE_SEARCH)
        {
            return Ok(None);
        }
        let tint = s
            .layout
            .paint(layer.element)
            .tint
            .shown()
            .map(|ink| packed(s.layout.theme.rgba(ink), 1.));
        let gray = packed(
            s.layout
                .theme
                .color_or(loom_runtime::display::Ink::NONE, "grayIcon", "secondary"),
            1.,
        );
        Ok(Some(Self {
            identity: request.identity,
            frame: Frame {
                width: node.frame.width,
                height: node.frame.height,
                ..layer.frame
            },
            rtl: node.has(bit::RTL),
            model: Search {
                focused: s.layout.search_is_open(layer.instance, request.identity),
                loading: s.layout.search_is_loading(layer.element),
                text: request.alignment != Align::Center,
                ..Search::default()
            },
            tint,
            gray,
        }))
    }

    pub fn clip(frame: Frame, rtl: bool, loading: bool, images: &[Picture], icons: &[IconMark]) -> Frame {
        let drawn = icons.iter().find(|mark| mark.icon == SearchIcon::Clear);
        let side = SearchIcon::Clear.side();
        let clear = match (drawn, images) {
            (Some(mark), _) => mark.frame,
            _ if loading => Frame { width: side, height: side, ..frame },
            (None, [clear, rest @ ..]) if rest.len() + icons.len() == 1 => clear.image,
            _ => return frame,
        };
        let layout = Layout {
            size: Point {
                x: frame.width,
                y: frame.height,
            },
            clear_size: Point {
                x: clear.width,
                y: clear.height,
            },
            left: true,
            ..Default::default()
        };
        let area = layout.label_area(false, rtl).0;
        Frame {
            x: frame.x + area.x,
            y: frame.y + area.y,
            ..area
        }
    }

    pub fn magnifier(images: &[Picture], icons: &[IconMark]) -> Option<usize> {
        let drawn = icons.iter().position(|mark| mark.icon == SearchIcon::Magnifier);
        drawn.map(|at| images.len() + at).or(images.len().checked_sub(1))
    }

    pub fn query_area(&self, output: &crate::page_text::TextOutput<'_>) -> Frame {
        Self::clip(self.frame, self.rtl, self.model.loading, output.written_pictures(), output.written_icons())
    }

    pub fn icon(
        request: &TextRequest<'_>,
        name: impl Into<std::borrow::Cow<'static, str>>,
        side: f64,
        tint: Option<u32>,
        gray: u32,
    ) -> ImageRequest<'static> {
        ImageRequest {
            identity: request.identity,
            name: name.into(),
            shape: BoxShape {
                frame: Frame {
                    width: side,
                    height: side,
                    ..Default::default()
                },
                ..Default::default()
            },
            placement: Default::default(),
            sampling: Default::default(),
            mode: "fit".into(),
            tint_rgba: tint,
            accent_rgba: gray,
            current_rgba: gray,
            tint: Value::Null,
            symbol: Value::Null,
            grayscale: false,
            inline_emoji: false,
            original_colors: true,
            asked: None,
            optional: true,
            bitmap: false,
            placeholder_gradient: None,
            first: None,
        }
    }

    pub fn requests(&self, request: &TextRequest<'_>) -> Vec<ImageRequest<'static>> {
        let make = |name, side, tint| Self::icon(request, name, side, tint, self.gray);
        let mut requests = vec![make("icon.searchField", 20., self.tint)];
        if self.model.clear() {
            requests.push(make("icon.searchClear", 16., None));
        }
        requests
    }

    pub fn paint(
        &self,
        size: [f64; 2],
        scale: f64,
        assets: &[Option<ImageAsset>],
        output: &mut crate::page_text::TextOutput<'_>,
    ) -> Result<[f64; 2], Error> {
        let search = assets.first().and_then(Option::as_ref);
        let clear = assets.get(1).and_then(Option::as_ref);
        let layout = Layout {
            size: Point {
                x: self.frame.width,
                y: self.frame.height,
            },
            placeholder_size: Point {
                x: size[0].ceil() + 4.,
                y: size[1].ceil(),
            },
            image_size: SearchIcon::Magnifier.size(search),
            clear_size: SearchIcon::Clear.size(clear),
            left: self.model.shows_text(),
            ..Default::default()
        };
        let placed = |mut frame: Frame| {
            if self.rtl {
                frame.x = self.frame.width - frame.x - frame.width;
            }
            frame.x += self.frame.x;
            frame.y += self.frame.y;
            frame
        };
        if self.model.clear() {
            SearchIcon::Clear.place(clear, placed(layout.clear(scale)), self.gray, output)?;
        }
        let holder = layout.holder();
        let icon = layout.icon();
        let mut place = Frame {
            x: holder.x + icon.x,
            y: holder.y + icon.y,
            ..icon
        };
        let side = if self.rtl { self.frame.width - place.x - place.width } else { place.x };
        let shift = output.slide_search(self.identity, side, self.model.focused);
        place.x += if self.rtl { -shift } else { shift };
        SearchIcon::Magnifier.place(search, placed(place), self.tint.unwrap_or(self.gray), output)?;
        let x = if !self.model.text {
            let left = holder.x + layout.placeholder().x + 2.;
            if self.rtl {
                self.frame.width - left - size[0].ceil()
            } else {
                left
            }
        } else {
            output.shift_query(shift);
            layout.label_area(false, self.rtl).0.x
        };
        Ok([
            self.frame.x + x + shift,
            self.frame.y + (self.frame.height - size[1]) / 2.,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_clip_reserves_the_measured_clear_icon_at_either_edge() {
        let bounds = Frame {
            x: 30.,
            y: 23.,
            width: 190.,
            height: 30.,
        };
        let picture = |side| Picture {
            handle: 1,
            time: 0.,
            shape: Default::default(),
            image: Frame {
                width: side,
                height: side,
                ..Default::default()
            },
            tint: None,
            opacity: 1.,
            grows: 0.,
        };
        let icons = [picture(13.), picture(12.)];
        let mark = |icon| IconMark { icon, frame: bounds, color: 0 };
        let (clear, magnifier) = (mark(SearchIcon::Clear), mark(SearchIcon::Magnifier));
        assert_eq!(SearchField::magnifier(&icons, &[]), Some(1));
        assert_eq!(SearchField::magnifier(&icons[..1], &[clear]), Some(0));
        assert_eq!(SearchField::magnifier(&icons[..1], &[magnifier]), Some(1));
        assert_eq!(SearchField::magnifier(&[], &[clear, magnifier]), Some(1));
        assert_eq!(SearchField::magnifier(&[], &[]), None);
        assert_eq!(SearchField::clip(bounds, false, false, &icons[..1], &[]), bounds);
        let loading = SearchField::clip(bounds, false, true, &icons[..1], &[]);
        assert_eq!(loading, Frame { x: 68., width: 113., ..bounds });
        let left = SearchField::clip(bounds, false, false, &icons, &[]);
        let right = SearchField::clip(bounds, true, false, &icons, &[]);
        assert_eq!(
            left,
            Frame {
                x: 68.,
                width: 119.,
                ..bounds
            }
        );
        assert_eq!(
            right,
            Frame {
                x: 63.,
                width: 119.,
                ..bounds
            }
        );
    }
}
