import hashlib
import os
import pathlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
if sys.platform != 'linux':
    sys.exit('This failure check supports Linux.')
root = pathlib.Path(__file__).resolve().parent
stock = pathlib.Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else root.parents[1]
real_tar = shutil.which('tar')
real_mv = shutil.which('mv')
assert real_tar and real_mv

def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()

def snapshot(path):
    return {str(p.relative_to(path)): sha(p) for p in sorted(path.rglob('*')) if p.is_file()}

def make(p, s, executable=False):
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(s)
    if executable:
        p.chmod(0o755)
with tempfile.TemporaryDirectory(prefix='loom-packaging-failure-') as work:
    work = pathlib.Path(work)
    for folder in ('desktop/demo', 'desktop/fixtures', 'desktop/zoneinfo', 'gpui/fonts', 'gpui/symbols', 'webkit', 'products', 'bin'):
        (work / folder).mkdir(parents=True, exist_ok=True)
    for name in ("package.sh", "package-library.py"):
        shutil.copyfile(stock / name, work / "desktop" / name)
    for name in ('desktop/README.md', 'desktop/demo/screen.loom', 'desktop/fixtures/sample.loom', 'desktop/zoneinfo/zoneinfo64.res', 'gpui/fonts/license.txt', 'gpui/symbols/license.txt', 'gpui/unicode-license.txt'):
        make(work / name, 'fixture ' + name)
    make(work / 'bin/pkg-config', r'''#!/bin/sh
case "$*" in *webkit2gtk-4.1*) exit 0;; *) exit 1;; esac
''', True)
    make(work / 'bin/cargo', r'''#!/usr/bin/env python3
import os,sys,pathlib,json
version=os.environ['FIXTURE_VERSION']
if sys.argv[1]=='rustc':
 p=pathlib.Path(os.environ['FIXTURE_ROOT'])/'gpui'/'target'/'release'/'libloom_gpui.so';p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(('lib-'+version).encode());print(json.dumps({'reason':'compiler-artifact','target':{'name':'loom_gpui'},'filenames':[str(p)]}))
elif sys.argv[1]=='install':
 if os.environ.get('FIXTURE_TERM')=='1':
  os.kill(int(os.environ['FIXTURE_PACKAGE_PID']),15);sys.exit(0)
 if os.environ.get('FIXTURE_FAIL_WEBKIT')=='1':
  print('controlled cargo install failure',file=sys.stderr);sys.exit(17)
 root=pathlib.Path(sys.argv[sys.argv.index('--root')+1]);p=root/'bin'/'loom-webkit';p.parent.mkdir(parents=True,exist_ok=True);p.write_text('#!/bin/sh\necho webkit-'+version+'\n');p.chmod(0o755)
else:sys.exit(88)
''', True)
    make(work / 'bin/swift', r'''#!/usr/bin/env python3
import os,sys,pathlib
root=pathlib.Path(os.environ['FIXTURE_ROOT']);p=root/'products'/'LoomDesktop';p.write_text('#!/bin/sh\necho desktop-'+os.environ['FIXTURE_VERSION']+'\n');p.chmod(0o755)
if '--show-bin-path' in sys.argv:print(p.parent)
''', True)
    make(work / 'bin/tar', r'''#!/usr/bin/env python3
import os,sys,pathlib
if os.environ.get('FIXTURE_FAIL_TAR')=='1':
 # Simulate archive writer which opened and partially wrote its destination.
 pathlib.Path(sys.argv[sys.argv.index('-czf')+1]).write_bytes(b'partial archive')
 sys.exit(18)
os.execv(os.environ['REAL_TAR'],[os.environ['REAL_TAR'],*sys.argv[1:]])
''', True)
    make(work / 'bin/mv', r'''#!/usr/bin/env python3
import os,sys,subprocess
# Deliver TERM after the first real publication rename completed.
if os.environ.get('FIXTURE_TERM_PUBLISH')=='1' and sys.argv[-1]=='dist/LoomDesktop' and '/previous/' not in sys.argv[-2]:
 subprocess.run([os.environ['REAL_MV'],*sys.argv[1:]],check=True)
 os.kill(int(os.environ['FIXTURE_PACKAGE_PID']),15)
 sys.exit(0)
# Fail the second publication rename, not the rollback/backups.
if os.environ.get('FIXTURE_FAIL_PUBLISH')=='1' and sys.argv[-1]=='dist/LoomDesktop.tar.gz' and '/previous/' not in sys.argv[-2]:
 sys.exit(19)
if os.environ.get('FIXTURE_FAIL_ROLLBACK')=='1' and sys.argv[-1]=='dist/LoomDesktop.tar.gz' and '/previous/' in sys.argv[-2]:
 sys.exit(20)
os.execv(os.environ['REAL_MV'],[os.environ['REAL_MV'],*sys.argv[1:]])
''', True)
    env = os.environ.copy()
    env.update(PATH=str(work / 'bin') + os.pathsep + env['PATH'], FIXTURE_ROOT=str(work), LOOM_HOST_AVX2='0', FIXTURE_VERSION='v1', REAL_TAR=real_tar, REAL_MV=real_mv)
    env.pop('LOOM_SWIFT_FLAGS', None)

    def run(overrides):
        return subprocess.run(['bash', '-c', 'export FIXTURE_PACKAGE_PID=$$; exec bash "$1"', 'package-fixture', str(work / 'desktop' / 'package.sh')], env=env | overrides, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=30)
    out = work / 'desktop' / 'dist' / 'LoomDesktop'
    archive = out.with_suffix('.tar.gz')

    # The temporary package and its backup should not remain after ordinary failures.
    def assert_clean():
        assert not list(out.parent.glob('.LoomDesktop.*'))

    def assert_package(version):
        assert (out / 'LoomDesktop').read_text() == '#!/bin/sh\necho desktop-' + version + '\n'
        assert (out / 'loom-webkit').read_text() == '#!/bin/sh\necho webkit-' + version + '\n'
        with tarfile.open(archive, 'r:gz') as f:
            members = {m.name for m in f if m.isfile()}
            expected = {'LoomDesktop/' + x for x in snapshot(out)}
            assert members == expected
            for name in expected:
                assert f.extractfile(name).read() == (out.parent / name).read_bytes()
        assert_clean()

    def attempt(overrides, code):
        result = run(overrides)
        assert result.returncode == code, (overrides, result.returncode, result.stdout, result.stderr)
        if code == 0:
            assert result.stdout.splitlines()[-1] == 'dist/LoomDesktop'

    def fresh():
        assert not out.exists() and (not archive.exists())
        assert_clean()
    for fail, code in [('FIXTURE_FAIL_WEBKIT', 17), ('FIXTURE_FAIL_TAR', 18), ('FIXTURE_FAIL_PUBLISH', 19), ('FIXTURE_TERM', 143), ('FIXTURE_TERM_PUBLISH', 143)]:
        attempt({fail: '1'}, code)
        fresh()
        print('fresh failed and cleaned:', fail)
    attempt({}, 0)
    assert_package('v1')
    old = snapshot(out)
    old_tar = sha(archive)
    sentinel = out.parent / 'unrelated.txt'
    sentinel.write_text('leave me alone')
    for fail, code in [('FIXTURE_FAIL_WEBKIT', 17), ('FIXTURE_FAIL_TAR', 18), ('FIXTURE_FAIL_PUBLISH', 19), ('FIXTURE_TERM', 143), ('FIXTURE_TERM_PUBLISH', 143)]:
        attempt({'FIXTURE_VERSION': 'v2', fail: '1'}, code)
        assert snapshot(out) == old and sha(archive) == old_tar
        assert_package('v1')
        assert sentinel.read_text() == 'leave me alone'
        print('old pair preserved:', fail)
    attempt({'FIXTURE_VERSION': 'v3'}, 0)
    assert_package('v3')
    assert snapshot(out) != old and sha(archive) != old_tar
    print('successful replacement validated all archive members')
    # Test each partial pre-existing output pair independently.
    archive.unlink()
    old = snapshot(out)
    attempt({'FIXTURE_VERSION': 'v4', 'FIXTURE_FAIL_PUBLISH': '1'}, 19)
    assert snapshot(out) == old and (not archive.exists())
    assert_clean()
    attempt({'FIXTURE_VERSION': 'v4'}, 0)
    assert_package('v4')
    shutil.rmtree(out)
    old_tar = sha(archive)
    attempt({'FIXTURE_VERSION': 'v5', 'FIXTURE_FAIL_PUBLISH': '1'}, 19)
    assert not out.exists() and sha(archive) == old_tar
    assert_clean()
    attempt({'FIXTURE_VERSION': 'v5'}, 0)
    assert_package('v5')
    assert sentinel.read_text() == 'leave me alone'
    print('directory-only and archive-only rollback + recovery passed')
    # If even restoring the previous archive fails, keep it in recovery storage.
    old = snapshot(out)
    old_tar = sha(archive)
    result = run({
        "FIXTURE_VERSION": "v6",
        "FIXTURE_FAIL_PUBLISH": "1",
        "FIXTURE_FAIL_ROLLBACK": "1",
    })
    assert result.returncode == 1
    assert "Packaging rollback failed; recovery files remain in " in result.stderr
    recovery, = out.parent.glob(".LoomDesktop.*")
    assert snapshot(out) == old and not archive.exists()
    assert sha(recovery / "previous" / "LoomDesktop.tar.gz") == old_tar
    assert sentinel.read_text() == "leave me alone"
    print("rollback failure retained original archive in recovery storage")
