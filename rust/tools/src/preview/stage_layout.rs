use super::swift::{Rect, Size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameStyle {
    None,
    Sheet,
    FloatingPanel,
    SidePanel,
    Widget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevicePreset {
    Fit,
    Compact320,
    Sheet380,
    Panel480,
    Wide640,
    FloatingPanel,
    SidePanel,
    WidgetCompact,
    WidgetLarge,
}

impl DevicePreset {
    pub const ALL: [DevicePreset; 9] = [
        Self::Fit,
        Self::Compact320,
        Self::Sheet380,
        Self::Panel480,
        Self::Wide640,
        Self::FloatingPanel,
        Self::SidePanel,
        Self::WidgetCompact,
        Self::WidgetLarge,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::Compact320 => "compact320",
            Self::Sheet380 => "sheet380",
            Self::Panel480 => "panel480",
            Self::Wide640 => "wide640",
            Self::FloatingPanel => "floatingPanel",
            Self::SidePanel => "sidePanel",
            Self::WidgetCompact => "widgetCompact",
            Self::WidgetLarge => "widgetLarge",
        }
    }

    pub fn size(self) -> Option<Size> {
        Some(match self {
            Self::Fit => return None,
            Self::Compact320 => Size::new(320.0, 0.0),
            Self::Sheet380 => Size::new(380.0, 0.0),
            Self::Panel480 => Size::new(480.0, 0.0),
            Self::Wide640 => Size::new(640.0, 0.0),
            Self::FloatingPanel => Size::new(360.0, 480.0),
            Self::SidePanel => Size::new(320.0, 560.0),
            Self::WidgetCompact => Size::new(290.0, 156.0),
            Self::WidgetLarge => Size::new(290.0, 320.0),
        })
    }

    pub fn frame_style(self) -> FrameStyle {
        match self {
            Self::Fit => FrameStyle::None,
            Self::Compact320 | Self::Sheet380 | Self::Panel480 | Self::Wide640 => FrameStyle::Sheet,
            Self::FloatingPanel => FrameStyle::FloatingPanel,
            Self::SidePanel => FrameStyle::SidePanel,
            Self::WidgetCompact | Self::WidgetLarge => FrameStyle::Widget,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageLayout {
    pub stage: Rect,
    pub header: Rect,
    pub body: Rect,
    pub body_bounds: Rect,
    pub preview: Rect,
    pub corner: f64,
    pub body_corner: f64,
}

impl StageLayout {
    pub fn new(bounds: Size, preset: DevicePreset, preview_width: Option<f64>, zoom: f64) -> Self {
        let style = preset.frame_style();
        let header_height = if matches!(style, FrameStyle::FloatingPanel | FrameStyle::SidePanel) { 28.0 } else { 0.0 };
        let padding = if style == FrameStyle::None { 0.0 } else { 18.0 };
        let available_width = 120f64.max(bounds.width - padding * 2.0);
        let available_height = 120f64.max(bounds.height - padding * 2.0);

        let (width, height);
        if let (Some(preview_width), FrameStyle::Sheet) = (preview_width, style) {
            width = preview_width.min(available_width / zoom);
            height = 120f64.max(available_height / zoom);
        } else if let Some(size) = preset.size() {
            width = size.width;
            height = if size.height > 0.0 { size.height } else { 120f64.max(available_height / zoom) };
        } else {
            width = 120f64.max(bounds.width / zoom);
            height = 120f64.max(bounds.height / zoom);
        }

        let scaled_width = (width * zoom).round();
        let scaled_height = ((height + header_height) * zoom).round();
        let scaled_header = (header_height * zoom).round();
        let scaled_body = (height * zoom).round();
        let x = padding.max(((bounds.width - scaled_width) / 2.0).floor());
        let y = if style == FrameStyle::None { 0.0 } else { padding.max(((bounds.height - scaled_height) / 2.0).floor()) };
        let corner = Self::corner(style);
        StageLayout {
            stage: Rect::new(x, y, scaled_width, scaled_height),
            header: Rect::new(0.0, 0.0, scaled_width, scaled_header),
            body: Rect::new(0.0, scaled_header, scaled_width, scaled_body),
            body_bounds: Rect::new(0.0, 0.0, scaled_width / zoom, scaled_body / zoom),
            preview: Rect::new(0.0, 0.0, width, height),
            corner,
            body_corner: if header_height == 0.0 { corner / zoom } else { 0.0 },
        }
    }

    fn corner(style: FrameStyle) -> f64 {
        match style {
            FrameStyle::None => 0.0,
            FrameStyle::Sheet | FrameStyle::SidePanel => 10.0,
            FrameStyle::FloatingPanel => 14.0,
            FrameStyle::Widget => 18.0,
        }
    }

    pub fn zoom(value: f64) -> f64 {
        2f64.min(0.5f64.max(value))
    }

    pub fn preset(for_width: Option<f64>, current: DevicePreset) -> Option<DevicePreset> {
        let Some(width) = for_width else {
            return (current.frame_style() == FrameStyle::Sheet).then_some(DevicePreset::Fit);
        };
        let presets = [DevicePreset::Compact320, DevicePreset::Sheet380, DevicePreset::Panel480, DevicePreset::Wide640];
        Some(
            presets
                .into_iter()
                .find(|p| (width - p.size().map_or(0.0, |s| s.width)).abs() < 1.0)
                .unwrap_or(DevicePreset::Sheet380),
        )
    }

    pub fn inspector_label(size: Size, target: Rect, bounds: Size) -> Rect {
        let width = (bounds.width - 16.0).min(size.width);
        let height = 20.0;
        let x = 8f64.max((bounds.width - width - 8.0).min(target.min_x()));
        let above = target.min_y() - height - 6.0;
        let y = if above >= 8.0 { above } else { (bounds.height - height - 8.0).min(target.max_y() + 6.0) };
        Rect::new(x.round(), y.round(), width.round(), height)
    }

    pub fn performance_label(width: f64, bounds: Size) -> Rect {
        let width = (bounds.width - 16.0).min(width + 16.0);
        Rect::new(8f64.max(bounds.width - width - 10.0), 8.0, width, 22.0)
    }
}
