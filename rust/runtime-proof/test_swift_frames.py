import errno
import gzip
import io
import multiprocessing
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from pathlib import Path
from unittest.mock import patch

from pixels import save_frames
from swift_frames import cache_path, exclusive, populate


SLOT_FRAME = struct.pack("<4sI", b"SLT1", 4) + b"rows" + struct.pack("<4sIIII", b"LPXW", 0, 2, 1, 1) + b"rgba"


def reuse_in_child(target, report):
    @contextmanager
    def observe_lock(path):
        with path.with_suffix(".lock").open("r+b") as lock:
            try:
                if os.name == "nt":
                    import msvcrt
                    msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
                    msvcrt.locking(lock.fileno(), msvcrt.LK_UNLCK, 1)
                else:
                    import fcntl
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except OSError as error:
                report.send(error.errno)
            else:
                report.send(None)
        with exclusive(path):
            yield

    def unexpected_record(_):
        raise AssertionError("the contender must reuse the first recording")

    with report, patch("swift_frames.exclusive", observe_lock):
        populate(target, unexpected_record)
    if gzip.decompress(target.read_bytes()) != SLOT_FRAME:
        raise AssertionError("the contender did not read the original recording")


class SwiftFrames(unittest.TestCase):
    @unittest.skipUnless(sys.platform.startswith("linux") and shutil.which("cc"), "requires a Linux C compiler")
    def test_linux_key_tracks_the_loaded_loom_shared_object(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            recorder = root / "recorder"
            bundle = root / "bundle"
            bundle.mkdir()
            linked, override = root / "run path", root / "override"
            linked.mkdir()
            override.mkdir()

            def compile_library(directory, value):
                path = directory / "libloom_color.so"
                subprocess.run(["cc", "-shared", "-fPIC", "-x", "c", "-", "-o", path],
                               input=f"int color(void) {{ return {value}; }}", text=True, check=True)
                return path

            library = compile_library(linked, 1)
            subprocess.run(["cc", "-x", "c", "-", "-L", linked, "-lloom_color", "-Wl,-rpath,$ORIGIN/run path",
                            "-o", recorder], input="int color(void); int main(void) { return color(); }",
                           text=True, check=True)

            def record(search):
                env = dict(os.environ, LD_LIBRARY_PATH=search)
                target = cache_path(root / "cache", [recorder, "pixels", bundle, "1"], env)
                populate(target, lambda out: out.write(bytes([subprocess.run([recorder], env=env).returncode])))
                return gzip.decompress(target.read_bytes())

            self.assertEqual(record(""), b"\x01")
            compile_library(linked, 2)
            self.assertEqual(record(""), b"\x02")
            self.assertEqual(record(str(override)), b"\x02")
            compile_library(override, 3)
            self.assertEqual(record(str(override)), b"\x03")
            replacement = compile_library(root, 4)
            library.unlink()
            library.symlink_to(replacement)
            self.assertEqual(record(""), b"\x04")
            library.unlink()
            with self.assertRaises((OSError, ValueError)):
                record("")
            self.assertEqual(record(str(override)), b"\x03")

    @unittest.skipUnless(sys.platform == "win32" and shutil.which("clang") and shutil.which("llvm-readobj.exe"),
                         "requires a Windows C compiler and LLVM COFF reader")
    def test_windows_key_tracks_the_linked_loom_dll(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            recorder = root / "recorder.exe"
            bundle = root / "bundle"
            linked, override = root / "dll path", root / "other path"
            for directory in (bundle, linked, override):
                directory.mkdir()
            source = root / "color.c"
            import_library = root / "loom_cache_fixture.lib"

            def compile_library(directory, value):
                path = directory / "loom_cache_fixture.dll"
                source.write_text(f"__declspec(dllexport) int color(void) {{ return {value}; }}", encoding="ascii")
                subprocess.run(["clang", "-shared", source, "-o", path, f"-Wl,/implib:{import_library}"],
                               capture_output=True, check=True)
                return path

            library = compile_library(linked, 1)
            main = root / "main.c"
            main.write_text("__declspec(dllimport) int color(void); int main(void) { return color(); }", encoding="ascii")
            subprocess.run(["clang", main, import_library, "-o", recorder], capture_output=True, check=True)
            original = recorder.read_bytes()

            def record(*search):
                env = dict(os.environ, PATH=os.pathsep.join([*map(str, search), os.environ.get("PATH", "")]))
                target = cache_path(root / "cache", [recorder, "pixels", bundle, "1"], env)
                populate(target, lambda out: out.write(bytes([subprocess.run([recorder], env=env).returncode])))
                return gzip.decompress(target.read_bytes())

            self.assertEqual(record(linked), b"\x01")
            compile_library(linked, 2)
            self.assertEqual(record(linked), b"\x02")
            self.assertEqual(record(override, linked), b"\x02")
            alternate = compile_library(override, 3)
            self.assertEqual(record(override, linked), b"\x03")
            self.assertEqual(record(linked, override), b"\x02")
            beside_recorder = compile_library(root, 4)
            self.assertEqual(record(override, linked), b"\x04")
            beside_recorder.unlink()
            self.assertEqual(record(override, linked), b"\x03")
            library.unlink()
            alternate.unlink()
            with self.assertRaises(FileNotFoundError):
                record(linked, override)
            self.assertEqual(recorder.read_bytes(), original)

    def test_windows_reader_is_required_for_pe_not_for_a_script(self):
        from swift_frames import windows_linked_libraries
        with tempfile.TemporaryDirectory() as folder, patch("swift_frames.shutil.which", return_value=None):
            recorder = Path(folder) / "recorder"
            recorder.write_bytes(b"script")
            self.assertEqual(windows_linked_libraries(recorder, {}), ())
            recorder.write_bytes(b"MZ")
            with self.assertRaisesRegex(FileNotFoundError, "llvm-readobj"):
                windows_linked_libraries(recorder, {})

    def test_partial_or_failed_capture_is_never_published(self):
        stream = struct.pack("<4sIIII", b"LPX1", 0, 1, 1, 1) + b"rgba"
        with tempfile.TemporaryDirectory() as folder:
            target = Path(folder) / "record.gz"
            for data in (stream[:-1], stream + b"x", stream.replace(b"LPX1", b"LPXW")):
                with self.assertRaises(ValueError):
                    populate(target, lambda out: save_frames(io.BytesIO(data), out, 1, 1, b"LPX1"))
                self.assertFalse(target.exists())

            def failed(output):
                save_frames(io.BytesIO(stream), output, 1, 1, b"LPX1")
                raise ValueError("recorder exited with error")

            with self.assertRaisesRegex(ValueError, "recorder exited"):
                populate(target, failed)
            self.assertFalse(target.exists())
            self.assertEqual(set(target.parent.iterdir()), {target.with_suffix(".lock")})
            populate(target, lambda out: save_frames(io.BytesIO(stream), out, 1, 1, b"LPX1"))
            self.assertEqual(gzip.decompress(target.read_bytes()), stream)

    def test_concurrent_readers_reuse_exact_bytes_including_slot_manifests(self):
        with tempfile.TemporaryDirectory() as folder:
            target = Path(folder) / "record.gz"
            calls = []

            def record(out):
                calls.append(1)
                save_frames(io.BytesIO(SLOT_FRAME), out, 1, 2, b"LPXW")

            def read(_):
                populate(target, record)
                return gzip.decompress(target.read_bytes())

            with ThreadPoolExecutor(4) as workers:
                self.assertEqual(list(workers.map(read, range(8))), [SLOT_FRAME] * 8)
            with gzip.open(target, "rb") as cached:
                self.assertEqual(read(0), SLOT_FRAME)
                self.assertEqual(cached.read(), SLOT_FRAME)
            self.assertEqual(len(calls), 1)

    def test_process_contender_reuses_the_first_recording(self):
        spawn = multiprocessing.get_context("spawn")
        result, report = spawn.Pipe(duplex=False)
        with result, report, tempfile.TemporaryDirectory() as folder:
            target = Path(folder) / "record.gz"
            contender = spawn.Process(target=reuse_in_child, args=(target, report))

            def record(out):
                save_frames(io.BytesIO(SLOT_FRAME), out, 1, 2, b"LPXW")
                self.assertFalse(target.exists())
                contender.start()
                report.close()
                self.assertTrue(result.poll(15), "the contender did not check the writer's lock")
                self.assertEqual(result.recv(), errno.EACCES if os.name == "nt" else errno.EWOULDBLOCK)

            try:
                populate(target, record)
                contender.join(15)
                self.assertEqual(contender.exitcode, 0)
                self.assertEqual(gzip.decompress(target.read_bytes()), SLOT_FRAME)
            finally:
                if contender.pid is not None and contender.is_alive():
                    contender.kill()
                    contender.join(5)
                contender.close()

    @patch("swift_frames.linked_libraries", return_value=())
    def test_key_tracks_recording_inputs_and_ignores_other_bundles(self, _):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            swift = root / "swift"
            swift.write_bytes(b"recorder")
            bundle = root / "12"
            bundle.mkdir()
            catalog = root / "art"
            for mode in ("day", "night"):
                (catalog / mode).mkdir(parents=True)
            env = {"LOOM_PROOF_PICTURE_CATALOG": str(catalog)}

            def key(scale="1", **extra):
                return cache_path(root, [swift, "pixels", bundle, scale], dict(env, **extra))

            initial = key()
            other_bundle = catalog / "bundles" / "13" / "day"
            other_bundle.mkdir(parents=True)
            (other_bundle / "a").write_bytes(b"other bundle art")
            (catalog / "manifest.json").write_text("{}")
            self.assertEqual(initial, key())
            values = [initial, key("2"), key(LOOM_PROOF_WHITE_HOST="1"), key(LOOM_PROOF_ACTIVE="1"),
                      key(TG_RUST_TOKENS="1")]
            (catalog / "night/a").write_bytes(b"art")
            values.append(key())
            (bundle / "script.json").write_text("{}")
            values.append(key())
            swift.write_bytes(b"other recorder")
            values.append(key())
            self.assertEqual(len(set(values)), len(values))

    @patch("swift_frames.linked_libraries", return_value=())
    def test_nested_asset_edit_records_fresh_bytes_with_unchanged_directory_times(self, _):
        cases = (
            ("PROFILE", "profile", "modules"),
            ("STRINGS", "strings", "locales"),
            ("SLOT_ROOT", "slots", "stickers"),
            ("PICTURE_CATALOG", "art", "day/images"),
            ("PICTURE_CATALOG", "art", "night/images"),
        )
        for name, directory, subfolder in cases:
            with self.subTest(name=name, subfolder=subfolder), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                swift = root / "swift"
                swift.write_bytes(b"recorder")
                bundle = root / "bundle"
                bundle.mkdir()
                assets = root / directory
                if name == "PICTURE_CATALOG":
                    (assets / "day").mkdir(parents=True)
                    (assets / "night").mkdir()
                nested = assets / subfolder
                nested.mkdir(parents=True)
                asset = nested / "asset.dat"
                asset.write_bytes(b"old")
                modified = {path: path.stat().st_mtime_ns for path in (assets, nested.parent, nested)}
                command = [swift, "pixels", bundle, "1"]
                env = {"LOOM_PROOF_" + name: str(assets)}

                def record(out):
                    out.write(asset.read_bytes())

                original = cache_path(root, command, env)
                populate(original, record)
                with patch.object(Path, "open", side_effect=AssertionError("unchanged files are already fingerprinted")):
                    self.assertEqual(original, cache_path(root, command, env))
                asset.write_bytes(b"changed bytes")
                self.assertEqual(modified, {path: path.stat().st_mtime_ns for path in modified})
                updated = cache_path(root, command, env)
                populate(updated, record)
                self.assertEqual(gzip.decompress(original.read_bytes()), b"old")
                self.assertEqual(gzip.decompress(updated.read_bytes()), b"changed bytes")
                self.assertNotEqual(original, updated)

    @patch("swift_frames.linked_libraries", return_value=())
    def test_catalog_key_tracks_added_removed_and_renamed_entries_with_unchanged_directory_time(self, _):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            swift = root / "swift"
            swift.write_bytes(b"recorder")
            bundle = root / "bundle"
            bundle.mkdir()
            catalog = root / "art"
            (catalog / "day").mkdir(parents=True)
            night = catalog / "night"
            night.mkdir()
            original = night / "original"
            original.write_bytes(b"art")
            timestamps = night.stat()
            command = [swift, "pixels", bundle, "1"]
            env = {"LOOM_PROOF_PICTURE_CATALOG": str(catalog)}

            def key():
                os.utime(night, ns=(timestamps.st_atime_ns, timestamps.st_mtime_ns))
                self.assertEqual(night.stat().st_mtime_ns, timestamps.st_mtime_ns)
                return cache_path(root, command, env)

            initial = key()
            extra = night / "extra"
            extra.write_bytes(b"extra art")
            added = key()
            with self.subTest(change="add"):
                self.assertNotEqual(initial, added)
            extra.unlink()
            removed = key()
            with self.subTest(change="remove"):
                self.assertNotEqual(added, removed)
                self.assertEqual(initial, removed)
            original.rename(night / "renamed")
            with self.subTest(change="rename"):
                self.assertNotEqual(removed, key())
