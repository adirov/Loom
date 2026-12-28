import argparse
import json
from pathlib import Path
import subprocess
import tempfile


def project(root):
    folder=root / "packages/Shop/Sources/Shop/Loom"
    folder.mkdir(parents=True)
    (root/"shop.json").write_text("""{"name": "shop", "summary": "Shop helpers", "functions": [
          {"name": "shop.items", "parameters": [], "optional": 0, "kind": "source", "access": "public", "summary": "Items"},
          {"name": "shop.buy", "parameters": ["id"], "optional": 0, "kind": "action", "access": "public", "summary": "Buy"}
        ]}""")
    (root/"prelude.loom").write_text('component PriceTag(label) { Text(label) }\ncomponent ContractCard(label) { Text(label) }\n')
    (folder/"alpha.loom").write_text("""import shop
state count = 0
state items = [] from shop.items()
on reset() { count = 0 }
VStack {
    PriceTag(label: "Tea")
    ContractCard(label: "Featured")
    Button("Buy") {
        count = count + 1
        shop.buy("tea")
    }
}
""")
    (folder/"beta.loom").write_text("""import shop
VStack {
    PriceTag(label: "Coffee")
    Button("Order") { shop.buy("coffee") }
}""")
    (folder/"nested.loom").write_text("""state show = true
component Nested() { PriceTag(label: "Nested") }
Button("Save") { if show { after(0.1) { show = false } } }
Nested()
""")
    (folder/"broken.loom").write_text("VStack { Text( }\n")
    (folder/"simple.loom").write_text('Text("Simple")')


def complete(result, query, success, structured):
    if result.returncode != (0 if success else 1):
        return False
    if not success and not structured:
        return bool(result.stderr.strip())
    try:
        reply = json.loads(result.stdout)
    except ValueError:
        return False
    if not isinstance(reply, dict) or (structured and reply.get("ok") is not success):
        return False
    if not success:
        return bool(reply.get("error"))
    return reply.get("screen") == query or reply.get("query") == query


def compare(swift, rust):
    queries=[["alpha"], ["beta"], ["simple"], ["nested"], ["PriceTag"], ["PriceTag","--limit","1"],
           ["PriceTag","--offset","1"], ["shop.buy"], ["shop"], ["ContractCard"], ["none"], ["alpha","--limit","1"],
           ["shop","--offset","500"]]
    errors=[["broken"], ["shop","--limit","0"], ["shop","--offset","-1"]]
    errors.extend(["PriceTag",key,value] for key in ("--limit","--offset") for value in ("1.5", str(2**63-1)+"0"))
    equal = total = 0
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp).resolve()
        project(root)
        for case in queries + errors:
            for extra in ([],["--json"]):
                args=["graph",*case,"--repo",root,"--prelude","prelude.loom","--library","shop.json",*extra]
                a,b=[subprocess.run([p.resolve(),*args],cwd=root,capture_output=True,timeout=60) for p in (swift,rust)]
                total+=1
                same = (a.returncode,a.stdout,a.stderr)==(b.returncode,b.stdout,b.stderr)
                if same and complete(a, case[0], case in queries, bool(extra)):
                    equal+=1
                else:
                    print(case,extra,[(p.returncode,p.stdout,p.stderr) for p in (a,b)])
    print(f"{equal}/{total} graph transcripts equal")
    return total==equal


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("swift",type=Path)
    parser.add_argument("rust",type=Path)
    raise SystemExit(not compare(**vars(parser.parse_args())))
