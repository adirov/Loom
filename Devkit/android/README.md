# LoomAndroid on Atlas

This host runs a public trusted Loom IME demo (`demo/android-ime.loom`) with no private assets by default. Set `LOOM_ANDROID_SCREEN=settings` to package the local Telegram settings fixture instead (keep private assets local).

## Run

From `Devkit/android`, boot the emulator with the first command. Add `-no-window -no-audio` for automation. Use a second terminal once the device boots.

```sh
~/Library/Android/sdk/emulator/emulator @tgandroid -cores 4 -memory 4096 -gpu host -no-snapshot
```

```sh
export ANDROID_SERIAL=emulator-5554
adb="$HOME/Library/Android/sdk/platform-tools/adb"
"$adb" emu avd name
"$adb" shell am start -W -n org.telegram.loom.android/org.telegram.loom.android.LoomActivity
```

Check that the emulator name is `tgandroid`. If another emulator took port 5554, use the serial from `"$adb" devices`. Stop the AVD with `"$adb" emu kill` before switching modes.

## Build and test

```sh
swift test --filter FieldEditModelTests
bash Devkit/android/build.sh
export ANDROID_SERIAL=emulator-5554
adb="$HOME/Library/Android/sdk/platform-tools/adb"
"$adb" install -r Devkit/android/build/LoomAndroid.apk
"$adb" install -r Devkit/android/build/LoomAndroidTest.apk
python3 Devkit/android/ime_test.py 3
```

`build.sh` compiles the Rust static library, links `libLoomAndroid.so` with SwiftPM, compiles `LoomActivity.java` and `ImeInstrumentation.java` into DEX with `javac` + `d8`, and signs both `build/LoomAndroid.apk` and `build/LoomAndroidTest.apk` with a local debug keystore.

`ime_test.py` runs cold launches, verifies live soft-keyboard attachment (`LoomInputConnection` + `mInputShown=true`), tests Home/Resume without process restart, and executes `am instrument` covering selection, marked text, replacement, surrounding UTF-16 and code-point deletion, Latin autocorrection (1 final commit), CJK Pinyin composition (1 final commit) + multiline Enter, emoji grapheme deletion, action keys (`SEARCH`, `NEXT`, `DONE`), portrait/landscape rotation, system night mode and font size changes without activity recreation, Back dismissal, 50 focus swaps with stale callback rejection (0 leaked text), and 200 edits measuring edit-to-submit and edit-to-present latency plus peak memory.

## Host

`LoomActivity` subclasses `android.app.NativeActivity` and attaches a focusable `LoomInputView` whose `LoomInputConnection` bridges Android IME callbacks to Rust (`src/ime.rs`) over JNI. Rust validates the active focus session and connection token, maintains a bounded UTF-16 shadow state for synchronous IME queries (`getTextBeforeCursor`, `getTextAfterCursor`, `getSelectedText`, `getExtractedText`, `getSurroundingText`), wakes `android_main` via `AndroidAppWaker`, and dispatches edits to Swift's authoritative `LoomFieldEditor` (`Sources/LoomCore/FieldEditModel.swift`).

`LoomFieldEditor` groups nested IME batches into one undo step. Redo restores the entire step and its selection. A committed edit branches the history; reverting an uncommitted draft does not. Undo restores the text and selection direction from before the outer batch, or from before composition if the batch commits an existing preedit. A draft still marked at batch end remains independently reversible. A batch that leaves the committed UTF-16 text unchanged consumes no history. Ending the session finishes both the draft and any open batch. A field's character limit applies to a draft when it is committed, finished or left by moving the composing region, not while it is being composed.

GPUI ae35287 pins `wgpu 31.0.1` and `cosmic-text 0.19.0`. The renderer consumes `loom_host.h` commands directly, reuses a persistent vertex buffer, prefers `PresentMode::Mailbox` when supported, and loads `Roboto`, `NotoSansSymbols`, and lazily `NotoSansCJK-Regular.ttc` when CJK text is shaped.

Scope is trusted demo screens. Bitmap media, shadow effects, arbitrary masks, rich text attachments, clipboard and URL opening remain incomplete or absent. Gradients use endpoint colors. The frame atlas is fixed at 1024 square.

