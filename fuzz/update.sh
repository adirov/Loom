#!/bin/bash
# Takes the old code from main and the new code from the checkout. Usage: update.sh <Loom checkout> <base commit>
set -e
cd "$(dirname "$0")"
python3 - "$1" "$2" <<'P'
import subprocess,sys
root,base=sys.argv[1:]
old=subprocess.check_output(["git","-C",root,"show",base+":Sources/LoomCore/TextMorphDiff.swift"],text=True)
oldm=subprocess.check_output(["git","-C",root,"show",base+":Sources/LoomCore/TextMorph.swift"],text=True)
new=open(root+"/Sources/LoomCore/TextMorphDiff.swift").read(); newm=open(root+"/Sources/LoomCore/TextMorph.swift").read()
old=old.replace("enum TextMorphDiff","enum OldDiff").replace("package ","")
for a,b,c in [("ta[head].end - ta[head].first","ta[head]","tb[head]"),("ta[i].end - ta[i].first","ta[i]","tb[j]")]:
    assert a in old; old=old.replace("0..<("+a+")","0..<bounded(%s.end - %s.first, %s.end - %s.first)"%(b,b,c,c))
def letters(s,kind):
    i=s.index("    public static func letters(of string: String) "); j=s.index("    public func isRunning")
    return "struct %sLetters {\n    struct Letter: Hashable { let bytes: Range<Int>, units: Range<Int> }\n"%kind+s[i:j].replace("public ","").replace("TextMorphDiff",("OldDiff" if kind=="Old" else "TextMorphDiff"))+"}\n"
o="Sources/MorphFuzz/"
open(o+"Old.swift","w").write(old+"\nnonisolated(unsafe) var splitWords = 0\nfunc bounded(_ a: Int, _ b: Int) -> Int {\n    if a != b { splitWords += 1 }\n    return min(a, b)\n}\n"+letters(oldm,"Old"))
open(o+"New.swift","w").write(new.replace("package ","")+"\n"+letters(newm,"New"))
P
