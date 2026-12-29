from pathlib import Path


def generated(folder):
    folder.mkdir()
    expressions = [
        "x", "x + 1", "x * -2", "x != 0", "x ?? 42", "x > 0 && x < 8",
        "x < 1 || x == 4", "x == 0 ? 2 : x * 2", "[x, x + 1]", "[value: x]",
        "count(range(x))", "map(range(x), a => a + 1)", "formatDate(x)",
    ]
    sources = []
    for initial in ["0", "-64", "65", "8192", "-1.25"]:
        for expression in expressions:
            sources.append(f"state x = {initial}\nText(str({expression}))")
    for text in ["", "a", "á", "á", "🎉", "مرحبا", "你好"]:
        for modifier in ["", ".busy(true)", ".hitThrough()", ".pixelSnap(false)", ".onTap { emit(\"open\") }"]:
            sources.append(f'Text("{text}"){modifier}')
    for source in ["Text(\"a\")", "VStack { Text(\"a\") }", "state x = 3\nText(str(x))"]:
        for length in range(len(source)):
            sources.append(source[:length])
    for action in ['by("rows", -10)', 'by("rows", 4, false)', 'reveal("row")', 'reveal("row", 2, true)',
                   'by("rows")', 'reveal()', 'reveal("row", 1, true, 2)']:
        sources.append('import scroll\nText("go").onTap { scroll.' + action + ' }')
    for image in ['<svg/>', '<svg><mask>', '<svg width="1" height="1"><rect width="1" height="1"/></svg>',
                  '<svg viewBox="0 0 4 4"><circle cx="2" cy="2" r="2" fill="currentColor"/></svg>']:
        drawing = 'Svg("""' + image + '""")'
        sources.extend([drawing, drawing + '.rasterize(true)', 'VStack { ' + drawing + '\n' + drawing + ' }'])
    for index, source in enumerate(sources):
        path = folder / f"generated-{index}.loom"
        path.write_bytes(source.encode())
        yield path.resolve()


def standalone(loom):
    for folder in ["Devkit/desktop/demo", "Devkit/desktop/fixtures", "Benchmarks/LoomLayoutBench/Scenes",
                   "Tests/Fixtures", "Sources/LoomLayoutPlans/Plans",
                   "rust/compiler/tests/fixtures"]:
        yield from sorted((loom / folder).rglob("*.loom"))
