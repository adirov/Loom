use std::rc::Rc;

use crate::{Expr, Record, TimerKind, Value};

macro_rules! node_kinds {
    ($($case:ident = $name:literal => $id:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum NodeKind {
            $($case = $id),*
        }

        impl NodeKind {
            pub const ALL: &[NodeKind] = &[$(NodeKind::$case),*];

            pub fn name(self) -> &'static str {
                match self {
                    $(NodeKind::$case => $name),*
                }
            }
        }
    };
}

macro_rules! prop_keys {
    ($($case:ident = $name:literal => $id:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u16)]
        pub enum PropKey {
            $($case = $id),*
        }

        impl PropKey {
            pub const ALL: &[PropKey] = &[$(PropKey::$case),*];

            pub fn name(self) -> &'static str {
                match self {
                    $(PropKey::$case => $name),*
                }
            }
        }
    };
}

node_kinds! {
    Vstack = "vstack" => 0,
    Hstack = "hstack" => 1,
    Zstack = "zstack" => 2,
    Text = "text" => 3,
    Image = "image" => 4,
    Spacer = "spacer" => 5,
    Divider = "divider" => 6,
    Button = "button" => 7,
    Toggle = "toggle" => 8,
    TextField = "textField" => 9,
    Slider = "slider" => 10,
    Progress = "progress" => 11,
    Scroll = "scroll" => 12,
    List = "list" => 13,
    Grid = "grid" => 14,
    Conditional = "conditional" => 15,
    ForEach = "forEach" => 16,
    Rect = "rect" => 17,
    Circle = "circle" => 18,
    Group = "group" => 19,
    Wrap = "wrap" => 20,
    Spinner = "spinner" => 21,
    StepSlider = "stepSlider" => 22,
    Media = "media" => 23,
    Scene3D = "scene3D" => 24,
    Particles = "particles" => 25,
    Segments = "segments" => 26,
    Fits = "fits" => 27,
    Bind = "bind" => 28,
    Svg = "svg" => 29,
    Hscroll = "hscroll" => 30,
    RadialProgress = "radialProgress" => 31,
    InfiniteProgress = "infiniteProgress" => 32,
    Hlist = "hlist" => 33,
    VoiceBlob = "voiceBlob" => 34,
    PieChart = "pieChart" => 35,
    SearchField = "searchField" => 36,
    TokenField = "tokenField" => 37,
    FireTimer = "fireTimer" => 38,
    TimePicker = "timePicker" => 39,
    ColorPicker = "colorPicker" => 41,
    CodeField = "codeField" => 42,
    Chart = "chart" => 43,
    ChartPreview = "chartPreview" => 44,
    ChartLegend = "chartLegend" => 45,
    KeyEntry = "keyEntry" => 47,
    GlassWave = "glassWave" => 48,
    Waveform = "waveform" => 200,
    StoryRing = "storyRing" => 201,
    CheckBox = "checkBox" => 202,
    RadioButton = "radioButton" => 203,
    ComboBox = "comboBox" => 204,
}

