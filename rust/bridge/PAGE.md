# Page handles

Include loom_page.h. Open the compiled document and keep the returned id for the window. Trust codes 0, 1 and 2 select untrusted, user and bundled app documents. The host chooses the trust level and grants library access. Use loom_page_frame to read the opening frame. Each loom_page_step applies the event batch in order, scrolls and returns the resulting frame. Copy a frame with loom_bridge_read and release its id with loom_bridge_free. Release the page id when the window closes. A successful step with id and length zero reuses the preceding frame. A malformed command packet returns REFUSED before the turn. A failed running turn retires the page.

The host can read page metadata and its bound state slots in one batch after a changed frame. Pass an LPI1 list [includeMetadata, slotIndices] to loom_page_observe. The result starts with LPO1, the u64 frame revision, the typed document metadata or null, then a u32 slot count and one typed value per requested index in request order. Resolve names once with loom_page_schema. This covers host bindings such as widthState, heightState, ready and childPagesState. An observation leaves pending effects and the revision intact.

For a presenter that draws directly from the page handle, use loom_page_turn. A zero-length request reads the current host effects, including opening subscriptions. A nonempty packet advances the page exactly as loom_page_step does. LPH1 carries the same session, revision, resources, motion flag and optional deadline as LPF1, followed immediately by its counted effects. An idle turn returns a successful zero-length answer. Dispatch each batch once, before the next turn.

For a library subscription that calls applyListOps, send event [7, slot, fieldOrNull, generationOrNull, operations]. Operations are [0, at, record] to insert, [1, key, record, atOrNull] to update, [2, key, fieldsRecord, atOrNull] to patch, [3, key, atOrNull] to remove, [4, key, to, fromOrNull] to move and [5, at, count, records] to replace count rows from a position without looking at keys. An optional index is a lookup hint. A null generation identifies a direct host write. For a handler published by a subscription, send [8, slot, generation, handlerName, arguments]. The live runtime ignores deliveries from retired generations.

## Input

The four-byte magic LPI1 precedes one value. Integers, doubles, lengths and fixed fields use little endian. Each value starts with one byte. Tags 0, 1 and 2 are null, false and true. Tag 3 has a signed 64-bit integer, 4 a binary64 number, 5 a UTF-8 string preceded by its u32 byte length, 6 a u32 count and that many values, and 7 a u32 count and that many pairs of a length-prefixed UTF-8 key and a value. The packet limit is 16 MiB, about two million nodes, 64 levels and 1 MiB per string.

An opening packet is the list [surface, measurements, bindings, slots]. The surface fields in order are viewport width, height, time in seconds, scale factor, backing scale, flags, row-keep multiplier or null, and resource revision. Flag bits 1, 2, 4, 8, 32 and 64 select dark, right-to-left, reduced motion, accessibility, reduced transparency and inactive window. A binding is [name, kind, minimumTrust, minimumArity, maximumArity]. Kinds 0 through 3 mean pure, action, source and async. A slot is [compiledSlotIndex, initialValue].

A hosted page may append top and bottom insets and a list of leased row windows to the surface at open and on each step. Use two nulls when only windows are present. Each entry identifies a lazy loop by document node and gives either [node, start, end] for a half-open range or [node, [indices]] for individual rows, including retained headers. An empty index list means no leases. Loops absent from this list choose their own windows. Send indices in display order after applying the step’s list operations. Prepare the resources before sending a window and patch the row revision when delayed data becomes available.

Open, requirements discovery and environment refresh accept an optional final record of host theme overrides. Each key names a token and each value is an sRGB list [red, green, blue, alpha] in 0…1. The runtime resolves the remaining tokens from the surface appearance. Send the complete set of overrides on each environment refresh, and supply the same palette to hosted child pages.

