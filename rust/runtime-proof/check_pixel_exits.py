import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from unittest.mock import patch

from pixels import page
from replay import prepare


def check(swift, native):
    for second in ("", '<path fill="#3176cd" d="M4 4L45 22L45 46Z"/>'):
        replay_exit(swift, native, "filled paths shrink as their parent moves", '''state shown = true
on hide() { shown = false }
ZStack(alignment: .topLeading) {
    Rect().fill("#242424").frame(width: 158, height: 78)
    ZStack(alignment: .topLeading) {
        if shown {
            ZStack(alignment: .topLeading) {
                Svg("""
                    <svg width="50" height="50">
                        <path fill="#fff" d="M4 4H41Q45 4 45 12V34Q43.5 46 32 46H14Q6.3 46 6.3 38V12Q6.3 4 14 4Z"/>
                        SECOND
                    </svg>
                    """).frame(width: 50, height: 50)
            }.frame(width: 50, height: 70).margin(leading: 105).transition("|shrink@0.01/0.2/easeOut")
        }
    }.frame(width: 160, height: 70).margin(top: shown ? 22 : 0)
}.frame(width: 160, height: 80)'''.replace("SECOND", second), scales=(1, 1.25, 2))
    replay_exit(swift, native, "a group leaving on the first frame of a child scale", '''state shown = false
on show() { shown = true }
on hide() { shown = false }
ZStack {
    Rect().fill("#242424").frame(width: 120, height: 60)
    if shown {
        ZStack {
            Circle().frame(width: 44, height: 44).color("#63da6e").keyframes(scale: [0.4, 1], duration: 1, curve: "linear")
        }.frame(width: 50, height: 50).transition("|fade/0.3/linear")
    }
}.frame(width: 160, height: 80)''', [{"handle": {"name": "show", "args": []}}])
    timed_fade = '''state shown = false
on show() {
    withAnimation(0.2) { shown = true }
    after(1.5) { withAnimation(0.2) { shown = false } }
}
on hide() { shown = false }

ZStack {
    Rect().fill("#242424").frame(width: 120, height: 60)
    if shown {
        VStack {
            Spacer()
            CONTENT
        }.fillWidth().fillHeight().transition(.fade)
    }
}
'''
    expire_fade = [{"handle": {"name": "show", "args": []}}, {"advance": 1600}]
    replay_exit(swift, native, "a timer animates a fade without an explicit exit",
                timed_fade.replace("CONTENT", 'Rect().fill("#336699").frame(width: 50, height: 24)'), expire_fade)
    replay_exit(swift, native, "a timed panel keeps the text that entered with it",
                timed_fade.replace("CONTENT", 'Text("Saved").padding(6).background("#336699").cornerRadius(8)'), expire_fade)
    replay_exit(swift, native, "successive groups", '''state phase = 0
on change() { phase = 1 }
on hide() { phase = 2 }
ZStack {
 Rect().fill("#ffffff").frame(width:156,height:76)
 ZStack {
  for i in (phase == 0 ? [1,2] : phase == 1 ? [3] : []) key i {
   ZStack {
    Rect().fill(i == 2 ? "#2255ff" : "#dd3344").frame(width:40,height:36)
   }.transition("|fade/0.2")
  }
 }
}''', [{"handle": {"name": "change", "args": []}}])
    replay_exit(swift, native, "unseen lazy rows in successive exits", '''state phase = 0
on change() { phase = 1 }
on hide() { phase = 2 }
component Row(i) {
    if i == 5 || i == 8 {
        HStack { Spacer() }.frame(height: 0).fillWidth()
    } else {
        ZStack { Rect().fill(i <= 4 ? "#3377ee" : "#dd3355").frame(width: 148, height: 16) }.transition("|fade/0.2")
    }
}
ZStack {
    Rect().fill("#ffffff").frame(width: 156, height: 76)
    ScrollView {
        List(spacing: 0) {
            for i in (phase == 1 ? [5, 6] : []) key i { Row(i: i) }
            for i in (phase == 0 ? [1] : phase == 1 ? [7] : []) key i { Row(i: i) }
            for i in (phase == 0 ? [2, 3, 4] : phase == 1 ? [8, 9] : []) key i { Row(i: i) }
        }
    }.fillHeight()
}.fillWidth().fillHeight()''', [{"handle": {"name": "change", "args": []}}])
    replay_exit(swift, native, "explicit exit", group("", '.transition("fade/0.2/linear|fade/0.2/linear")'))
    replay_exit(swift, native, "a rounded clip that shrinks away at a fractional scale", '''state visible = true
on hide() { visible = false }

ZStack {
    Rect().fill("#6c4591").frame(width: 120, height: 90)
    if visible {
        ZStack { Rect().fill("#ffffff").frame(width: 50, height: 50) }
            .frame(width: 50, height: 50).cornerRadius(25).clip().transition("|shrink@0.01/0.2/easeOut")
    }
}''', scales=(1, 1.25, 2))
    replay_exit(swift, native, "a multiply fill fades against its backdrop", '''state visible = true
on hide() { visible = false }

ZStack {
    Rect().fill("#3388ff").frame(width: 120, height: 60)
    if visible {
        Rect().fill("#ff8800").frame(width: 40, height: 24).blend("multiply").transition("|fade/0.2/linear")
    }
}.frame(width: 160, height: 80)''')
    replay_exit(swift, native, "only the departing view's own blend reads the backdrop", stack('''
    Rect().fill("#3388ff").frame(width: 140, height: 60)
    HStack(spacing: 4) {
        if visible {
            ZStack {
                Rect().fill("#ff8800").frame(width: 40, height: 24)
            }.blend("screen").opacity(0.5).transition("|fade/0.2/linear")
        }
        if visible {
            ZStack {
                Rect().fill("#ff8800").frame(width: 40, height: 24).blend("screen")
            }.transition("|fade/0.2/linear")
        }
    }
'''))
    replay_exit(swift, native, "timed exit", group("meta structuralAnimation = 0.2", ""))
    replay_exit(swift, native, "resize before the parent first appears", '''state phase = 0
on show() { withAnimation(0.25) { phase += 1 } }
on hide() { withAnimation(0.25) { phase = 3 } }

ZStack {
    Rect().fill("#242424").frame(width: 120, height: 60)
    if phase > 0 {
        ZStack {
            if phase > 1 {
                Rect().fill("#cc6633").frame(width: phase == 2 ? 10 : 30, height: 20)
            }
        }.frame(width: 80, height: 50).transition(.fade)
    }
}
''', [{"handle": {"name": "show", "args": []}}] * 2)
    replay_exit(swift, native, "timer between two frames", '''state visible = false
on show() {
    after(0.5) { visible = true }
    after(5.5) { visible = false }
}
on hide() { visible = false }

ZStack {
    Rect().fill("#242424").frame(width: 120, height: 60)
    if visible {
        Rect().fill("#336699").frame(width: 50, height: 30).transition("softGrow@0.01/0.4|fade/0.2")
    }
}
''', [{"handle": {"name": "show", "args": []}}, {"advance": 500}, {"advance": 5000}])
    replay_exit(swift, native, "resizing backdrop", '''state narrow = false
state shown = true
on resize() { narrow = true }
on hide() { shown = false }

ZStack(alignment: .topLeading) {
    Rect().fill("#975dee").frame(width: 150, height: 74)
    if shown {
        ZStack { Spacer() }.frame(width: narrow ? 64 : 130, height: 44)
            .backdrop(material: "ultraDark").cornerRadius(10).margin(leading: 10, top: 12)
            .animation(duration: 0.2, curve: "easeOut").transition("|fade/0.2")
    }
}
''', [{"handle": {"name": "resize", "args": []}}])
    replay_exit(swift, native, "a hosted slot in a departing group", '''state open = true
on hide() { open = false }
ZStack {
    Rect().fill("#194673").frame(width: 140, height: 68)
    if open {
        ZStack {
            Rect().fill("#ffffff").frame(width: 110, height: 52)
            ZStack {
                Media("emptySlot").frame(width: 64, height: 34).transition("springGrow@0.1|fade")
            }.frame(width: 88, height: 42)
        }.transition("|fade/0.2")
    }
}''', slots=("emptySlot",))
    replay_exit(swift, native, "departing glass members do not replay their shared panel", '''state joined = true
on hide() { joined = false }
ZStack(alignment: .topLeading) {
    Rect().fill("#194673").frame(width: 154, height: 78)
    ZStack(alignment: .topLeading) {
        for i in (joined ? [1, 2] : []) key i {
            ZStack {}.frame(width: 55, height: 28)
                .glass(radius: 14, tint: [1, 1, 1, 0.4], appearance: "", shadow: true, border: true, interactive: true, fadesOut: true)
                .margin(leading: 12 + (i - 1) * 60, top: 20)
                .animation(duration: 0.2, curve: "easeOut").transition("|fade/0.2")
        }
    }.frame(width: 154, height: 78).glassGroup(spacing: 5)
    if !joined {
        ZStack {}.frame(width: 55, height: 28).glass(radius: 14, shadow: true, border: true, interactive: true).margin(leading: 12, top: 20)
    }
}''')
    timed_panel = '''state visible = false
on show() {
    visible = true
    after(5) { visible = false }
}
on hide() { visible = false }
ZStack {
    Rect().fill("#194673").frame(width: 140, height: 68)
    if visible {
        ZStack {
            Rect().fill("#ffffff").frame(width: 110, height: 52)
            Media("emptySlot").frame(width: 32, height: 32)
        }.transition("springGrow@0.1/0.2|fade/0.2")
    }
}'''
    expire = [{"handle": {"name": "show", "args": []}}, {"advance": 5000}, {"advance": 50}]
    matched_panel = timed_panel.replace("height: 68)", 'height: 68).matchedGeometry("back")')
    replay_exit(swift, native, "a timed panel in a matching document awaits its slot", matched_panel, expire, slots=("emptySlot",))
    replay_exit(swift, native, "a timer removes an unsupported slot in a panel", timed_panel, expire, slots=("emptySlot",))
    reveal_panel = [{"handle": {"name": "show", "args": []}}, {"advance": 50}, {"advance": 150}, {"advance": 300}]
    for name, panel in (("normal", timed_panel), ("matching", matched_panel)):
        shared = panel.replace("if visible {", 'Media("emptySlot").frame(width: 8, height: 8)\n    if visible {')
        replay_exit(swift, native, f"a visible slot shares a name with one entering a {name} panel", shared, reveal_panel, slots=("emptySlot",))
    with patch.dict("os.environ", LOOM_PROOF_BENCH_PICTURES="1"):
        replay_exit(swift, native, "timer removes a panel before the next media frame",
                    timed_panel.replace("emptySlot", "sticker:3"), expire)
        replay_exit(swift, native, "a match outside the panel does not suppress its timed exit",
                    matched_panel.replace("emptySlot", "sticker:3"), expire)
        replay_exit(swift, native, "sticker in a leaving panel", '''state shown = true
on hide() { shown = false }

ZStack {
    Rect().fill("#294662").frame(width: 140, height: 68)
    if shown {
        ZStack {
            Media("sticker:3").frame(width: 48, height: 48)
        }.frame(width: 72, height: 56).background("#ffffff").transition("|fade/0.25")
    }
}
''')
    outers = (("", ""), (" in an outer view with an opacity", ".opacity(0.6)"), (" in an outer view with a blend", '.blend("multiply")'))
    inners = (("plain", ""), ("with a blend", '.blend("multiply")'), ("with an opacity", ".opacity(0.6)"))
    for (outer, hold), (name, look) in ((o, i) for o in outers for i in inners):
        replay_exit(swift, native, f"a view that leaves inside a view that leaves later: {name}{outer}", '''state step = 0
on hide() { step = step + 1 }

ZStack {
    Rect().fill("#242424").frame(width: 120, height: 60)
    if step < 2 {
        ZStack {
            Rect().fill("#cc6633").frame(width: 70, height: 40)
            if step < 1 { Rect().fill("#99ddff").frame(width: 40, height: 24)LOOK.transition("|fade/0.4") }
        }.frame(width: 80, height: 50)HOLD.transition("|fade/0.4")
    }
}.frame(width: 160, height: 80)'''.replace("LOOK", look).replace("HOLD", hold), [{"handle": {"name": "hide", "args": []}}, {"advance": 100}], scales=(1, 1.25, 2))
    replay_exit(swift, native, "first push", '''state visible = true
state direction = ""
on hide() {
    direction = "pushFromLeft"
    visible = false
}

ZStack {
    Rect().fill("#242424").frame(width: 120, height: 60)
    ZStack {
        if visible {
            Rect().fill("#cc6633").frame(width: 50, height: 24)
        } else {
            Rect().fill("#003399").frame(width: 20, height: 10)
        }
    }.frame(width: 90, height: 40).contentTransition(direction).clip()
}.frame(width: 160, height: 80)
''')
    replay_exit(swift, native, "clipped gradient swap", '''state visible = true
on hide() { visible = false }

ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        if visible {
            ZStack(alignment: .topLeading) {
                Rect().fill("#ffffff").frame(width: 160, height: 80)
                Rect().frame(width: 160, height: 24).gradient(colors: ["#ffffff00", "#ffffffff"], angle: 90).offset(y: 56)
            }.frame(width: 160, height: 80)
        } else {
            Rect().fill("#0000ff").frame(width: 160, height: 80)
        }
    }.frame(width: 160, height: 80).contentTransition("fade").clip()
    Rect().fill("#111111").frame(width: 8, height: 8)
}.frame(width: 160, height: 80)
''')
    old = 'ZStack { Rect().fill("#cc6633").frame(width: 60, height: 40) }.transition("fade/0.2|fade/0.2")'
    new = 'ZStack { Rect().fill("#003399").frame(width: 30, height: 60) }'
    replay_exit(swift, native, "a new view after the one that leaves", stack(f"if visible {{ {old} }}\nif !visible {{ {new} }}"))
    replay_exit(swift, native, "a new view before the one that leaves", stack(f"if !visible {{ {new} }}\nif visible {{ {old} }}"))
    replay_exit(swift, native, "a new view in place of the one that leaves", stack(f"if visible {{ {old} }} else {{ {new} }}"))
    replay_exit(swift, native, "a new view inside of a later branch", stack(f"if visible {{ {old} }}\nif true {{ if !visible {{ {new} }} }}"))
    replay_exit(swift, native, "a new view in a branch that loses another", stack(f"if visible {{ {old} }}\nif visible {{ Rect().frame(width: 1, height: 1) }} else {{ {new} }}"))
    replay_exit(swift, native, "a view that is no longer hidden", stack(f"if visible {{ {old} }}\n{new}.hidden(visible)"))
    replay_exit(swift, native, "a new view that lies lower", stack(f"if visible {{ {old} }}\nif !visible {{ {new}.zIndex(-1) }}"))
    replay_exit(swift, native, "a new view that lies higher", stack(f"if !visible {{ {new}.zIndex(1) }}\nif visible {{ {old} }}"))
    replay_exit(swift, native, "a view that leaves with its branch", stack(f"if visible {{ if true {{ {old} }} }}\nif !visible {{ {new} }}"))
    replay_exit(swift, native, "a new view outside of its stack", stack(f"VStack {{ if visible {{ {old} }} }}\nif !visible {{ {new} }}"))
    replay_exit(swift, native, "a new view before its stack", stack(f"if !visible {{ {new} }}\nVStack {{ if visible {{ {old} }} }}"))
    replay_exit(swift, native, "a view that leaves higher", stack(f"if visible {{ {old}.zIndex(2) }}\nif !visible {{ {new}.zIndex(1) }}"))
    replay_exit(swift, native, "a view that leaves a lifted group", stack(f"Group {{ if visible {{ {old} }} }}.zIndex(3)\nif !visible {{ {new}.zIndex(1) }}"))
    replay_exit(swift, native, "a new view between two", stack(f"if visible {{ {old} }}\nif !visible {{ {new} }}\nRect().fill(\"#33cc66\").frame(width: 80, height: 10)"))
    faded = new + '.transition("fade/0.2|fade/0.2")'
    replay_exit(swift, native, "a new view that fades in", stack(f"if visible {{ {old} }}\nif !visible {{ {faded} }}"))
    replay_exit(swift, native, "a new view that fades in before", stack(f"if !visible {{ {faded} }}\nif visible {{ {old} }}"))
    green = 'ZStack { Rect().fill("#33cc66").frame(width: 50, height: 50) }'
    for name, second, header in (
        ("fades in", f"if step == 1 {{ {green}.transition(\"fade/0.2|fade/0.2\") }}", ""),
        ("is new", f"if step == 1 {{ {green}.transition(\"|fade/0.2\") }}", ""),
        ("goes at once", f"if step == 1 {{ {green}.transition(\"fade/0.2|none\") }}", ""),
        ("was there", f"if step < 2 {{ {green}.transition(\"|fade/0.2\") }}", ""),
        ("was there in a group", f"if step < 2 {{ Group {{ {green} }}.transition(\"|fade/0.2\") }}", ""),
        ("has its own fade", f"if step < 2 {{ {green}.transition(\"fade\").animation(duration: 0.2, curve: \"linear\") }}", ""),
        ("has no transition", f"if step < 2 {{ {green} }}", ""),
        ("leaves with the page", f"if step < 2 {{ {green} }}", "meta structuralAnimation = 0.2\n"),
    ):
        replay_exit(swift, native, f"two that leave, the second {name}", header + "state step = 0\non hide() { if step < 2 { step = step + 1 } }\n\nZStack {\n"
                    + 'if step == 0 { ZStack { Rect().fill("#cc6633").frame(width: 60, height: 40) }.transition("|fade/0.2") }\n'
                    + second + '\nif step == 2 { Rect().fill("#003399").frame(width: 30, height: 60) }\n'
                    + '}.frame(width: 160, height: 80).background("#242424")\n', first=[{"handle": {"name": "hide", "args": []}}])
    replay_exit(swift, native, "a new view before another in a later stack", stack(f"if visible {{ {old} }}\nVStack {{ if !visible {{ {new} }}\nRect().fill(\"#33cc66\").frame(width: 80, height: 10) }}"))
    matched = '.matchedGeometry("mark")'
    replay_exit(swift, native, "a new view that takes the place", stack(f"if visible {{ {old}{matched} }}\nif !visible {{ {new}{matched} }}"))
    moved = matched + '.animation(duration: 0.2, curve: "linear")'
    replay_exit(swift, native, "a new view that moves to the place", stack(f"if visible {{ {old}{moved} }}\nif !visible {{ {new}{moved} }}"))
    hint = 'Rect().fill("#33cc66").frame(width: 80, height: 10)'
    row = '.transition("|fade/0.2")'
    replay_exit(swift, native, "a row before one that gains a view", stack(f"for i in range(visible ? 0 : 1, 3) key i {{ VStack {{ if !visible && i == 1 {{ {new} }}\n{hint} }}{row} }}"))
    replay_exit(swift, native, "a row before one that swaps its view", stack(f"for i in range(visible ? 0 : 1, 3) key i {{ VStack {{ if visible || i != 1 {{ {hint} }} else {{ {new} }} }}{row} }}"))
    replay_exit(swift, native, "a row after one that gains a view", stack(f"for i in range(0, visible ? 3 : 2) key i {{ VStack {{ if !visible && i == 1 {{ {new} }}\n{hint} }}{row} }}"))
    replay_exit(swift, native, "a new row in place of the last", stack(f"for i in range(visible ? 0 : 1, visible ? 1 : 2) key i {{ ZStack {{ if i == 0 {{ {hint} }} else {{ {new} }} }}{row} }}"))
    colored = 'ZStack { Rect().fill(i == 3 ? "#003399" : i == 1 ? "#cc6633" : "#33cc66").frame(width: 20 + i * 12, height: 60 - i * 12) }' + row
    replay_exit(swift, native, "a row whose neighbours change places", stack(f"for i in (visible ? [0, 1, 2, 3] : [3, 0, 2]) key i {{ {colored} }}"))
    replay_exit(swift, native, "a row before one that swaps its view and moves back", stack(f"for i in (visible ? [0, 1, 2] : [2, 1]) key i {{ VStack {{ if visible || i != 1 {{ {hint} }} else {{ {new} }} }}{row} }}"))
    replay_exit(swift, native, "a view before a lifted group", stack(f"if visible {{ {old} }}\nGroup {{ VStack {{ {hint} }}.zIndex(2)\nVStack {{ if !visible {{ {new} }}\n{hint} }}.zIndex(1) }}.zIndex(3)"))
    replay_exit(swift, native, "a view inside of a card with a border", stack(f"VStack {{ if visible {{ {old} }} }}.frame(width: 90, height: 44).background(\"#003399\").border(\"#33cc66\", width: 4)"))
    sides = '.frame(width: 60, height: 40).background("#111111").border("#003399", top: 4, bottom: 4)'
    replay_exit(swift, native, "a view inside of a border with two sides", stack(f"ZStack {{ Rect().fill(\"#33cc66\").frame(width: 9, height: 9)\nif visible {{ {old} }} }}{sides}"))
    replay_exit(swift, native, "a view alone on a card with two sides", stack(f"ZStack {{ if visible {{ {old} }} }}{sides}"))
    steps = "state step = 0\non hide() { if step < 2 { step = step + 1 } }\n\nZStack {\n%s\n}.frame(width: 160, height: 80).background(\"#242424\")\n"
    twice = [{"handle": {"name": "hide", "args": []}}, {"advance": 50}]
    replay_exit(swift, native, "a view of the row before a row that leaves", steps % ("for i in (step < 2 ? [0, 1, 2, 3] : [0, 2, 3]) key i { VStack { "
                + f"if step == 2 && i == 2 {{ {new} }}\n{hint}\nif step == 0 && i == 0 {{ {old} }} }}{row} }}"), first=twice)
    replay_exit(swift, native, "a view alone in its stack", steps % f"VStack {{ if step == 0 {{ {old} }} }}\nif step == 2 {{ {new} }}", first=twice)
    replay_exit(swift, native, "the only view of a see-through stack", stack(f"VStack {{ if visible {{ {old} }} }}.opacity(visible ? 1 : 0.5)\n{hint}"))
    replay_exit(swift, native, "a see-through stack that keeps another view", stack(f"VStack {{ if visible {{ {old} }}\n{hint} }}.opacity(visible ? 1 : 0.5)"))
    replay_exit(swift, native, "a row whose neighbours change places later", "state step = 0\non hide() { if step < 2 { step = step + 1 } }\n\nZStack {\n"
                + f"for i in (step == 0 ? [0, 1, 2, 3] : step == 1 ? [0, 2, 3] : [3, 0, 2]) key i {{ {colored} }}\n"
                + '}.frame(width: 160, height: 80).background("#242424")\n', first=[{"handle": {"name": "hide", "args": []}}])
    replay_exit(swift, native, "a row before one that gains a view later", "state step = 0\non hide() { if step < 2 { step = step + 1 } }\n\nZStack {\n"
                + f"for i in range(step > 0 ? 1 : 0, 3) key i {{ VStack {{ if step == 2 && i == 1 {{ {new} }}\n{hint} }}{row} }}\n"
                + '}.frame(width: 160, height: 80).background("#242424")\n', first=[{"handle": {"name": "hide", "args": []}}])
    replay_exit(swift, native, "a new view after two that leave from two stacks",
                stack(f"VStack {{ if visible {{ {old} }} }}\nVStack {{ if visible {{ {green}{row} }} }}\nif !visible {{ {new} }}"))
    replay_exit(swift, native, "a new view between two that leave from two stacks",
                stack(f"VStack {{ if visible {{ {old} }} }}\nif !visible {{ {new} }}\nVStack {{ if visible {{ {green}{row} }} }}"))
    replay_exit(swift, native, "a new branch in place of the one that leaves", stack(f"if visible {{ {old} }} else if true {{ {new} }}"))
    replay_exit(swift, native, "below: a tip that leaves with the one above it", "state step = 0\non hide() { step = step + 1 }\n\nZStack {\n"
                'Rect().fill("#33cc66").frame(width: 100, height: 5)\n'
                'for i in (step < 2 ? [step] : []) key i { Rect().fill(i == 0 ? "#cc6633" : "#003399").frame(width: 60 - i * 20, height: 30 + i * 30).transition("fade/0.3|fade/0.3+below").id("tip_\\(i)") }\n'
                '}.frame(width: 160, height: 80).background("#242424")\n', first=[{"handle": {"name": "hide", "args": []}}, {"advance": 100}])
    replay_exit(swift, native, "below: tips that leave one after another", "state step = 0\non hide() { step = step + 1 }\n\nZStack {\n"
                'for i in (step == 0 ? [1, 2, 3, 4] : step == 1 ? [1, 2, 3] : step == 2 ? [1, 2] : [1]) key i { Rect().fill(i % 2 == 0 ? "#cc6633" : "#003399").frame(width: 30 + i * 20, height: 70 - i * 10).transition(i == 3 ? "|fade/0.6" : "|fade/0.6+below").id("tip_\\(i)") }\n'
                '}.frame(width: 160, height: 80).background("#242424")\n', first=[{"handle": {"name": "hide", "args": []}}, {"advance": 100}, {"handle": {"name": "hide", "args": []}}, {"advance": 100}])
    for name, body in (
        ("another tip takes its place", "for i in [visible ? 1 : 2] key i { TIP(i) }"),
        ("the tip stands before it", "TIP(2).offset(x: 12)\nHINT\nif visible { TIP(1) }"),
        ("no other tip", "HINT\nif visible { TIP(1) }\nHINT.offset(x: 14)"),
        ("three tips", "for i in (visible ? [1, 2] : [3]) key i { TIP(i).offset(x: i * 9) }"),
        ("a tip in a lifted group", "TIP(2).offset(x: 12)\nGroup { if visible { TIP(1) } }.zIndex(1)\nHINT"),
        ("a tip and a higher view", 'if visible { TIP(1) }\nif visible { Rect().fill("#33cc66").frame(width: 30, height: 40).transition("|fade/0.3").zIndex(1) }\nTIP(2).offset(x: 12).zIndex(2)'),
        ("a higher tip", "TIP(2).offset(x: 12).zIndex(1)\nHINT\nif visible { TIP(1) }\nHINT.offset(x: 14)"),
    ):
        tip = 'Rect().fill("#cc6633").frame(width: 50, height: 24)'
        for i in ("i", "1", "2"):
            body = body.replace(f"TIP({i})", tip.replace('"#cc6633"', f'{i} == 1 ? "#cc6633" : "#003399"') + f'.transition("fade/0.3|fade/0.3+below").id("tip_\\({i})")')
        replay_exit(swift, native, f"below: {name}", stack(body.replace("HINT", hint)))
    card = 'VStack(spacing: 2) { Text("Card").font(size: 15).color("#ffffff") Rect().fill("#33cc66").frame(width: 30, height: 8) }.frame(width: 70, height: 50).background("#003399")'
    shade = '.shadow(radius: 6, x: 2, y: 3, color: "#ffffff")'
    for name, view, leaves in (
        ("a box", old.split(".transition")[0] + shade, "shrink"),
        ("a card", card + shade, "shrink@0.5"),
        ("a card that grows", card + shade, "shrink@1.3"),
        ("a part of a card", f"ZStack {{ {card}{shade} }}.frame(width: 90, height: 70).background(\"#cc6633\")", "shrink@0.5"),
    ):
        replay_exit(swift, native, f"shadow: {name}", stack(f'if visible {{ {view}.transition("|{leaves}").animation(0.3) }}\n{hint}.offset(y: 37)'))
    thinking = 'Text("Thinking about it").font(size: 15).color("#ffffff").mask("shimmer")'
    for name, body in (
        ("a text fades", f'if visible {{ {thinking}.transition("|fade/0.4") }}'),
        ("a text slides away", f'if visible {{ {thinking}.transition("|slideLeft/0.4") }}'),
        ("a text shrinks", f'if visible {{ {thinking}.transition("|shrink").animation(0.4) }}'),
        ("a part of a view", f'if visible {{ VStack {{ {hint}\n{thinking}\n{hint} }}.transition("|fade/0.4") }}'),
        ("two texts", f'if visible {{ VStack {{ {thinking}\n{hint}\n{thinking} }}.transition("|fade/0.4") }}'),
        ("a see-through text", f'if visible {{ {thinking.replace(".mask", ".opacity(0.6).mask")}.transition("|fade/0.4") }}'),
        ("a text in a round clip", f'ZStack {{ if visible {{ {thinking}.transition("|fade/0.4") }} }}.frame(width: 110, height: 30).background("#003399").cornerRadius(12).clip()'),
        ("a text gives way to another", f'if visible {{ {thinking}.transition("|fade/0.4") }} else {{ Text("Here it is").font(size: 15).color("#ffffff").transition("fade/0.4") }}'),
    ):
        replay_exit(swift, native, f"shimmer: {name}", stack(f"{body}\n{hint}.offset(y: 37)"))
    box = 'Rect().fill("#cc6633").frame(width: 30, height: 20)'
    card = f'VStack(spacing: 0) {{ Text("Ab12").font(size: 15).color("#ffffff") {box} }}'
    wide = f'ZStack {{ {box.replace("30", "150")} }}.frame(width: 110, height: 60).clip()'
    for name, body, leaves in (
        ("a box slides away", box, "slideLeft/0.4"),
        ("a card slides away", card, "slideRight/0.4"),
        ("a card springs", card, "springShrink"),
        ("a card with a shadow", card + '.background("#33cc66").shadow(radius: 5, y: 2, color: "#ffffff")', "slideLeft/0.4"),
        ("a card in a round clip of its own", f'ZStack {{ {card} }}.frame(width: 34, height: 30).background("#33cc66").cornerRadius(6).clip()', "shrink"),
        ("a clip as large as the round card", wide, "slideLeft/0.4"),
        ("a text with a shimmer", card.replace("Rect()", 'Text("Cd").font(size: 9).color("#ffffff").mask("shimmer") Rect()'), "slideLeft/0.4"),
        ("a box with a shimmer", 'Rect().fill("#cc6633").frame(width: 60, height: 20).mask("shimmer")', "slideLeft/0.4"),
        ("a box in a clip larger than the round card", 'ZStack { Rect().fill("#cc6633").frame(width: 130, height: 60) }.frame(width: 130, height: 60).clip()', "slideLeft/0.4"),
        ("a box that fills a round clip of its own", 'ZStack { Rect().fill("#cc6633").frame(width: 34, height: 30) }.frame(width: 34, height: 30).cornerRadius(10).clip()', "shrink"),
    ):
        round_card = f'ZStack {{ if visible {{ {body}.transition("|{leaves}").animation(0.4) }} }}.frame(width: 110, height: 60).background("#003399").cornerRadius(20).clip()'
        replay_exit(swift, native, f"round corner: {name}", stack(f"{round_card}\n{hint}.offset(y: 37)"))
    glass = lambda width, tint="": f'ZStack {{}}.frame(width: {width}, height: 36).glass(radius: 18{tint})'
    pair = f"HStack(spacing: 6) {{ {glass(44)} {glass(44)} }}.glassGroup(spacing: 24)"
    for name, body, leaves in (
        ("a pair fades", pair, "fade/0.4"),
        ("a pair shrinks", pair, "shrink"),
        ("a pair with a tint slides away", pair.replace("18)", '18, tint: "#33cc66", tintAlpha: 0.7)', 1), "slideLeft/0.4"),
        ("a pair in a round card", f'ZStack {{ {pair.replace("44", "62")} }}.frame(width: 130, height: 36).background("#336699").cornerRadius(18).clip()', "fade/0.4"),
        ("a pair with a label that fades sooner", pair.replace(") ZStack", f') if visible {{ {hint}.transition("|fade/0.15") }} ZStack'), "fade/0.4"),
    ):
        text = 'Text("Background 0123").font(size: 18).color("#ff8800")'
        replay_exit(swift, native, f"joined glass: {name}", stack(f'{text}\nif visible {{ {body}.transition("|{leaves}").animation(0.4) }}\n{hint}.offset(y: 37)'))
    box = 'Rect().fill("#cc6633").frame(width: 40, height: 24)'
    down = ".offset(y: step > 0 ? 14 : 0).animation(0.5)"
    dims = ".opacity(step > 0 ? 0.2 : 1).animation(0.5)"
    for name, body in (
        ("a view by an offset", f'{box}{down}'),
        ("a part by an offset", f'VStack(spacing: 2) {{ {box}{down}\n{hint} }}'),
        ("a text by an offset", f'VStack(spacing: 2) {{ Text("Ab12").font(size: 15).color("#ffffff"){down}\n{hint} }}'),
        ("a part by an offset with a spring", f'VStack(spacing: 2) {{ {box}.offset(x: step > 0 ? 9 : -5, y: step > 0 ? 14 : 0).animation(spring: 0.5)\n{hint} }}'),
        ("a round corner", f'{box}.cornerRadius(step > 0 ? 12 : 0).animation(0.5)'),
        ("a view by a scale", f'{box}.scale(step > 0 ? 0.6 : 1).animation(0.5)'),
        ("a part by a scale", f'VStack(spacing: 2) {{ {box}.anchor(.topLeading).scale(step > 0 ? 0.6 : 1).animation(0.5)\n{hint} }}'),
        ("a text by a scale", f'VStack(spacing: 2) {{ Text("Ab12").font(size: 15).color("#ffffff").scale(step > 0 ? 0.6 : 1).animation(0.5)\n{hint} }}'),
        ("a part by a turn", f'VStack(spacing: 2) {{ {box}.rotation(step > 0 ? 40 : 0).animation(0.5)\n{hint} }}'),
        ("a round part turning five degrees", f'VStack(spacing: 2) {{ {box}.cornerRadius(8).rotation(step > 0 ? 5 : 0).animation(0.5)\n{hint} }}'),
        ("a round part turning around its top left", f'VStack(spacing: 2) {{ {box}.cornerRadius(3.5).anchor(.topLeading).rotation(step > 0 ? -50.5 : 0).animation(0.5)\n{hint} }}'),
        ("a part by a scale on two axes", f'VStack(spacing: 2) {{ {box}.scale(x: step > 0 ? 0.5 : 1.2, y: step > 0 ? 1.3 : 0.8).animation(0.5)\n{hint} }}'),
        ("a moving shadow", f'VStack(spacing: 2) {{ {box}.shadow(radius: 3, x: step > 0 ? 14 : -4, y: 3, color: "#ffffff").animation(0.5)\n{hint} }}'),
        ("a round box with a moving shadow", f'VStack(spacing: 2) {{ {box}.cornerRadius(7).shadow(radius: 4, x: step > 0 ? -10 : 4, y: step > 0 ? 9 : -4, color: "#ffffff").animation(0.5)\n{hint} }}'),
        ("a border by its width", f'VStack(spacing: 2) {{ {box}.border("#ffffff", step > 0 ? 8 : 1).animation(0.5)\n{hint} }}'),
        ("a round border by its color", f'VStack(spacing: 2) {{ {box}.cornerRadius(9).border(step > 0 ? "#ffffff" : "#3366cc", 3).animation(0.5)\n{hint} }}'),
        ("a part by its blur", f'VStack(spacing: 2) {{ {box}.blur(step > 0 ? 5 : 1).animation(0.5)\n{hint} }}'),
        ("a round card by its blur", f'VStack(spacing: 2) {{ ZStack {{ {box} }}.frame(width: 70, height: 40).background("#336699").cornerRadius(12).clip().blur(step > 0 ? 6 : 1).animation(0.5)\n{hint} }}'),
        ("a part of a round card by its place", f'ZStack {{ {box}.offset(x: step > 0 ? 30 : 0, y: step > 0 ? 10 : 0).animation(0.5) }}.frame(width: 90, height: 40).background("#336699").cornerRadius(14).clip()'),
        ("a blurred part by its place", f'HStack(spacing: 6) {{ Rect().fill("#cc6633").frame(width: 44, height: 36).blur(4).offset(x: step > 0 ? 24 : 0, y: step > 0 ? 10 : 0).animation(0.5) {hint.replace("80", "20")} }}'),
        ("a blurred part of a round card by its place", f'ZStack {{ Rect().fill("#cc6633").frame(width: 44, height: 36).blur(4).offset(x: step > 0 ? 24 : 0, y: step > 0 ? 10 : 0).animation(0.5) }}.frame(width: 60, height: 42).background("#336699").cornerRadius(16).clip()'),
        ("a part of a round card by its size", f'ZStack(alignment: .topLeading) {{ Rect().fill("#cc6633").frame(width: step > 0 ? 86 : 30, height: 24).animation(0.5) }}.frame(width: 90, height: 40).background("#336699").cornerRadius(14).clip()'),
        ("a part by its opacity", f'VStack(spacing: 2) {{ {box}{dims}\n{hint} }}'),
        ("a part of a round card by its opacity", f'ZStack {{ {box}{dims} }}.frame(width: 90, height: 40).background("#336699").cornerRadius(14).clip()'),
    ):
        replay_exit(swift, native, f"goes on: {name}", "state step = 0\non hide() { step = step + 1 }\n\nZStack {\n"
                    f'if step < 2 {{ {body}.transition("|fade/0.4").animation(0.4) }}\n{hint}.offset(y: 37)\n'
                    '}.frame(width: 160, height: 80).background("#242424")\n', first=[{"handle": {"name": "hide", "args": []}}, {"advance": 100}])
    loop = 'duration: 1, repeat: true, curve: "linear")'
    arc = 'Path("M12 2A10 10 0 0 1 22 12").contentMode("original").border("#ffffff", 3).frame(width: 24, height: 24)'
    pair = f'ZStack {{ {box} {hint.replace("80", "20")} }}.frame(width: 60, height: 34).background("#336699")'
    spot = 'Circle().fill("#ffffff").frame(width: 20, height: 20)'
    masked = lambda part: f'Rect().fill("#cc6633").frame(width: 60, height: 34).mask {{ {part} }}'
    parts = (
        ("x", f"{box}.keyframes(x: [-30, 30], {loop}"),
        ("y", f"{box}.keyframes(y: [-10, 10], {loop}"),
        ("the scale of a group", f"{pair}.keyframes(scale: [0.5, 1.2], {loop}"),
        ("scaleX", f"{box}.keyframes(scaleX: [0.3, 1], {loop}"),
        ("scaleY", f"{box}.keyframes(scaleY: [0.3, 1], {loop}"),
        ("the rotation of an arc", f"{arc}.keyframes(rotation: [0, 360], {loop}"),
        ("the rotation of a round box", f"{box}.cornerRadius(8).keyframes(rotation: [0, 360], {loop}"),
        ("x in a rotation", f"ZStack {{ {box}.keyframes(x: [-20, 20], {loop} }}.frame(width: 60, height: 24).background(\"#336699\").keyframes(rotation: [0, 360], {loop}"),
        ("the width", f"{box}.anchor(.trailing).keyframes(width: [10, 60], {loop}"),
        ("the height", f"{box}.keyframes(height: [6, 30], {loop}"),
        ("the corner radius", f"{box}.keyframes(cornerRadius: [0, 12], {loop}"),
        ("the end of a stroke", f'{arc.replace("0 0 1 22 12", "0 1 1 11 2")}.keyframes(strokeEnd: [0, 1], {loop}'),
        ("the dashes of a line", f'Path("M2 12H60").contentMode("original").border("#ffffff", 3).dash([6, 4]).frame(width: 62, height: 24).keyframes(lineDashPhase: [0, -20], {loop}'),
        ("the opacity of a shadow", f'{box}.shadow(radius: 5, y: 3, color: "#ff0000").keyframes(shadowOpacity: [0.1, 1], {loop}'),
        ("x after a delay", f"{box}.keyframes(x: [0, 60], delay: 0.45, {loop}"),
        ("x that ends", f'{box}.offset(x: 20).keyframes(x: [-30, 30], duration: 0.5, curve: "linear")'),
        ("the rotation of late copies", f"ZStack {{ {arc} }}.frame(width: 24, height: 24).replicate(count: 4, rotation: 40, delay: 0.1).keyframes(rotation: [0, 360], {loop}"),
        ("x in a mask", masked(f"{spot}.keyframes(x: [-20, 20], {loop}")),
        ("x of a view with a mask", f"{masked(spot)}.keyframes(x: [-30, 30], {loop}"),
    )
    with patch.dict(os.environ, LOOM_PROOF_ACTIVE="1", TG_RUST_UI_PAGES="0"):
        for name, body in parts:
            replay_exit(swift, native, f"keyframes go on: {name}", stack(f'if visible {{ VStack(spacing: 2) {{ {body}\n{hint} }}.transition("|fade/0.4").animation(0.4) }}\n{hint}.offset(y: 37)'))
        for name, body in (("x", f"{pair}.keyframes(x: [-30, 30], {loop}"), ("the width", f"{box}.keyframes(width: [10, 60], {loop}")):
            replay_exit(swift, native, f"keyframes of a view that shrinks go on: {name}", stack(f'if visible {{ {body}.transition("|shrink").animation(0.4) }}\n{hint}.offset(y: 37)'))
    card = f'ZStack {{ {box} {hint.replace("80", "20")} }}.frame(width: 60, height: 40).background("#336699").opacity(0.5)'
    for name, body in (("alone", card), ("round", card.replace(".opacity", ".cornerRadius(12).clip().opacity")), ("part of a view", f"VStack(spacing: 2) {{ {card}\n{hint} }}")):
        replay_exit(swift, native, f"a see-through card slides over a box: {name}", stack(f'{hint.replace("80", "20")}.offset(x: -50)\nif visible {{ {body}.transition("|slideLeft/0.4").animation(0.4) }}'))

    check_rings(swift, native)


