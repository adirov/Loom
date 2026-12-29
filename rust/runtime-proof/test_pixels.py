import gzip
import io
import json
import os
import struct
import sys
import tempfile
import unittest
from pathlib import Path

from first_causes import cause, visible, write_causes
from pixel_content import sample_state
from pixels import capture, compare, projected_ink, select_pages


def frame(step, scale, width, height, pixels):
    return struct.pack("<4sIIII", b"LPX1", step, scale, width, height) + pixels


class PixelComparison(unittest.TestCase):

    def test_supplemental_scenario_keeps_existing_actions_and_runs_its_clock(self):
        from unittest.mock import patch
        import pixel_content

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            bundle = root / "bundles/7"
            bundle.mkdir(parents=True)
            first = dict(name="opening", scenario="opening", steps=[dict(op="mock", index=0)])
            (bundle / "script.json").write_text(json.dumps(dict(scripts=[first])))
            mock = dict(scenarios=dict(opening=dict(actions=[dict(advance=0.5)])))
            (bundle / "page.mock.json").write_text(json.dumps(mock))
            row = dict(page=str(root / "stars.loom"), bundle=str(bundle), recorded=True)
            extra = dict(state=dict(active=True), actions=[dict(advance=500), dict(advance=250)])
            with patch.object(pixel_content, "prepare"):
                self.assertTrue(pixel_content.populate(row, None, "swift", root, root / "out", scenario=extra))
            result = root / "out/bundles/7"
            self.assertEqual(json.loads((bundle / "page.mock.json").read_text()), mock)
            mock["scenarios"]["pixelSample"] = extra
            self.assertEqual(json.loads((result / "page.mock.json").read_text()), mock)
            scripts = json.loads((result / "script.json").read_text())["scripts"]
            self.assertEqual(scripts, [first, dict(name="pixelSample", scenario="pixelSample", steps=[
                dict(op="mock", index=0), dict(op="mock", index=1), dict(op="frame"), dict(op="idle")])])
            self.assertEqual((result / "steps").read_text(), "7")

    def test_tap_waits_for_a_revealed_tab_without_losing_any_checks(self):
        from unittest.mock import patch
        import pixel_content

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            bundle = root / "bundles/7"
            bundle.mkdir(parents=True)
            steps = [dict(op="fixture", index=i, source="tabs") for i in range(3)]
            plan = dict(scripts=[dict(steps=[]), dict(steps=steps)])
            (bundle / "script.json").write_text(json.dumps(plan))
            (bundle / "steps").write_text("5")
            (bundle / "page.mock.json").write_text("{}")
            row = dict(page=str(root / "tabs.loom"), bundle=str(bundle), recorded=True)
            manifest, previous = root / "manifest", root / "previous"
            control = dict(row, page=str(root / "other.loom"), bundle=str(root / "bundles/8"))
            manifest.write_text(json.dumps(row) + "\n" + json.dumps(control))
            projection = root / "projection/7"
            projection.mkdir(parents=True)
            before = (b"2\t@0\tkind\tsaHNjcm9sbA==\n2\t@0\tpaint.text\tsbGFzdA==\n"
                      b"2\t@0.1\tid\tsbGFzdA==\n")
            tap = b"\x05\x03\0\0\0tap"
            with gzip.open(projection / "steps.gz", "wb") as stream:
                for data in [b""] * 5 + [before, tap]:
                    stream.write(struct.pack("<I", len(data)) + data)
            error = "test tabs, step 3 tabs: cannot tap #last: it is outside the 100×40 viewport"
            failure = dict(status="unavailable", error="pixels: loom-runtime-record capture failed: " + error)
            direct = dict(status="unavailable", error="incomplete Swift pixel stream at checkpoint 3: " + error)
            previous.write_text(json.dumps(dict(row, **{"1": failure, "2": direct})) + "\n" +
                                json.dumps(dict(control, **{"1": failure, "2": {"status": "equal"}})))
            motion = root / "SlideMotion.swift"
            for duration, frames in [(0.35, 22), (0.125, 8)]:
                motion.write_text(f"public static let stripDuration: Double = {duration}")
                output = root / str(duration)
                argv = ["pixel_content.py", str(manifest), str(previous), "swift", str(output), "--reveal-taps"]
                with patch.object(sys, "argv", argv), patch.object(pixel_content, "prepare") as project, \
                        patch.object(pixel_content, "SLIDE_MOTION", motion, create=True):
                    pixel_content.main()
                timed, untouched = map(json.loads, (output / "drawing.jsonl").read_text().splitlines())
                self.assertEqual(untouched["bundle"], control["bundle"])
                fresh = Path(timed["bundle"])
                self.assertEqual(project.call_args.args[1]["bundle"], str(fresh))
                self.assertEqual(json.loads((bundle / "script.json").read_text()), plan)
                changed = json.loads((fresh / "script.json").read_text())["scripts"]
                self.assertEqual(changed[0], plan["scripts"][0])
                self.assertEqual(changed[1]["steps"], steps[:1] + [{"op": "frame"}] * frames + steps[1:])
                self.assertEqual((fresh / "steps").read_text(), str(5 + frames))
                self.assertEqual((fresh / "page.mock.json").read_text(), "{}")

    def test_timing_replay_keeps_the_corpus_from_the_content_replay(self):
        import subprocess

        tool = Path(__file__).resolve().parent
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            corpus = root / "corpus"
            bundle = corpus / "bundles/1"
            bundle.mkdir(parents=True)
            (bundle / "steps").write_text("1")
            projection = corpus / "projection/1"
            projection.mkdir(parents=True)
            rect = b",".join(b"d" + struct.pack(">d", n).hex().encode() for n in (0, 0, 10, 10))
            frame = (b"0\t@0\tpaint.image\tsaWNvbi5zdGFy\n" +
                     b"0\t@0\tdisplay.0\t[image,[" + rect + b"]]\n")
            with gzip.open(projection / "steps.gz", "wb") as stream:
                for data in (b"", frame):
                    stream.write(struct.pack("<I", len(data)) + data)
            row = dict(page=str(corpus / "page.loomb"), bundle=str(bundle), recorded=True)
            manifest = corpus / "results.jsonl"
            manifest.write_text(json.dumps(row))
            previous = corpus / "pixels.jsonl"
            empty = dict(status="equal", nonuniformFrames=0)
            previous.write_text(json.dumps(dict(row, status="equal", **{"1": empty, "2": empty})))

            def run(name, *args):
                return subprocess.check_output([sys.executable, "-B", tool / name, *args], text=True)

            original = run("picture_requests.py", manifest)
            self.assertEqual([request["name"] for request in json.loads(original)["requests"]],
                             ["icon.star", "icon.star"])
            content = root / "content"
            run("pixel_content.py", manifest, previous, "unused-recorder", content)
            self.assertEqual(run("picture_requests.py", content / "drawing.jsonl"), original)
            timed = root / "timed"
            run("pixel_content.py", content / "drawing.jsonl", previous, "unused-recorder", timed, "--reveal-taps")
            self.assertEqual(json.loads((timed / "drawing.jsonl").read_text())["corpus"], str(corpus))
            self.assertEqual(run("picture_requests.py", timed / "drawing.jsonl"), original)

    def test_content_replay_prepares_with_the_recorded_profile(self):
        from unittest.mock import patch
        import pixel_content

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            corpus = root / "corpus"
            bundle = corpus / "bundles/1"
            bundle.mkdir(parents=True)
            (bundle / "script.json").write_text(json.dumps(dict(scripts=[dict(steps=[])])))
            projection = corpus / "projection/1"
            projection.mkdir(parents=True)
            (projection / "clusters").write_bytes(b"clusters")
            row = dict(page=str(corpus / "telegram/packages/example.loom"), bundle=str(bundle),
                       recorded=True, corpus=str(corpus))
            output = root / "content"
            with patch.object(pixel_content, "prepare") as prepare:
                self.assertTrue(pixel_content.populate(row, {"title": "Loom"}, "recorder", root / "earlier", output))
            self.assertEqual(prepare.call_args.args[3], corpus / "telegram/profile")
            self.assertEqual((output / "projection/1/clusters").read_bytes(), b"clusters")

    def test_desktop_ink_reuses_the_measured_replies_and_checks_every_pixel(self):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            bundle = root / "bundle"
            bundle.mkdir()
            (bundle / "steps").write_text("1")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[]}]}')
            (root / "hosts").write_bytes(b"text.ink\x05\x04\0\0\0pure")
            row = dict(recorded=True, page="fixture", bundle=str(bundle), projection=str(root))
            swift, rust = root / "swift", root / "rust"
            swift.write_bytes(b"recorder")
            recordings = []
            mismatch = False

            @contextmanager
            def replay(command, timeout, env, source=None):
                if command[0] == swift and command[1] == "drawing-hosts":
                    recordings.append("hosts")
                    command[-1].write_bytes(b"measured")
                    yield io.BytesIO()
                    return
                scale = int(command[3])
                if command[0] == rust:
                    self.assertEqual(command[2].read_bytes(), b"measured")
                else:
                    recordings.append("pixels")
                color = int(command[0] == rust and mismatch and scale == 2)
                pixels = bytes([color, 2, 3, 4, 5, 6, 7, 8]) * scale ** 2
                yield io.BufferedReader(io.BytesIO(frame(0, scale, 2 * scale, scale, pixels)))

            with patch("pixels.capture", replay), patch("swift_frames.linked_libraries", return_value=()):
                result = page(row, swift, rust, 5, root, root / "cache")
                self.assertEqual(result["status"], "equal")
                self.assertTrue(visible(result))
                mismatch = True
                result = page(row, swift, rust, 5, root, root / "cache")
                self.assertEqual(result["status"], "different")
                self.assertEqual(result["2"]["rustRGBA"], [1, 2, 3, 4])
                self.assertEqual(recordings, ["hosts", "pixels"] * 2)

    def test_drawing_replies_restart_the_whole_comparison(self):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "steps").write_text("2")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[{}]}]}')
            row = dict(recorded=True, page="fixture", bundle=folder, projection=folder)
            recordings = []

            missing_again = False

            @contextmanager
            def replay(command, timeout, env, source=None):
                if command[1] == "drawing-hosts":
                    recordings.append(command[2])
                    command[3].write_bytes(b"measured")
                    yield io.BytesIO()
                    return
                scale = int(command[-1])
                if command[0] == "rust" and command[2] == bundle / "hosts":
                    raise ValueError("layout: MissingReply(3)")
                if command[0] == "rust":
                    self.assertEqual(command[2].read_bytes(), b"measured")
                    if missing_again:
                        raise ValueError("layout: MissingReply(9)")
                data = bytearray()
                for step in range(2):
                    color = int(command[0] == "rust" and step == 1 and scale == 2)
                    pixels = bytes([color, 2, 3, 4, 5, 6, 7, 8]) * scale ** 2
                    data.extend(frame(step, scale, 2 * scale, scale, pixels))
                yield io.BufferedReader(io.BytesIO(data))

            with patch("pixels.capture", replay):
                result = page(row, "swift", "rust", 5, bundle)
            self.assertEqual(recordings, [bundle, bundle])
            self.assertEqual(result["1"]["nonuniformFrames"], 2)
            self.assertEqual(result["2"]["status"], "different")
            self.assertEqual(result["2"]["step"], 1)
            self.assertIn("MissingReply(3)", result["2"]["projectionError"])
            missing_again = True
            recordings.clear()
            with patch("pixels.capture", replay):
                result = page(row, "swift", "rust", 5, bundle)
            self.assertEqual(recordings, [bundle, bundle])
            self.assertEqual(result["status"], "unavailable")
            for scale in ("1", "2"):
                self.assertIn("MissingReply(3)", result[scale]["projectionError"])
                self.assertIn("MissingReply(9)", result[scale]["error"])

    def test_a_page_that_places_letters_is_repeated_with_the_places_of_its_drawing(self):
        self.check_repeated_replies(b"text.clusters", "pixels")

    def test_view_size_mismatch_retries_with_drawing_replies(self):
        self.check_repeated_replies(b"widthState", "drawing-hosts")

    def test_keyboard_action_missing_after_view_size_retry_uses_the_drawn_calls(self):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "steps").write_text("2")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[{}]}]}')
            (bundle / "page.loomb").write_bytes(b"widthState")
            row = dict(recorded=True, page="fixture", bundle=folder, projection=folder)
            error = "unrecorded host call after keyboard step: UnboundFunction(4)"

            @contextmanager
            def replay(command, timeout, env, source=None):
                if command[0] == "swift" and isinstance(command[-1], Path):
                    command[-1].write_bytes(command[1].encode())
                    yield io.BytesIO()
                    return
                scale = int(command[-1])
                rust = command[0] == "rust"
                stale = rust and command[2] == bundle / "hosts"
                if rust and not stale:
                    if command[2].read_bytes() == b"drawing-hosts":
                        raise ValueError(error)
                    self.assertEqual(command[2].read_bytes(), b"pixels")
                    self.assertEqual(env["LOOM_PROOF_DRAWING_HOSTS"], "1")
                data = bytearray()
                for step in range(2):
                    color = int(stale or (rust and step == 1 and scale == 2))
                    pixels = bytes([color, 2, 3, 255, 5, 6, 7, 255]) * scale ** 2
                    data.extend(frame(step, scale, 2 * scale, scale, pixels))
                yield io.BufferedReader(io.BytesIO(data))

            with patch("pixels.capture", replay):
                result = page(row, "swift", "rust", 5, bundle)
            self.assertEqual(result["1"]["status"], "equal")
            self.assertEqual(result["1"]["nonuniformFrames"], 2)
            self.assertEqual(result["2"]["status"], "different")
            self.assertEqual(result["2"]["step"], 1)
            for scale in ("1", "2"):
                self.assertEqual(result[scale]["drawingError"], error)

    def test_a_page_that_measures_text_is_repeated_with_the_sizes_of_its_drawing(self):
        self.check_repeated_replies(b"text.measure", "pixels")

    def test_a_page_that_reads_its_window_and_measures_text_gets_the_sizes_of_its_drawing(self):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "steps").write_text("2")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[{}]}]}')
            (bundle / "page.loomb").write_bytes(b"widthState text.measure")
            row = dict(recorded=True, page="fixture", bundle=folder, projection=folder)
            modes = []

            @contextmanager
            def replay(command, timeout, env, source=None):
                if command[1] in ("pixels", "drawing-hosts") and isinstance(command[-1], Path):
                    modes.append(command[1])
                    command[-1].write_bytes(command[1].encode())
                    yield io.BytesIO()
                    return
                scale = int(command[-1])
                hosts = command[2] if command[0] == "rust" else None
                if hosts and hosts.is_file() and hosts.read_bytes() == b"drawing-hosts":
                    raise ValueError('Error: "open: Unsupported(\\"standard library function\\")"')
                color = 0 if hosts == bundle / "hosts" else 1
                data = bytearray()
                for step in range(2):
                    pixels = bytes([color, 2, 3, 255, 5, 6, 7, 255]) * scale ** 2
                    data.extend(frame(step, scale, 2 * scale, scale, pixels))
                yield io.BufferedReader(io.BytesIO(data))

            with patch("pixels.capture", replay):
                result = page(row, "swift", "rust", 5, bundle)
            self.assertEqual(modes, ["drawing-hosts", "pixels"] * 2)
            self.assertEqual(result["status"], "equal")

    def test_missing_reply_on_text_measured_page_retries_with_pixels(self):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "steps").write_text("2")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[{}]}]}')
            (bundle / "page.loomb").write_bytes(b"text.measure")
            row = dict(recorded=True, page="fixture", bundle=folder, projection=folder)
            modes = []

            @contextmanager
            def replay(command, timeout, env, source=None):
                if command[1] in ("pixels", "drawing-hosts") and isinstance(command[-1], Path):
                    modes.append(command[1])
                    command[-1].write_bytes(b"measured")
                    yield io.BytesIO()
                    return
                scale = int(command[-1])
                if command[0] == "rust" and command[2] == bundle / "hosts":
                    raise ValueError("layout: MissingReply(0)")
                data = bytearray()
                for step in range(2):
                    pixels = bytes([1, 2, 3, 255, 5, 6, 7, 255]) * scale ** 2
                    data.extend(frame(step, scale, 2 * scale, scale, pixels))
                yield io.BufferedReader(io.BytesIO(data))

            with patch("pixels.capture", replay):
                result = page(row, "swift", "rust", 5, bundle)
            self.assertEqual(modes, ["pixels", "pixels"])
            self.assertEqual(result["status"], "equal")
            self.assertEqual(result["1"]["nonuniformFrames"], 2)
            self.assertEqual(result["2"]["nonuniformFrames"], 2)

    def check_repeated_replies(self, code, mode):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "steps").write_text("2")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[{}]}]}')
            (bundle / "page.loomb").write_bytes(code)
            row = dict(recorded=True, page="fixture", bundle=folder, projection=folder)
            recordings = []

            @contextmanager
            def replay(command, timeout, env, source=None):
                if command[1] == mode and len(command) == (5 if mode == "pixels" else 4):
                    recordings.append(command[2])
                    command[-1].write_bytes(b"measured")
                    yield io.BytesIO()
                    return
                scale = int(command[-1])
                stale = command[0] == "rust" and command[2] == bundle / "hosts"
                data = bytearray()
                for step in range(2):
                    pixels = (bytes([0, 0, 0, 255] * 2) if stale else bytes([1, 2, 3, 255, 5, 6, 7, 255])) * scale ** 2
                    data.extend(frame(step, scale, 2 * scale, scale, pixels))
                yield io.BufferedReader(io.BytesIO(data))

            with patch("pixels.capture", replay):
                result = page(row, "swift", "rust", 5, bundle)
            self.assertEqual(recordings, [bundle, bundle])
            self.assertEqual(result["status"], "equal")
            self.assertEqual(result["1"]["nonuniformFrames"], 2)
            self.assertEqual(result["2"]["nonuniformFrames"], 2)

    def test_arguments_recorded_while_drawing_still_require_every_call_and_pixel(self):
        self.check_scene_arguments("g3d.gravity")

    def test_live_tile_actions_still_require_every_call_and_pixel(self):
        self.check_scene_arguments("p2d.setTile")

    def test_unbound_function_retries_with_drawing_hosts_and_checks_every_pixel(self):
        self.check_drawing_hosts("handle: UnboundFunction(20)")

    def test_missing_text_measurement_retries_with_drawing_hosts(self):
        self.check_drawing_hosts(r'Error: "open: Unsupported(\"standard library function\")"', b"text.measure")

    def test_missing_text_measurements_while_scrolling_retry_with_the_drawing(self):
        self.check_drawing_hosts("scroll motion: MissingReply(1)", b"text.measure")

    def check_drawing_hosts(self, error, code=b""):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "steps").write_text("2")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[{}]}]}')
            (bundle / "page.loomb").write_bytes(code)
            row = dict(recorded=True, page="fixture", bundle=folder, projection=folder)
            recordings = []

            @contextmanager
            def replay(command, timeout, env, source=None):
                scale = int(command[3])
                if command[0] == "swift" and len(command) == 5:
                    self.assertEqual(command[:3], ["swift", "pixels", bundle])
                    recordings.append(scale)
                    command[4].write_bytes(bytes([scale]))
                if command[0] == "rust":
                    if command[2] == bundle / "hosts":
                        raise ValueError(error)
                    self.assertEqual(command[2].read_bytes(), bytes([scale]))
                    self.assertEqual(env.get("LOOM_PROOF_DRAWING_HOSTS"), "1")
                data = bytearray()
                for i in range(2):
                    pixels = bytes([1, 2, 3, 255, 5, 6, 7, 255]) * scale ** 2
                    data.extend(frame(i, scale, 2 * scale, scale, pixels))
                yield io.BufferedReader(io.BytesIO(data))

            with patch("pixels.capture", replay):
                result = page(row, "swift", "rust", 5, bundle)
            self.assertEqual(recordings, [1, 2])
            self.assertEqual(result["status"], "equal")
            for scale in ("1", "2"):
                self.assertIn(error, result[scale]["projectionError"])
                self.assertEqual(result[scale]["nonuniformFrames"], 2)

    def check_scene_arguments(self, action):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "steps").write_text("2")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[{}]}]}')
            row = dict(recorded=True, page="fixture", bundle=folder, projection=folder)
            recordings = []

            @contextmanager
            def replay(command, timeout, env, source=None):
                scale = int(command[3])
                if command[0] == "swift" and len(command) == 5:
                    self.assertEqual(command[:3], ["swift", "pixels", bundle])
                    recordings.append(scale)
                    command[4].write_bytes(bytes([scale]))
                if command[0] == "rust":
                    if command[2] == bundle / "hosts":
                        raise ValueError(f"host arguments {action} 0 vs null")
                    self.assertEqual(command[2].read_bytes(), bytes([scale]))
                    if scale == 1:
                        raise ValueError(f"host arguments {action} 1 vs null")
                data = bytearray()
                for i in range(2):
                    color = int(command[0] == "rust" and i == 1)
                    pixels = bytes([color, 2, 3, 4, 5, 6, 7, 8]) * scale ** 2
                    data.extend(frame(i, scale, 2 * scale, scale, pixels))
                yield io.BufferedReader(io.BytesIO(data))

            with patch("pixels.capture", replay):
                result = page(row, "swift", "rust", 5, bundle)
            self.assertEqual(recordings, [1, 2])
            for scale in ("1", "2"):
                self.assertIn(f"{action} 0 vs null", result[scale]["projectionError"])
            self.assertEqual(result["1"]["status"], "unavailable")
            self.assertIn(f"{action} 1 vs null", result["1"]["error"])
            self.assertEqual(result["2"]["status"], "different")
            self.assertEqual(result["2"]["step"], 1)

    def test_stale_move_requires_new_events_and_full_comparison(self):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "steps").write_text("2")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[{}]}]}')
            row = dict(recorded=True, page="fixture", bundle=folder, projection=folder)
            stale = bundle / "steps.gz"
            stale.write_bytes(gzip.compress(b"old"))
            attempts = []

            @contextmanager
            def replay(command, timeout, env, source=None):
                if command[1] == "project":
                    attempts.append(command[2])
                    command[3].write_bytes(b"new hosts")
                    yield io.BytesIO(b"new events")
                    return
                if source == stale:
                    raise ValueError(failure)
                scale = int(command[-1])
                if source:
                    self.assertEqual(gzip.decompress(source.read_bytes()), b"new events")
                    self.assertEqual(command[2].read_bytes(), b"new hosts")
                pixels = bytes(range(8)) * scale ** 2
                last = pixels[::-1] if source and scale == 2 else pixels
                data = frame(0, scale, 2 * scale, scale, pixels) + frame(1, scale, 2 * scale, scale, last)
                yield io.BufferedReader(io.BytesIO(data))

            with patch("pixels.capture", replay):
                failure = "unsupported event move with coordinates"
                result = page(row, "swift", "rust", 5, bundle)
                self.assertEqual(attempts, [bundle, bundle])
                self.assertEqual(result["1"]["nonuniformFrames"], 2)
                self.assertEqual(result["2"]["status"], "different")
                self.assertEqual(result["2"]["step"], 1)
                self.assertEqual(result["2"]["projectionError"], failure)
                self.assertEqual(gzip.decompress(stale.read_bytes()), b"old")
                attempts.clear()
                failure = "hosted slot mismatch"
                self.assertEqual(page(row, "swift", "rust", 5, bundle)["status"], "unavailable")
                self.assertFalse(attempts)

    def test_stale_move_after_drawing_replies_keeps_the_pixel_hosts(self):
        from contextlib import contextmanager
        from unittest.mock import patch
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "steps").write_text("2")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[{}]}]}')
            row = dict(recorded=True, page="fixture", bundle=folder, projection=folder)
            stale = bundle / "steps.gz"
            stale.write_bytes(gzip.compress(b"old"))
            stale_move = "unsupported event move with coordinates"

            @contextmanager
            def replay(command, timeout, env, source=None):
                if command[1] == "project":
                    command[3].write_bytes(b"project")
                    yield io.BytesIO(b"fresh")
                    return
                if command[1] == "pixels" and len(command) == 5:
                    command[-1].write_bytes(b"pixels")
                    yield io.BytesIO()
                    return
                if source and "LOOM_PROOF_DRAWING_HOSTS" not in env:
                    raise ValueError("handle: UnboundFunction(40)")
                if source == stale:
                    raise ValueError(stale_move)
                if source:
                    self.assertEqual(command[2].read_bytes(), b"pixels")
                    self.assertEqual(gzip.decompress(source.read_bytes()), b"fresh")
                scale = int(command[-1])
                ink = bytes(range(8)) * scale ** 2
                last = ink[::-1] if source and scale == 2 else ink
                yield io.BufferedReader(io.BytesIO(frame(0, scale, 2 * scale, scale, ink) +
                                                  frame(1, scale, 2 * scale, scale, last)))

            with patch("pixels.capture", replay):
                result = page(row, "swift", "rust", 5, bundle)
                self.assertEqual(result["1"]["status"], "equal")
                self.assertEqual(result["2"]["status"], "different")
                self.assertEqual(result["2"]["step"], 1)
                self.assertEqual(result["2"]["eventError"], stale_move)
                self.assertIn("UnboundFunction", result["2"]["projectionError"])
                self.assertEqual(gzip.decompress(stale.read_bytes()), b"old")

    def test_every_pixel_at_both_scales(self):
        sizes = []
        for scale in (1, 2):
            width, height = 3 * scale, 37 * scale
            pixels = bytes(range(4)) * (width * height)
            stream = b"".join(frame(i, scale, width, height, pixels) for i in range(2))
            self.assertEqual(compare(io.BytesIO(stream), io.BytesIO(stream), 2, scale, sizes),
                             {"status": "equal", "steps": 2, "nonuniformFrames": 0})
            changed = stream[:-1] + b"\x04"
            diff = compare(io.BytesIO(stream), io.BytesIO(changed), 2, scale, [])
            self.assertEqual((diff["step"], diff["x"], diff["y"]), (1, width - 1, height - 1))
            self.assertEqual((diff["swiftRGBA"], diff["rustRGBA"]), ([0, 1, 2, 3], [0, 1, 2, 4]))

    def test_count_pixels_continues_across_rows_and_steps_and_checks_the_end(self):
        blank = bytes(2 * 33 * 4)
        first = b"\x01\x02\x03\x04" + blank[4:-1] + b"\xff"
        last = blank[:-4] + b"\x05\x06\x07\x08"

        def stream(*images):
            return b"".join(frame(step, 1, 2, 33, image) for step, image in enumerate(images))

        left = stream(blank, blank, blank)
        right = stream(first, blank, last)
        result = compare(io.BytesIO(left), io.BytesIO(right), 3, 1, [], count_pixels=True)
        self.assertEqual(result["status"], "different")
        self.assertEqual(result["steps"], 3)
        self.assertEqual([(d["step"], d["x"], d["y"], d["pixels"]) for d in result["differences"]],
                         [(0, 0, 0, 2), (2, 1, 32, 1)])
        self.assertEqual(result["differences"][1]["rustRGBA"], [5, 6, 7, 8])
        for invalid in (right[:-1], right + b"x"):
            with self.assertRaises(ValueError):
                compare(io.BytesIO(left), io.BytesIO(invalid), 3, 1, [], count_pixels=True)

    def test_count_preserves_the_first_pixel_and_finds_the_most_frequent_pair(self):
        edge, ink, other = (bytes([x, 1, 2, 255]) for x in (10, 11, 12))
        left = frame(0, 1, 1, 34, edge + ink * 33)
        right = frame(0, 1, 1, 34, ink + other * 33)
        diff = compare(io.BytesIO(left), io.BytesIO(right), 1, 1, [], count_pixels=True)["differences"][0]
        self.assertEqual((diff["pixels"], diff["swiftRGBA"], diff["rustRGBA"]), (34, list(edge), list(ink)))
        self.assertEqual(diff["commonRGBA"], [list(ink), list(other)])

    def test_content_scenario_uses_empty_inputs_and_respects_nonvisual_roots(self):
        states = 'state label = ""\nstate size = [0, 0]\nstate width = 42\nstate visible = false\n'
        for root in ("", "Spacer()", "Group {}", "VStack {}"):
            self.assertEqual(sample_state(states + root), {})
        self.assertEqual(sample_state(states + "Text(label)"),
                         {"label": "Loom", "size": [160, 44], "visible": True})

    def test_content_scenario_exercises_rows_and_formatted_text(self):
        source = 'state rows = []\nif visible { for row in rows key row.key { Row(fill: row.background) } }'
        rows = sample_state(source)["rows"]
        self.assertEqual([r["key"] for r in rows], [0, 1])
        self.assertNotEqual(rows[0]["background"], rows[1]["background"])
        source = 'state runs = []\nMeasuredText(spans: runs)'
        self.assertEqual(sample_state(source), {"runs": [{"text": "Loom"}]})

    def test_second_host_checks_ink_and_requires_both_recorders(self):
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "steps.gz"
            def packet(data):
                return struct.pack("<I", len(data)) + data
            spacer = packet(b"open") + packet(b"0\t@0\tdisplay.0\t[sc3BhY2Vy]")
            source.write_bytes(gzip.compress(spacer))
            self.assertFalse(projected_ink(source))
            source.write_bytes(gzip.compress(packet(b"open") + packet(b"0\t@0\tdisplay.0\t[scmVjdA==,[]]")))
            self.assertTrue(projected_ink(source))
            source.write_bytes(gzip.compress(spacer + packet(b"set") + packet(b"1\t@0\tdisplay.1\t[text,[]]")))
            self.assertTrue(projected_ink(source))
        plain = frame(0, 1, 2, 1, bytes(8))
        ink = b"LPXW" + plain[4:-1] + b"\xff"
        with self.assertRaises(ValueError):
            compare(io.BytesIO(ink), io.BytesIO(plain), 1, 1, [], b"LPXW")
        second = compare(io.BytesIO(ink), io.BytesIO(ink), 1, 1, [], b"LPXW")
        self.assertEqual(second["nonuniformFrames"], 1)
        row = {"1": dict(nonuniformFrames=0), "2": dict(nonuniformFrames=0)}
        row["1"]["whiteHost"] = second
        self.assertFalse(visible(row))
        row["2"]["whiteHost"] = second
        self.assertTrue(visible(row))

    def test_compressed_replay_and_exit_status(self):
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "steps.gz"
            source.write_bytes(gzip.compress(b"abc" * 100000))
            command = [Path(sys.executable), "-c", "import sys; sys.stdout.buffer.write(str(len(sys.stdin.buffer.read())).encode('ascii') + b'\\n')"]
            with capture(command, 5, os.environ, source) as output:
                self.assertEqual(output.read(), b"300000\n")
            command[-1] = "import sys; print('renderer failed', file=sys.stderr); sys.exit(1)"
            with self.assertRaisesRegex(ValueError, "renderer failed"):
                with capture(command, 5, os.environ, source) as output:
                    self.assertEqual(output.read(), b"")

    def test_pixel_diagnosis_uses_selected_projection(self):
        from contextlib import contextmanager
        from unittest.mock import patch
        from first_causes import first_cause
        from pixels import page

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            bundle = root / "bundles" / "9"
            bundle.mkdir(parents=True)
            (bundle / "steps").write_text("1")
            (bundle / "script.json").write_text('{"scripts":[{"steps":[]}]}')
            default = root / "projection" / "9"
            other = root / "other" / "projection" / "9"
            explicit = root / "selected"
            manifest_root = root / "manifest"
            relocated = manifest_root / "projection" / "9"
            rect = b",".join(b"d" + struct.pack(">d", n).hex().encode() for n in (0, 0, 2, 1))
            for directory, kind in ((default, b"fill"), (other, b"stroke"), (explicit, b"text"), (relocated, b"ellipse")):
                directory.mkdir(parents=True)
                transcript = b"0\t@0\tdisplay.0\t[" + kind + b",[" + rect + b"],[]]\n"
                (directory / "steps.gz").write_bytes(gzip.compress(
                    struct.pack("<II", 0, len(transcript)) + transcript))
                (directory / "hosts").write_bytes(b"")

            @contextmanager
            def replay(command, timeout, env, source=None):
                scale = int(command[-1])
                is_rust = command[0] == "rust"
                if is_rust:
                    self.assertEqual(source, selected / "steps.gz")
                pixels = bytes([int(is_rust), 2, 3, 4, 5, 6, 7, 8]) * scale ** 2
                yield io.BufferedReader(io.BytesIO(frame(0, scale, 2 * scale, scale, pixels)))

            rows = []
            for fields, selected, kind, corpus in (
                    ({}, default, "fill", root),
                    ({"corpus": str(root / "other")}, other, "stroke", root),
                    ({"corpus": str(root / "other"), "projection": str(explicit)}, explicit, "text", root),
                    ({}, relocated, "ellipse", manifest_root)):
                with self.subTest(kind=kind):
                    row = dict(recorded=True, page=kind + ".loom", bundle=str(bundle), **fields)
                    with patch("pixels.capture", replay):
                        result = page(row, "swift", "rust", 5, corpus)
                    self.assertEqual(result["status"], "different")
                    self.assertEqual((result["1"]["x"], result["1"]["y"]), (0, 0))
                    label = "RGBA pixel difference within Swift projected " + kind + " bounds"
                    self.assertEqual(first_cause(result, bundle), label)
                    rows.append(result)
                    previous = root / "legacy.jsonl"
                    old = {key: value for key, value in result.items() if key != "projection"}
                    previous.write_text(json.dumps(old))
                    self.assertEqual(select_pages([row], previous, [label], corpus), [row])

            output = root / "causes.tsv"
            write_causes(rows, output)
            self.assertEqual(output.read_text().splitlines(), [
                "cause\tpages\texamples",
                "RGBA pixel difference within Swift projected ellipse bounds\t1\tellipse.loom",
                "RGBA pixel difference within Swift projected fill bounds\t1\tfill.loom",
                "RGBA pixel difference within Swift projected stroke bounds\t1\tstroke.loom",
                "RGBA pixel difference within Swift projected text bounds\t1\ttext.loom",
            ])

    def test_first_cause_counts_a_recorded_page_once(self):
        missing = dict(status="unavailable", error='Error: "frame 2: picture peer:1: Resource"')
        difference = dict(status="different", step=4, x=1, y=0)
        rows = [
            {"page": "pane", "bundle": "0", "status": "different", "1": difference, "2": missing},
            {"page": "list", "bundle": "1", "status": "unavailable", "1": missing, "2": missing},
            {"page": "record failure", "recorded": False, "status": "unavailable"},
            {"page": "same", "status": "equal"},
        ]
        with tempfile.TemporaryDirectory() as folder:
            output = Path(folder) / "causes.tsv"
            write_causes(rows, output)
            self.assertEqual(output.read_text().splitlines(), [
                "cause\tpages\texamples", "named picture (peer:)\t2\tlist | pane",
            ])

    def test_cause_replay_uses_current_bundles_and_requires_both_scales(self):
        rows = [dict(page=f"/new/generated/{name}.loom", bundle=f"/new/bundles/{i}", recorded=True)
                for i, name in enumerate(["visible", "uniform", "hosted"])]
        visible = dict(status="equal", nonuniformFrames=1)
        prior = [dict(row, page=row["page"].replace("/new/", "/old/"), status="equal",
                      **{"1": visible, "2": visible}) for row in rows]
        prior[1]["2"] = dict(status="equal", nonuniformFrames=0)
        prior[2]["status"] = "unavailable"
        prior[2]["1"] = dict(status="unavailable", error="frame 1: hosted slot rows")
        with tempfile.TemporaryDirectory() as folder:
            previous = Path(folder) / "results.jsonl"
            previous.write_text("".join(json.dumps(row) + "\n" for row in prior))
            self.assertEqual(select_pages(rows, previous, ["uniform frames", "hosted slot"]), rows[1:])
            with self.assertRaisesRegex(ValueError, "no pages"):
                select_pages(rows, previous, ["unknown"])

    def test_empty_selection_has_a_covered_region_and_nonempty_bounds(self):
        source = 'state facts = ["regions": [], "positions": [:]]\nZStack { Text(region.ink, facts.positions) }'
        facts = sample_state(source)["facts"]
        region = facts["regions"][0]
        self.assertIn(facts["positions"][region["block"]], range(facts["from"], facts["to"]))
        self.assertGreater(region["ink"]["width"], 0)
        self.assertGreater(region["ink"]["height"], 0)

    def test_prior_projected_cause_survives_relocation_and_shorter_scripts(self):
        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder) / "bundles/9"
            projection = Path(folder) / "projection/9/steps.gz"
            projection.parent.mkdir(parents=True)
            projection.write_bytes(gzip.compress(struct.pack("<II", 0, 0)))
            row = dict(page="/new/generated/tab.loom", bundle=str(bundle), recorded=True)
            difference = dict(status="different", step=2, x=1, y=0)
            self.assertEqual(cause(difference, bundle, 1), (2, "RGBA pixel difference"))
            label = "RGBA pixel difference within Swift projected text bounds"
            old = dict(page="/old/generated/tab.loom", status="different", firstCause=label,
                       **{"1": difference, "2": difference})
            previous = Path(folder) / "results.jsonl"
            previous.write_text(json.dumps(old))
            self.assertEqual(select_pages([row], previous, [label]), [row])

    def test_long_picture_logs_keep_the_final_error_and_checkpoint(self):
        command = [Path(sys.executable), "-c",
                   "import sys; print('warning' * 2000, file=sys.stderr); sys.exit('frame 12: picture avatar:1: Resource')"]
        with self.assertRaisesRegex(ValueError, "frame 12: picture avatar:1"):
            with capture(command, 5, os.environ) as stream:
                self.assertEqual(stream.read(), b"")
        legacy = dict(status="unavailable", error='incomplete Rust pixel stream at checkpoint 6: missing picture "photo:3"')
        self.assertEqual(cause(legacy, Path("."), 1), (6, "named picture (photo:)"))

    def test_first_cause_keeps_the_unbound_media_checkpoint(self):
        row = dict(status="unavailable", error="hosted slot rows at step 14: Swift unbound 0, Rust unbound 1")
        self.assertEqual(cause(row, Path("."), 1), (14, "hosted slot"))

    def test_missing_property_uses_its_resource_name(self):
        outcome = dict(status="unavailable", error='Error: "frame 3: missing display property 164 on element 8"')
        self.assertEqual(cause(outcome, Path("."), 2), (3, "missing display property preventsCapture"))

    def test_incomplete_and_mislabeled_captures(self):
        shot = frame(0, 1, 2, 1, bytes(8))
        for bad in (b"", shot[:-1], shot + b"x", frame(1, 1, 2, 1, bytes(8)),
                    frame(0, 2, 2, 1, bytes(8)), frame(0, 1, 0, 1, b"")):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                compare(io.BytesIO(shot), io.BytesIO(bad), 1, 1, [])
        wrong_size = frame(0, 2, 2, 1, bytes(8))
        with self.assertRaises(ValueError):
            compare(io.BytesIO(wrong_size), io.BytesIO(wrong_size), 1, 2, [(2, 1)])
