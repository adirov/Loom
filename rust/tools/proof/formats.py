import argparse
import os
import tempfile
from pathlib import Path
from test_suite import run

DATES = (0, 1710498030, 1720000000.25, 1735689599, 4102444800)
STYLES = ("time", "date", "dateTime", "short", "medium", "long", "full", "mediumDateTime", "d;MMM", "d MMM yyyy", "EEEE, HH:mm:ss", "h:mm a")
ZONES = ("UTC", "Asia/Tokyo", "America/New_York", "Europe/London", "Asia/Kathmandu", "No/SuchZone")
NUMBERS = ("0", "7", "-1234567", "1234.5", "0.125", "2.5", "-0.04", "987654321.987")
SETTINGS = (
    dict(LOOM_LOCALE="en_US", LOOM_TIMEZONE="UTC", LOOM_CLOCK_LOCALE="en_US", TZ="UTC"),
    dict(LOOM_LOCALE="en_GB", LOOM_TIMEZONE="America/New_York", LOOM_CLOCK_LOCALE="en_US", TZ="Asia/Tokyo"),
    dict(LOOM_LOCALE="en-US", LOOM_TIMEZONE="Asia/Tokyo", LOOM_CLOCK_LOCALE="en_GB", TZ="America/New_York"),
)


def expressions():
    for n in NUMBERS:
        yield from (f"formatNumber({n})", f"formatNumber({n}, 2)", f'formatCurrency({n}, "USD")')
        yield from (f'formatCurrency({n}, "JPY")', f"formatPercent({n})", f"formatPercent({n}, 1)", f"format.number({n})")
    for n in (0, 999, 1000, 1500, 1234567, 5368709120):
        yield from (f"formatFileSize({n})", f"format.bytes({n})", f"formatCompactNumber({n})", f"formatUnits({n}, 3)")
    for n in (0, 5, 65, 3665, 90061):
        yield from (f"formatDuration({n})", f'formatDuration({n}, "full")')
    for date in DATES:
        yield from (f'formatDate({date}, "{style}")' for style in STYLES)
        yield from (f'formatDate({date}, "dateTime", "en_GB", "{zone}")' for zone in ZONES)
        yield from (f'dateParts({date}, "{zone}")' for zone in ZONES)
        yield from (f"{name}({date})" for name in ("dateParts", "relativeDate"))
        yield from (f"{name}({date})" for name in ("format.time", "format.dateTime", "time.tzOffset", "time.dateParts"))
        yield from (f"relativeDate({date}, {date + shift})" for shift in (-90000, -61, 0, 45, 7200, 40000000))
        yield from (f'{name}(["seconds": {date}], "{zone}")' for name in ("dateDayRange", "dateFormat") for zone in ZONES)
        yield from (f'formatDatePattern({date}, "yyyy-MM-dd HH:mm:ss")', f"time.dateParts({date}, true)")
    yield from ("uses12HourClock()", 'datePattern("yMMMd")', 'datePattern("jm", "en_GB")', "shortTime(13, 5)", 'shortTime(0, 0, "en_GB")')
    yield from ('formatPercent(0.256, 1, "en_GB")', 'symbolAvailable("no such symbol") ? "yes" : formatNumber(5)')
    for date in (-62016235200, -12219292801, -12219292800):
        yield from (f'dateParts({date}, "UTC")', f'formatDate({date}, "d MMMM y", "en", "UTC")')
    yield from (f"time.dayStart({day})" for day in ("2024, 3, 10", "2024, 2, 30", "2024, 11, 3", "1970, 1, 1", "4, 2, 29", "3, 2, 29", "1582, 10, 4", "1582, 10, 10", "1582, 10, 15"))


def cases(folder):
    for i, expression in enumerate(expressions()):
        page = folder / f"case{i}.loom"
        page.write_text(f'import format\nimport time\nText(str({expression})).id("shown")\n')
        page.with_suffix(".test.loom").write_text(
            'test "shown" { expect(element("shown").text == "?") }\n'
            + ("" if expression.startswith(("format.", "time.")) else f'test "computed" {{ expect(str({expression}) == "?") }}\n')
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("swift")
    parser.add_argument("rust")
    parser.add_argument("--folder", type=Path)
    opts = parser.parse_args()
    equal = total = 0
    with tempfile.TemporaryDirectory(dir=opts.folder) as tmp:
        folder = Path(tmp).resolve()
        cases(folder)
        for settings in SETTINGS:
            os.environ.update(settings)
            for page in sorted(folder.glob("case*[0-9].loom")):
                a, b = [run(binary, [page]) for binary in (opts.swift, opts.rust)]
                total += 1
                equal += a == b
                if a != b:
                    print(settings, page.read_text().splitlines()[2], a, b)
    print(f"{equal}/{total} equal format transcripts")
    raise SystemExit(equal != total)