For sources that already have a current value when the host opens a page, the opening slots list also accepts ["source", name, arguments, value]. Supply the same values during requirements discovery. They publish through the source and its change handler during opening, including subscriptions whose arguments depend on an earlier delivery. The opening frame still reports each subscription and its generation. Subsequent updates arrive as source events.

Measurements come from the host in one batch. A text entry is [0, instance, text, lineLimit, offeredWidth, measuredWidth, measuredHeight, reusable]. An image entry is [1, name, width, height]. Missing required measurements refuse the frame. Advance the resource revision when resource measurements change.

A step packet is [surface, measurements, events, scrolls]. Each scroll is [instance, distance]. Event lists are [0, slot, newValue], [1, handlerName, arguments], [2, time], [3, instance, property, arguments], [4, slot, generation, sourceValue], [5, request, branch, success, replyValue] or [6, instance, fromRow, toRow]. An idle tick accepts the four-byte magic LPI0 followed by binary64 time.

## Output

LPF1 precedes u64 session, revision and resource numbers, a byte for ongoing motion, and an optional binary64 next deadline (presence byte first). Then follow the ordered layer array, emitted host effects and accessibility nodes. Arrays start with a u32 count. Each layer carries the instance, persistent identity, kind, frame, clip, opacity, pose, evaluated properties and drawing operations. Rectangles use four binary64 numbers (x, y, width, height). Colors are binary64 RGBA. Vectors refer to the compiled document's picture table. Typed values in properties and host arguments use the input encoding. Output tag 8 contains the span text, a plain-text flag, and runs of UTF-16 location, length and attribute value. The exact field order for the six operations, effects and accessibility entries is in src/page/frame.rs. A frame may be read again. Deliver its effects once for its producing event batch.

## Preparing a page

loom_page_schema validates a document at the chosen trust level and returns LPS1, a counted array of slot names and a counted array of library function names. Array positions are the compiled indices. The app's trusted manifest supplies binding kinds, access and arities.

loom_page_requirements takes the opening arguments and returns a buffer. LPM1 contains a u32 count of missing measurements. A text row contains byte 0, u32 instance, string, i64 line limit, binary64 offered width and a counted array of (u16 key, typed value) font and span properties. An image row contains byte 1 and its name. Supply the measurements in the opening packet and repeat until the count is zero. The preparation runs on a temporary page and emits no effects to the application.

LPQ1 contains a counted array of missing pure library calls. A call consists of its length-prefixed name, u32 arity and typed arguments. Supply the answers in an optional fifth field of the opening packet, a list of [name, arguments, answer] entries. Echo the argument types and field order. The page owns the answers and reuses them on later turns. LPE1 followed by a UTF-8 diagnostic reports a refused document or runtime operation. Resource-dependent branches can require further batches.

Rust renderers linked into the same bridge can borrow a live Snapshot using loom_bridge::with_page_snapshot(id, |snapshot| ...). It returns None for an unknown, released, failed or busy page. The closure completes before releasing the page lock. It may borrow a different child handle while drawing a hosted pane. Keep both endpoints in the same linked instance of the bridge.

For an in-process consumer, loom_page_advance accepts the same batch as loom_page_step. On success it returns DONE with zero id and length. Read the revision, display, accessibility and effects in with_page_snapshot. This path skips encoding a frame packet on changed turns. Concurrent or reentrant operations on a busy page return REFUSED.

A step may include a fifth field with additional or updated pure library replies. The page retains supplied measurements across turns. A new surface resource revision replaces measured text and image sizes. Send the new measurements with that turn. The total retained measurement and pure-answer tables are each bounded to 16 MiB.

loom_page_vectors returns the immutable vector assets for the document as LPV1, a u32 count, and for each picture a u32 byte length and the encoded validated vector. Cache this table for the page lifetime. The picture operand of a vector draw indexes the table. Rust renderers use Session::vector and Session::trust directly.