def check_rings(swift, native):
    """The clock of a ring starts where Swift paints it, also under a clip that is empty,
    and not on a slide of a pager that is not attached."""
    ring = 'InfiniteProgress(nil, lineWidth: 2).color("#66ccff").frame(width: 30, height: 30)'
    reveal = "state on = false\non hide() { on = true }\n\nZStack {\n    Rect().fill(\"#242424\").frame(width: 120, height: 60)\n    BODY\n}.frame(width: 160, height: 80)\n"
    scales = (1, 1.25, 2)
    with patch.dict(os.environ, LOOM_PROOF_ACTIVE="1", TG_RUST_UI_PAGES="0"):
        for name, body in (
            ("a ring under a clip that opens in width", f"ZStack {{ {ring} }}.frame(width: on ? 40 : 0, height: 40).clip()"),
            ("a ring under a clip that opens in height", f"ZStack {{ {ring} }}.frame(width: 40, height: on ? 40 : 0).clip()"),
            ("a ring under a clip that opens with an animation", f"ZStack {{ {ring} }}.frame(width: on ? 40 : 0, height: 40).clip().animation(0.3)"),
            ("a ring that is nowhere to be seen at first", ring.replace('"#66ccff"', 'on ? "#66ccff" : "#00000000"')),
            ("a ring in a frame without width", ring.replace("width: 30", "width: on ? 30 : 0")),
            ("a ring that is moved out of its clip", f"ZStack {{ {ring}.offset(x: on ? 0 : 200) }}.frame(width: 60, height: 40).clip()"),
        ):
            replay_exit(swift, native, name, reveal.replace("BODY", body), scales=scales)
        slide = lambda ink: f'ZStack {{ Rect().fill("{ink}").frame(width: 100, height: 50) {ring.replace("30", "28")} }}.fillWidth().fillHeight()'
        pager = "Pager(selection: shown) {\n" + "\n".join(slide(ink) for ink in ("#335577", "#557733", "#775533")) + "\n}.frame(width: 140, height: 60)"
        head = "state shown = 0\nstate on = true\non go0() { shown = 0 }\non go1() { shown = 1 }\non go2() { shown = 2 }\non hide() { on = on }\n\n"
        visit = [{"handle": {"name": "go1", "args": []}}, {"advance": 120}, {"handle": {"name": "go2", "args": []}},
                 {"advance": 120}, {"handle": {"name": "go0", "args": []}}]
        for name, body in (
            ("a pager page visited before", pager),
            ("a pager page visited before, in a loop", f"for k in [1] key k {{\n{pager}\n}}"),
            ("a pager page visited before, in a condition", f"if on {{\n{pager}\n}}"),
        ):
            replay_exit(swift, native, name, head + f"VStack(spacing: 2) {{\nRect().fill(\"#ffffff\").frame(width: 20, height: 4)\n{body}\n}}.frame(width: 160, height: 80).background(\"#242424\")\n", first=visit, scales=scales)