prop_keys! {
    Text = "text" => 0,
    Spacing = "spacing" => 1,
    Align = "align" => 2,
    Padding = "padding" => 3,
    PaddingH = "paddingH" => 4,
    PaddingV = "paddingV" => 5,
    PaddingTop = "paddingTop" => 6,
    PaddingBottom = "paddingBottom" => 7,
    PaddingLeading = "paddingLeading" => 8,
    PaddingTrailing = "paddingTrailing" => 9,
    Width = "width" => 10,
    Height = "height" => 11,
    MinWidth = "minWidth" => 12,
    MaxWidth = "maxWidth" => 13,
    MinHeight = "minHeight" => 14,
    MaxHeight = "maxHeight" => 15,
    Grow = "grow" => 16,
    Background = "background" => 17,
    Foreground = "foreground" => 18,
    CornerRadius = "cornerRadius" => 19,
    BorderColor = "borderColor" => 20,
    BorderWidth = "borderWidth" => 21,
    Opacity = "opacity" => 22,
    Shadow = "shadow" => 23,
    Font = "font" => 24,
    FontSize = "fontSize" => 25,
    FontWeight = "fontWeight" => 26,
    LineLimit = "lineLimit" => 27,
    TextAlign = "textAlign" => 28,
    Image = "image" => 29,
    Value = "value" => 30,
    MinValue = "minValue" => 31,
    MaxValue = "maxValue" => 32,
    Placeholder = "placeholder" => 33,
    Columns = "columns" => 34,
    OnTap = "onTap" => 35,
    OnChange = "onChange" => 36,
    Binding = "binding" => 37,
    Condition = "condition" => 38,
    Items = "items" => 39,
    Key = "key" => 40,
    Hidden = "hidden" => 41,
    Clip = "clip" => 42,
    Animation = "animation" => 43,
    OffsetX = "offsetX" => 44,
    OffsetY = "offsetY" => 45,
    Scale = "scale" => 46,
    Rotation = "rotation" => 47,
    Id = "id" => 48,
    AccessibilityLabel = "accessibilityLabel" => 49,
    Tint = "tint" => 50,
    Transition = "transition" => 51,
    Aspect = "aspect" => 52,
    Monospaced = "monospaced" => 53,
    Strikethrough = "strikethrough" => 54,
    Underline = "underline" => 55,
    Selectable = "selectable" => 56,
    Priority = "priority" => 57,
    Disabled = "disabled" => 58,
    PressColor = "pressColor" => 59,
    Justify = "justify" => 60,
    OnMenu = "onMenu" => 61,
    TapOnPress = "tapOnPress" => 62,
    Secure = "secure" => 63,
    Limit = "limit" => 64,
    Steps = "steps" => 65,
    Markers = "markers" => 66,
    Markdown = "markdown" => 67,
    OnLink = "onLink" => 68,
    AccessibilityRole = "accessibilityRole" => 69,
    AccessibilityValue = "accessibilityValue" => 70,
    AccessibilityHelp = "accessibilityHelp" => 71,
    Keyframes = "keyframes" => 72,
    MatchedGeometry = "matchedGeometry" => 73,
    OnDrag = "onDrag" => 74,
    Gradient = "gradient" => 75,
    ShadowStyle = "shadowStyle" => 76,
    Blur = "blur" => 77,
    Rotation3D = "rotation3D" => 78,
    Mask = "mask" => 79,
    PathData = "pathData" => 80,
    PressScale = "pressScale" => 81,
    Particles = "particles" => 82,
    Replicate = "replicate" => 83,
    Transform = "transform" => 84,
    Anchor = "anchor" => 85,
    Blend = "blend" => 86,
    Backdrop = "backdrop" => 87,
    Stroke = "stroke" => 88,
    Dash = "dash" => 89,
    LineCap = "lineCap" => 90,
    LineJoin = "lineJoin" => 91,
    FillRule = "fillRule" => 92,
    Speed = "speed" => 93,
    TimeOffset = "timeOffset" => 94,
    BeginTime = "beginTime" => 95,
    Scrub = "scrub" => 96,
    MaskContent = "maskContent" => 97,
    Compact = "compact" => 98,
    PixelCenter = "pixelCenter" => 99,
    Margin = "margin" => 100,
    MarginH = "marginH" => 101,
    MarginV = "marginV" => 102,
    MarginTop = "marginTop" => 103,
    MarginBottom = "marginBottom" => 104,
    MarginLeading = "marginLeading" => 105,
    MarginTrailing = "marginTrailing" => 106,
    LineHeight = "lineHeight" => 107,
    LineHeightPoints = "lineHeightPoints" => 108,
    Corners = "corners" => 109,
    BorderSides = "borderSides" => 110,
    AlignSelf = "alignSelf" => 111,
    Svg = "svg" => 112,
    Rasterize = "rasterize" => 113,
    OnMove = "onMove" => 114,
    HoverColor = "hoverColor" => 115,
    PressOpacity = "pressOpacity" => 116,
    OnLongPress = "onLongPress" => 117,
    Progress = "progress" => 118,
    LineWidth = "lineWidth" => 119,
    Twist = "twist" => 120,
    Clockwise = "clockwise" => 121,
    CancelIcon = "cancelIcon" => 122,
    IconOffset = "iconOffset" => 123,
    Inset = "inset" => 124,
    Spans = "spans" => 125,
    ContentMode = "contentMode" => 126,
    Crossfade = "crossfade" => 127,
    Step = "step" => 128,
    AccessibilityAction = "accessibilityAction" => 129,
    OnAccessibilityAction = "onAccessibilityAction" => 130,
    Counter = "counter" => 131,
    CounterCount = "counterCount" => 132,
    CounterKerned = "counterKerned" => 133,
    CounterReversed = "counterReversed" => 134,
    Shader = "shader" => 135,
    Sticky = "sticky" => 136,
    Reveal = "reveal" => 137,
    OnReveal = "onReveal" => 138,
    Truncation = "truncation" => 139,
    Checkmark = "checkmark" => 140,
    Cutout = "cutout" => 141,
    Badge = "badge" => 142,
    Animated = "animated" => 143,
    Force = "force" => 144,
    SmoothFonts = "smoothFonts" => 145,
    ScaleX = "scaleX" => 146,
    ScaleY = "scaleY" => 147,
    ColorAnimation = "colorAnimation" => 148,
    ContentTransition = "contentTransition" => 149,
    HardEdges = "hardEdges" => 150,
    PlaceholderLines = "placeholderLines" => 151,
    Physics = "physics" => 152,
    Body = "body" => 153,
    OffTint = "offTint" => 154,
    DisabledTint = "disabledTint" => 155,
    Rich = "rich" => 156,
    OnSwipe = "onSwipe" => 157,
    Blobs = "blobs" => 158,
    Joint = "joint" => 159,
    OnHover = "onHover" => 160,
    Allow = "allow" => 161,
    Scene3d = "scene3d" => 162,
    Node3d = "node3d" => 163,
    PreventsCapture = "preventsCapture" => 164,
    Panel3d = "panel3d" => 165,
    Prefix = "prefix" => 166,
    OnRemove = "onRemove" => 167,
    Hold = "hold" => 168,
    Linear = "linear" => 169,
    Playback = "playback" => 170,
    OnScrub = "onScrub" => 171,
    FontDesign = "fontDesign" => 172,
    Roll = "roll" => 173,
    ZIndex = "zIndex" => 174,
    Suffix = "suffix" => 175,
    MoveDisabled = "moveDisabled" => 176,
    HoverImage = "hoverImage" => 177,
    PressImage = "pressImage" => 178,
    HoverTint = "hoverTint" => 179,
    PressTint = "pressTint" => 180,
    Cursor = "cursor" => 181,
    Backface = "backface" => 182,
    Cube = "cube" => 183,
    OnDrop = "onDrop" => 184,
    OnDropHover = "onDropHover" => 185,
    DropKinds = "dropKinds" => 186,
    CeilShares = "ceilShares" => 187,
    Vertical = "vertical" => 188,
    Tooltip = "tooltip" => 189,
    Pager = "pager" => 192,
    Position = "position" => 193,
    OnPage = "onPage" => 194,
    RowSpacing = "rowSpacing" => 195,
    MinCellWidth = "minCellWidth" => 196,
    CellHeight = "cellHeight" => 197,
    Section = "section" => 198,
    GlassGroup = "glassGroup" => 199,
    OnDoubleTap = "onDoubleTap" => 200,
    AboveNatives = "aboveNatives" => 201,
    Knob = "knob" => 202,
    Origin = "origin" => 203,
    OnFocus = "onFocus" => 204,
    Loading = "loading" => 205,
    ChartType = "chartType" => 206,
    Series = "series" => 207,
    AxisX = "axisX" => 208,
    ChartRange = "chartRange" => 209,
    ChartVisible = "chartVisible" => 210,
    ChartOptions = "chartOptions" => 211,
    OnZoom = "onZoom" => 212,
    OnZoomOut = "onZoomOut" => 213,
    StrikeStyle = "strikeStyle" => 215,
    FirstLineIndent = "firstLineIndent" => 216,
    LoadMore = "loadMore" => 217,
    AccessibilitySelected = "accessibilitySelected" => 218,
    Game = "game" => 219,
    Sound = "sound" => 220,
    Audio = "audio" => 221,
    AccessibilityUnclippedFrame = "accessibilityUnclippedFrame" => 222,
    OnAccessibilityPress = "onAccessibilityPress" => 223,
    Overlapping = "overlapping" => 224,
    Elastic = "elastic" => 225,
    HitThrough = "hitThrough" => 226,
    StripWheel = "stripWheel" => 227,
    ScrollBinding = "scrollBinding" => 228,
    GeometryBinding = "geometryBinding" => 229,
    MenuPoint = "menuPoint" => 230,
    TapPoint = "tapPoint" => 231,
    OnMagnify = "onMagnify" => 232,
    OnRotate = "onRotate" => 233,
    OnPress = "onPress" => 234,
    OnScroll = "onScroll" => 235,
    ScrollIndicators = "scrollIndicators" => 236,
    BelowNatives = "belowNatives" => 237,
    YieldsToControls = "yieldsToControls" => 238,
    TakesFocus = "takesFocus" => 239,
    Controlled = "controlled" => 240,
    SecretField = "secretField" => 241,
    BlocksPaging = "blocksPaging" => 242,
    SwallowsScroll = "swallowsScroll" => 243,
    SecretText = "secretText" => 244,
    ContentInsets = "contentInsets" => 245,
    ScrollerInsets = "scrollerInsets" => 246,
    OnLook = "onLook" => 247,
    BendsBottom = "bendsBottom" => 248,
    AlphaMorphology = "alphaMorphology" => 249,
    PointerTransform = "pointerTransform" => 250,
    Sampling = "sampling" => 251,
    PixelSnap = "pixelSnap" => 252,
    DragThreshold = "dragThreshold" => 253,
    Focusable = "focusable" => 254,
    OnAccessibilityAdjust = "onAccessibilityAdjust" => 255,
    FontFeatures = "fontFeatures" => 256,
    LayoutDirection = "layoutDirection" => 257,
    FlipsForRightToLeft = "flipsForRightToLeft" => 258,
    Busy = "busy" => 259,
    Fit = "fit" => 260,
    GlassSize = "glassSize" => 261,
    AlignsOverflow = "alignsOverflow" => 262,
    OnTextAction = "onTextAction" => 263,
    SnapshotSource = "snapshotSource" => 264,
    AlongPath = "alongPath" => 265,
    LongPressDelay = "longPressDelay" => 266,
    OnAppear = "onAppear" => 267,
    OnDisappear = "onDisappear" => 268,
    EmbedState = "embedState" => 269,
    Symbol = "symbol" => 270,
    Kerning = "kerning" => 271,
    GlyphRange = "glyphRange" => 272,
    FlightSource = "flightSource" => 273,
    FlightTarget = "flightTarget" => 274,
    OnFlight = "onFlight" => 275,
    ChangeOf = "changeOf" => 276,
    OnChangeOf = "onChangeOf" => 277,
    HitShape = "hitShape" => 278,
    GlassWave = "glassWave" => 279,
    HoldsFirst = "holdsFirst" => 280,
    Grayscale = "grayscale" => 281,
    RenderingMode = "renderingMode" => 282,
    GreyTint = "greyTint" => 283,
    WindowPointerPress = "windowPointerPress" => 284,
    CaretColor = "caretColor" => 285,
    SecretFormat = "secretFormat" => 286,
    MorphRadius = "morphRadius" => 287,
    Ripple = "ripple" => 288,
    HoverPoint = "hoverPoint" => 289,
    RowHeight = "rowHeight" => 290,
    ContentType = "contentType" => 291,
    RowPin = "rowPin" => 292,
    ScrollPath = "scrollPath" => 293,
    Peaks = "peaks" => 1024,
    Bars = "bars" => 1025,
    StoryRing = "storyRing" => 1026,
    AppModifier = "appModifier" => 1027,
    BorderBackground = "borderBackground" => 1028,
    HoverBorder = "hoverBorder" => 1029,
    PressBorder = "pressBorder" => 1030,
    Italic = "italic" => 1031,
    RevealsSpoilers = "revealsSpoilers" => 1032,
    Ticks = "ticks" => 1033,
}