A sixth optional opening field enables native formatting. Pass an empty fifth field if there are no named replies. During preparation LPB1 carries a counted array of builtin queries. Each query contains a u8 opcode, u32 arity and typed arguments. Supply [opcode, arguments, fields] rows as the sixth field. The fields are the native provider's typed results for that opcode, as accepted by loom_runtime::environment::FormatBatch. A step can update the same table in its sixth field. The page validates the combined named and builtin reply budget before installing changes. The host supplies a consistent locale for the lifetime of this table.

On a locale or other host environment change, loom_page_refresh_environment accepts [surface, measurements, namedReplies, formatReplies]. The two reply lists follow the same optional-field rules as open. It replaces the host tables, reevaluates the current page state, invalidates layout resources and returns its new frame. Supply all required answers for the new environment.

loom_page_translations accepts an LPI1 record of localization keys to their translated strings. It returns an immutable handle that can be shared by all pages for a language. Append its integer id after the native formatter field when opening or refreshing a page. The page retains the table, including after the caller releases the handle. Replace the table when switching languages.

## Window input and accessibility

loom_page_input takes one LPI1 packet per native input event. Its fields are [surface, measurements, [windowX, windowY, modifiers], controls, namedReplies?, formatterReplies?]. Use the same page id across events. Up to 32 control operations may describe one event at surface.now. Points use page-local units with the origin at top left. Modifiers follow the controls keyboard bitmask. Wheel phases use native phase flags.

| Control | Fields in order |
|---|---|
| Press | 0, x, y, clickCount |
| Release | 1, x, y, nativeTargetLocalPointOrNull, cancelled |
| Hover | 2, x, y, previousLocalPointOrNull, contentChanged |
| Wheel | 3, x, y, dx, dy, phase, momentumPhase, precise, modifiers, inverted |
| Focused key | 4, key name such as return, space or left |
| Tab traversal | 5, forward |
| Move while pressed | 6, x, y, drag threshold |
| Cancel press | 7 |
| Double tap | 8, x, y, clickCount |
| The page closes: a step picked last is reported at once | 11 |

Optional points are [x, y] or null. LPU1 is followed by a byte indicating an explicit Consumed change, then a counted list of (u8 kind, u32 instance) changes for focus, pressed appearance, hover color and hover content (0 through 3). The absent instance is u32::MAX. Pressed appearance names the view that is held. The page shrinks and dims it by itself, so a host draws nothing for it. The comparison host can receive one LPT1 selection record here. Any remaining bytes after the changes and optional selection are the LPF1 for this event, with its effects. Read each effect once. A purely visual control change can occur without a new LPF1.

Only the comparison host in src/border/page_tests/selection.rs supplies glyphs on request 10. A host that declines it keeps the original LPU1 layout. Desktop windows do not consume this extension. LPT1 is present while a selection exists, including a caret. It contains a copy string, u32 instance, two u32 UTF-16 offsets (start inclusive, end exclusive), the selected string and a u32 rectangle count. Each rectangle is four binary64 values (x, y, width, height) in element-local points. Strings have a u32 UTF-8 byte count. The copy string is empty except on Control+C or Command+C. Shift, Control and Command use bits 17, 18 and 20.

loom_page_point_out draws the eye to an element. It takes an LPI1 list of 1 to 32 rows. Names are the ids of elements, and an unknown name is ignored. Starts are in the seconds of surface.now.

| Sign | Fields in order |
|---|---|
| Pulse | 0, name, start |
| Shake | 1, name, whole |
| Light up a row | 2, name, start |
| End the light of a row | 3, name |

With whole false the field inside the element shakes, or the one whose secretField has the name. The call returns DONE without a frame. The next step runs its events, looks up the names and draws the first picture. A shake begins with that step. The host plays the sound.

