# Features

Every view, modifier, function and library of Swift Loom, and whether loom-rs has it, followed by what loom-rs has that Swift Loom doesn't.

The list is of [Swift Loom](https://github.com/TelegramMessenger/Loom) at commit `28caaaea`, 19 December 2026. The compiler reads it when it is built: a page that uses a name marked **Not yet** doesn't compile, and the error says that it isn't supported yet.

## Statuses

| Status | Meaning |
| --- | --- |
| **Supported** | loom-rs does it. |
| **Partly** | A page that uses it compiles, but loom-rs does only part of it. The notes say what is missing. |
| **Not yet** | Swift Loom has it and loom-rs doesn't. A page that uses it doesn't compile. |

A row that says "Not in Swift Loom" is loom-rs's own.

## Language

| Feature | Status | Notes |
| --- | --- | --- |
| `title`, `meta`, `state`, `let`, `var`, `component`, `content`, `func`, `on`, `type`, `enum`, `import` of a library | Supported | |
| `if`, `else`, `for`, `in`, `key`, `from`, `return`, `emit`, `withAnimation`, `true`, `false`, `nil` | Supported | |
| Expressions: operators, `?.`, `??`, interpolated and raw strings, lists, records and their spreads | Supported | |
| Types: `string`, `int`, `double`, `number`, `bool`, `record`, `value`, `any`, lists, dictionaries and optionals | Supported | |
| Lambdas, closures in a `let`, and `fn` parameters | Supported | |
| Timers: `after`, `every`, `debounce`, `throttle` and `cancel` | Supported | |
| `slot` | Supported | |
| `env.rtl` | Supported | True when the page is laid out right to left. It is a state the view keeps up to date from the theme, declared only in a page that reads it, and the app's contract leaves it out. |
| File modules: `import name from "./file.loom"`, and `export` | Supported | |
| Loom's own modules: `loom:vec3`, `loom:vec2`, `loom:flight`, `loom:wind`, `loom:chase`, `loom:steer` and `loom:weather` | Supported | |
| `async`, `await`, `all`, `race`, `try`, `catch` and `exclusive` | Supported | |
| Generic functions, enum payloads and `match` | Supported | |
| `inline for …` | Not yet | It repeats a block while compiling, for each item of a literal list. |
| Page tests: `*.test.loom` and `*.mock.loom` | Not yet | Pages compile, and nothing runs their tests. |
| Trust levels `user` and `untrusted` | Not yet | Every page compiles as `app`. |
| `shader` | Not yet | Metal shaders. |
| `voxels`, `pixels`, `tilemap`, `spritesheet` | Not yet | Game assets. |
| Modifiers of the app's own, declared in its library next to its functions | Supported | Not in Swift Loom. The compiler checks them and the item carries their values to the app, as INTERFACE.md says. |
| Pixel lengths, 12px, behind a compiler switch | Supported | Not in Swift Loom. Off by default; INTERFACE.md says what they are. |
| A component's parameter given a `$` binding: a whole state, `$on`, or a part of one, `$items[i]`, `$settings.on`, `$items[i].on` | Supported | Not in Swift Loom, where a component's actions change only the page's states of their name. A control in the component can bind only a whole state. |

## Views

| Views | Status | Notes |
| --- | --- | --- |
| `VStack`, `HStack`, `ZStack`, `Grid`, `Wrap`, `Group`, `ViewThatFits`, `Spacer`, `Divider` | Supported | |
| `Text`, `Span`, `Image` | Supported | |
| `Rect`, `Circle`, `Path` | Supported | |
| `ScrollView`, `Pager`, `List`, `LazyGrid` | Supported | |
| `Button`, `Toggle`, `Slider`, `Progress`, `Spinner`, `Segments` | Supported | The app draws them in its own look. |
| `TextField`, `SearchField` | Supported | The app's own text field goes there. |
| `Media` | Supported | A box the app fills, by name: its own drawing, such as a Direct2D or Direct3D surface, or one of its own controls. |
| `Scene3D`, `Model`, `Mesh`, `Light` | Partly | The scene takes its place on the page and answers input, but the engine doesn't give the app its models, lights and camera yet, so nothing is drawn in it. |
| `StepSlider`, `TimePicker`, `ColorPicker` | Not yet | |
| `KeyEntry` | Not yet | An invisible text field whose text the page draws itself. |
| `TokenField`, `CodeField` | Not yet | The app's own text field, like `TextField`. |
| `Svg` | Not yet | |
| `Particles` | Not yet | |
| `RadialProgress`, `InfiniteProgress`, `VoiceBlob`, `Waveform`, `StoryRing`, `FireTimer` | Not yet | The app draws them, like the controls. |
| `GlassWave` | Not yet | A capsule bar whose bottom edge waves with the audio. |
| `Chart`, `PieChart`, `ChartPreview`, `ChartLegend` | Not yet | |
| `Panel3D` | Not yet | Views on a surface in a 3D scene. |
| `MetalView` | Not yet | Metal drawing. Drawing that the engine can't describe can be a `Media` until then. |
| `Physics` | Not yet | Physics. |
| `Voxels`, `Terrain`, `GlyphGrass`, `Particles3D`, `NavGrid`, `Tilemap`, `Sprite` | Not yet | Games. |
| `CheckBox`, `RadioButton` | Supported | Not in Swift Loom. The app draws them in its own look, and its pages read as check boxes and radio buttons to a screen reader. `CheckBox(mixed: true)` is neither on nor off, drawn with a dash. |
| `ComboBox` | Supported | Not in Swift Loom. The app draws the box, and shows its titles when the user opens it. |

## Modifiers

Grouped as in Loom's documentation. Some names are properties that the compiler makes from another form, never written in a page. They follow that form, which the notes name.

### Layout

| Modifiers | Status | Notes |
| --- | --- | --- |
| `padding`, `paddingH`, `paddingV`, `paddingTop`, `paddingBottom`, `paddingLeading`, `paddingTrailing` | Supported | |
| `margin`, `marginH`, `marginV`, `marginTop`, `marginBottom`, `marginLeading`, `marginTrailing` | Supported | |
| `frame`, `width`, `height`, `minWidth`, `maxWidth`, `minHeight`, `maxHeight`, `fillWidth`, `fillHeight`, `grow`, `aspect`, `priority` | Supported | |
| `align`, `alignSelf`, `justify`, `spacing`, `hidden`, `offset`, `offsetX`, `offsetY`, `id` | Supported | |
| `geometry`, `geometryBinding` | Supported | `geometryBinding` is made from `.geometry($size)`. |
| `zIndex` | Not yet | Draws a child above or below its siblings. Until then, children are drawn in the order they are written. |
| `pixelCenter`, `ceilShares` | Not yet | They choose which pixel a centred child or a flexible child's share lands on. |
| `alignsOverflow` | Not yet | It aligns a child that is larger than its stack. |
| `pixelSnap` | Not yet | It turns rounding to whole pixels off. |
| `layoutDirection` | Supported | Right-to-left layout. Frames, corners, borders, gradients, anchors, offsets, `x` key frames and slide transitions follow the direction, and horizontal scroll views, lists and pagers start at their right edge. Gestures give the page logical `x` and `dx`, and Left and Right follow the screen in sliders, segments and lists. Texts, controls, fields, the app's content and the scroll bar follow the direction of their own part. |
| `flipsForRightToLeft` | Supported | Mirrors an item and everything in it across the middle of its frame when it is right to left, for back arrows, chevrons, reply and send icons. It doesn't compile on `Text`, `TextField` and `SearchField`. |

### Text

| Modifiers | Status | Notes |
| --- | --- | --- |
| `font`, `fontSize`, `fontWeight`, `fontDesign`, `bold`, `italic`, `monospaced` | Supported | |
| `lineLimit`, `lineHeight`, `lineBreak`, `truncation`, `textAlign`, `strikethrough`, `underline` | Supported | `textAlign(.natural)` puts each paragraph on the side it starts from. |
| `text`, `spans`, `lineHeightPoints` | Supported | Made from `Text(…)`, its spans and `lineHeight(points:)`. |
| `Span.bold`, `Span.italic`, `Span.monospaced`, `Span.mono`, `Span.rounded`, `Span.fontWeight`, `Span.weight`, `Span.fontSize`, `Span.size`, `Span.font`, `Span.color`, `Span.foreground`, `Span.strikethrough`, `Span.underline`, `Span.image`, `Span.link` | Supported | A span whose link is `""` is no link. |
| `Span.spoiler`, `revealsSpoilers` | Supported | A spoiler run is drawn under dust and revealed by a tap. `revealsSpoilers(false)` keeps it hidden and lets the tap through. `revealsSpoilers` is not in Swift Loom. |
| `Span.background`, `Span.badge`, `Span.code`, `Span.emoji`, `Span.kerning` | Not yet | A span's own look, which `loom.h` has no place for yet. |
| `markdown`, `selectable`, `firstLineIndent`, `secretText` | Not yet | |
| `counter`, `roll`, `counterCount`, `counterKerned`, `counterReversed` | Not yet | |
| `kerning`, `glyphRange` | Not yet | Points after every character, and drawing only some of a text's glyphs. |
| `smoothFonts`, `strikeStyle` | Not yet | |
| `fontFeatures` | Not yet | OpenType features. |

### Surfaces and colours

| Modifiers | Status | Notes |
| --- | --- | --- |
| `background`, `foreground`, `fill`, `color`, `tint` | Supported | |
| `cornerRadius`, `corners`, `border`, `borderColor`, `borderWidth`, `borderSides`, `clip`, `opacity`, `shadow`, `shadowStyle`, `gradient` | Supported | `border` also takes `background: .inner`, for a background that stops at the border. |
| `pathData`, `stroke`, `dash`, `lineCap`, `lineJoin`, `fillRule` | Supported | |
| `scale`, `scaleX`, `scaleY`, `rotation`, `anchor`, `transform` | Supported | |
| `image` | Supported | Made from `Image(…)`. |
| `contentMode` | Partly | It is `fit`, `fill`, `stretch` or `center`; the slices, nine-grids and viewports Swift also takes are stretched. |
| `holdsFirst`, `grayscale`, `renderingMode`, `symbol` | Not yet | Images: keeping the first picture, drawing in grey or in the image's own colours, and the size of a symbol. |
| `backdrop` | Partly | `material:` only. `backdrop(material: "menu")` draws the material the app's theme gives the color `menu`, with that color as the fallback when the view has no background of its own. The engine gives Swift's material names no meaning: they are the app's. |
| `backdrop.blur`, `backdrop.saturation`, `backdrop.brightness`, `backdrop.tint`, `backdrop.appearance`, `backdrop.followsWindow`, `backdrop.fade`, `backdrop.edgeSize` | Not yet | A backdrop the page describes, and Swift's variable blur. |
| `blur`, `mask`, `blend`, `rotation3D`, `backface`, `cube`, `particles`, `replicate`, `hardEdges` | Not yet | |
| `crossfade` | Not yet | |
| `svg`, `rasterize` | Not yet | `svg` is made from `Svg(…)`. |
| `glass`, `glassGroup` | Not yet | Liquid Glass. |
| `shader`, `animated` | Not yet | Metal shaders. |
| `alphaMorphology`, `sampling` | Not yet | |
| `preventsCapture` | Not yet | Keeping a view out of screen captures. |

### Animation

| Modifiers | Status | Notes |
| --- | --- | --- |
| `animation`, `transition`, `keyframes`, `matchedGeometry`, `colorAnimation` | Supported | |
| `contentTransition` | Partly | It plays on a `Text`: `push`, `pushDown` and `pushUp` slide, and the rest fade, `textMorph` included. On a container it doesn't play yet. |
| `speed`, `timeOffset`, `beginTime`, `scrub` | Not yet | |
| `keyframes(offset: …)`, `keyframes(settle: …)`, `keyframes(phase: …)` | Partly | They compile, and have no effect yet. In Swift Loom they start partway in, ease back when stopped, and play in step with every other item. |
| `contentTransition("stream", …)`, `contentTransition("pushNumeric", …)` | Partly | They compile, and have no effect yet. In Swift Loom they reveal a changed text bit by bit, and slide a number up or down as it grows or shrinks. |
| `flightSource`, `flightTarget`, `onFlight` | Not yet | A view that flies from one page to another. |
| An update from the app that animates | Not yet | Not in Swift Loom either. An item with its own `.animation` already animates when its size or place changes, so a message bubble can grow. But what it pushes away jumps, unless it has an `.animation` too: `withAnimation` is only for the page's own actions, and `meta structuralAnimation` only for rows that come, go or move. The app needs a way to say that an update it sends animates. |
| A resize of the page that animates | Not yet | Not in Swift Loom either. Today the whole page jumps to its new size, also what has its own `.animation`. That is right while a window is dragged. But when the app changes the page's size at once, as when a side panel opens, it needs a way to say that this resize animates. |

### Input

| Modifiers | Status | Notes |
| --- | --- | --- |
| `onTap`, `onDoubleTap`, `onLongPress`, `onPress`, `onHover`, `onMenu`, `onDrag`, `onScroll`, `onMagnify`, `onRotate`, `onChange`, `onFocus`, `onLink` | Supported | |
| `tapPoint`, `menuPoint` | Supported | Made from `onTap` and `onMenu` blocks that read `x`, `y`, `rootX`, `rootY` or `modifiers`. |
| `disabled`, `takesFocus`, `tapOnPress`, `yieldsToControls`, `swallowsScroll`, `blocksPaging` | Supported | |
| `hoverColor`, `pressColor`, `hoverBorder`, `pressBorder`, `pressOpacity`, `pressScale`, `hoverImage`, `pressImage`, `hoverTint`, `pressTint`, `cursor`, `tooltip` | Supported | |
| `onSwipe`, `onScrub`, `onDrop`, `onDropHover`, `dropKinds` | Not yet | |
| `onAppear`, `onDisappear` | Not yet | Actions when a view comes and goes. |
| `hitThrough`, `aboveNatives`, `belowNatives` | Not yet | They depend on how each app puts its own controls in a page. |
| `focusable`, `busy` | Not yet | `focusable(false)` keeps an item out of the Tab order. A `busy` control takes no clicks and keys without looking disabled. |
| `dragThreshold`, `onTextAction`, `longPressDelay` | Not yet | How far the mouse goes before a drag starts and how long a long press takes, for one item, and clicks on parts of a text that the app drew. |
| `hitShape`, `windowPointerPress`, `morphRadius` | Not yet | Taking the pointer only inside a circle, judging a press by what the window shows, and the corners of a view that the app morphs a sheet from. |
| `ripple` | Not yet | A circle that grows from the press point. |
| `onLook` | Not yet | Pointer lock. |
| `pointerTransform` | Not yet | |

### Accessibility

| Modifiers | Status | Notes |
| --- | --- | --- |
| `accessibility`, `accessibilityLabel`, `accessibilityRole`, `accessibilityValue`, `accessibilityHelp`, `accessibilitySelected` | Supported | |
| `accessibilityAction`, `onAccessibilityAction`, `onAccessibilityPress` | Supported | |
| `accessibilityUnclippedFrame` | Not yet | |
| `accessibilityAdjustable` | Not yet | A screen reader can raise and lower the value of any item, as it does a slider's. |

### Lists and scrolling

| Modifiers | Status | Notes |
| --- | --- | --- |
| `columns`, `rowSpacing`, `minCellWidth`, `cellHeight`, `sticky` | Supported | |
| `section` | Partly | A `section` in a `LazyGrid` over a long list doesn't work yet. Whether a list is long is known only when the page runs, so the compiler can't refuse it. |
| `reveal`, `onReveal`, `onPage` | Supported | |
| `onSwipeDrag` | Partly | It takes the swipe actions of a row, `leading:` and `trailing:`. In Swift Loom it reports the swipe to the page as it moves. |
| `loadMore` | Supported | |
| `loading` | Not yet | A spinner in a `SearchField`. |
| `scrollIndicators`, `elastic`, `contentInsets`, `scrollerInsets` | Supported | |
| `pager`, `scrollBinding` | Supported | Made from `Pager` and `ScrollView(offset:)`. |
| `ScrollView.wheel` | Not yet | `ScrollView(.horizontal, wheel: "horizontal")`: a mouse wheel scrolls the strip sideways. |
| `rowHeight` | Not yet | One height for every row of a loop. |
| `onMove`, `moveDisabled` | Partly | A row is dragged with the mouse, and moves with a scenario's `move` and `list.move(from:, to:)`, in a long list too. Held near either end of a list that scrolls, it glides the list, up to 1,500 points a second. `lifted` is true in the row being dragged. A finger, a pen and the keys can't move a row yet. The mouse can only where the rows go down: in an `HStack`, a grid, a `Wrap` or a horizontal list, `onMove` compiles and `list.move` works, but the mouse doesn't lift a row yet. A reorderable loop needs a key that follows its item. |
| `hold` | Not yet | `.onMove(hold: true)`, which lifts a row after a hold. |
| `bendsBottom` | Not yet | |

### Controls

| Modifiers | Status | Notes |
| --- | --- | --- |
| `value`, `minValue`, `maxValue`, `step`, `compact` | Supported | |
| `ticks` | Supported | Not in Swift Loom. How far apart a `Slider`'s tick marks are, in its own values. |
| `steps` | Supported | It gives a `Segments` its titles. |
| `Slider.steps` | Not yet | A slider with titled steps is a `StepSlider`. |
| `Segments.position` | Not yet | Where the selection of a `Segments` sits. |
| `overlapping`, `checkmark`, `offTint`, `disabledTint`, `controlled` | Not yet | Segments that overlap, an `Image` drawn as a check box, a switch's track when it is off and when it is disabled, and a `Toggle` that changes only when the page sets it. |
| `position` | Partly | The 3D modifier, which is as far along as 3D. |
| `placeholder`, `secure`, `limit` | Supported | For the app's text field, which applies them. |
| `placeholderLines`, `allow`, `prefix`, `suffix` | Not yet | A placeholder over several lines, the characters a field takes, and text fixed before and after what is typed. |
| `caretColor` | Not yet | The color of the text cursor. |
| `secretField`, `rich`, `onRemove` | Not yet | With `CodeField` and `TokenField`. |
| `knob`, `vertical`, `linear`, `markers` | Not yet | Slider styles. |

### Specialised views

| Modifiers | Status | Notes |
| --- | --- | --- |
| `progress`, `lineWidth`, `twist`, `clockwise`, `cancelIcon`, `iconOffset`, `inset`, `cutout`, `badge`, `force` | Not yet | With `RadialProgress` and `InfiniteProgress`. |
| `blobs`, `peaks`, `bars`, `storyRing` | Not yet | With `VoiceBlob`, `Waveform` and `StoryRing`. |
| `series`, `axisX`, `chartType`, `chartRange`, `chartVisible`, `chartOptions`, `onZoom`, `onZoomOut` | Not yet | With the charts. |
| `playback` | Not yet | Media scrubbers. |
| `snapshotSource` | Not yet | A picture of other views, handed to a `Media`. |

### 3D

| Modifiers | Status | Notes |
| --- | --- | --- |
| `size`, `material`, `visible`, `castShadow`, `receiveShadow` | Partly | Like `Scene3D`: they compile, and nothing is drawn in a scene yet. |
| `spin`, `move`, `play`, `stop`, `time` | Partly | Like `Scene3D`: they compile, and nothing is drawn in a scene yet. |
| `attach`, `mix`, `hoverable`, `tag`, `events`, `meshes`, `materialColors`, `part` | Not yet | |
| `footIK`, `lookAt`, `springBones`, `locomotion` | Not yet | Characters, for games. |
| `ascii`, `sway` | Not yet | Glyph looks, for games. |
| `origin` | Not yet | With `NavGrid`. |

`position` is in the controls' table, because a name counts once. On a `Segments` it is `Segments.position`, which isn't supported yet.

### Physics, games and audio

| Modifiers | Status | Notes |
| --- | --- | --- |
| `body`, `body3d`, `joint`, `joint3d`, `letters`, `game` | Not yet | Physics and games. |
| `audio`, `sound` | Not yet | Audio. |

## Functions

| `entries`, `keyLabel` | Partly | Compiler bytecode only. |

| Functions | Status | Notes |
| --- | --- | --- |
| Every built-in function, with its other names: `count` (`len`), `str` (`string`), `upper`, `lower`, `min`, `max`, `abs`, `round`, `floor`, `ceil`, `fixed`, `clamp`, `contains`, `join`, `l10n` (`tr`), `l10nPlural`, `plural`, `range`, `first`, `last`, `sum`, `sort` (`sorted`), `reverse` (`reversed`), `slice`, `filterEq` (`where`), `keys`, `trim`, `isEmpty`, `hex`, `compact`, `utf16` (`length`), `color` (`colour`), `hsl` (`hsla`), `substring` (`substr`), `padStart`, `padEnd`, `sin`, `cos`, `tan`, `atan2`, `pow`, `sqrt`, `random`, `unique`, `zip`, `chunk`, `split`, `replace`, `startsWith`, `endsWith`, `format`, `mergeRecord`, `parseInt`, `parseDouble`, `removeAt`, `indexOf`, `regexMatches`, `regexExtract`, `regexFindAll`, `sha256`, `uuid`, `base64`, `base64Decode`, `jsonParse`, `jsonEncode`, `jsonDecode`, `dateParse`, `dateFormat`, `dateDayRange`, `cubicBezier` | Supported | |
| The functions that take a lambda: `map`, `filter`, `sortBy`, `any`, `all`, `find` (`first`), `findIndex`, `minBy`, `maxBy`, `reduce`, `groupBy` | Supported | |
| `capitalize`, `splitWhitespace`, `codepoints`, `fromCodepoints`, `percentEncode`, `textRuns` | Not yet | Text. |
| `emojiStripSkinTone`, `emojiWithSkinTone`, `emojiNormalize` | Not yet | Emoji and their skin tones. |
| `bitAnd`, `bitOr`, `bitXor`, `shiftLeft`, `shiftRight`, `wrapMul`, `hash32`, `log` | Not yet | Integer bits, and the logarithm. |
| `darker`, `lighter`, `mix`, `mixColors`, `oklch`, `oklchToRGB`, `luma` | Not yet | Colors made from other colors. `"name.darker"` and `"name.lighter"` work on the app's colors. |
| `formatNumber`, `formatCurrency`, `formatDate`, `relativeDate`, `formatFileSize`, `formatDuration` | Not yet | `format.number`, `format.currency`, `format.date`, `format.relativeDate`, `format.fileSize` and `format.duration` do the same, after `import format`. |
| `formatPercent`, `formatCompactNumber`, `formatUnits`, `currencyName`, `dateParts`, `shortTime`, `uses12HourClock`, `datePattern`, `formatDatePattern` | Not yet | Numbers, currencies and dates in the user's locale. `time.dateParts` is there. |
| `symbolAvailable`, `imageSize`, `placeDisc` | Not yet | |

### Loom's libraries

| Library | Functions | Status | Notes |
| --- | --- | --- | --- |
| `format` | `number`, `percent`, `currency`, `duration` | Supported | |
| `format` | `date`, `relativeDate`, `fileSize` | Supported | Not in Swift Loom, which has the `formatDate`, `relativeDate` and `formatFileSize` built-ins instead. |
| `format` | `bytes`, `time`, `dateTime`, `languageName`, `regionName`, `scriptName`, `double` | Not yet | `format.fileSize` writes a size, and `format.date` a time or a date and time. |
| `text` | `digits`, `number`, `withoutEmoji` | Supported | |
| `text` | `trimCharacters`, `find`, `replacing`, `double`, `glyphCount`, `rightToLeft`, `containerSize`, `drawingSize`, `measure`, `size`, `clusters`, `frames`, `lines`, `font`, `ink` | Not yet | Reading typed text, and measuring shaped text. |
| `time` | `tick`, `now`, `frame`, `sleep`, `cancelAwaits`, `tzOffset`, `dateParts` | Supported | |
| `time` | `media`, `dayStart` | Not yet | |
| `motion` | `reduced` | Supported | |
| `motion` | `springRemaining`, `springImpulse`, `springSettle`, `springSamples`, `ease` | Not yet | Spring and easing curves, for a page to sample. |
| `scroll` | `to`, `toOffset` | Supported | |
| `scroll` | `by`, `reveal` | Not yet | |
| `ui` | `pass`, `focus`, `returnFocus` | Supported | Not in Swift Loom. The app can add its own functions to `ui`, but not replace these. |
| `events` | `send` | Not yet | Messages between pages. |
| `journal` | `print` | Not yet | |
| `effects` | | Not yet | One-shot effects drawn above the page. |
| `theme` | | Not yet | The theme and the backing scale, as values. |
| `g3d` | | Not yet | Queries, physics, vehicles, walking and terrain in a 3D scene. |
| `p2d` | | Not yet | Physics. |
| `audio` | | Not yet | Audio. |
| `haptic` | | Not yet | Force Touch. |

The rest of what a page imports, such as the rest of `ui` or the chats, comes from the app.
