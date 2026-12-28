import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile


def compare(swift,rust):
    cases=[["tools"]]
    def tool(name,**args):
        cases.append(["tool","loom_"+name,json.dumps(args)])
    for name in ["list_screens","read_components","version","pending_changes","no_such_tool","read_screen","strings","docs","graph","check"]:
        tool(name)
    for topic in ["start","start 2","state","search state","bogus","prelude","reference","reference 2"]:
        tool("docs",topic=topic)
    for screen in ["unknown","card","other","new","../bad","components"]:
        tool("read_screen",id=screen)
    for query in ["card","tap","missing","offer","Price"]:
        tool("graph",query=query)
    for n in [0,3,-1,True,0.5]:
        tool("graph",query="card",limit=n)
    tool("strings",query="abc")
    for source in ['BadView()', 'VStack {\n    Missing()\n}', 'Text("New")','state title = "Open"\nText(title).id("price")']:
        tool("check",source=source)
        tool("check",id="card",source=source)
    for screen in ["card","other","new","unknown","../bad"]:
        tool("check",id=screen)
    tool("check",source="")
    tool("check",id="other",source="")
    tool("check",id="other",source=None)
    tool("check",id="other",source="",edits=[{"old":"User","new":"Changed"}])
    fade='Text("Saved").keyframes(opacity: [1, 0], duration: 0.2)'
    tool("check",source="Price()")
    tool("check",id="card",source="Price()")
    tool("check",id="other",edits=[{"old":'Text("User")',"new":"Price()"}])
    tool("check",source=fade.replace('Text("Saved")', 'Price()'),fix=True)
    tool("check",source=fade)
    tool("check",source=fade,fix=True)
    tool("check",source=fade+"\n"+fade,fix=True)
    tool("check",source=fade.replace(".keyframes",".opacity(0.5).keyframes"),fix=True)
    tool("check",id="card",source=fade,fix=True)
    tool("check",id="other",edits=[{"old":'Text("User")',"new":fade}],fix=True)
    tool("check",id="other",source='Text("Proposed")',fix=True)
    tool("check",source="MissingView()",fix=True)
    for edits in [[],[{}],[{"old":"missing"}],[{"old":"title"}],[{"old":"Buy","new":"Sell"}],
                  [{"op":"set","element":"price","parameter":"0","value":"missing"}],
                  [{"op":"removeModifier","element":"no-such-id","modifier":"id"}]]:
        tool("check",id="card",edits=edits)
    for raw in ["[]","null","{","1"]:
        cases.append(["tool","loom_check",raw])
    total=exact=body=0
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        screens=root/"packages/Shop/Sources/Shop/Loom"
        screens.mkdir(parents=True)
        changes=root/"overrides"
        changes.mkdir()
        (screens/"card.loom").write_text('state title = "Buy"\nText(title).id("price")\n')
        (screens/"offer.loom").write_text('Price()\n')
        (screens/"other.loom").write_text('Text("Other")\n')
        (changes/"other.loom").write_text('Text("User")\n')
        (changes/"new.loom").write_text('Text("New")\n')
        (changes/"components.loom").write_text('component Price() { Text("Hello") }\n')
        for args in cases:
            def run(program):
                r=subprocess.run([program,*args,"--repo",root,"--overrides",changes],capture_output=True,cwd=root,timeout=30)
                return r.returncode,r.stdout,r.stderr
            a,b=map(run,(swift,rust))
            total+=1
            if a==b:
                exact+=1
            def omit_time(result):
                return result[0],re.sub(rb'"compileMs" : [0-9.]+',b'"compileMs" : time',result[1]),result[2]
            x,y=map(omit_time,(a,b))
            if x==y:
                body+=1
            else:
                pos=next((i for i,(p,q) in enumerate(zip(x[1],y[1])) if p!=q),min(len(x[1]),len(y[1])))
                print(total,args[:3],pos,[(r[0],r[1][pos:pos+110],r[2][:60]) for r in (x,y)])
    print(f"{exact}/{total} exact, {body}/{total} excluding compileMs")
    return body==total


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("swift")
    p.add_argument("rust")
    raise SystemExit(not compare(**vars(p.parse_args())))
