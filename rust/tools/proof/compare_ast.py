import argparse
import json
from pathlib import Path
import subprocess
import tempfile


def compare(swift, rust):
    base='VStack {\n    Text("Hi 🐝").id("title").padding(2)\n    Text("Other").id("other")\n}.id("stack")\n'
    def op(action, element="title", **args):
        return dict(op=action,element=element,**args)
    add=op("addModifier", value="padding(8)")
    cases=[
        ([add],None),([add],"edited.loom"),([add],"card.loom"),([add],"other.loom"),([add],"a.txt"),
        ([op("replace",value="MissingView()")],"never.loom"),([op("restore",prior='Text("Hi")')],None),([],None),
        ([op("replace",value='Text("Moved")')],None),([op("set",parameter="0",value='"Updated"')],None),
        ([op("set",modifier="padding",parameter="0",value="4")],None),
        ([op("set","stack",parameter="spacing",value="5"),op("remove","stack",parameter="spacing")],None),
        ([op("remove",parameter="missing")],None),([op("removeModifier",modifier="padding")],None),
        ([op("reorderModifier",modifier="padding",index="0")],None),
        ([op("addModifier",value=".padding(3)",index="-1")],None),
        ([op("wrap",container="HStack")],None),([op("wrap",container="HStack"),op("unwrap","@HStack")],None),
        ([op("unwrap","stack")],None),([op("move","other",before="title")],None),([op("move",destination="stack")],None),
        ([op("move","stack",before="title")],None),([op("replace","@Text",value="Spacer()")],None),
        ([op("replace","@3:5",value="Spacer()")],None),([op("replace",value="Text() Text()")],None),
        ([op("set",parameter="0",value='"Hi 🐝"')],None),([op("doesNotExist")],None),([add]*65,None),
        ([op("replace",offset=str(len(base.split('Text("Other")')[0].encode("utf-16-le"))//2),old='Text("Other").id("other")',value='Text("New")')],None),
    ]
    total=equal=successful_writes=0
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        for i,(edits,output) in enumerate(cases):
            args=["ast","card.loom",json.dumps(edits)]
            if output:
                args+=["--output",output]
            for flags in ([],["--json"]):
                def run(prog):
                    for p in root.iterdir():
                        p.unlink()
                    (root/"card.loom").write_bytes(base.encode("utf-8"))
                    (root/"other.loom").write_bytes(b'Text("Other")\n')
                    r=subprocess.run([prog,*args,*flags],capture_output=True,timeout=60,cwd=tmp)
                    return r.returncode,r.stdout,r.stderr,{p.name:p.read_bytes() for p in root.iterdir()}
                a,b=map(run,(swift,rust))
                total+=1
                if a==b:
                    equal+=1
                    if output == "edited.loom":
                        if (a[0] == 0 and b".padding(8)" in a[3].get(output, b"")
                                and a[3].get("card.loom") == base.encode("utf-8")
                                and a[3].get("other.loom") == b'Text("Other")\n'):
                            successful_writes += 1
                        else:
                            print(i, flags, "positive edit did not write the edited screen")
                else:
                    print(i,flags,a[:3],b[:3])
    print(f"{equal}/{total} identical structural edit transcripts and files")
    print(f"{successful_writes}/2 successful output-file controls")
    return equal==total and successful_writes==2


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("swift")
    p.add_argument("rust")
    raise SystemExit(not compare(**vars(p.parse_args())))
