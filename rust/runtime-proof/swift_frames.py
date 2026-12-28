import errno
import gzip
import hashlib
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import contextmanager
from pathlib import Path


def default_store():
    farm = Path.home() / "farm/handover/loom-rust-tools"
    return farm / "swift-frames" if farm.is_dir() else None


files = {}
asset_lock = threading.Lock()


def fingerprint(path, info=None):
    if info is None:
        info = os.stat(path)
    identity = info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns
    if identity not in files:
        result = hashlib.sha256()
        with Path(path).open("rb") as source:
            for block in iter(lambda: source.read(262144), b""):
                result.update(block)
        files[identity] = result.digest()
    return files[identity]


class UncacheableAssetTree(ValueError):
    pass


def reparse_directory(info):
    return stat.S_ISDIR(info.st_mode) and bool(getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)


def file_entries(folder, relative=Path()):
    with os.scandir(folder) as scan:
        entries = [(relative / entry.name, entry) for entry in scan]
    for name, entry in entries:
        if entry.is_dir(follow_symlinks=False) and not (os.name == "nt" and reparse_directory(entry.stat(follow_symlinks=False))):
            yield from file_entries(entry.path, name)
        else:
            yield name, entry.path


def digest(folder):
    if folder.is_file():
        return fingerprint(folder)
    result = hashlib.sha256()
    if folder.is_dir():
        root = folder.resolve(strict=True)
        for name, file in sorted(file_entries(folder), key=lambda item: (item[0], os.fsencode(item[0]))):
            path = Path(file)
            try:
                info = path.stat()
            except OSError:
                try:
                    link = path.lstat()
                except (FileNotFoundError, NotADirectoryError):
                    continue
                if stat.S_ISLNK(link.st_mode) or reparse_directory(link):
                    raise UncacheableAssetTree(f"unresolved asset link: {path}")
                if path.is_file():
                    raise
                continue
            if stat.S_ISREG(info.st_mode):
                result.update(os.fsencode(name) + b"\0" + fingerprint(file, info))
            elif stat.S_ISDIR(info.st_mode):
                # The ordinary walk already hashes the target within the root. Record
                # the alias without visiting the same tree twice or walking elsewhere.
                try:
                    target = path.resolve(strict=True)
                    relative = target.relative_to(root)
                    parent = path.parent.resolve(strict=True)
                    if parent.is_relative_to(target) or target == parent / path.name:
                        raise ValueError("directory link has no separately walked target")
                except (OSError, RuntimeError, ValueError) as error:
                    raise UncacheableAssetTree(f"cannot cache asset link: {path}") from error
                alias = hashlib.sha256(b"directory-link\0" + os.fsencode(relative)).digest()
                result.update(os.fsencode(name) + b"\0" + alias)
    return result.digest()


def windows_linked_libraries(executable, env):
    with executable.open("rb") as source:
        if source.read(2) != b"MZ":
            return ()
    reader = shutil.which("llvm-readobj.exe")
    if not reader:
        raise FileNotFoundError("llvm-readobj is required to cache a Windows PE recorder")
    listing = subprocess.run([reader, "--coff-imports", executable.resolve()], capture_output=True, text=True,
                             encoding="utf-8", errors="replace")
    if listing.returncode or "Format: COFF-" not in listing.stdout:
        raise ValueError(f"cannot read recorder imports: {listing.stderr.strip()}")
    directories = [executable.resolve().parent]
    if system := env.get("SYSTEMROOT", os.environ.get("SYSTEMROOT")):
        directories.extend((Path(system) / "System32", Path(system) / "System", Path(system)))
    directories.append(Path.cwd())
    directories.extend(Path(folder.strip('"')) for folder in env.get("PATH", "").split(os.pathsep) if folder)
    paths = []
    for line in listing.stdout.splitlines():
        name = line.strip().removeprefix("Name: ")
        if not line.strip().startswith("Name: ") or not name.lower().endswith(".dll") or "loom" not in name.lower():
            continue
        if Path(name).name != name:
            raise ValueError(f"cannot resolve recorder library: {name}")
        candidates = []
        for folder in directories:
            path = folder / name
            try:
                if stat.S_ISREG(path.stat().st_mode):
                    candidates.append(path.resolve())
            except (FileNotFoundError, NotADirectoryError):
                continue
        if not candidates:
            raise FileNotFoundError(f"missing recorder library: {name}")
        paths.extend(candidates)
    return tuple(dict.fromkeys(paths))


