import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import re
import subprocess
import tempfile

import validate


INKS=['"#123456"','"#fff"','"#12345678"','.accent','"nothing"','"clear"','"text*0.8|#ffffff"','"accent@0.3"','"accent@=0.3"','"red+blue~0.25"','"mix(red,blue,0.5)"','"mixhsb(red,#00ff00,0.3)"','"text.darker"','"mix(red,blue,0.5)|accent*1.2@0.5"','"#ff0000*0.5|#00ff00@0.5"','"no|t|this"','""','"a/b"']
WEIGHTS=["ultraLight","thin","light","regular","medium","semibold","bold","heavy","black","demibold"]
LOOKS=["",'.fontDesign("rounded")','.fontDesign("serif")','.fontDesign("mono")','.fontDesign("app")',".monospaced()",".monospaced(false)",'.monospaced("digits")','.fontDesign("rounded").monospaced()','.fontDesign("serif").monospaced()','.fontDesign("serif").monospaced("digits")']
PAGES={
    "ancestors":'ZStack { ZStack { for i in range(130) key i { Rect().frame(width: 10, height: 8) } Rect().frame(width: 10, height: 8).id("target") }.opacity(0).id("panel") Rect().frame(width: 20, height: 10).id("sibling") }',
    "inks":"VStack { "+" ".join(f"Text(\"a\").color({ink}) Rect().background({ink}).border({ink}, width: 2).frame(width: 9, height: 9) Rect().tint({ink})" for ink in INKS)+" }",
    "looks":"VStack { "+" ".join(f'Text("a").fontWeight("{w}"){look}' for w in WEIGHTS for look in LOOKS)+" }",
    "styles":"VStack { "+" ".join(f'Text("a").font("{name}"){size}' for name in ("largeTitle","title","title2","headline","body","callout","subheadline","caption","footnote","none") for size in ("",".fontSize(14.5)",'.fontWeight("bold")'))+' Text("b") Text("c").font(17) Text("d").lineHeight(1.4) Text("e").fontSize(900) Text("f").fontSize(0) }',
    "places":'VStack(spacing: 5, align: .leading) { HStack(spacing: 2.25, align: .center) { Rect().width(10.5).fillHeight() Rect().maxWidth(90).grow() Rect().width("50%").height(9).align(.end) }.padding(h: 7, v: 3).height(44).id("bar") ZStack { Text("in") }.fillWidth().maxHeight(80).padding(4) Rect().height(3).alignSelf("center").margin(5) }.padding(top: 1, leading: 2, bottom: 3, trailing: 4.5)',
    "texts":'VStack { Text("a / b \\"c\\" \\\\ é 🌍\\n\\tz").id("odd") Text("'+"👩‍👩‍👧é"*150+'") Text("'+"long "*90+'").lineLimit(1) Text("one two three four").lineLimit(2).frame(width: 40) Text("") }',
    "inputs":'state name = "Ann"\nstate on = true\nstate level = 0.4\nstate word = "secret"\nVStack { TextField("Name", text: $name).id("name") Toggle(isOn: $on).id("on") Slider(value: $level).id("level") TextField("Word", text: $word).secure().id("word") Text(word) Text("a secret here") Button("Go") { emit("go") }.id("go") Button("No") { emit("no") }.disabled(true).id("no") Segments(titles: ["One", "Two"], binding: $on) Rect().width(9).height(9).onHover { emit("over", hovering) }.id("over") }',
    "words":'VStack { Text("a").accessibilityLabel("Label").accessibilityRole("header").id("a") Rect().width(9).height(9).accessibilitySelected(true) Rect().width(9).height(9).accessibilitySelected(false) Rect().opacity(0.25).cornerRadius(4.5).border(.separator, width: 1.5).frame(width: 30, height: 30) }',
    "nested":'component Inner(t) { Text(t).id("deep") }\ncomponent Middle(t) { HStack { Inner(t: t) Inner(t: "x") } }\ncomponent Outer() { VStack { Middle(t: "y") } }\nVStack { Outer() if true { Middle(t: "z") } for i in range(3) key i { Inner(t: str(i)) } }',
    "twice":'VStack { VStack { Text("a").id("same") }.id("box") Text("b").id("same") if true { Text("c") Text("d") } }',
    "wide":'VStack { for i in range(400) key i { Text("row \\(i)").id("row-\\(i)").padding(2) } }',
    "moved":'state gone = false\nstate n = 0\nVStack {\n    Button("Cut") { gone = true }.id("cut")\n    if !gone { for i in range(6) key i { Button("Row \\(i)") { n = i }.id("row-\\(i)") } }\n    Button("Self") { gone = true n = 7 }.id("self")\n    Button("Last") { n = 50 }.id("last")\n    Text("n \\(n)").id("n")\n}\n',
    "acts":'state on = false\nstate tab = 0\nstate name = ""\nstate level = 0.4\nstate gone = false\nVStack {\n    HStack { Button("Go") { emit("go") }.id("go") Toggle(isOn: $on).id("quiet") }.busy(true)\n    Toggle(isOn: $on).id("on")\n    Segments(titles: ["One", "Two"], binding: $tab).id("tabs")\n    TextField("Name", text: $name).id("name")\n    Slider(value: $level).id("level")\n    Rect().width(30).height(30).onMenu { emit("menu") }.onTap { emit("tap") }.id("box")\n    Button("Off") { emit("off") }.disabled(true).id("off")\n    if !gone { Button("Leave") { gone = true }.id("leave") }\n    Button("Stay") { emit("stay") }.id("stay")\n}\n',
}
MOCKS={
    "acts":{"scenarios":{name:{"actions":actions} for name,actions in {
        "tap":[{"tap":"box"}],"toggle":[{"tap":"on"}],"busy":[{"tap":"stay"},{"tap":"go"}],"disabled":[{"tap":"off"}],"menu":[{"tap":"box"},{"menu":"box"}],
        "pick":[{"select":["tabs",1]}],"same":[{"select":["tabs",0]}],"space":[{"focus":"stay"},{"key":"space"}],"turn":[{"focus":"on"},{"key":"space"}],"typed":[{"type":["name","ab"]}],
        "enter":[{"focus":"name"},{"key":"enter"}],"left":[{"tap":"leave"}],"later":[{"tap":"box"},{"set":{"gone":True}}],
    }.items()}},
    "moved":{"scenarios":{name:{"actions":[{"focus":at},*between,*({"key":key} for key in keys)]} for name,(at,between,keys) in {
        "cut":("last",[{"tap":"cut"}],["space"]),"enter":("last",[{"tap":"cut"}],["enter"]),"next":("last",[{"tap":"cut"}],["tab","space"]),"set":("last",[{"set":{"gone":True}}],["space"]),
        "row":("row-4",[{"tap":"cut"}],["space"]),"row-next":("row-4",[{"tap":"cut"}],["tab","space"]),"row-back":("row-4",[{"tap":"cut"}],["shift+tab","space"]),
        "again":("last",[{"tap":"cut"},{"set":{"gone":False}}],["space"]),"self":("self",[],["space"]),"twice":("self",[],["space","tab","space"]),
    }.items()}},
}
SHAPES=[[],["--width","320"],["--tokens","64000"],["--tokens","300"],["--tokens","1000","--width","777.5"],["--question",""],["--question","why"],["--question","Why this COLOUR?"],["--element","@0.0","--question","is it truncated or clipped"],["--element","@0.0","--question","position and color"],["--element","@0.1"],["--element","@0","--question","how did the size come here"]]
WRONG=[*validate.WRONG,["clean.loom","--tokens","x"],["clean.loom","--tokens","1.5"],["clean.loom","--tokens","-5"],["clean.loom","--tokens"],["clean.loom","--element","nobody"],["clean.loom","--element",""],["clean.loom","--element","@0.9","--question","why"],["clean.loom","--trust","user"],["clean.loom","--trust","nobody"],["clean.loom","--tokens","x","--width","y"],["clean.loom","--width","0","--scenario","absent"],["twice.loom","--element","same"],["twice.loom","--element","box"],["twice.loom","--element","@0.2"],["twice.loom","--element","@0.2","--question","why"],["nested.loom","--element","deep","--tokens","256"]]