With surface flag 8 enabled, loom_page_accessibility returns LPX1, u64 session and page revision, then the same counted accessibility rows as LPF1. For each row in order it appends u64 persistent identity and a presence byte. When present, the displayed layer's frame and clip follow as two binary64 rectangles in page coordinates. A byte tells whether the row has the focus. A u32 tells what can be done with the row: bit 5 press, 6 menu, 7 adjust, 9 focus, 11 edit and 12 reveal. A row under a busy view has none. A counted array of the actions that a screen reader lists for the row follows, each a byte with the number of its action, a u32 index and a name. They come in the order of the list: moving the row it stands in (action 5, index 0 back and 1 forward), the swipe options of that row (action 4) and its named actions (action 3). The index of a swipe option counts the leading options and then the trailing ones. The index of a name is its place in the document's list. Empty names and titles are left out but counted. A swipe option with the title of a named action is left out too. A disabled control has no named actions, a disabled row no swipe options, and a control under a busy view has no actions. The names for moving a row are the translations of VoiceOver.Common.MoveUp, MoveDown, MoveEarlier and MoveLater from the page's table, otherwise English. A counted array of the links in the row's text follows: first the headers of its quotes that open a link, with an empty range, then the links in their order. Each is the start and the length of its range in UTF-16 units as two u32, its text, its target and a byte that tells whether the page answers it. A row that is a link itself has the role of a link and that link in the array. The segments of a row of segments follow: a u32 with what can be done with each of them, in the same bits, and a counted array of their title, a byte that tells whether it is the selected one, a presence byte and, when present, its rectangle in the coordinates of the row. A screen reader is told each segment as a radio button, and the row around them only when it has a name. A row's parent is a row index, with u32::MAX at the root. Instance indices are local to the current frame.

A scroll view with room to scroll and no explicit accessibility role has a scroll bar row (role 16), except for pagers. It precedes the view's own row and children and uses the same identity and frame as the view. Its number is the rounded position from 0 to 100. Only this role appends two fields after the segments, the page size as a binary64 percentage of the scroll range and a byte for the axis (0 vertical, 1 horizontal). It has no named, move or swipe actions.

A code field has a row with role 17, whose value is the entered code. It has no named, move or swipe actions, and focus never marks the row itself. Only this role appends its cells after the segments: a u32 with what can be done with each of them, in the same bits, and a counted array of their name, their digit (empty without one), a byte that tells whether it is the one being edited, and its rectangle in the coordinates of the row. The name is the translation of VoiceOver.Common.DigitOf from the page's table, otherwise "Digit %d of %d". A screen reader is told the row as a group and each cell as a text field in it. There is no action to move the focus to a cell yet.

A time picker has a row with role 18, whose value is the time in two digits for each field, such as 09:05. It has no named, move or swipe actions, and focus never marks the row itself. Only this role appends its fields after the segments: a u32 with what can be done with each of them, in the same bits, and a counted array of their name, their number and the largest number as two binary64, and a byte that tells whether it is the one being edited. The smallest number is 0. The names are the translations of VoiceOver.Common.Hours, Minutes and Seconds from the page's table, otherwise English, and a picker without a label is called VoiceOver.Common.Time. A screen reader is told the row as a group and each field as a slider in it. A renderer in Rust reads their rectangles with Page::time_frames.

loom_page_accessibility_action takes the page id, the LPX1 revision, the zero-based row in that snapshot, an action and an LPI1 packet. Actions 0 to 2 take the coordinates [localX, localY, windowX, windowY]. Action 0 presses a control. Actions 1 and 2 increment and decrement an adjustable control. Action 3 takes [index] and performs the named action with that index, whose handler receives the index. Action 4 takes [index] and runs that swipe option, whose handler receives its id. Action 5 takes [0] or [1] and moves the row back or forward by one. Action 6 takes [index] and opens that link of the row; action 0 on a row that is a link opens it. When the page does not answer the link both return REFUSED, and the host opens the target. Action 7 takes [index] and selects that segment. On a scroll bar actions 1 and 2 turn a page forward and back. Action 8 takes [percent] and moves a scroll bar to that percentage, clamped to 0 through 100. Nonfinite values are refused. Action 9 takes [field, 0] or [field, 1] and lowers or raises that field of a time picker by one, from the last number to 0 and back. Action 10 takes [field, value] and gives the field that number, rounded and clamped to its range. Both call the picker's handler with the new time and return REFUSED without a handler or when the time stays the same. Actions 3 to 10 return REFUSED when the row does not offer them. Unsupported operations, disabled controls and stale rows return REFUSED. A performed action returns its LPF1 with effects. The action uses the control's bound value and authored handlers while preserving keyboard focus.