## Measurements

Hardware: Atlas (`tgandroid` AVD, `sdk_gphone64_arm64`, Android 15 / API 35, `arm64-v8a`, 4 cores, 4096 MB RAM, `-gpu host`, Release builds).

### Settings fixture (before vs after, 3 Release runs)

| Run | Cold start median (ms) | First present median (ms) | Swipe frame p95 (ms) | Layout/paint p95 (ms) | Total PSS (KB) | Total RSS (KB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Before 1 | 158.0 | 151.60 | 20.159 | 1.928 | 69,999 | 183,816 |
| Before 2 | 161.0 | 157.65 | 18.674 | 1.353 | 70,148 | 183,912 |
| Before 3 | 172.0 | 159.84 | 20.605 | 1.615 | 70,117 | 183,876 |
| After 1 | 199.0 | 200.40 | 3.840 | 1.508 | 71,452 | 184,364 |
| After 2 | 210.0 | 207.87 | 4.613 | 1.718 | 71,565 | 184,488 |
| After 3 | 192.0 | 187.63 | 4.866 | 1.670 | 71,359 | 184,352 |

### Public IME demo (`ime_test.py 3`, 200 edits + 50 focus swaps, 3 Release runs)

| Run | Cold start (ms) | First present (ms) | Edit-to-submit p50 / p95 (ms) | Edit-to-present p50 / p95 / max (ms) | Stale rejected | Idle PSS (KB) | Post-IME PSS (KB) | Peak RSS (KB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 106 | 89.35 | 1.702 / 2.925 | 1.903 / 3.255 / 4.123 | 350 | 43,819 | 50,617 | 166,956 |
| 2 | 66 | 70.42 | 1.657 / 2.811 | 1.845 / 3.166 / 5.503 | 350 | 44,133 | 50,528 | 166,968 |
| 3 | 79 | 88.23 | 2.010 / 3.309 | 2.213 / 3.730 / 4.544 | 350 | 44,049 | 50,466 | 167,020 |

Regressions noted: enabling `android:hasCode="true"` with `LoomActivity` (`classes.dex`) adds ~35-45 ms to cold startup and ~1.4 MB PSS on `settings`; lazy-loading `NotoSansCJK-Regular.ttc` during CJK editing adds ~6.5 MB PSS (zero impact before CJK text is shaped). Swipe frame p95 improved from 18.7-20.6 ms to 3.8-4.9 ms via persistent vertex buffer reuse and `PresentMode::Mailbox`.

## The Telegram app on a phone

```sh
python3 Devkit/android/measure.py
```

`measure.py` measures the installed Telegram app (`org.telegram.loom.preview`) on a phone that is connected by USB. It runs on Windows, macOS and Linux and needs only Python 3.9 and `adb` (from `ANDROID_HOME` or `PATH`), no root. Build the app with `CONFIGURATION=release` and `-DSAMPLE_ACCOUNT`; a debug build is refused. Don't touch the phone while it runs, about eight minutes a round.

It does three rounds and prints one table: the rounds, their median and their spread (highest minus lowest). A round has three parts: the chat list, the long chat with the open chat at rest and the background, and the cold start. The first two make the made-up account anew, with 200 chats and a chat of 1000 messages; other accounts in the app stay as they are. The script refuses a locked or power-saving phone and touches the screen only while the app is in front, and puts back the two settings it changes (`stay_on_while_plugged_in` and `debug.telegram.arguments`).

A warm phone lowers its clocks long before the battery is warm, and then the same drag took nearly twice the processor time a frame on a Galaxy S24 Ultra. So every part starts from a stopped app after at least a minute of rest, and before, between and after its steps the script reads the clock limit of every cluster (`scaling_max_freq` against `cpuinfo_max_freq`), the thermal status, the skin and the battery. With a lowered limit, a status above 0 or a battery above 41 °C the part is thrown away and repeated after a longer rest. What was read stands above the table. A phone that doesn't let the limits be read gets "clock limits not measured".

| Number | Where it comes from |
| --- | --- |
| first frame, chat list shown | from the `START` line of the system's log to the first frame that SurfaceFlinger shows, and to the first frame after the app logged its chats |
| time between frames, missed refreshes | `dumpsys SurfaceFlinger --latency` for the surface of the app, from the last frame before the finger leaves the screen until the list stands still, at most 1.5 s, three equal swipes; the drag itself isn't in it |
| main thread at work, waiting for the GPU | `atrace` in the same time: the sections `Loom frame` and `Loom draw` against the times the scheduler let the thread run |
| GPU at work for a frame | `dumpsys gpu --gpuwork` around every swipe, divided by the frames |
| processor | `/proc/<pid>/stat` over 10 s |
| memory | `dumpsys meminfo` |

In the first two parts the app takes itself for online (`TG_OFFLINE_SEED_ONLINE=1`), so nothing on the screen moves by itself. The cold start is without a connection. There the "Connecting" ring turns over the chat list and the app draws all the time, which is why the chat list at rest stands in the table twice.

SurfaceFlinger keeps only the last 127 frames, about a second at 120 Hz. So the script reads them right after the swipe and then every 0.4 s, and joins the readings. If a reading has no frame in common with the ones before, or the first reading after a start is already full, frames were lost: the part is thrown away and repeated.

Nothing is repeated silently: the last row of every part says how many tries it took, how many were thrown away and why. After six tries the part stands in the table as "not counted", and the script goes on with the next one. A phone that doesn't get cool within half an hour ends the script without a table.

A glide is over for the script when nothing new was shown for more than 100 ms and the main thread mostly slept in that time. How long it lasted stands in the table. If the list stands still in less than half a second after a swipe, the part is thrown away and repeated. The app opens the keyboard with a chat, and it stays open while the chat is measured: when it was put away before every swipe, one of three swipes didn't move the chat. A number the phone or the app doesn't give is printed as "not measured".

The app gets `--sample`, `TG_OFFLINE_SEED_CHATS=200` and `TG_OFFLINE_SEED_ONLINE=1` through `debug.telegram.arguments`. An app that doesn't pass the `TG_` words on to its environment has only a short chat list; the script notices that and stops.

## Toolchain

Atlas uses Homebrew `openjdk@21`, Android platform and build tools 35, Rust 1.100.0 with `aarch64-linux-android` and `cargo-ndk` 4.1.2. The [first official Android SDK shipped with Swift 6.3](https://www.swift.org/blog/swift-6.3-released/). Use the [Swift.org 6.4.4 toolchain](https://download.swift.org/swift-6.4.4-release/xcode/swift-6.4.4-RELEASE/swift-6.4.4-RELEASE-osx.pkg) under `~/Library/Developer/Toolchains`. The Apple Swift compiler in Xcode rejects the SDK's Foundation module. The [matching SDK](https://www.swift.org/documentation/articles/swift-sdk-for-android-getting-started.html) was installed with

```sh
swift sdk install https://download.swift.org/swift-6.4.4-release/android-sdk/swift-6.4.4-RELEASE/swift-6.4.4-RELEASE_android.artifactbundle.tar.gz --checksum 02cbb6152920de71709c135d21e4b6797ee136825f834ed68396246f4a20f770
```

Google archives under `https://dl.google.com/android/repository/` were verified against [repository metadata](https://dl.google.com/android/repository/repository2-3.xml) and the [Google APIs image index](https://dl.google.com/android/repository/sys-img/google_apis/sys-img2-3.xml). CMake was already installed and matched the extracted archive.

| Archive | Google SHA-1 |
| --- | --- |
| commandlinetools-mac_arm64-17093898_latest.zip | 5b48dd166df0f8c1fd468a2420f1b763df069a9c |
| platform-tools_r37.0.3-darwin.zip | d48920e2650321710b4d15d3acd9e277d59cd55b |
| emulator-darwin_aarch64-16970787.zip | 3ec739595d44092e835f006d806dd380bc8d6dd7 |
| sys-img/google_apis/arm64-v8a-35_r09.zip | 16f5bceca236b2737008977c4aaf826e46a8de7d |
| android-ndk-r30-darwin.zip | c060be96767eefbb8e0a27796d6f43115fc1a0c4 |
| cmake-3.31.6-darwin.zip | 78c3bf819d7bf6144783aeef06c5f9cbd3f8f5a9 |