def cases(folders,made):
    for name,source in {**validate.PAGES,**PAGES}.items():
        (made/f"{name}.loom").write_text(source,encoding="utf-8")
    for name,mock in {**validate.MOCKS,**MOCKS}.items():
        (made/f"{name}.mock.json").write_text(json.dumps(mock),encoding="utf-8")
    pages=sorted(p for folder in [made,*folders] for p in folder.rglob("*.loom") if not p.stem.endswith((".test",".mock")))
    for page in pages:
        names=re.findall(r'\.id\("([^"\\]+)"\)',page.read_text(encoding="utf-8"))
        own=[["--element",name] for name in dict.fromkeys([*names[:1],*names[-1:]])]
        for scenario in validate.scenarios(page):
            for shape in [*SHAPES,*own]:
                for flags in ([],["--json"]):
                    yield [page,*shape,*(["--scenario",scenario] if scenario else []),*flags]
    for args in WRONG:
        yield args
        yield [*args,"--json"]


def compare(swift,rust,diff,folders):
    def run(program,args):
        done=subprocess.run([program,"tree",*args],capture_output=True,timeout=300,cwd=made)
        return done.returncode,done.stdout.decode(),done.stderr.decode()
    def judge(args):
        a,b=run(swift,args),run(rust,args)
        steady=a==b or all(run(swift,args)==a for _ in range(3))
        return args,a,b,steady
    total=equal=varied=rows=0
    with tempfile.TemporaryDirectory() as temp,diff.open("w",encoding="utf-8") as log,ThreadPoolExecutor(4) as pool:
        made=Path(temp).resolve()
        for args,a,b,steady in pool.map(judge,cases([f.resolve() for f in folders],made)):
            total+=1
            rows+=a[1].count('"depth"')
            equal+=a==b
            varied+=not steady
            if a!=b:
                print(json.dumps({"args":[str(v) for v in args],"steady":steady,"swift":a,"rust":b}),file=log,flush=True)
    print(f"{equal}/{total} identical tree transcripts, {varied} where four runs of Swift differ, {rows} rows as JSON")
    return equal+varied==total


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    for key in ("swift","rust","diff"):
        parser.add_argument(key,type=lambda raw: Path(raw).resolve())
    parser.add_argument("folders",type=Path,nargs="*")
    raise SystemExit(not compare(**vars(parser.parse_args())))
