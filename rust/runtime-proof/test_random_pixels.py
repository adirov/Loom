from collections import Counter
import json
import unittest
from unittest.mock import Mock, patch

from check_random_pixels import check, decorate, examples, group_key, minimize, replay


class RandomPixels(unittest.TestCase):
    def recorded(self, seed):
        with patch("check_random_pixels.replay", return_value=[]) as draw:
            self.assertTrue(check(None, None, None, seed, {}))
            draw.assert_called_once()
            self.assertEqual(draw.call_args.kwargs["scales"], (1, 2))
            return draw.call_args.args[2:4]

    def test_original_seeds_still_use_the_generated_fixture(self):
        source = 'state rows = []\nVStack {\n    HStack { Text("Next") }\n}\n'
        case = dict(actions=[{"scroll": i} for i in range(24)])
        path = Mock()
        path.read_text.return_value = source
        with patch("check_random_pixels.fixture", return_value=(path, case)) as fixture:
            for seed in range(1, 301):
                self.assertEqual(self.recorded(seed), decorate(seed, source, case))
                self.assertEqual(fixture.call_args.args[-1], seed)

    @patch("check_random_pixels.fixture", side_effect=AssertionError("unexpected first series fixture"))
    def test_each_control_has_its_own_actions(self, fixture):
        for first, view, event in [(301, "TextField(", "type"), (325, ".onMenu", "menu"),
                                   (349, "Slider(", "set"), (373, "Toggle(", "tap"),
                                   (397, "Segments(", "select")]:
            for seed in range(first, first + 24):
                with self.subTest(seed=seed):
                    source, case = self.recorded(seed)
                    self.assertIn(view, source)
                    self.assertTrue(any(event in action for action in case["actions"]))
                    if view == ".onMenu":
                        self.assertIn("if open {", source)
                        self.assertIn("tap", case["actions"][-1])
                    else:
                        self.assertIn(".disabled(", source)
                        self.assertIn({"set": {"locked": True}}, case["actions"])

    def test_rows_enter_leave_and_move_by_key(self):
        for seed in range(565, 601):
            with self.subTest(seed=seed):
                source, case = self.recorded(seed)
                self.assertIn("for i in rows key i", source)
                self.assertIn(".animation(", source)
                self.assertIn(".transition(", source)
                original = json.loads(source.split("state rows = ")[1].splitlines()[0])
                steps = case["actions"]
                added, removed, moved = [a["set"]["rows"] for a in steps if "set" in a]
                self.assertLess(set(original), set(added))
                self.assertLess(set(removed), set(added))
                self.assertNotEqual(removed, original)
                self.assertCountEqual(moved, removed)
                self.assertNotEqual(moved, removed)
                for i, action in enumerate(steps):
                    if "set" in action:
                        self.assertTrue(0 < steps[i + 1]["advance"] < 200)
                        self.assertGreaterEqual(steps[i + 2]["advance"], 200)

    def test_transforms_and_cutouts_are_separate(self):
        for seed in range(445, 517):
            with self.subTest(seed=seed):
                source, case = self.recorded(seed)
                self.assertEqual(".rotation(" in source, seed <= 468)
                self.assertEqual(".scale(" in source, 469 <= seed <= 492)
                self.assertEqual(".mask(" in source, seed >= 493)
                if seed >= 493:
                    self.assertIn('fillRule: "evenOdd"', source)
                    self.assertIn("Z M", source)
                else:
                    self.assertIn(".animation(", source)
                    self.assertIn("amount", case["actions"][1]["set"])

    def test_gradient_tint_and_multiline_spans(self):
        for seed in range(421, 445):
            source, _ = self.recorded(seed)
            self.assertIn(".gradient(", source)
        for seed in range(517, 541):
            source, case = self.recorded(seed)
            self.assertIn('Image("duck").tint(', source)
            self.assertIn("ink", case["actions"][0]["set"])
        for seed in range(541, 565):
            source, _ = self.recorded(seed)
            self.assertIn('Span("\\n")', source)
            self.assertIn(".bold()", source)
            self.assertIn(".italic()", source)

    def test_new_seeds_repeat_and_balance_appearance_per_kind(self):
        pages = set()
        for first in range(301, 566, 24):
            count = 36 if first == 565 else 24
            pairs = Counter()
            for seed in range(first, first + count):
                source, case = self.recorded(seed)
                self.assertEqual((source, case), self.recorded(seed))
                pages.add((source, json.dumps(case)))
                pairs[case["theme"], case["direction"]] += 1
            self.assertEqual(pairs, {(theme, direction): count // 4 for theme in ("light", "dark")
                                     for direction in ("ltr", "rtl")})
        self.assertEqual(len(pages), 300)

    def test_six_character_label_can_drop_a_two_character_prefix(self):
        diff = dict(step=0, scale=1, pixels=2, swiftRGBA=[1, 2, 3, 255], rustRGBA=[0, 0, 0, 255])

        def replay(body, case):
            return [diff] if body in ('Text("Привет")', 'Text("ивет")') else []

        body, _, _ = minimize('Text("Привет")', dict(actions=[]), diff, replay)
        self.assertEqual(body, 'Text("ивет")')

    def test_isolate_a_label_that_agrees_at_the_minimum_width(self):
        source = 'VStack {\n    Text("Привет").font(size: 22)\n}\n'
        case = dict(width=320, height=96, actions=[])
        diff = dict(step=0, scale=1, pixels=2, swiftRGBA=[1, 2, 3, 255], rustRGBA=[0, 0, 0, 255])

        def replay(body, scenario, scales):
            if "Привет" in body and ("font" in body or scenario["width"] == 22):
                return [diff]
            return []

        (body, reduced, _), = examples(source, case, diff, replay)
        self.assertEqual(body.strip(), 'Text("Привет")')
        self.assertEqual(reduced["width"], 22)

    def test_isolate_a_label_only_if_its_removal_clears_the_opening_difference(self):
        source = '''VStack {
    Text("Loom")
    Text("مرحبا").font(size: 22)
}
'''
        target = dict(step=0, scale=1, pixels=3, swiftRGBA=[1, 2, 3, 255], rustRGBA=[0, 0, 0, 255])
        case = dict(width=320, height=96, actions=[{"advance": 5}])
        white = dict(target, host="white", pixels=2, rustRGBA=[255, 255, 255, 255])

        def replay(body, scenario, scales):
            if scenario["width"] == 16:
                return [white] if "حبا" in body or "Loom" in body else []
            return [target] if "مرحبا" in body and "font" in body else []

        (body, reduced, diff), = examples(source, case, target, replay)
        self.assertEqual(body.strip(), 'Text("حبا")')
        self.assertEqual(reduced, dict(width=16, height=96, actions=[]))
        self.assertEqual(diff, white)
        self.assertEqual(case["width"], 320)

    def test_white_host_can_reveal_black_text(self):
        blank = dict(status="equal", steps=1, nonuniformFrames=0)
        white = dict(blank, nonuniformFrames=1)
        with patch("check_random_pixels.prepare_steps", return_value=1), patch("check_random_pixels.prepare"), \
                patch("check_random_pixels.page") as page:
            def compare(frame):
                page.return_value = {"1": frame}
                return replay(None, None, 'Text("مرحبا")', dict(actions=[]), scales=(1,))

            self.assertEqual(compare(dict(blank, whiteHost=white)), [])
            with self.assertRaises(ValueError):
                compare(dict(blank, whiteHost=blank))
            found = compare(dict(white, status="different", original=blank, host="white",
                                 differences=[dict(step=0, pixels=3)]))
            self.assertEqual(found, [dict(step=0, scale=1, pixels=3, host="white")])

    def test_first_control_does_not_hide_an_independent_picture_difference(self):
        source = '''state tab = 0
VStack {
    Image("landscape")
    Segments(titles: ["A", "B"], binding: $tab).id("tabs")
}
'''
        case = dict(actions=[{"select": ["tabs", 1]}, {"advance": 5}])
        target = dict(step=0, scale=1, pixels=3, swiftRGBA=[1, 2, 3, 255], rustRGBA=[0, 0, 0, 255])

        def replay(body, scenario, scales):
            if "Segments(" in body:
                return [target]
            self.assertFalse(any("select" in a for a in scenario["actions"]))
            if "Image(" in body and {"advance": 5} in scenario["actions"]:
                return [dict(target, step=1, swiftRGBA=[9, 8, 7, 255])]
            return []

        first, second = examples(source, case, target, replay)
        self.assertEqual(first[0].strip(), "Segments()")
        self.assertEqual(second[0].strip(), 'Image("landscape")')
        self.assertEqual(second[1]["actions"], [{"advance": 5}])
        self.assertEqual(len(case["actions"]), 2)

    def test_reduction_keeps_the_same_colors_and_scale(self):
        source = '''state rows = [0, 1, 2, 3, 4]
state shown = true
VStack {
    HStack {
        Image("landscape")
        Text("東京").font(size: 12)
    }.frame(width: 50, height: 24)
        .clip()
    ScrollView {
        for i in rows key i {
            Text("Row")
        }
    }
}
'''
        actions = [{"advance": 5}, {"set": {"rows": [4, 3, 2, 1]}}, {"scroll": 5}, {"advance": 15}]
        target = dict(step=3, scale=2, pixels=2, swiftRGBA=[1, 2, 3, 255], rustRGBA=[0, 0, 0, 0])

        def replay(body, scenario):
            events = scenario["actions"]
            if "ScrollView" not in body or "Text" not in body or "for i in rows" not in body:
                return [dict(target, step=len(events), scale=1)]
            rows = json.loads(body.split("state rows = ")[1].splitlines()[0])
            if {"scroll": 5} in events and 2 in rows and any(
                    4 in e.get("set", {}).get("rows", []) for e in events):
                return [dict(target, step=len(events))]
            return [dict(target, step=len(events), swiftRGBA=[1, 2, 3, 254])]

        body, scenario, result = minimize(source, dict(actions=actions), target, replay)
        self.assertNotIn("Image", body)
        self.assertNotIn("shown", body)
        self.assertIn("state rows = [2]", body)
        self.assertEqual(scenario["actions"], [{"set": {"rows": [4]}}, {"scroll": 5}])
        self.assertEqual(result, dict(target, step=2))

    def test_reduction_can_drop_an_unrelated_earlier_edge_and_a_tap_handler(self):
        source = '''import api
state tab = 0
state receipts = 0
on received() { receipts += 1 }
VStack {
    Text("edge")
    Segments(titles: ["A", "B", "C"], binding: $tab).onTap { api.note("tab", tab) }.id("tabs")
}
'''
        colors = [[244, 244, 245, 255], [0, 0, 0, 255]]
        target = dict(step=0, scale=1, swiftRGBA=[36, 129, 204, 255], rustRGBA=[36, 129, 203, 255],
                      commonRGBA=colors)

        def replay(body, case):
            if "Segments(" not in body:
                return [dict(target, commonRGBA=colors[::-1])]
            if "edge" in body:
                return [target]
            return [dict(target, swiftRGBA=colors[0], rustRGBA=colors[1])]

        body, case, result = minimize(source, dict(actions=[], libraries={}), target, replay)
        self.assertNotIn("api", body)
        self.assertNotIn("libraries", case)
        self.assertNotIn("Text", body)
        self.assertNotIn("onTap", body)
        self.assertNotIn('"A"', body)
        self.assertIn("Segments(", body)
        self.assertEqual(result["commonRGBA"], colors)

    def test_reduction_rejects_a_failure_that_does_not_repeat(self):
        target = dict(step=0, scale=1, swiftRGBA=[1, 2, 3, 255], rustRGBA=[0, 0, 0, 0])
        with self.assertRaisesRegex(ValueError, "did not repeat"):
            minimize("Rect()", dict(actions=[]), target, lambda page, scenario: [])

    def test_opening_difference_drops_the_library_and_unused_handlers(self):
        source = '''import api
state receipts = 0
on received() { receipts += 1 }
VStack {
    Button("Next") {
        api.note("timer", 1)
    }
    HStack { Text("Next") }
    Image("landscape")
}
'''
        target = dict(step=0, scale=1, swiftRGBA=[1, 2, 3, 255], rustRGBA=[0, 0, 0, 0])

        def replay(body, scenario):
            return [target] if "Image" in body else []

        body, scenario, result = minimize(source, dict(actions=[{"advance": 5}], libraries={}), target, replay)
        self.assertEqual(body.strip(), 'Image("landscape")')
        self.assertEqual(scenario, dict(actions=[]))
        self.assertEqual(result, target)

    def test_group_by_reduced_views_and_events(self):
        page = 'Text("東京").font(size: 15).clip()'
        actions = [{"scroll": 10}]
        self.assertEqual(group_key(page, actions), group_key('Text("Loom").font(size: 21).clip()', [{"scroll": -9}]))
        self.assertNotEqual(group_key(page, actions), group_key('Image("landscape").clip()', actions))
        self.assertNotEqual(group_key(page, actions), group_key(page, [{"advance": 10}]))

    def test_seed_repeats_the_page_and_keeps_the_generated_actions(self):
        source = 'state rows = []\nVStack(spacing: 0) {\n    HStack { Text("Next") }\n}\n'
        actions = [{"scroll": i} for i in range(24)]
        combinations = Counter()
        for seed in range(1, 301):
            body, scenario = decorate(seed, source, dict(actions=actions))
            self.assertEqual((body, scenario), decorate(seed, source, dict(actions=actions)))
            self.assertIn('HStack { Text("Next") }', body)
            self.assertIn('Image("landscape")', body)
            self.assertEqual([a for a in scenario["actions"] if "scroll" in a], actions)
            self.assertEqual(len(scenario["actions"]), 32)
            combinations[scenario["theme"], scenario["direction"]] += 1
        self.assertEqual(combinations, {(theme, direction): 75 for theme in ("light", "dark")
                                        for direction in ("ltr", "rtl")})
