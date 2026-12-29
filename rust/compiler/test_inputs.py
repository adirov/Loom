import bisect
import hashlib
import json
import re
import subprocess


LITERAL = re.compile(
    r'(?P<raw>\#{0,2})(?:"""(?P<block>[\s\S]*?)"""(?P=raw)|"(?P<line>(?:\\.|[^"\\\n])*)"(?P=raw))'
)
DOCUMENT = re.compile(
    r'^\s*(?:VStack|HStack|ZStack|Text|Image|Rect|Circle|Spacer|Button|ScrollView|List|Scene3D|Canvas|Model3D|Game|Path)\s*[({]'
    r'|^\s*(?:import|requires|component|state|func|let|shader|on)\s+[a-zA-Z_"./]',
    re.MULTILINE,
)
ESCAPES = {'\\': '\\', '"': '"', "'": "'", 'n': '\n', 'r': '\r', 't': '\t', '0': '\0'}
COMPILER_USES = ('LoomCompiler', 'compile(', 'compileWith', 'LoomRustSession', 'LoomTestPage', 'page.test', 'LoomParser', 'Document(')


def literal_value(match):
    text = match['line']
    if text is None:
        block = match['block']
        if not block.startswith('\n'):
            return None
        text, separator, indent = block[1:].rpartition('\n')
        if not separator or indent.strip():
            return None
        text = '\n'.join(line.removeprefix(indent) for line in text.split('\n'))
    escape = '\\' + match['raw']
    decoded = []
    offset = 0
    while (start := text.find(escape, offset)) >= 0:
        decoded.append(text[offset:start])
        code = start + len(escape)
        replacement = ESCAPES.get(text[code:code + 1])
        if replacement is None:
            return None
        decoded.append(replacement)
        offset = code + 1
    decoded.append(text[offset:])
    return ''.join(decoded)


def swift_test_inputs(loom, output):
    files = subprocess.check_output(['git', '-C', loom, 'ls-files', '-z', '--', 'Tests/**/*.swift'])
    output.mkdir()
    origins = {}
    for name in files.decode().split('\0'):
        if not name:
            continue
        source = (loom / name).read_text(encoding='utf-8')
        if not any(use in source for use in COMPILER_USES):
            continue
        newlines = [m.start() for m in re.finditer('\n', source)]
        for match in LITERAL.finditer(source):
            value = literal_value(match)
            if value is None or not DOCUMENT.search(value):
                continue
            data = value.encode()
            digest = hashlib.sha256(data).hexdigest()
            if digest not in origins:
                (output / (digest + '.loom')).write_bytes(data)
                origins[digest] = []
            origins[digest].append([name, bisect.bisect_left(newlines, match.start()) + 1])
    (output / 'origins.json').write_text(json.dumps(origins, indent=2), encoding='utf-8')
    return [(output / (digest + '.loom')).resolve() for digest in origins]