impl NodeKind {
    pub fn named(name: &str) -> Option<NodeKind> {
        use NodeKind::*;
        Some(match name {
            "VStack" => Vstack,
            "HStack" => Hstack,
            "ZStack" | "Physics" => Zstack,
            "Text" => Text,
            "Image" => Image,
            "Spacer" => Spacer,
            "Divider" => Divider,
            "Button" => Button,
            "Toggle" => Toggle,
            "CheckBox" => CheckBox,
            "RadioButton" => RadioButton,
            "TextField" => TextField,
            "Slider" => Slider,
            "Progress" | "ProgressBar" => Progress,
            "ScrollView" | "Scroll" => Scroll,
            "Pager" => Hscroll,
            "List" | "LazyVStack" | "LazyGrid" | "LazyVGrid" => List,
            "HList" | "LazyHStack" => Hlist,
            "Grid" => Grid,
            "Rect" | "Rectangle" | "Path" | "MetalView" | "Tilemap" | "Sprite" => Rect,
            "Circle" => Circle,
            "Group" => Group,
            "Wrap" | "Flow" => Wrap,
            "Spinner" => Spinner,
            "StepSlider" => StepSlider,
            "Media" => Media,
            "Scene3D" => Scene3D,
            "Particles" => Particles,
            "Segments" | "SegmentedControl" => Segments,
            "ComboBox" => ComboBox,
            "ViewThatFits" => Fits,
            "Svg" | "SVG" => Svg,
            "RadialProgress" => RadialProgress,
            "InfiniteProgress" | "ArcProgress" => InfiniteProgress,
            "VoiceBlob" => VoiceBlob,
            "PieChart" => PieChart,
            "SearchField" => SearchField,
            "TokenField" => TokenField,
            "FireTimer" => FireTimer,
            "TimePicker" => TimePicker,
            "Waveform" => Waveform,
            "ColorPicker" => ColorPicker,
            "CodeField" => CodeField,
            "Chart" => Chart,
            "ChartPreview" => ChartPreview,
            "ChartLegend" => ChartLegend,
            "StoryRing" => StoryRing,
            "GlassWave" => GlassWave,
            "KeyEntry" => KeyEntry,
            _ => return None,
        })
    }

