import argparse
from pathlib import Path
import subprocess
import tempfile


def project(root):
    files={
        "Telegram-Mac/en.lproj/Localizable.strings":'"Sample.Title" = "Shared heading";\n"Chat.Members_one" = "%d member";\n"Chat.Members_other" = "%d members";\n"É.chat" = "first";\n"x.chat.é" = "second";\n"a" = "é chat";\n"é" = "Chat";\n',
        "Telegram-Mac/packages-integration/A.swift":'let ids = ["alpha", "beta", "gamma", "delta"]',
        "Telegram-Mac/packages-integration/NonASCII.swift":'let label = "Привет"; let id = "beta"',
        "Telegram-Mac/packages-integration/SampleLoomLibrary.swift":'let fn = "sample.load"',
        "packages/Sample/Sources/Sample/Local.swift":'let id = "alpha"; bridge.implement("sample.load")',
    }
    pages={name:'import sample\nText(l10n("Sample.Title"))' for name in ("alpha","beta","gamma","delta")}
    pages.update(plural='Text(l10nPlural("Chat.Members", 3))',spaced='Text("\\(l10nPlural( \"Chat.Members\", 3)) online")',
                 full='Text(l10nPlural("Chat.Members_other", 3))',title='Text(l10n("Chat.Members"))',longer='Text(l10nPlural("Chat.MembersOnline", 3))')
    files.update({f"packages/Sample/Sources/Sample/Loom/{name}.loom":source for name,source in pages.items()})
    for path,source in files.items():
        file=root/path
        file.parent.mkdir(parents=True,exist_ok=True)
        file.write_text(source,encoding="utf-8")
    (root/"Telegram-Mac/packages-integration/Unreadable.swift").write_bytes(b"\xff")


def compare(swift,rust,profile,repo,diff):
    total=equal=0
    with tempfile.TemporaryDirectory() as tmp,diff.open("w",encoding="utf-8") as log:
        fixture=Path(tmp).resolve()
        project(fixture)
        jobs=[(fixture,["Shared heading","Unmatched title","member","É.Chat","é.CHAT","...","chat"])]
        if repo:
            jobs.append((repo.resolve(),["settings","premium","search","group","member","Chat.Delete","Notification","saved messages","chat","profile photo"]))
        for root,queries in jobs:
            for text in queries:
                for flags in ([],["--json"]):
                    args=["find",*text.split(),"--repo",root,*flags]
                    a,b=[subprocess.run([program,*args,*extra],capture_output=True,timeout=90) for program,extra in [(swift,[]),(rust,["--profile",profile])]]
                    total+=1
                    if (a.returncode,a.stdout,a.stderr)==(b.returncode,b.stdout,b.stderr):
                        equal+=1
                    else:
                        i=next((i for i,(x,y) in enumerate(zip(a.stdout,b.stdout)) if x!=y),min(len(a.stdout),len(b.stdout)))
                        print(text,flags,[(p.returncode,p.stdout[max(0,i-45):i+110],p.stderr[:60]) for p in [a,b]],file=log,flush=True)
    print(f"{equal}/{total} identical find transcripts")
    return equal==total


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    for key in ("swift","rust","profile","diff"):
        parser.add_argument(key,type=Path)
    parser.add_argument("--repo",type=Path)
    raise SystemExit(not compare(**vars(parser.parse_args())))