## Pages that ask their host

loom_page_open_hosted opens a page whose native answers come from one callback instead of prepared tables. Its packet is [surface, bindings, slots, colors], where colors is a record of theme tokens to [red, green, blue, alpha] in sRGB. The callback receives the host's number, a kind, the id of the request and its length. Read the request with loom_bridge_read and answer with loom_page_answer before the callback returns. A request that gets no answer counts as missing. The page calls back only on the thread that opened or stepped it, while it is busy, so the callback never calls the same page.

| Kind | Request | Answer |
|---|---|---|
| 0 text | binary64 offered width, i64 line limit, element rows | [width, height] |
| 1 picture | element rows | [width, height] |
| 2 pure library call | name, u32 arity, typed arguments | the value |
| 3 builtin | u8 opcode, u32 arity, typed arguments | the value |
| 4 refusal | the reason as UTF-8 | none |
| 7 streamed slot | u32 slot, start, count | LPI1 or LPI2 list of rows |
| 9 snapshot slot | u32 slot, start, count | LPI2 metadata, scalar column or rows |
| 10 comparison glyphs | u32 text instance | [block height, line height, lines] |

For request 10 use the current placement at press and after reflow. Each line is [start, end, alignment offset, width, midpoint y, baseline, descent minus leading, trailing x, glyphs]. Each grapheme is [start, end, left x, right x, backwards]. Offsets are half-open UTF-8 byte ranges in the displayed text. Positions are in points relative to the block, with glyph x coordinates relative to the line.

The selection.json fixture records [case, Loom source, width, height, Swift measurements, steps]. Each measurement is [kind, text key or instance, answer]. Each step is [seconds, modifier names, control row, Swift result]. A row starting with "set" replaces a slot through loom_page_step. The result is null or [instance, start, end, text, rectangles, copy]. The test sends a separate Control+C after each step.

A hosted slot [id, null, length] streams blocks during open. On app-trusted pages a fourth item true offers an immutable snapshot for the lifetime of this page. Other trust levels always stream the entire slot during open. Kind 9 with start and count zero asks for [fieldNames, bounds] for uniform records. Each bound covers 32 rows (or the remaining tail). Its high 32 bits count the values below the row records, including nested values. Its low 32 bits bound UTF-8 text and key bytes, including eight extra bytes per key. An absent or ineligible snapshot falls back to kind 7.

For kind 9 with count zero and positive start, return the scalar column at field index start − 1 in wire order. With positive count, return that range of complete rows from the original snapshot, even after edits. Use the same compact scalar encoding in both answers. The engine reserves the declared budget at open and validates each column and block as it arrives.

An element row is a u8 kind, a u32 count and that many (u16 key, typed value) properties. The first row is the element. The rows after it are its ancestors that set a font, a line height or a foreground, nearest first. loom_page_element returns the same rows for an instance of the current frame, so a host can draw one text or control. While Segments or a StepSlider is held, moves or waits for its report, its row ends with the position (193) or the value (30) that is shown, so read the properties in order and let the last one win. loom_page_motion returns a flag byte (bit 0 for ongoing motion and bit 1 for busy content outside hidden subtrees), the binary64 next deadline (infinity for none), and for each scroll its u32 instance, u32 node and binary64 offsets, content size and frame size. Step these pages with loom_page_advance and an empty measurement list. A new surface resource revision forgets the measured sizes.