    pub fn flips(self) -> bool {
        matches!(self, NodeKind::Toggle | NodeKind::CheckBox | NodeKind::RadioButton)
    }

    pub fn is_field_input(self) -> bool {
        matches!(self, NodeKind::SearchField | NodeKind::TokenField | NodeKind::TimePicker | NodeKind::CodeField)
    }

    pub fn is_transparent(self) -> bool {
        matches!(self, NodeKind::Conditional | NodeKind::ForEach | NodeKind::Group | NodeKind::Bind)
    }

    pub fn is_scroll(self) -> bool {
        matches!(self, NodeKind::Scroll | NodeKind::Hscroll)
    }
}

const PROP_ALIASES: &[(&str, PropKey)] = &[
    ("action", PropKey::OnTap),
    ("alignment", PropKey::Align),
    ("color", PropKey::Foreground),
    ("corner", PropKey::CornerRadius),
    ("design", PropKey::FontDesign),
    ("fill", PropKey::Background),
    ("frameHeight", PropKey::Height),
    ("frameWidth", PropKey::Width),
    ("help", PropKey::Tooltip),
    ("isOn", PropKey::Binding),
    ("label", PropKey::AccessibilityLabel),
    ("level", PropKey::Value),
    ("lineBreak", PropKey::Truncation),
    ("lines", PropKey::LineLimit),
    ("matched", PropKey::MatchedGeometry),
    ("max", PropKey::MaxValue),
    ("min", PropKey::MinValue),
    ("radius", PropKey::CornerRadius),
    ("selected", PropKey::Value),
    ("size", PropKey::FontSize),
    ("titles", PropKey::Steps),
    ("weight", PropKey::FontWeight),
];