def stack(body):
    return "state visible = true\non hide() { visible = false }\n\nZStack {\n" + body + "\n}.frame(width: 160, height: 80).background(\"#242424\")\n"


def group(header, transition):
    return header + '''
state visible = true
on hide() { visible = false }

ZStack {
    Rect().fill("#242424").frame(width: 120, height: 60)
    if visible {
        ZStack {
            Rect().fill("#cc6633").frame(width: 50, height: 24)
            Rect().fill("#003399").frame(width: 20, height: 10)
        }.frame(width: 50, height: 24)''' + transition + '''
    }
}.frame(width: 160, height: 80)
'''


def replay_exit(swift, native, name, body, first=(), slots=(), scales=(1, 2)):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        source = root / "exit.loom"
        source.write_text(body)
        source.with_suffix(".mock.json").write_text(json.dumps(dict(
            width=160, height=80,
            actions=[{"advance": 300}, *first, {"handle": {"name": "hide", "args": []}},
                     {"advance": 50}, {"advance": 100}, {"advance": 150}, {"advance": 200}])))
        bundle = root / "0"
        subprocess.run([swift, "prepare", source, bundle], check=True)
        row = dict(bundle=str(bundle), page=str(source), recorded=True)
        folder = root / "projection/0"
        folder.mkdir(parents=True)
        prepare(swift, row, folder, root / "telegram/profile")
        results = page(row, swift, native, 60, root, scales=scales)
        for scale in map(str, scales):
            frame = results[scale]
            if (frame["status"] != "equal" or tuple(frame.get("unboundMedia", [])) != slots
                    or frame["nonuniformFrames"] != frame["steps"] or frame["steps"] < 7):
                raise ValueError(f"{name} at {scale}x: {frame}")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