def linked_libraries(executable, env):
    if sys.platform == "win32":
        return windows_linked_libraries(executable, env)
    if sys.platform.startswith("linux"):
        with executable.open("rb") as source:
            if source.read(4) != b"\x7fELF":
                return ()
        ldd = shutil.which("ldd", path=os.defpath)
        if not ldd:
            raise FileNotFoundError("ldd is required to cache a Linux ELF recorder")
        listing = subprocess.run([ldd, executable.resolve()], capture_output=True, text=True, env=dict(env, LC_ALL="C"))
        if listing.returncode:
            if listing.stderr.strip() == "not a dynamic executable":
                return ()
            raise ValueError(f"cannot resolve recorder libraries: {listing.stderr.strip()}")
        paths = []
        for line in listing.stdout.splitlines():
            entry = line.strip().rsplit(" (0x", 1)[0]
            name, _, resolved = entry.partition(" => ")
            if resolved == "not found":
                raise FileNotFoundError(f"missing recorder library: {name}")
            if "loom" in Path(name).name.lower():
                paths.append(Path(resolved or name))
        return tuple(paths)
    if sys.platform != "darwin":
        return ()
    listing = subprocess.run(["otool", "-L", executable], capture_output=True, text=True, check=False)
    paths = []
    for line in listing.stdout.splitlines()[1:]:
        name = line.strip().split(" (compatibility version")[0]
        if "loom" not in name.lower():
            continue
        lib = Path(name.replace("@executable_path", str(executable.parent)))
        candidates = [Path(directory) / lib.name for directory in env.get("DYLD_LIBRARY_PATH", "").split(os.pathsep) if directory]
        paths.append(next((file for file in candidates if file.is_file()), lib))
    return tuple(paths)


def cache_path(root, command, env, libraries=None):
    swift, _, bundle, scale = command
    key = hashlib.sha256(b"LPX1-SLT1-v1")
    for file in (swift, *(libraries() if libraries is not None else linked_libraries(swift, env))):
        key.update(fingerprint(file))
    key.update(digest(bundle))
    key.update(scale.encode())
    for name in ("PROFILE", "STRINGS", "SLOT_ROOT", "PICTURE_CATALOG"):
        if value := env.get("LOOM_PROOF_" + name):
            folder = Path(value)
            key.update(name.encode())
            paths = (folder / "day", folder / "night") if name == "PICTURE_CATALOG" else (folder,)
            for path in paths:
                with asset_lock:
                    path.stat()
                    key.update(digest(path))
    for name in ("LOOM_PROOF_SLOT_ONCE", "LOOM_PROOF_BENCH_PICTURES", "LOOM_PROOF_WHITE_HOST",
                 "LOOM_PROOF_ACTIVE", "LOOM_PROOF_SLOT_AUDIT", "LOOM_CAPTURE_RETAIN_RESOURCES",
                 "TG_RUST_TOKENS"):
        key.update(name.encode() + b"\0" + env.get(name, "").encode() + b"\0")
    token = key.hexdigest()
    return root / token[:2] / (token + ".gz")


@contextmanager
def exclusive(path):
    with path.with_suffix(".lock").open("ab") as lock:
        if os.name == "posix":
            import fcntl
            fcntl.flock(lock, fcntl.LOCK_EX)
        if os.name != "nt":
            yield
            return

        import msvcrt
        lock.seek(0)
        while True:
            try:
                msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
                break
            except OSError as error:
                if error.errno != errno.EACCES:
                    raise
                time.sleep(0.05)
        try:
            yield
        finally:
            msvcrt.locking(lock.fileno(), msvcrt.LK_UNLCK, 1)


def populate(path, record):
    if path.is_file():
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    with exclusive(path):
        if path.is_file():
            return
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as temporary:
            name = Path(temporary.name)
        try:
            with gzip.open(name, "wb", compresslevel=1) as output:
                record(output)
            name.replace(path)
        finally:
            name.unlink(missing_ok=True)