impl PropKey {
    pub fn named(name: &str) -> Option<PropKey> {
        if let Some(&(_, key)) = PROP_ALIASES.iter().find(|(alias, _)| *alias == name) {
            return Some(key);
        }
        PropKey::ALL.iter().copied().find(|k| {
            k.name() == name
                && !k.is_slot_target()
                && *k != PropKey::MenuPoint
                && *k != PropKey::TapPoint
                && *k != PropKey::AppModifier
        })
    }

    pub fn aliases() -> &'static [(&'static str, PropKey)] {
        PROP_ALIASES
    }

    pub fn is_internal(self) -> bool {
        use PropKey::*;
        matches!(self, Binding | Condition | Items | Key | MenuPoint | TapPoint | AppModifier) || self.is_slot_target()
    }

    pub fn is_slot_target(self) -> bool {
        matches!(self, PropKey::ScrollBinding | PropKey::GeometryBinding)
    }

    pub fn affects_layout(self) -> bool {
        use PropKey::*;
        !matches!(
            self,
            Elastic
                | AppModifier
                | HitThrough
                | StripWheel
                | SecretField
                | BlocksPaging
                | SwallowsScroll
                | Controlled
                | ScrollBinding
                | GeometryBinding
                | MenuPoint
                | TapPoint
                | AccessibilityUnclippedFrame
                | RevealsSpoilers
                | AccessibilitySelected
                | Reveal
                | OnReveal
                | ContentMode
                | Crossfade
                | Step
                | AccessibilityAction
                | OnAccessibilityAction
                | Corners
                | BorderSides
                | Particles
                | Replicate
                | Transform
                | Anchor
                | Blend
                | Backdrop
                | Stroke
                | Dash
                | LineCap
                | LineJoin
                | FillRule
                | Speed
                | TimeOffset
                | BeginTime
                | Scrub
                | Shader
                | Disabled
                | Gradient
                | ShadowStyle
                | Blur
                | Rotation3D
                | Mask
                | PathData
                | Rasterize
                | PressColor
                | PressScale
                | HoverColor
                | PressOpacity
                | OnLongPress
                | OnMenu
                | TapOnPress
                | OnLink
                | Limit
                | Hold
                | Background
                | Foreground
                | BorderColor
                | BorderWidth
                | BorderBackground
                | HoverBorder
                | PressBorder
                | Opacity
                | Shadow
                | CornerRadius
                | OnTap
                | OnChange
                | Binding
                | Clip
                | Animation
                | OffsetX
                | OffsetY
                | Scale
                | Rotation
                | Id
                | AccessibilityLabel
                | AccessibilityRole
                | AccessibilityValue
                | AccessibilityHelp
                | Keyframes
                | MatchedGeometry
                | OnDrag
                | OnMove
                | Tint
                | Transition
                | Strikethrough
                | Underline
                | Selectable
                | Value
                | MinValue
                | MaxValue
                | ScaleX
                | ScaleY
                | ColorAnimation
                | ContentTransition
                | Physics
                | Body
                | OnSwipe
                | Blobs
                | Joint
                | OnHover
                | Allow
                | Scene3d
                | Node3d
                | PreventsCapture
                | Panel3d
                | OnRemove
                | Linear
                | Playback
                | OnScrub
                | Roll
                | ZIndex
                | MoveDisabled
                | HoverImage
                | PressImage
                | HoverTint
                | PressTint
                | Cursor
                | Backface
                | Cube
                | OnDrop
                | OnDropHover
                | DropKinds
                | Tooltip
                | Peaks
                | Bars
                | Position
                | OnPage
                | GlassGroup
                | OnDoubleTap
                | OnMagnify
                | OnRotate
                | OnPress
                | OnScroll
                | OnLook
                | ScrollIndicators
                | BelowNatives
                | YieldsToControls
                | TakesFocus
                | AboveNatives
                | Knob
                | Origin
                | OnFocus
                | Loading
                | ChartType
                | AxisX
                | ChartRange
                | ChartVisible
                | OnZoom
                | OnZoomOut
                | LoadMore
                | Game
                | Sound
                | Audio
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PropValue {
    Constant(Value),
    Expr(i32),
    Binding(i32),
    Action(i32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Prop {
    pub key: PropKey,
    pub value: PropValue,
}

impl Prop {
    pub fn new(key: PropKey, value: PropValue) -> Prop {
        Prop { key, value }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Node {
    pub kind: NodeKind,
    pub props: Vec<Prop>,
    pub children: Vec<i32>,
    pub locals: u8,
}

impl Node {
    pub fn new(kind: NodeKind, props: Vec<Prop>, children: Vec<i32>) -> Node {
        Node { kind, props, children, locals: 0 }
    }

    pub fn prop(&self, key: PropKey) -> Option<&PropValue> {
        self.props.iter().find(|p| p.key == key).map(|p| &p.value)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StateSlot {
    pub name: Rc<str>,
    pub initial: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirstValue {
    pub slot: i32,
    pub expr: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub source: i32,
    pub action: i32,
    pub takes_values: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    pub needed: Vec<i32>,
    pub first: Vec<FirstValue>,
    pub changes: Vec<Change>,
    pub own_names: bool,
    pub time: Option<i32>,
    pub sleeps_give_nothing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimerTarget {
    Discard,
    Bind,
    Local(i32),
    State(i32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AwaitBranch {
    pub function: i32,
    pub args: Vec<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AwaitSite {
    pub timeout: i32,
    pub waits: bool,
    pub result_local: i32,
    pub resume: i32,
    pub catch_local: i32,
    pub on_error: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActionOp {
    Set { slot: i32, expr: i32 },
    Append { slot: i32, expr: i32 },
    Remove { slot: i32, index: i32 },
    Toggle { slot: i32 },
    Emit { name: Rc<str>, args: Vec<i32> },
    SetField { slot: i32, index: i32, field: Rc<str>, expr: i32 },
    Animate { duration: i32, curve: Option<i32>, ops: Vec<ActionOp> },
    Timer { kind: TimerKind, key: Option<i32>, delay: i32, target: TimerTarget, ops: Vec<ActionOp> },
    CancelTimer { expr: i32 },
    IfElse { cond: i32, then: Vec<ActionOp>, otherwise: Vec<ActionOp> },
    Host { function: i32, args: Vec<i32> },
    Bind { expr: i32 },
    SetLocal { index: i32, expr: i32 },
    SetIndex { slot: i32, index: i32, expr: i32 },
    AwaitHost { function: i32, args: Vec<i32>, site: AwaitSite },
    AwaitGroup { race: bool, branches: Vec<AwaitBranch>, site: AwaitSite },
    Jump { action: i32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Overlap {
    #[default]
    Together,
    Exclusive,
    Latest,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Action {
    pub ops: Vec<ActionOp>,
    pub overlap: Overlap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handler {
    pub name: Rc<str>,
    pub parameters: usize,
    pub action: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub slot: i32,
    pub function: i32,
    pub args: Vec<i32>,
}

#[derive(Clone, Debug)]
pub struct Document {
    pub title: Rc<str>,
    pub state: Vec<StateSlot>,
    pub exprs: Vec<Expr>,
    pub actions: Vec<Action>,
    pub nodes: Vec<Node>,
    pub root: i32,
    pub functions: Vec<Rc<str>>,
    pub handlers: Vec<Handler>,
    pub sources: Box<[Source]>,
    pub meta: Record,
    pub extra: Option<Box<Extra>>,
}
